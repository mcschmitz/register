//! Erasing projects for good, and the register's setting for how long they stay in the trash.
//!
//! Erasing is a publish: an app creates the version after the trash marker as a record marked
//! erased, with create-if-absent. Bringing the project back targets the same number, so the
//! existing conflict decides which happens. Once the erased record exists nothing may follow
//! it, and any app may delete everything else the project has, in any order and as often as
//! needed. Projects share no content, so nothing else depends on what is deleted. See "Erase"
//! in `docs/architecture.md`.

mod erase;
mod settings;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use ulid::Ulid;

pub use erase::{Erased, Erasure, ProjectUsage, Usage};

use crate::model::{ProjectId, TrashRetention, Version};
use crate::store::{StoreError, keys};
use crate::timestamp::Timestamp;
use crate::versions::{self, VersionsError};

#[derive(Debug, thiserror::Error)]
pub enum MaintenanceError {
    #[error("the project does not exist in the register")]
    ProjectNotFound,
    #[error("the project is not in the trash")]
    NotInTrash,
    #[error("this access to the storage cannot delete")]
    CannotDelete,
    /// The project's latest version is damaged or from a newer app, so it is not erased.
    #[error(transparent)]
    Unreadable(VersionsError),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("the record of this project on this computer could not be changed")]
    Local(#[source] VersionsError),
}

pub type Result<T, E = MaintenanceError> = std::result::Result<T, E>;

/// The storage's time, taken from an object written for it, so that no member's clock decides
/// what has expired.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StorageTime {
    pub now: Timestamp,
    pub can_delete: bool,
}

/// Erasing and settings in one register, as one member's app.
#[derive(Debug)]
pub struct Maintenance {
    register: versions::Register,
    /// Erased projects with the number and storage time of their erased record, so a pass reads
    /// each once. The time tells a record that replaced it, as when the owner undid the erase
    /// and the project was brought back under the same number.
    erased: Mutex<HashMap<ProjectId, (u64, Timestamp)>>,
}

impl Maintenance {
    pub fn new(register: versions::Register) -> Self {
        Self {
            register,
            erased: Mutex::default(),
        }
    }

    /// Writes an object, takes its storage timestamp, and deletes it again. A leftover, as
    /// from an app that stopped in between, is removed by a later pass.
    pub async fn storage_time(&self) -> Result<StorageTime> {
        let store = self.register.store();
        let key = keys::clock(Ulid::new());
        store.create_json(&key, &()).await?;
        let written = (store.head(&key).await?).ok_or_else(|| StoreError::NotFound(key.clone()))?;
        let can_delete = match store.delete(&key).await {
            Ok(()) => true,
            Err(StoreError::PermissionDenied(_)) => false,
            Err(e) => return Err(e.into()),
        };
        Ok(StorageTime {
            now: Timestamp::stored(&written),
            can_delete,
        })
    }
}

/// When every member's app erases a project whose latest version is `marker`, which the
/// storage received `at`. `None` when it is not in the trash or stays there until erased by
/// hand. The marker carries the retention in effect when the project was moved to the trash,
/// so a later change of the setting never makes it go sooner.
pub fn erased_on(marker: &Version, at: Timestamp) -> Option<Timestamp> {
    if !marker.deleted || marker.erased {
        return None;
    }
    match marker.trash_retention.unwrap_or_default().clamped() {
        TrashRetention::Days(days) => {
            at.checked_add(Duration::from_secs(u64::from(days) * 24 * 60 * 60))
        }
        TrashRetention::Never => None,
    }
}
