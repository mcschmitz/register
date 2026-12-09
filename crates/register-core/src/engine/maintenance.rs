use super::view::{ErasePreview, StorageUsage};
use super::{Error, Register, Result};
use crate::access::Role;
use crate::maintenance::Request;
use crate::model::ProjectId;

impl Register {
    pub async fn storage_usage(&self) -> Result<StorageUsage> {
        Ok(self.maintenance.usage().await?.into())
    }

    /// What erasing a project in the trash now would remove and free.
    pub async fn preview_erase(&self, project: ProjectId) -> Result<ErasePreview> {
        self.preview_maintenance(Request::Erase(project)).await
    }

    /// For the owner: erases a project in the trash for good, without waiting for its time
    /// there to run out. Every member's app does this by itself once it has.
    pub async fn erase(&self, project: ProjectId) -> Result<ErasePreview> {
        self.run_maintenance(Request::Erase(project)).await
    }

    /// What pruning the project's versions numbered below `below` would remove and free. The
    /// latest two versions always stay.
    pub async fn preview_prune(&self, project: ProjectId, below: u64) -> Result<ErasePreview> {
        self.preview_maintenance(Request::Prune { project, below })
            .await
    }

    /// For the owner: erases the project's versions numbered below `below` for good, except
    /// the latest two.
    pub async fn prune(&self, project: ProjectId, below: u64) -> Result<ErasePreview> {
        self.run_maintenance(Request::Prune { project, below })
            .await
    }

    async fn preview_maintenance(&self, request: Request) -> Result<ErasePreview> {
        let time = self.maintenance.storage_time().await?;
        Ok(self.maintenance.preview(request, time.now).await?.into())
    }

    async fn run_maintenance(&self, request: Request) -> Result<ErasePreview> {
        if self.config.role != Role::Owner {
            return Err(Error::NotOwner);
        }
        let time = self.maintenance.storage_time().await?;
        Ok(self.maintenance.run(request, time).await?.into())
    }
}
