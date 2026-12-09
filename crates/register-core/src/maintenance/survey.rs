use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, PoisonError};

use chrono::{DateTime, Utc};
use futures::{StreamExt, TryStreamExt, stream};
use object_store::ObjectMeta;
use object_store::path::Path;
use ulid::Ulid;

use super::plan::Unreadable;
use super::{Maintenance, MaintenanceError, Result, StorageTime};
use crate::model::{ContentHash, FORMAT_VERSION, ProjectId, RegisterRecord, Version};
use crate::store::StoreError;
use crate::store::keys::{self, Erasing};
use crate::versions::VersionsError;

const PARALLEL_READS: usize = 8;

/// Everything in the register, as one listing and the version records it names.
#[derive(Debug, Default)]
pub(super) struct Survey {
    pub trash_days: u32,
    pub projects: BTreeMap<ProjectId, BTreeMap<u64, Record>>,
    pub blobs: HashMap<ContentHash, Stored>,
    pub erasing: HashMap<ContentHash, Quarantined>,
    pub clocks: Vec<(Path, DateTime<Utc>)>,
    pub total_bytes: u64,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Stored {
    pub size: u64,
    pub at: DateTime<Utc>,
}

#[derive(Debug)]
pub(super) struct Record {
    pub stored: Stored,
    pub content: Result<Arc<Version>, Unreadable>,
}

#[derive(Debug, Default)]
pub(super) struct Quarantined {
    pub copies: BTreeMap<Ulid, Stored>,
    /// When each copy's original was seen to be gone.
    pub gone: BTreeMap<Ulid, DateTime<Utc>>,
}

#[derive(Clone, Debug)]
pub(super) struct Cached {
    stored_at: DateTime<Utc>,
    size: u64,
    content: Result<Arc<Version>, Unreadable>,
}

/// How much a project takes in the storage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectUsage {
    pub project: ProjectId,
    /// From its latest version that can be read.
    pub name: String,
    pub in_trash: bool,
    pub versions: usize,
    /// Its versions and the content they refer to.
    pub bytes: u64,
    /// The part no other project refers to: what erasing the project frees.
    pub own_bytes: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    /// Sorted by name.
    pub projects: Vec<ProjectUsage>,
    /// Content no version refers to: uploads in progress or left by interrupted ones.
    pub unreferenced_bytes: u64,
    /// Erased content kept until no app can still need it.
    pub erasing_bytes: u64,
    /// Everything stored in the register.
    pub total_bytes: u64,
}

impl Maintenance {
    pub async fn usage(&self) -> Result<Usage> {
        Ok(self.survey().await?.usage())
    }

    /// Writes an object and takes its storage timestamp, then deletes it again. A leftover
    /// from an app that may not delete is removed by a later pass.
    pub async fn storage_time(&self) -> Result<StorageTime> {
        let store = self.register.store();
        let key = keys::erasing_clock(Ulid::new());
        store.create_json(&key, &()).await?;
        let written = (store.head(&key).await?).ok_or_else(|| StoreError::NotFound(key.clone()))?;
        let can_delete = match store.delete(&key).await {
            Ok(()) => true,
            Err(StoreError::PermissionDenied(_)) => false,
            Err(e) => return Err(e.into()),
        };
        Ok(StorageTime {
            now: written.last_modified,
            can_delete,
        })
    }

    pub(super) async fn survey(&self) -> Result<Survey> {
        let store = self.register.store();
        let register: RegisterRecord = store.read_json(&keys::register()).await?;
        if register.format > FORMAT_VERSION {
            return Err(MaintenanceError::NewerRegister);
        }
        let mut survey = Survey {
            trash_days: register.trash_days(),
            ..Survey::default()
        };
        let mut records = Vec::new();
        for object in store.list_all(&Path::default(), None).await? {
            survey.total_bytes += object.size;
            let stored = Stored {
                size: object.size,
                at: object.last_modified,
            };
            if let Some(hash) = keys::blob_hash(&object.location) {
                survey.blobs.insert(hash, stored);
            } else if let Some((project, number)) = keys::version_key(&object.location) {
                records.push((project, number, object));
            } else if let Some(kind) = keys::erasing_kind(&object.location) {
                match kind {
                    Erasing::Copy(hash, copy) => {
                        let quarantined = survey.erasing.entry(hash).or_default();
                        quarantined.copies.insert(copy, stored);
                    }
                    Erasing::Gone(hash, copy) => {
                        let quarantined = survey.erasing.entry(hash).or_default();
                        quarantined.gone.insert(copy, stored.at);
                    }
                    Erasing::Clock => survey.clocks.push((object.location, stored.at)),
                }
            }
        }
        {
            let listed: HashSet<&Path> = records
                .iter()
                .map(|(.., object)| &object.location)
                .collect();
            let mut cached = self.records.lock().unwrap_or_else(PoisonError::into_inner);
            cached.retain(|key, _| listed.contains(key));
        }
        let read: Vec<_> = stream::iter(records)
            .map(|(project, number, object)| async move {
                let content = self.record(project, number, &object).await?;
                Ok::<_, MaintenanceError>((project, number, object, content))
            })
            .buffer_unordered(PARALLEL_READS)
            .try_collect()
            .await?;
        for (project, number, object, content) in read {
            let Some(content) = content else { continue };
            let stored = Stored {
                size: object.size,
                at: object.last_modified,
            };
            let versions = survey.projects.entry(project).or_default();
            versions.insert(number, Record { stored, content });
        }
        Ok(survey)
    }

    /// `None` when the record was deleted after it was listed, as by another app erasing.
    async fn record(
        &self,
        project: ProjectId,
        number: u64,
        object: &ObjectMeta,
    ) -> Result<Option<Result<Arc<Version>, Unreadable>>> {
        let cached = {
            let records = self.records.lock().unwrap_or_else(PoisonError::into_inner);
            records.get(&object.location).cloned()
        };
        if let Some(cached) = cached
            && cached.stored_at == object.last_modified
            && cached.size == object.size
        {
            return Ok(Some(cached.content));
        }
        let content = match self.register.read_version(project, number).await {
            Ok(version) => Ok(Arc::new(version)),
            Err(VersionsError::DamagedVersion { reason, .. }) => Err(Unreadable::Damaged(reason)),
            Err(VersionsError::UnsupportedFormat { format, .. }) => {
                Err(Unreadable::NewerFormat(format))
            }
            Err(VersionsError::Store(StoreError::NotFound(_))) => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let mut records = self.records.lock().unwrap_or_else(PoisonError::into_inner);
        records.insert(
            object.location.clone(),
            Cached {
                stored_at: object.last_modified,
                size: object.size,
                content: content.clone(),
            },
        );
        Ok(Some(content))
    }
}

impl Survey {
    /// The latest version of the project that can be read.
    pub fn latest_readable(&self, project: ProjectId) -> Option<&Version> {
        let records = self.projects.get(&project)?;
        records
            .values()
            .rev()
            .find_map(|record| record.content.as_deref().ok())
    }

    fn usage(&self) -> Usage {
        let mut users: HashMap<ContentHash, HashSet<ProjectId>> = HashMap::new();
        let mut referenced: BTreeMap<ProjectId, HashSet<ContentHash>> = BTreeMap::new();
        for (&project, records) in &self.projects {
            let hashes = referenced.entry(project).or_default();
            for version in records.values().filter_map(|r| r.content.as_deref().ok()) {
                for file in &version.files {
                    hashes.insert(file.hash);
                    users.entry(file.hash).or_default().insert(project);
                }
            }
        }
        let size = |hash: &ContentHash| self.blobs.get(hash).map_or(0, |blob| blob.size);
        let mut projects: Vec<_> = (self.projects.iter())
            .map(|(&project, records)| {
                let record_bytes: u64 = records.values().map(|r| r.stored.size).sum();
                let hashes = &referenced[&project];
                let own = hashes.iter().filter(|hash| users[*hash].len() == 1);
                let latest = self.latest_readable(project);
                ProjectUsage {
                    project,
                    name: latest.map(|v| v.name.clone()).unwrap_or_default(),
                    in_trash: latest.is_some_and(|v| v.deleted),
                    versions: records.len(),
                    bytes: record_bytes + hashes.iter().map(size).sum::<u64>(),
                    own_bytes: record_bytes + own.map(size).sum::<u64>(),
                }
            })
            .collect();
        projects.sort_by_cached_key(|usage| (usage.name.to_lowercase(), usage.project));
        Usage {
            projects,
            unreferenced_bytes: (self.blobs.iter())
                .filter(|(hash, _)| !users.contains_key(hash))
                .map(|(_, blob)| blob.size)
                .sum(),
            erasing_bytes: (self.erasing.values())
                .flat_map(|quarantined| quarantined.copies.values())
                .map(|copy| copy.size)
                .sum(),
            total_bytes: self.total_bytes,
        }
    }
}
