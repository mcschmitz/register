mod commands;
mod passphrase;
mod problem;
mod progress;
mod registers;
mod updates;

use std::fs::File;
use std::path::PathBuf;
use std::sync::Arc;

use register_core::engine::{Engine, local};
use tauri::{Manager, WindowEvent};

pub use problem::Problem;
pub use registers::{Event, InviteMade, InvitePart, RegisterEntry, Registers, Unavailable};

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
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.unminimize();
                    let _ = window.set_focus();
                }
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
            app.manage(Registers::start(engine, trial, &state_folder)?);
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::Focused(focused) = event {
                window.state::<Registers>().set_background(!focused);
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::subscribe,
            commands::list_registers,
            commands::open_storage_setup,
            commands::choose_folder,
            commands::check_setup_code,
            commands::forget_setup_code,
            commands::create_register,
            commands::check_invite,
            commands::forget_invite,
            commands::join_register,
            commands::locate_register,
            commands::forget_register,
            commands::show_in_file_manager,
            commands::list_projects,
            commands::get_project,
            commands::list_new_folders,
            commands::preview_add,
            commands::add_project,
            commands::download,
            commands::preview_share,
            commands::share,
            commands::preview_update,
            commands::update,
            commands::preview_restore,
            commands::restore,
            commands::free_up_space,
            commands::move_to_trash,
            commands::put_back,
            commands::left_over,
            commands::remove_backup,
            commands::remove_staged,
            commands::list_members,
            commands::invite_member,
            commands::copy_invite,
            commands::save_invite,
            commands::forget_created_invite,
            commands::remove_access,
            commands::trash_retention,
            commands::set_trash_retention,
            commands::storage_usage,
            commands::preview_erase,
            commands::erase,
            updates::check_for_update,
            updates::install_update,
        ])
        .run(context)
        .expect("error while running the app");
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
