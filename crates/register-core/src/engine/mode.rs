use serde::Serialize;

use super::activity::Me;
use super::{Error, Maintenance, Register, Result};
use crate::access::{RegisterConfig, Role};
use crate::synced::SyncedConfig;
use crate::versions;

/// Where a register keeps its versions, which decides what can be done with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum StorageMode {
    /// A bucket reached with a credential. A trial's local folder counts as one.
    Bucket,
    /// A folder a sync service shares between people.
    SyncedFolder,
}

/// What an application can ask of an open register.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Operation {
    ManageMembers,
    ManageOwnerAccess,
    ViewProjects,
    AddProject,
    Share,
    Update,
    Restore,
    Download,
    CompareFolder,
    Trash,
    FollowActivity,
    ViewStorageUsage,
    TrashRetention,
    Erase,
    FreeUpSpace,
    ViewBackups,
    RemoveBackup,
    LeftoverDownloads,
}

impl Operation {
    pub const ALL: [Self; 18] = [
        Self::ManageMembers,
        Self::ManageOwnerAccess,
        Self::ViewProjects,
        Self::AddProject,
        Self::Share,
        Self::Update,
        Self::Restore,
        Self::Download,
        Self::CompareFolder,
        Self::Trash,
        Self::FollowActivity,
        Self::ViewStorageUsage,
        Self::TrashRetention,
        Self::Erase,
        Self::FreeUpSpace,
        Self::ViewBackups,
        Self::RemoveBackup,
        Self::LeftoverDownloads,
    ];
}

impl StorageMode {
    pub fn supports(self, operation: Operation) -> bool {
        match self {
            Self::Bucket => true,
            // Every operation is named, so that a new one is decided here too.
            Self::SyncedFolder => match operation {
                Operation::ManageMembers
                | Operation::ManageOwnerAccess
                | Operation::ViewProjects
                | Operation::AddProject
                | Operation::Share
                | Operation::Update
                | Operation::Restore
                | Operation::Download
                | Operation::CompareFolder
                | Operation::Trash
                | Operation::FollowActivity
                | Operation::ViewStorageUsage
                | Operation::TrashRetention
                | Operation::Erase
                | Operation::FreeUpSpace
                | Operation::ViewBackups
                | Operation::RemoveBackup
                | Operation::LeftoverDownloads => false,
            },
        }
    }
}

#[derive(Clone)]
pub(super) enum Mode {
    Bucket(Box<InBucket>),
    SyncedFolder(Box<SyncedConfig>),
}

/// What only a register in a bucket has. [`Register::bucket`] is the only way to it, so no
/// operation can work on a bucket without saying which one it is.
#[derive(Clone)]
pub(super) struct InBucket {
    pub config: RegisterConfig,
    pub versions: versions::Register,
    pub maintenance: std::sync::Arc<Maintenance>,
}

impl InBucket {
    pub fn root(&self) -> &std::path::Path {
        self.versions.root()
    }

    pub fn me(&self) -> Me {
        Me {
            member: self.config.member.id,
            device: self.versions.device(),
        }
    }

    pub fn owner_only(&self) -> Result<()> {
        match self.config.role {
            Role::Owner => Ok(()),
            Role::Member => Err(Error::NotOwner),
        }
    }
}

impl Register {
    pub fn storage_mode(&self) -> StorageMode {
        match self.mode {
            Mode::Bucket(_) => StorageMode::Bucket,
            Mode::SyncedFolder(_) => StorageMode::SyncedFolder,
        }
    }

    /// What this register can do; everything else fails with
    /// [`Error::UnavailableInSyncedFolder`].
    pub fn operations(&self) -> Vec<Operation> {
        let mode = self.storage_mode();
        (Operation::ALL.into_iter())
            .filter(|operation| mode.supports(*operation))
            .collect()
    }

    pub(super) fn bucket(&self, operation: Operation) -> Result<&InBucket> {
        match &self.mode {
            Mode::Bucket(bucket) if StorageMode::Bucket.supports(operation) => Ok(bucket),
            _ => Err(Error::UnavailableInSyncedFolder),
        }
    }
}
