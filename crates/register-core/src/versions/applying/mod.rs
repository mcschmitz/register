//! Carries out a plan without destroying local content that is not stored in the register.
//! Every local file is only ever renamed: aside into a backup, or to a conflict name. A
//! backed-up file is deleted only once its content is confirmed as stored.

pub(super) mod backups;
pub(super) mod plan;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use unicode_normalization::UnicodeNormalization;

use super::{PARALLEL_TRANSFERS, Register, Result, VersionsError};
use crate::access::LOCAL_DIR;
use crate::model::{ContentHash, FileEntry, ProjectId, RelPath};
use crate::scan::{self, LinkOnTheWay, ScanCache};
use crate::store::{DOWNLOAD_TEMP_PREFIX, Progress, Transferred};
use backups::BackupDir;
pub use backups::{Backup, Staged};
use plan::Plan;
pub use plan::{Choice, Choices, Conflict, UpdatePlan};

/// One project folder and what is known about the content it may lose.
pub(super) struct Target<'a> {
    pub register: &'a Register,
    pub project: ProjectId,
    /// The folder's name inside the register.
    pub folder: &'a str,
    /// The scanned files, whose content is copied rather than downloaded where it is needed.
    pub local: &'a [FileEntry],
    /// Content from these versions may be deleted once its blob is confirmed to exist.
    pub known: &'a HashSet<ContentHash>,
}

impl Target<'_> {
    /// Fetches all content first, then moves local files aside, then moves the new files into
    /// place. A file that cannot be moved aside undoes the moves before it, so a file held open
    /// by another program leaves the folder as it was. Also returns the hashes of the files it
    /// placed.
    pub async fn apply(
        &self,
        plan: &Plan,
        progress: Progress<'_>,
    ) -> Result<(Option<Backup>, ScanCache)> {
        let root = self.register.root.join(self.folder);
        let staging = self.stage(&root, &plan.writes, progress).await?;
        refuse_links_in(&root, plan).await?;
        let mut backup = BackupDir::new(&self.register.root, self.folder);
        self.move_aside(&root, plan, &mut backup).await?;
        let placed = self
            .place(&root, &plan.writes, &staging, &mut backup)
            .await?;
        let written: Vec<RelPath> = plan.writes.iter().map(|w| w.path.clone()).collect();
        let removed: Vec<RelPath> = plan
            .changes
            .removed
            .iter()
            .map(|r| r.path.clone())
            .collect();
        let tidy_root = root.clone();
        let tidied = tokio::task::spawn_blocking(move || {
            match_folder_case(&tidy_root, &written)?;
            remove_emptied_folders(&tidy_root, &removed);
            Ok::<_, (RelPath, io::Error)>(())
        });
        let tidied = tidied.await.map_err(io::Error::other)?;
        tidied.map_err(|(path, source)| self.cannot_change(&path, source))?;
        step();
        let backup = (backup.settle(self.register, self.project, self.known)).await?;
        Ok((backup, placed))
    }

    /// Puts every needed content in the project's staging folder, verified: reusing what an
    /// interrupted run left there, copying local files or downloading.
    async fn stage(
        &self,
        root: &Path,
        writes: &[FileEntry],
        progress: Progress<'_>,
    ) -> Result<PathBuf> {
        let staging = staging_dir(&self.register.root, self.project);
        if writes.is_empty() {
            return Ok(staging);
        }
        tokio::fs::create_dir_all(&staging).await?;
        let needed: BTreeMap<ContentHash, u64> = writes.iter().map(|w| (w.hash, w.size)).collect();
        let mut downloads = Vec::new();
        for (hash, size) in needed {
            let dest = staging.join(hash.to_string());
            let leftover = tokio::fs::symlink_metadata(&dest)
                .await
                .is_ok_and(|m| m.is_file() && m.len() == size);
            let mut ready = false;
            if leftover {
                let staged = dest.clone();
                ready = tokio::task::spawn_blocking(move || holds(&staged, hash))
                    .await
                    .map_err(io::Error::other)?;
            }
            if !ready && let Some(file) = self.local.iter().find(|file| file.hash == hash) {
                let (root, path, copy) = (root.to_path_buf(), file.path.clone(), dest.clone());
                ready =
                    tokio::task::spawn_blocking(move || match scan::open_inside(&root, &path) {
                        Ok(input) => copy_verified(input, &copy, hash),
                        Err(e) if LinkOnTheWay::in_error(&e).is_some() => Err(e),
                        Err(_) => Ok(false),
                    })
                    .await
                    .map_err(io::Error::other)??;
            }
            if ready {
                progress(Transferred {
                    bytes: size,
                    files: 1,
                });
                step();
            } else {
                downloads.push((hash, size, dest));
            }
        }
        (self.register.store)
            .download_blobs(self.project, downloads, PARALLEL_TRANSFERS, progress)
            .await?;
        step();
        Ok(staging)
    }

    async fn move_aside(&self, root: &Path, plan: &Plan, backup: &mut BackupDir) -> Result<()> {
        let renames = plan.copies.iter().map(|(from, to)| (from, Some(to)));
        let displaced = plan.displaced.iter().map(|path| (path, None));
        let mut moved = Vec::new();
        for (path, copy) in renames.chain(displaced) {
            let from = path.to_native(root);
            let to = match copy {
                Some(copy) => refuse_links(root, [path, copy])
                    .await
                    .map(|()| copy.to_native(root)),
                None => match refuse_links(root, [path]).await {
                    Ok(()) => backup.path_for(path).await,
                    Err(e) => Err(e),
                },
            };
            let outcome = match to {
                Ok(to) => move_new(&from, &to).await.map(|done| done.then_some(to)),
                Err(e) => Err(e),
            };
            match outcome {
                Ok(Some(to)) => {
                    moved.push(([Some(path), copy], from, to));
                    step();
                }
                Ok(None) => {}
                Err(source) => {
                    // A move back through a link that appeared meanwhile is left undone.
                    for (inside, from, to) in moved.iter().rev() {
                        let inside = refuse_links(root, inside.iter().flatten().copied()).await;
                        if inside.is_ok() && is_missing(from).await {
                            let _ = tokio::fs::rename(to, from).await;
                        }
                    }
                    backup.discard_if_empty().await;
                    return Err(self.cannot_change(path, source));
                }
            }
        }
        Ok(())
    }

    /// Moves staged content to its paths. Anything found at a path by then, such as an ignored
    /// file or one saved since the scan, goes into the backup first. Content is backdated before
    /// it is moved, so that its hash can be cached.
    async fn place(
        &self,
        root: &Path,
        writes: &[FileEntry],
        staging: &Path,
        backup: &mut BackupDir,
    ) -> Result<ScanCache> {
        let mut placed = ScanCache::default();
        let mut uses: HashMap<ContentHash, usize> = HashMap::new();
        for write in writes {
            *uses.entry(write.hash).or_default() += 1;
        }
        for write in writes {
            let dest = write.path.to_native(root);
            let staged = staging.join(write.hash.to_string());
            let left = uses.get_mut(&write.hash).map_or(0, |left| {
                *left -= 1;
                *left
            });
            let moved = async {
                refuse_links(root, [&write.path]).await?;
                if !is_missing(&dest).await {
                    move_new(&dest, &backup.path_for(&write.path).await?).await?;
                }
                let source = if left == 0 {
                    staged
                } else {
                    let copy = staging.join(format!("{}.{left}", write.hash));
                    tokio::fs::copy(&staged, &copy).await?;
                    copy
                };
                let to_backdate = source.clone();
                let backdated = tokio::task::spawn_blocking(move || scan::backdate(&to_backdate))
                    .await
                    .map_err(io::Error::other)?;
                refuse_links(root, [&write.path]).await?;
                match move_new(&source, &dest).await? {
                    true => Ok(backdated.ok()),
                    false => Err(io::Error::new(
                        io::ErrorKind::NotFound,
                        "the downloaded content is gone",
                    )),
                }
            };
            let backdated = moved
                .await
                .map_err(|source| self.cannot_change(&write.path, source))?;
            if let Some(backdated) = backdated {
                placed.insert_backdated(write.path.clone(), backdated, write.hash);
            }
            step();
        }
        Ok(placed)
    }

    fn cannot_change(&self, path: &RelPath, source: io::Error) -> VersionsError {
        VersionsError::cannot_change(format!("{}/{path}", self.folder), source)
    }
}

pub(super) const STAGING: &str = "staging";

pub(super) fn staging_dir(root: &Path, project: ProjectId) -> PathBuf {
    root.join(LOCAL_DIR).join(STAGING).join(project.to_string())
}

/// Refuses the whole plan before anything is moved, so that a link already there leaves the
/// folder as it was. Each move checks again for links that appear in the meantime.
async fn refuse_links_in(root: &Path, plan: &Plan) -> io::Result<()> {
    let copies = plan.copies.iter().flat_map(|(from, to)| [from, to]);
    let writes = plan.writes.iter().map(|write| &write.path);
    let paths: Vec<RelPath> = (copies.chain(&plan.displaced).chain(writes))
        .cloned()
        .collect();
    refuse_links(root, &paths).await
}

async fn refuse_links<'a>(
    root: &Path,
    paths: impl IntoIterator<Item = &'a RelPath>,
) -> io::Result<()> {
    let root = root.to_path_buf();
    let paths: Vec<RelPath> = paths.into_iter().cloned().collect();
    tokio::task::spawn_blocking(move || {
        (paths.iter()).try_for_each(|path| scan::refuse_links(&root, path))
    })
    .await
    .map_err(io::Error::other)?
}

/// Renames `from` to `to`, which must not exist yet, creating its folder. False when `from`
/// is gone.
async fn move_new(from: &Path, to: &Path) -> io::Result<bool> {
    if let Some(dir) = to.parent() {
        tokio::fs::create_dir_all(dir).await?;
    }
    let (source, dest) = (from.to_path_buf(), to.to_path_buf());
    let renamed = tokio::task::spawn_blocking(move || rename_new(&source, &dest))
        .await
        .map_err(io::Error::other)?;
    match renamed {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(e),
        Err(_) if is_missing(from).await => Ok(false),
        Err(e) => Err(e),
    }
}

/// Renames `from` to `to` unless something is at `to`. On Linux and macOS the system refuses
/// in the same step. On Windows, and on file systems that cannot refuse, `to` is checked first,
/// so a file another program saves there in the moment before the rename is replaced.
fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
    {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        use rustix::io::Errno;
        match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
            Ok(()) => return Ok(()),
            Err(e)
                if [Errno::INVAL, Errno::NOSYS, Errno::NOTSUP, Errno::OPNOTSUPP].contains(&e) => {}
            Err(e) => return Err(e.into()),
        }
    }
    match fs::symlink_metadata(to) {
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{} already exists", to.display()),
        )),
        Err(e) if e.kind() == io::ErrorKind::NotFound => fs::rename(from, to),
        Err(e) => Err(e),
    }
}

async fn is_missing(path: &Path) -> bool {
    tokio::fs::symlink_metadata(path)
        .await
        .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
}

/// Whether `path` can be read and its content hashes to `hash`.
fn holds(path: &Path, hash: ContentHash) -> bool {
    let mut hasher = blake3::Hasher::new();
    fs::File::open(path)
        .and_then(|file| hasher.update_reader(file))
        .is_ok_and(|hasher| ContentHash::from(hasher.finalize()) == hash)
}

/// Copies `input` to `dest` if its content hashes to `hash`. False when it cannot be read or
/// holds something else by now.
fn copy_verified(mut input: fs::File, dest: &Path, hash: ContentHash) -> io::Result<bool> {
    let dir = dest
        .parent()
        .ok_or_else(|| io::Error::other("staging file has no folder"))?;
    let mut builder = tempfile::Builder::new();
    builder.prefix(DOWNLOAD_TEMP_PREFIX);
    #[cfg(unix)]
    builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o666));
    let mut output = builder.tempfile_in(dir)?;
    let mut hasher = blake3::Hasher::new();
    let mut buffer = vec![0; 1024 * 1024];
    loop {
        let read = match input.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Ok(false),
        };
        hasher.update(&buffer[..read]);
        output.write_all(&buffer[..read])?;
    }
    if ContentHash::from(hasher.finalize()) != hash {
        return Ok(false);
    }
    output.as_file().sync_all()?;
    output.persist(dest).map_err(|e| e.error)?;
    Ok(true)
}

/// On macOS and Windows a folder that already existed keeps its spelling when files are
/// written into it under another, so a version that only changed a folder's case is applied
/// by renaming the folder.
fn match_folder_case(root: &Path, written: &[RelPath]) -> Result<(), (RelPath, io::Error)> {
    let folders: BTreeSet<&str> = written
        .iter()
        .flat_map(|path| {
            let full = path.as_str();
            full.match_indices('/').map(move |(end, _)| &full[..end])
        })
        .collect();
    for folder in folders {
        let Ok(path) = RelPath::new(folder) else {
            continue;
        };
        let (parent, wanted) = match folder.rsplit_once('/') {
            Some((parent, name)) => (RelPath::new(parent).ok(), name),
            None => (None, folder),
        };
        let parent = parent.map_or_else(|| root.to_path_buf(), |parent| parent.to_native(root));
        let fail = |source| (path.clone(), source);
        scan::refuse_links(root, &path).map_err(fail)?;
        let names: Vec<String> = fs::read_dir(&parent)
            .map_err(fail)?
            .filter_map(|entry| Some(entry.ok()?.file_name().to_str()?.nfc().collect()))
            .collect();
        if names.iter().any(|name| name == wanted) {
            continue;
        }
        let lower = wanted.to_lowercase();
        let mut spelled = names.iter().filter(|name| name.to_lowercase() == lower);
        if let (Some(actual), None) = (spelled.next(), spelled.next()) {
            fs::rename(parent.join(actual), parent.join(wanted)).map_err(fail)?;
        }
    }
    Ok(())
}

/// Removes the folders that removing files left empty, up to the project folder.
fn remove_emptied_folders(root: &Path, removed: &[RelPath]) {
    for path in removed {
        if scan::refuse_links(root, path).is_err() {
            continue;
        }
        let mut folder = path.to_native(root);
        while folder.pop() && folder != root && fs::remove_dir(&folder).is_ok() {}
    }
}

#[cfg(test)]
thread_local! {
    /// Steps left before a simulated crash.
    pub(super) static CRASH_AFTER: std::cell::Cell<Option<usize>> =
        const { std::cell::Cell::new(None) };
    /// Runs at every step, as another program changing the folder meanwhile.
    pub(super) static AT_STEP: std::cell::RefCell<Option<Box<dyn FnMut()>>> =
        const { std::cell::RefCell::new(None) };
}

/// A point where the process could stop, leaving the disk for the next run to handle.
pub(super) fn step() {
    #[cfg(test)]
    CRASH_AFTER.with(|left| match left.get() {
        Some(0) => {
            left.set(None);
            panic!("simulated crash");
        }
        Some(n) => left.set(Some(n - 1)),
        None => {}
    });
    #[cfg(test)]
    AT_STEP.with_borrow_mut(|meanwhile| {
        if let Some(meanwhile) = meanwhile {
            meanwhile();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renaming_never_replaces_what_is_at_the_destination() {
        let dir = tempfile::tempdir().unwrap();
        let (from, to) = (dir.path().join("placed"), dir.path().join("saved"));
        fs::write(&from, "from the version").unwrap();
        fs::write(&to, "saved meanwhile").unwrap();

        let error = rename_new(&from, &to).unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&to).unwrap(), "saved meanwhile");
        assert_eq!(fs::read_to_string(&from).unwrap(), "from the version");
    }
}
