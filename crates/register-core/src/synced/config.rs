use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::SyncService;
use crate::model::{Author, ContentHash, RegisterId};
use crate::store::{Bucket, RemoteLocation};

/// `.register/config.json` of a register in a synced folder. It holds nothing secret, but its
/// paths can name an account, so they never go into the shared folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncedConfig {
    pub format: u32,
    kind: Kind,
    pub register: RegisterId,
    pub name: String,
    pub service: SyncService,
    /// Where the versions are, as the system resolved it when it was chosen.
    pub shared_folder: PathBuf,
    /// The folder this config is in, resolved the same way.
    pub working_folder: PathBuf,
    pub member: Author,
    /// Tells a copy of the working folder on another computer apart. Absent where the system
    /// has no id to derive it from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub computer: Option<ContentHash>,
    #[serde(default, skip_deserializing)]
    location: NoBucket,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    SyncedFolder,
}

/// A bucket that cannot exist. Releases up to 0.3.2 parse the whole config before they look at
/// its format: without a location they call it damaged and advise joining again with an invite
/// code, with one they ask for a newer version of Register.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct NoBucket;

impl Serialize for NoBucket {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        RemoteLocation {
            bucket: Bucket::Gcs {
                bucket: String::new(),
            },
            prefix: String::new(),
        }
        .serialize(serializer)
    }
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;
