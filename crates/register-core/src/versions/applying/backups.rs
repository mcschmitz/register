use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use futures::{StreamExt, stream};
use jiff::civil;
use ulid::Ulid;

use super::{STAGING, staging_dir, step};
use crate::access::LOCAL_DIR;
use crate::model::{ContentHash, ProjectId, RelPath};
use crate::scan::{self, IgnoreRules, Problem, ScanCache};
use crate::store::keys;
use crate::timestamp::Timestamp;
use crate::versions::{PARALLEL_TRANSFERS, Register, Result};

/// Files the app moved aside while they held content that is not stored in the register.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backup {
    /// Names the backup for [`Register::remove_backup`].
    pub id: String,
    pub created_at: Timestamp,
    /// The folder holding the files, to show in the file manager.
    pub path: PathBuf,
    /// Relative to `path`; the first component is the project folder.
    pub files: Vec<PathBuf>,
    pub size: u64,
}

/// Content fetched for a project by an operation that stopped before it finished. Running
/// the operation again uses it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Staged {
    pub project: ProjectId,
    pub size: u64,
}

fn id(time: Timestamp) -> String {
    let time = time.utc();
    format!(
        "{:04}-{:02}-{:02}T{:02}-{:02}-{:02}.{:03}Z",
        time.year(),
        time.month(),
        time.day(),
        time.hour(),
        time.minute(),
        time.second(),
        time.subsec_nanosecond() / 1_000_000
    )
}

impl Register {
    /// Oldest first.
    pub async fn backups(&self) -> Result<Vec<Backup>> {
        let dir = backups_dir(&self.root);
        let backups = tokio::task::spawn_blocking(move || -> io::Result<Vec<Backup>> {
            let entries = match fs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
                Err(e) => return Err(e),
            };
            let mut backups = Vec::new();
            for entry in entries {
                let entry = entry?;
                if let Some(id) = entry.file_name().to_str()
                    && created_at(id).is_some()
                    && entry.file_type()?.is_dir()
                {
                    backups.push(read_backup(id, entry.path())?);
                }
            }
            backups.sort_by_key(|backup| backup.created_at);
            Ok(backups)
        });
        Ok(backups.await.map_err(io::Error::other)??)
    }

    /// Projects with staged content that no operation is using.
    pub async fn staged(&self) -> Result<Vec<Staged>> {
        let mut entries = match tokio::fs::read_dir(self.root.join(LOCAL_DIR).join(STAGING)).await {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        let mut staged = Vec::new();
        while let Some(entry) = entries.next_entry().await? {
            let Some(project) = (entry.file_name().to_str())
                .and_then(|name| Ulid::from_string(name).ok())
                .map(ProjectId)
            else {
                continue;
            };
            let Some(_unused) = self.try_lock_project(project) else {
                continue;
            };
            let folder = entry.path();
            let files = tokio::task::spawn_blocking(move || files_in(&folder));
            let (_, size) = files.await.map_err(io::Error::other)??;
            if size > 0 {
                staged.push(Staged { project, size });
            }
        }
        staged.sort_by_key(|staged| staged.project);
        Ok(staged)
    }

    /// Deletes a project's staged content, after waiting for any operation on the project to
    /// finish.
    pub async fn remove_staged(&self, project: ProjectId) -> Result<()> {
        let _unused = self.lock_project(project).await;
        remove_staging(&self.root, project).await
    }

    /// Deletes a backup for good.
    pub async fn remove_backup(&self, id: &str) -> Result<()> {
        if created_at(id).is_none() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a backup").into());
        }
        match tokio::fs::remove_dir_all(backups_dir(&self.root).join(id)).await {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
}

/// The backup of one operation on one project folder, created when the first file is moved
/// into it.
pub(in crate::versions) struct BackupDir {
    backups: PathBuf,
    folder: String,
    dir: Option<PathBuf>,
}

impl BackupDir {
    pub fn new(root: &Path, folder: &str) -> Self {
        Self {
            backups: backups_dir(root),
            folder: folder.to_owned(),
            dir: None,
        }
    }

    /// Where the project folder goes inside the backup.
    pub async fn folder(&mut self) -> io::Result<PathBuf> {
        if self.dir.is_none() {
            self.dir = Some(create_unique(&self.backups).await?);
        }
        let dir = self
            .dir
            .as_ref()
            .ok_or_else(|| io::Error::other("no backup"))?;
        Ok(dir.join(&self.folder))
    }

    pub async fn path_for(&mut self, path: &RelPath) -> io::Result<PathBuf> {
        Ok(path.to_native(&self.folder().await?))
    }

    /// Deletes the files whose content is confirmed as stored in the register and returns
    /// what is left. Every file is read for this: the project's scan cache would vouch for
    /// a file replaced by other content of the same size and time. A file is kept when its
    /// content is not in `known`, its blob is missing, its name clashes with another file's,
    /// the check fails, or it changed after it was read.
    pub async fn settle(
        self,
        register: &Register,
        project: ProjectId,
        known: &HashSet<ContentHash>,
    ) -> Result<Option<Backup>> {
        let Some(dir) = self.dir else {
            return Ok(None);
        };
        let content = dir.join(&self.folder);
        let started = SystemTime::now();
        // Nothing is deleted through a link, not even one in the project folder's place.
        let is_folder = (tokio::fs::symlink_metadata(&content).await).is_ok_and(|m| m.is_dir());
        let scanned = {
            let content = content.clone();
            tokio::task::spawn_blocking(move || {
                let unread = ScanCache::default();
                is_folder.then(|| scan::scan(&content, &IgnoreRules::default(), &unread))
            })
            .await
            .map_err(io::Error::other)?
        };
        let candidates: Vec<_> = match scanned {
            Some(Ok(scan)) => {
                let clashing: HashSet<RelPath> = (scan.problems.into_iter())
                    .flat_map(|problem| match problem {
                        Problem::NameClash { paths } => paths,
                        _ => Vec::new(),
                    })
                    .collect();
                (scan.files.into_iter())
                    .filter(|file| known.contains(&file.hash) && !clashing.contains(&file.path))
                    .collect()
            }
            _ => Vec::new(),
        };
        let hashes: HashSet<ContentHash> = candidates.iter().map(|file| file.hash).collect();
        let stored: HashSet<ContentHash> = stream::iter(hashes)
            .map(|hash| async move {
                let exists = register.store.exists(&keys::blob(project, &hash)).await;
                exists.unwrap_or(false).then_some(hash)
            })
            .buffer_unordered(PARALLEL_TRANSFERS)
            .filter_map(|hash| async move { hash })
            .collect()
            .await;
        for file in candidates.iter().filter(|file| stored.contains(&file.hash)) {
            if scan::refuse_links(&content, &file.path).is_err() {
                continue;
            }
            let native = file.path.to_native(&content);
            let unchanged = tokio::fs::symlink_metadata(&native).await.is_ok_and(|m| {
                m.len() == file.size && m.modified().is_ok_and(|modified| modified < started)
            });
            if unchanged && tokio::fs::remove_file(&native).await.is_ok() {
                step();
            }
        }
        let backup = tokio::task::spawn_blocking(move || -> io::Result<Option<Backup>> {
            remove_empty_folders(&dir);
            match dir.file_name().and_then(|name| name.to_str()) {
                Some(id) if dir.exists() => read_backup(id, dir.clone()).map(Some),
                _ => Ok(None),
            }
        });
        Ok(backup.await.map_err(io::Error::other)??)
    }

    /// Removes the backup again if nothing ended up in it.
    pub async fn discard_if_empty(&self) {
        if let Some(dir) = self.dir.clone() {
            let _ = tokio::task::spawn_blocking(move || remove_empty_folders(&dir)).await;
        }
    }
}

pub(in crate::versions) async fn remove_staging(root: &Path, project: ProjectId) -> Result<()> {
    match tokio::fs::remove_dir_all(staging_dir(root, project)).await {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

fn backups_dir(root: &Path) -> PathBuf {
    root.join(LOCAL_DIR).join("backups")
}

fn created_at(id: &str) -> Option<Timestamp> {
    let number = |range: std::ops::Range<usize>| id.get(range)?.parse::<i16>().ok();
    let time = civil::DateTime::new(
        number(0..4)?,
        number(5..7)? as i8,
        number(8..10)? as i8,
        number(11..13)? as i8,
        number(14..16)? as i8,
        number(17..19)? as i8,
        i32::from(number(20..23)?) * 1_000_000,
    )
    .ok()?;
    let time = Timestamp::from_utc(time)?;
    (self::id(time) == id).then_some(time)
}

/// A new folder named after the current time, unique even within the same millisecond.
async fn create_unique(backups: &Path) -> io::Result<PathBuf> {
    tokio::fs::create_dir_all(backups).await?;
    let mut time = Timestamp::now();
    loop {
        let dir = backups.join(id(time));
        match tokio::fs::create_dir(&dir).await {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                time = time.checked_add(Duration::from_millis(1)).unwrap_or(time);
            }
            Err(e) => return Err(e),
        }
    }
}

fn read_backup(id: &str, path: PathBuf) -> io::Result<Backup> {
    let (files, size) = files_in(&path)?;
    Ok(Backup {
        id: id.to_owned(),
        created_at: created_at(id).unwrap_or_default(),
        path,
        files,
        size,
    })
}

/// Every non-folder below `dir`, relative to it and sorted, and their total size.
fn files_in(dir: &Path) -> io::Result<(Vec<PathBuf>, u64)> {
    let mut files = Vec::new();
    let mut size = 0;
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder)? {
            let entry = entry?;
            let metadata = entry.metadata()?;
            if metadata.is_dir() {
                folders.push(entry.path());
            } else {
                size += metadata.len();
                let relative = entry.path().strip_prefix(dir).map(Path::to_path_buf);
                files.push(relative.map_err(io::Error::other)?);
            }
        }
    }
    files.sort();
    Ok((files, size))
}

/// Removes `dir` and the folders below it that hold no files. Links are not followed.
fn remove_empty_folders(dir: &Path) {
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                remove_empty_folders(&entry.path());
            }
        }
    }
    let _ = fs::remove_dir(dir);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_folders_are_named_after_the_utc_time_to_the_millisecond() {
        let near_midnight = Timestamp::from_unix(1_780_360_200, 123_456_789).unwrap();

        assert_eq!(id(near_midnight), "2026-06-02T00-30-00.123Z");
        let read = created_at("2026-06-02T00-30-00.123Z").unwrap();
        assert_eq!(
            read,
            Timestamp::from_unix(1_780_360_200, 123_000_000).unwrap()
        );
        assert_eq!(read.to_string(), "2026-06-02T00:30:00.123Z");
    }

    #[test]
    fn folders_that_are_not_named_like_a_backup_are_not_backups() {
        for name in [
            "2026-06-02T00-30-00.123456Z",
            "2026-06-02T00-30-00Z",
            "2026-6-2T0-30-00.123Z",
            "2026-06-02T24-00-00.000Z",
            "2026-02-30T00-00-00.000Z",
        ] {
            assert_eq!(created_at(name), None, "{name}");
        }
    }
}
