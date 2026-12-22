use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, MutexGuard, PoisonError};

use super::{engine_choices, holding, modified_at, size_of, written};
use crate::engine::mode::InBucket;
use crate::engine::progress::{OnProgress, Phase, Reporter};
use crate::engine::view::{Applied, ComparedFile, Conflict, FolderComparison, Settled};
use crate::engine::{Error, Operation, Register, Result};
use crate::model::{ProjectId, Version};
use crate::scan::{self, IgnoreRules};
use crate::store::Transferred;
use crate::versions::{Choices, VersionsError, WorkingCopy};

impl Register {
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
        let bucket = self.bucket(Operation::CompareFolder)?;
        let stop = Arc::new(AtomicBool::new(false));
        self.comparisons().insert(project, stop.clone());
        let compared = bucket.compared(project, to, folder, connects, on_progress, stop.clone());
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
        let bucket = self.bucket(Operation::CompareFolder)?;
        let Settled {
            to,
            shown,
            choices,
            absent,
            folder: renamed,
        } = settled;
        let renamed = renamed.as_deref();
        let reporter = Reporter::new(on_progress);
        let mut copy = bucket.versions.working_copy(project).await?;
        copy.connect_only_by_use();
        let (target, folder) = bucket.compared_with(&copy, Some(to), renamed).await?;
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
}

impl InBucket {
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
}

/// Fails, before reading anything, when `folder` is a link.
async fn sized(folder: &Path, rules: &IgnoreRules) -> Result<(u64, u64)> {
    scan::refuse_link(folder).map_err(VersionsError::from)?;
    let (folder, rules) = (folder.to_path_buf(), rules.clone());
    let sized = tokio::task::spawn_blocking(move || size_of(&folder, &rules));
    Ok(sized.await.map_err(io::Error::other)?)
}
