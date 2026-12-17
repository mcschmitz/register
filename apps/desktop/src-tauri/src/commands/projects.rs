use std::collections::BTreeMap;

use register_core::engine::{
    AddingProject, Applied, BackupInfo, ChangePreview, ConflictChoice, ErasePreview,
    FolderComparison, NewFolder, Progress, ProjectDetail, ProjectId, ProjectList, ProjectSummary,
    RegisterId, RelPath, Restored, Settled, SharePreview, VersionInfo,
};
use tauri::State;
use tauri::ipc::Channel;

use super::{Answer, reporter};
use crate::registers::Registers;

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
