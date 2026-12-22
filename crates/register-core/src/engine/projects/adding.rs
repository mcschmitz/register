use std::io;

use super::{rules_for, size_of};
use crate::engine::progress::{OnProgress, Phase, Progress, Reporter};
use crate::engine::view::{
    AddingProject, FileChange, FileProblem, LiveSetInfo, ProjectSummary, SharePreview, totals,
};
use crate::engine::{Error, Operation, Register, Result};
use crate::model::ProjectId;
use crate::profile;
use crate::scan::{self, Diff, ScanCache};

impl Register {
    pub async fn preview_add(&self, folder: &str) -> Result<SharePreview> {
        let bucket = self.bucket(Operation::AddProject)?;
        let path = bucket.new_folder_path(folder)?;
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
        let bucket = self.bucket(Operation::AddProject)?;
        bucket.new_folder_path(folder)?;
        let project = bucket.versions.start_add(folder, message).await?;
        (bucket.adding().await?.into_iter())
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
        let bucket = self.bucket(Operation::AddProject)?;
        on_progress(Progress {
            phase: Phase::Waiting,
            done_bytes: 0,
            total_bytes: 0,
            done_files: 0,
            total_files: 0,
        });
        let mut turn = bucket.versions.add_turn(project).await?;
        let reporter = Reporter::new(on_progress);
        let folder = (bucket.versions.adding().await?.into_iter())
            .find(|adding| adding.project == project)
            .map(|adding| bucket.root().join(adding.folder));
        let rules = folder.as_deref().map(rules_for).unwrap_or_default();
        if let Some(path) = folder {
            let rules = rules.clone();
            let sized = tokio::task::spawn_blocking(move || size_of(&path, &rules));
            reporter.expect(Phase::Uploading, sized.await.map_err(io::Error::other)?);
        }
        let progress = |moved| reporter.transferred(moved);
        let version = (bucket.versions)
            .finish_add(&mut turn, &rules, &progress)
            .await?;
        reporter.finish();
        let mut copy = bucket.versions.working_copy(version.project).await?;
        Ok(bucket.summary(&mut copy).await?.0)
    }

    /// Stops an add and forgets it; the folder stays as it is. What it already uploaded stays
    /// in the storage. False when the project was shared before it could stop.
    pub async fn cancel_add(&self, project: ProjectId) -> Result<bool> {
        let bucket = self.bucket(Operation::AddProject)?;
        Ok(bucket.versions.cancel_add(project).await?)
    }
}
