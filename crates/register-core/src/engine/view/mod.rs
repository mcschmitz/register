//! What the engine hands to an application. The JSON form follows the field names of the
//! desktop app's types in `src/engine/`.

mod changes;
mod projects;
mod register;

use std::collections::HashSet;

use crate::model::FileEntry;

pub use changes::{
    AbsentAnswer, AbsentFiles, Applied, BackupInfo, ChangePreview, ComparedFile, Conflict,
    ConflictChoice, FileChange, FileChangeKind, FileProblem, FolderComparison, LiveSetInfo,
    ProblemReason, Restored, Settled, SharePreview,
};
pub use projects::{
    AddingProject, ChangeCounts, NewFolder, ProjectDetail, ProjectList, ProjectStatus,
    ProjectSummary, StagedContent, UnreadableProject, UnreadableVersion, VersionInfo,
};
pub use register::{
    ErasePreview, InviteDetails, KnownIdentity, Member, ProjectStorage, RegisterInfo,
    RegisterStorage, Storage, StorageProvider, StorageSetup, StorageUsage,
};

/// Bytes and files of distinct content among `entries`.
pub(super) fn totals<'a>(entries: impl IntoIterator<Item = &'a FileEntry>) -> (u64, u64) {
    let mut seen = HashSet::new();
    entries
        .into_iter()
        .filter(|entry| seen.insert(entry.hash))
        .fold((0, 0), |(bytes, files), entry| {
            (bytes + entry.size, files + 1)
        })
}
