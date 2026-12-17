use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use super::WorkingCopy;
use crate::model::{ContentHash, FileEntry, RelPath};
use crate::scan::{self, Diff, Glance, IgnoreRules, Problem, Scan, ScanCache, Watch, diff};
use crate::versions::{Result, VersionsError};

impl WorkingCopy {
    /// Scans the project folder away from the async runtime and keeps the new scan cache. The
    /// tracked files are listed even where `rules` would ignore them.
    ///
    /// A folder that came back after it was missing is used only when its metadata alone shows
    /// it as it was (see `as_it_was`); otherwise this fails with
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
pub(in crate::versions) fn unpublished_changes(base: &[FileEntry], scan: &Scan) -> Diff {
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
