mod commands;
mod notices;
mod passphrase;
mod problem;
mod progress;
mod registers;
mod updates;

use std::collections::HashMap;
use std::fs::File;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use register_core::engine::{Engine, local};
use tauri::plugin::PermissionState;
use tauri::{AppHandle, Manager, WindowEvent};
use tauri_plugin_notification::NotificationExt;

pub use notices::{Announcement, Notice, Target};
pub use problem::Problem;
pub use registers::{
    Announcer, Event, FolderFor, IdentityChoice, InviteMade, InvitePart, OwnedDetails,
    OwnerAccessReplaced, RegisterEntry, Registers, Unavailable,
};

/// How the app was started.
#[derive(Debug, PartialEq, Eq)]
pub enum Mode {
    Normal,
    /// `--local-storage` and `--local-keychain`, as for the command line: `storage` stands in
    /// for the online storage and `keychain` for this computer's password storage. The list
    /// of registers is kept in `keychain` too, so each simulated computer has its own.
    Trial {
        storage: PathBuf,
        keychain: PathBuf,
    },
}

impl Mode {
    pub fn from_args(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let (mut storage, mut keychain) = (None, None);
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            let slot = match arg.as_str() {
                "--local-storage" => &mut storage,
                "--local-keychain" => &mut keychain,
                _ => continue,
            };
            *slot = Some(PathBuf::from(
                args.next().ok_or(format!("{arg} needs a folder"))?,
            ));
        }
        match (storage, keychain) {
            (None, None) => Ok(Self::Normal),
            (Some(storage), Some(keychain)) => Ok(Self::Trial { storage, keychain }),
            _ => Err("--local-storage and --local-keychain go together".into()),
        }
    }
}

pub fn run(mode: Mode) {
    let context = tauri::generate_context!();
    let mut builder = tauri::Builder::default();
    let check_for_updates = updates::configured(context.config());
    if check_for_updates {
        builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
    }
    // A trial lets two simulated computers run side by side, each locking its own folder.
    let mut _trial_lock: Option<File> = None;
    match &mode {
        Mode::Normal => {
            builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| {
                bring_to_front(app);
            }));
        }
        Mode::Trial { keychain, .. } => match lock_folder(keychain) {
            Ok(file) => _trial_lock = Some(file),
            Err(message) => {
                eprintln!("register: {message}");
                std::process::exit(1);
            }
        },
    }
    builder
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .manage(updates::Updates::new(check_for_updates))
        .setup(move |app| {
            let (engine, state_folder, trial) = match &mode {
                Mode::Normal => (Engine::system(), app.path().app_data_dir()?, false),
                Mode::Trial { storage, keychain } => (
                    Engine::new(
                        Arc::new(local::Keys(keychain.clone())),
                        Arc::new(local::Folder(storage.clone())),
                    ),
                    keychain.clone(),
                    true,
                ),
            };
            if trial && let Some(window) = app.get_webview_window("main") {
                window.set_title("Register (trial)")?;
            }
            let registers = Registers::start(engine, trial, &state_folder)?;
            registers.set_announcer(announcer(app.handle()));
            app.manage(registers);
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::Focused(focused) = event {
                window.state::<Registers>().set_background(!focused);
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::app::app_info,
            commands::app::subscribe,
            commands::register_list::list_registers,
            commands::register_list::open_storage_setup,
            commands::app::choose_folder,
            commands::register_list::check_setup_code,
            commands::register_list::forget_setup_code,
            commands::register_list::create_register,
            commands::owner::owner_access_steps,
            commands::owner::open_owner_access_setup,
            commands::owner::check_owner_setup_code,
            commands::owner::replace_owner_access,
            commands::owner::open_owned_register_setup,
            commands::owner::begin_owned_check,
            commands::owner::forget_owned_check,
            commands::owner::check_owned_setup_code,
            commands::owner::open_as_owner,
            commands::register_list::begin_invite_check,
            commands::register_list::check_invite,
            commands::register_list::forget_invite,
            commands::register_list::join_register,
            commands::register_list::join_again,
            commands::register_list::locate_register,
            commands::register_list::forget_register,
            commands::app::show_in_file_manager,
            commands::projects::list_projects,
            commands::projects::get_project,
            commands::projects::list_new_folders,
            commands::projects::list_folders_for,
            commands::projects::preview_add,
            commands::projects::start_add,
            commands::projects::continue_add,
            commands::projects::cancel_add,
            commands::projects::download,
            commands::projects::compare_folder,
            commands::projects::cancel_compare,
            commands::projects::use_folder,
            commands::projects::preview_share,
            commands::projects::share,
            commands::projects::preview_update,
            commands::projects::update,
            commands::projects::preview_restore,
            commands::projects::restore,
            commands::projects::free_up_space,
            commands::projects::move_to_trash,
            commands::projects::put_back,
            commands::backups::left_over,
            commands::backups::remove_backup,
            commands::backups::remove_staged,
            commands::owner::list_members,
            commands::owner::owner_devices,
            commands::owner::end_owner_device,
            commands::owner::invite_member,
            commands::owner::copy_invite,
            commands::owner::save_invite,
            commands::owner::forget_created_invite,
            commands::owner::remove_access,
            commands::settings::trash_retention,
            commands::settings::set_trash_retention,
            commands::settings::storage_usage,
            commands::projects::preview_erase,
            commands::projects::erase,
            commands::settings::notification_settings,
            commands::settings::set_notifications,
            updates::check_for_update,
            updates::install_update,
        ])
        .run(context)
        .expect("error while running the app");
}

/// Shows system notifications and, where the system reports a click on one, brings the window
/// to what it was about.
fn announcer(app: &AppHandle) -> Announcer {
    let targets: Arc<Mutex<HashMap<i32, Target>>> = Arc::default();
    let clicked = targets.clone();
    let handle = app.clone();
    let _ = app.notification().on_action(move |performed| {
        if performed.action_id() != "tap" {
            return;
        }
        let Some(id) = performed.notification().map(|n| n.id()) else {
            return;
        };
        let target = clicked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&id)
            .copied();
        if let Some(target) = target {
            bring_to_front(&handle);
            handle.state::<Registers>().show(target);
        }
    });
    let next_id = AtomicI32::new(1);
    let app = app.clone();
    Box::new(move |announcement: Announcement| {
        let notification = app.notification();
        let allowed = match notification.permission_state() {
            Ok(PermissionState::Granted) => true,
            Ok(PermissionState::Prompt | PermissionState::PromptWithRationale) => {
                matches!(
                    notification.request_permission(),
                    Ok(PermissionState::Granted)
                )
            }
            _ => false,
        };
        if !allowed {
            return;
        }
        let id = next_id.fetch_add(1, Ordering::Relaxed);
        {
            let mut targets = targets.lock().unwrap_or_else(PoisonError::into_inner);
            targets.retain(|shown, _| id - shown < 100);
            targets.insert(id, announcement.target);
        }
        let _ = (notification.builder())
            .id(id)
            .title(announcement.title)
            .body(announcement.body)
            .show();
    })
}

fn bring_to_front(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn lock_folder(folder: &std::path::Path) -> Result<File, String> {
    std::fs::create_dir_all(folder).map_err(|e| format!("cannot use {}: {e}", folder.display()))?;
    let file = File::create(folder.join("app.lock"))
        .map_err(|e| format!("cannot use {}: {e}", folder.display()))?;
    file.try_lock().map_err(|_| {
        format!(
            "Register is already running with {} as its keychain",
            folder.display()
        )
    })?;
    Ok(file)
}
