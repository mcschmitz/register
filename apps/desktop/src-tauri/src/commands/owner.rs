use std::path::PathBuf;

use register_core::engine::{
    Ended, Member, MemberId, OwnerAccessMode, OwnerDevices, RegisterId, StorageProvider,
    StorageSetup,
};
use tauri::{AppHandle, State};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

use super::{Answer, open};
use crate::problem::Problem;
use crate::registers::{
    IdentityChoice, InviteMade, InvitePart, OwnedDetails, OwnerAccessReplaced, Registers,
};

/// For the owner of the register in `folder`: the provider's page and the command that makes a
/// new setup code there, without opening it.
#[tauri::command]
pub fn owner_access_steps(
    registers: State<'_, Registers>,
    folder: PathBuf,
) -> Answer<StorageSetup> {
    registers.owner_access_setup(&folder, OwnerAccessMode::ReplaceAll, None)
}

/// For the owner of the register in `folder`: opens the provider's page and returns the command
/// that makes a new setup code there.
#[tauri::command]
pub fn open_owner_access_setup(
    app: AppHandle,
    registers: State<'_, Registers>,
    folder: PathBuf,
    mode: OwnerAccessMode,
    computer: Option<String>,
) -> Answer<StorageSetup> {
    let setup = registers.owner_access_setup(&folder, mode, computer.as_deref())?;
    open(app.opener().open_url(&setup.url, None::<&str>))?;
    Ok(setup)
}

/// Keeps a new setup code for `replace_owner_access`, so the window can drop it.
#[tauri::command]
pub fn check_owner_setup_code(
    registers: State<'_, Registers>,
    folder: PathBuf,
    setup_code: String,
) -> Answer<u64> {
    registers.check_owner_setup_code(&folder, &setup_code)
}

#[tauri::command]
pub async fn replace_owner_access(
    registers: State<'_, Registers>,
    attempt_id: u64,
    folder: PathBuf,
) -> Answer<OwnerAccessReplaced> {
    registers.replace_owner_access(attempt_id, &folder).await
}

/// For an owner opening a register they own on this computer: opens the provider's page and
/// returns the command that makes a setup code there.
#[tauri::command]
pub fn open_owned_register_setup(
    app: AppHandle,
    registers: State<'_, Registers>,
    provider: StorageProvider,
    mode: OwnerAccessMode,
    computer: Option<String>,
) -> Answer<StorageSetup> {
    let setup = registers.owned_register_setup(provider, mode, computer.as_deref())?;
    open(app.opener().open_url(&setup.url, None::<&str>))?;
    Ok(setup)
}

#[tauri::command]
pub fn begin_owned_check(registers: State<'_, Registers>, setup_code: String) -> Answer<u64> {
    registers.begin_owned_check(&setup_code)
}

#[tauri::command]
pub fn forget_owned_check(registers: State<'_, Registers>, check_id: u64) {
    registers.forget_owned_check(check_id);
}

#[tauri::command]
pub async fn check_owned_setup_code(
    registers: State<'_, Registers>,
    check_id: u64,
) -> Answer<OwnedDetails> {
    registers.check_owned_setup_code(check_id).await
}

#[tauri::command]
pub async fn open_as_owner(
    registers: State<'_, Registers>,
    check_id: u64,
    identity: IdentityChoice,
    folder: PathBuf,
) -> Answer<OwnerAccessReplaced> {
    registers.open_as_owner(check_id, identity, &folder).await
}

#[tauri::command]
pub async fn list_members(
    registers: State<'_, Registers>,
    register: RegisterId,
) -> Answer<Vec<Member>> {
    registers.members(register).await
}

#[tauri::command]
pub async fn owner_devices(
    registers: State<'_, Registers>,
    register: RegisterId,
) -> Answer<OwnerDevices> {
    registers.owner_devices(register).await
}

#[tauri::command]
pub async fn end_owner_device(
    registers: State<'_, Registers>,
    register: RegisterId,
    device: String,
) -> Answer<Ended> {
    registers.end_owner_device(register, &device).await
}

/// The invite code stays in the app; the window copies or saves it with the commands below.
#[tauri::command]
pub async fn invite_member(
    registers: State<'_, Registers>,
    register: RegisterId,
    name: String,
    with_passphrase: bool,
) -> Answer<InviteMade> {
    registers.invite(register, &name, with_passphrase).await
}

#[tauri::command]
pub fn copy_invite(
    app: AppHandle,
    registers: State<'_, Registers>,
    part: InvitePart,
) -> Answer<()> {
    let text = registers.created_invite(part)?;
    app.clipboard()
        .write_text(text.expose().to_owned())
        .map_err(|_| {
            Problem::new(
                "cannot-copy",
                "This computer didn’t let Register copy. Save the invite as a file instead.",
            )
        })
}

/// Asks where to save the invite code in the system's save dialog; `None` when cancelled.
#[tauri::command]
pub async fn save_invite(
    app: AppHandle,
    registers: State<'_, Registers>,
) -> Answer<Option<PathBuf>> {
    let name = registers.created_invite_file_name()?;
    let picked = (app.dialog().file())
        .set_file_name(name)
        .add_filter("Text", &["txt"])
        .blocking_save_file();
    let Some(path) = picked.and_then(|picked| picked.into_path().ok()) else {
        return Ok(None);
    };
    registers.save_created_invite(&path)?;
    Ok(Some(path))
}

#[tauri::command]
pub fn forget_created_invite(registers: State<'_, Registers>) {
    registers.forget_created_invite();
}

#[tauri::command]
pub async fn remove_access(
    registers: State<'_, Registers>,
    register: RegisterId,
    member: MemberId,
) -> Answer<()> {
    registers.remove_access(register, member).await
}
