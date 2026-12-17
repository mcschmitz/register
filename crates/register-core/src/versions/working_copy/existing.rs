//! A folder with a project's name that is already in the register while the project is not on
//! this computer, as when someone joins with their own copy. It is read as the shared version
//! plus the person's own changes, and settled like an update from a version with no files: a
//! path both sides have with different content is a conflict, a file only in the shared version
//! is added, and a file only in the folder stays as an unshared change.
//!
//! A project's own folder that came back differing after it was missing is compared the same
//! way with the version on this computer, except that for the files it lacks the person says
//! whether they come back or stay removed.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, PoisonError};

use same_file::Handle;

use super::WorkingCopy;
use super::operations::{Applied, Prepared, hashes};
use super::scanning::{listing, scan_folder_watched};
use crate::access::resolves_into_local_dir;
use crate::model::{ContentHash, FileEntry, ProjectId, RelPath, Version};
use crate::scan::{self, Diff, IgnoreRules, Scan, ScanCache};
use crate::store::Progress;
use crate::versions::applying::plan::{Choices, UpdatePlan};
use crate::versions::state::StateFile;
use crate::versions::{
    Register, Result, VersionsError, local_dir_name, project_name, same_name, state,
};

/// What happens to the files a folder that came back lacks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Absent {
    /// They are written from the version again.
    BringBack,
    /// They were removed on purpose and stay removed, as an unshared change.
    KeepRemoved,
}

/// The person's answer for the files a folder that came back lacks, with the files they were
/// shown, so that it never applies to files they were not asked about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AbsentAnswer {
    pub choice: Absent,
    pub shown: BTreeSet<RelPath>,
}

/// The folder compared with a version of the project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderComparison {
    pub to: u64,
    /// The project's own folder, back after it was missing, compared with the version on this
    /// computer.
    pub returned: bool,
    /// Reading the folder that came back found it as it was, so it is the project's folder again
    /// and nothing needs choosing; using it changes nothing.
    pub reconnected: bool,
    /// Files with the same content on both sides.
    pub same: Vec<FileEntry>,
    /// Files only in the folder; they stay and become unshared changes.
    pub only_here: Vec<FileEntry>,
    /// Files only in the version. They are added, unless the folder came back and they are
    /// to stay removed.
    pub only_shared: Vec<FileEntry>,
    /// `changes.added` are the files only in the version that are written into the folder, and
    /// `changes.modified` the shared files that take a path the folder has with other content.
    /// Every path both sides have with different content is in `conflicts`. Nothing is removed.
    pub plan: UpdatePlan,
    /// Bytes and files of content the folder holds under no name, which is downloaded.
    pub download: (u64, u64),
    /// Whether any file in the folder holds content of the version, under any name, or, for a
    /// folder that came back, has the name of one of its files: that folder held the project.
    pub in_common: bool,
}

/// A comparison and what using the folder would do, for [`WorkingCopy::use_folder`].
pub struct FolderPlan {
    prepared: Prepared,
    comparison: FolderComparison,
    absent: Option<AbsentAnswer>,
    rules: IgnoreRules,
    dir: Arc<Handle>,
}

impl FolderPlan {
    pub fn comparison(&self) -> &FolderComparison {
        &self.comparison
    }

    /// The folder compared, directly in the register.
    pub fn folder(&self) -> &str {
        &self.prepared.folder
    }

    /// A digest of the files the comparison read in the folder.
    pub fn shown(&self) -> ContentHash {
        listing(&self.prepared.local)
    }
}

/// The folder a comparison reads and the version it compares it with.
struct Place {
    target: Version,
    folder: String,
    /// The project's own folder, compared with the version on this computer.
    own: bool,
}

impl Place {
    fn own(target: Version, folder: String) -> Self {
        Self {
            target,
            folder,
            own: true,
        }
    }
}

struct Answers<'a> {
    choices: &'a Choices,
    absent: Option<AbsentAnswer>,
}

impl WorkingCopy {
    /// Reads every file of the folder named after version `to` (the latest when `None`) and
    /// compares it with that version, changing nothing. For a project whose folder came back
    /// (see [`folder_returned`](Self::folder_returned)) it compares that folder with the
    /// checked-out version instead; `to`, when given, must be that version, and `absent` settles
    /// the files the folder lacks, refused with [`VersionsError::AbsentChanged`] unless they are
    /// the ones it names. `on_file` gets the size of each file read; once `stop` is set the
    /// comparison ends with [`VersionsError::Cancelled`]. Files a scan cannot take block it, as
    /// they would block sharing. A choice for a path that does not differ is refused with
    /// [`VersionsError::NotCompared`]. `rules` are those of the folder once it holds the
    /// version; they never hide the version's own paths.
    pub async fn compare_folder(
        &mut self,
        to: Option<u64>,
        choices: &Choices,
        absent: Option<AbsentAnswer>,
        rules: &IgnoreRules,
        on_file: &(dyn Fn(u64) + Sync),
        stop: Arc<AtomicBool>,
    ) -> Result<FolderPlan> {
        self.resolve().await?;
        let returned = self.folder_returned().await?;
        let place = match (self.checked_out(), &self.state) {
            (Some(base), Some(state)) if returned => {
                if to.is_some_and(|to| to != base.number) {
                    return Err(VersionsError::ComparedWithOtherVersion);
                }
                Place::own(base.clone(), state.folder.clone())
            }
            (Some(_), _) => return Err(VersionsError::AlreadyDownloaded),
            (None, _) => {
                let to = match to {
                    Some(to) => to,
                    None => (self.register.latest(self.project).await?)
                        .ok_or(VersionsError::ProjectNotFound)?,
                };
                let target = self.register.read_version(self.project, to).await?;
                if target.deleted {
                    return Err(VersionsError::InTrash);
                }
                let name = target.name.clone();
                (self.unclaimed_folder(&name).await?)
                    .ok_or_else(|| VersionsError::FolderNotFound(name.clone()))?;
                Place {
                    target,
                    folder: name,
                    own: false,
                }
            }
        };
        let answers = Answers { choices, absent };
        self.compare_at(place, answers, rules, on_file, stop).await
    }

    /// Like [`compare_folder`](Self::compare_folder) for a project whose folder is missing,
    /// comparing `folder`, another folder directly in the register, with the checked-out
    /// version: the project's folder under a new name. Using it makes the record point at
    /// `folder`. A folder another project or add claims, or named like another project, is
    /// refused.
    pub async fn compare_renamed(
        &mut self,
        folder: &str,
        choices: &Choices,
        absent: Option<AbsentAnswer>,
        rules: &IgnoreRules,
        on_file: &(dyn Fn(u64) + Sync),
        stop: Arc<AtomicBool>,
    ) -> Result<FolderPlan> {
        self.resolve().await?;
        let named = self
            .state
            .as_ref()
            .is_some_and(|state| state.folder == folder);
        if named && self.folder_returned().await? {
            // Already claimed by an earlier use of it that did not finish.
            return (self.compare_folder(None, choices, absent, rules, on_file, stop)).await;
        }
        if !self.folder_missing().await? {
            return Err(VersionsError::FolderNotMissing);
        }
        let base = self
            .checked_out()
            .ok_or(VersionsError::NotDownloaded)?
            .clone();
        let name = project_name(folder)?;
        let root = &self.register.root;
        let path = root.join(folder);
        if resolves_into_local_dir(root, &path) {
            return Err(local_dir_name(folder));
        }
        scan::refuse_link(&path)?;
        if !(tokio::fs::symlink_metadata(&path).await).is_ok_and(|m| m.is_dir()) {
            return Err(VersionsError::FolderNotFound(folder.to_owned()));
        }
        self.refuse_claimed(&name).await?;
        let place = Place::own(base, folder.to_owned());
        let answers = Answers { choices, absent };
        self.compare_at(place, answers, rules, on_file, stop).await
    }

    /// Compares `place` with its version. A project's own folder that metadata alone, or else
    /// reading it, shows as it was is taken as the project's folder at once.
    async fn compare_at(
        &mut self,
        place: Place,
        answers: Answers<'_>,
        rules: &IgnoreRules,
        on_file: &(dyn Fn(u64) + Sync),
        stop: Arc<AtomicBool>,
    ) -> Result<FolderPlan> {
        let Place {
            target,
            folder,
            own,
        } = place;
        let path = self.register.root.join(&folder);
        let dir = open_folder(&path, &folder)?;
        let stopped = stop.clone();
        let kept = self.kept();
        let rules = (rules.keeping(target.files.iter().map(|file| &file.path))).keeping(&kept);
        // The saved hashes are for the record's folder; another folder is read.
        let known = match own && !self.renames_to(&folder) {
            true => self.known_as_it_was(path.clone(), &folder, &rules).await?,
            false => None,
        };
        let cache = self.register.take_compared(self.project, &folder, &dir);
        let read_all = known.is_none();
        let scan = match known {
            Some(files) => Scan {
                files,
                problems: Vec::new(),
                cache: self.cache(),
            },
            None => {
                let scan = scan_folder_watched(path, &folder, &rules, cache, on_file, stop);
                scan.await?
            }
        };
        if !scan.problems.is_empty() {
            return Err(VersionsError::Blocked(scan.problems));
        }
        let here: HashSet<&RelPath> = scan.files.iter().map(|file| &file.path).collect();
        let lacking: BTreeSet<RelPath> = (target.files.iter())
            .filter(|file| !here.contains(&file.path))
            .map(|file| file.path.clone())
            .collect();
        if own && (answers.absent.as_ref()).is_some_and(|absent| absent.shown != lacking) {
            return Err(VersionsError::AbsentChanged);
        }
        let choices = answers.choices;
        let bring_back = (answers.absent.as_ref())
            .is_some_and(|absent| absent.choice == Absent::BringBack && !lacking.is_empty());
        // Answers that change the folder are applied by using it, never skipped by connecting.
        let reconnected = own
            && self.connects
            && !bring_back
            && choices.is_empty()
            && self.as_it_was(&scan.files);
        let mut plan = self.plan(
            &folder,
            &[],
            &scan.files,
            Vec::new(),
            &target.files,
            choices,
        )?;
        if own
            && (answers.absent.as_ref()).is_some_and(|absent| absent.choice == Absent::KeepRemoved)
        {
            // Planned as if they came back, so that their names stay taken for conflict copies
            // and block names that clash with them.
            plan.leave_out(&lacking);
        }
        let conflicts: Vec<&RelPath> = plan.conflicts.iter().map(|c| &c.path).collect();
        if let Some(stray) = choices.keys().find(|path| !conflicts.contains(path)) {
            return Err(VersionsError::NotCompared(stray.clone()));
        }
        if stopped.load(Ordering::Relaxed) {
            return Err(VersionsError::Cancelled);
        }
        if reconnected {
            let read = Read {
                dir: &dir,
                rules: &rules,
                files: &scan.files,
                cache: &scan.cache,
                stop: stopped,
            };
            self.reconnect_compared(&folder, read).await?;
        }
        let prepared = Prepared {
            from: None,
            known: hashes(&target.files).collect(),
            folder,
            local: scan.files,
            plan,
            cache: scan.cache,
            target,
        };
        if read_all && !reconnected {
            self.register.keep_compared(Compared {
                project: self.project,
                folder: prepared.folder.clone(),
                dir: dir.clone(),
                cache: prepared.cache.clone(),
            });
        }
        let mut comparison = compare(&prepared, own);
        comparison.reconnected = reconnected;
        Ok(FolderPlan {
            prepared,
            comparison,
            absent: answers.absent,
            rules,
            dir,
        })
    }

    async fn reconnect_compared(&mut self, folder: &str, read: Read<'_>) -> Result<()> {
        let (cache, seen) = (read.cache.clone(), Some(listing(read.files)));
        if self.renames_to(folder) {
            self.take_folder_name(folder, read, |state| {
                state.gone = false;
                (state.cache, state.seen) = (cache, seen);
            })
            .await?;
            self.register.forget_compared(self.project);
        } else {
            if let Some(state) = self.state.as_mut() {
                (state.cache, state.seen) = (cache, seen);
            }
            self.reconnect().await;
        }
        Ok(())
    }

    /// Makes the compared folder the project's folder at the compared version: writes the
    /// shared files it lacks, settles the conflicts as chosen, and only then records the version
    /// as on this computer. `folder` comes from [`compare_folder`](Self::compare_folder) on this
    /// working copy. Local files that make way go to a backup unless their content is stored.
    pub async fn use_folder(
        &mut self,
        folder: FolderPlan,
        progress: Progress<'_>,
    ) -> Result<Applied> {
        let comparison = &folder.comparison;
        if comparison.reconnected {
            return Ok(Applied {
                version: folder.prepared.target.clone(),
                plan: UpdatePlan {
                    from: Some(comparison.to),
                    to: comparison.to,
                    changes: Diff::default(),
                    conflicts: Vec::new(),
                },
                backup: None,
            });
        }
        if comparison.returned && !comparison.only_shared.is_empty() && folder.absent.is_none() {
            return Err(VersionsError::AbsentNotChosen);
        }
        let name = folder.prepared.folder.clone();
        if self.renames_to(&name) {
            // Claimed before anything in it changes; an interruption leaves it to be compared.
            let read = Read {
                dir: &folder.dir,
                rules: &folder.rules,
                files: &folder.prepared.local,
                cache: &folder.prepared.cache,
                stop: Arc::default(),
            };
            self.take_folder_name(&name, read, |state| {
                state.gone = true;
                (state.cache, state.seen) = (ScanCache::default(), None);
            })
            .await?;
        }
        let version = folder.prepared.target.clone();
        let applied = self.finish(folder.prepared, version, progress).await?;
        self.register.forget_compared(self.project);
        Ok(applied)
    }
}

/// What a comparison read in a folder, to find it still the same before it is claimed.
struct Read<'a> {
    dir: &'a Handle,
    rules: &'a IgnoreRules,
    files: &'a [FileEntry],
    cache: &'a ScanCache,
    stop: Arc<AtomicBool>,
}

/// Hashes a comparison read in a folder, kept for using it.
#[derive(Debug)]
pub(in crate::versions) struct Compared {
    project: ProjectId,
    folder: String,
    /// The folder read, held open so that a folder put in its place is never taken for it.
    dir: Arc<Handle>,
    cache: ScanCache,
}

#[cfg(test)]
thread_local! {
    /// Runs as a claim is about to wait for the claim lock.
    pub(super) static CLAIM_WAIT: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
    /// Runs once a claim has read the folder again, as a stop arriving just then.
    pub(super) static CLAIM_READ: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}

fn open_folder(path: &Path, folder: &str) -> Result<Arc<Handle>> {
    match Handle::from_path(path) {
        Ok(dir) => Ok(Arc::new(dir)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            Err(VersionsError::FolderNotFound(folder.to_owned()))
        }
        Err(e) => Err(e.into()),
    }
}

impl WorkingCopy {
    /// Whether `folder` is another folder than the one the project's record names.
    fn renames_to(&self, folder: &str) -> bool {
        self.state
            .as_ref()
            .is_some_and(|state| state.folder != folder)
    }

    /// Refuses `folder` when another project's record or an add claims it, or another project
    /// has its name.
    async fn refuse_claimed(&self, folder: &str) -> Result<()> {
        let claimed = state::folders(&self.register.root, Some(self.project)).await?;
        if claimed.iter().any(|claimed| same_name(claimed, folder)) {
            return Err(VersionsError::AlreadyAProject(folder.to_owned()));
        }
        (self.register)
            .refuse_taken_name(folder, Some(self.project))
            .await
    }

    /// Points the project's record at `folder`, changed by `update`, while no other project or
    /// add can claim it: only once nothing claims it by then, it was not stopped, and it still
    /// holds what the comparison `read`. The record stays as it was unless it is saved.
    async fn take_folder_name(
        &mut self,
        folder: &str,
        read: Read<'_>,
        update: impl FnOnce(&mut StateFile),
    ) -> Result<()> {
        #[cfg(test)]
        CLAIM_WAIT.with_borrow_mut(|wait| wait.take().map(|wait| wait()));
        let _claims = self.register.lock_claims().await;
        self.refuse_claimed(folder).await?;
        let stopped = || read.stop.load(Ordering::Relaxed);
        if stopped() {
            return Err(VersionsError::Cancelled);
        }
        let changed = || VersionsError::ChangedSinceCompared(folder.to_owned());
        let path = self.register.root.join(folder);
        let same_folder = || match open_folder(&path, folder) {
            Ok(dir) => Ok(*dir == *read.dir),
            Err(VersionsError::FolderNotFound(_)) => Ok(false),
            Err(e) => Err(e),
        };
        if !same_folder()? {
            return Err(changed());
        }
        let (cache, stop) = (read.cache.clone(), read.stop.clone());
        let now = scan_folder_watched(path.clone(), folder, read.rules, cache, &|_| {}, stop);
        let now = now.await?;
        #[cfg(test)]
        CLAIM_READ.with_borrow_mut(|read| read.take().map(|read| read()));
        if stopped() {
            return Err(VersionsError::Cancelled);
        }
        if !now.problems.is_empty() || now.files != read.files {
            return Err(changed());
        }
        if !same_folder()? {
            return Err(changed());
        }
        if !self.folder_missing().await? {
            return Err(VersionsError::FolderNotMissing);
        }
        let before = self.state.clone();
        if let Some(state) = self.state.as_mut() {
            state.folder = folder.to_owned();
            update(state);
        }
        if let Err(e) = self.save().await {
            self.state = before;
            return Err(e);
        }
        Ok(())
    }
}

impl Register {
    /// Takes the last comparison's hashes: for reading `folder` for `project` again, if they
    /// are of that folder and `dir` is still the folder they were read from.
    fn take_compared(&self, project: ProjectId, folder: &str, dir: &Handle) -> ScanCache {
        let mut compared = self.compared.lock().unwrap_or_else(PoisonError::into_inner);
        (compared.take())
            .filter(|c| c.project == project && c.folder == folder && *c.dir == *dir)
            .map(|compared| compared.cache)
            .unwrap_or_default()
    }

    fn keep_compared(&self, kept: Compared) {
        let mut compared = self.compared.lock().unwrap_or_else(PoisonError::into_inner);
        *compared = Some(kept);
    }

    pub(super) fn forget_compared(&self, project: ProjectId) {
        let mut compared = self.compared.lock().unwrap_or_else(PoisonError::into_inner);
        if compared.as_ref().is_some_and(|c| c.project == project) {
            *compared = None;
        }
    }
}

fn compare(prepared: &Prepared, returned: bool) -> FolderComparison {
    let target: &Version = &prepared.target;
    let shared: BTreeMap<&RelPath, ContentHash> = (target.files.iter())
        .map(|file| (&file.path, file.hash))
        .collect();
    let (mut same, mut only_here) = (Vec::new(), Vec::new());
    for file in &prepared.local {
        match shared.get(&file.path) {
            Some(hash) if *hash == file.hash => same.push(file.clone()),
            Some(_) => {}
            None => only_here.push(file.clone()),
        }
    }
    let local: HashSet<&RelPath> = prepared.local.iter().map(|file| &file.path).collect();
    let only_shared = (target.files.iter())
        .filter(|file| !local.contains(&file.path))
        .cloned()
        .collect();
    let here: HashSet<ContentHash> = hashes(&prepared.local).collect();
    let mut fetched = HashSet::new();
    let download = (prepared.plan.writes.iter())
        .filter(|write| !here.contains(&write.hash) && fetched.insert(write.hash))
        .fold((0, 0), |(bytes, files), write| {
            (bytes + write.size, files + 1)
        });
    FolderComparison {
        to: target.number,
        returned,
        reconnected: false,
        same,
        only_here,
        only_shared,
        plan: prepared.update_plan(),
        download,
        in_common: (target.files.iter())
            .any(|file| here.contains(&file.hash) || (returned && local.contains(&file.path))),
    }
}
