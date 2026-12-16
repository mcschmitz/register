//! What the window can ask for. Each command maps onto one call of `register_core::engine`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use register_core::engine::{
    self, AddingProject, Applied, BackupInfo, ChangePreview, ConflictChoice, Ended, ErasePreview,
    FolderComparison, InviteDetails, Member, MemberId, NewFolder, OwnerAccessMode, OwnerDevices,
    Progress, ProjectDetail, ProjectId, ProjectList, ProjectSummary, Register, RegisterId,
    RegisterInfo, RelPath, Restored, Settled, SharePreview, StagedContent, Storage,
    StorageProvider, StorageSetup, StorageUsage, TrashRetention, VersionInfo,
};
use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use tauri::{AppHandle, State};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_opener::OpenerExt;

use crate::problem::Problem;
use crate::progress::Throttled;
use crate::registers::{
    Event, IdentityChoice, InviteMade, InvitePart, OwnedDetails, OwnerAccessReplaced,
    RegisterEntry, Registers,
};
use crate::updates::Updates;

type Answer<T> = Result<T, Problem>;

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

#[tauri::command]
pub async fn choose_folder(
    app: AppHandle,
    registers: State<'_, Registers>,
) -> Answer<Option<PathBuf>> {
    let picked = app.dialog().file().blocking_pick_folder();
    let Some(folder) = picked.and_then(|picked| picked.into_path().ok()) else {
        return Ok(None);
    };
    registers.remember_pick(folder.clone());
    Ok(Some(folder))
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
) -> Answer<SetupDetails> {
    let storage = registers.check_setup_code(&setup_code)?;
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
) -> Answer<()> {
    registers.check_owner_setup_code(&folder, &setup_code)
}

#[tauri::command]
pub async fn replace_owner_access(
    registers: State<'_, Registers>,
    folder: PathBuf,
) -> Answer<OwnerAccessReplaced> {
    registers.replace_owner_access(&folder).await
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

/// Where a setup code for an existing register leads; keeps the code for `open_as_owner`, so the
/// window can drop it.
#[tauri::command]
pub async fn check_owned_setup_code(
    registers: State<'_, Registers>,
    setup_code: String,
) -> Answer<OwnedDetails> {
    registers.check_owned_setup_code(&setup_code).await
}

#[tauri::command]
pub async fn open_as_owner(
    registers: State<'_, Registers>,
    identity: IdentityChoice,
    folder: PathBuf,
) -> Answer<OwnerAccessReplaced> {
    registers.open_as_owner(identity, &folder).await
}

#[tauri::command]
pub fn check_invite(
    registers: State<'_, Registers>,
    invite_code: String,
    passphrase: Option<String>,
) -> Answer<InviteDetails> {
    registers.check_invite(&invite_code, passphrase.as_deref())
}

#[tauri::command]
pub fn forget_invite(registers: State<'_, Registers>) {
    registers.forget_invite();
}

#[tauri::command]
pub async fn join_register(
    registers: State<'_, Registers>,
    folder: PathBuf,
) -> Answer<RegisterInfo> {
    registers.join(&folder).await
}

/// For a member of the register in `folder`: joins it again with the invite code last checked.
#[tauri::command]
pub async fn join_again(registers: State<'_, Registers>, folder: PathBuf) -> Answer<RegisterInfo> {
    registers.join_again(&folder).await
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

#[tauri::command]
pub async fn list_projects(
    registers: State<'_, Registers>,
    register: RegisterId,
) -> Answer<ProjectList> {
    Ok(registers.get(register)?.projects().await?)
}

#[tauri::command]
pub async fn get_project(
    registers: State<'_, Registers>,
    register: RegisterId,
    project: ProjectId,
) -> Answer<ProjectDetail> {
    Ok(registers.get(register)?.project(project).await?)
}

#[tauri::command]
pub async fn list_new_folders(
    registers: State<'_, Registers>,
    register: RegisterId,
) -> Answer<Vec<NewFolder>> {
    Ok(registers.get(register)?.new_folders().await?)
}

#[tauri::command]
pub async fn list_folders_for(
    registers: State<'_, Registers>,
    register: RegisterId,
    project: ProjectId,
) -> Answer<Vec<NewFolder>> {
    Ok(registers.get(register)?.folders_for(project).await?)
}

#[tauri::command]
pub async fn preview_add(
    registers: State<'_, Registers>,
    register: RegisterId,
    folder: String,
) -> Answer<SharePreview> {
    Ok(registers.get(register)?.preview_add(&folder).await?)
}

/// Claims a folder for a new project; `continue_add` shares it.
#[tauri::command]
pub async fn start_add(
    registers: State<'_, Registers>,
    register: RegisterId,
    folder: String,
    message: String,
) -> Answer<AddingProject> {
    Ok(registers
        .get(register)?
        .start_add(&folder, &message)
        .await?)
}

/// Waits for the adds before it, then shares the folder as version 1.
#[tauri::command]
pub async fn continue_add(
    registers: State<'_, Registers>,
    register: RegisterId,
    project: ProjectId,
    on_progress: Channel<Progress>,
) -> Answer<ProjectSummary> {
    let open = registers.get(register)?;
    let progress = reporter(&on_progress);
    let added = open.continue_add(project, &|p| progress.report(p)).await?;
    registers.check(register, added.id);
    Ok(added)
}

/// False when the project was shared before the add could stop.
#[tauri::command]
pub async fn cancel_add(
    registers: State<'_, Registers>,
    register: RegisterId,
    project: ProjectId,
) -> Answer<bool> {
    Ok(registers.get(register)?.cancel_add(project).await?)
}

#[tauri::command]
pub async fn download(
    registers: State<'_, Registers>,
    register: RegisterId,
    project: ProjectId,
    on_progress: Channel<Progress>,
) -> Answer<Applied> {
    let open = registers.get(register)?;
    let progress = reporter(&on_progress);
    let applied = open.download(project, &|p| progress.report(p)).await?;
    registers.check(register, project);
    Ok(applied)
}

/// Fails with the kind "cancelled" once `cancel_compare` stopped it.
#[tauri::command]
pub async fn compare_folder(
    registers: State<'_, Registers>,
    register: RegisterId,
    project: ProjectId,
    folder: Option<String>,
    on_progress: Channel<Progress>,
) -> Answer<FolderComparison> {
    let open = registers.get(register)?;
    let progress = reporter(&on_progress);
    let report = |p| progress.report(p);
    let compared = (open.compare_folder(project, folder.as_deref(), &report)).await;
    if compared.as_ref().is_ok_and(|compared| compared.reconnected) {
        registers.check(register, project);
    }
    Ok(compared?)
}

#[tauri::command]
pub fn cancel_compare(
    registers: State<'_, Registers>,
    register: RegisterId,
    project: ProjectId,
) -> Answer<()> {
    registers.get(register)?.cancel_compare(project);
    Ok(())
}

#[tauri::command]
pub async fn use_folder(
    registers: State<'_, Registers>,
    register: RegisterId,
    project: ProjectId,
    settled: Settled,
    on_progress: Channel<Progress>,
) -> Answer<Applied> {
    let open = registers.get(register)?;
    let progress = reporter(&on_progress);
    let report = |p| progress.report(p);
    let applied = open.use_folder(project, settled, &report).await;
    registers.check(register, project);
    Ok(applied?)
}

#[tauri::command]
pub async fn preview_share(
    registers: State<'_, Registers>,
    register: RegisterId,
    project: ProjectId,
) -> Answer<SharePreview> {
    Ok(registers.get(register)?.preview_share(project).await?)
}

#[tauri::command]
pub async fn share(
    registers: State<'_, Registers>,
    register: RegisterId,
    project: ProjectId,
    message: String,
    on_progress: Channel<Progress>,
) -> Answer<VersionInfo> {
    let open = registers.get(register)?;
    let progress = reporter(&on_progress);
    let shared = open.share(project, &message, &|p| progress.report(p)).await;
    registers.check(register, project);
    Ok(shared?)
}

#[tauri::command]
pub async fn preview_update(
    registers: State<'_, Registers>,
    register: RegisterId,
    project: ProjectId,
    choices: BTreeMap<RelPath, ConflictChoice>,
) -> Answer<ChangePreview> {
    Ok(registers
        .get(register)?
        .preview_update(project, &choices)
        .await?)
}

#[tauri::command]
pub async fn update(
    registers: State<'_, Registers>,
    register: RegisterId,
    project: ProjectId,
    to: u64,
    choices: BTreeMap<RelPath, ConflictChoice>,
    on_progress: Channel<Progress>,
) -> Answer<Applied> {
    let open = registers.get(register)?;
    let progress = reporter(&on_progress);
    let applied = (open.update(project, to, &choices, &|p| progress.report(p))).await;
    registers.check(register, project);
    Ok(applied?)
}

#[tauri::command]
pub async fn preview_restore(
    registers: State<'_, Registers>,
    register: RegisterId,
    project: ProjectId,
    version: u64,
) -> Answer<ChangePreview> {
    Ok(registers
        .get(register)?
        .preview_restore(project, version)
        .await?)
}

#[tauri::command]
pub async fn restore(
    registers: State<'_, Registers>,
    register: RegisterId,
    project: ProjectId,
    version: u64,
    message: String,
    on_progress: Channel<Progress>,
) -> Answer<Restored> {
    let open = registers.get(register)?;
    let progress = reporter(&on_progress);
    let restored = (open.restore(project, version, &message, &|p| progress.report(p))).await;
    registers.check(register, project);
    Ok(restored?)
}

#[tauri::command]
pub async fn free_up_space(
    registers: State<'_, Registers>,
    register: RegisterId,
    project: ProjectId,
    discard_unshared: bool,
) -> Answer<Option<BackupInfo>> {
    let freed = (registers.get(register)?)
        .free_up_space(project, discard_unshared)
        .await?;
    registers.check(register, project);
    Ok(freed)
}

#[tauri::command]
pub async fn move_to_trash(
    registers: State<'_, Registers>,
    register: RegisterId,
    project: ProjectId,
    message: String,
) -> Answer<VersionInfo> {
    Ok(registers.get(register)?.trash(project, &message).await?)
}

#[tauri::command]
pub async fn put_back(
    registers: State<'_, Registers>,
    register: RegisterId,
    project: ProjectId,
    message: String,
) -> Answer<VersionInfo> {
    let open = registers.get(register)?;
    let version = open.put_back(project, &message).await?;
    registers.check(register, project);
    Ok(version)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LeftOver {
    backups_folder: PathBuf,
    backups: Vec<BackupInfo>,
    staged: Vec<StagedContent>,
}

#[tauri::command]
pub async fn left_over(registers: State<'_, Registers>, register: RegisterId) -> Answer<LeftOver> {
    let open: Register = registers.get(register)?;
    Ok(LeftOver {
        backups_folder: open.backups_folder(),
        backups: open.backups().await?,
        staged: open.staged().await?,
    })
}

#[tauri::command]
pub async fn remove_backup(
    registers: State<'_, Registers>,
    register: RegisterId,
    id: String,
) -> Answer<()> {
    Ok(registers.get(register)?.remove_backup(&id).await?)
}

#[tauri::command]
pub async fn remove_staged(
    registers: State<'_, Registers>,
    register: RegisterId,
    project: ProjectId,
) -> Answer<()> {
    Ok(registers.get(register)?.remove_staged(project).await?)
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

#[tauri::command]
pub async fn trash_retention(
    registers: State<'_, Registers>,
    register: RegisterId,
) -> Answer<TrashRetention> {
    Ok(registers.get(register)?.trash_retention().await?)
}

/// For the owner; returns the setting as stored.
#[tauri::command]
pub async fn set_trash_retention(
    registers: State<'_, Registers>,
    register: RegisterId,
    retention: TrashRetention,
) -> Answer<TrashRetention> {
    Ok(registers
        .get(register)?
        .set_trash_retention(retention)
        .await?)
}

#[tauri::command]
pub async fn storage_usage(
    registers: State<'_, Registers>,
    register: RegisterId,
) -> Answer<StorageUsage> {
    Ok(registers.get(register)?.storage_usage().await?)
}

#[tauri::command]
pub async fn preview_erase(
    registers: State<'_, Registers>,
    register: RegisterId,
    project: ProjectId,
) -> Answer<ErasePreview> {
    Ok(registers.get(register)?.preview_erase(project).await?)
}

/// For the owner: erases a project in the trash for good.
#[tauri::command]
pub async fn erase(
    registers: State<'_, Registers>,
    register: RegisterId,
    project: ProjectId,
) -> Answer<ErasePreview> {
    Ok(registers.get(register)?.erase(project).await?)
}

fn reporter(channel: &Channel<Progress>) -> Throttled<impl Fn(Progress) + Send + Sync + '_> {
    Throttled::new(move |progress| {
        let _ = channel.send(progress);
    })
}

fn open(result: Result<(), tauri_plugin_opener::Error>) -> Answer<()> {
    result.map_err(|_| {
        Problem::new(
            "cannot-open",
            "This computer couldn’t open it. Try again, or open it yourself.",
        )
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationSettings {
    enabled: bool,
    /// The system does not let Register show notifications; the window shows them anyway.
    blocked: bool,
}

fn notification_state(app: &AppHandle, registers: &Registers) -> NotificationSettings {
    let state = app.notification().permission_state();
    NotificationSettings {
        enabled: registers.notifications(),
        blocked: matches!(state, Ok(tauri::plugin::PermissionState::Denied)),
    }
}

#[tauri::command]
pub fn notification_settings(
    app: AppHandle,
    registers: State<'_, Registers>,
) -> NotificationSettings {
    notification_state(&app, &registers)
}

/// Turning notifications on asks the system for permission where it wants to be asked.
#[tauri::command]
pub fn set_notifications(
    app: AppHandle,
    registers: State<'_, Registers>,
    enabled: bool,
) -> Answer<NotificationSettings> {
    registers.set_notifications(enabled)?;
    if enabled {
        let _ = app.notification().request_permission();
    }
    Ok(notification_state(&app, &registers))
}
