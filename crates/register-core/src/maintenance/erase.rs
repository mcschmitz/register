use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::PoisonError;
use std::time::Duration;

use futures::{StreamExt, TryStreamExt, stream};
use object_store::path::Path;

use super::{Maintenance, MaintenanceError, Result, StorageTime, erased_on};
use crate::model::{FORMAT_VERSION, ProjectId, Version};
use crate::store::{CreateOutcome, StoreError, keys};
use crate::timestamp::Timestamp;
use crate::versions::VersionsError;

const PARALLEL_DELETES: usize = 8;

/// A probe object older than this was left by an app that stopped before deleting it.
const CLOCK_LEFTOVER: Duration = Duration::from_secs(60 * 60);

/// What erasing a project removes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Erasure {
    pub project: ProjectId,
    pub name: String,
    pub versions: usize,
    pub bytes: u64,
}

/// What a pass did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Erased {
    /// Projects this pass erased.
    pub erased: Vec<ProjectId>,
    /// Erased projects whose leftovers this pass deleted.
    pub swept: Vec<ProjectId>,
}

/// What a project takes in the storage: everything stored under it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectUsage {
    pub project: ProjectId,
    /// From its latest version; empty when that cannot be read.
    pub name: String,
    pub in_trash: bool,
    pub versions: usize,
    pub bytes: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    /// Erased projects are left out. Sorted by name.
    pub projects: Vec<ProjectUsage>,
    /// Everything stored in the register.
    pub total_bytes: u64,
}

/// A project's versions, from one listing of every version key.
#[derive(Clone, Copy, Debug)]
struct Listed {
    latest: u64,
    latest_at: Timestamp,
    versions: usize,
}

impl Maintenance {
    /// What every member's app does by itself: erases projects whose time in the trash has run
    /// out, deletes what erased projects still have, and forgets erased projects on this
    /// computer. A project whose latest version this app cannot read is left alone.
    pub async fn erase_expired(&self, time: StorageTime) -> Result<Erased> {
        let store = self.register.store();
        let listed = self.list_projects().await?;
        let blob_listing = store.list(&keys::blobs()).await?;
        let with_content: HashSet<ProjectId> = (blob_listing.common_prefixes.iter())
            .filter_map(keys::project_id)
            .collect();
        let mut done = Erased::default();
        for (&project, listed) in &listed {
            let known = self.known_erased(project) == Some((listed.latest, listed.latest_at));
            let latest = match known {
                true => None,
                false => match self.register.read_record(project, listed.latest).await {
                    Ok(version) => Some(version),
                    Err(VersionsError::Store(StoreError::NotFound(_))) => continue,
                    Err(e) if unreadable(&e) => continue,
                    Err(e) => return Err(store_error(e)),
                },
            };
            if known || latest.as_ref().is_some_and(|version| version.erased) {
                if !known {
                    self.remember_erased(project, listed.latest, listed.latest_at);
                    self.forget(project).await;
                }
                let leftovers = listed.versions > 1 || with_content.contains(&project);
                if time.can_delete && leftovers {
                    self.sweep(project, listed.latest).await?;
                    done.swept.push(project);
                }
            } else if let Some(marker) = latest
                && time.can_delete
                && erased_on(&marker, listed.latest_at).is_some_and(|on| on <= time.now)
                && self.erase(&marker).await?
            {
                done.erased.push(project);
            }
        }
        if time.can_delete {
            self.delete_clock_leftovers(time.now).await?;
        }
        Ok(done)
    }

    /// For the owner: erases a project in the trash now, whatever its time there.
    pub async fn erase_now(&self, project: ProjectId, time: StorageTime) -> Result<()> {
        if !time.can_delete {
            return Err(MaintenanceError::CannotDelete);
        }
        let marker = self.trash_marker(project).await?;
        // Brought back meanwhile: the put-back took the number the erase needed.
        if !self.erase(&marker).await? {
            return Err(MaintenanceError::NotInTrash);
        }
        Ok(())
    }

    /// What [`erase_now`](Self::erase_now) would remove.
    pub async fn preview_erase(&self, project: ProjectId) -> Result<Erasure> {
        let marker = self.trash_marker(project).await?;
        let objects = self.objects_of(project).await?;
        Ok(Erasure {
            project,
            name: marker.name,
            versions: (objects.iter())
                .filter(|(key, _)| keys::version_key(key).is_some())
                .count(),
            bytes: objects.iter().map(|(_, size)| size).sum(),
        })
    }

    pub async fn usage(&self) -> Result<Usage> {
        let store = self.register.store();
        let mut usage = Usage::default();
        let mut bytes: HashMap<ProjectId, u64> = HashMap::new();
        let mut versions: BTreeMap<ProjectId, (usize, u64)> = BTreeMap::new();
        for object in store.list_all(&Path::default(), None).await? {
            usage.total_bytes += object.size;
            if let Some(project) = keys::owner(&object.location) {
                *bytes.entry(project).or_default() += object.size;
            }
            if let Some((project, number)) = keys::version_key(&object.location) {
                let (count, latest) = versions.entry(project).or_default();
                *count += 1;
                *latest = number.max(*latest);
            }
        }
        for (project, (count, latest)) in versions {
            let (name, in_trash) = match self.register.read_record(project, latest).await {
                Ok(version) if version.erased => continue,
                Ok(version) => (version.name, version.deleted),
                Err(VersionsError::Store(StoreError::NotFound(_))) => continue,
                Err(e) if unreadable(&e) => (String::new(), false),
                Err(e) => return Err(store_error(e)),
            };
            usage.projects.push(ProjectUsage {
                project,
                name,
                in_trash,
                versions: count,
                bytes: bytes.get(&project).copied().unwrap_or_default(),
            });
        }
        (usage.projects).sort_by_cached_key(|p| (p.name.to_lowercase(), p.project));
        Ok(usage)
    }

    /// The project's latest version, which must move it to the trash.
    async fn trash_marker(&self, project: ProjectId) -> Result<Version> {
        let latest = self.register.latest(project).await.map_err(store_error)?;
        let latest = latest.ok_or(MaintenanceError::ProjectNotFound)?;
        let marker = match self.register.read_record(project, latest).await {
            Ok(marker) => marker,
            Err(e) if unreadable(&e) => return Err(MaintenanceError::Unreadable(e)),
            Err(e) => return Err(store_error(e)),
        };
        match (marker.erased, marker.deleted) {
            (true, _) => Err(MaintenanceError::ProjectNotFound),
            (false, false) => Err(MaintenanceError::NotInTrash),
            (false, true) => Ok(marker),
        }
    }

    /// Creates the erased record after `marker`. False when that number was taken by a
    /// version bringing the project back, which then stays. True also when another app erased
    /// the project first; either way its leftovers are deleted and it is forgotten here.
    pub(super) async fn erase(&self, marker: &Version) -> Result<bool> {
        let project = marker.project;
        let record = Version {
            format: FORMAT_VERSION,
            project,
            number: marker.number + 1,
            name: marker.name.clone(),
            author: self.register.author().clone(),
            created_at: Timestamp::now(),
            message: String::new(),
            restored_from: None,
            deleted: true,
            trash_retention: None,
            erased: true,
            files: Vec::new(),
        };
        let key = keys::version(project, record.number);
        let erased = match self.register.store().create_json(&key, &record).await? {
            CreateOutcome::Created => true,
            CreateOutcome::AlreadyExists => {
                match self.register.read_record(project, record.number).await {
                    Ok(taken) => taken.erased,
                    Err(e) if unreadable(&e) => false,
                    Err(e) => return Err(store_error(e)),
                }
            }
        };
        if erased {
            self.sweep(project, record.number).await?;
            self.forget(project).await;
        }
        Ok(erased)
    }

    /// Deletes everything the erased project has except its erased record, `keep`.
    async fn sweep(&self, project: ProjectId, keep: u64) -> Result<()> {
        let store = self.register.store();
        let keep = keys::version(project, keep);
        let doomed: Vec<Path> = (self.objects_of(project).await?.into_iter())
            .map(|(key, _)| key)
            .filter(|key| *key != keep)
            .collect();
        stream::iter(doomed)
            .map(|key| async move { store.delete(&key).await })
            .buffer_unordered(PARALLEL_DELETES)
            .try_collect::<()>()
            .await?;
        Ok(())
    }

    /// Every key under `projects/<id>/` and `blobs/<id>/`, with its size.
    async fn objects_of(&self, project: ProjectId) -> Result<Vec<(Path, u64)>> {
        let store = self.register.store();
        let mut objects = store.list_all(&keys::project(project), None).await?;
        objects.extend(store.list_all(&keys::project_blobs(project), None).await?);
        Ok((objects.into_iter())
            .map(|object| (object.location, object.size))
            .collect())
    }

    async fn list_projects(&self) -> Result<BTreeMap<ProjectId, Listed>> {
        let mut projects: BTreeMap<ProjectId, Listed> = BTreeMap::new();
        let store = self.register.store();
        for object in store.list_all(&keys::projects(), None).await? {
            let Some((project, number)) = keys::version_key(&object.location) else {
                continue;
            };
            let listed = projects.entry(project).or_insert(Listed {
                latest: number,
                latest_at: Timestamp::stored(&object),
                versions: 0,
            });
            listed.versions += 1;
            if number >= listed.latest {
                listed.latest = number;
                listed.latest_at = Timestamp::stored(&object);
            }
        }
        Ok(projects)
    }

    async fn delete_clock_leftovers(&self, now: Timestamp) -> Result<()> {
        let store = self.register.store();
        for object in store.list_all(&keys::clocks(), None).await? {
            if now
                .since(Timestamp::stored(&object))
                .is_some_and(|age| age > CLOCK_LEFTOVER)
            {
                store.delete(&object.location).await?;
            }
        }
        Ok(())
    }

    /// The folder and its files stay; only this app's record of the project goes, so the
    /// folder can be added again as a new project. Failing here leaves the record for the
    /// next pass.
    async fn forget(&self, project: ProjectId) {
        if let Ok(mut copy) = self.register.working_copy(project).await {
            let _ = copy.forget().await;
        }
    }

    fn known_erased(&self, project: ProjectId) -> Option<(u64, Timestamp)> {
        let erased = self.erased.lock().unwrap_or_else(PoisonError::into_inner);
        erased.get(&project).copied()
    }

    fn remember_erased(&self, project: ProjectId, number: u64, stored_at: Timestamp) {
        let mut erased = self.erased.lock().unwrap_or_else(PoisonError::into_inner);
        erased.insert(project, (number, stored_at));
    }
}

fn unreadable(error: &VersionsError) -> bool {
    matches!(
        error,
        VersionsError::DamagedVersion { .. } | VersionsError::UnsupportedFormat { .. }
    )
}

fn store_error(error: VersionsError) -> MaintenanceError {
    match error {
        VersionsError::Store(e) => MaintenanceError::Store(e),
        other => MaintenanceError::Local(other),
    }
}
