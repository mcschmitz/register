use std::collections::HashSet;
use std::io;
use std::path::Path;
use std::sync::PoisonError;

use futures::{StreamExt, TryStreamExt, stream};

use super::{PARALLEL_TRANSFERS, Register, Result, VersionsError, project_name};
use crate::model::{Author, ContentHash, FORMAT_VERSION, FileEntry, ProjectId, RelPath, Version};
use crate::scan::{self, Diff, diff};
use crate::store::{CreateOutcome, Progress, RemoteStore, StoreError, Transferred, Uploaded, keys};
use crate::timestamp::Timestamp;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectSummary {
    pub id: ProjectId,
    /// The folder name in the latest version.
    pub name: String,
    pub latest: u64,
    pub trashed: bool,
}

/// The projects whose latest version could be read, sorted by name, and those whose latest
/// version is damaged or from a newer app.
#[derive(Debug, Default)]
pub struct ProjectList {
    pub projects: Vec<ProjectSummary>,
    pub unreadable: Vec<UnreadableProject>,
}

#[derive(Debug)]
pub struct UnreadableProject {
    pub id: ProjectId,
    pub latest: u64,
    /// [`VersionsError::DamagedVersion`] or [`VersionsError::UnsupportedFormat`].
    pub reason: VersionsError,
}

/// `published_at` is when the storage received the version; unlike `created_at` it does not
/// depend on the author's clock.
#[derive(Debug)]
pub enum HistoryEntry {
    Version {
        version: Version,
        published_at: Timestamp,
        /// Against the previous readable version; for the first, every file is added.
        changes: Diff,
    },
    Unreadable {
        number: u64,
        published_at: Timestamp,
        /// [`VersionsError::DamagedVersion`] or [`VersionsError::UnsupportedFormat`].
        reason: VersionsError,
    },
}

impl Register {
    /// Erased projects are left out.
    pub async fn projects(&self) -> Result<ProjectList> {
        let listing = self.store.list(&keys::projects()).await?;
        let ids: Vec<_> = {
            let erased = self.erased.lock().unwrap_or_else(PoisonError::into_inner);
            (listing.common_prefixes.iter())
                .filter_map(keys::project_id)
                .filter(|id| !erased.contains(id))
                .collect()
        };
        let found: Vec<_> = stream::iter(ids)
            .map(|id| async move {
                let Some(latest) = self.latest(id).await? else {
                    return Ok(None);
                };
                let version = match self.read_version(id, latest).await {
                    Err(VersionsError::ProjectNotFound) => return Ok(None),
                    read => readable(read)?,
                };
                Ok::<_, VersionsError>(Some((id, latest, version)))
            })
            .buffer_unordered(PARALLEL_TRANSFERS)
            .try_collect()
            .await?;
        let mut list = ProjectList::default();
        for (id, latest, version) in found.into_iter().flatten() {
            match version {
                Ok(version) => list.projects.push(ProjectSummary {
                    id,
                    name: version.name,
                    latest,
                    trashed: version.deleted,
                }),
                Err(reason) => list
                    .unreadable
                    .push(UnreadableProject { id, latest, reason }),
            }
        }
        (list.projects).sort_by_cached_key(|project| (project.name.to_lowercase(), project.id));
        list.unreadable.sort_by_key(|project| project.id);
        Ok(list)
    }

    /// Every version of the project, oldest first.
    pub async fn history(&self, project: ProjectId) -> Result<Vec<HistoryEntry>> {
        let listed = self.version_list(project).await?;
        let mut versions = stream::iter(listed)
            .map(|(number, published_at)| async move {
                let version = readable(self.read_version(project, number).await)?;
                Ok::<_, VersionsError>((number, published_at, version))
            })
            .buffered(PARALLEL_TRANSFERS);
        let mut entries = Vec::new();
        while let Some((number, published_at, version)) = versions.try_next().await? {
            let entry = match version {
                Ok(version) => {
                    let previous = entries.iter().rev().find_map(|entry| match entry {
                        HistoryEntry::Version { version, .. } => Some(&version.files[..]),
                        HistoryEntry::Unreadable { .. } => None,
                    });
                    HistoryEntry::Version {
                        changes: diff(previous.unwrap_or_default(), &version.files),
                        version,
                        published_at,
                    }
                }
                Err(reason) => HistoryEntry::Unreadable {
                    number,
                    published_at,
                    reason,
                },
            };
            entries.push(entry);
        }
        Ok(entries)
    }

    /// The highest version number, or `None` when the project has no versions.
    pub async fn latest(&self, project: ProjectId) -> Result<Option<u64>> {
        Ok(self.version_numbers(project).await?.last().copied())
    }

    /// Reads a version record and checks it, since another member's app wrote it. Fails with
    /// [`VersionsError::ProjectNotFound`] for a record that erased the project: nothing may
    /// follow it, and the project no longer exists.
    pub async fn read_version(&self, project: ProjectId, number: u64) -> Result<Version> {
        let version = self.read_record(project, number).await?;
        if version.erased {
            let mut erased = self.erased.lock().unwrap_or_else(PoisonError::into_inner);
            erased.insert(project);
            return Err(VersionsError::ProjectNotFound);
        }
        Ok(version)
    }

    /// [`read_version`](Self::read_version), also for a record that erased the project.
    pub async fn read_record(&self, project: ProjectId, number: u64) -> Result<Version> {
        read_record(&self.store, project, number).await
    }

    /// Creates the version unless its number is taken. Also true when the number is taken by
    /// this very record, as after a retried request whose first attempt had succeeded.
    pub(super) async fn create_version(&self, version: &Version) -> Result<bool> {
        let key = keys::version(version.project, version.number);
        let created = (self.store.create_json(&key, version).await)
            .map_err(|e| self.record_error(e, version))?;
        match created {
            CreateOutcome::Created => Ok(true),
            CreateOutcome::AlreadyExists => self.is_stored(version).await,
        }
    }

    /// Refuses a version whose record readers would reject, before its files are uploaded.
    pub(super) fn check_record_size(&self, version: &Version) -> Result<()> {
        let key = keys::version(version.project, version.number);
        (self.store.check_json_size(&key, version)).map_err(|e| self.record_error(e, version))
    }

    /// A long note is to blame only when the record would fit with a note of one byte, the
    /// shortest the app accepts; otherwise only fewer files help.
    fn record_error(&self, error: StoreError, version: &Version) -> VersionsError {
        let StoreError::TooLarge(key) = error else {
            return error.into();
        };
        let size = match self.store.json_size(&key, version) {
            Ok(size) => size,
            Err(e) => return e.into(),
        };
        let note = serde_json::to_string(&version.message).map_or(0, |note| note.len() as u64 - 2);
        if size - note < self.store.max_json_size() {
            VersionsError::NoteTooLong
        } else {
            VersionsError::TooManyFiles {
                files: version.files.len(),
            }
        }
    }

    pub(super) async fn is_stored(&self, version: &Version) -> Result<bool> {
        let key = keys::version(version.project, version.number);
        match self.store.read_json::<Version>(&key).await {
            Ok(stored) => Ok(stored == *version),
            Err(
                StoreError::NotFound(_) | StoreError::InvalidJson { .. } | StoreError::TooLarge(_),
            ) => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    /// Uploads the content of `files` from `folder`, checking that already stored content is
    /// still there. With `count_stored`, content that is already stored counts as transferred,
    /// for progress measured against all of `files`.
    pub(super) async fn upload(
        &self,
        project: ProjectId,
        folder: &Path,
        files: &[FileEntry],
        progress: Progress<'_>,
        count_stored: bool,
    ) -> Result<()> {
        let mut seen = HashSet::new();
        let unique: Vec<FileEntry> = (files.iter())
            .filter(|file| seen.insert(file.hash))
            .cloned()
            .collect();
        stream::iter(unique)
            .map(|file| self.upload_counted(project, folder, file, progress, count_stored))
            .buffered(PARALLEL_TRANSFERS)
            .try_collect::<Vec<_>>()
            .await?;
        Ok(())
    }

    async fn upload_counted(
        &self,
        project: ProjectId,
        folder: &Path,
        file: FileEntry,
        progress: Progress<'_>,
        count_stored: bool,
    ) -> Result<Uploaded> {
        let uploaded = (self.upload_one(project, folder, file.path, file.hash, progress)).await?;
        if count_stored && uploaded == Uploaded::AlreadyPresent {
            progress(Transferred {
                bytes: file.size,
                files: 1,
            });
        }
        Ok(uploaded)
    }

    /// Opens the file as it uploads it, so that a link put on its way meanwhile is refused.
    async fn upload_one(
        &self,
        project: ProjectId,
        folder: &Path,
        path: RelPath,
        hash: ContentHash,
        progress: Progress<'_>,
    ) -> Result<Uploaded> {
        let native = path.to_native(folder);
        let root = folder.to_path_buf();
        let reader = tokio::task::spawn_blocking(move || scan::open_inside(&root, &path))
            .await
            .map_err(io::Error::other)??;
        let reader = tokio::fs::File::from_std(reader);
        Ok((self.store)
            .upload_opened_blob(project, reader, &native, hash, progress)
            .await?)
    }

    pub(super) async fn all_stored(&self, project: ProjectId, files: &[FileEntry]) -> Result<bool> {
        let hashes: HashSet<_> = files.iter().map(|file| file.hash).collect();
        let stored: Vec<bool> = stream::iter(hashes)
            .map(|hash| async move { self.store.exists(&keys::blob(project, &hash)).await })
            .buffer_unordered(PARALLEL_TRANSFERS)
            .try_collect()
            .await?;
        Ok(stored.into_iter().all(|stored| stored))
    }

    pub(super) async fn version_numbers(&self, project: ProjectId) -> Result<Vec<u64>> {
        Ok(self
            .version_list(project)
            .await?
            .into_iter()
            .map(|(number, _)| number)
            .collect())
    }

    async fn version_list(&self, project: ProjectId) -> Result<Vec<(u64, Timestamp)>> {
        Ok(version_list(&self.store, project).await?)
    }
}

/// Version numbers with the time the storage received each, oldest first. Keys that are not
/// exactly a version key are left out.
async fn version_list(
    store: &RemoteStore,
    project: ProjectId,
) -> Result<Vec<(u64, Timestamp)>, StoreError> {
    let listing = store.list(&keys::versions(project)).await?;
    let mut versions: Vec<_> = listing
        .objects
        .into_iter()
        .filter_map(|object| {
            let number = keys::version_number(&object.location)?;
            (number > 0 && object.location == keys::version(project, number))
                .then_some((number, Timestamp::stored(&object)))
        })
        .collect();
    versions.sort_unstable_by_key(|(number, _)| *number);
    Ok(versions)
}

/// Someone who shared versions, as the version records name them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sharer {
    /// With the name of their latest version.
    pub author: Author,
    pub versions: usize,
    /// When the storage received their latest version.
    pub last_shared: Timestamp,
}

/// Everyone who shared a version in the register, from every readable version record, most
/// recent first. Records that erased a project are left out: any member's app writes them.
pub async fn sharers(store: &RemoteStore) -> Result<Vec<Sharer>, StoreError> {
    let listing = store.list(&keys::projects()).await?;
    let projects: Vec<_> = (listing.common_prefixes.iter())
        .filter_map(keys::project_id)
        .collect();
    let mut records = Vec::new();
    for project in projects {
        let listed = version_list(store, project).await?;
        records.extend((listed.into_iter()).map(|(number, stored)| (project, number, stored)));
    }
    let read: Vec<_> = stream::iter(records)
        .map(|(project, number, stored)| async move {
            match read_record(store, project, number).await {
                Ok(version) => Ok(Some((version, stored))),
                Err(VersionsError::Store(e)) => Err(e),
                Err(_) => Ok(None),
            }
        })
        .buffer_unordered(PARALLEL_TRANSFERS)
        .try_collect()
        .await?;
    let mut sharers: Vec<Sharer> = Vec::new();
    for (version, stored) in read.into_iter().flatten() {
        if version.erased {
            continue;
        }
        match sharers
            .iter_mut()
            .find(|s| s.author.id == version.author.id)
        {
            Some(sharer) => {
                sharer.versions += 1;
                if stored > sharer.last_shared {
                    sharer.last_shared = stored;
                    sharer.author.name = version.author.name;
                }
            }
            None => sharers.push(Sharer {
                author: version.author,
                versions: 1,
                last_shared: stored,
            }),
        }
    }
    sharers.sort_by_key(|sharer| std::cmp::Reverse(sharer.last_shared));
    Ok(sharers)
}

async fn read_record(store: &RemoteStore, project: ProjectId, number: u64) -> Result<Version> {
    let damaged = |reason: String| VersionsError::DamagedVersion {
        project,
        number,
        reason,
    };
    let version: Version = match store.read_json(&keys::version(project, number)).await {
        Ok(version) => version,
        Err(StoreError::InvalidJson { source, .. }) => return Err(damaged(source.to_string())),
        Err(StoreError::TooLarge(_)) => return Err(damaged("it is too large".into())),
        Err(e) => return Err(e.into()),
    };
    if !(1..=FORMAT_VERSION).contains(&version.format) {
        return Err(VersionsError::UnsupportedFormat {
            number,
            format: version.format,
        });
    }
    check(&version, project, number).map_err(|reason| damaged(reason.into()))?;
    Ok(version)
}

/// Separates a record this app cannot use, which another member may have written, from a
/// failure to reach the storage.
fn readable(read: Result<Version>) -> Result<Result<Version, VersionsError>> {
    match read {
        Ok(version) => Ok(Ok(version)),
        Err(
            reason @ (VersionsError::DamagedVersion { .. }
            | VersionsError::UnsupportedFormat { .. }),
        ) => Ok(Err(reason)),
        Err(e) => Err(e),
    }
}

fn check(version: &Version, project: ProjectId, number: u64) -> Result<(), &'static str> {
    if version.project != project || version.number != number {
        return Err("it is stored under another project or number");
    }
    if project_name(&version.name).ok().as_deref() != Some(version.name.as_str()) {
        return Err("its folder name is not valid");
    }
    if !version
        .files
        .windows(2)
        .all(|pair| pair[0].path < pair[1].path)
    {
        return Err("its files are not sorted or appear twice");
    }
    if version.deleted && !version.files.is_empty() {
        return Err("it is marked as deleted but lists files");
    }
    if version.erased && !version.deleted {
        return Err("it is marked as erased but not as deleted");
    }
    Ok(())
}
