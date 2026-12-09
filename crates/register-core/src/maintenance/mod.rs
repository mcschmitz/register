//! Erasing for good: trashed projects whose time in the trash has run out, run by every member's
//! app, and on the owner's request a trashed project now or old versions of a project.
//!
//! Apps that publish do not cooperate with erasing: they check that content exists, skip
//! uploading it, and create a version that refers to it later. So content is never deleted
//! outright. It moves to `erasing/`, comes back while any version refers to it, and is deleted
//! for good only once it has been gone from `blobs/` for [`QUARANTINE`] by the storage's clock.
//! See "Erase" in `docs/architecture.md` for the interleavings this answers.

mod plan;
mod run;
mod survey;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::Mutex;

use chrono::{DateTime, TimeDelta, Utc};
use object_store::path::Path;

pub use plan::{Blocked, Content, Erasure, Plan, Unreadable};
pub use survey::{ProjectUsage, Usage};

use crate::model::ProjectId;
use crate::store::StoreError;
use crate::versions::{self, VersionsError};

/// Content no version refers to that is younger than this may belong to a publish that is
/// still uploading, so it is left alone.
pub const YOUNG: TimeDelta = TimeDelta::days(7);

/// How long content stays in `erasing/` after its original is gone, for an app that saw the
/// original before and creates a version referring to it later.
pub const QUARANTINE: TimeDelta = TimeDelta::days(7);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    /// Projects whose time in the trash has run out.
    Expired,
    /// A project in the trash, now.
    Erase(ProjectId),
    /// The project's versions numbered below `below`, except the latest two: apps read the one
    /// before the latest, and for a project in the trash it is what bringing it back restores.
    Prune { project: ProjectId, below: u64 },
}

#[derive(Debug, thiserror::Error)]
pub enum MaintenanceError {
    #[error("the project does not exist in the register")]
    ProjectNotFound,
    #[error("the project is not in the trash")]
    NotInTrash,
    /// What they refer to is unknown, so nothing is erased while they exist.
    #[error("some versions in the register cannot be read")]
    Blocked(Vec<Blocked>),
    #[error("this register was made by a newer version of Register")]
    NewerRegister,
    #[error("this access to the storage cannot delete")]
    CannotDelete,
    #[error(transparent)]
    Versions(VersionsError),
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<VersionsError> for MaintenanceError {
    fn from(error: VersionsError) -> Self {
        match error {
            VersionsError::Store(e) => Self::Store(e),
            other => Self::Versions(other),
        }
    }
}

pub type Result<T, E = MaintenanceError> = std::result::Result<T, E>;

/// The storage's time, taken from an object written for it, so that no member's clock decides
/// what has expired.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StorageTime {
    pub now: DateTime<Utc>,
    /// Access made before members could delete only puts content back.
    pub can_delete: bool,
}

/// Erasing in one register. Keeps the version records it has read, which never change under
/// the same key and timestamp, so that repeated passes read only new ones.
#[derive(Debug)]
pub struct Maintenance {
    register: versions::Register,
    records: Mutex<HashMap<Path, survey::Cached>>,
}

impl Maintenance {
    pub fn new(register: versions::Register) -> Self {
        Self {
            register,
            records: Mutex::default(),
        }
    }
}
