use std::collections::BTreeSet;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};
use ulid::Ulid;

use super::{Result, VersionsError, project_name};
use crate::access::{LOCAL_DIR, resolves_into_local_dir};
use crate::model::{ContentHash, ProjectId, RelPath, Version};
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
    /// Local files the app renamed to keep them next to a version's file. Scans list them
    /// whatever the ignore rules say, like the checked-out version's files.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub kept: BTreeSet<RelPath>,
    /// The folder was found missing. Until a check finds a folder at its name as it was, that
    /// folder is compared with the checked-out version before anything uses it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gone: bool,
    /// The files the last scan without problems found, as [`listing`](super::working_copy::listing):
    /// unlike the cache, it covers every file, also those modified too recently to be cached.
    /// Cleared by operations that change the folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<ContentHash>,
}

impl StateFile {
    pub fn is_empty(&self) -> bool {
        self.checked_out.is_none() && self.publishing.is_none() && self.kept.is_empty()
    }

    /// Whether the record holds a version, so that its folder is the project's. A record with
    /// only kept paths, left by an interrupted operation, claims no folder.
    pub fn holds_a_version(&self) -> bool {
        self.checked_out.is_some() || self.publishing.is_some()
    }

    /// Records `version` as on this computer. Kept paths it lists, in any letter case as scans
    /// match them, are its files now, so they need no exemption of their own any more.
    pub fn check_out(&mut self, version: Version) {
        if !self.kept.is_empty() {
            let listed: BTreeSet<String> = (version.files.iter())
                .map(|file| file.path.as_str().to_lowercase())
                .collect();
            self.kept
                .retain(|path| !listed.contains(&path.as_str().to_lowercase()));
        }
        self.checked_out = Some(version);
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

/// `adding/<id>.json`: a folder being shared for the first time, with the note for its
/// version 1. Its project does not exist in the register until that version is created, so it
/// is kept apart from the projects' records and nothing that works on projects reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct AddingFile {
    #[serde(deserialize_with = "project_folder")]
    pub folder: String,
    pub message: String,
}

trait Record: Serialize + DeserializeOwned {
    const DIR: &'static str;

    fn folder(&self) -> &str;
}

impl Record for StateFile {
    const DIR: &'static str = "projects";

    fn folder(&self) -> &str {
        &self.folder
    }
}

impl Record for AddingFile {
    const DIR: &'static str = "adding";

    fn folder(&self) -> &str {
        &self.folder
    }
}

fn dir<T: Record>(root: &Path) -> PathBuf {
    root.join(LOCAL_DIR).join(T::DIR)
}

fn path<T: Record>(root: &Path, project: ProjectId) -> PathBuf {
    dir::<T>(root).join(format!("{project}.json"))
}

pub(super) async fn load(root: &Path, project: ProjectId) -> Result<Option<StateFile>> {
    read(root, project).await
}

pub(super) async fn save(root: &Path, project: ProjectId, state: Option<&StateFile>) -> Result<()> {
    write(root, project, state).await
}

pub(super) async fn load_adding(root: &Path, project: ProjectId) -> Result<Option<AddingFile>> {
    read(root, project).await
}

pub(super) async fn save_adding(
    root: &Path,
    project: ProjectId,
    adding: Option<&AddingFile>,
) -> Result<()> {
    write(root, project, adding).await
}

async fn read<T: Record>(root: &Path, project: ProjectId) -> Result<Option<T>> {
    let bytes = match tokio::fs::read(path::<T>(root, project)).await {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let record: T = serde_json::from_slice(&bytes).map_err(VersionsError::DamagedState)?;
    if resolves_into_local_dir(root, &root.join(record.folder())) {
        let error = serde_json::Error::custom("the project folder is Register's own folder");
        return Err(VersionsError::DamagedState(error));
    }
    Ok(Some(record))
}

/// Replaces the file atomically, or removes it for `None`.
async fn write<T: Record>(root: &Path, project: ProjectId, record: Option<&T>) -> Result<()> {
    let path = path::<T>(root, project);
    let Some(record) = record else {
        return match tokio::fs::remove_file(&path).await {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        };
    };
    let bytes = serde_json::to_vec(record).map_err(io::Error::other)?;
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

/// The folders of every project with local state, apart from `except`, and of every folder
/// being added.
pub(super) async fn folders(root: &Path, except: Option<ProjectId>) -> Result<Vec<String>> {
    let mut folders: Vec<String> = (all::<StateFile>(root).await?.into_iter())
        .filter(|(project, state)| Some(*project) != except && state.holds_a_version())
        .map(|(_, state)| state.folder)
        .collect();
    folders.extend(
        adding(root)
            .await?
            .into_iter()
            .map(|(_, adding)| adding.folder),
    );
    Ok(folders)
}

/// Every project with local state that can be read.
pub(super) async fn readable_states(root: &Path) -> Result<Vec<(ProjectId, StateFile)>> {
    let mut found = Vec::new();
    for project in ids::<StateFile>(root).await? {
        if let Ok(Some(state)) = read(root, project).await {
            found.push((project, state));
        }
    }
    Ok(found)
}

/// Every folder being added. A record that cannot be read claims nothing: it holds no content,
/// and its folder can be added again.
pub(super) async fn adding(root: &Path) -> Result<Vec<(ProjectId, AddingFile)>> {
    let mut found = Vec::new();
    for project in ids::<AddingFile>(root).await? {
        if let Ok(Some(adding)) = load_adding(root, project).await {
            found.push((project, adding));
        }
    }
    Ok(found)
}

async fn all<T: Record>(root: &Path) -> Result<Vec<(ProjectId, T)>> {
    let mut found = Vec::new();
    for project in ids::<T>(root).await? {
        if let Some(record) = read(root, project).await? {
            found.push((project, record));
        }
    }
    Ok(found)
}

async fn ids<T: Record>(root: &Path) -> Result<Vec<ProjectId>> {
    let mut entries = match tokio::fs::read_dir(dir::<T>(root)).await {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut ids = Vec::new();
    while let Some(entry) = entries.next_entry().await? {
        let file_name = entry.file_name();
        let id = file_name
            .to_str()
            .and_then(|name| name.strip_suffix(".json"))
            .and_then(|id| Ulid::from_string(id).ok());
        ids.extend(id.map(ProjectId));
    }
    Ok(ids)
}
