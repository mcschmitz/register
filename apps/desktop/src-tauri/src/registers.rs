use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use register_core::access::LOCAL_DIR;
use register_core::engine::{
    self, Activity, ActivityUpdate, Control, Ended, Engine, Error, Identity, InviteCode,
    InviteDetails, KnownIdentity, Member, MemberId, MemberRights, OwnedRegister, OwnerAccessMode,
    OwnerDevices, OwnerSetup, ProjectId, Register, RegisterId, RegisterInfo, Secret, Settings,
    SharedVersion, Storage, StorageProvider, StorageSetup, Timestamp, TrashRetention, local,
};
use serde::{Deserialize, Serialize};

use crate::notices::{
    self, Announcement, Next, Notice, Target, Tracker, announce_both_changing, announce_versions,
};
use crate::passphrase;
use crate::problem::Problem;

const LIST_FILE: &str = "registers.json";
const PREFERENCES_FILE: &str = "preferences.json";
const POLL_IN_BACKGROUND: Duration = Duration::from_secs(5 * 60);
/// New versions that arrive this close together, also from different registers, share one
/// system notification.
const GROUP_FOR: Duration = Duration::from_secs(3);

/// What the window hears about without asking.
#[derive(Clone, Debug, Serialize)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum Event {
    RegistersChanged,
    Activity {
        register: RegisterId,
        update: ActivityUpdate,
    },
    /// Also shown by the system while the window is in the background, if the person allows.
    Notice {
        register: RegisterId,
        notice: Notice,
    },
    /// A system notification was clicked: the window shows what it was about.
    Show {
        target: Target,
    },
}

pub type Listener = Box<dyn Fn(Event) + Send + Sync>;
/// Shows a system notification.
pub type Announcer = Box<dyn Fn(Announcement) + Send + Sync>;

/// A register in the app's list, as the window shows it.
#[derive(Clone, Debug, Serialize)]
#[serde(
    tag = "state",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum RegisterEntry {
    Open {
        register: RegisterInfo,
    },
    Unavailable {
        folder: PathBuf,
        reason: Unavailable,
        message: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Unavailable {
    /// Moved, renamed, deleted or on a drive that is not connected.
    FolderMissing,
    /// The keychain no longer has access for it.
    NoAccess,
    /// The owner's register, without the owner's access: it can be replaced.
    OwnerAccessLost,
    Damaged,
}

/// The app's own record of the registers on this computer: their folders, nothing secret.
#[derive(Default, Serialize, Deserialize)]
struct SavedList {
    folders: Vec<PathBuf>,
}

/// Choices that hold for every register on this computer.
#[derive(Serialize, Deserialize)]
struct Preferences {
    /// System notifications while the window is in the background.
    notifications: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            notifications: true,
        }
    }
}

enum State {
    Open {
        register: Box<Register>,
        control: Control,
    },
    Unavailable(Unavailable, Problem),
}

struct Entry {
    folder: PathBuf,
    state: State,
}

struct PendingInvite {
    code: Secret,
    passphrase: Option<Secret>,
}

/// An invite the owner just made, kept until they have copied or saved it.
struct CreatedInvite {
    register: String,
    member: String,
    code: InviteCode,
    passphrase: Option<Secret>,
}

/// After the owner's access was replaced.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnerAccessReplaced {
    pub register: RegisterInfo,
    /// What the storage's settings lack, in plain words.
    pub storage_problems: Vec<String>,
    /// False when the provider could not be asked whether the new access may invite and remove
    /// people.
    pub members_confirmed: bool,
}

/// The register a setup code for an existing register leads to, as the window shows it before
/// opening the register as its owner. The code stays here.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnedDetails {
    pub register_name: String,
    pub storage: Storage,
    /// Who the owner can be on this computer, most recently shared first.
    pub identities: Vec<KnownIdentity>,
    /// What the storage's settings lack, in plain words.
    pub storage_problems: Vec<String>,
    /// False when the provider could not be asked whether the access may invite and remove
    /// people.
    pub members_confirmed: bool,
}

/// Who the owner chose to be on this computer.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum IdentityChoice {
    /// One of [`OwnedDetails::identities`].
    Known {
        member: MemberId,
    },
    New {
        name: String,
    },
}

/// What the window learns about an invite it asked for. The code itself stays here.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InviteMade {
    pub member: String,
    /// Shown once, to be sent separately from the code. Only the window's answer serializes it.
    #[serde(serialize_with = "expose_secret")]
    pub passphrase: Option<Secret>,
    pub code_length: usize,
}

fn expose_secret<S: serde::Serializer>(
    secret: &Option<Secret>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_some(&secret.as_ref().map(Secret::expose))
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InvitePart {
    Code,
    Passphrase,
}

/// The registers this app has open, and what it needs to open more.
pub struct Registers {
    engine: Engine,
    trial: bool,
    list_file: PathBuf,
    entries: Mutex<Vec<Entry>>,
    /// Folders the person chose in the folder picker; only these become registers.
    picked: Mutex<HashSet<PathBuf>>,
    /// Kept between showing where an invite leads and joining, so the window can drop the code.
    invite: Mutex<Option<PendingInvite>>,
    /// Kept between checking a setup code and creating the register, for the same reason.
    setup: Mutex<Option<OwnerSetup>>,
    /// The same for replacing the owner's access to the register in a folder.
    replacement: Mutex<Option<(PathBuf, OwnerSetup)>>,
    /// The same for opening a register the owner has elsewhere, with what checking it found.
    owned: Mutex<Option<(OwnerSetup, OwnedRegister)>>,
    created: Mutex<Option<CreatedInvite>>,
    preferences_file: PathBuf,
    outlets: Arc<Outlets>,
}

/// Where what the monitors report goes: the window, and the system's notifications.
#[derive(Default)]
struct Outlets {
    listener: Mutex<Option<Listener>>,
    announcer: Mutex<Option<Announcer>>,
    background: Mutex<bool>,
    notifications: Mutex<bool>,
    /// New versions waiting to be announced together.
    pending: Mutex<Vec<(RegisterId, SharedVersion)>>,
}

impl Registers {
    /// Opens every register in the list kept in `state_folder`. With `trial`, only registers
    /// stored in a local folder can be created or joined.
    pub fn start(engine: Engine, trial: bool, state_folder: &Path) -> io::Result<Self> {
        fs::create_dir_all(state_folder)?;
        let list_file = state_folder.join(LIST_FILE);
        let saved: SavedList = read_or_default(&list_file)?;
        let preferences_file = state_folder.join(PREFERENCES_FILE);
        let preferences: Preferences = read_or_default(&preferences_file)?;
        let outlets = Outlets {
            notifications: Mutex::new(preferences.notifications),
            ..Outlets::default()
        };
        let registers = Self {
            engine,
            trial,
            list_file,
            entries: Mutex::new(Vec::new()),
            picked: Mutex::default(),
            invite: Mutex::default(),
            setup: Mutex::default(),
            replacement: Mutex::default(),
            owned: Mutex::default(),
            created: Mutex::default(),
            preferences_file,
            outlets: Arc::new(outlets),
        };
        let entries: Vec<Entry> = (saved.folders.into_iter())
            .map(|folder| registers.entry(folder))
            .collect();
        *lock(&registers.entries) = entries;
        Ok(registers)
    }

    pub fn is_trial(&self) -> bool {
        self.trial
    }

    pub fn subscribe(&self, listener: Listener) {
        *lock(&self.outlets.listener) = Some(listener);
    }

    pub fn set_announcer(&self, announcer: Announcer) {
        *lock(&self.outlets.announcer) = Some(announcer);
    }

    /// Whether the system notifies while the window is in the background. Kept on this
    /// computer, for all its registers.
    pub fn notifications(&self) -> bool {
        *lock(&self.outlets.notifications)
    }

    pub fn set_notifications(&self, on: bool) -> Result<(), Problem> {
        let preferences = Preferences { notifications: on };
        write_atomically(&self.preferences_file, &preferences).map_err(|e| {
            Problem::new(
                "file-problem",
                format!("The setting couldn’t be saved on this computer ({e})."),
            )
        })?;
        *lock(&self.outlets.notifications) = on;
        Ok(())
    }

    /// After a system notification was clicked.
    pub fn show(&self, target: Target) {
        self.outlets.send(Event::Show { target });
    }

    pub fn list(&self) -> Vec<RegisterEntry> {
        (lock(&self.entries).iter())
            .map(|entry| match &entry.state {
                State::Open { register, .. } => RegisterEntry::Open {
                    register: register.info(),
                },
                State::Unavailable(reason, problem) => RegisterEntry::Unavailable {
                    folder: entry.folder.clone(),
                    reason: *reason,
                    message: problem.message.clone(),
                },
            })
            .collect()
    }

    pub fn get(&self, id: RegisterId) -> Result<Register, Problem> {
        (lock(&self.entries).iter())
            .find_map(|entry| match &entry.state {
                State::Open { register, .. } if register.info().id == id => {
                    Some((**register).clone())
                }
                _ => None,
            })
            .ok_or_else(Problem::not_open)
    }

    /// Asks the register's monitor to look at a project folder the app just changed.
    pub fn check(&self, id: RegisterId, project: ProjectId) {
        for entry in lock(&self.entries).iter() {
            if let State::Open { register, control } = &entry.state
                && register.info().id == id
            {
                control.check(project);
            }
        }
    }

    /// In the background the register is polled less often; coming back polls at once.
    pub fn set_background(&self, background: bool) {
        *lock(&self.outlets.background) = background;
        for entry in lock(&self.entries).iter() {
            if let State::Open { control, .. } = &entry.state {
                apply_background(control, background);
                if !background {
                    control.poll_now();
                }
            }
        }
    }

    pub fn remember_pick(&self, folder: PathBuf) {
        lock(&self.picked).insert(folder);
    }

    /// Where a setup code leads. The setup is kept for [`Self::create`] until the next check.
    pub fn check_setup_code(&self, code: &str) -> Result<Storage, Problem> {
        *lock(&self.setup) = None;
        if self.trial {
            return Err(Problem::trial_only());
        }
        let setup = OwnerSetup::parse(code).map_err(Error::from)?;
        let storage = Storage::of(&setup.location);
        *lock(&self.setup) = Some(setup);
        Ok(storage)
    }

    pub fn forget_setup_code(&self) {
        *lock(&self.setup) = None;
        *lock(&self.replacement) = None;
        *lock(&self.owned) = None;
    }

    /// How to get a setup code for a register the owner has on another computer, or had on a
    /// lost one, for this computer named `computer`. With `ReplaceAll`, making it ends their
    /// owner access everywhere else.
    pub fn owned_register_setup(
        &self,
        provider: StorageProvider,
        mode: OwnerAccessMode,
        computer: Option<&str>,
    ) -> Result<StorageSetup, Problem> {
        Ok(engine::owner_access_steps(provider, mode, computer)?)
    }

    /// Where a setup code for an existing register leads, and who the owner can be in it. The
    /// code and what was found are kept for [`Self::open_as_owner`] until the next check; a trial
    /// needs no code. Refused for a register in the list, whatever state it is in.
    pub async fn check_owned_setup_code(&self, code: &str) -> Result<OwnedDetails, Problem> {
        *lock(&self.owned) = None;
        let setup = match self.trial {
            true => local::setup(),
            false => OwnerSetup::parse(code).map_err(Error::from)?,
        };
        let owned = self.engine.owned_register(&setup).await?;
        self.not_listed(owned.register)?;
        let details = OwnedDetails {
            register_name: owned.register_name.clone(),
            storage: owned.storage.clone(),
            identities: owned.identities.clone(),
            storage_problems: (owned.storage_problems.iter())
                .map(ToString::to_string)
                .collect(),
            members_confirmed: owned.member_rights == MemberRights::Confirmed,
        };
        *lock(&self.owned) = Some((setup, owned));
        Ok(details)
    }

    /// Opens the register the setup code last checked leads to, as its owner, in `folder`, a
    /// folder the person picked. Uses what the check found about who the owner can be and
    /// checks everything else again. The code is kept when this fails, to try again.
    pub async fn open_as_owner(
        &self,
        me: IdentityChoice,
        folder: &Path,
    ) -> Result<OwnerAccessReplaced, Problem> {
        let folder = self.new_register_folder(folder)?;
        let (setup, owned) = lock(&self.owned).clone().ok_or_else(|| {
            Problem::new(
                "setup-code-invalid",
                "Paste the setup code again, then check it.",
            )
        })?;
        self.not_listed(owned.register)?;
        let me = match me {
            IdentityChoice::Known { member } => Identity::Known(member),
            IdentityChoice::New { name } => Identity::New(name),
        };
        let opened = (self.engine)
            .open_as_owner(&setup, Some(&owned), &me, &folder)
            .await?;
        *lock(&self.owned) = None;
        let members_confirmed = opened.member_rights == MemberRights::Confirmed;
        let storage_problems = (opened.storage_problems.iter())
            .map(ToString::to_string)
            .collect();
        Ok(OwnerAccessReplaced {
            register: self.add(folder, opened.register),
            storage_problems,
            members_confirmed,
        })
    }

    /// For the owner of the register in `folder`, which is in the list: how to get a setup code
    /// that gives this computer, named `computer`, owner access again.
    pub fn owner_access_setup(
        &self,
        folder: &Path,
        mode: OwnerAccessMode,
        computer: Option<&str>,
    ) -> Result<StorageSetup, Problem> {
        let folder = self.listed(folder)?;
        Ok(self.engine.owner_access_setup(&folder, mode, computer)?)
    }

    /// Keeps a setup code for [`Self::replace_owner_access`] in `folder` until the next check.
    pub fn check_owner_setup_code(&self, folder: &Path, code: &str) -> Result<(), Problem> {
        *lock(&self.replacement) = None;
        let folder = self.listed(folder)?;
        if self.trial {
            return Err(Problem::trial_only());
        }
        let setup = OwnerSetup::parse(code).map_err(Error::from)?;
        *lock(&self.replacement) = Some((folder, setup));
        Ok(())
    }

    /// Makes the setup code last checked for `folder` this computer's owner access to its
    /// register, and opens the register with it; a trial needs no code. The code is kept when
    /// this fails, to try again.
    pub async fn replace_owner_access(
        &self,
        folder: &Path,
    ) -> Result<OwnerAccessReplaced, Problem> {
        let folder = self.listed(folder)?;
        let setup = match self.trial {
            true => local::setup(),
            false => match &*lock(&self.replacement) {
                Some((checked, setup)) if *checked == folder => setup.clone(),
                _ => {
                    return Err(Problem::new(
                        "setup-code-invalid",
                        "Paste the new setup code again.",
                    ));
                }
            },
        };
        let replaced = self.engine.replace_owner_access(&folder, &setup).await?;
        *lock(&self.replacement) = None;
        let members_confirmed = replaced.member_rights == MemberRights::Confirmed;
        let info = self.reopened(&folder, replaced.register);
        Ok(OwnerAccessReplaced {
            register: info,
            members_confirmed,
            storage_problems: (replaced.storage_problems.iter())
                .map(ToString::to_string)
                .collect(),
        })
    }

    /// Creates a register in the storage of the setup code last checked; a trial needs none.
    pub async fn create(
        &self,
        name: &str,
        my_name: &str,
        folder: &Path,
        trash_retention: TrashRetention,
    ) -> Result<RegisterInfo, Problem> {
        let folder = self.new_register_folder(folder)?;
        let setup = match self.trial {
            true => local::setup(),
            false => lock(&self.setup).clone().ok_or_else(|| {
                Problem::new(
                    "setup-code-invalid",
                    "Paste the setup code again, then check it.",
                )
            })?,
        };
        let register = (self.engine)
            .create_register(&setup, name, my_name, &folder)
            .await?;
        *lock(&self.setup) = None;
        // The register exists either way; if this fails it keeps the default, which the owner
        // sees and can change in its settings.
        if trash_retention != TrashRetention::DEFAULT {
            let _ = register.set_trash_retention(trash_retention).await;
        }
        Ok(self.add(folder, register))
    }

    /// For the owner: who has access besides them.
    pub async fn members(&self, id: RegisterId) -> Result<Vec<Member>, Problem> {
        Ok(self.get(id)?.members().await?)
    }

    /// For the owner: the computers with owner access.
    pub async fn owner_devices(&self, id: RegisterId) -> Result<OwnerDevices, Problem> {
        Ok(self.get(id)?.owner_devices().await?)
    }

    /// For the owner: ends one computer's owner access. After ending this computer's, the
    /// register stays in the list without access, as after losing it.
    pub async fn end_owner_device(&self, id: RegisterId, device: &str) -> Result<Ended, Problem> {
        let ended = self.get(id)?.end_owner_device(device).await?;
        if ended == Ended::ThisComputer {
            let folder = (lock(&self.entries).iter()).find_map(|entry| match &entry.state {
                State::Open { register, .. } if register.info().id == id => {
                    Some(entry.folder.clone())
                }
                _ => None,
            });
            if let Some(folder) = folder {
                let fresh = self.entry(folder.clone());
                if let Some(entry) = (lock(&self.entries).iter_mut()).find(|e| e.folder == folder) {
                    *entry = fresh;
                }
                self.saved();
            }
        }
        Ok(ended)
    }

    /// For the owner: gives `name` access and keeps their invite code for
    /// [`Self::created_invite`]. With `passphrase`, Register makes one up.
    pub async fn invite(
        &self,
        id: RegisterId,
        name: &str,
        passphrase: bool,
    ) -> Result<InviteMade, Problem> {
        *lock(&self.created) = None;
        let register = self.get(id)?;
        let passphrase = match passphrase {
            true => Some(passphrase::generate()?),
            false => None,
        };
        let code = register.invite(name, passphrase.as_ref()).await?;
        let made = InviteMade {
            member: name.trim().to_owned(),
            passphrase: passphrase.clone(),
            code_length: code.expose().len(),
        };
        *lock(&self.created) = Some(CreatedInvite {
            register: register.info().name,
            member: made.member.clone(),
            code,
            passphrase,
        });
        Ok(made)
    }

    /// Part of the invite last made, for the clipboard.
    pub fn created_invite(&self, part: InvitePart) -> Result<Secret, Problem> {
        let created = lock(&self.created);
        let created = created.as_ref().ok_or_else(Problem::invite_gone)?;
        match part {
            InvitePart::Code => Ok(Secret::new(created.code.expose())),
            InvitePart::Passphrase => created.passphrase.clone().ok_or_else(Problem::invite_gone),
        }
    }

    /// A file name for the invite last made, from names the owner typed.
    pub fn created_invite_file_name(&self) -> Result<String, Problem> {
        let created = lock(&self.created);
        let created = created.as_ref().ok_or_else(Problem::invite_gone)?;
        Ok(invite_file_name(&created.register, &created.member))
    }

    /// Writes the invite code last made to `path`, readable only by this user where the system
    /// allows.
    pub fn save_created_invite(&self, path: &Path) -> Result<(), Problem> {
        let code = self.created_invite(InvitePart::Code)?;
        write_private(path, format!("{}\n", code.expose()).as_bytes()).map_err(|e| {
            Problem::new(
                "file-problem",
                format!(
                    "The invite couldn’t be saved there ({e}). Choose another place, or copy the \
                     code instead."
                ),
            )
        })
    }

    pub fn forget_created_invite(&self) {
        *lock(&self.created) = None;
    }

    /// For the owner: deletes the member's access at the storage provider.
    pub async fn remove_access(&self, id: RegisterId, member: MemberId) -> Result<(), Problem> {
        Ok(self.get(id)?.revoke(member).await?)
    }

    /// Where an invite code leads. The code is kept for [`Self::join`] until the next check.
    pub fn check_invite(
        &self,
        code: &str,
        passphrase: Option<&str>,
    ) -> Result<InviteDetails, Problem> {
        let passphrase = passphrase.filter(|p| !p.is_empty()).map(Secret::new);
        *lock(&self.invite) = None;
        let details = self.engine.invite_details(code, passphrase.as_ref())?;
        if self.trial && !local::is_local(&details.storage) {
            return Err(Problem::trial_only());
        }
        *lock(&self.invite) = Some(PendingInvite {
            code: Secret::new(code),
            passphrase,
        });
        Ok(details)
    }

    pub fn forget_invite(&self) {
        *lock(&self.invite) = None;
    }

    /// Joins with the invite code last checked.
    pub async fn join(&self, folder: &Path) -> Result<RegisterInfo, Problem> {
        let folder = self.new_register_folder(folder)?;
        let invite = lock(&self.invite).take().ok_or_else(|| {
            Problem::new(
                "invite-code-invalid",
                "Paste the invite code again, then check where it leads.",
            )
        })?;
        let joined = (self.engine)
            .join_register(invite.code.expose(), invite.passphrase.as_ref(), &folder)
            .await;
        match joined {
            Ok(register) => Ok(self.add(folder, register)),
            Err(e) => {
                *lock(&self.invite) = Some(invite);
                Err(e.into())
            }
        }
    }

    /// For a member of the register in `folder`, which is in the list: makes the invite code last
    /// checked this computer's access to it, and opens the register as the invited member. The
    /// code is kept when this fails, to try again.
    pub async fn join_again(&self, folder: &Path) -> Result<RegisterInfo, Problem> {
        let folder = self.listed(folder)?;
        let invite = lock(&self.invite).take().ok_or_else(|| {
            Problem::new(
                "invite-code-invalid",
                "Paste the new invite code again, then check where it leads.",
            )
        })?;
        let joined = (self.engine)
            .join_again(&folder, invite.code.expose(), invite.passphrase.as_ref())
            .await;
        match joined {
            Ok(register) => Ok(self.reopened(&folder, register)),
            Err(e) => {
                *lock(&self.invite) = Some(invite);
                Err(e.into())
            }
        }
    }

    /// Points an unavailable entry at the folder the register is in now.
    pub fn locate(&self, old: &Path, new: &Path) -> Result<RegisterInfo, Problem> {
        let new = self.picked(new)?;
        let register = self.engine.open(&new)?;
        let id = register.info().id;
        {
            let mut entries = lock(&self.entries);
            let open_twice = entries.iter().any(|entry| match &entry.state {
                State::Open { register, .. } => register.info().id == id,
                State::Unavailable(..) => false,
            });
            if open_twice {
                return Err(Problem::new(
                    "already-joined",
                    "This register is already in your list.",
                ));
            }
            let index = (entries.iter())
                .position(|entry| {
                    entry.folder == old && matches!(entry.state, State::Unavailable(..))
                })
                .ok_or_else(Problem::not_open)?;
            let control = self.start_monitor(&register);
            entries[index] = Entry {
                folder: new,
                state: State::Open {
                    register: Box::new(register.clone()),
                    control,
                },
            };
        }
        self.saved();
        Ok(register.info())
    }

    /// Takes a register that cannot be opened off the list. Its folder is not touched.
    pub fn forget(&self, folder: &Path) -> Result<(), Problem> {
        {
            let mut entries = lock(&self.entries);
            let before = entries.len();
            entries.retain(|entry| {
                entry.folder != folder || matches!(entry.state, State::Open { .. })
            });
            if entries.len() == before {
                return Err(Problem::not_open());
            }
        }
        self.saved();
        Ok(())
    }

    /// `path`, canonical, if it is a folder the app hands out for showing in the file manager:
    /// an open register's folder, a project folder directly inside it, or one of its backup and
    /// leftover-download folders.
    pub fn folder_to_show(&self, path: &Path) -> Result<PathBuf, Problem> {
        let not_there = || {
            Problem::new(
                "folder-not-found",
                "That folder isn’t there anymore. It may have been moved or removed.",
            )
        };
        let path = path.canonicalize().map_err(|_| not_there())?;
        let handed_out = path.is_dir()
            && (lock(&self.entries).iter()).any(|entry| {
                matches!(entry.state, State::Open { .. })
                    && (entry.folder.canonicalize()).is_ok_and(|root| is_handed_out(&root, &path))
            });
        handed_out.then_some(path).ok_or_else(not_there)
    }

    fn entry(&self, folder: PathBuf) -> Entry {
        let state = match self.engine.open(&folder) {
            Ok(register) => {
                let control = self.start_monitor(&register);
                State::Open {
                    register: Box::new(register),
                    control,
                }
            }
            Err(e) => {
                let reason = match e {
                    Error::NotARegister(_) => Unavailable::FolderMissing,
                    Error::NotJoined
                    | Error::PasswordStorageDamaged
                    | Error::JoinAgainUnfinished => Unavailable::NoAccess,
                    Error::OwnerAccessMissing => Unavailable::OwnerAccessLost,
                    _ => Unavailable::Damaged,
                };
                State::Unavailable(reason, e.into())
            }
        };
        Entry { folder, state }
    }

    /// Puts `register`, opened with new access, in place of the entry for `folder`. The register
    /// that entry had open used the old access; its monitor stops with it.
    fn reopened(&self, folder: &Path, register: Register) -> RegisterInfo {
        let info = register.info();
        {
            let mut entries = lock(&self.entries);
            if let Some(entry) = entries.iter_mut().find(|entry| entry.folder == folder) {
                let control = self.start_monitor(&register);
                entry.state = State::Open {
                    register: Box::new(register),
                    control,
                };
            }
        }
        self.saved();
        info
    }

    fn add(&self, folder: PathBuf, register: Register) -> RegisterInfo {
        let control = self.start_monitor(&register);
        let info = register.info();
        lock(&self.entries).push(Entry {
            folder,
            state: State::Open {
                register: Box::new(register),
                control,
            },
        });
        lock(&self.picked).clear();
        self.saved();
        info
    }

    /// The monitor stops when its [`Control`] is dropped with the entry.
    fn start_monitor(&self, register: &Register) -> Control {
        let (monitor, control) = register.monitor(Settings::default());
        apply_background(&control, *lock(&self.outlets.background));
        let id = register.info().id;
        let outlets = self.outlets.clone();
        let register = register.clone();
        let tracker = Mutex::new(Tracker::default());
        tauri::async_runtime::spawn(monitor.run(move |update| {
            let next = lock(&tracker).update(&update);
            outlets.send(Event::Activity {
                register: id,
                update,
            });
            let (outlets, register) = (outlets.clone(), register.clone());
            match next {
                Next::Nothing => {}
                Next::Warn { project, others } => {
                    tauri::async_runtime::spawn(async move {
                        outlets.both_changing(&register, project, others).await;
                    });
                }
                Next::Read(versions) => {
                    tauri::async_runtime::spawn(async move {
                        outlets.new_versions(&register, versions).await;
                    });
                }
            }
        }));
        control
    }

    fn saved(&self) {
        let folders = lock(&self.entries)
            .iter()
            .map(|e| e.folder.clone())
            .collect();
        // The registers stay open when the list cannot be written; they are only missing from
        // it at the next start.
        let _ = write_atomically(&self.list_file, &SavedList { folders });
        self.outlets.send(Event::RegistersChanged);
    }

    /// `folder` if it is a register in the list, open or not.
    /// Refused when a register in the list is `register`, also one that cannot be opened, as
    /// after this computer lost its access, which the engine alone does not see.
    fn not_listed(&self, register: RegisterId) -> Result<(), Problem> {
        let found = (lock(&self.entries).iter()).find_map(|entry| {
            let id = match &entry.state {
                State::Open { register, .. } => Some(register.info().id),
                State::Unavailable(..) => engine::register_in(&entry.folder).ok(),
            };
            (id == Some(register)).then(|| entry.folder.clone())
        });
        match found {
            Some(folder) => Err(Problem::new(
                "already-on-this-computer",
                format!(
                    "This register is already on this computer, in {}. Use it from your list of \
                     registers.",
                    folder.display()
                ),
            )),
            None => Ok(()),
        }
    }

    fn listed(&self, folder: &Path) -> Result<PathBuf, Problem> {
        (lock(&self.entries).iter())
            .find(|entry| entry.folder == folder)
            .map(|entry| entry.folder.clone())
            .ok_or_else(Problem::not_open)
    }

    fn picked(&self, folder: &Path) -> Result<PathBuf, Problem> {
        match lock(&self.picked).contains(folder) {
            true => Ok(folder.to_path_buf()),
            false => Err(Problem::choose_folder_again()),
        }
    }

    /// A folder the person picked that neither lies in nor holds an open register.
    fn new_register_folder(&self, folder: &Path) -> Result<PathBuf, Problem> {
        let folder = self.picked(folder)?;
        let canonical = folder
            .canonicalize()
            .map_err(|_| Problem::choose_folder_again())?;
        let overlaps = (lock(&self.entries).iter()).any(|entry| {
            (entry.folder.canonicalize())
                .is_ok_and(|root| root.starts_with(&canonical) || canonical.starts_with(&root))
        });
        if overlaps {
            return Err(Problem::new(
                "folder-in-use",
                "This folder is inside another register, or holds one. Choose a folder of its \
                 own.",
            ));
        }
        Ok(folder)
    }
}

/// Keeps letters, digits, spaces and dashes of names the owner typed, so the suggestion is a
/// valid file name everywhere.
fn invite_file_name(register: &str, member: &str) -> String {
    let clean = |name: &str| -> String {
        let kept: String = (name.chars())
            .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
            .take(40)
            .collect();
        kept.trim().to_owned()
    };
    match (clean(register), clean(member)) {
        (register, member) if !register.is_empty() && !member.is_empty() => {
            format!("Invite to {register} for {member}.txt")
        }
        (_, member) if !member.is_empty() => format!("Invite for {member}.txt"),
        _ => "Register invite.txt".to_owned(),
    }
}

/// On Unix the mode is set whether or not the file existed. Windows has no mode bits: a new file
/// takes the access rules of its folder and an existing one keeps its own.
fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    #[cfg(unix)]
    file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    io::Write::write_all(&mut file, bytes)
}

/// `path` and `root` are canonical.
fn is_handed_out(root: &Path, path: &Path) -> bool {
    let Ok(inside) = path.strip_prefix(root) else {
        return false;
    };
    let Some(parts) = (inside.components())
        .map(|part| part.as_os_str().to_str())
        .collect::<Option<Vec<_>>>()
    else {
        return false;
    };
    let in_local = |first: &str| first.eq_ignore_ascii_case(LOCAL_DIR);
    match parts[..] {
        [] => true,
        [project] => !in_local(project),
        [local, "backups"] | [local, "backups" | "staging", _] => in_local(local),
        _ => false,
    }
}

impl Outlets {
    fn send(&self, event: Event) {
        if let Some(listener) = &*lock(&self.listener) {
            listener(event);
        }
    }

    /// The window shows every notice; the system only while the window is in the background,
    /// so the person sees each one once where they are looking.
    fn announce(&self, announcement: Announcement) {
        if !(*lock(&self.notifications) && *lock(&self.background)) {
            return;
        }
        if let Some(announcer) = &*lock(&self.announcer) {
            announcer(announcement);
        }
    }

    async fn both_changing(&self, register: &Register, project: ProjectId, others: Vec<Activity>) {
        let Ok(Some(name)) = register.local_name(project).await else {
            return;
        };
        let id = register.info().id;
        self.announce(announce_both_changing(
            id,
            project,
            &name,
            &others,
            Timestamp::now(),
        ));
        let notice = Notice::BothChanging {
            project,
            name,
            others,
        };
        self.send(Event::Notice {
            register: id,
            notice,
        });
    }

    /// A version that cannot be read now is left to the project list.
    async fn new_versions(self: Arc<Self>, register: &Register, versions: Vec<(ProjectId, u64)>) {
        let mut read = Vec::new();
        for (project, number) in versions {
            if let Ok(Some(version)) = register.shared_version(project, number).await {
                read.push(version);
            }
        }
        let info = register.info();
        let versions = notices::worth_telling(read, info.me.id);
        if versions.is_empty() {
            return;
        }
        let first = {
            let mut pending = lock(&self.pending);
            let first = pending.is_empty();
            pending.extend(versions.iter().map(|version| (info.id, version.clone())));
            first
        };
        self.send(Event::Notice {
            register: info.id,
            notice: Notice::NewVersions { versions },
        });
        if first {
            tokio::time::sleep(GROUP_FOR).await;
            let together = std::mem::take(&mut *lock(&self.pending));
            if let Some(announcement) = announce_versions(&together) {
                self.announce(announcement);
            }
        }
    }
}

fn read_or_default<T: Default + for<'de> Deserialize<'de>>(path: &Path) -> io::Result<T> {
    match fs::read(path) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes).unwrap_or_default()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(e),
    }
}

fn apply_background(control: &Control, background: bool) {
    let every = match background {
        true => POLL_IN_BACKGROUND,
        false => Settings::default().poll_every,
    };
    control.set_poll_every(every);
}

fn write_atomically(path: &Path, value: &impl Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(value).map_err(io::Error::from)?;
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, bytes)?;
    fs::rename(&temporary, path)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
