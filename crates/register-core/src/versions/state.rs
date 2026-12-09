use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};
use ulid::Ulid;

use super::{Result, VersionsError, project_name};
use crate::access::{LOCAL_DIR, resolves_into_local_dir};
use crate::model::{ProjectId, Version};
use crate::scan::ScanCache;

/// `projects/<id>.json` in the register's local folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct StateFile {
    /// The project folder inside the register, spelled as on this computer.
    #[serde(deserialize_with = "project_folder")]
    pub folder: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_out: Option<Version>,
    /// Recorded before the version is created, so that a create whose outcome never reached
    /// this app is recognised as its own later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publishing: Option<Version>,
    #[serde(default)]
    pub cache: ScanCache,
}

impl StateFile {
    pub fn is_empty(&self) -> bool {
        self.checked_out.is_none() && self.publishing.is_none()
    }
}

/// Every operation joins the folder onto the register's root, so a record that names anything
/// else, whoever wrote it, would point the project at another place on this computer.
fn project_folder<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let folder = String::deserialize(deserializer)?;
    match project_name(&folder) {
        Ok(_) => Ok(folder),
        Err(_) => Err(D::Error::custom("not a project folder in the register")),
    }
}

fn projects_dir(root: &Path) -> PathBuf {
    root.join(LOCAL_DIR).join("projects")
}

fn path(root: &Path, project: ProjectId) -> PathBuf {
    projects_dir(root).join(format!("{project}.json"))
}

pub(super) async fn load(root: &Path, project: ProjectId) -> Result<Option<StateFile>> {
    let bytes = match tokio::fs::read(path(root, project)).await {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let state: StateFile = serde_json::from_slice(&bytes).map_err(VersionsError::DamagedState)?;
    if resolves_into_local_dir(root, &root.join(&state.folder)) {
        let error = serde_json::Error::custom("the project folder is Register's own folder");
        return Err(VersionsError::DamagedState(error));
    }
    Ok(Some(state))
}

/// Replaces the file atomically, or removes it for `None`.
pub(super) async fn save(root: &Path, project: ProjectId, state: Option<&StateFile>) -> Result<()> {
    let path = path(root, project);
    let Some(state) = state else {
        return match tokio::fs::remove_file(&path).await {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        };
    };
    let bytes = serde_json::to_vec(state).map_err(io::Error::other)?;
    tokio::task::spawn_blocking(move || write_atomically(&path, &bytes))
        .await
        .map_err(io::Error::other)??;
    Ok(())
}

fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("state file has no folder"))?;
    std::fs::create_dir_all(dir)?;
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    Ok(())
}

/// The folders of every project with local state.
pub(super) async fn folders(root: &Path) -> Result<Vec<String>> {
    let mut entries = match tokio::fs::read_dir(projects_dir(root)).await {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut folders = Vec::new();
    while let Some(entry) = entries.next_entry().await? {
        let file_name = entry.file_name();
        let id = file_name
            .to_str()
            .and_then(|name| name.strip_suffix(".json"))
            .and_then(|id| Ulid::from_string(id).ok());
        if let Some(id) = id
            && let Some(state) = load(root, ProjectId(id)).await?
        {
            folders.push(state.folder);
        }
    }
    Ok(folders)
}
