//! Registers whose storage is a folder on this computer, for trying Register out and for
//! scripted tests without a cloud account. Their locations and credentials are placeholders,
//! so nothing real is ever stored or contacted in this mode. The command line and the app use
//! the same placeholders, so each can join the other's local registers.

use std::fs;
use std::io;
use std::path::PathBuf;

use async_trait::async_trait;

use super::{Provider, Storage};
use crate::access::{AccessError, Keychain, KeychainEntry};
use crate::model::{Author, MemberId, RegisterId};
use crate::provision::{
    BucketProblem, MemberAccess, MemberRights, OwnerSetup, ProvisionError, Provisioner,
};
use crate::store::{Bucket, Credential, RemoteLocation, RemoteStore, Secret, StoreError};

const MEMBERS_FILE: &str = "local-members.json";

pub fn setup() -> OwnerSetup {
    OwnerSetup {
        location: location(),
        credential: credential(),
        device: None,
    }
}

/// Whether a register is stored in a local storage folder rather than in the cloud.
pub fn is_local(storage: &Storage) -> bool {
    *storage == Storage::of(&location())
}

fn location() -> RemoteLocation {
    RemoteLocation {
        bucket: Bucket::S3 {
            bucket: "local-folder".into(),
            region: None,
            endpoint: Some("https://local-folder.invalid".into()),
        },
        prefix: String::new(),
    }
}

fn credential() -> Credential {
    Credential::S3AccessKey {
        access_key_id: "local".into(),
        secret_access_key: Secret::new("local"),
    }
}

/// Stands in for the storage of every local register.
pub struct Folder(pub PathBuf);

impl Provider for Folder {
    fn store(&self, location: &RemoteLocation, _: &Credential) -> Result<RemoteStore, StoreError> {
        if *location != self::location() {
            return Err(StoreError::InvalidLocation(
                "only local registers can be used with a local storage folder".into(),
            ));
        }
        fs::create_dir_all(&self.0)?;
        RemoteStore::local(&self.0)
    }

    fn provisioner(
        &self,
        _: &RemoteLocation,
        _: &Credential,
    ) -> Result<Box<dyn Provisioner>, ProvisionError> {
        Ok(Box::new(Members(self.0.join(MEMBERS_FILE))))
    }
}

/// Keeps the members of a local register in a file next to its content.
struct Members(PathBuf);

impl Members {
    fn load(&self) -> Result<Vec<Author>, ProvisionError> {
        match fs::read(&self.0) {
            Ok(bytes) => {
                serde_json::from_slice(&bytes).map_err(|e| ProvisionError::Provider(Box::new(e)))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(ProvisionError::Provider(Box::new(e))),
        }
    }

    fn save(&self, members: &[Author]) -> Result<(), ProvisionError> {
        let bytes = serde_json::to_vec_pretty(members).map_err(io::Error::from);
        bytes
            .and_then(|bytes| fs::write(&self.0, bytes))
            .map_err(|e| ProvisionError::Provider(Box::new(e)))
    }
}

#[async_trait]
impl Provisioner for Members {
    async fn bucket_problems(&self) -> Result<Vec<BucketProblem>, ProvisionError> {
        Ok(Vec::new())
    }

    async fn check_member_management(&self) -> Result<MemberRights, ProvisionError> {
        self.load().map(|_| MemberRights::Confirmed)
    }

    async fn add_member(&self, member: &Author) -> Result<Credential, ProvisionError> {
        let mut members = self.load()?;
        members.push(member.clone());
        self.save(&members)?;
        Ok(credential())
    }

    async fn members(&self) -> Result<Vec<MemberAccess>, ProvisionError> {
        Ok((self.load()?.into_iter())
            .map(|member| MemberAccess {
                member: member.id,
                name: member.name,
            })
            .collect())
    }

    async fn revoke(&self, member: MemberId) -> Result<(), ProvisionError> {
        let mut members = self.load()?;
        members.retain(|m| m.id != member);
        self.save(&members)
    }
}

/// Records which local registers this simulated computer has access to. It accepts only the
/// placeholder credential, so a real one never ends up in a file.
pub struct Keys(pub PathBuf);

impl Keys {
    fn path(&self, register: RegisterId) -> PathBuf {
        self.0.join(register.to_string())
    }
}

impl Keychain for Keys {
    fn get(&self, register: RegisterId) -> Result<Option<KeychainEntry>, AccessError> {
        let present = self.path(register).try_exists()?;
        Ok(present.then(|| KeychainEntry::of(&credential())))
    }

    fn set(&self, register: RegisterId, entry: &KeychainEntry) -> Result<(), AccessError> {
        if *entry != KeychainEntry::of(&credential()) {
            return Err(AccessError::KeychainUnavailable(None));
        }
        fs::create_dir_all(&self.0)?;
        fs::write(self.path(register), "")?;
        Ok(())
    }

    fn delete(&self, register: RegisterId) -> Result<(), AccessError> {
        match fs::remove_file(self.path(register)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
}
