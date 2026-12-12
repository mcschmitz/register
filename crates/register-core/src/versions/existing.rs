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
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, PoisonError};

use super::operations::{Applied, Prepared, hashes};
use super::plan::{Choices, UpdatePlan};
use super::working_copy::{listing, scan_folder_watched};
use super::{Register, Result, VersionsError, WorkingCopy};
use crate::model::{ContentHash, FileEntry, ProjectId, RelPath, Version};
use crate::scan::{Diff, IgnoreRules, ScanCache};
use crate::store::Progress;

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
}

impl FolderPlan {
    pub fn comparison(&self) -> &FolderComparison {
        &self.comparison
    }
}

impl WorkingCopy {
    /// Reads every file of the folder named after version `to` (the latest when `None`) and
    /// compares it with that version, changing nothing. For a project whose folder came back
    /// (see [`folder_returned`](Self::folder_returned)) it reads that folder and compares it
    /// with the checked-out version instead; `to`, when given, must be that version, and
    /// `absent` settles the files the folder lacks, refused with
    /// [`VersionsError::AbsentChanged`] unless they are the ones it names. `on_file` gets the size of each file
    /// read; once `stop` is set the comparison ends with [`VersionsError::Cancelled`]. Files a
    /// scan cannot take block it, as they would block sharing. A choice for a path that does not
    /// differ is refused with [`VersionsError::NotCompared`]. `rules` are those of the folder
    /// once it holds the version; they never hide the version's own paths.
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
        let (target, folder, path) = match (self.checked_out(), &self.state) {
            (Some(base), Some(state)) if returned => {
                if to.is_some_and(|to| to != base.number) {
                    return Err(VersionsError::ComparedWithOtherVersion);
                }
                let path = self.register.root.join(&state.folder);
                (base.clone(), state.folder.clone(), path)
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
                let path = (self.unclaimed_folder(&name).await?)
                    .ok_or_else(|| VersionsError::FolderNotFound(name.clone()))?;
                (target, name, path)
            }
        };
        let cache = self.register.compared_cache(self.project);
        let kept = self.kept();
        let rules = (rules.keeping(target.files.iter().map(|file| &file.path))).keeping(&kept);
        let scan = scan_folder_watched(path, &folder, &rules, cache, on_file, stop).await?;
        self.register
            .keep_compared_cache(self.project, Some(scan.cache.clone()));
        if !scan.problems.is_empty() {
            return Err(VersionsError::Blocked(scan.problems));
        }
        let reconnected = returned && self.as_it_was(&scan.files);
        if reconnected {
            if let Some(state) = self.state.as_mut() {
                state.cache = scan.cache.clone();
                state.seen = Some(listing(&scan.files));
            }
            self.reconnect().await;
        }
        let here: HashSet<&RelPath> = scan.files.iter().map(|file| &file.path).collect();
        let lacking: BTreeSet<RelPath> = (target.files.iter())
            .filter(|file| !here.contains(&file.path))
            .map(|file| file.path.clone())
            .collect();
        if returned
            && absent
                .as_ref()
                .is_some_and(|absent| absent.shown != lacking)
        {
            return Err(VersionsError::AbsentChanged);
        }
        let keep_removed = returned
            && (absent.as_ref()).is_some_and(|absent| absent.choice == Absent::KeepRemoved);
        if keep_removed {
            // Names that clash with a file kept removed block as they would if it came back.
            self.plan(
                &folder,
                &[],
                &scan.files,
                Vec::new(),
                &target.files,
                choices,
            )?;
        }
        let written: Vec<FileEntry> = (target.files.iter())
            .filter(|file| !keep_removed || here.contains(&file.path))
            .cloned()
            .collect();
        let plan = self.plan(&folder, &[], &scan.files, Vec::new(), &written, choices)?;
        let conflicts: Vec<&RelPath> = plan.conflicts.iter().map(|c| &c.path).collect();
        if let Some(stray) = choices.keys().find(|path| !conflicts.contains(path)) {
            return Err(VersionsError::NotCompared(stray.clone()));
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
        let mut comparison = compare(&prepared, returned);
        comparison.reconnected = reconnected;
        Ok(FolderPlan {
            prepared,
            comparison,
            absent,
        })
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
        let version = folder.prepared.target.clone();
        let applied = self.finish(folder.prepared, version, progress).await?;
        self.register.keep_compared_cache(self.project, None);
        Ok(applied)
    }
}

impl Register {
    pub(super) fn compared_cache(&self, project: ProjectId) -> ScanCache {
        let compared = self.compared.lock().unwrap_or_else(PoisonError::into_inner);
        compared.get(&project).cloned().unwrap_or_default()
    }

    pub(super) fn keep_compared_cache(&self, project: ProjectId, cache: Option<ScanCache>) {
        let mut compared = self.compared.lock().unwrap_or_else(PoisonError::into_inner);
        match cache {
            Some(cache) => compared.insert(project, cache),
            None => compared.remove(&project),
        };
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
