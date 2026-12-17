use std::path::PathBuf;

use register_core::engine::{
    self, InviteDetails, RegisterInfo, Storage, StorageProvider, StorageSetup, TrashRetention,
};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

use super::{Answer, open};
use crate::registers::{RegisterEntry, Registers};

#[tauri::command]
pub fn list_registers(registers: State<'_, Registers>) -> Vec<RegisterEntry> {
    registers.list()
}

/// Opens the provider's setup page in the browser and returns the command to run there.
#[tauri::command]
pub fn open_storage_setup(
    app: AppHandle,
    provider: StorageProvider,
    computer: Option<String>,
) -> Answer<StorageSetup> {
    let setup = engine::storage_setup(provider, computer.as_deref())?;
    open(app.opener().open_url(&setup.url, None::<&str>))?;
    Ok(setup)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupDetails {
    storage: Storage,
}

/// Checks a setup code and keeps it for `create_register`, so the window can drop it.
#[tauri::command]
pub fn check_setup_code(
    registers: State<'_, Registers>,
    setup_code: String,
    provider: StorageProvider,
) -> Answer<SetupDetails> {
    let storage = registers.check_setup_code(&setup_code, provider)?;
    Ok(SetupDetails { storage })
}

#[tauri::command]
pub fn forget_setup_code(registers: State<'_, Registers>) {
    registers.forget_setup_code();
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateInput {
    name: String,
    my_name: String,
    folder: PathBuf,
    trash_retention: TrashRetention,
}

#[tauri::command]
pub async fn create_register(
    registers: State<'_, Registers>,
    input: CreateInput,
) -> Answer<RegisterInfo> {
    (registers.create(
        &input.name,
        &input.my_name,
        &input.folder,
        input.trash_retention,
    ))
    .await
}

#[tauri::command]
pub fn begin_invite_check(
    registers: State<'_, Registers>,
    invite_code: String,
    passphrase: Option<String>,
    rejoin_folder: Option<PathBuf>,
) -> u64 {
    registers.begin_invite_check(
        &invite_code,
        passphrase.as_deref(),
        rejoin_folder.as_deref(),
    )
}

#[tauri::command]
pub async fn check_invite(registers: State<'_, Registers>, check_id: u64) -> Answer<InviteDetails> {
    registers.check_invite(check_id)
}

#[tauri::command]
pub fn forget_invite(registers: State<'_, Registers>, check_id: u64) {
    registers.forget_invite(check_id);
}

#[tauri::command]
pub async fn join_register(
    registers: State<'_, Registers>,
    check_id: u64,
    folder: PathBuf,
) -> Answer<RegisterInfo> {
    registers.join(check_id, &folder).await
}

#[tauri::command]
pub async fn join_again(
    registers: State<'_, Registers>,
    check_id: u64,
    folder: PathBuf,
) -> Answer<RegisterInfo> {
    registers.join_again(check_id, &folder).await
}

#[tauri::command]
pub fn locate_register(
    registers: State<'_, Registers>,
    old: PathBuf,
    folder: PathBuf,
) -> Answer<RegisterInfo> {
    registers.locate(&old, &folder)
}

#[tauri::command]
pub fn forget_register(registers: State<'_, Registers>, folder: PathBuf) -> Answer<()> {
    registers.forget(&folder)
}
