use register_core::engine::{RegisterId, StorageUsage, TrashRetention};
use serde::Serialize;
use tauri::{AppHandle, State};
use tauri_plugin_notification::NotificationExt;

use super::Answer;
use crate::registers::Registers;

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
