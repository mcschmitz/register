use std::collections::HashMap;
use std::fmt;
use std::sync::Mutex;

use super::AccessError;
use super::wire::{self, CredentialForm};
use crate::model::RegisterId;
use crate::store::Credential;

const SERVICE: &str = "Register";
const ENTRY_FORMAT: u8 = 1;

/// Holds one member credential per register. Calls may block while the
/// operating system asks the user for permission.
pub trait Keychain: Send + Sync {
    fn get(&self, register: RegisterId) -> Result<Option<KeychainEntry>, AccessError>;
    fn set(&self, register: RegisterId, entry: &KeychainEntry) -> Result<(), AccessError>;
    /// Succeeds when there is no entry.
    fn delete(&self, register: RegisterId) -> Result<(), AccessError>;
}

/// A credential in its stored form; opaque to [`Keychain`] implementations.
#[derive(Clone, PartialEq, Eq)]
pub struct KeychainEntry(Vec<u8>);

impl KeychainEntry {
    pub fn of(credential: &Credential) -> Self {
        let mut bytes = vec![ENTRY_FORMAT];
        bytes.extend(wire::pack(&CredentialForm::from(credential)));
        Self(bytes)
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn credential(&self) -> Result<Credential, AccessError> {
        match self.0.split_first() {
            Some((&ENTRY_FORMAT, packed)) => wire::unpack::<CredentialForm>(packed)
                .map(Into::into)
                .ok_or(AccessError::KeychainEntryDamaged),
            _ => Err(AccessError::KeychainEntryDamaged),
        }
    }
}

impl fmt::Debug for KeychainEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("KeychainEntry(..)")
    }
}

/// The macOS Keychain, the Windows Credential Manager or the Secret Service
/// on Linux.
#[derive(Debug, Default)]
pub struct OsKeychain;

impl Keychain for OsKeychain {
    fn get(&self, register: RegisterId) -> Result<Option<KeychainEntry>, AccessError> {
        match os_entry(register)?.get_secret() {
            Ok(bytes) => Ok(Some(KeychainEntry(bytes))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(os_error(e)),
        }
    }

    fn set(&self, register: RegisterId, entry: &KeychainEntry) -> Result<(), AccessError> {
        os_entry(register)?.set_secret(&entry.0).map_err(os_error)
    }

    fn delete(&self, register: RegisterId) -> Result<(), AccessError> {
        match os_entry(register)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(os_error(e)),
        }
    }
}

fn os_entry(register: RegisterId) -> Result<keyring::Entry, AccessError> {
    keyring::Entry::new(SERVICE, &register.to_string()).map_err(os_error)
}

/// Some variants carry the stored bytes, so only the platform's own error is
/// kept as a source.
fn os_error(error: keyring::Error) -> AccessError {
    match error {
        keyring::Error::TooLong(..) => AccessError::KeychainEntryTooLarge,
        keyring::Error::PlatformFailure(source) | keyring::Error::NoStorageAccess(source) => {
            AccessError::KeychainUnavailable(Some(source))
        }
        _ => AccessError::KeychainUnavailable(None),
    }
}

/// For tests and for running without a system keychain.
#[derive(Debug, Default)]
pub struct MemoryKeychain(Mutex<HashMap<RegisterId, KeychainEntry>>);

impl Keychain for MemoryKeychain {
    fn get(&self, register: RegisterId) -> Result<Option<KeychainEntry>, AccessError> {
        Ok(self.entries().get(&register).cloned())
    }

    fn set(&self, register: RegisterId, entry: &KeychainEntry) -> Result<(), AccessError> {
        self.entries().insert(register, entry.clone());
        Ok(())
    }

    fn delete(&self, register: RegisterId) -> Result<(), AccessError> {
        self.entries().remove(&register);
        Ok(())
    }
}

impl MemoryKeychain {
    fn entries(&self) -> std::sync::MutexGuard<'_, HashMap<RegisterId, KeychainEntry>> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}
