use std::path::PathBuf;

use register_core::engine::{BackupInfo, ProjectId, Register, RegisterId, StagedContent};
use serde::Serialize;
use tauri::State;

use super::Answer;
use crate::registers::Registers;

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
