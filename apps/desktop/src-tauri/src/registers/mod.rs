mod invites;
mod outlets;
mod owner;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use register_core::access::LOCAL_DIR;
use register_core::engine::{
    self, Control, Engine, Error, ProjectId, Register, RegisterId, RegisterInfo, Settings,
};
use serde::{Deserialize, Serialize};

use crate::notices::{Next, Target, Tracker};
use crate::problem::Problem;

use invites::{CreatedInvite, InviteCheck};
pub use invites::{InviteMade, InvitePart};
pub use outlets::{Announcer, Event};
use outlets::{Listener, Outlets};
pub use owner::{IdentityChoice, OwnedDetails, OwnerAccessReplaced, SetupDetails};

const LIST_FILE: &str = "registers.json";
const PREFERENCES_FILE: &str = "preferences.json";
const POLL_IN_BACKGROUND: Duration = Duration::from_secs(5 * 60);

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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FolderFor {
    Create(u64),
    Join(u64),
    Open(u64),
    Locate,
}

#[derive(Default)]
struct PickedFolder(Option<PathBuf>);

impl PickedFolder {
    fn require(&self, folder: &Path) -> Result<PathBuf, Problem> {
        self.0
            .as_ref()
            .filter(|picked| *picked == folder)
            .cloned()
            .ok_or_else(Problem::choose_folder_again)
    }
}

/// The registers this app has open, and what it needs to open more.
pub struct Registers {
    engine: Engine,
    trial: bool,
    list_file: PathBuf,
    entries: Mutex<Vec<Entry>>,
    located: Mutex<PickedFolder>,
    invite: Mutex<InviteCheck>,
    /// Changes to register folders and saved access take turns, even after leaving a form.
    saving: tokio::sync::Mutex<()>,
    setups: Mutex<owner::Setups>,
    /// Opening a register the owner has elsewhere, with what checking it found.
    owned: Mutex<owner::OwnerCheck>,
    created: Mutex<Option<CreatedInvite>>,
    preferences_file: PathBuf,
    outlets: Arc<Outlets>,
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
            located: Mutex::default(),
            invite: Mutex::default(),
            saving: tokio::sync::Mutex::default(),
            setups: Mutex::default(),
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

    pub fn remember_pick(&self, target: FolderFor, folder: PathBuf) -> Result<(), Problem> {
        let picked = PickedFolder(Some(folder));
        match target {
            FolderFor::Create(id) => lock(&self.setups).creation(id)?.picked = picked,
            FolderFor::Join(id) => lock(&self.invite).require(id)?.picked = picked,
            FolderFor::Open(id) => lock(&self.owned).require(id)?.picked = picked,
            FolderFor::Locate => *lock(&self.located) = picked,
        }
        Ok(())
    }

    /// Points an unavailable entry at the folder the register is in now.
    pub fn locate(&self, old: &Path, new: &Path) -> Result<RegisterInfo, Problem> {
        let new = lock(&self.located)
            .0
            .take_if(|picked| *picked == new)
            .ok_or_else(Problem::choose_folder_again)?;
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
            let control = self.start_monitor(&register)?;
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
        let opened = (self.engine.open(&folder)).and_then(|register| {
            let control = self.start_monitor(&register)?;
            Ok((register, control))
        });
        let state = match opened {
            Ok((register, control)) => State::Open {
                register: Box::new(register),
                control,
            },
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
    fn reopened(&self, folder: &Path, register: Register) -> Result<RegisterInfo, Problem> {
        let info = register.info();
        {
            let mut entries = lock(&self.entries);
            if let Some(entry) = entries.iter_mut().find(|entry| entry.folder == folder) {
                let control = self.start_monitor(&register)?;
                entry.state = State::Open {
                    register: Box::new(register),
                    control,
                };
            }
        }
        self.saved();
        Ok(info)
    }

    fn add(&self, folder: PathBuf, register: Register) -> Result<RegisterInfo, Problem> {
        let control = self.start_monitor(&register)?;
        let info = register.info();
        lock(&self.entries).push(Entry {
            folder,
            state: State::Open {
                register: Box::new(register),
                control,
            },
        });
        self.saved();
        Ok(info)
    }

    /// The monitor stops when its [`Control`] is dropped with the entry.
    fn start_monitor(&self, register: &Register) -> Result<Control, Error> {
        let (monitor, control) = register.monitor(Settings::default())?;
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
        Ok(control)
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

    /// A folder the person picked that neither lies in nor holds an open register.
    fn new_register_folder(&self, folder: PathBuf) -> Result<PathBuf, Problem> {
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
