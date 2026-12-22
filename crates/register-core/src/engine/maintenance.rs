use super::view::{ErasePreview, StorageUsage};
use super::{Error, Register, Result};
use crate::access::Role;
use crate::model::{ProjectId, TrashRetention};

impl Register {
    pub async fn storage_usage(&self) -> Result<StorageUsage> {
        (self.maintenance.usage().await)
            .map(Into::into)
            .map_err(|e| self.explain(e))
    }

    /// What erasing a project in the trash removes and frees.
    pub async fn preview_erase(&self, project: ProjectId) -> Result<ErasePreview> {
        Ok(self.maintenance.preview_erase(project).await?.into())
    }

    /// For the owner: erases a project in the trash for good now. Every member's app does
    /// this by itself once its time in the trash has run out. Fails with
    /// [`Error::NotInTrash`] when it was brought back meanwhile.
    pub async fn erase(&self, project: ProjectId) -> Result<ErasePreview> {
        self.owner_only()?;
        let preview = self.maintenance.preview_erase(project).await?;
        let time = self.maintenance.storage_time().await?;
        self.maintenance.erase_now(project, time).await?;
        Ok(preview.into())
    }

    /// How long projects moved to the trash from now on stay there.
    pub async fn trash_retention(&self) -> Result<TrashRetention> {
        (self.maintenance.trash_retention().await).map_err(|e| self.explain(e))
    }

    /// For the owner: changes how long projects moved to the trash from now on stay there.
    /// Projects already in the trash keep the time they were given. Returns the setting as
    /// stored, brought into the allowed range.
    pub async fn set_trash_retention(&self, retention: TrashRetention) -> Result<TrashRetention> {
        self.owner_only()?;
        Ok(self.maintenance.set_trash_retention(retention).await?)
    }

    fn owner_only(&self) -> Result<()> {
        match self.config.role {
            Role::Owner => Ok(()),
            Role::Member => Err(Error::NotOwner),
        }
    }
}
