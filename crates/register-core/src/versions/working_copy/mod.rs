pub(super) mod existing;
mod operations;
mod publishing;
mod scanning;

#[cfg(test)]
mod existing_tests;
#[cfg(test)]
mod operation_tests;
#[cfg(test)]
mod returned_tests;

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use super::state::{self, StateFile};
use super::{ProjectLock, Register, Result, VersionsError};
use crate::access::LOCAL_DIR;
use crate::model::{ProjectId, RelPath, Version};
use crate::scan::{Diff, IgnoreRules, Problem, ScanCache};

pub use existing::{Absent, AbsentAnswer, FolderComparison, FolderPlan};
pub use operations::{Applied, RestoreOutcome, RestorePlan, Restored};
pub(super) use scanning::unpublished_changes;

/// Exclusive use of one project's local copy, until dropped.
#[derive(Debug)]
pub struct WorkingCopy {
    pub(super) register: Register,
    pub(super) project: ProjectId,
    pub(super) state: Option<StateFile>,
    /// False when comparing never makes a folder the project's by itself.
    pub(super) connects: bool,
    _lock: ProjectLock,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectState {
    NotDownloaded,
    UpToDate,
    LocalChanges,
    NewerVersion,
    LocalChangesAndNewerVersion,
}

#[derive(Debug)]
pub struct Status {
    pub state: ProjectState,
    pub checked_out: Option<u64>,
    pub latest: u64,
    /// Against the checked-out version. Files named in `problems` are not listed as removed.
    pub changes: Diff,
    /// Count as local changes: the files they name may hold content that is not published.
    pub problems: Vec<Problem>,
}

impl Register {
    /// Waits until no other operation, of this app or another process, is using the project's
    /// local copy.
    pub async fn working_copy(&self, project: ProjectId) -> Result<WorkingCopy> {
        let lock = self.lock_project(project).await;
        let mut copy = WorkingCopy {
            register: self.clone(),
            project,
            state: state::load(&self.root, project).await?,
            connects: true,
            _lock: lock,
        };
        copy.resolve().await?;
        copy.note_gone().await?;
        Ok(copy)
    }
}

impl WorkingCopy {
    /// Makes comparisons on this working copy never take a folder found as it was as the
    /// project's ([`FolderComparison::reconnected`](super::FolderComparison::reconnected) stays
    /// false): for a preview, and for applying a comparison the person settled, which
    /// [`use_folder`](Self::use_folder) applies with their answers.
    pub fn connect_only_by_use(&mut self) {
        self.connects = false;
    }

    pub fn project(&self) -> ProjectId {
        self.project
    }

    pub fn register(&self) -> &Register {
        &self.register
    }

    pub fn checked_out(&self) -> Option<&Version> {
        self.state.as_ref()?.checked_out.as_ref()
    }

    /// The project folder, when the project is on this computer.
    pub fn folder(&self) -> Option<PathBuf> {
        let state = self.state.as_ref()?;
        state.checked_out.as_ref()?;
        Some(self.register.root.join(&state.folder))
    }

    /// Whether the project is on this computer but nothing is at its folder's name any more,
    /// as after the folder was renamed, moved or deleted. Never while the register folder
    /// itself is gone, as when its drive is not connected.
    pub async fn folder_missing(&self) -> Result<bool> {
        match &self.state {
            Some(state) if state.checked_out.is_some() => {
                Ok(is_missing(&self.register.root, &state.folder).await?)
            }
            _ => Ok(false),
        }
    }

    /// Whether the folder was found missing and a folder is at its name again that no check has
    /// found as it was. Such a folder is compared before anything uses it; until then
    /// [`scan`](Self::scan) refuses it with [`VersionsError::FolderReturned`].
    pub async fn folder_returned(&self) -> Result<bool> {
        match &self.state {
            Some(state) if state.gone && state.checked_out.is_some() => {
                Ok(!is_missing(&self.register.root, &state.folder).await?)
            }
            _ => Ok(false),
        }
    }

    /// Remembers, across restarts, that the folder was missing, so that a folder appearing at
    /// its name later is not taken for it unseen.
    async fn note_gone(&mut self) -> Result<()> {
        let Some(state) = &self.state else {
            return Ok(());
        };
        if state.gone || state.checked_out.is_none() {
            return Ok(());
        }
        if matches!(
            is_missing(&self.register.root, &state.folder).await,
            Ok(true)
        ) {
            self.state_mut()?.gone = true;
            // Unrecorded, as on a read-only drive, the folder is noticed as it was before.
            if self.save().await.is_err() {
                self.state_mut()?.gone = false;
            }
        }
        Ok(())
    }

    /// Records that `folder` now holds `version`, as after a download or update. A publish
    /// that has not been settled yet is forgotten.
    pub async fn set_checked_out(&mut self, folder: &str, version: Version) -> Result<()> {
        self.record_checked_out(folder, version, ScanCache::default())
            .await
    }

    /// Like [`set_checked_out`](Self::set_checked_out), also keeping the hashes of the files
    /// the operation placed.
    pub(super) async fn record_checked_out(
        &mut self,
        folder: &str,
        version: Version,
        placed: ScanCache,
    ) -> Result<()> {
        match &mut self.state {
            Some(state) => {
                if state.folder != folder {
                    state.folder = folder.to_owned();
                    state.cache = ScanCache::default();
                }
                state.cache.extend(placed);
                state.check_out(version);
                state.publishing = None;
                state.gone = false;
                state.seen = None;
            }
            None => {
                self.state = Some(StateFile {
                    folder: folder.to_owned(),
                    checked_out: Some(version),
                    publishing: None,
                    cache: placed,
                    kept: BTreeSet::new(),
                    gone: false,
                    seen: None,
                });
            }
        }
        self.save().await
    }

    /// Forgets the project on this computer, as once it was erased from the register. Its folder
    /// and backups stay as they are, and the folder becomes one like any other.
    pub async fn forget(&mut self) -> Result<()> {
        self.state = None;
        self.save().await
    }

    /// The paths scans list whatever the ignore rules say: the checked-out version's files and
    /// the local files kept next to them under conflict names.
    pub(crate) fn tracked(&self) -> Result<Vec<RelPath>> {
        let base = self.checked_out().ok_or(VersionsError::NotDownloaded)?;
        let files = base.files.iter().map(|file| file.path.clone());
        Ok(files.chain(self.kept()).collect())
    }

    /// Local files an operation kept next to a version's files or in place of a file the
    /// version removed, also for one that was interrupted before recording its version.
    pub(super) fn kept(&self) -> Vec<RelPath> {
        (self.state.iter())
            .flat_map(|state| state.kept.iter().cloned())
            .collect()
    }

    /// Hashes from the last scan of the folder and of the files operations placed since.
    pub(crate) fn cache(&self) -> ScanCache {
        (self.state.as_ref())
            .map(|state| state.cache.clone())
            .unwrap_or_default()
    }

    pub async fn status(&mut self, rules: &IgnoreRules) -> Result<Status> {
        self.resolve().await?;
        let latest = self
            .register
            .latest(self.project)
            .await?
            .ok_or(VersionsError::ProjectNotFound)?;
        if self.checked_out().is_none() {
            return Ok(Status {
                state: ProjectState::NotDownloaded,
                checked_out: None,
                latest,
                changes: Diff::default(),
                problems: Vec::new(),
            });
        }
        let scan = self.scan(rules).await?;
        let base = self.checked_out().ok_or(VersionsError::NotDownloaded)?;
        let changes = unpublished_changes(&base.files, &scan);
        let local = !changes.is_empty() || !scan.problems.is_empty();
        let state = match (local, latest > base.number) {
            (false, false) => ProjectState::UpToDate,
            (true, false) => ProjectState::LocalChanges,
            (false, true) => ProjectState::NewerVersion,
            (true, true) => ProjectState::LocalChangesAndNewerVersion,
        };
        Ok(Status {
            state,
            checked_out: Some(base.number),
            latest,
            changes,
            problems: scan.problems,
        })
    }

    pub(super) async fn save(&mut self) -> Result<()> {
        if self.state.as_ref().is_some_and(StateFile::is_empty) {
            self.state = None;
        }
        state::save(&self.register.root, self.project, self.state.as_ref()).await
    }

    fn state_mut(&mut self) -> Result<&mut StateFile> {
        self.state.as_mut().ok_or(VersionsError::NotDownloaded)
    }
}

/// See [`WorkingCopy::folder_missing`].
async fn is_missing(root: &Path, folder: &str) -> io::Result<bool> {
    if tokio::fs::symlink_metadata(root.join(LOCAL_DIR))
        .await
        .is_err()
    {
        return Ok(false);
    }
    match tokio::fs::symlink_metadata(root.join(folder)).await {
        Ok(_) => Ok(false),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(e) => Err(e),
    }
}

impl Register {
    /// The folders that projects on this computer, apart from `except`, and folders being added
    /// claim, as named on this computer.
    pub async fn claimed_folders(&self, except: Option<ProjectId>) -> Result<Vec<String>> {
        state::folders(&self.root, except).await
    }

    /// The version each project whose folder is missing last had on this computer, noting for
    /// each, under its lock, that its folder was found missing.
    pub async fn missing_folders(&self) -> Result<Vec<Version>> {
        let mut missing = Vec::new();
        for (project, state) in state::readable_states(&self.root).await? {
            if let Some(version) = state.checked_out
                && is_missing(&self.root, &state.folder).await?
            {
                // Taking the project notes, under its lock, that the folder was found missing.
                // Nothing keeps a project whose folder is missing busy for long.
                drop(self.working_copy(project).await?);
                missing.push(version);
            }
        }
        Ok(missing)
    }
}
