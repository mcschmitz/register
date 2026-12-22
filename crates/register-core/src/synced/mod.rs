//! Registers whose storage is a folder that a sync service keeps in step between computers.

mod config;
#[cfg(test)]
mod released;

pub use config::SyncedConfig;

use serde::{Deserialize, Serialize};

/// Format numbers are shared with buckets and never reused, so apps that only know buckets
/// refuse everything written here.
pub const FORMAT: u32 = 2;

/// `kind` in the config and in every record.
pub(crate) const KIND: &str = "synced_folder";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncService {
    Dropbox,
    GoogleDrive,
    IcloudDrive,
}

impl SyncService {
    pub fn plain_name(self) -> &'static str {
        match self {
            Self::Dropbox => "Dropbox",
            Self::GoogleDrive => "Google Drive",
            Self::IcloudDrive => "iCloud Drive",
        }
    }
}
