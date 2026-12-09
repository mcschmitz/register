use std::collections::HashSet;
use std::path::Path;

use chrono::{DateTime, Utc};
use futures::{StreamExt, TryStreamExt, stream};

use super::{PARALLEL_TRANSFERS, Register, Result, VersionsError, project_name};
use crate::model::{FORMAT_VERSION, FileEntry, ProjectId, Version};
use crate::scan::{Diff, diff};
use crate::store::{CreateOutcome, Progress, StoreError, keys};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectSummary {
    pub id: ProjectId,
    /// The folder name in the latest version.
    pub name: String,
    pub latest: u64,
    pub trashed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryEntry {
    pub version: Version,
    /// When the storage received the version. Unlike `version.created_at`, this does not
    /// depend on the author's clock.
    pub published_at: DateTime<Utc>,
    /// Against the previous entry; for the first, every file is added.
    pub changes: Diff,
}

impl Register {
    /// The register's projects, sorted by name.
    pub async fn projects(&self) -> Result<Vec<ProjectSummary>> {
        let listing = self.store.list(&keys::projects()).await?;
        let ids: Vec<_> = (listing.common_prefixes.iter())
            .filter_map(keys::project_id)
            .collect();
        let found: Vec<Option<ProjectSummary>> = stream::iter(ids)
            .map(|id| self.summary(id))
            .buffer_unordered(PARALLEL_TRANSFERS)
            .try_collect()
            .await?;
        let mut projects: Vec<_> = found.into_iter().flatten().collect();
        projects.sort_by_cached_key(|project| (project.name.to_lowercase(), project.id));
        Ok(projects)
    }

    /// Every version of the project, oldest first.
    pub async fn history(&self, project: ProjectId) -> Result<Vec<HistoryEntry>> {
        let listed = self.version_list(project).await?;
        let mut versions = stream::iter(listed)
            .map(|(number, published_at)| async move {
                Ok::<_, VersionsError>((self.read_version(project, number).await?, published_at))
            })
            .buffered(PARALLEL_TRANSFERS);
        let mut entries: Vec<HistoryEntry> = Vec::new();
        while let Some((version, published_at)) = versions.try_next().await? {
            let previous = entries.last().map_or(&[][..], |e| &e.version.files);
            let changes = diff(previous, &version.files);
            entries.push(HistoryEntry {
                version,
                published_at,
                changes,
            });
        }
        Ok(entries)
    }

    /// The highest version number, or `None` when the project has no versions.
    pub async fn latest(&self, project: ProjectId) -> Result<Option<u64>> {
        Ok(self.version_numbers(project).await?.last().copied())
    }

    /// Reads a version record and checks it, since another member's app wrote it.
    pub async fn read_version(&self, project: ProjectId, number: u64) -> Result<Version> {
        let damaged = |reason: String| VersionsError::DamagedVersion {
            project,
            number,
            reason,
        };
        let version: Version = match self.store.read_json(&keys::version(project, number)).await {
            Ok(version) => version,
            Err(StoreError::InvalidJson { source, .. }) => return Err(damaged(source.to_string())),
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

    /// Creates the version unless its number is taken. Also true when the number is taken by
    /// this very record, as after a retried request whose first attempt had succeeded.
    pub(super) async fn create_version(&self, version: &Version) -> Result<bool> {
        let key = keys::version(version.project, version.number);
        match self.store.create_json(&key, version).await? {
            CreateOutcome::Created => Ok(true),
            CreateOutcome::AlreadyExists => self.is_stored(version).await,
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
    /// still there.
    pub(super) async fn upload(
        &self,
        folder: &Path,
        files: &[FileEntry],
        progress: Progress<'_>,
    ) -> Result<()> {
        let mut seen = HashSet::new();
        let blobs: Vec<_> = files
            .iter()
            .filter(|file| seen.insert(file.hash))
            .map(|file| (file.path.to_native(folder), file.hash))
            .collect();
        self.store
            .upload_blobs(blobs, PARALLEL_TRANSFERS, progress)
            .await?;
        Ok(())
    }

    pub(super) async fn all_stored(&self, files: &[FileEntry]) -> Result<bool> {
        let hashes: HashSet<_> = files.iter().map(|file| file.hash).collect();
        let stored: Vec<bool> = stream::iter(hashes)
            .map(|hash| async move { self.store.exists(&keys::blob(&hash)).await })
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

    /// Version numbers with the time the storage received each, oldest first. Keys that are
    /// not exactly a version key are left out.
    async fn version_list(&self, project: ProjectId) -> Result<Vec<(u64, DateTime<Utc>)>> {
        let listing = self.store.list(&keys::versions(project)).await?;
        let mut versions: Vec<_> = listing
            .objects
            .into_iter()
            .filter_map(|object| {
                let number = keys::version_number(&object.location)?;
                (number > 0 && object.location == keys::version(project, number))
                    .then_some((number, object.last_modified))
            })
            .collect();
        versions.sort_unstable_by_key(|(number, _)| *number);
        Ok(versions)
    }

    async fn summary(&self, project: ProjectId) -> Result<Option<ProjectSummary>> {
        let Some(latest) = self.latest(project).await? else {
            return Ok(None);
        };
        let version = self.read_version(project, latest).await?;
        Ok(Some(ProjectSummary {
            id: project,
            name: version.name,
            latest,
            trashed: version.deleted,
        }))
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
    Ok(())
}
