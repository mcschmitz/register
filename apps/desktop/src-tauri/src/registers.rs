use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use register_core::engine::{
    ActivityUpdate, Control, Engine, Error, InviteCode, InviteDetails, Member, MemberId,
    OwnerSetup, ProjectId, Register, RegisterId, RegisterInfo, Secret, Settings, Storage,
    TrashRetention, local,
};
use serde::{Deserialize, Serialize};

use crate::passphrase;
use crate::problem::Problem;

const LIST_FILE: &str = "registers.json";
const POLL_IN_BACKGROUND: Duration = Duration::from_secs(5 * 60);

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
}

pub type Listener = Box<dyn Fn(Event) + Send + Sync>;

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
    Damaged,
}

/// The app's own record of the registers on this computer: their folders, nothing secret.
#[derive(Default, Serialize, Deserialize)]
struct SavedList {
    folders: Vec<PathBuf>,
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

/// What the window learns about an invite it asked for. The code itself stays here.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InviteMade {
    pub member: String,
    /// Shown once, to be sent separately from the code.
    pub passphrase: Option<String>,
    pub code_length: usize,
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
    created: Mutex<Option<CreatedInvite>>,
    listener: Arc<Mutex<Option<Listener>>>,
    background: Mutex<bool>,
}

impl Registers {
    /// Opens every register in the list kept in `state_folder`. With `trial`, only registers
    /// stored in a local folder can be created or joined.
    pub fn start(engine: Engine, trial: bool, state_folder: &Path) -> io::Result<Self> {
        fs::create_dir_all(state_folder)?;
        let list_file = state_folder.join(LIST_FILE);
        let saved: SavedList = match fs::read(&list_file) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => SavedList::default(),
            Err(e) => return Err(e),
        };
        let registers = Self {
            engine,
            trial,
            list_file,
            entries: Mutex::new(Vec::new()),
            picked: Mutex::default(),
            invite: Mutex::default(),
            setup: Mutex::default(),
            created: Mutex::default(),
            listener: Arc::default(),
            background: Mutex::new(false),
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
        *lock(&self.listener) = Some(listener);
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
        *lock(&self.background) = background;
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
            passphrase: passphrase.as_ref().map(|p| p.expose().to_owned()),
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

    /// `path` if it is inside an open register, for showing in the file manager.
    pub fn inside_open_register(&self, path: &Path) -> Result<PathBuf, Problem> {
        let not_there = || {
            Problem::new(
                "folder-not-found",
                "That folder isn’t there anymore. It may have been moved or removed.",
            )
        };
        let path = path.canonicalize().map_err(|_| not_there())?;
        let inside = (lock(&self.entries).iter()).any(|entry| {
            matches!(entry.state, State::Open { .. })
                && (entry.folder.canonicalize()).is_ok_and(|root| path.starts_with(root))
        });
        inside.then_some(path).ok_or_else(not_there)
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
                    Error::NotJoined | Error::PasswordStorageDamaged => Unavailable::NoAccess,
                    _ => Unavailable::Damaged,
                };
                State::Unavailable(reason, e.into())
            }
        };
        Entry { folder, state }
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
        apply_background(&control, *lock(&self.background));
        let id = register.info().id;
        let listener = self.listener.clone();
        tauri::async_runtime::spawn(monitor.run(move |update| {
            if let Some(listener) = &*lock(&listener) {
                listener(Event::Activity {
                    register: id,
                    update,
                });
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
        if let Some(listener) = &*lock(&self.listener) {
            listener(Event::RegistersChanged);
        }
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

fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    io::Write::write_all(&mut options.open(path)?, bytes)
}

fn apply_background(control: &Control, background: bool) {
    let every = match background {
        true => POLL_IN_BACKGROUND,
        false => Settings::default().poll_every,
    };
    control.set_poll_every(every);
}

fn write_atomically(path: &Path, list: &SavedList) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(list).map_err(io::Error::from)?;
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, bytes)?;
    fs::rename(&temporary, path)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
