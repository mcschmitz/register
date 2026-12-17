use std::collections::{BTreeSet, HashSet};
use std::io;
use std::path::{Path, PathBuf};

use super::WorkingCopy;
use super::scanning::{scan_folder, unpublished_changes};
use crate::access::resolves_into_local_dir;
use crate::model::{ContentHash, FileEntry, RelPath, Version};
use crate::scan::{self, Diff, IgnoreRules, Problem, ScanCache};
use crate::store::Progress;
use crate::timestamp::Timestamp;
use crate::versions::applying::backups::{Backup, BackupDir, remove_staging};
use crate::versions::applying::plan::{self, Choice, Choices, ConflictNames, Plan, UpdatePlan};
use crate::versions::applying::{Target, step};
use crate::versions::state::StateFile;
use crate::versions::{
    PARALLEL_TRANSFERS, PublishOutcome, Result, VersionsError, same_name, state,
};

#[derive(Debug)]
pub struct Applied {
    /// The version now checked out.
    pub version: Version,
    pub plan: UpdatePlan,
    /// Local files whose content is not stored in the register and that were replaced or
    /// removed.
    pub backup: Option<Backup>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum RestoreOutcome {
    /// Published as a new version with `restored_from` set.
    Published(Version),
    /// The latest version already has this content, so nothing was published.
    AlreadyLatest,
    /// Someone published a version meanwhile. The folder holds the restored version, which is
    /// checked out; restore again to publish it on top.
    SomeonePublishedFirst,
}

#[derive(Debug)]
pub struct Restored {
    pub outcome: RestoreOutcome,
    pub plan: UpdatePlan,
    /// See [`Applied::backup`].
    pub backup: Option<Backup>,
}

/// What [`WorkingCopy::restore`] would do.
#[derive(Debug, PartialEq, Eq)]
pub struct RestorePlan {
    pub plan: UpdatePlan,
    /// False when the latest version already has this content, so nothing would be published.
    pub publishes: bool,
}

struct PreparedRestore {
    prepared: Prepared,
    latest: u64,
    /// The latest version, when it already has the restored content.
    already: Option<Version>,
}

pub(super) struct Prepared {
    pub from: Option<u64>,
    pub target: Version,
    pub folder: String,
    pub local: Vec<FileEntry>,
    pub known: HashSet<ContentHash>,
    pub plan: Plan,
    /// Hashes of the folder's files to keep once the version is checked out.
    pub cache: ScanCache,
}

impl Prepared {
    pub(super) fn update_plan(&self) -> UpdatePlan {
        UpdatePlan {
            from: self.from,
            to: self.target.number,
            changes: self.plan.changes.clone(),
            conflicts: self.plan.conflicts.clone(),
        }
    }
}

impl WorkingCopy {
    /// What [`update`](Self::update) to the latest version would do, without changing the
    /// folder.
    pub async fn preview_update(
        &mut self,
        choices: &Choices,
        rules: &IgnoreRules,
    ) -> Result<UpdatePlan> {
        self.resolve().await?;
        let latest =
            (self.register.latest(self.project).await?).ok_or(VersionsError::ProjectNotFound)?;
        Ok(self
            .plan_update(latest, choices, rules)
            .await?
            .update_plan())
    }

    /// Brings the folder to version `to`, normally the one a preview showed. Local changes
    /// stay; conflicts are settled by `choices`. Going back to an older version is a restore,
    /// so an older `to` is refused; the checked-out version itself changes nothing.
    pub async fn update(
        &mut self,
        to: u64,
        choices: &Choices,
        rules: &IgnoreRules,
        progress: Progress<'_>,
    ) -> Result<Applied> {
        self.resolve().await?;
        if let Some(current) = self.checked_out().filter(|current| current.number == to) {
            return Ok(Applied {
                version: current.clone(),
                plan: UpdatePlan {
                    from: Some(to),
                    to,
                    changes: Diff::default(),
                    conflicts: Vec::new(),
                },
                backup: None,
            });
        }
        let prepared = self.plan_update(to, choices, rules).await?;
        let version = prepared.target.clone();
        self.finish(prepared, version, progress).await
    }

    /// Fetches the latest version into a folder named after it, which must be missing, empty
    /// or hold only files of that version, as an interrupted download leaves it. A project
    /// whose folder is missing is downloaded again; nothing else on this computer changes.
    pub async fn download(
        &mut self,
        rules: &IgnoreRules,
        progress: Progress<'_>,
    ) -> Result<Applied> {
        self.resolve().await?;
        let again = self.folder_missing().await?;
        if self.checked_out().is_some() && !again {
            return Err(VersionsError::AlreadyDownloaded);
        }
        let latest =
            (self.register.latest(self.project).await?).ok_or(VersionsError::ProjectNotFound)?;
        let target = self.register.read_version(self.project, latest).await?;
        if target.deleted {
            return Err(VersionsError::InTrash);
        }
        let local = self.claim_folder(&target, rules).await?;
        if again {
            // Should the download stop part way, the new folder is one an interrupted download
            // left, not the old version with files removed.
            self.forget().await?;
        }
        let plan = self.plan(
            &target.name,
            &[],
            &local,
            Vec::new(),
            &target.files,
            &Choices::new(),
        )?;
        let prepared = Prepared {
            from: None,
            folder: target.name.clone(),
            known: hashes(&target.files).collect(),
            target: target.clone(),
            local,
            plan,
            cache: ScanCache::default(),
        };
        self.finish(prepared, target, progress).await
    }

    /// What [`restore`](Self::restore) would do, without changing the folder.
    pub async fn preview_restore(
        &mut self,
        number: u64,
        rules: &IgnoreRules,
    ) -> Result<RestorePlan> {
        self.resolve().await?;
        let restore = self.plan_restore(number, rules).await?;
        Ok(RestorePlan {
            plan: restore.prepared.update_plan(),
            publishes: restore.already.is_none(),
        })
    }

    /// Makes the folder match version `number` and publishes that as a new version with
    /// `restored_from` set. Works on top of a latest version that cannot be read, and on a
    /// project that is not on this computer. Local changes are replaced.
    pub async fn restore(
        &mut self,
        number: u64,
        message: &str,
        rules: &IgnoreRules,
        progress: Progress<'_>,
    ) -> Result<Restored> {
        self.resolve().await?;
        let PreparedRestore {
            prepared,
            latest,
            already,
        } = self.plan_restore(number, rules).await?;
        let source = prepared.target.clone();
        let record = already.clone().unwrap_or_else(|| source.clone());
        let new_version = if already.is_some() {
            None
        } else {
            let mut version = self.register.new_version(
                self.project,
                latest + 1,
                source.name,
                message,
                source.files,
            );
            version.restored_from = Some(number);
            self.register.check_record_size(&version)?;
            Some(version)
        };
        let applied = self.finish(prepared, record, progress).await?;
        let outcome = match new_version {
            None => RestoreOutcome::AlreadyLatest,
            Some(version) => match self.commit(version).await? {
                PublishOutcome::Published(version) => RestoreOutcome::Published(version),
                PublishOutcome::SomeonePublishedFirst => RestoreOutcome::SomeonePublishedFirst,
            },
        };
        Ok(Restored {
            outcome,
            plan: applied.plan,
            backup: applied.backup,
        })
    }

    /// Writes version `number` into `dest`, a folder outside any project that must be
    /// missing, empty or hold only files of that version. The copy is not a project.
    pub async fn open_copy(
        &self,
        number: u64,
        dest: &Path,
        progress: Progress<'_>,
    ) -> Result<Version> {
        let version = self.register.read_version(self.project, number).await?;
        if version.deleted {
            return Err(VersionsError::InTrash);
        }
        let in_use = || VersionsError::FolderInUse(dest.display().to_string());
        let present = match tokio::fs::symlink_metadata(dest).await {
            Ok(metadata) if !metadata.is_dir() => return Err(in_use()),
            Ok(_) => {
                let rules = IgnoreRules::default();
                let name = dest.display().to_string();
                let scan = scan_folder(dest.to_path_buf(), &name, &rules, ScanCache::default());
                only_files_of(&version, scan.await?).ok_or_else(in_use)?
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e.into()),
        };
        let names = ConflictNames {
            member: "",
            date: Timestamp::now().local_date(),
            exists: &|_| false,
        };
        plan::plan(
            &[],
            &[],
            Vec::new(),
            &version.files,
            &Choices::new(),
            &names,
        )
        .map_err(VersionsError::Blocked)?;
        let missing = (version.files.iter())
            .filter(|file| !present.contains(file))
            .map(|file| (file.hash, file.size, file.path.to_native(dest)));
        (self.register.store)
            .download_blobs(self.project, missing, PARALLEL_TRANSFERS, progress)
            .await?;
        Ok(version)
    }

    /// Removes the project's folder and staged content from this computer. With unpublished
    /// changes this is refused unless `discard_unpublished`; their content then stays in a
    /// backup, as does any file whose content is not confirmed as stored in the register.
    pub async fn free_up_space(
        &mut self,
        discard_unpublished: bool,
        rules: &IgnoreRules,
    ) -> Result<Option<Backup>> {
        self.resolve().await?;
        let base = self
            .checked_out()
            .ok_or(VersionsError::NotDownloaded)?
            .clone();
        let folder = self.state.as_ref().map(|state| state.folder.clone());
        let folder = folder.ok_or(VersionsError::NotDownloaded)?;
        let path = self.register.root.join(&folder);
        let mut kept = None;
        if tokio::fs::symlink_metadata(&path).await.is_ok() {
            let scan = self.scan(rules).await?;
            let unpublished =
                !unpublished_changes(&base.files, &scan).is_empty() || !scan.problems.is_empty();
            if unpublished && !discard_unpublished {
                return Err(VersionsError::UnpublishedChanges);
            }
            let mut backup = BackupDir::new(&self.register.root, &folder);
            let moved = match backup.folder().await {
                Ok(dest) => match scan::refuse_link(&path) {
                    Ok(()) => tokio::fs::rename(&path, dest).await,
                    Err(e) => Err(e),
                },
                Err(e) => Err(e),
            };
            if let Err(source) = moved {
                backup.discard_if_empty().await;
                return Err(VersionsError::cannot_change(folder, source));
            }
            step();
            let known = hashes(&base.files).collect();
            kept = (backup.settle(&self.register, self.project, &known)).await?;
        }
        remove_staging(&self.register.root, self.project).await?;
        self.state = None;
        self.save().await?;
        Ok(kept)
    }

    async fn plan_restore(&mut self, number: u64, rules: &IgnoreRules) -> Result<PreparedRestore> {
        let latest =
            (self.register.latest(self.project).await?).ok_or(VersionsError::ProjectNotFound)?;
        let source = self.register.read_version(self.project, number).await?;
        if source.deleted {
            return Err(VersionsError::InTrash);
        }
        if !self
            .register
            .all_stored(self.project, &source.files)
            .await?
        {
            return Err(VersionsError::MissingContent);
        }
        let current = match self.register.read_version(self.project, latest).await {
            Ok(current) => Some(current),
            Err(VersionsError::DamagedVersion { .. } | VersionsError::UnsupportedFormat { .. }) => {
                None
            }
            Err(e) => return Err(e),
        };
        let mut known: HashSet<ContentHash> = hashes(&source.files).collect();
        known.extend(current.iter().flat_map(|current| hashes(&current.files)));
        let (from, folder, local) = match self.checked_out().cloned() {
            Some(base) => {
                known.extend(hashes(&base.files));
                let rules = rules.keeping(source.files.iter().map(|file| &file.path));
                let scan = self.scan(&rules).await?;
                if !scan.problems.is_empty() {
                    return Err(VersionsError::Blocked(scan.problems));
                }
                let folder = self.state.as_ref().map(|s| s.folder.clone());
                let folder = folder.ok_or(VersionsError::NotDownloaded)?;
                (Some(base.number), folder, scan.files)
            }
            None => (
                None,
                source.name.clone(),
                self.claim_folder(&source, rules).await?,
            ),
        };
        let plan = self.plan(
            &folder,
            &local,
            &local,
            Vec::new(),
            &source.files,
            &Choices::new(),
        )?;
        let already = current.filter(|current| !current.deleted && current.files == source.files);
        Ok(PreparedRestore {
            prepared: Prepared {
                from,
                target: source,
                folder,
                local,
                known,
                plan,
                cache: ScanCache::default(),
            },
            latest,
            already,
        })
    }

    async fn plan_update(
        &mut self,
        to: u64,
        choices: &Choices,
        rules: &IgnoreRules,
    ) -> Result<Prepared> {
        let base = self
            .checked_out()
            .ok_or(VersionsError::NotDownloaded)?
            .clone();
        if to < base.number {
            return Err(VersionsError::OlderThanCheckedOut {
                to,
                checked_out: base.number,
            });
        }
        let target = self.register.read_version(self.project, to).await?;
        if target.deleted {
            return Err(VersionsError::InTrash);
        }
        let rules = rules.keeping(target.files.iter().map(|file| &file.path));
        let scan = self.scan(&rules).await?;
        let folder = self.state.as_ref().map(|state| state.folder.clone());
        let folder = folder.ok_or(VersionsError::NotDownloaded)?;
        let plan = self.plan(
            &folder,
            &base.files,
            &scan.files,
            scan.problems,
            &target.files,
            choices,
        )?;
        Ok(Prepared {
            from: Some(base.number),
            known: hashes(&base.files).chain(hashes(&target.files)).collect(),
            target,
            folder,
            local: scan.files,
            plan,
            cache: ScanCache::default(),
        })
    }

    pub(super) fn plan(
        &self,
        folder: &str,
        base: &[FileEntry],
        local: &[FileEntry],
        problems: Vec<Problem>,
        target: &[FileEntry],
        choices: &Choices,
    ) -> Result<Plan> {
        let root = self.register.root.join(folder);
        let names = ConflictNames {
            member: &self.register.author.name,
            date: Timestamp::now().local_date(),
            exists: &|path: &RelPath| path.to_native(&root).symlink_metadata().is_ok(),
        };
        plan::plan(base, local, problems, target, choices, &names).map_err(VersionsError::Blocked)
    }

    /// Carries out the plan, then records `version` as checked out. Local files the plan keeps
    /// at paths the version lacks are recorded as kept before anything moves, so that they stay
    /// listed whatever the ignore rules say, also after an interruption.
    pub(super) async fn finish(
        &mut self,
        mut prepared: Prepared,
        version: Version,
        progress: Progress<'_>,
    ) -> Result<Applied> {
        let kept: Vec<RelPath> = (prepared.plan.copies.iter().map(|(_, copy)| copy.clone()))
            .chain(
                (prepared.plan.conflicts.iter())
                    .filter(|c| c.mine.is_some() && c.theirs.is_none())
                    .filter(|c| c.choice != Choice::TakeTheirs)
                    .map(|c| c.path.clone()),
            )
            .collect();
        if !kept.is_empty() {
            let state = self.state.get_or_insert_with(|| StateFile {
                folder: prepared.folder.clone(),
                checked_out: None,
                publishing: None,
                cache: ScanCache::default(),
                kept: BTreeSet::new(),
                gone: false,
                seen: None,
            });
            state.kept.extend(kept);
            self.save().await?;
        }
        let target = Target {
            register: &self.register,
            project: self.project,
            folder: &prepared.folder,
            local: &prepared.local,
            known: &prepared.known,
        };
        let (backup, placed) = target.apply(&prepared.plan, progress).await?;
        // A version without files moves nothing in, so nothing else makes its folder. For any
        // other version a folder gone by now was renamed or moved meanwhile, and stays missing.
        if version.files.is_empty() {
            match tokio::fs::create_dir(self.register.root.join(&prepared.folder)).await {
                Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e.into()),
                _ => {}
            }
        }
        step();
        let mut cache = std::mem::take(&mut prepared.cache);
        cache.extend(placed);
        self.record_checked_out(&prepared.folder, version.clone(), cache)
            .await?;
        remove_staging(&self.register.root, self.project).await?;
        Ok(Applied {
            version,
            plan: prepared.update_plan(),
            backup,
        })
    }

    /// The folder a version of a project that is not on this computer goes into, and the
    /// files of that version already in it.
    async fn claim_folder(&self, version: &Version, rules: &IgnoreRules) -> Result<Vec<FileEntry>> {
        let name = &version.name;
        let Some(path) = self.unclaimed_folder(name).await? else {
            return Ok(Vec::new());
        };
        let rules = rules.keeping(version.files.iter().map(|file| &file.path));
        let scan = scan_folder(path, name, &rules, ScanCache::default()).await?;
        only_files_of(version, scan).ok_or_else(|| VersionsError::FolderInUse(name.clone()))
    }

    /// The folder `name` in the register when no other project or add claims it; `None` when
    /// there is nothing of that name.
    pub(super) async fn unclaimed_folder(&self, name: &str) -> Result<Option<PathBuf>> {
        let folders = state::folders(&self.register.root, Some(self.project)).await?;
        if folders.iter().any(|folder| same_name(folder, name)) {
            return Err(VersionsError::AlreadyAProject(name.to_owned()));
        }
        let path = self.register.root.join(name);
        if resolves_into_local_dir(&self.register.root, &path) {
            return Err(crate::versions::local_dir_name(name));
        }
        match tokio::fs::symlink_metadata(&path).await {
            Ok(metadata) if metadata.is_dir() => Ok(Some(path)),
            Ok(_) => Err(VersionsError::FolderInUse(name.to_owned())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
}

fn only_files_of(version: &Version, scan: crate::scan::Scan) -> Option<Vec<FileEntry>> {
    let foreign = (scan.files.iter()).any(|file| {
        (version.files)
            .binary_search_by(|entry| entry.path.cmp(&file.path))
            .map_or(true, |index| version.files[index] != *file)
    });
    (scan.problems.is_empty() && !foreign).then_some(scan.files)
}

pub(super) fn hashes(files: &[FileEntry]) -> impl Iterator<Item = ContentHash> + '_ {
    files.iter().map(|file| file.hash)
}
