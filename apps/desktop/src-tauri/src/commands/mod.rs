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
