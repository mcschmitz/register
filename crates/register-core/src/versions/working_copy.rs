use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use super::state::{self, StateFile};
use super::{ProjectLock, PublishOutcome, Register, Result, VersionsError};
use crate::access::LOCAL_DIR;
use crate::model::{ContentHash, FileEntry, ProjectId, RelPath, Version};
use crate::scan::{self, Diff, Glance, IgnoreRules, Problem, Scan, ScanCache, Watch, diff};
use crate::store::{Progress, StoreError, keys};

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

    /// Scans the project folder away from the async runtime and keeps the new scan cache. The
    /// [tracked](Self::tracked) files are listed even where `rules` would ignore them.
    ///
    /// A folder that came back after it was missing is used only when its metadata alone shows
    /// it as it was (see [`as_it_was`](Self::as_it_was)); otherwise this fails with
    /// [`VersionsError::FolderReturned`] without reading any file.
    pub async fn scan(&mut self, rules: &IgnoreRules) -> Result<Scan> {
        let rules = rules.keeping(&self.tracked()?);
        let state = self.state.as_ref().ok_or(VersionsError::NotDownloaded)?;
        let path = self.register.root.join(&state.folder);
        if state.gone {
            self.check_returned(path.clone(), &rules).await?;
        }
        let state = self.state.as_ref().ok_or(VersionsError::NotDownloaded)?;
        let scan = scan_folder(path, &state.folder, &rules, state.cache.clone()).await?;
        let seen = scan.problems.is_empty().then(|| listing(&scan.files));
        if let Some(state) = self.state.as_mut()
            && (state.cache != scan.cache || state.seen != seen)
        {
            // Only a first digest may go unrecorded: without one a folder that comes back is
            // compared. A digest the record already holds must be replaced or the scan fails,
            // or it would vouch for files the folder no longer has.
            let first_digest_only = state.cache == scan.cache && state.seen.is_none();
            let before = (
                std::mem::replace(&mut state.cache, scan.cache.clone()),
                std::mem::replace(&mut state.seen, seen),
            );
            match self.save().await {
                Err(_) if first_digest_only => {}
                Err(e) => {
                    // Kept as recorded, so that trying again tries to record it again.
                    let state = self.state_mut()?;
                    (state.cache, state.seen) = before;
                    return Err(e);
                }
                Ok(()) => {}
            }
        }
        Ok(scan)
    }

    async fn check_returned(&mut self, path: PathBuf, rules: &IgnoreRules) -> Result<()> {
        let folder = (self.state.as_ref().map(|state| state.folder.clone()))
            .ok_or(VersionsError::NotDownloaded)?;
        match self.known_as_it_was(path, &folder, rules).await? {
            Some(_) => {
                self.reconnect().await;
                Ok(())
            }
            None => Err(VersionsError::FolderReturned(folder)),
        }
    }

    /// The files of the folder at `path`, called `folder`, when file metadata alone shows them
    /// as it was (see [`as_it_was`](Self::as_it_was)); no file is read.
    pub(super) async fn known_as_it_was(
        &self,
        path: PathBuf,
        folder: &str,
        rules: &IgnoreRules,
    ) -> Result<Option<Vec<FileEntry>>> {
        let (rules, cache) = (rules.clone(), self.cache());
        let glanced = tokio::task::spawn_blocking(move || {
            scan::refuse_link(&path)?;
            scan::glance(&path, &rules, &cache)
        })
        .await
        .map_err(io::Error::other)?;
        match glanced {
            Ok(Glance::Known(files)) => Ok(self.as_it_was(&files).then_some(files)),
            Ok(Glance::Unknown { .. }) => Ok(None),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                Err(VersionsError::FolderNotFound(folder.to_owned()))
            }
            Err(e) => Err(e.into()),
        }
    }

    /// Whether a folder that came back holds the checked-out version's files, or exactly the
    /// files, with the same content, that the last complete scan before it went missing found.
    pub(super) fn as_it_was(&self, files: &[FileEntry]) -> bool {
        self.state.as_ref().is_some_and(|state| {
            state
                .checked_out
                .as_ref()
                .is_some_and(|base| base.files == files)
                || state.seen.is_some_and(|seen| seen == listing(files))
        })
    }

    /// Takes the folder the record names as the project's again. Where the record cannot be
    /// written, as on a read-only drive, the next check decides again.
    pub(super) async fn reconnect(&mut self) {
        if let Some(state) = self.state.as_mut() {
            state.gone = false;
        }
        let _ = self.save().await;
        self.register.forget_compared(self.project);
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

    /// Publishes the folder as the version after the checked-out one, which must be the latest.
    /// `restored_from` marks a version that brings back an earlier one's content.
    pub async fn publish(
        &mut self,
        message: &str,
        restored_from: Option<u64>,
        rules: &IgnoreRules,
        progress: Progress<'_>,
    ) -> Result<PublishOutcome> {
        match self
            .prepare(message, restored_from, rules, progress)
            .await?
        {
            Some(version) => self.commit(version).await,
            None => Ok(PublishOutcome::SomeonePublishedFirst),
        }
    }

    /// Everything up to the create: checks, scan and upload. `None` when the checked-out
    /// version is not the latest.
    pub(super) async fn prepare(
        &mut self,
        message: &str,
        restored_from: Option<u64>,
        rules: &IgnoreRules,
        progress: Progress<'_>,
    ) -> Result<Option<Version>> {
        self.resolve().await?;
        let checked_out = self
            .checked_out()
            .ok_or(VersionsError::NotDownloaded)?
            .number;
        let latest = self
            .register
            .latest(self.project)
            .await?
            .ok_or(VersionsError::ProjectNotFound)?;
        if latest != checked_out {
            return Ok(None);
        }
        let scan = self.scan(rules).await?;
        if !scan.problems.is_empty() {
            return Err(VersionsError::Blocked(scan.problems));
        }
        let base = self.checked_out().ok_or(VersionsError::NotDownloaded)?;
        if scan.files == base.files {
            return Err(VersionsError::NothingToPublish);
        }
        let mut version = self.register.new_version(
            self.project,
            base.number + 1,
            base.name.clone(),
            message,
            scan.files,
        );
        version.restored_from = restored_from;
        self.register.check_record_size(&version)?;
        let folder = self.folder().ok_or(VersionsError::NotDownloaded)?;
        self.register
            .upload(self.project, &folder, &version.files, progress, false)
            .await?;
        Ok(Some(version))
    }

    /// Creates `version`, whose content is uploaded, and records the outcome locally.
    pub(super) async fn commit(&mut self, version: Version) -> Result<PublishOutcome> {
        self.state_mut()?.publishing = Some(version.clone());
        self.save().await?;
        let created = self.register.create_version(&version).await?;
        let state = self.state_mut()?;
        state.publishing = None;
        if created {
            state.check_out(version.clone());
        }
        self.save().await?;
        Ok(if created {
            PublishOutcome::Published(version)
        } else {
            PublishOutcome::SomeonePublishedFirst
        })
    }

    /// Until the upload is done, `cancelled` stops the add: nothing on this computer has
    /// changed by then.
    pub(super) async fn add(
        &mut self,
        folder: &str,
        name: String,
        message: &str,
        rules: &IgnoreRules,
        progress: Progress<'_>,
        cancelled: impl Future<Output = ()>,
    ) -> Result<Version> {
        let upload = self.upload_new(folder, name, message, rules, progress);
        let (version, cache) = tokio::select! {
            uploaded = upload => uploaded?,
            () = cancelled => return Err(VersionsError::Cancelled),
        };
        self.state = Some(StateFile {
            folder: folder.to_owned(),
            checked_out: None,
            publishing: None,
            cache,
            kept: BTreeSet::new(),
            gone: false,
            seen: None,
        });
        match self.commit(version).await? {
            PublishOutcome::Published(version) => Ok(version),
            PublishOutcome::SomeonePublishedFirst => {
                Err(StoreError::AlreadyExists(keys::version(self.project, 1)).into())
            }
        }
    }

    async fn upload_new(
        &self,
        folder: &str,
        name: String,
        message: &str,
        rules: &IgnoreRules,
        progress: Progress<'_>,
    ) -> Result<(Version, ScanCache)> {
        let path = self.register.root.join(folder);
        let scan = scan_folder(path.clone(), folder, rules, ScanCache::default()).await?;
        if !scan.problems.is_empty() {
            return Err(VersionsError::Blocked(scan.problems));
        }
        let version = (self.register).new_version(self.project, 1, name, message, scan.files);
        self.register.check_record_size(&version)?;
        (self.register)
            .upload(self.project, &path, &version.files, progress, true)
            .await?;
        Ok((version, scan.cache))
    }

    /// Settles a publish whose create may or may not have happened.
    pub(super) async fn resolve(&mut self) -> Result<()> {
        let Some(publishing) = self.state.as_ref().and_then(|s| s.publishing.clone()) else {
            return Ok(());
        };
        let stored = self.register.is_stored(&publishing).await?;
        let state = self.state_mut()?;
        state.publishing = None;
        if stored {
            state.check_out(publishing);
        }
        self.save().await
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

/// A digest of a folder's files: their paths, sizes and content.
pub(super) fn listing(files: &[FileEntry]) -> ContentHash {
    let mut bytes = Vec::new();
    for file in files {
        bytes.extend_from_slice(file.path.as_str().as_bytes());
        bytes.push(0);
        bytes.extend_from_slice(&file.size.to_le_bytes());
        bytes.extend_from_slice(file.hash.to_string().as_bytes());
        bytes.push(b'\n');
    }
    ContentHash::of(&bytes)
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

pub(super) async fn scan_folder(
    path: PathBuf,
    folder: &str,
    rules: &IgnoreRules,
    cache: ScanCache,
) -> Result<Scan> {
    let rules = rules.clone();
    let scanned = tokio::task::spawn_blocking(move || {
        scan::refuse_link(&path)?;
        scan::scan(&path, &rules, &cache)
    })
    .await
    .map_err(io::Error::other)?;
    folder_scanned(scanned, folder)
}

/// Like [`scan_folder`], calling `on_file` with the size of each file read. Once `stop` is
/// set, it stops reading and fails with [`VersionsError::Cancelled`].
pub(super) async fn scan_folder_watched(
    path: PathBuf,
    folder: &str,
    rules: &IgnoreRules,
    cache: ScanCache,
    on_file: &(dyn Fn(u64) + Sync),
    stop: Arc<AtomicBool>,
) -> Result<Scan> {
    let rules = rules.clone();
    let (sender, mut sizes) = tokio::sync::mpsc::unbounded_channel();
    let scanning = tokio::task::spawn_blocking(move || {
        scan::refuse_link(&path)?;
        let send = move |size| {
            let _ = sender.send(size);
        };
        let watch = Watch {
            on_file: &send,
            stop: &stop,
        };
        scan::scan_watched(&path, &rules, &cache, &watch)
    });
    while let Some(size) = sizes.recv().await {
        on_file(size);
    }
    let scanned = scanning.await.map_err(io::Error::other)?;
    match scanned {
        Err(e) if e.kind() == io::ErrorKind::Interrupted => Err(VersionsError::Cancelled),
        scanned => folder_scanned(scanned, folder),
    }
}

fn folder_scanned(scanned: io::Result<Scan>, folder: &str) -> Result<Scan> {
    match scanned {
        Ok(scan) => Ok(scan),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            Err(VersionsError::FolderNotFound(folder.to_owned()))
        }
        Err(e) => Err(e.into()),
    }
}

/// A file a scan could not read is unknown, not removed.
pub(super) fn unpublished_changes(base: &[FileEntry], scan: &Scan) -> Diff {
    let unknown: Vec<&RelPath> = scan
        .problems
        .iter()
        .filter_map(|problem| match problem {
            Problem::Link { path }
            | Problem::Unreadable { path, .. }
            | Problem::Changed { path } => Some(path),
            Problem::InvalidName { .. } | Problem::NameClash { .. } => None,
        })
        .collect();
    let mut changes = diff(base, &scan.files);
    changes
        .removed
        .retain(|entry| !unknown.iter().any(|path| is_within(&entry.path, path)));
    changes
}

fn is_within(path: &RelPath, file_or_folder: &RelPath) -> bool {
    path.as_str()
        .strip_prefix(file_or_folder.as_str())
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}
