use std::io;
use std::path::PathBuf;

use super::view::FileProblem;
use crate::access::{AccessError, InviteError};
use crate::maintenance::MaintenanceError;
use crate::model::RelPath;
use crate::provision::{BucketProblem, ProvisionError, SetupCodeError};
use crate::store::StoreError;
use crate::versions::VersionsError;

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Everything an application can be told went wrong, each with a message for the person using
/// it. Storage and provider failures keep only their kind, because their details can quote
/// request URLs, and those can hold a credential.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{} is not a register folder", .0.display())]
    NotARegister(PathBuf),
    #[error("{} already belongs to a register", .0.display())]
    AlreadyARegister(PathBuf),
    #[error("the register settings on this computer could not be read")]
    SettingsDamaged,
    #[error("this register was made by a newer version of Register")]
    NewerApp,
    #[error("this is not available for a register in a synced folder")]
    UnavailableInSyncedFolder,
    #[error("this computer has no access to this register; join it again with an invite code")]
    NotJoined,
    #[error(
        "this computer no longer has the owner's access to this register; replace it with a new \
         setup code"
    )]
    OwnerAccessMissing,
    #[error("this computer has already joined this register")]
    AlreadyJoined,
    #[error(
        "setting up this register on this computer did not finish; do it again in this folder \
         with the same setup code"
    )]
    Unfinished,
    #[error("joining this register again did not finish; join again with the new invite code")]
    JoinAgainUnfinished,
    #[error("this invite code is for another register")]
    InviteForOtherRegister,
    #[error("this invite code is for other storage than this register's")]
    InviteForOtherStorage,
    #[error("the storage did not accept the access in this invite code")]
    InviteRefused,
    #[error("this is the owner's register; replace the owner's access with a new setup code")]
    OwnersRegister,
    #[error("the password storage of this computer is not available")]
    PasswordStorageUnavailable,
    #[error("the access details saved on this computer are damaged; join the register again")]
    PasswordStorageDamaged,
    #[error(transparent)]
    InviteCode(#[from] InviteError),
    #[error(transparent)]
    SetupCode(#[from] SetupCodeError),
    #[error("the invite code does not belong to the register it points to")]
    WrongRegister,
    #[error("the name is empty, too long or contains control characters")]
    InvalidName,
    #[error("shorten the computer name to at most 100 bytes or remove any control characters")]
    InvalidComputerName,
    #[error("only the owner of the register can do this")]
    NotOwner,
    #[error("members cannot be managed from the app for this kind of storage yet")]
    Unsupported,
    #[error("this kind of storage cannot show or end the owner's computers yet")]
    OwnerDevicesUnsupported,
    #[error("the storage needs an update before it can show the owner's computers")]
    NeedsStorageUpdate,
    #[error("none of the owner's computers has this id")]
    UnknownDevice,
    #[error("the saved access details cannot manage members")]
    CannotManageMembers,
    #[error("the storage is not set up safely: {}", list(.0))]
    StorageNotReady(Vec<BucketProblem>),
    #[error("this storage already holds a register")]
    StorageInUse,
    #[error("this setup code is for other storage than this register's")]
    OtherStorage,
    #[error("this setup code's storage holds a different register")]
    OtherRegister,
    #[error("this setup code's storage holds no register")]
    NoRegister,
    #[error("this register is already on this computer; use it from the folder it is in")]
    AlreadyOnThisComputer,
    #[error("choose one of the names this register's history shows, or someone new")]
    NotAnIdentity,
    #[error(
        "the storage did not accept the access in this setup code; if it was just made, wait a \
         minute and try again"
    )]
    SetupCodeRefused,
    #[error("the access in this setup code cannot manage the register's members")]
    SetupCodeCannotManageMembers,
    #[error("the storage could not be reached; check the internet connection")]
    Offline,
    #[error("the storage refused access")]
    AccessDenied,
    #[error("the storage location is not valid")]
    InvalidLocation,
    #[error("the storage request failed")]
    StorageFailed,
    #[error("the storage provider refused the request")]
    ProviderFailed,
    #[error("the project does not exist in the register")]
    ProjectNotFound,
    #[error(
        "there is no folder {0:?} in the register; if it was renamed or moved, give it its old \
         name back inside the register folder"
    )]
    FolderNotFound(String),
    #[error("{name:?} cannot be used as a project folder: {reason}")]
    InvalidFolderName { name: String, reason: String },
    #[error("the folder {0:?} is already a project")]
    AlreadyAProject(String),
    #[error("a project named {0:?} already exists in the register")]
    NameTaken(String),
    #[error("some files need attention first")]
    BlockedByFiles(Vec<FileProblem>),
    #[error("there are no changes to share")]
    NothingToShare,
    #[error(
        "the project has {files} files, more than one version can hold; split the folder into \
         several projects, or remove files that need not be shared"
    )]
    TooManyFiles { files: usize },
    #[error("the note is too long to be stored with the version; shorten it")]
    NoteTooLong,
    #[error("someone shared a newer version first; get it, then try again")]
    NewerVersionExists,
    #[error("the project is already in the trash")]
    AlreadyInTrash,
    #[error("the project is not in the trash")]
    NotInTrash,
    #[error("the project is in the trash")]
    InTrash,
    #[error("the project is already on this computer")]
    AlreadyDownloaded,
    #[error("the project is not on this computer")]
    NotDownloaded,
    #[error("version {to} is older than version {checked_out}, which is on this computer")]
    OlderThanLocal { to: u64, checked_out: u64 },
    #[error("there is already a folder {0:?} with other files in it")]
    FolderNotEmpty(String),
    /// A choice names a path that is not different in the compared folder.
    #[error("{0:?} is not one of the files that differ; compare the folder again")]
    ChoiceNotCompared(RelPath),
    #[error(
        "the folder {0:?} is back but differs from the version on this computer; compare it \
         with that version first"
    )]
    FolderReturned(String),
    #[error("the project's folder is there, so it cannot be given another one")]
    FolderNotMissing,
    #[error("choose whether the files the folder lacks come back or stay removed")]
    AbsentFilesNotChosen,
    #[error("the files the folder lacks changed since it was compared; compare it again")]
    AbsentFilesChanged,
    #[error("the folder {0:?} changed after it was compared; compare it again")]
    ChangedSinceCompared(String),
    #[error("the folder was compared with another version; compare it again")]
    ComparedWithOtherVersion,
    #[error("the project has changes that are not shared")]
    UnsharedChanges,
    /// `path` is relative to the register folder.
    #[error(
        "{path:?} could not be changed; if another program is using it, close it and try again"
    )]
    FileInUse {
        path: String,
        #[source]
        source: io::Error,
    },
    /// `0` is relative to the register folder.
    #[error(
        "{0:?} is a link to another place, so Register leaves what is behind it alone; put the \
         folder itself there, then try again"
    )]
    Link(String),
    #[error("{} changed while it was being shared; try again", .0.display())]
    FileChanged(PathBuf),
    #[error("some files of the project are no longer stored")]
    MissingContent,
    #[error("downloaded content was damaged on the way; try again")]
    DamagedDownload,
    #[error("version {number} of the project is damaged: {reason}")]
    DamagedVersion { number: u64, reason: String },
    #[error("version {number} of the project was shared by a newer version of Register")]
    NewerVersionFormat { number: u64 },
    #[error("the project's record on this computer could not be read")]
    LocalRecordDamaged,
    #[error("it was cancelled before anything on this computer changed")]
    Cancelled,
    #[error("a file on this computer could not be read or written: {0}")]
    Io(#[from] io::Error),
}

fn list(problems: &[BucketProblem]) -> String {
    let parts: Vec<String> = problems.iter().map(ToString::to_string).collect();
    parts.join(", ")
}

impl From<StoreError> for Error {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::NotFound(_) => Self::MissingContent,
            StoreError::AlreadyExists(_) => Self::NewerVersionExists,
            StoreError::PermissionDenied(_) => Self::AccessDenied,
            StoreError::Unreachable(_) => Self::Offline,
            StoreError::Integrity(_) => Self::DamagedDownload,
            StoreError::FileChanged(path) => Self::FileChanged(path),
            StoreError::InvalidLocation(_) => Self::InvalidLocation,
            StoreError::Storage(_) | StoreError::TooLarge(_) | StoreError::InvalidJson { .. } => {
                Self::StorageFailed
            }
            StoreError::Io(e) => Self::Io(e),
        }
    }
}

impl From<AccessError> for Error {
    fn from(error: AccessError) -> Self {
        match error {
            AccessError::AlreadyARegister(path) => Self::AlreadyARegister(path),
            AccessError::NotARegister(path) => Self::NotARegister(path),
            AccessError::AlreadyJoined => Self::AlreadyJoined,
            AccessError::NotJoined => Self::NotJoined,
            AccessError::WrongRegister => Self::WrongRegister,
            AccessError::OtherRegister => Self::InviteForOtherRegister,
            AccessError::OtherStorage => Self::InviteForOtherStorage,
            AccessError::InviteRefused => Self::InviteRefused,
            AccessError::OwnersRegister => Self::OwnersRegister,
            AccessError::Unfinished => Self::Unfinished,
            AccessError::JoinAgainUnfinished => Self::JoinAgainUnfinished,
            AccessError::NewerFormat => Self::NewerApp,
            AccessError::InSyncedFolder => Self::UnavailableInSyncedFolder,
            AccessError::ConfigInvalid { .. } => Self::SettingsDamaged,
            AccessError::KeychainUnavailable(_) | AccessError::KeychainEntryTooLarge => {
                Self::PasswordStorageUnavailable
            }
            AccessError::KeychainEntryDamaged => Self::PasswordStorageDamaged,
            AccessError::Store(e) => e.into(),
            AccessError::Io(e) => Self::Io(e),
        }
    }
}

impl From<ProvisionError> for Error {
    fn from(error: ProvisionError) -> Self {
        match error {
            ProvisionError::InvalidName => Self::InvalidName,
            ProvisionError::BucketNotReady(problems) => Self::StorageNotReady(problems),
            ProvisionError::BucketInUse => Self::StorageInUse,
            ProvisionError::NotOwner => Self::NotOwner,
            ProvisionError::OtherStorage => Self::OtherStorage,
            ProvisionError::OtherRegister => Self::OtherRegister,
            ProvisionError::NoRegister => Self::NoRegister,
            ProvisionError::AlreadyOnThisComputer => Self::AlreadyOnThisComputer,
            ProvisionError::UnknownIdentity => Self::NotAnIdentity,
            ProvisionError::SetupCodeRefused => Self::SetupCodeRefused,
            ProvisionError::SetupCodeCannotManageMembers => Self::SetupCodeCannotManageMembers,
            ProvisionError::Unsupported => Self::Unsupported,
            ProvisionError::OwnerDevicesUnsupported => Self::OwnerDevicesUnsupported,
            ProvisionError::NeedsStorageUpdate => Self::NeedsStorageUpdate,
            ProvisionError::UnknownDevice => Self::UnknownDevice,
            ProvisionError::InvalidCredential => Self::CannotManageMembers,
            ProvisionError::PermissionDenied => Self::AccessDenied,
            ProvisionError::Unreachable(_) => Self::Offline,
            ProvisionError::Provider(_) => Self::ProviderFailed,
            ProvisionError::Access(e) => e.into(),
            ProvisionError::Store(e) => e.into(),
        }
    }
}

impl From<VersionsError> for Error {
    fn from(error: VersionsError) -> Self {
        use VersionsError as E;
        match error {
            E::NotDownloaded => Self::NotDownloaded,
            E::ProjectNotFound => Self::ProjectNotFound,
            E::FolderNotFound(folder) => Self::FolderNotFound(folder),
            E::InvalidFolderName { name, reason } => Self::InvalidFolderName { name, reason },
            E::AlreadyAProject(folder) => Self::AlreadyAProject(folder),
            E::NameTaken(name) => Self::NameTaken(name),
            E::Blocked(problems) => Self::BlockedByFiles(FileProblem::list(&problems)),
            E::NothingToPublish => Self::NothingToShare,
            E::TooManyFiles { files } => Self::TooManyFiles { files },
            E::NoteTooLong => Self::NoteTooLong,
            E::AlreadyInTrash => Self::AlreadyInTrash,
            E::NotInTrash => Self::NotInTrash,
            E::InTrash => Self::InTrash,
            E::AlreadyDownloaded => Self::AlreadyDownloaded,
            E::OlderThanCheckedOut { to, checked_out } => Self::OlderThanLocal { to, checked_out },
            E::FolderInUse(folder) => Self::FolderNotEmpty(folder),
            E::NotCompared(path) => Self::ChoiceNotCompared(path),
            E::FolderReturned(folder) => Self::FolderReturned(folder),
            E::AbsentNotChosen => Self::AbsentFilesNotChosen,
            E::FolderNotMissing => Self::FolderNotMissing,
            E::AbsentChanged => Self::AbsentFilesChanged,
            E::ChangedSinceCompared(folder) => Self::ChangedSinceCompared(folder),
            E::ComparedWithOtherVersion => Self::ComparedWithOtherVersion,
            E::UnpublishedChanges => Self::UnsharedChanges,
            E::CannotChangeFile { path, source } => Self::FileInUse { path, source },
            E::Link(path) => Self::Link(path),
            E::MissingContent => Self::MissingContent,
            E::DamagedVersion { number, reason, .. } => Self::DamagedVersion { number, reason },
            E::UnsupportedFormat { number, .. } => Self::NewerVersionFormat { number },
            E::DamagedState(_) => Self::LocalRecordDamaged,
            E::Cancelled => Self::Cancelled,
            E::Store(e) => e.into(),
            E::Io(e) => Self::Io(e),
        }
    }
}

impl From<MaintenanceError> for Error {
    fn from(error: MaintenanceError) -> Self {
        match error {
            MaintenanceError::ProjectNotFound => Self::ProjectNotFound,
            MaintenanceError::NotInTrash => Self::NotInTrash,
            MaintenanceError::CannotDelete => Self::AccessDenied,
            MaintenanceError::Unreadable(e) | MaintenanceError::Local(e) => e.into(),
            MaintenanceError::Store(e) => e.into(),
        }
    }
}
