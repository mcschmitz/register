use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use register_core::engine::{
    ActivityUpdate, Control, Engine, Error, InviteDetails, OwnerSetup, ProjectId, Register,
    RegisterId, RegisterInfo, Secret, Settings, local,
};
use serde::{Deserialize, Serialize};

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

    pub async fn create(
        &self,
        name: &str,
        my_name: &str,
        folder: &Path,
        setup_code: &str,
    ) -> Result<RegisterInfo, Problem> {
        let folder = self.new_register_folder(folder)?;
        let setup = match self.trial {
            true if setup_code.trim().is_empty() => local::setup(),
            true => return Err(Problem::trial_only()),
            false => OwnerSetup::parse(setup_code).map_err(Error::from)?,
        };
        let register = (self.engine)
            .create_register(&setup, name, my_name, &folder)
            .await?;
        Ok(self.add(folder, register))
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
