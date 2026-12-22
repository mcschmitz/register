use std::path::Path;

use ulid::Ulid;

use super::{
    Identity, MemberRights, OwnedRegister, OwnerAccessChecked, OwnerSetup, ProvisionError,
    Provisioner, has_matching_access, pending_in,
};
use crate::access::{AccessError, Keychain, KeychainEntry, RegisterConfig, Role, is_valid_name};
use crate::model::{Author, FORMAT_VERSION, MemberId, RegisterId, RegisterRecord};
use crate::store::{Credential, RemoteStore, StoreError, keys};
use crate::versions;

/// Makes the setup's credential the owner's access to the register `config` describes, once the
/// setup names the same storage, the storage holds this register and the credential can manage
/// it and its members (see `check_owner_rights`). Needs nothing from the access it replaces.
/// `store` and `provisioner` act with the setup's credential. The saved access stays as it was
/// when anything fails.
pub async fn replace_owner_access(
    config: &RegisterConfig,
    setup: &OwnerSetup,
    provisioner: &dyn Provisioner,
    store: &RemoteStore,
    keychain: &dyn Keychain,
) -> Result<OwnerAccessChecked, ProvisionError> {
    if config.role != Role::Owner {
        return Err(ProvisionError::NotOwner);
    }
    if setup.location != config.location {
        return Err(ProvisionError::OtherStorage);
    }
    if read_register(store).await?.id != config.register {
        return Err(ProvisionError::OtherRegister);
    }
    let checked = check_owner_rights(provisioner).await?;
    keychain.set(config.register, &KeychainEntry::of(&setup.credential))?;
    Ok(checked)
}

/// The register a setup code's storage holds, the people who can be its owner on this computer,
/// and whether the code is owner access to it. Changes nothing. Refused when this computer
/// already has that register, so that a code for other storage that copies a register's id
/// cannot take its place.
pub async fn owned_register(
    provisioner: &dyn Provisioner,
    store: &RemoteStore,
    keychain: &dyn Keychain,
) -> Result<OwnedRegister, ProvisionError> {
    owned(provisioner, store, keychain, OwnerFolder::New, None).await
}

pub(crate) async fn before_choosing_folder(
    setup: &OwnerSetup,
    provisioner: &dyn Provisioner,
    store: &RemoteStore,
    keychain: &dyn Keychain,
) -> Result<OwnedRegister, ProvisionError> {
    owned(
        provisioner,
        store,
        keychain,
        OwnerFolder::NotChosen(&setup.credential),
        None,
    )
    .await
}

/// Makes `root` a folder of the register the setup's storage holds, owned by this computer as
/// `me`, with the setup's credential as its access. Writes nothing to the storage. Checks what
/// [`owned_register`] checks, again, and that `root` holds no register. With `earlier`, what
/// [`owned_register`] found for the same setup, the history is not read again: `me` must be one
/// of the identities it found that is still no member, and the storage must still hold that
/// register. Written like a new register, so that doing it again in the same folder with the
/// same storage finishes an attempt that stopped part-way.
pub async fn open_as_owner(
    setup: &OwnerSetup,
    earlier: Option<&OwnedRegister>,
    me: &Identity,
    root: &Path,
    provisioner: &dyn Provisioner,
    store: &RemoteStore,
    keychain: &dyn Keychain,
) -> Result<(RegisterConfig, OwnerAccessChecked), ProvisionError> {
    let pending = pending_in(root, &setup.location)?;
    let needs_pending = earlier.is_some_and(|check| check.needs_pending_folder);
    let folder = match &pending {
        Some(config) => {
            let saved = has_matching_access(keychain, config.register, &setup.credential)?;
            if needs_pending && !saved {
                return Err(ProvisionError::AlreadyOnThisComputer);
            }
            OwnerFolder::Pending(config.register)
        }
        None if needs_pending => return Err(ProvisionError::AlreadyOnThisComputer),
        None => OwnerFolder::New,
    };
    let owned = owned(provisioner, store, keychain, folder, earlier).await?;
    let member = match me {
        Identity::Known(id) => (owned.identities.iter())
            .find(|sharer| sharer.author.id == *id)
            .map(|sharer| sharer.author.clone())
            .ok_or(ProvisionError::UnknownIdentity)?,
        Identity::New(name) if is_valid_name(name) => Author {
            id: MemberId(Ulid::new()),
            name: name.trim().to_owned(),
        },
        Identity::New(_) => return Err(ProvisionError::InvalidName),
    };
    let config = RegisterConfig {
        format: FORMAT_VERSION,
        register: owned.record.id,
        name: owned.record.name,
        location: setup.location.clone(),
        member,
        role: Role::Owner,
    };
    if pending_in(root, &setup.location)? != pending
        || RegisterConfig::path(root)
            .try_exists()
            .map_err(AccessError::from)?
    {
        return Err(AccessError::AlreadyARegister(root.to_owned()).into());
    }
    let saved = has_matching_access(keychain, config.register, &setup.credential)?;
    if (needs_pending && !saved) || (pending.is_none() && saved) {
        return Err(ProvisionError::AlreadyOnThisComputer);
    }
    config.save_pending(root)?;
    if let Err(e) = keychain.set(config.register, &KeychainEntry::of(&setup.credential)) {
        if pending.is_none() {
            RegisterConfig::remove_pending(root)?;
        }
        return Err(e.into());
    }
    RegisterConfig::confirm(root)?;
    Ok((config, owned.checked))
}

enum OwnerFolder<'a> {
    New,
    NotChosen(&'a Credential),
    Pending(RegisterId),
}

async fn owned(
    provisioner: &dyn Provisioner,
    store: &RemoteStore,
    keychain: &dyn Keychain,
    folder: OwnerFolder<'_>,
    earlier: Option<&OwnedRegister>,
) -> Result<OwnedRegister, ProvisionError> {
    let record = read_register(store).await?;
    if earlier.is_some_and(|earlier| earlier.record.id != record.id) {
        return Err(ProvisionError::OtherRegister);
    }
    if record.format > FORMAT_VERSION {
        return Err(AccessError::NewerFormat.into());
    }
    let needs_pending_folder = match folder {
        OwnerFolder::NotChosen(key) => has_matching_access(keychain, record.id, key)?,
        OwnerFolder::Pending(id) if id != record.id => return Err(ProvisionError::OtherRegister),
        OwnerFolder::New if keychain.get(record.id)?.is_some() => {
            return Err(ProvisionError::AlreadyOnThisComputer);
        }
        _ => false,
    };
    let checked = check_owner_rights(provisioner).await?;
    let members: Vec<MemberId> = match provisioner.members().await {
        Ok(members) => members.into_iter().map(|access| access.member).collect(),
        Err(ProvisionError::Unsupported) => Vec::new(),
        Err(e) => return Err(e),
    };
    let mut identities = match earlier {
        Some(earlier) => earlier.identities.clone(),
        None => match versions::sharers(store).await {
            Err(StoreError::PermissionDenied(_)) => return Err(ProvisionError::SetupCodeRefused),
            other => other?,
        },
    };
    // A name the app would not accept from the owner could come from a crafted version record.
    identities.retain(|sharer| {
        !members.contains(&sharer.author.id) && is_valid_name(&sharer.author.name)
    });
    Ok(OwnedRegister {
        record,
        needs_pending_folder,
        identities,
        checked,
    })
}

/// The register the storage holds, read with the setup's credential. A record the app cannot
/// read, such as one with a name it would not accept, is no register.
async fn read_register(store: &RemoteStore) -> Result<RegisterRecord, ProvisionError> {
    match store.read_json(&keys::register()).await {
        Ok(record) => Ok(record),
        Err(StoreError::NotFound(_) | StoreError::InvalidJson { .. } | StoreError::TooLarge(_)) => {
            Err(ProvisionError::NoRegister)
        }
        Err(StoreError::PermissionDenied(_)) => Err(ProvisionError::SetupCodeRefused),
        Err(e) => Err(e.into()),
    }
}

/// Whether the provisioner's credential is owner access: it must read the bucket's settings,
/// which a member's cannot, and manage members. A check of the member rights that cannot be
/// carried out, or whose answer leaves out a right granted under a condition, does not refuse
/// it, since the old access may be gone; the result says so.
async fn check_owner_rights(
    provisioner: &dyn Provisioner,
) -> Result<OwnerAccessChecked, ProvisionError> {
    let storage_problems = match provisioner.bucket_problems().await {
        Err(ProvisionError::PermissionDenied) => return Err(ProvisionError::SetupCodeRefused),
        other => other?,
    };
    let member_rights = match provisioner.check_member_management().await {
        Ok(rights) => rights,
        Err(ProvisionError::PermissionDenied) => {
            return Err(ProvisionError::SetupCodeCannotManageMembers);
        }
        Err(_) => MemberRights::Unconfirmed,
    };
    Ok(OwnerAccessChecked {
        storage_problems,
        member_rights,
    })
}
