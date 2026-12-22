use super::view::{ErasePreview, StorageUsage};
use super::{Operation, Register, Result};
use crate::model::{ProjectId, TrashRetention};

impl Register {
    pub async fn storage_usage(&self) -> Result<StorageUsage> {
        let bucket = self.bucket(Operation::ViewStorageUsage)?;
        Ok(bucket.maintenance.usage().await?.into())
    }

    /// What erasing a project in the trash removes and frees.
    pub async fn preview_erase(&self, project: ProjectId) -> Result<ErasePreview> {
        let bucket = self.bucket(Operation::Erase)?;
        Ok(bucket.maintenance.preview_erase(project).await?.into())
    }

    /// For the owner: erases a project in the trash for good now. Every member's app does
    /// this by itself once its time in the trash has run out. Fails with
    /// [`Error::NotInTrash`] when it was brought back meanwhile.
    pub async fn erase(&self, project: ProjectId) -> Result<ErasePreview> {
        let bucket = self.bucket(Operation::Erase)?;
        bucket.owner_only()?;
        let preview = bucket.maintenance.preview_erase(project).await?;
        let time = bucket.maintenance.storage_time().await?;
        bucket.maintenance.erase_now(project, time).await?;
        Ok(preview.into())
    }

    /// How long projects moved to the trash from now on stay there.
    pub async fn trash_retention(&self) -> Result<TrashRetention> {
        let bucket = self.bucket(Operation::TrashRetention)?;
        Ok(bucket.maintenance.trash_retention().await?)
    }

    /// For the owner: changes how long projects moved to the trash from now on stay there.
    /// Projects already in the trash keep the time they were given. Returns the setting as
    /// stored, brought into the allowed range.
    pub async fn set_trash_retention(&self, retention: TrashRetention) -> Result<TrashRetention> {
        let bucket = self.bucket(Operation::TrashRetention)?;
        bucket.owner_only()?;
        Ok(bucket.maintenance.set_trash_retention(retention).await?)
    }
}
