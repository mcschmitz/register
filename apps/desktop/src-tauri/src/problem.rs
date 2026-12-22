use register_core::engine::{Error, FileProblem, InviteError, SetupCodeError};
use serde::Serialize;

/// What the window shows when something fails: a stable `kind` for the interface to react to,
/// and a message in plain words that ends with what to do next.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Problem {
    pub kind: &'static str,
    pub message: String,
    /// For "blocked-by-files": the files to sort out.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<FileProblem>,
}

impl Problem {
    pub fn new(kind: &'static str, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            problems: Vec::new(),
        }
    }

    pub fn choose_folder_again() -> Self {
        Self::new(
            "choose-folder",
            "Choose the folder again with “Choose folder…”.",
        )
    }

    pub fn not_open() -> Self {
        Self::new(
            "register-not-open",
            "This register isn’t open. Go back to your list of registers and try again.",
        )
    }

    pub fn invite_gone() -> Self {
        Self::new(
            "invite-gone",
            "This invite is no longer here. Make a new one from the list of people.",
        )
    }

    pub fn trial_only() -> Self {
        Self::new(
            "trial-mode",
            "This is the trial version of Register. It only works with trial registers, not with \
             real invite or setup codes. Start Register normally to use them.",
        )
    }
}

impl From<Error> for Problem {
    fn from(error: Error) -> Self {
        use Error as E;
        let problems = match &error {
            E::BlockedByFiles(problems) => problems.clone(),
            _ => Vec::new(),
        };
        let (kind, message) = match error {
            E::NotARegister(_) => (
                "not-a-register",
                "This folder isn’t a register folder. If you moved the register, choose where it \
                 is now."
                    .to_owned(),
            ),
            E::AlreadyARegister(_) => (
                "folder-in-use",
                "This folder already belongs to a register. Choose an empty folder or make a new \
                 one."
                    .to_owned(),
            ),
            E::SettingsDamaged => (
                "damaged",
                "Register’s settings in this folder can’t be read. Join the register again with \
                 an invite code, in a new folder."
                    .to_owned(),
            ),
            E::NewerApp => (
                "newer-app",
                "This register was set up with a newer version of Register. Update Register, \
                 then try again."
                    .to_owned(),
            ),
            E::NotJoined | E::PasswordStorageDamaged => (
                "not-joined",
                "This computer no longer has access to this register. Ask the owner for a new \
                 invite code and join again."
                    .to_owned(),
            ),
            E::OwnerAccessMissing => (
                "owner-access-missing",
                "This computer no longer has your owner access to this register. Replace it \
                 with a new setup code; your files and members stay as they are."
                    .to_owned(),
            ),
            E::AlreadyJoined => (
                "already-joined",
                "This computer has already joined this register. Open it from your list of \
                 registers."
                    .to_owned(),
            ),
            E::Unfinished => (
                "register-unfinished",
                "Setting up this register on this computer didn’t finish. Do it again with this \
                 folder and the same setup code; Register then finishes it."
                    .to_owned(),
            ),
            E::JoinAgainUnfinished => (
                "not-joined",
                "Joining this register again didn’t finish. Choose “Join again with a new invite \
                 code” and paste the new code again."
                    .to_owned(),
            ),
            E::InviteForOtherRegister => (
                "invite-other",
                "This invite code is for another register. Ask the owner of this register for a \
                 new invite code."
                    .to_owned(),
            ),
            E::InviteForOtherStorage => (
                "invite-other",
                "This invite code leads to other online storage than this register’s, so \
                 Register won’t use it here. Ask the owner of this register for a new invite \
                 code."
                    .to_owned(),
            ),
            E::InviteRefused => (
                "invite-refused",
                "The online storage didn’t accept this invite code. If the owner made it just \
                 now, wait a minute and try again. Otherwise ask them for a new one."
                    .to_owned(),
            ),
            E::OwnersRegister => (
                "not-a-member",
                "This is your own register. Replace your owner access with a new setup code \
                 instead."
                    .to_owned(),
            ),
            E::PasswordStorageUnavailable => (
                "password-storage",
                "Register can’t use this computer’s password storage. Unlock it or allow \
                 Register to use it, then try again."
                    .to_owned(),
            ),
            E::InviteCode(e) => invite(&e),
            E::SetupCode(e) => setup(&e),
            E::WrongRegister => (
                "invite-code-invalid",
                "This invite code doesn’t lead to the register it names. Ask the person who \
                 invited you for a new code."
                    .to_owned(),
            ),
            E::InvalidName => (
                "invalid-name",
                "Names can’t be empty or very long. Choose another name.".to_owned(),
            ),
            E::InvalidComputerName => (
                "invalid-name",
                "Shorten this computer’s name or remove any control characters.".to_owned(),
            ),
            E::NotOwner => (
                "not-owner",
                "Only the owner of the register can do this.".to_owned(),
            ),
            E::Unsupported | E::CannotManageMembers => (
                "unsupported",
                "This isn’t possible with this kind of online storage yet.".to_owned(),
            ),
            E::OwnerDevicesUnsupported => (
                "owner-devices-unsupported",
                "This kind of online storage can’t show or end your computers as owner yet."
                    .to_owned(),
            ),
            E::NeedsStorageUpdate => (
                "needs-storage-update",
                "The online storage needs an update before it can show your computers as owner."
                    .to_owned(),
            ),
            E::UnknownDevice => (
                "unknown-device",
                "That computer no longer has owner access. Look at the list again.".to_owned(),
            ),
            E::StorageNotReady(problems) => {
                let list: Vec<String> = problems.iter().map(ToString::to_string).collect();
                (
                    "storage-not-ready",
                    format!(
                        "The online storage isn’t set up safely: {}. Run the setup page again, \
                         then paste the new code.",
                        list.join(", ")
                    ),
                )
            }
            E::StorageInUse => (
                "storage-in-use",
                "This online storage already holds a register. Run the setup page again to make \
                 new storage."
                    .to_owned(),
            ),
            E::OtherStorage => (
                "setup-code-other",
                "This setup code is for other online storage than this register’s. Run the \
                 command shown here for this register, then paste the code it prints."
                    .to_owned(),
            ),
            E::OtherRegister => (
                "setup-code-other",
                "This setup code’s storage holds a different register. Run the command shown \
                 here for this register, then paste the code it prints."
                    .to_owned(),
            ),
            E::NoRegister => (
                "setup-code-no-register",
                "This setup code’s storage holds no register. Check that you chose the right \
                 storage when you ran the command, then paste the code it prints."
                    .to_owned(),
            ),
            E::AlreadyOnThisComputer => (
                "already-on-this-computer",
                "This register is already on this computer. Use it from your list of registers."
                    .to_owned(),
            ),
            E::NotAnIdentity => (
                "not-an-identity",
                "Choose one of the names shown, or someone new.".to_owned(),
            ),
            E::SetupCodeRefused => (
                "setup-code-refused",
                "The online storage didn’t accept this setup code. If you made it just now, wait \
                 a minute and try again. Otherwise run the command again and paste the new code."
                    .to_owned(),
            ),
            E::SetupCodeCannotManageMembers => (
                "setup-code-cannot-manage",
                "The access in this setup code can’t manage the people in this register. Run the \
                 command shown here for this register, then paste the code it prints."
                    .to_owned(),
            ),
            E::Offline => (
                "offline",
                "Register can’t reach the online storage. Check the internet connection and try \
                 again."
                    .to_owned(),
            ),
            E::AccessDenied => (
                "access-denied",
                "The online storage refused access. If the owner removed your access, ask them \
                 for a new invite code. If this is your own register, replace your owner access \
                 in its Settings."
                    .to_owned(),
            ),
            E::AccessNotActive => (
                "access-not-active",
                "Your access to the online storage isn’t active yet. That can take some minutes \
                 after you get it. Register keeps trying."
                    .to_owned(),
            ),
            E::InvalidLocation => (
                "damaged",
                "The place this register is stored is not valid. Join the register again with a \
                 new invite code."
                    .to_owned(),
            ),
            E::StorageFailed | E::ProviderFailed => (
                "storage-failed",
                "The online storage didn’t finish the request. Try again in a moment.".to_owned(),
            ),
            E::ProjectNotFound => (
                "project-not-found",
                "This project isn’t in the register anymore. Go back to the list of projects."
                    .to_owned(),
            ),
            E::FolderNotFound(folder) => (
                "folder-not-found",
                format!(
                    "There’s no folder “{folder}” in the register folder anymore. If it was \
                     renamed or moved, give it its old name back inside the register folder."
                ),
            ),
            E::InvalidFolderName { name, reason } => (
                "invalid-folder-name",
                format!(
                    "“{name}” can’t be a project folder: {reason}. Rename the folder, then try \
                     again."
                ),
            ),
            E::AlreadyAProject(folder) => (
                "already-a-project",
                format!("“{folder}” is already a project. Choose another folder."),
            ),
            E::NameTaken(name) => (
                "name-taken",
                format!(
                    "There’s already a project called “{name}”. Rename the folder, then try again."
                ),
            ),
            E::BlockedByFiles(_) => (
                "blocked-by-files",
                "Some files need your attention first. Sort them out, then try again.".to_owned(),
            ),
            E::NothingToShare => (
                "nothing-to-share",
                "There are no changes to share.".to_owned(),
            ),
            E::TooManyFiles { files } => (
                "too-many-files",
                format!(
                    "This project has {files} files, more than Register can share as one \
                     version. Nothing was shared. Split the folder into several projects, or \
                     remove files that don’t need to be shared, then try again."
                ),
            ),
            E::NoteTooLong => (
                "note-too-long",
                "The note is too long to be shared with this version. Shorten it, then try \
                 again."
                    .to_owned(),
            ),
            E::NewerVersionExists => (
                "newer-version-exists",
                "Someone shared a newer version first. Get it, then try again.".to_owned(),
            ),
            E::AlreadyInTrash => (
                "already-in-trash",
                "This project is already in the trash.".to_owned(),
            ),
            E::NotInTrash => (
                "not-in-trash",
                "Someone already put this project back.".to_owned(),
            ),
            E::InTrash => (
                "in-trash",
                "This project is in the trash. Put it back first.".to_owned(),
            ),
            E::AlreadyDownloaded => (
                "already-downloaded",
                "This project is already on this computer.".to_owned(),
            ),
            E::NotDownloaded => (
                "not-downloaded",
                "This project isn’t on this computer. Download it first.".to_owned(),
            ),
            E::OlderThanLocal { to, checked_out } => (
                "older-than-local",
                format!(
                    "You already have version {checked_out}, which is newer than version {to}. \
                     To go back to version {to}, restore it."
                ),
            ),
            E::ChoiceNotCompared(_) => (
                "choice-not-compared",
                "Your choices don’t match this folder any more. Compare it again.".to_owned(),
            ),
            E::FolderNotEmpty(folder) => (
                "folder-not-empty",
                format!(
                    "There’s already a folder “{folder}” with other files in it. Compare it with \
                     the shared version on the project’s page, or rename that folder and try \
                     again."
                ),
            ),
            E::FolderReturned(folder) => (
                "folder-returned",
                format!(
                    "The folder “{folder}” is back, but it isn’t what this computer had. Compare \
                     it on the project’s page first."
                ),
            ),
            E::FolderNotMissing => (
                "folder-not-missing",
                "This project’s folder is there, so it keeps that one.".to_owned(),
            ),
            E::ChangedSinceCompared(folder) => (
                "changed-since-compared",
                format!("The folder “{folder}” changed after it was compared. Compare it again."),
            ),
            E::AbsentFilesChanged => (
                "absent-files-changed",
                "The files missing from the folder changed since it was compared. Compare it \
                 again."
                    .to_owned(),
            ),
            E::AbsentFilesNotChosen => (
                "absent-files-not-chosen",
                "Choose whether the files missing from the folder come back or stay removed."
                    .to_owned(),
            ),
            E::ComparedWithOtherVersion => (
                "compared-with-other-version",
                "The folder was compared with another version. Compare it again.".to_owned(),
            ),
            E::UnsharedChanges => (
                "unshared-changes",
                "This project has changes nobody else has yet. Share them first, or choose to \
                 set them aside."
                    .to_owned(),
            ),
            E::FileInUse { path, .. } => (
                "file-in-use",
                format!(
                    "“{path}” couldn’t be changed. If another app has it open, close it and try \
                     again."
                ),
            ),
            E::Link(path) => (
                "link",
                format!(
                    "“{path}” is a shortcut to a folder somewhere else, so Register won’t change \
                     anything inside it. Put the real folder in its place, then try again."
                ),
            ),
            E::FileChanged(path) => (
                "file-changed",
                format!(
                    "“{}” changed while it was being read. Wait until it’s saved, then try again.",
                    path.file_name().unwrap_or_default().to_string_lossy()
                ),
            ),
            E::MissingContent => (
                "missing-content",
                "Some files of this project are no longer kept online, so this can’t be done. \
                 Tell the owner of the register."
                    .to_owned(),
            ),
            E::DamagedDownload => (
                "damaged-download",
                "A file arrived damaged. Try again.".to_owned(),
            ),
            E::DamagedVersion { number, .. } => (
                "damaged-version",
                format!("Version {number} of this project can’t be read. Choose another version."),
            ),
            E::NewerVersionFormat { number } => (
                "newer-app",
                format!(
                    "Version {number} was shared with a newer version of Register. Update \
                     Register to use it."
                ),
            ),
            E::Cancelled => (
                "cancelled",
                "This was stopped before anything changed. The folder is as it was.".to_owned(),
            ),
            E::LocalRecordDamaged => (
                "damaged",
                "Register’s notes about this project on this computer can’t be read. Free up \
                 space, then download the project again."
                    .to_owned(),
            ),
            E::Io(e) => (
                "file-problem",
                format!(
                    "A file on this computer couldn’t be read or written ({e}). Check that the \
                     disk isn’t full and the folder can be changed, then try again."
                ),
            ),
        };
        Self {
            kind,
            message,
            problems,
        }
    }
}

fn invite(error: &InviteError) -> (&'static str, String) {
    use InviteError as E;
    let (kind, message) = match error {
        E::NotAnInvite => (
            "invite-code-invalid",
            "This isn’t a Register invite code. Check that you copied the code you were sent.",
        ),
        E::NewerVersion => (
            "invite-code-invalid",
            "This invite code was made by a newer version of Register. Update Register, then \
             try again.",
        ),
        E::Damaged => (
            "invite-code-invalid",
            "The invite code is incomplete or was changed. Copy the whole code again.",
        ),
        E::PassphraseRequired | E::EmptyPassphrase => (
            "passphrase-needed",
            "This invite code is protected by a passphrase. Enter the passphrase you were given.",
        ),
        E::WrongPassphrase => (
            "passphrase-wrong",
            "The passphrase doesn’t match this invite code. Check it and try again.",
        ),
    };
    (kind, message.to_owned())
}

fn setup(error: &SetupCodeError) -> (&'static str, String) {
    use SetupCodeError as E;
    let message = match error {
        E::NotASetupCode => {
            "This isn’t a Register setup code. Copy the code the setup page shows at the end."
        }
        E::InviteCode => "This is an invite code. Use it to join a register instead.",
        E::NewerVersion => {
            "This setup code was made by a newer version of Register. Update Register, then try \
             again."
        }
        E::Damaged => "The setup code is incomplete or was changed. Copy the whole code again.",
    };
    ("setup-code-invalid", message.to_owned())
}
