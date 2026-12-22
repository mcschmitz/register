use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::AccessError;
use ulid::Ulid;

use crate::model::{Author, DeviceId, FORMAT_VERSION, RegisterId};
use crate::store::RemoteLocation;
use crate::synced::{self, SyncedConfig};

pub const LOCAL_DIR: &str = ".register";
const CONFIG_FILE: &str = "config.json";
/// This folder's device id, apart from the config so that rewriting the config keeps it.
const DEVICE_FILE: &str = "device";
/// A config that is not confirmed yet: a register being created, or a member joining again.
/// Apps that do not know it find no register in the folder.
const PENDING_FILE: &str = "pending.json";
/// Code points HFS+ leaves out when it compares names.
const HFS_IGNORED: [char; 16] = [
    '\u{200c}', '\u{200d}', '\u{200e}', '\u{200f}', '\u{202a}', '\u{202b}', '\u{202c}', '\u{202d}',
    '\u{202e}', '\u{206a}', '\u{206b}', '\u{206c}', '\u{206d}', '\u{206e}', '\u{206f}', '\u{feff}',
];

/// Whether `path` is the register's own folder in `root`, or lies inside it, as the file system
/// resolves both: the net for names [`names_local_dir`] does not know. False when either is
/// missing.
pub(crate) fn resolves_into_local_dir(root: &Path, path: &Path) -> bool {
    let local = root.join(LOCAL_DIR);
    if same_file::is_same_file(&local, path).unwrap_or(false) {
        return true;
    }
    match (std::fs::canonicalize(&local), std::fs::canonicalize(path)) {
        (Ok(local), Ok(path)) => path.starts_with(local),
        _ => false,
    }
}

/// Whether a file system may take `name` for [`LOCAL_DIR`]: in any letter case, with code
/// points HFS+ ignores, or as the short name Windows gives it (its first six letters, or its
/// first two and a hash once those are taken, then `~` and a number).
pub(crate) fn names_local_dir(name: &str) -> bool {
    let visible: String = name.chars().filter(|c| !HFS_IGNORED.contains(c)).collect();
    let upper = visible.to_uppercase();
    let local = LOCAL_DIR.to_uppercase();
    if upper == local {
        return true;
    }
    let Some((stem, number)) = upper.split_once('~') else {
        return false;
    };
    let letters = &local[1..];
    let numbered = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
    let hashed = stem.len() == 6
        && stem.is_ascii()
        && stem.starts_with(&letters[..2])
        && stem[2..].bytes().all(|b| b.is_ascii_hexdigit());
    numbered && (stem == &letters[..6] || hashed)
}

/// `.register/config.json` in a register's root folder, for either kind of storage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LocalConfig {
    Bucket(RegisterConfig),
    SyncedFolder(SyncedConfig),
}

/// Read first, since the rest depends on it. Configs of registers in a bucket have no `kind`.
#[derive(Deserialize)]
struct Header {
    format: u32,
    #[serde(default)]
    kind: Option<serde_json::Value>,
}

impl LocalConfig {
    /// Fails as [`RegisterConfig::load`] does while a config is pending.
    pub fn load(root: &Path) -> Result<Self, AccessError> {
        match Self::load_pending(root)? {
            Some(Self::Bucket(pending)) => {
                return Err(match pending.role {
                    Role::Owner => AccessError::Unfinished,
                    Role::Member => AccessError::JoinAgainUnfinished,
                });
            }
            Some(Self::SyncedFolder(_)) => return Err(AccessError::InSyncedFolder),
            None => {}
        }
        Self::read(&RegisterConfig::path(root))?
            .ok_or_else(|| AccessError::NotARegister(root.to_path_buf()))
    }

    pub fn load_pending(root: &Path) -> Result<Option<Self>, AccessError> {
        Self::read(&RegisterConfig::pending_path(root))
    }

    pub fn register(&self) -> RegisterId {
        match self {
            Self::Bucket(config) => config.register,
            Self::SyncedFolder(config) => config.register,
        }
    }

    fn read(path: &Path) -> Result<Option<Self>, AccessError> {
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let invalid = |source| AccessError::ConfigInvalid {
            path: path.to_path_buf(),
            source,
        };
        let header: Header = serde_json::from_slice(&bytes).map_err(invalid)?;
        let Some(kind) = header.kind else {
            let config: RegisterConfig = serde_json::from_slice(&bytes).map_err(invalid)?;
            if config.format > FORMAT_VERSION {
                return Err(AccessError::NewerFormat);
            }
            return Ok(Some(Self::Bucket(config)));
        };
        if kind != synced::KIND || header.format != synced::FORMAT {
            return Err(AccessError::NewerFormat);
        }
        let config = serde_json::from_slice(&bytes).map_err(invalid)?;
        Ok(Some(Self::SyncedFolder(config)))
    }

    fn in_bucket(self) -> Result<RegisterConfig, AccessError> {
        match self {
            Self::Bucket(config) => Ok(config),
            Self::SyncedFolder(_) => Err(AccessError::InSyncedFolder),
        }
    }
}

/// The config of a register in a bucket.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisterConfig {
    pub format: u32,
    pub register: RegisterId,
    pub name: String,
    pub location: RemoteLocation,
    pub member: Author,
    /// Files written before roles existed belong to members.
    #[serde(default)]
    pub role: Role,
}

/// The owner's app holds the admin credential and manages members.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Owner,
    #[default]
    Member,
}

impl RegisterConfig {
    pub fn path(root: &Path) -> PathBuf {
        root.join(LOCAL_DIR).join(CONFIG_FILE)
    }

    fn pending_path(root: &Path) -> PathBuf {
        root.join(LOCAL_DIR).join(PENDING_FILE)
    }

    /// Fails with [`AccessError::Unfinished`] or [`AccessError::JoinAgainUnfinished`] while a
    /// pending config waits for confirmation, and with [`AccessError::InSyncedFolder`] for a
    /// register in a synced folder.
    pub fn load(root: &Path) -> Result<Self, AccessError> {
        LocalConfig::load(root)?.in_bucket()
    }

    pub fn load_pending(root: &Path) -> Result<Option<Self>, AccessError> {
        LocalConfig::load_pending(root)?
            .map(LocalConfig::in_bucket)
            .transpose()
    }

    /// Whether `root` holds a register's config, confirmed or not.
    pub fn exists_in(root: &Path) -> io::Result<bool> {
        Ok(Self::path(root).try_exists()? || Self::pending_path(root).try_exists()?)
    }

    /// Replaces the file atomically.
    pub fn save(&self, root: &Path) -> Result<(), AccessError> {
        self.write(root, CONFIG_FILE)
    }

    /// Writes the config as pending, for [`Self::confirm`] to make it the register's config.
    pub fn save_pending(&self, root: &Path) -> Result<(), AccessError> {
        self.write(root, PENDING_FILE)
    }

    /// Makes the pending config the register's config, in one rename.
    pub fn confirm(root: &Path) -> Result<(), AccessError> {
        std::fs::rename(Self::pending_path(root), Self::path(root))?;
        Ok(())
    }

    /// Removes the pending config, and the register's own folder if nothing else is in it.
    pub fn remove_pending(root: &Path) -> Result<(), AccessError> {
        match std::fs::remove_file(Self::pending_path(root)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
        let _ = std::fs::remove_dir(root.join(LOCAL_DIR));
        Ok(())
    }

    fn write(&self, root: &Path, name: &str) -> Result<(), AccessError> {
        let dir = root.join(LOCAL_DIR);
        std::fs::create_dir_all(&dir)?;
        hide(&dir);
        let mut file = tempfile::NamedTempFile::new_in(&dir)?;
        serde_json::to_writer_pretty(&mut file, self).map_err(io::Error::from)?;
        file.as_file_mut().flush()?;
        file.as_file().sync_all()?;
        file.persist(dir.join(name)).map_err(|e| e.error)?;
        Ok(())
    }
}

/// The device id of the register folder `root` on this computer, made up the first time. When
/// it cannot be saved, as on a read-only drive, a new one is made for each run, so that this
/// computer's activity from before is taken for another computer's until it expires.
pub fn device_in(root: &Path) -> DeviceId {
    let path = root.join(LOCAL_DIR).join(DEVICE_FILE);
    let read = || {
        let text = std::fs::read_to_string(&path).ok()?;
        Ulid::from_string(text.trim()).ok().map(DeviceId)
    };
    if let Some(device) = read() {
        return device;
    }
    let made = DeviceId(Ulid::new());
    let saved = tempfile::NamedTempFile::new_in(root.join(LOCAL_DIR)).and_then(|mut file| {
        file.write_all(made.0.to_string().as_bytes())?;
        file.as_file().sync_all()?;
        file.persist_noclobber(&path).map_err(|e| e.error)
    });
    // Another process may have saved its id first; that one counts.
    match saved {
        Ok(_) => made,
        Err(_) => read().unwrap_or(made),
    }
}

/// Hiding is cosmetic, so failures are ignored. `attrib` stands in for
/// `SetFileAttributesW`, which needs `unsafe`.
#[cfg(windows)]
fn hide(dir: &Path) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let Some(system_root) = std::env::var_os("SystemRoot") else {
        return;
    };
    let attrib = PathBuf::from(system_root)
        .join("System32")
        .join("attrib.exe");
    let _ = std::process::Command::new(attrib)
        .arg("+h")
        .arg(dir)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

#[cfg(not(windows))]
fn hide(_dir: &Path) {}
