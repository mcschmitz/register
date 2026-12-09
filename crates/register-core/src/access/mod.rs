//! Invite codes, member credentials and the local register config. This is the
//! only module that handles secrets: they go into invite codes and the
//! keychain, and nowhere else.

mod config;
mod invite;
mod keychain;
mod wire;

use std::io;
use std::path::{Path, PathBuf};

pub use config::{LOCAL_DIR, RegisterConfig, Role};
pub(crate) use config::{names_local_dir, resolves_into_local_dir};
pub use invite::{Invite, InviteCode, InviteError};
pub(crate) use invite::{is_google_issued_key, is_valid_name};
pub use keychain::{Keychain, KeychainEntry, MemoryKeychain, OsKeychain};

use crate::model::{FORMAT_VERSION, RegisterRecord};
use crate::store::{RemoteStore, StoreError, keys};

#[derive(Debug, thiserror::Error)]
pub enum AccessError {
    #[error("{} already belongs to a register", .0.display())]
    AlreadyARegister(PathBuf),
    #[error("{} is not a register folder", .0.display())]
    NotARegister(PathBuf),
    #[error("this computer has already joined this register")]
    AlreadyJoined,
    #[error("this computer has no access to this register; join it again with an invite code")]
    NotJoined,
    #[error("the invite code does not belong to the register it points to")]
    WrongRegister,
    #[error("this register was made by a newer version of Register")]
    NewerFormat,
    #[error("the register settings in {} could not be read", .path.display())]
    ConfigInvalid {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("the password storage of this computer is not available")]
    KeychainUnavailable(#[source] Option<Box<dyn std::error::Error + Send + Sync>>),
    #[error("the access details saved on this computer are damaged; join the register again")]
    KeychainEntryDamaged,
    #[error("the access details are too large for the password storage of this computer")]
    KeychainEntryTooLarge,
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// Checks that `store`, connected with the invite's location and credential,
/// holds the invited register, then saves the credential in the keychain and
/// writes the config into `root`. Leaves nothing behind when it fails.
pub async fn join(
    invite: &Invite,
    root: &Path,
    store: &RemoteStore,
    keychain: &dyn Keychain,
) -> Result<RegisterConfig, AccessError> {
    if RegisterConfig::path(root).try_exists()? {
        return Err(AccessError::AlreadyARegister(root.to_path_buf()));
    }
    // A crafted code reusing a known register id must not replace that
    // register's credential.
    if keychain.get(invite.register)?.is_some() {
        return Err(AccessError::AlreadyJoined);
    }
    let record: RegisterRecord = store.read_json(&keys::register()).await?;
    if record.id != invite.register {
        return Err(AccessError::WrongRegister);
    }
    if record.format > FORMAT_VERSION {
        return Err(AccessError::NewerFormat);
    }
    let config = RegisterConfig {
        format: FORMAT_VERSION,
        register: record.id,
        name: record.name,
        location: invite.location.clone(),
        member: invite.member.clone(),
        role: Role::Member,
    };
    keychain.set(invite.register, &KeychainEntry::of(&invite.credential))?;
    if let Err(e) = config.save(root) {
        keychain.delete(invite.register)?;
        return Err(e);
    }
    Ok(config)
}

pub fn connect(
    config: &RegisterConfig,
    keychain: &dyn Keychain,
) -> Result<RemoteStore, AccessError> {
    let entry = keychain
        .get(config.register)?
        .ok_or(AccessError::NotJoined)?;
    Ok(RemoteStore::connect(
        &config.location,
        &entry.credential()?,
    )?)
}

#[cfg(test)]
mod tests;
