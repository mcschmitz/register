mod adding;
mod folders;
mod sharing;

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use futures::{StreamExt, TryStreamExt, stream};
use unicode_normalization::UnicodeNormalization;

use super::activity::{Activity, ProjectActivity};
use super::mode::InBucket;
use super::view::{
    AddingProject, BackupInfo, ConflictChoice, FileChange, FileProblem, NewFolder, ProjectDetail,
    ProjectList, ProjectStatus, ProjectSummary, StagedContent, UnreadableProject,
    UnreadableVersion, VersionInfo, totals,
};
use super::{Error, Operation, Register, Result};
use crate::access::{LOCAL_DIR, names_local_dir, resolves_into_local_dir};
use crate::maintenance;
use crate::model::{FileEntry, ProjectId, RelPath, Version};
use crate::profile::{self, Profile};
use crate::project_folder::same_name;
use crate::scan::{self, Diff, IgnoreRules};
use crate::store::keys;
use crate::timestamp::Timestamp;
use crate::versions::{
    Choices, HistoryEntry, ProjectState, Status, UpdatePlan, VersionsError, WorkingCopy,
};

const PARALLEL_PROJECTS: usize = 8;

impl Register {
    /// Every project, including those in the trash, with its state on this computer.
    pub async fn projects(&self) -> Result<ProjectList> {
        let bucket = self.bucket(Operation::ViewProjects)?;
        let list = bucket.versions.projects().await?;
        let working = &bucket.others_working().await?;
        // Owned ids keep the future `Send`, so applications can run it on any thread.
        let ids: Vec<ProjectId> = list.projects.iter().map(|project| project.id).collect();
        let projects = stream::iter(ids)
            .map(|id| async move {
                let mut copy = bucket.versions.working_copy(id).await?;
                let mut summary = bucket.summary(&mut copy).await?.0;
                summary.activity = activity_of(working, id);
                Ok::<_, Error>(summary)
            })
            .buffered(PARALLEL_PROJECTS)
            .try_collect()
            .await?;
        let unreadable = (list.unreadable.into_iter())
            .map(|project| UnreadableProject {
                id: project.id,
                latest: project.latest,
                reason: Error::from(project.reason).to_string(),
            })
            .collect();
        Ok(ProjectList {
            projects,
            unreadable,
            adding: bucket.adding().await?,
        })
    }

    pub async fn project(&self, project: ProjectId) -> Result<ProjectDetail> {
        let bucket = self.bucket(Operation::ViewProjects)?;
        let (mut summary, status) = {
            let mut copy = bucket.versions.working_copy(project).await?;
            bucket.summary(&mut copy).await?
        };
        let mut versions = Vec::new();
        let mut unreadable_versions = Vec::new();
        for entry in bucket.versions.history(project).await?.into_iter().rev() {
            match entry {
                HistoryEntry::Version {
                    version,
                    published_at,
                    changes,
                } => versions.push(VersionInfo::with_changes(
                    &version,
                    &changes,
                    Some(published_at),
                )),
                HistoryEntry::Unreadable {
                    number,
                    published_at,
                    reason,
                } => unreadable_versions.push(UnreadableVersion {
                    number,
                    published_at,
                    reason: Error::from(reason).to_string(),
                }),
            }
        }
        summary.activity = activity_of(&bucket.others_working().await?, project);
        if let Some(latest) = versions.first()
            && latest.number == summary.latest.number
        {
            summary.latest = latest.clone();
        }
        Ok(ProjectDetail {
            summary,
            versions,
            unreadable_versions,
            local_file_changes: FileChange::list(&status.changes),
            problems: FileProblem::list(&status.problems),
        })
    }

    /// Folders directly inside the register that are not projects yet.
    pub async fn new_folders(&self) -> Result<Vec<NewFolder>> {
        let bucket = self.bucket(Operation::AddProject)?;
        let list = bucket.versions.projects().await?;
        let mut taken: Vec<String> = list.projects.iter().map(|p| p.name.clone()).collect();
        taken.extend(bucket.versions.claimed_folders(None).await?);
        for project in &list.unreadable {
            let folder = bucket.versions.working_copy(project.id).await?.folder();
            let name = folder.as_deref().and_then(Path::file_name);
            taken.extend(name.and_then(|name| name.to_str()).map(str::to_owned));
        }
        bucket.folders_apart_from(taken, None).await
    }

    /// Folders directly inside the register that `project`, whose folder is missing, could use
    /// under their own name: neither another project's on this computer nor being added, nor
    /// named like another project. Those holding the project's files come first.
    pub async fn folders_for(&self, project: ProjectId) -> Result<Vec<NewFolder>> {
        let bucket = self.bucket(Operation::CompareFolder)?;
        let list = bucket.versions.projects().await?;
        let mut taken: Vec<String> = (list.projects.iter())
            .filter(|other| other.id != project && !other.trashed)
            .map(|other| other.name.clone())
            .collect();
        taken.extend(bucket.versions.claimed_folders(Some(project)).await?);
        let mut folders = bucket.folders_apart_from(taken, Some(project)).await?;
        folders.sort_by_key(|folder| folder.missing_project_id != Some(project));
        Ok(folders)
    }

    /// Oldest first.
    pub async fn backups(&self) -> Result<Vec<BackupInfo>> {
        let bucket = self.bucket(Operation::ViewBackups)?;
        let backups = bucket.versions.backups().await?;
        Ok(backups.into_iter().map(Into::into).collect())
    }

    /// Deletes a backup for good.
    pub async fn remove_backup(&self, id: &str) -> Result<()> {
        let bucket = self.bucket(Operation::RemoveBackup)?;
        Ok(bucket.versions.remove_backup(id).await?)
    }

    pub async fn staged(&self) -> Result<Vec<StagedContent>> {
        let bucket = self.bucket(Operation::LeftoverDownloads)?;
        let staged = bucket.versions.staged().await?;
        Ok((staged.into_iter())
            .map(|staged| StagedContent {
                project: staged.project,
                size_bytes: staged.size,
                folder: (bucket.root().join(LOCAL_DIR).join("staging"))
                    .join(staged.project.to_string()),
            })
            .collect())
    }

    pub async fn remove_staged(&self, project: ProjectId) -> Result<()> {
        let bucket = self.bucket(Operation::LeftoverDownloads)?;
        Ok(bucket.versions.remove_staged(project).await?)
    }
}

impl InBucket {
    /// Settled after the projects were read, so an add whose version 1 was created by an
    /// earlier attempt shows as the project it is now.
    async fn adding(&self) -> Result<Vec<AddingProject>> {
        let adding = self.versions.adding().await?;
        Ok((adding.into_iter())
            .map(|adding| AddingProject {
                id: adding.project,
                name: adding.folder.nfc().collect(),
                folder: self.root().join(&adding.folder),
                message: adding.message,
            })
            .collect())
    }

    /// Folders not named like any of `taken`, each marked with the first project whose folder
    /// is missing whose files it holds, `prefer` before the others.
    async fn folders_apart_from(
        &self,
        taken: Vec<String>,
        prefer: Option<ProjectId>,
    ) -> Result<Vec<NewFolder>> {
        let mut missing = self.versions.missing_folders().await?;
        missing.sort_by_key(|version| Some(version.project) != prefer);
        let root = self.root().to_path_buf();
        let found = tokio::task::spawn_blocking(move || -> io::Result<Vec<NewFolder>> {
            let built_in = IgnoreRules::default();
            let mut folders = Vec::new();
            for entry in fs::read_dir(&root)? {
                let entry = entry?;
                let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                if !entry.file_type()?.is_dir()
                    || built_in.is_ignored(&name, true)
                    || taken.iter().any(|taken| same_name(taken, &name))
                {
                    continue;
                }
                let path = entry.path();
                let (size_bytes, file_count) = size_of(&path, &rules_for(&path));
                let missing_project =
                    (missing.iter()).find(|version| holds_files_of(&path, version));
                folders.push(NewFolder {
                    name,
                    file_count,
                    size_bytes,
                    missing_project: missing_project.map(|version| version.name.nfc().collect()),
                    missing_project_id: missing_project.map(|version| version.project),
                });
            }
            folders.sort_by_cached_key(|folder| folder.name.to_lowercase());
            Ok(folders)
        });
        Ok(found.await.map_err(io::Error::other)??)
    }

    async fn summary(&self, copy: &mut WorkingCopy) -> Result<(ProjectSummary, Status)> {
        let mut folder = copy.folder();
        let rules = folder.as_deref().map(rules_for).unwrap_or_default();
        let (mut missing, mut link, mut returned) = (false, None, false);
        let status = match copy.status(&rules).await {
            Ok(status) => status,
            Err(VersionsError::Link(found)) => {
                link = Some(found);
                self.status_without_folder(copy).await?
            }
            Err(VersionsError::FolderReturned(_)) => {
                returned = true;
                self.status_without_folder(copy).await?
            }
            Err(VersionsError::FolderNotFound(_)) if copy.folder_missing().await? => {
                missing = true;
                self.status_without_folder(copy).await?
            }
            Err(e) => return Err(e.into()),
        };
        let latest = (self.versions)
            .read_version(copy.project(), status.latest)
            .await?;
        let has_local = matches!(
            status.state,
            ProjectState::LocalChanges | ProjectState::LocalChangesAndNewerVersion
        );
        let existing_folder = status.state == ProjectState::NotDownloaded
            && link.is_none()
            && !latest.deleted
            && holds_anything(&self.root().join(&latest.name), &latest.files).await?
            && !(self
                .versions
                .claimed_folders(Some(copy.project()))
                .await?
                .iter())
            .any(|claimed| same_name(claimed, &latest.name));
        let state = match status.state {
            _ if latest.deleted => ProjectStatus::InTrash,
            _ if link.is_some() => ProjectStatus::FolderUnavailable,
            _ if missing => ProjectStatus::FolderMissing,
            _ if returned => ProjectStatus::FolderReturned,
            ProjectState::NotDownloaded => ProjectStatus::NotDownloaded,
            ProjectState::UpToDate => ProjectStatus::UpToDate,
            ProjectState::LocalChanges => ProjectStatus::LocalChanges,
            ProjectState::NewerVersion => ProjectStatus::UpdateAvailable,
            ProjectState::LocalChangesAndNewerVersion => ProjectStatus::LocalChangesAndUpdate,
        };
        if missing && latest.deleted {
            folder = None;
        }
        let summary = ProjectSummary {
            id: copy.project(),
            name: latest.name.clone(),
            status: state,
            latest: self.version_info(&latest).await?,
            local_version: status.checked_out,
            local_changes: has_local.then(|| (&status.changes).into()),
            trashed_at: latest.deleted.then_some(latest.created_at),
            erased_on: self.erased_on(&latest).await?,
            folder,
            link,
            existing_folder,
            activity: Vec::new(),
        };
        Ok((summary, status))
    }

    /// The status of a project whose folder cannot be looked into.
    async fn status_without_folder(&self, copy: &WorkingCopy) -> Result<Status> {
        let latest = (self.versions.latest(copy.project()).await?).ok_or(Error::ProjectNotFound)?;
        Ok(Status {
            state: ProjectState::UpToDate,
            checked_out: copy.checked_out().map(|version| version.number),
            latest,
            changes: Diff::default(),
            problems: Vec::new(),
        })
    }

    /// From the storage's timestamp of the version that moved the project to the trash.
    async fn erased_on(&self, latest: &Version) -> Result<Option<Timestamp>> {
        if !latest.deleted {
            return Ok(None);
        }
        let key = keys::version(latest.project, latest.number);
        let stored = self.versions.store().head(&key).await?;
        Ok(stored.and_then(|stored| maintenance::erased_on(latest, Timestamp::stored(&stored))))
    }

    /// Compared with the version before it, or with nothing when that one cannot be read.
    async fn version_info(&self, version: &Version) -> Result<VersionInfo> {
        let previous = match version.number {
            0 | 1 => Vec::new(),
            number => match self
                .versions
                .read_version(version.project, number - 1)
                .await
            {
                Ok(previous) => previous.files,
                Err(
                    VersionsError::DamagedVersion { .. } | VersionsError::UnsupportedFormat { .. },
                ) => Vec::new(),
                Err(e) => return Err(e.into()),
            },
        };
        Ok(VersionInfo::new(version, &previous, None))
    }

    fn new_folder_path(&self, folder: &str) -> Result<std::path::PathBuf> {
        let invalid = |reason: &str| Error::InvalidFolderName {
            name: folder.to_owned(),
            reason: reason.to_owned(),
        };
        let path = RelPath::new(folder).map_err(|e| invalid(&e.to_string()))?;
        if path.components().count() > 1 {
            return Err(invalid("it is not directly inside the register"));
        }
        if names_local_dir(path.as_str()) {
            return Err(invalid("Register uses this name itself"));
        }
        let native = self.root().join(folder);
        if resolves_into_local_dir(self.root(), &native) {
            return Err(invalid("Register uses this name itself"));
        }
        if !fs::symlink_metadata(&native).is_ok_and(|metadata| metadata.is_dir()) {
            return Err(Error::FolderNotFound(folder.to_owned()));
        }
        Ok(native)
    }
}

fn activity_of(working: &[ProjectActivity], project: ProjectId) -> Vec<Activity> {
    (working.iter())
        .find(|working| working.project == project)
        .map(|working| working.others.clone())
        .unwrap_or_default()
}

/// Ignore rules come from the profile detected in the folder, on every scan.
fn rules_for(folder: &Path) -> IgnoreRules {
    profile::detect(folder).ignore_rules()
}

/// The profile `folder` gets once it holds the version with `files`, and its rules, which never
/// hide that version's paths.
fn holding(folder: &Path, files: &[FileEntry]) -> (&'static dyn Profile, IgnoreRules) {
    let profile = profile::detect_with(folder, files);
    let rules = (profile.ignore_rules()).keeping(files.iter().map(|file| &file.path));
    (profile, rules)
}

fn engine_choices(choices: &BTreeMap<RelPath, ConflictChoice>) -> Choices {
    (choices.iter())
        .map(|(path, choice)| (path.clone(), (*choice).into()))
        .collect()
}

fn written(plan: &UpdatePlan) -> (u64, u64) {
    totals(plan.changes.added.iter().chain(&plan.changes.modified))
}

/// Whether `folder` is a folder, not a link, holding anything a scan would list or report: a
/// file, a link or other entry that is not a folder, a name that cannot be shared, or a folder
/// that cannot be read. Paths of `files`, the version it would get, count whatever the ignore
/// rules say. Stops at the first one.
async fn holds_anything(folder: &Path, files: &[FileEntry]) -> Result<bool> {
    let folder = folder.to_path_buf();
    let files = files.to_vec();
    let holds = tokio::task::spawn_blocking(move || {
        if !fs::symlink_metadata(&folder).is_ok_and(|metadata| metadata.is_dir()) {
            return false;
        }
        let (_, rules) = holding(&folder, &files);
        let mut pending = vec![(folder, String::new())];
        while let Some((dir, prefix)) = pending.pop() {
            let Ok(entries) = fs::read_dir(&dir) else {
                return true;
            };
            for entry in entries {
                let Ok(entry) = entry else {
                    return true;
                };
                let name = entry.file_name();
                let path = match prefix.is_empty() {
                    true => name.to_string_lossy().into_owned(),
                    false => format!("{prefix}/{}", name.to_string_lossy()),
                };
                let Ok(kind) = entry.file_type() else {
                    return true;
                };
                if kind.is_symlink() {
                    return true;
                }
                if rules.is_ignored(&path, kind.is_dir()) {
                    continue;
                }
                let shareable = name.to_str().is_some() && RelPath::new(&path).is_ok();
                if !shareable || !kind.is_dir() {
                    return true;
                }
                pending.push((entry.path(), path));
            }
        }
        false
    });
    Ok(holds.await.map_err(io::Error::other)?)
}

/// Bytes and files in `folder` that a scan with `rules` would list, without reading them.
fn size_of(folder: &Path, rules: &IgnoreRules) -> (u64, u64) {
    let (mut bytes, mut files) = (0, 0);
    let mut pending = vec![(folder.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = pending.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = match prefix.is_empty() {
                true => name,
                false => format!("{prefix}/{name}"),
            };
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if rules.is_ignored(&path, kind.is_dir()) {
                continue;
            }
            if kind.is_dir() {
                pending.push((entry.path(), path));
            } else if kind.is_file() {
                files += 1;
                bytes += entry.metadata().map_or(0, |metadata| metadata.len());
            }
        }
    }
    (bytes, files)
}

/// Whether every file of `version` is in `folder` under its name, whatever its content now,
/// and not reached through a link.
fn holds_files_of(folder: &Path, version: &Version) -> bool {
    !version.files.is_empty()
        && (version.files.iter()).all(|file| {
            scan::refuse_links(folder, &file.path).is_ok()
                && fs::symlink_metadata(file.path.to_native(folder)).is_ok_and(|m| m.is_file())
        })
}

fn modified_at(path: &Path) -> Option<Timestamp> {
    let modified = fs::symlink_metadata(path).ok()?.modified().ok()?;
    Timestamp::from_system_time(modified)
}
