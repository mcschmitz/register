//! The owner's side of access: turning a freshly set-up bucket into a register
//! and giving each member a credential of their own. Provider calls go through
//! a [`Provisioner`], so this logic is tested without a cloud account.

pub mod amazon;
pub mod google;
mod owner_recovery;
mod setup;

use std::fmt;
use std::path::Path;

use async_trait::async_trait;
use ulid::Ulid;

pub(crate) use owner_recovery::before_choosing_folder;
pub use owner_recovery::{open_as_owner, owned_register, replace_owner_access};
pub use setup::{OwnerSetup, SetupCodeError};

use crate::access::{
    AccessError, Invite, Keychain, KeychainEntry, RegisterConfig, Role, is_valid_name,
};
use crate::model::{Author, FORMAT_VERSION, MemberId, RegisterId, RegisterRecord};
use crate::store::{
    Bucket, CreateOutcome, Credential, RemoteLocation, RemoteStore, StoreError, keys,
};
use crate::timestamp::Timestamp;
use crate::versions::Sharer;

fn setup_command(script: &str) -> String {
    format!(
        "bash -c \"$(echo {} | base64 -d)\" register-setup",
        data_encoding::BASE64.encode(script.as_bytes())
    )
}

/// Manages one bucket's member credentials with the owner's admin credential.
#[async_trait]
pub trait Provisioner: Send + Sync {
    /// Settings the setup should have made and that are missing.
    async fn bucket_problems(&self) -> Result<Vec<BucketProblem>, ProvisionError>;

    /// Whether the credential may invite, list and remove members, found out without changing
    /// anything. Fails with [`ProvisionError::PermissionDenied`] only when the provider said that
    /// a right granted without condition is missing; [`MemberRights::Unconfirmed`] when it could
    /// not be asked, or its answer left out a right granted under a condition.
    async fn check_member_management(&self) -> Result<MemberRights, ProvisionError>;

    /// A new credential that can read, list, create and delete objects in the
    /// bucket and nothing else.
    async fn add_member(&self, member: &Author) -> Result<Credential, ProvisionError>;

    async fn members(&self) -> Result<Vec<MemberAccess>, ProvisionError>;

    /// Deletes the member's credential at the provider. Succeeds when the
    /// member has none.
    async fn revoke(&self, member: MemberId) -> Result<(), ProvisionError>;

    /// The owner's computers with owner access, as the provider lists them. Fails with
    /// [`ProvisionError::OwnerDevicesUnsupported`] where this kind of storage cannot list them,
    /// and with [`ProvisionError::NeedsStorageUpdate`] where it can once its setup is updated.
    async fn owner_devices(&self) -> Result<OwnerDevices, ProvisionError> {
        Err(ProvisionError::OwnerDevicesUnsupported)
    }

    /// Ends the owner access of `device`, one of [`Self::owner_devices`]. It can never make
    /// owner access, for this computer or another.
    async fn end_owner_device(&self, device: &str) -> Result<Ended, ProvisionError> {
        let _ = device;
        Err(ProvisionError::OwnerDevicesUnsupported)
    }

    /// Gives this computer the name the owner's other computers show for it, where the name is
    /// not given when the computer is added.
    async fn name_this_device(&self, name: &str) -> Result<(), ProvisionError> {
        let _ = name;
        Err(ProvisionError::OwnerDevicesUnsupported)
    }
}

/// One of the owner's computers with owner access to the storage.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnerDevice {
    /// Means something only to the kind of storage that gave it.
    pub id: String,
    /// What the owner called the computer; a hint, never what the list is made from.
    pub name: Option<String>,
    pub added: Option<Timestamp>,
    pub this_computer: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnerDevices {
    pub devices: Vec<OwnerDevice>,
    pub ending_takes_effect: EndingTakesEffect,
}

/// How soon a computer whose owner access was ended stops reaching the storage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum EndingTakesEffect {
    WithinAMinute,
    WithinAnHour,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ended {
    AnotherComputer,
    /// Its key no longer works, so it must forget its owner access.
    ThisComputer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemberRights {
    Confirmed,
    Unconfirmed,
}

/// What replacing the owner's access found out about the new access.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnerAccessChecked {
    /// Settings the storage should have and lacks.
    pub storage_problems: Vec<BucketProblem>,
    pub member_rights: MemberRights,
}

/// Ways to get fresh owner access, each kind of storage offering its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OwnerAccessMode {
    /// New owner access that ends every earlier one, as after a lost computer.
    ReplaceAll,
    /// Owner access for one more computer, next to those that work already.
    AddOne,
}

/// The register a setup code's storage holds, checked as when opening it as its owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnedRegister {
    pub record: RegisterRecord,
    pub(crate) needs_pending_folder: bool,
    /// Who the owner can be on this computer: everyone who shared versions there under a valid
    /// name, except the members the storage lists.
    pub identities: Vec<Sharer>,
    pub checked: OwnerAccessChecked,
}

/// Who the owner is on a computer that opens their register.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Identity {
    /// One of [`OwnedRegister::identities`].
    Known(MemberId),
    /// A new member id under this name.
    New(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberAccess {
    pub member: MemberId,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BucketProblem {
    PerFileAccessRules,
    PublicAccessPossible,
    NoDeletedFileRetention,
    NoCleanupOfInterruptedUploads,
}

impl fmt::Display for BucketProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::PerFileAccessRules => "access can be set file by file",
            Self::PublicAccessPossible => "files could be made public",
            Self::NoDeletedFileRetention => "deleted files are not kept for a while",
            Self::NoCleanupOfInterruptedUploads => "interrupted uploads are never cleaned up",
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ProvisionError {
    #[error("the name is empty, too long or contains control characters")]
    InvalidName,
    #[error("the storage is not set up safely: {}", list(.0))]
    BucketNotReady(Vec<BucketProblem>),
    #[error("this storage already holds a register")]
    BucketInUse,
    #[error("only the owner of the register can do this")]
    NotOwner,
    #[error("this setup code is for other storage than this register's")]
    OtherStorage,
    #[error("this setup code's storage holds a different register")]
    OtherRegister,
    #[error("this setup code's storage holds no register")]
    NoRegister,
    #[error("this register is already on this computer")]
    AlreadyOnThisComputer,
    #[error("the chosen name is not one of those this register's history shows")]
    UnknownIdentity,
    #[error("the storage did not accept the setup code's access")]
    SetupCodeRefused,
    #[error("the setup code's access cannot manage the register's members")]
    SetupCodeCannotManageMembers,
    #[error("members cannot be managed from the app for this kind of storage yet")]
    Unsupported,
    #[error("this kind of storage cannot show or end the owner's computers yet")]
    OwnerDevicesUnsupported,
    #[error("the storage needs an update before it can show the owner's computers")]
    NeedsStorageUpdate,
    #[error("none of the owner's computers has this id")]
    UnknownDevice,
    #[error("the saved access details cannot manage members")]
    InvalidCredential,
    #[error("the owner's access to the storage was refused")]
    PermissionDenied,
    #[error("the storage provider could not be reached")]
    Unreachable(#[source] Box<dyn std::error::Error + Send + Sync>),
    #[error("the storage provider refused the request")]
    Provider(#[source] Box<dyn std::error::Error + Send + Sync>),
    #[error(transparent)]
    Access(#[from] AccessError),
    #[error(transparent)]
    Store(#[from] StoreError),
}

fn list(problems: &[BucketProblem]) -> String {
    let parts: Vec<String> = problems.iter().map(ToString::to_string).collect();
    parts.join(", ")
}

/// A provisioner for the bucket at `location`, acting with the admin credential.
pub fn provisioner(
    location: &RemoteLocation,
    admin: &Credential,
) -> Result<Box<dyn Provisioner>, ProvisionError> {
    match (&location.bucket, admin) {
        (Bucket::Gcs { bucket }, Credential::GcsServiceAccountKey(key)) => {
            Ok(Box::new(google::GoogleProvisioner::connect(bucket, key)?))
        }
        (
            Bucket::S3 {
                bucket,
                region: Some(region),
                endpoint: None,
            },
            Credential::S3AccessKey {
                access_key_id,
                secret_access_key,
            },
        ) if location.prefix.is_empty() => Ok(Box::new(amazon::AmazonProvisioner::connect(
            bucket,
            region,
            access_key_id,
            secret_access_key,
        )?)),
        _ => Err(ProvisionError::Unsupported),
    }
}

/// The owner's provisioner, with the admin credential [`create_register`] saved.
pub fn connect(
    config: &RegisterConfig,
    keychain: &dyn Keychain,
) -> Result<Box<dyn Provisioner>, ProvisionError> {
    let entry = keychain
        .get(config.register)?
        .ok_or(AccessError::NotJoined)?;
    provisioner(&config.location, &entry.credential()?)
}

/// Writes `register.json` into the bucket from `setup`, saves the admin credential in the keychain
/// and the config into `root`. `store` and `provisioner` act with the setup's credential.
///
/// The config stays pending until the storage confirmed the record. When the storage clearly did
/// not create it, nothing is left behind; when its answer was unclear, the pending config stays,
/// and calling this again for the same folder and storage finishes that register (under the names
/// first given) or, when the storage holds another register, removes it.
pub async fn create_register(
    setup: &OwnerSetup,
    name: &str,
    owner_name: &str,
    root: &Path,
    provisioner: &dyn Provisioner,
    store: &RemoteStore,
    keychain: &dyn Keychain,
) -> Result<RegisterConfig, ProvisionError> {
    if !is_valid_name(name) || !is_valid_name(owner_name) {
        return Err(ProvisionError::InvalidName);
    }
    let pending = pending_in(root, &setup.location)?;
    let problems = provisioner.bucket_problems().await?;
    if !problems.is_empty() {
        return Err(ProvisionError::BucketNotReady(problems));
    }
    let resumed = pending.is_some();
    let config = match pending {
        Some(config) => {
            has_matching_access(keychain, config.register, &setup.credential)?;
            keychain.set(config.register, &KeychainEntry::of(&setup.credential))?;
            config
        }
        None => {
            let config = RegisterConfig {
                format: FORMAT_VERSION,
                register: RegisterId(Ulid::new()),
                name: name.trim().to_owned(),
                location: setup.location.clone(),
                member: Author {
                    id: MemberId(Ulid::new()),
                    name: owner_name.trim().to_owned(),
                },
                role: Role::Owner,
            };
            keychain.set(config.register, &KeychainEntry::of(&setup.credential))?;
            if let Err(e) = config.save_pending(root) {
                keychain.delete(config.register)?;
                return Err(e.into());
            }
            config
        }
    };
    let record = RegisterRecord {
        format: FORMAT_VERSION,
        id: config.register,
        name: config.name.clone(),
    };
    let failure = match create_record(store, &record).await {
        Created::Yes => {
            RegisterConfig::confirm(root)?;
            return Ok(config);
        }
        Created::OtherRegister => ProvisionError::BucketInUse,
        // An earlier attempt may have created the record, which this one could not see.
        Created::Refused(e) if resumed => return Err(e.into()),
        Created::Refused(e) => e.into(),
        Created::Unclear(e) => return Err(e.into()),
    };
    RegisterConfig::remove_pending(root)?;
    keychain.delete(config.register)?;
    Err(failure)
}

/// The owner's pending config in `root` for the storage at `location`, if there is one. Any other
/// register there is in the way.
fn pending_in(
    root: &Path,
    location: &RemoteLocation,
) -> Result<Option<RegisterConfig>, AccessError> {
    match RegisterConfig::load_pending(root) {
        Ok(Some(config)) if config.role == Role::Owner && config.location == *location => {
            Ok(Some(config))
        }
        Ok(None) if !RegisterConfig::exists_in(root)? => Ok(None),
        _ => Err(AccessError::AlreadyARegister(root.to_path_buf())),
    }
}

/// Finishing a pending setup may save `credential` for its register only when nothing is saved
/// for that register or exactly this, which the setup saved before it stopped. Anything else
/// belongs to a folder that took the register meanwhile, as by joining it.
fn has_matching_access(
    keychain: &dyn Keychain,
    register: RegisterId,
    credential: &Credential,
) -> Result<bool, ProvisionError> {
    match keychain.get(register)? {
        Some(saved) if saved != KeychainEntry::of(credential) => {
            Err(ProvisionError::AlreadyOnThisComputer)
        }
        Some(_) => Ok(true),
        None => Ok(false),
    }
}

enum Created {
    Yes,
    /// The storage holds another register, or something unreadable in its place.
    OtherRegister,
    /// The storage answered that it did not create the record.
    Refused(StoreError),
    /// The record may or may not have been created.
    Unclear(StoreError),
}

/// Creates `record` if absent. A record with the same id that is already there counts as
/// created: an earlier attempt, or a retried request, got through.
async fn create_record(store: &RemoteStore, record: &RegisterRecord) -> Created {
    match store.create_json(&keys::register(), record).await {
        Ok(CreateOutcome::Created) => return Created::Yes,
        Ok(CreateOutcome::AlreadyExists) => {}
        Err(e @ (StoreError::PermissionDenied(_) | StoreError::InvalidLocation(_))) => {
            return Created::Refused(e);
        }
        Err(e) => return Created::Unclear(e),
    }
    match store.read_json::<RegisterRecord>(&keys::register()).await {
        Ok(existing) if existing.id == record.id => Created::Yes,
        Ok(_) | Err(StoreError::InvalidJson { .. } | StoreError::TooLarge(_)) => {
            Created::OtherRegister
        }
        Err(e) => Created::Unclear(e),
    }
}

/// Creates a credential for a new member and returns their invite.
pub async fn invite(
    config: &RegisterConfig,
    member_name: &str,
    provisioner: &dyn Provisioner,
) -> Result<Invite, ProvisionError> {
    if !is_valid_name(member_name) {
        return Err(ProvisionError::InvalidName);
    }
    let member = Author {
        id: MemberId(Ulid::new()),
        name: member_name.trim().to_owned(),
    };
    let credential = provisioner.add_member(&member).await?;
    Ok(Invite {
        register: config.register,
        register_name: config.name.clone(),
        location: config.location.clone(),
        member,
        credential,
    })
}

#[cfg(test)]
mod tests;
