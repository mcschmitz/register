//! The only coordination between members is creating version `n + 1` only if it does not exist
//! yet. Local state is recorded before and after that create, so every interruption leaves a
//! state the next operation can resolve.

mod adding;
mod apply;
mod backups;
mod existing;
mod operations;
mod plan;
mod remote;
mod state;
mod working_copy;

#[cfg(test)]
mod adding_tests;
#[cfg(test)]
mod existing_tests;
#[cfg(test)]
mod operation_tests;
#[cfg(test)]
mod returned_tests;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use tokio::sync::OwnedMutexGuard;
use ulid::Ulid;
use unicode_normalization::UnicodeNormalization;

use crate::access::{LOCAL_DIR, names_local_dir};
use crate::model::{
    Author, DeviceId, FORMAT_VERSION, FileEntry, ProjectId, RelPath, TrashRetention, Version,
};
use crate::scan::{LinkOnTheWay, Problem};
use crate::store::{RemoteStore, StoreError};
use crate::timestamp::Timestamp;

pub use adding::{AddTurn, Adding};
pub use backups::{Backup, Staged};
pub use existing::{Absent, AbsentAnswer, FolderComparison, FolderPlan};
pub use operations::{Applied, RestoreOutcome, RestorePlan, Restored};
pub use plan::{Choice, Choices, Conflict, UpdatePlan};
pub use remote::{HistoryEntry, ProjectList, ProjectSummary, Sharer, UnreadableProject, sharers};
pub use working_copy::{ProjectState, Status, WorkingCopy};

const PARALLEL_TRANSFERS: usize = 8;

type ProjectLocks = HashMap<ProjectId, Arc<tokio::sync::Mutex<()>>>;

/// A register folder on this computer and its bucket, as used by one member.
#[derive(Clone, Debug)]
pub struct Register {
    root: PathBuf,
    store: RemoteStore,
    author: Author,
    device: DeviceId,
    locks: Arc<Mutex<ProjectLocks>>,
    /// Projects seen erased, which stays so for good; listing projects skips them unread.
    erased: Arc<Mutex<HashSet<ProjectId>>>,
    adds: Arc<adding::AddQueue>,
    /// Held while a folder name is claimed for a project, by an add or by a project taking a
    /// folder under a new name, so that two never claim the same folder.
    claims: Arc<tokio::sync::Mutex<()>>,
    /// Hashes from the last comparison of a folder with a project that is not on this computer,
    /// so that using the folder afterwards does not read every file again.
    compared: Arc<Mutex<Option<existing::Compared>>>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PublishOutcome {
    Published(Version),
    /// Another version was published after the one this was based on. Nothing changed
    /// locally: update, then publish again.
    SomeonePublishedFirst,
}

#[derive(Debug, thiserror::Error)]
pub enum VersionsError {
    #[error("the project is not on this computer")]
    NotDownloaded,
    #[error("the project does not exist in the register")]
    ProjectNotFound,
    #[error("there is no folder {0:?} in the register")]
    FolderNotFound(String),
    #[error("{name:?} cannot be used as a project folder: {reason}")]
    InvalidFolderName { name: String, reason: String },
    #[error("the folder {0:?} is already a project")]
    AlreadyAProject(String),
    #[error("a project named {0:?} already exists in the register")]
    NameTaken(String),
    #[error("some files need attention first")]
    Blocked(Vec<Problem>),
    #[error("there are no changes to publish")]
    NothingToPublish,
    #[error("the version would list {files} files, more than one version can hold")]
    TooManyFiles { files: usize },
    #[error("the note is too long for the version to be stored")]
    NoteTooLong,
    #[error("the project is already in the trash")]
    AlreadyInTrash,
    #[error("the project is not in the trash")]
    NotInTrash,
    /// The version moves the project to the trash, so it has no files to bring to the folder.
    #[error("the project is in the trash")]
    InTrash,
    #[error("the project is already on this computer")]
    AlreadyDownloaded,
    #[error("version {to} is older than version {checked_out}, which is on this computer")]
    OlderThanCheckedOut { to: u64, checked_out: u64 },
    #[error("there is already a folder {0:?} with other files in it")]
    FolderInUse(String),
    /// A choice names a path that is not different in the compared folder, as when it was
    /// made for another comparison.
    #[error("{0:?} is not one of the files that differ")]
    NotCompared(RelPath),
    /// The folder was missing and a folder is at its name again that differs from what it
    /// held. It is compared with the checked-out version before anything uses it.
    #[error("the folder {0:?} is back but differs from the version on this computer")]
    FolderReturned(String),
    /// Only a project whose folder is missing can be given another folder.
    #[error("the project's folder is there")]
    FolderNotMissing,
    /// Using a folder that came back needs to know whether the files it lacks come back.
    #[error("it is not chosen whether the files the folder lacks come back")]
    AbsentNotChosen,
    /// The folder no longer holds what its comparison read, as when it was replaced meanwhile.
    #[error("the folder {0:?} changed after it was compared")]
    ChangedSinceCompared(String),
    /// The files the folder lacks are not the ones the answer about them was given for.
    #[error("the files the folder lacks changed since it was compared")]
    AbsentChanged,
    /// The folder was compared with another version than the one now on this computer.
    #[error("the folder was compared with another version")]
    ComparedWithOtherVersion,
    #[error("the project has changes that are not published")]
    UnpublishedChanges,
    /// `path` is relative to the register folder.
    #[error(
        "{path:?} could not be changed; if another program is using it, close it and try again"
    )]
    CannotChangeFile {
        path: String,
        #[source]
        source: io::Error,
    },
    /// The project folder, or a folder in it on the way to a file the operation needed, is a
    /// link to another place, so nothing was done through it. The path is relative to the
    /// register folder.
    #[error("{0:?} is a link to another place; Register changes nothing through links")]
    Link(String),
    #[error("some files of the project are no longer stored")]
    MissingContent,
    #[error("it was cancelled before anything on this computer changed")]
    Cancelled,
    #[error("version {number} of the project is damaged: {reason}")]
    DamagedVersion {
        project: ProjectId,
        number: u64,
        reason: String,
    },
    #[error("version {number} of the project was published by a newer version of Register")]
    UnsupportedFormat { number: u64, format: u32 },
    #[error("the project's record on this computer could not be read")]
    DamagedState(#[source] serde_json::Error),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Io(io::Error),
}

pub type Result<T, E = VersionsError> = std::result::Result<T, E>;

impl From<io::Error> for VersionsError {
    fn from(error: io::Error) -> Self {
        match LinkOnTheWay::in_error(&error) {
            Some(link) => Self::Link(link.0.clone()),
            None => Self::Io(error),
        }
    }
}

impl VersionsError {
    /// `path` is relative to the register folder.
    pub(super) fn cannot_change(path: String, source: io::Error) -> Self {
        match Self::from(source) {
            Self::Io(source) => Self::CannotChangeFile { path, source },
            link => link,
        }
    }
}

impl Register {
    pub fn new(root: impl Into<PathBuf>, store: RemoteStore, author: Author) -> Self {
        Self {
            root: root.into(),
            store,
            author,
            device: DeviceId(Ulid::new()),
            locks: Arc::default(),
            erased: Arc::default(),
            adds: Arc::default(),
            claims: Arc::default(),
            compared: Arc::default(),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn store(&self) -> &RemoteStore {
        &self.store
    }

    /// This register folder on this computer, as activity events name it.
    pub fn with_device(self, device: DeviceId) -> Self {
        Self { device, ..self }
    }

    pub fn device(&self) -> DeviceId {
        self.device
    }

    pub fn author(&self) -> &Author {
        &self.author
    }

    /// Publishes a version marked as deleted. The project's files stay stored, so any member
    /// can bring it back until its time in the trash, `retention`, has run out.
    pub async fn trash(
        &self,
        project: ProjectId,
        message: &str,
        retention: TrashRetention,
    ) -> Result<PublishOutcome> {
        let latest = self
            .latest(project)
            .await?
            .ok_or(VersionsError::ProjectNotFound)?;
        let current = self.read_version(project, latest).await?;
        if current.deleted {
            return Err(VersionsError::AlreadyInTrash);
        }
        let mut version = self.new_version(project, latest + 1, current.name, message, Vec::new());
        version.deleted = true;
        version.trash_retention = Some(retention);
        self.publish_record(version).await
    }

    /// Publishes the last version before the project went to the trash again, with
    /// `restored_from` pointing at it.
    pub async fn bring_back(&self, project: ProjectId, message: &str) -> Result<PublishOutcome> {
        let numbers = self.version_numbers(project).await?;
        let (&latest, earlier) = numbers.split_last().ok_or(VersionsError::ProjectNotFound)?;
        if !self.read_version(project, latest).await?.deleted {
            return Err(VersionsError::NotInTrash);
        }
        let mut restored = None;
        for &number in earlier.iter().rev() {
            let version = self.read_version(project, number).await?;
            if !version.deleted {
                restored = Some(version);
                break;
            }
        }
        let restored = restored.ok_or(VersionsError::MissingContent)?;
        if !self.all_stored(project, &restored.files).await? {
            return Err(VersionsError::MissingContent);
        }
        let mut version =
            self.new_version(project, latest + 1, restored.name, message, restored.files);
        version.restored_from = Some(restored.number);
        self.publish_record(version).await
    }

    async fn publish_record(&self, version: Version) -> Result<PublishOutcome> {
        Ok(if self.create_version(&version).await? {
            PublishOutcome::Published(version)
        } else {
            PublishOutcome::SomeonePublishedFirst
        })
    }

    fn new_version(
        &self,
        project: ProjectId,
        number: u64,
        name: String,
        message: &str,
        files: Vec<FileEntry>,
    ) -> Version {
        Version {
            format: FORMAT_VERSION,
            project,
            number,
            name,
            author: self.author.clone(),
            created_at: Timestamp::now(),
            message: message.to_owned(),
            restored_from: None,
            deleted: false,
            trash_retention: None,
            erased: false,
            files,
        }
    }

    fn project_lock(&self, project: ProjectId) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = self.locks.lock().unwrap_or_else(PoisonError::into_inner);
        locks.entry(project).or_default().clone()
    }

    /// Waits until no other operation on the project's local copy is running, in this app or
    /// in another process on this register folder, such as the command line next to the app.
    pub(super) async fn lock_project(&self, project: ProjectId) -> ProjectLock {
        let here = self.project_lock(project).lock_owned().await;
        let path = lock_path(&self.root, project);
        let elsewhere = tokio::task::spawn_blocking(move || {
            let file = open_lock_file(&path)?;
            file.lock().ok()?;
            Some(file)
        });
        ProjectLock {
            _here: here,
            _elsewhere: elsewhere.await.ok().flatten(),
        }
    }

    /// Waits until no folder name is being claimed for a project, in this app or in another
    /// process on this register folder.
    pub(super) async fn lock_claims(&self) -> ProjectLock {
        let here = self.claims.clone().lock_owned().await;
        let path = self.root.join(LOCAL_DIR).join("locks").join("claims");
        let elsewhere = tokio::task::spawn_blocking(move || {
            let file = open_lock_file(&path)?;
            file.lock().ok()?;
            Some(file)
        });
        ProjectLock {
            _here: here,
            _elsewhere: elsewhere.await.ok().flatten(),
        }
    }

    /// `None` while another operation on the project's local copy is running.
    pub(super) fn try_lock_project(&self, project: ProjectId) -> Option<ProjectLock> {
        let here = self.project_lock(project).try_lock_owned().ok()?;
        let elsewhere = match open_lock_file(&lock_path(&self.root, project)) {
            Some(file) => match file.try_lock() {
                Ok(()) => Some(file),
                Err(TryLockError::WouldBlock) => return None,
                Err(TryLockError::Error(_)) => None,
            },
            None => None,
        };
        Some(ProjectLock {
            _here: here,
            _elsewhere: elsewhere,
        })
    }
}

/// Exclusive use of a project's local copy until dropped. Without a file lock, as where the
/// file system has none, other processes are not kept out.
#[derive(Debug)]
pub(super) struct ProjectLock {
    _here: OwnedMutexGuard<()>,
    _elsewhere: Option<File>,
}

fn lock_path(root: &Path, project: ProjectId) -> PathBuf {
    root.join(LOCAL_DIR).join("locks").join(project.to_string())
}

fn open_lock_file(path: &Path) -> Option<File> {
    std::fs::create_dir_all(path.parent()?).ok()?;
    let mut options = OpenOptions::new();
    options.create(true).truncate(false).write(true);
    options.open(path).ok()
}

/// The name a project folder is published under: one path component, NFC-normalized.
fn project_name(folder: &str) -> Result<String> {
    let invalid = |reason: String| VersionsError::InvalidFolderName {
        name: folder.to_owned(),
        reason,
    };
    let path = RelPath::new(folder).map_err(|e| invalid(e.to_string()))?;
    if path.components().count() > 1 {
        return Err(invalid("it is not directly inside the register".into()));
    }
    if names_local_dir(path.as_str()) {
        return Err(local_dir_name(folder));
    }
    Ok(path.into())
}

fn local_dir_name(folder: &str) -> VersionsError {
    VersionsError::InvalidFolderName {
        name: folder.to_owned(),
        reason: "Register uses this name itself".into(),
    }
}

/// Whether two folder names would be the same folder on macOS or Windows.
fn same_name(a: &str, b: &str) -> bool {
    let key = |name: &str| name.nfc().collect::<String>().to_lowercase();
    key(a) == key(b)
}
