use std::path::PathBuf;

use serde::Serialize;
use tauri::ipc::Channel;
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

use super::{Answer, open};
use crate::registers::{Event, FolderFor, Registers};
use crate::updates::Updates;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    trial: bool,
    version: String,
    checks_for_updates: bool,
    saves_private_files: bool,
    /// What the system calls this computer, as a name for the owner's other computers to show.
    computer_name: Option<String>,
}

#[tauri::command]
pub fn app_info(
    app: AppHandle,
    registers: State<'_, Registers>,
    updates: State<'_, Updates>,
) -> AppInfo {
    AppInfo {
        trial: registers.is_trial(),
        version: app.package_info().version.to_string(),
        checks_for_updates: updates.enabled(),
        saves_private_files: cfg!(unix),
        computer_name: computer_name(),
    }
}

fn computer_name() -> Option<String> {
    let name = gethostname::gethostname().into_string().ok()?;
    let name = name.strip_suffix(".local").unwrap_or(&name).trim();
    (!name.is_empty()).then(|| name.to_owned())
}

#[tauri::command]
pub fn subscribe(registers: State<'_, Registers>, events: Channel<Event>) {
    registers.subscribe(Box::new(move |event| {
        let _ = events.send(event);
    }));
}

#[tauri::command]
pub async fn choose_folder(
    app: AppHandle,
    registers: State<'_, Registers>,
    target: FolderFor,
) -> Answer<Option<PathBuf>> {
    let picked = app.dialog().file().blocking_pick_folder();
    let Some(folder) = picked.and_then(|picked| picked.into_path().ok()) else {
        return Ok(None);
    };
    if registers.remember_pick(target, folder.clone()).is_err() {
        return Ok(None);
    }
    Ok(Some(folder))
}

/// Selects a folder the app handed out in the file manager. It is revealed, never opened: a
/// project folder named like an application would otherwise start it.
#[tauri::command]
pub fn show_in_file_manager(
    app: AppHandle,
    registers: State<'_, Registers>,
    path: PathBuf,
) -> Answer<()> {
    let path = registers.folder_to_show(&path)?;
    open(app.opener().reveal_item_in_dir(path))
}
