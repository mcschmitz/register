use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::AccessError;
use crate::model::{Author, FORMAT_VERSION, RegisterId};
use crate::store::RemoteLocation;

pub const LOCAL_DIR: &str = ".register";
const CONFIG_FILE: &str = "config.json";

/// `.register/config.json` in a register's root folder.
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

    pub fn load(root: &Path) -> Result<Self, AccessError> {
        let path = Self::path(root);
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Err(AccessError::NotARegister(root.to_path_buf()));
            }
            Err(e) => return Err(e.into()),
        };
        let config: Self = serde_json::from_slice(&bytes)
            .map_err(|source| AccessError::ConfigInvalid { path, source })?;
        if config.format > FORMAT_VERSION {
            return Err(AccessError::NewerFormat);
        }
        Ok(config)
    }

    /// Replaces the file atomically.
    pub fn save(&self, root: &Path) -> Result<(), AccessError> {
        let dir = root.join(LOCAL_DIR);
        std::fs::create_dir_all(&dir)?;
        hide(&dir);
        let mut file = tempfile::NamedTempFile::new_in(&dir)?;
        serde_json::to_writer_pretty(&mut file, self).map_err(io::Error::from)?;
        file.as_file_mut().flush()?;
        file.as_file().sync_all()?;
        file.persist(dir.join(CONFIG_FILE)).map_err(|e| e.error)?;
        Ok(())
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
