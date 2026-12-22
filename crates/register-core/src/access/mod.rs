//! Invite codes, member credentials and the local register config. This is the
//! only module that handles secrets: they go into invite codes and the
//! keychain, and nowhere else.

mod config;
mod invite;
mod keychain;
mod wire;

use std::io;
use std::path::{Path, PathBuf};

pub use config::{LOCAL_DIR, RegisterConfig, Role, device_in, new_access_in, note_new_access};
pub(crate) use config::{names_local_dir, resolves_into_local_dir};
pub use invite::{Invite, InviteCode, InviteError};
pub(crate) use invite::{is_google_issued_key, is_host_label, is_valid_name};
pub use keychain::{Keychain, KeychainEntry, MemoryKeychain, OsKeychain};
pub(crate) use wire::names_unknown_provider;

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
    #[error("this invite code is for another register")]
    OtherRegister,
    #[error("this invite code is for other storage than this register's")]
    OtherStorage,
    #[error("the storage did not accept the invite code's access")]
    InviteRefused,
    #[error("this is the owner's register; replace the owner's access with a setup code instead")]
    OwnersRegister,
    #[error("creating this register did not finish; create it again in this folder")]
    Unfinished,
    #[error("joining this register again did not finish; join again with the new invite code")]
    JoinAgainUnfinished,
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
    if RegisterConfig::exists_in(root)? {
        return Err(AccessError::AlreadyARegister(root.to_path_buf()));
    }
    // A crafted code reusing a known register id must not replace that
    // register's credential.
    if keychain.get(invite.register)?.is_some() {
        return Err(AccessError::AlreadyJoined);
    }
    let record: RegisterRecord = match store.read_json(&keys::register()).await {
        Ok(record) => record,
        Err(StoreError::InvalidJson { .. } | StoreError::TooLarge(_)) => {
            return Err(AccessError::WrongRegister);
        }
        Err(StoreError::PermissionDenied(_)) => return Err(AccessError::InviteRefused),
        Err(e) => return Err(e.into()),
    };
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

/// Makes an invite to the register in `root`, in the same storage, this computer's access to it,
/// once `store`, connected with the invite, holds that register. From then on this computer acts
/// as the invited member. Needs nothing from the access it replaces.
///
/// The new config is written as pending and the register's config removed before the keychain
/// changes, so no app can open the folder with the new member and the old access, or the other
/// way round. The pending config becomes the register's config last. When the keychain refuses,
/// the old config is put back; when this stops part-way, the folder stays closed until joining
/// again finishes.
pub async fn join_again(
    invite: &Invite,
    root: &Path,
    store: &RemoteStore,
    keychain: &dyn Keychain,
) -> Result<RegisterConfig, AccessError> {
    let (config, earlier) = match RegisterConfig::load_pending(root)? {
        Some(pending) if pending.role == Role::Member => (pending, None),
        Some(_) => return Err(AccessError::Unfinished),
        None => {
            let config = RegisterConfig::load(root)?;
            (config.clone(), Some(config))
        }
    };
    if config.role == Role::Owner {
        return Err(AccessError::OwnersRegister);
    }
    if invite.register != config.register {
        return Err(AccessError::OtherRegister);
    }
    // A crafted code with this register's id must not send its saved access to other storage.
    if invite.location != config.location {
        return Err(AccessError::OtherStorage);
    }
    let record: RegisterRecord = match store.read_json(&keys::register()).await {
        Ok(record) => record,
        Err(StoreError::NotFound(_) | StoreError::InvalidJson { .. } | StoreError::TooLarge(_)) => {
            return Err(AccessError::WrongRegister);
        }
        Err(StoreError::PermissionDenied(_)) => return Err(AccessError::InviteRefused),
        Err(e) => return Err(e.into()),
    };
    if record.id != config.register {
        return Err(AccessError::WrongRegister);
    }
    if record.format > FORMAT_VERSION {
        return Err(AccessError::NewerFormat);
    }
    let joined = RegisterConfig {
        name: record.name,
        member: invite.member.clone(),
        ..config
    };
    joined.save_pending(root)?;
    if earlier.is_some()
        && let Err(e) = std::fs::remove_file(RegisterConfig::path(root))
    {
        RegisterConfig::remove_pending(root)?;
        return Err(e.into());
    }
    if let Err(e) = keychain.set(joined.register, &KeychainEntry::of(&invite.credential)) {
        if let Some(earlier) = earlier {
            earlier.save(root)?;
            RegisterConfig::remove_pending(root)?;
        }
        return Err(e);
    }
    RegisterConfig::confirm(root)?;
    Ok(joined)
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
