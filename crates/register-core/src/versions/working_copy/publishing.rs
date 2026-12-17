use std::collections::BTreeSet;

use super::WorkingCopy;
use super::scanning::scan_folder;
use crate::model::Version;
use crate::scan::{IgnoreRules, ScanCache};
use crate::store::{Progress, StoreError, keys};
use crate::versions::state::StateFile;
use crate::versions::{PublishOutcome, Result, VersionsError};

impl WorkingCopy {
    /// Publishes the folder as the version after the checked-out one, which must be the latest.
    /// `restored_from` marks a version that brings back an earlier one's content.
    pub async fn publish(
        &mut self,
        message: &str,
        restored_from: Option<u64>,
        rules: &IgnoreRules,
        progress: Progress<'_>,
    ) -> Result<PublishOutcome> {
        match self
            .prepare(message, restored_from, rules, progress)
            .await?
        {
            Some(version) => self.commit(version).await,
            None => Ok(PublishOutcome::SomeonePublishedFirst),
        }
    }

    /// Everything up to the create: checks, scan and upload. `None` when the checked-out
    /// version is not the latest.
    pub(in crate::versions) async fn prepare(
        &mut self,
        message: &str,
        restored_from: Option<u64>,
        rules: &IgnoreRules,
        progress: Progress<'_>,
    ) -> Result<Option<Version>> {
        self.resolve().await?;
        let checked_out = self
            .checked_out()
            .ok_or(VersionsError::NotDownloaded)?
            .number;
        let latest = self
            .register
            .latest(self.project)
            .await?
            .ok_or(VersionsError::ProjectNotFound)?;
        if latest != checked_out {
            return Ok(None);
        }
        let scan = self.scan(rules).await?;
        if !scan.problems.is_empty() {
            return Err(VersionsError::Blocked(scan.problems));
        }
        let base = self.checked_out().ok_or(VersionsError::NotDownloaded)?;
        if scan.files == base.files {
            return Err(VersionsError::NothingToPublish);
        }
        let mut version = self.register.new_version(
            self.project,
            base.number + 1,
            base.name.clone(),
            message,
            scan.files,
        );
        version.restored_from = restored_from;
        self.register.check_record_size(&version)?;
        let folder = self.folder().ok_or(VersionsError::NotDownloaded)?;
        self.register
            .upload(self.project, &folder, &version.files, progress, false)
            .await?;
        Ok(Some(version))
    }

    /// Creates `version`, whose content is uploaded, and records the outcome locally.
    pub(in crate::versions) async fn commit(&mut self, version: Version) -> Result<PublishOutcome> {
        self.state_mut()?.publishing = Some(version.clone());
        self.save().await?;
        let created = self.register.create_version(&version).await?;
        let state = self.state_mut()?;
        state.publishing = None;
        if created {
            state.check_out(version.clone());
        }
        self.save().await?;
        Ok(if created {
            PublishOutcome::Published(version)
        } else {
            PublishOutcome::SomeonePublishedFirst
        })
    }

    /// Until the upload is done, `cancelled` stops the add: nothing on this computer has
    /// changed by then.
    pub(in crate::versions) async fn add(
        &mut self,
        folder: &str,
        name: String,
        message: &str,
        rules: &IgnoreRules,
        progress: Progress<'_>,
        cancelled: impl Future<Output = ()>,
    ) -> Result<Version> {
        let upload = self.upload_new(folder, name, message, rules, progress);
        let (version, cache) = tokio::select! {
            uploaded = upload => uploaded?,
            () = cancelled => return Err(VersionsError::Cancelled),
        };
        self.state = Some(StateFile {
            folder: folder.to_owned(),
            checked_out: None,
            publishing: None,
            cache,
            kept: BTreeSet::new(),
            gone: false,
            seen: None,
        });
        match self.commit(version).await? {
            PublishOutcome::Published(version) => Ok(version),
            PublishOutcome::SomeonePublishedFirst => {
                Err(StoreError::AlreadyExists(keys::version(self.project, 1)).into())
            }
        }
    }

    async fn upload_new(
        &self,
        folder: &str,
        name: String,
        message: &str,
        rules: &IgnoreRules,
        progress: Progress<'_>,
    ) -> Result<(Version, ScanCache)> {
        let path = self.register.root.join(folder);
        let scan = scan_folder(path.clone(), folder, rules, ScanCache::default()).await?;
        if !scan.problems.is_empty() {
            return Err(VersionsError::Blocked(scan.problems));
        }
        let version = (self.register).new_version(self.project, 1, name, message, scan.files);
        self.register.check_record_size(&version)?;
        (self.register)
            .upload(self.project, &path, &version.files, progress, true)
            .await?;
        Ok((version, scan.cache))
    }

    /// Settles a publish whose create may or may not have happened.
    pub(super) async fn resolve(&mut self) -> Result<()> {
        let Some(publishing) = self.state.as_ref().and_then(|s| s.publishing.clone()) else {
            return Ok(());
        };
        let stored = self.register.is_stored(&publishing).await?;
        let state = self.state_mut()?;
        state.publishing = None;
        if stored {
            state.check_out(publishing);
        }
        self.save().await
    }
}
