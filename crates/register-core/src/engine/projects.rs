use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, MutexGuard, PoisonError};

use futures::{StreamExt, TryStreamExt, stream};
use unicode_normalization::UnicodeNormalization;

use super::activity::{Activity, ProjectActivity};
use super::progress::{OnProgress, Phase, Progress, Reporter};
use super::view::{
    AddingProject, Applied, BackupInfo, ChangePreview, ComparedFile, Conflict, ConflictChoice,
    FileChange, FileProblem, FolderComparison, LiveSetInfo, NewFolder, ProjectDetail, ProjectList,
    ProjectStatus, ProjectSummary, Restored, Settled, SharePreview, StagedContent,
    UnreadableProject, UnreadableVersion, VersionInfo, totals,
};
use super::{Error, Register, Result};
use crate::access::{LOCAL_DIR, names_local_dir, resolves_into_local_dir};
use crate::maintenance;
use crate::model::{FileEntry, ProjectId, RelPath, Version};
use crate::profile::{self, Profile};
use crate::scan::{self, Diff, IgnoreRules, ScanCache, diff};
use crate::store::{Transferred, keys};
use crate::timestamp::Timestamp;
use crate::versions::{
    Choices, HistoryEntry, ProjectState, PublishOutcome, RestoreOutcome, Status, UpdatePlan,
    VersionsError, WorkingCopy,
};

const PARALLEL_PROJECTS: usize = 8;

impl Register {
    /// Every project, including those in the trash, with its state on this computer.
    pub async fn projects(&self) -> Result<ProjectList> {
        let list = self.versions.projects().await?;
        let working = &self.others_working().await?;
        // Owned ids keep the future `Send`, so applications can run it on any thread.
        let ids: Vec<ProjectId> = list.projects.iter().map(|project| project.id).collect();
        let projects = stream::iter(ids)
            .map(|id| async move {
                let mut copy = self.versions.working_copy(id).await?;
                let mut summary = self.summary(&mut copy).await?.0;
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
            adding: self.adding().await?,
        })
    }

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

    pub async fn project(&self, project: ProjectId) -> Result<ProjectDetail> {
        let (mut summary, status) = {
            let mut copy = self.versions.working_copy(project).await?;
            self.summary(&mut copy).await?
        };
        let mut versions = Vec::new();
        let mut unreadable_versions = Vec::new();
        for entry in self.versions.history(project).await?.into_iter().rev() {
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
        summary.activity = activity_of(&self.others_working().await?, project);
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
        let list = self.versions.projects().await?;
        let mut taken: Vec<String> = list.projects.iter().map(|p| p.name.clone()).collect();
        taken.extend(self.versions.claimed_folders(None).await?);
        for project in &list.unreadable {
            let folder = self.versions.working_copy(project.id).await?.folder();
            let name = folder.as_deref().and_then(Path::file_name);
            taken.extend(name.and_then(|name| name.to_str()).map(str::to_owned));
        }
        self.folders_apart_from(taken, None).await
    }

    /// Folders directly inside the register that `project`, whose folder is missing, could use
    /// under their own name: neither another project's on this computer nor being added, nor
    /// named like another project. Those holding the project's files come first.
    pub async fn folders_for(&self, project: ProjectId) -> Result<Vec<NewFolder>> {
        let list = self.versions.projects().await?;
        let mut taken: Vec<String> = (list.projects.iter())
            .filter(|other| other.id != project && !other.trashed)
            .map(|other| other.name.clone())
            .collect();
        taken.extend(self.versions.claimed_folders(Some(project)).await?);
        let mut folders = self.folders_apart_from(taken, Some(project)).await?;
        folders.sort_by_key(|folder| folder.missing_project_id != Some(project));
        Ok(folders)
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

    pub async fn preview_add(&self, folder: &str) -> Result<SharePreview> {
        let path = self.new_folder_path(folder)?;
        let checked = tokio::task::spawn_blocking(move || {
            let profile = profile::detect(&path);
            let scan = scan::scan(&path, &profile.ignore_rules(), &ScanCache::default())?;
            let warnings = profile.check(&path, &scan.files);
            let sets = profile.summarize(&scan.files, &profile::open_in(&path));
            Ok::<_, io::Error>((scan, warnings, LiveSetInfo::list(sets)))
        });
        let (scan, warnings, live_sets) = checked.await.map_err(io::Error::other)??;
        let changes = Diff {
            added: scan.files,
            ..Diff::default()
        };
        Ok(SharePreview {
            next_version: 1,
            upload_bytes: totals(&changes.added).0,
            changes: FileChange::list(&changes),
            problems: FileProblem::list(&scan.problems),
            warnings,
            live_sets,
        })
    }

    /// Makes `folder`, a folder directly inside the register, a project and shares it as
    /// version 1. An add of the folder that did not finish is continued.
    pub async fn add(
        &self,
        folder: &str,
        message: &str,
        on_progress: OnProgress<'_>,
    ) -> Result<ProjectSummary> {
        let adding = self.start_add(folder, message).await?;
        self.continue_add(adding.id, on_progress).await
    }

    /// Claims `folder` for a new project that [`continue_add`](Self::continue_add) shares as
    /// version 1. Until then it is listed as being added, on this computer only.
    pub async fn start_add(&self, folder: &str, message: &str) -> Result<AddingProject> {
        self.new_folder_path(folder)?;
        let project = self.versions.start_add(folder, message).await?;
        (self.adding().await?.into_iter())
            .find(|adding| adding.id == project)
            .ok_or(Error::ProjectNotFound)
    }

    /// Shares a folder an add claimed, once no other add is uploading. Content an earlier
    /// attempt stored is not sent again. Fails with [`Error::Cancelled`] when
    /// [`cancel_add`](Self::cancel_add) stopped it.
    pub async fn continue_add(
        &self,
        project: ProjectId,
        on_progress: OnProgress<'_>,
    ) -> Result<ProjectSummary> {
        on_progress(Progress {
            phase: Phase::Waiting,
            done_bytes: 0,
            total_bytes: 0,
            done_files: 0,
            total_files: 0,
        });
        let mut turn = self.versions.add_turn(project).await?;
        let reporter = Reporter::new(on_progress);
        let folder = (self.versions.adding().await?.into_iter())
            .find(|adding| adding.project == project)
            .map(|adding| self.root().join(adding.folder));
        let rules = folder.as_deref().map(rules_for).unwrap_or_default();
        if let Some(path) = folder {
            let rules = rules.clone();
            let sized = tokio::task::spawn_blocking(move || size_of(&path, &rules));
            reporter.expect(Phase::Uploading, sized.await.map_err(io::Error::other)?);
        }
        let progress = |moved| reporter.transferred(moved);
        let version = (self.versions)
            .finish_add(&mut turn, &rules, &progress)
            .await?;
        reporter.finish();
        let mut copy = self.versions.working_copy(version.project).await?;
        Ok(self.summary(&mut copy).await?.0)
    }

    /// Stops an add and forgets it; the folder stays as it is. What it already uploaded stays
    /// in the storage. False when the project was shared before it could stop.
    pub async fn cancel_add(&self, project: ProjectId) -> Result<bool> {
        Ok(self.versions.cancel_add(project).await?)
    }

    /// Fetches the latest version of a project that is not on this computer yet.
    pub async fn download(
        &self,
        project: ProjectId,
        on_progress: OnProgress<'_>,
    ) -> Result<Applied> {
        let reporter = Reporter::new(on_progress);
        let mut copy = self.versions.working_copy(project).await?;
        let latest = (self.versions.latest(project).await?).ok_or(Error::ProjectNotFound)?;
        let version = self.versions.read_version(project, latest).await?;
        let (_, rules) = holding(&self.root().join(&version.name), &version.files);
        reporter.expect(Phase::Downloading, totals(&version.files));
        let progress = |moved| reporter.transferred(moved);
        let applied = copy.download(&rules, &progress).await?;
        reporter.finish();
        Ok(Applied {
            version: applied.version.number,
            backup: applied.backup.map(Into::into),
        })
    }

    pub async fn preview_share(&self, project: ProjectId) -> Result<SharePreview> {
        let mut copy = self.versions.working_copy(project).await?;
        let folder = copy.folder().ok_or(Error::NotDownloaded)?;
        let profile = profile::detect(&folder);
        let rules = profile.ignore_rules();
        let status = copy.status(&rules).await?;
        let scan = copy.scan(&rules).await?;
        let base = copy.checked_out().ok_or(Error::NotDownloaded)?;
        let upload_bytes = new_content(&base.files, &status.changes).0;
        let next_version = base.number + 1;
        let checked = tokio::task::spawn_blocking(move || {
            let sets = profile.summarize(&scan.files, &profile::open_in(&folder));
            (profile.check(&folder, &scan.files), LiveSetInfo::list(sets))
        });
        let (warnings, live_sets) = checked.await.map_err(io::Error::other)?;
        Ok(SharePreview {
            next_version,
            changes: FileChange::list(&status.changes),
            upload_bytes,
            problems: FileProblem::list(&status.problems),
            warnings,
            live_sets,
        })
    }

    /// Shares the folder as a new version. Fails with [`Error::NewerVersionExists`] when
    /// someone shared first; get the latest version, then share again.
    pub async fn share(
        &self,
        project: ProjectId,
        message: &str,
        on_progress: OnProgress<'_>,
    ) -> Result<VersionInfo> {
        let reporter = Reporter::new(on_progress);
        let mut copy = self.versions.working_copy(project).await?;
        let rules = downloaded_rules(&copy)?;
        let status = copy.status(&rules).await?;
        let base = (copy.checked_out().ok_or(Error::NotDownloaded)?.files).clone();
        reporter.expect(Phase::Uploading, new_content(&base, &status.changes));
        let progress = |moved| reporter.transferred(moved);
        match copy.publish(message, None, &rules, &progress).await? {
            PublishOutcome::Published(version) => {
                reporter.finish();
                Ok(VersionInfo::new(&version, &base, None))
            }
            PublishOutcome::SomeonePublishedFirst => Err(Error::NewerVersionExists),
        }
    }

    /// Reads every file of the folder named after a project that is not on this computer and
    /// compares it with the latest version, changing nothing. For a project whose folder came
    /// back differing after it was missing, compares that folder with the version on this
    /// computer instead, and for a project whose folder is missing, `folder`, another folder
    /// directly in the register (see [`folders_for`](Self::folders_for)). Conflicts keep both
    /// files in what it shows. A project's own folder found as it was is its folder again at
    /// once ([`FolderComparison::reconnected`]). [`cancel_compare`](Self::cancel_compare) stops
    /// it with [`Error::Cancelled`].
    pub async fn compare_folder(
        &self,
        project: ProjectId,
        folder: Option<&str>,
        on_progress: OnProgress<'_>,
    ) -> Result<FolderComparison> {
        self.comparing(project, None, folder, true, on_progress)
            .await
    }

    /// Like [`compare_folder`](Self::compare_folder), with version `to` (by default the latest)
    /// for a project not on this computer, but a project's own folder found as it was is never
    /// taken as its folder: for checking answers against what the folder holds before
    /// [`use_folder`](Self::use_folder).
    pub async fn preview_folder(
        &self,
        project: ProjectId,
        to: Option<u64>,
        folder: Option<&str>,
        on_progress: OnProgress<'_>,
    ) -> Result<FolderComparison> {
        self.comparing(project, to, folder, false, on_progress)
            .await
    }

    async fn comparing(
        &self,
        project: ProjectId,
        to: Option<u64>,
        folder: Option<&str>,
        connects: bool,
        on_progress: OnProgress<'_>,
    ) -> Result<FolderComparison> {
        let stop = Arc::new(AtomicBool::new(false));
        self.comparisons().insert(project, stop.clone());
        let compared = self.compared(project, to, folder, connects, on_progress, stop.clone());
        let compared = compared.await;
        let mut comparing = self.comparisons();
        if comparing
            .get(&project)
            .is_some_and(|set| Arc::ptr_eq(set, &stop))
        {
            comparing.remove(&project);
        }
        compared
    }

    async fn compared(
        &self,
        project: ProjectId,
        to: Option<u64>,
        renamed: Option<&str>,
        connects: bool,
        on_progress: OnProgress<'_>,
        stop: Arc<AtomicBool>,
    ) -> Result<FolderComparison> {
        let reporter = Reporter::new(on_progress);
        let mut copy = self.versions.working_copy(project).await?;
        if !connects {
            copy.connect_only_by_use();
        }
        let (target, folder) = self.compared_with(&copy, to, renamed).await?;
        let (profile, rules) = holding(&folder, &target.files);
        reporter.expect(Phase::Reading, sized(&folder, &rules).await?);
        let on_file = |bytes| reporter.transferred(Transferred { bytes, files: 1 });
        let choices = Choices::new();
        let plan = match renamed {
            Some(renamed) => {
                (copy.compare_renamed(renamed, &choices, None, &rules, &on_file, stop)).await?
            }
            None => {
                let to = Some(target.number);
                (copy.compare_folder(to, &choices, None, &rules, &on_file, stop)).await?
            }
        };
        let compared = plan.comparison();
        let conflicts = (compared.plan.conflicts.iter())
            .map(|conflict| Conflict {
                path: conflict.path.clone(),
                theirs: target.author.clone(),
                mine_modified_at: modified_at(&conflict.path.to_native(&folder)),
                theirs_size_bytes: conflict.theirs.as_ref().map(|theirs| theirs.size),
                choice: conflict.choice.into(),
                copy: conflict.copy.clone(),
            })
            .collect();
        Ok(FolderComparison {
            target_version: compared.to,
            folder: plan.folder().to_owned(),
            folder_returned: compared.returned,
            reconnected: compared.reconnected,
            same: ComparedFile::list(&compared.same),
            only_shared: ComparedFile::list(&compared.only_shared),
            only_here: ComparedFile::list(&compared.only_here),
            conflicts,
            download_bytes: compared.download.0,
            in_common: compared.in_common,
            profile: profile.id().to_owned(),
            shown: plan.shown().to_string(),
        })
    }

    /// The version a folder is compared with, `to` or else the latest, and the folder: the
    /// project's own when it came back after it was missing, or `renamed`, each compared with
    /// the version on this computer.
    async fn compared_with(
        &self,
        copy: &WorkingCopy,
        to: Option<u64>,
        renamed: Option<&str>,
    ) -> Result<(Version, std::path::PathBuf)> {
        if let (Some(renamed), Some(base)) = (renamed, copy.checked_out()) {
            return Ok((base.clone(), self.new_folder_path(renamed)?));
        }
        if copy.folder_returned().await?
            && let (Some(base), Some(folder)) = (copy.checked_out(), copy.folder())
        {
            return Ok((base.clone(), folder));
        }
        let project = copy.project();
        let to = match to {
            Some(to) => to,
            None => (self.versions.latest(project).await?).ok_or(Error::ProjectNotFound)?,
        };
        let target = self.versions.read_version(project, to).await?;
        let folder = self.root().join(&target.name);
        Ok((target, folder))
    }

    /// Stops [`compare_folder`](Self::compare_folder) for the project, if it is running.
    pub fn cancel_compare(&self, project: ProjectId) {
        if let Some(stop) = self.comparisons().get(&project) {
            stop.store(true, Ordering::Relaxed);
        }
    }

    fn comparisons(&self) -> MutexGuard<'_, HashMap<ProjectId, Arc<AtomicBool>>> {
        self.comparing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Makes the compared folder the project's folder at version `to`, the `target_version` a
    /// comparison showed: adds the shared files it lacks and settles the files that differ by
    /// `choices` (keep both without one). Its other files stay as unshared changes. A file
    /// replaced by the shared one goes to a backup. A folder that came back after it was
    /// missing needs `absent` when it lacks files of the version, and keeps them removed or
    /// gets them back as chosen; so does `folder`, the folder a project whose folder is
    /// missing was compared with, which becomes its folder on this computer. A folder that no
    /// longer holds what the comparison `shown` is refused with
    /// [`Error::ChangedSinceCompared`], changing nothing, to be compared again.
    pub async fn use_folder(
        &self,
        project: ProjectId,
        settled: Settled,
        on_progress: OnProgress<'_>,
    ) -> Result<Applied> {
        let Settled {
            to,
            shown,
            choices,
            absent,
            folder: renamed,
        } = settled;
        let renamed = renamed.as_deref();
        let reporter = Reporter::new(on_progress);
        let mut copy = self.versions.working_copy(project).await?;
        copy.connect_only_by_use();
        let (target, folder) = self.compared_with(&copy, Some(to), renamed).await?;
        let (_, rules) = holding(&folder, &target.files);
        reporter.expect(Phase::Reading, sized(&folder, &rules).await?);
        let on_file = |bytes| reporter.transferred(Transferred { bytes, files: 1 });
        let never = Arc::new(AtomicBool::new(false));
        let choices = engine_choices(&choices);
        let absent = absent.map(Into::into);
        let plan = match renamed {
            Some(renamed) => {
                if target.number != to {
                    return Err(Error::ComparedWithOtherVersion);
                }
                copy.compare_renamed(renamed, &choices, absent, &rules, &on_file, never)
                    .await?
            }
            None => {
                (copy.compare_folder(Some(to), &choices, absent, &rules, &on_file, never)).await?
            }
        };
        if plan.shown().to_string() != shown {
            return Err(Error::ChangedSinceCompared(plan.folder().to_owned()));
        }
        reporter.expect(Phase::Downloading, written(&plan.comparison().plan));
        let progress = |moved| reporter.transferred(moved);
        let applied = copy.use_folder(plan, &progress).await?;
        reporter.finish();
        Ok(Applied {
            version: applied.version.number,
            backup: applied.backup.map(Into::into),
        })
    }

    /// What getting the latest version would do. Conflicts without a choice keep both files.
    pub async fn preview_update(
        &self,
        project: ProjectId,
        choices: &BTreeMap<RelPath, ConflictChoice>,
    ) -> Result<ChangePreview> {
        let mut copy = self.versions.working_copy(project).await?;
        let folder = copy.folder().ok_or(Error::NotDownloaded)?;
        let rules = rules_for(&folder);
        let status = copy.status(&rules).await?;
        let plan = copy
            .preview_update(&engine_choices(choices), &rules)
            .await?;
        let target = self.versions.read_version(project, plan.to).await?;
        let conflicts = (plan.conflicts.iter())
            .map(|conflict| Conflict {
                path: conflict.path.clone(),
                theirs: target.author.clone(),
                mine_modified_at: (conflict.mine.as_ref())
                    .and_then(|_| modified_at(&conflict.path.to_native(&folder))),
                theirs_size_bytes: conflict.theirs.as_ref().map(|theirs| theirs.size),
                choice: conflict.choice.into(),
                copy: conflict.copy.clone(),
            })
            .collect();
        Ok(change_preview(&plan, &status.changes, conflicts, false))
    }

    /// Brings the folder to version `to`, the `target_version` a preview showed, so that a
    /// version published since is not applied unseen; it shows up as newer afterwards. Local
    /// changes stay; conflicts are settled by `choices`, and those without one keep both files.
    pub async fn update(
        &self,
        project: ProjectId,
        to: u64,
        choices: &BTreeMap<RelPath, ConflictChoice>,
        on_progress: OnProgress<'_>,
    ) -> Result<Applied> {
        let reporter = Reporter::new(on_progress);
        let mut copy = self.versions.working_copy(project).await?;
        let rules = downloaded_rules(&copy)?;
        let base = (copy.checked_out().ok_or(Error::NotDownloaded)?.files).clone();
        let target = self.versions.read_version(project, to).await?;
        reporter.expect(
            Phase::Downloading,
            new_content(&base, &diff(&base, &target.files)),
        );
        let progress = |moved| reporter.transferred(moved);
        let choices = engine_choices(choices);
        let applied = copy.update(to, &choices, &rules, &progress).await?;
        reporter.finish();
        Ok(Applied {
            version: applied.version.number,
            backup: applied.backup.map(Into::into),
        })
    }

    pub async fn preview_restore(&self, project: ProjectId, number: u64) -> Result<ChangePreview> {
        let mut copy = self.versions.working_copy(project).await?;
        let rules = self.restore_rules(&copy, number).await?;
        let local = match copy.folder() {
            Some(_) => copy.status(&rules).await?.changes,
            None => Diff::default(),
        };
        let restore = copy.preview_restore(number, &rules).await?;
        Ok(change_preview(
            &restore.plan,
            &local,
            Vec::new(),
            restore.publishes,
        ))
    }

    /// Makes the folder match version `number` and shares that as a new version. Unshared
    /// changes are replaced; their content goes to a backup. Works on a project that is not on
    /// this computer. On [`Error::NewerVersionExists`] the folder holds version `number`;
    /// restore again to share it.
    pub async fn restore(
        &self,
        project: ProjectId,
        number: u64,
        message: &str,
        on_progress: OnProgress<'_>,
    ) -> Result<Restored> {
        let reporter = Reporter::new(on_progress);
        let mut copy = self.versions.working_copy(project).await?;
        let rules = self.restore_rules(&copy, number).await?;
        let preview = copy.preview_restore(number, &rules).await?;
        reporter.expect(Phase::Downloading, written(&preview.plan));
        let progress = |moved| reporter.transferred(moved);
        let restored = copy.restore(number, message, &rules, &progress).await?;
        reporter.finish();
        let (version, published) = match restored.outcome {
            RestoreOutcome::Published(version) => (version, true),
            RestoreOutcome::AlreadyLatest => {
                let latest = self.versions.latest(project).await?;
                let latest = latest.ok_or(Error::ProjectNotFound)?;
                (self.versions.read_version(project, latest).await?, false)
            }
            RestoreOutcome::SomeonePublishedFirst => return Err(Error::NewerVersionExists),
        };
        Ok(Restored {
            version: self.version_info(&version).await?,
            published,
            backup: restored.backup.map(Into::into),
        })
    }

    /// Removes the project's files from this computer. With unshared changes this is refused
    /// unless `discard_unshared`; their content then stays in a backup, which is returned.
    pub async fn free_up_space(
        &self,
        project: ProjectId,
        discard_unshared: bool,
    ) -> Result<Option<BackupInfo>> {
        let mut copy = self.versions.working_copy(project).await?;
        let rules = downloaded_rules(&copy)?;
        let backup = copy.free_up_space(discard_unshared, &rules).await?;
        Ok(backup.map(Into::into))
    }

    /// Moves the project to the trash for every member, for as long as the register's setting
    /// says now. Local copies stay until each member frees up the space.
    pub async fn trash(&self, project: ProjectId, message: &str) -> Result<VersionInfo> {
        let retention = self.maintenance.trash_retention().await?;
        let outcome = self.versions.trash(project, message, retention).await?;
        self.published(outcome).await
    }

    pub async fn put_back(&self, project: ProjectId, message: &str) -> Result<VersionInfo> {
        let outcome = self.versions.bring_back(project, message).await?;
        self.published(outcome).await
    }

    /// Oldest first.
    pub async fn backups(&self) -> Result<Vec<BackupInfo>> {
        let backups = self.versions.backups().await?;
        Ok(backups.into_iter().map(Into::into).collect())
    }

    /// Deletes a backup for good.
    pub async fn remove_backup(&self, id: &str) -> Result<()> {
        Ok(self.versions.remove_backup(id).await?)
    }

    pub async fn staged(&self) -> Result<Vec<StagedContent>> {
        let staged = self.versions.staged().await?;
        Ok((staged.into_iter())
            .map(|staged| StagedContent {
                project: staged.project,
                size_bytes: staged.size,
                folder: (self.root().join(LOCAL_DIR).join("staging"))
                    .join(staged.project.to_string()),
            })
            .collect())
    }

    pub async fn remove_staged(&self, project: ProjectId) -> Result<()> {
        Ok(self.versions.remove_staged(project).await?)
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

    async fn published(&self, outcome: PublishOutcome) -> Result<VersionInfo> {
        match outcome {
            PublishOutcome::Published(version) => self.version_info(&version).await,
            PublishOutcome::SomeonePublishedFirst => Err(Error::NewerVersionExists),
        }
    }

    /// The rules for the folder a restore works on: the project's, or, when it is not on this
    /// computer, the folder the restored version goes into.
    async fn restore_rules(&self, copy: &WorkingCopy, number: u64) -> Result<IgnoreRules> {
        if let Some(folder) = copy.folder() {
            return Ok(rules_for(&folder));
        }
        let source = self.versions.read_version(copy.project(), number).await?;
        Ok(holding(&self.root().join(&source.name), &source.files).1)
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

fn downloaded_rules(copy: &WorkingCopy) -> Result<IgnoreRules> {
    let folder = copy.folder().ok_or(Error::NotDownloaded)?;
    Ok(rules_for(&folder))
}

fn engine_choices(choices: &BTreeMap<RelPath, ConflictChoice>) -> Choices {
    (choices.iter())
        .map(|(path, choice)| (path.clone(), (*choice).into()))
        .collect()
}

/// What sharing `changes` on top of `base` uploads at most.
fn new_content(base: &[FileEntry], changes: &Diff) -> (u64, u64) {
    let stored: BTreeSet<_> = base.iter().map(|file| file.hash).collect();
    totals(
        (changes.added.iter())
            .chain(&changes.modified)
            .filter(|file| !stored.contains(&file.hash)),
    )
}

fn written(plan: &UpdatePlan) -> (u64, u64) {
    totals(plan.changes.added.iter().chain(&plan.changes.modified))
}

/// `local` is the folder's unshared changes. Files with unshared content that the plan
/// replaces or removes are backed up, unless a conflict keeps them under another name; the
/// other local changes stay.
fn change_preview(
    plan: &UpdatePlan,
    local: &Diff,
    conflicts: Vec<Conflict>,
    publishes: bool,
) -> ChangePreview {
    let paths = |entries: &[FileEntry]| -> BTreeSet<RelPath> {
        entries.iter().map(|entry| entry.path.clone()).collect()
    };
    let conflicting = |renamed: bool| -> BTreeSet<RelPath> {
        (plan.conflicts.iter())
            .filter(|conflict| !renamed || conflict.copy.is_some())
            .map(|conflict| conflict.path.clone())
            .collect()
    };
    let unshared = &paths(&local.added) | &paths(&local.modified);
    let replaced = &(&paths(&plan.changes.modified) | &paths(&plan.changes.removed));
    let touched = &(replaced | &paths(&plan.changes.added)) | &conflicting(false);
    let backed_up = &(replaced - &conflicting(true)) & &unshared;
    let kept_local = &(&unshared | &paths(&local.removed)) - &touched;
    ChangePreview {
        target_version: plan.to,
        changes: FileChange::list(&plan.changes),
        backed_up: backed_up.into_iter().collect(),
        kept_local: kept_local.into_iter().collect(),
        conflicts,
        download_bytes: written(plan).0,
        publishes,
    }
}

/// Fails, before reading anything, when `folder` is a link.
async fn sized(folder: &Path, rules: &IgnoreRules) -> Result<(u64, u64)> {
    scan::refuse_link(folder).map_err(VersionsError::from)?;
    let (folder, rules) = (folder.to_path_buf(), rules.clone());
    let sized = tokio::task::spawn_blocking(move || size_of(&folder, &rules));
    Ok(sized.await.map_err(io::Error::other)?)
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

/// Whether two folder names would be the same folder on macOS or Windows.
fn same_name(a: &str, b: &str) -> bool {
    let key = |name: &str| name.nfc().collect::<String>().to_lowercase();
    key(a) == key(b)
}
