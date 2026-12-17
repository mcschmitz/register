use std::path::PathBuf;

use serde::Serialize;

use super::{FileChange, FileProblem};
use crate::engine::activity::Activity;
use crate::model::{Author, FileEntry, ProjectId, Version};
use crate::scan::{Diff, diff};
use crate::timestamp::Timestamp;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProjectStatus {
    NotDownloaded,
    UpToDate,
    LocalChanges,
    UpdateAvailable,
    LocalChangesAndUpdate,
    InTrash,
    /// The project folder, or a folder in it, is a link, so Register leaves it alone; see
    /// [`ProjectSummary::link`].
    FolderUnavailable,
    /// Nothing is at the project folder's name any more: it was renamed, moved or deleted.
    /// [`ProjectSummary::folder`] says where it was. Downloading the project again makes a new
    /// folder.
    FolderMissing,
    /// The folder was missing and a folder is at its name again that differs from what it
    /// held. Nothing uses it until it is compared with the version on this computer
    /// ([`ProjectSummary::local_version`]); there are no local changes until then.
    FolderReturned,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeCounts {
    pub added: usize,
    pub changed: usize,
    pub removed: usize,
}

impl From<&Diff> for ChangeCounts {
    fn from(diff: &Diff) -> Self {
        Self {
            added: diff.added.len(),
            changed: diff.modified.len(),
            removed: diff.removed.len(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionInfo {
    pub number: u64,
    pub author: Author,
    /// The author's clock.
    pub created_at: Timestamp,
    /// When the storage received the version; set where it is known.
    pub published_at: Option<Timestamp>,
    pub message: String,
    pub restored_from: Option<u64>,
    /// This version moved the project to the trash.
    pub deleted: bool,
    /// Compared with the version before it.
    pub changes: ChangeCounts,
    pub size_bytes: u64,
}

impl VersionInfo {
    pub(in crate::engine) fn new(
        version: &Version,
        previous: &[FileEntry],
        published_at: Option<Timestamp>,
    ) -> Self {
        Self::with_changes(version, &diff(previous, &version.files), published_at)
    }

    pub(in crate::engine) fn with_changes(
        version: &Version,
        changes: &Diff,
        published_at: Option<Timestamp>,
    ) -> Self {
        Self {
            number: version.number,
            author: version.author.clone(),
            created_at: version.created_at,
            published_at,
            message: version.message.clone(),
            restored_from: version.restored_from,
            deleted: version.deleted,
            changes: changes.into(),
            size_bytes: version.files.iter().map(|file| file.size).sum(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSummary {
    pub id: ProjectId,
    pub name: String,
    pub status: ProjectStatus,
    pub latest: VersionInfo,
    /// The version the local folder is based on; absent when not downloaded.
    pub local_version: Option<u64>,
    /// Present when the folder has changes that are not shared.
    pub local_changes: Option<ChangeCounts>,
    /// Present for projects in the trash.
    pub trashed_at: Option<Timestamp>,
    /// When every member's app erases the project for good: present for projects in the trash,
    /// unless the register kept them until erased by hand when they were moved there.
    pub erased_on: Option<Timestamp>,
    /// The project folder, when the project is on this computer; for
    /// [`ProjectStatus::FolderMissing`], where it was.
    pub folder: Option<PathBuf>,
    /// For [`ProjectStatus::FolderUnavailable`]: the link, relative to the register folder.
    pub link: Option<String>,
    /// For [`ProjectStatus::NotDownloaded`]: a folder of the project's name is in the register
    /// with files in it, to compare with the shared version before it becomes the project's
    /// folder.
    pub existing_folder: bool,
    /// Other members with unshared changes in the project.
    pub activity: Vec<Activity>,
}

/// A project whose latest version this app cannot read; the other projects are unaffected.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnreadableProject {
    pub id: ProjectId,
    pub latest: u64,
    pub reason: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectList {
    /// Including those in the trash, sorted by name.
    pub projects: Vec<ProjectSummary>,
    pub unreadable: Vec<UnreadableProject>,
    /// Folders being shared for the first time, in the order they were chosen. Nobody else
    /// sees them until their version 1 exists.
    pub adding: Vec<AddingProject>,
}

/// A folder being shared for the first time on this computer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddingProject {
    /// The project's id once it is shared.
    pub id: ProjectId,
    pub name: String,
    pub folder: PathBuf,
    /// The note for version 1.
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnreadableVersion {
    pub number: u64,
    pub published_at: Timestamp,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectDetail {
    #[serde(flatten)]
    pub summary: ProjectSummary,
    /// Newest first.
    pub versions: Vec<VersionInfo>,
    pub unreadable_versions: Vec<UnreadableVersion>,
    /// Changes in the local folder that are not shared, compared with `local_version`.
    pub local_file_changes: Vec<FileChange>,
    /// Files in the local folder that block sharing.
    pub problems: Vec<FileProblem>,
}

/// A folder inside the register that is not a project yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewFolder {
    pub name: String,
    pub file_count: u64,
    pub size_bytes: u64,
    /// A project whose folder is missing and whose files, by name, are all in this folder:
    /// probably that folder, renamed or moved. Adding it would share the files a second time.
    pub missing_project: Option<String>,
    /// That project, which can use this folder instead.
    pub missing_project_id: Option<ProjectId>,
}

/// Content an interrupted operation fetched for a project; running it again uses it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StagedContent {
    pub project: ProjectId,
    pub size_bytes: u64,
    pub folder: PathBuf,
}

#[cfg(test)]
mod tests {
    use ulid::Ulid;

    use super::*;
    use crate::model::{FORMAT_VERSION, MemberId};

    #[test]
    fn window_receives_times_as_text_with_the_precision_they_have() {
        let version = Version {
            format: FORMAT_VERSION,
            project: ProjectId(Ulid::new()),
            number: 2,
            name: "Song".into(),
            author: Author {
                id: MemberId(Ulid::new()),
                name: "Kim".into(),
            },
            created_at: Timestamp::from_unix(1_796_843_100, 0).unwrap(),
            message: String::new(),
            restored_from: None,
            deleted: false,
            trash_retention: None,
            erased: false,
            files: Vec::new(),
        };
        let published = Timestamp::from_unix(1_796_843_160, 120_000_000);

        let info = VersionInfo::with_changes(&version, &Diff::default(), published);

        let sent = serde_json::to_value(&info).unwrap();
        assert_eq!(sent["createdAt"], "2026-12-09T19:05:00Z");
        assert_eq!(sent["publishedAt"], "2026-12-09T19:06:00.120Z");
    }
}
