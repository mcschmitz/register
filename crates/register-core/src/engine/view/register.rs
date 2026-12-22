use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::maintenance;
use crate::model::{Author, MemberId, ProjectId, RegisterId};
use crate::store::{Bucket, RemoteLocation};
use crate::synced::SyncService;
use crate::timestamp::Timestamp;
use crate::versions;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StorageProvider {
    Google,
    Amazon,
    Azure,
}

impl StorageProvider {
    /// How people know the provider; the desktop app keeps the same names.
    pub fn plain_name(self) -> &'static str {
        match self {
            Self::Google => "Google Cloud",
            Self::Amazon => "Amazon Web Services",
            Self::Azure => "Microsoft Azure",
        }
    }
}

/// Where a register is stored, as shown before joining it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Storage {
    pub provider: StorageProvider,
    /// The bucket, or the account and container on Azure.
    pub name: String,
    /// Set for services other than the provider's own, such as S3-compatible ones.
    pub host: Option<String>,
}

impl Storage {
    pub fn of(location: &RemoteLocation) -> Self {
        let (provider, name, endpoint) = match &location.bucket {
            Bucket::Gcs { bucket } => (StorageProvider::Google, bucket.clone(), None),
            Bucket::S3 {
                bucket, endpoint, ..
            } => (StorageProvider::Amazon, bucket.clone(), endpoint.as_deref()),
            Bucket::Azure {
                account,
                container,
                endpoint,
            } => (
                StorageProvider::Azure,
                format!("{account}/{container}"),
                endpoint.as_deref(),
            ),
        };
        let host = endpoint.map(|endpoint| {
            let rest = endpoint
                .split_once("://")
                .map_or(endpoint, |(_, rest)| rest);
            rest.split('/').next().unwrap_or(rest).to_owned()
        });
        Self {
            provider,
            name,
            host,
        }
    }

    fn service(&self) -> String {
        match &self.host {
            Some(host) => format!("at {host}"),
            None => format!("with {}", self.provider.plain_name()),
        }
    }

    /// Finishes "Its files are kept …", in the words the desktop app uses.
    pub fn describe(&self) -> String {
        format!("{}, in the storage space “{}”", self.service(), self.name)
    }

    /// A short label for where the files are kept, such as "Google Cloud · studio-files".
    pub fn summary(&self) -> String {
        let service = self
            .host
            .as_deref()
            .unwrap_or_else(|| self.provider.plain_name());
        format!("{service} · {}", self.name)
    }
}

/// Where an open register is stored.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum RegisterStorage {
    Bucket(Storage),
    SyncedFolder {
        service: SyncService,
        folder: PathBuf,
    },
}

impl RegisterStorage {
    /// Like [`Storage::summary`]; for a synced folder, "Dropbox · " and its path.
    pub fn summary(&self) -> String {
        match self {
            Self::Bucket(storage) => storage.summary(),
            Self::SyncedFolder { service, folder } => {
                format!("{} · {}", service.plain_name(), folder.display())
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisterInfo {
    pub id: RegisterId,
    pub name: String,
    pub folder: PathBuf,
    pub me: Author,
    pub is_owner: bool,
    pub storage: RegisterStorage,
}

/// What an invite code leads to. Holds nothing secret.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InviteDetails {
    pub register: RegisterId,
    pub register_name: String,
    /// The member the owner invited; joining makes this computer act as them.
    pub member: Author,
    pub storage: Storage,
}

/// Someone who shared versions in a register, whom its owner can be on another computer. Their
/// name is self-declared, as every author's is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KnownIdentity {
    /// With the name of their latest version.
    pub member: Author,
    pub versions: usize,
    pub last_shared: Timestamp,
}

impl From<versions::Sharer> for KnownIdentity {
    fn from(sharer: versions::Sharer) -> Self {
        Self {
            member: sharer.author,
            versions: sharer.versions,
            last_shared: sharer.last_shared,
        }
    }
}

/// How an owner sets up storage at a provider: open `url` and run `command` there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageSetup {
    pub provider: StorageProvider,
    pub url: String,
    pub command: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Member {
    pub id: MemberId,
    pub name: String,
}

/// How much the register takes in its storage.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageUsage {
    /// Sorted by name.
    pub projects: Vec<ProjectStorage>,
    pub total_bytes: u64,
}

/// Everything a project has stored: all its versions and their files. Erasing it frees this.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectStorage {
    pub id: ProjectId,
    pub name: String,
    pub in_trash: bool,
    pub versions: usize,
    pub size_bytes: u64,
}

impl From<maintenance::Usage> for StorageUsage {
    fn from(usage: maintenance::Usage) -> Self {
        Self {
            projects: (usage.projects.into_iter())
                .map(|project| ProjectStorage {
                    id: project.project,
                    name: project.name,
                    in_trash: project.in_trash,
                    versions: project.versions,
                    size_bytes: project.bytes,
                })
                .collect(),
            total_bytes: usage.total_bytes,
        }
    }
}

/// What erasing a project in the trash removes for good.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ErasePreview {
    pub project: ProjectId,
    pub name: String,
    pub versions: usize,
    pub frees_bytes: u64,
}

impl From<maintenance::Erasure> for ErasePreview {
    fn from(erasure: maintenance::Erasure) -> Self {
        Self {
            project: erasure.project,
            name: erasure.name,
            versions: erasure.versions,
            frees_bytes: erasure.bytes,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_is_named_in_plain_words_for_each_provider() {
        let storage = |provider, host: Option<&str>| Storage {
            provider,
            name: "studio-files".into(),
            host: host.map(Into::into),
        };
        let cases = [
            (
                storage(StorageProvider::Google, None),
                "Google Cloud · studio-files",
                "with Google Cloud, in the storage space “studio-files”",
            ),
            (
                storage(StorageProvider::Amazon, None),
                "Amazon Web Services · studio-files",
                "with Amazon Web Services, in the storage space “studio-files”",
            ),
            (
                storage(StorageProvider::Azure, None),
                "Microsoft Azure · studio-files",
                "with Microsoft Azure, in the storage space “studio-files”",
            ),
            (
                storage(StorageProvider::Amazon, Some("files.example.com")),
                "files.example.com · studio-files",
                "at files.example.com, in the storage space “studio-files”",
            ),
        ];
        for (storage, summary, description) in cases {
            assert_eq!(storage.summary(), summary);
            assert_eq!(storage.describe(), description);
        }
    }
}
