use std::collections::{BTreeMap, BTreeSet};
use std::io;

use super::{engine_choices, holding, modified_at, rules_for, written};
use crate::engine::mode::InBucket;
use crate::engine::progress::{OnProgress, Phase, Reporter};
use crate::engine::view::{
    Applied, BackupInfo, ChangePreview, Conflict, ConflictChoice, FileChange, FileProblem,
    LiveSetInfo, Restored, SharePreview, VersionInfo, totals,
};
use crate::engine::{Error, Operation, Register, Result};
use crate::model::{FileEntry, ProjectId, RelPath};
use crate::profile;
use crate::scan::{Diff, IgnoreRules, diff};
use crate::versions::{PublishOutcome, RestoreOutcome, UpdatePlan, WorkingCopy};

impl Register {
    /// Fetches the latest version of a project that is not on this computer yet.
    pub async fn download(
        &self,
        project: ProjectId,
        on_progress: OnProgress<'_>,
    ) -> Result<Applied> {
        let bucket = self.bucket(Operation::Download)?;
        let reporter = Reporter::new(on_progress);
        let mut copy = bucket.versions.working_copy(project).await?;
        let latest = (bucket.versions.latest(project).await?).ok_or(Error::ProjectNotFound)?;
        let version = bucket.versions.read_version(project, latest).await?;
        let (_, rules) = holding(&bucket.root().join(&version.name), &version.files);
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
        let bucket = self.bucket(Operation::Share)?;
        let mut copy = bucket.versions.working_copy(project).await?;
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
        let bucket = self.bucket(Operation::Share)?;
        let reporter = Reporter::new(on_progress);
        let mut copy = bucket.versions.working_copy(project).await?;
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

    /// What getting the latest version would do. Conflicts without a choice keep both files.
    pub async fn preview_update(
        &self,
        project: ProjectId,
        choices: &BTreeMap<RelPath, ConflictChoice>,
    ) -> Result<ChangePreview> {
        let bucket = self.bucket(Operation::Update)?;
        let mut copy = bucket.versions.working_copy(project).await?;
        let folder = copy.folder().ok_or(Error::NotDownloaded)?;
        let rules = rules_for(&folder);
        let status = copy.status(&rules).await?;
        let plan = copy
            .preview_update(&engine_choices(choices), &rules)
            .await?;
        let target = bucket.versions.read_version(project, plan.to).await?;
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
        let bucket = self.bucket(Operation::Update)?;
        let reporter = Reporter::new(on_progress);
        let mut copy = bucket.versions.working_copy(project).await?;
        let rules = downloaded_rules(&copy)?;
        let base = (copy.checked_out().ok_or(Error::NotDownloaded)?.files).clone();
        let target = bucket.versions.read_version(project, to).await?;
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
        let bucket = self.bucket(Operation::Restore)?;
        let mut copy = bucket.versions.working_copy(project).await?;
        let rules = bucket.restore_rules(&copy, number).await?;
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
        let bucket = self.bucket(Operation::Restore)?;
        let reporter = Reporter::new(on_progress);
        let mut copy = bucket.versions.working_copy(project).await?;
        let rules = bucket.restore_rules(&copy, number).await?;
        let preview = copy.preview_restore(number, &rules).await?;
        reporter.expect(Phase::Downloading, written(&preview.plan));
        let progress = |moved| reporter.transferred(moved);
        let restored = copy.restore(number, message, &rules, &progress).await?;
        reporter.finish();
        let (version, published) = match restored.outcome {
            RestoreOutcome::Published(version) => (version, true),
            RestoreOutcome::AlreadyLatest => {
                let latest = bucket.versions.latest(project).await?;
                let latest = latest.ok_or(Error::ProjectNotFound)?;
                (bucket.versions.read_version(project, latest).await?, false)
            }
            RestoreOutcome::SomeonePublishedFirst => return Err(Error::NewerVersionExists),
        };
        Ok(Restored {
            version: bucket.version_info(&version).await?,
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
        let bucket = self.bucket(Operation::FreeUpSpace)?;
        let mut copy = bucket.versions.working_copy(project).await?;
        let rules = downloaded_rules(&copy)?;
        let backup = copy.free_up_space(discard_unshared, &rules).await?;
        Ok(backup.map(Into::into))
    }

    /// Moves the project to the trash for every member, for as long as the register's setting
    /// says now. Local copies stay until each member frees up the space.
    pub async fn trash(&self, project: ProjectId, message: &str) -> Result<VersionInfo> {
        let bucket = self.bucket(Operation::Trash)?;
        let retention = bucket.maintenance.trash_retention().await?;
        let outcome = bucket.versions.trash(project, message, retention).await?;
        bucket.published(outcome).await
    }

    pub async fn put_back(&self, project: ProjectId, message: &str) -> Result<VersionInfo> {
        let bucket = self.bucket(Operation::Trash)?;
        let outcome = bucket.versions.bring_back(project, message).await?;
        bucket.published(outcome).await
    }
}

impl InBucket {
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
}

fn downloaded_rules(copy: &WorkingCopy) -> Result<IgnoreRules> {
    let folder = copy.folder().ok_or(Error::NotDownloaded)?;
    Ok(rules_for(&folder))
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
