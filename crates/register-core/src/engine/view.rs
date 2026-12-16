//! What the engine hands to an application. The JSON form follows the field names of the
//! desktop app's `src/engine/types.ts`.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::activity::Activity;
use crate::maintenance;
use crate::model::{Author, FileEntry, MemberId, ProjectId, RegisterId, RelPath, Version};
use crate::profile::{self, Details, LiveVersion, Warning};
use crate::scan::{Diff, Problem, diff};
use crate::store::{Bucket, RemoteLocation};
use crate::timestamp::Timestamp;
use crate::versions::{self, Absent, Backup, Choice};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StorageProvider {
    Google,
    Amazon,
    Azure,
}

impl StorageProvider {
    /// How people know the provider; the desktop app keeps the same names.
    pub fn plain_name(self) -> &'static str {
        match self {
            Self::Google => "Google Cloud",
            Self::Amazon => "Amazon Web Services",
            Self::Azure => "Microsoft Azure",
        }
    }
}

/// Where a register is stored, as shown before joining it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Storage {
    pub provider: StorageProvider,
    /// The bucket, or the account and container on Azure.
    pub name: String,
    /// Set for services other than the provider's own, such as S3-compatible ones.
    pub host: Option<String>,
}

impl Storage {
    pub fn of(location: &RemoteLocation) -> Self {
        let (provider, name, endpoint) = match &location.bucket {
            Bucket::Gcs { bucket } => (StorageProvider::Google, bucket.clone(), None),
            Bucket::S3 {
                bucket, endpoint, ..
            } => (StorageProvider::Amazon, bucket.clone(), endpoint.as_deref()),
            Bucket::Azure {
                account,
                container,
                endpoint,
            } => (
                StorageProvider::Azure,
                format!("{account}/{container}"),
                endpoint.as_deref(),
            ),
        };
        let host = endpoint.map(|endpoint| {
            let rest = endpoint
                .split_once("://")
                .map_or(endpoint, |(_, rest)| rest);
            rest.split('/').next().unwrap_or(rest).to_owned()
        });
        Self {
            provider,
            name,
            host,
        }
    }

    fn service(&self) -> String {
        match &self.host {
            Some(host) => format!("at {host}"),
            None => format!("with {}", self.provider.plain_name()),
        }
    }

    /// Finishes "Its files are kept …", in the words the desktop app uses.
    pub fn describe(&self) -> String {
        format!("{}, in the storage space “{}”", self.service(), self.name)
    }

    /// A short label for where the files are kept, such as "Google Cloud · studio-files".
    pub fn summary(&self) -> String {
        let service = self
            .host
            .as_deref()
            .unwrap_or_else(|| self.provider.plain_name());
        format!("{service} · {}", self.name)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisterInfo {
    pub id: RegisterId,
    pub name: String,
    pub folder: PathBuf,
    pub me: Author,
    pub is_owner: bool,
    pub storage: Storage,
}

/// What an invite code leads to. Holds nothing secret.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InviteDetails {
    pub register: RegisterId,
    pub register_name: String,
    /// The member the owner invited; joining makes this computer act as them.
    pub member: Author,
    pub storage: Storage,
}

/// Someone who shared versions in a register, whom its owner can be on another computer. Their
/// name is self-declared, as every author's is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KnownIdentity {
    /// With the name of their latest version.
    pub member: Author,
    pub versions: usize,
    pub last_shared: Timestamp,
}

impl From<versions::Sharer> for KnownIdentity {
    fn from(sharer: versions::Sharer) -> Self {
        Self {
            member: sharer.author,
            versions: sharer.versions,
            last_shared: sharer.last_shared,
        }
    }
}

/// How an owner sets up storage at a provider: open `url` and run `command` there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageSetup {
    pub provider: StorageProvider,
    pub url: String,
    pub command: String,
}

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
    pub(super) fn new(
        version: &Version,
        previous: &[FileEntry],
        published_at: Option<Timestamp>,
    ) -> Self {
        Self::with_changes(version, &diff(previous, &version.files), published_at)
    }

    pub(super) fn with_changes(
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum FileChangeKind {
    Added,
    Changed,
    Removed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileChange {
    pub path: RelPath,
    pub kind: FileChangeKind,
    pub size_bytes: u64,
}

impl FileChange {
    pub(super) fn list(diff: &Diff) -> Vec<Self> {
        let kinds = [
            (&diff.added, FileChangeKind::Added),
            (&diff.modified, FileChangeKind::Changed),
            (&diff.removed, FileChangeKind::Removed),
        ];
        let mut changes: Vec<Self> = (kinds.into_iter())
            .flat_map(|(entries, kind)| {
                entries.iter().map(move |entry| Self {
                    path: entry.path.clone(),
                    kind,
                    size_bytes: entry.size,
                })
            })
            .collect();
        changes.sort_by(|a, b| a.path.cmp(&b.path));
        changes
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProblemReason {
    NameNotPortable,
    /// Same name as `other_path` on macOS or Windows, by case or accent encoding.
    DiffersOnlyByCase,
    Link,
    Unreadable,
    /// Changed while being read, usually because an app is still saving it.
    StillBeingSaved,
}

/// Something in a folder that blocks sharing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileProblem {
    /// `/`-separated and relative to the project folder; not always a valid project path.
    pub path: String,
    pub reason: ProblemReason,
    pub other_path: Option<String>,
}

impl FileProblem {
    /// Paths that clash are reported in pairs, each with the first of the group.
    pub(super) fn list(problems: &[Problem]) -> Vec<Self> {
        let single = |path: &RelPath, reason| Self {
            path: path.to_string(),
            reason,
            other_path: None,
        };
        let mut list = Vec::new();
        for problem in problems {
            match problem {
                Problem::InvalidName { path, .. } => list.push(Self {
                    path: path.clone(),
                    reason: ProblemReason::NameNotPortable,
                    other_path: None,
                }),
                Problem::NameClash { paths } => {
                    if let Some((first, others)) = paths.split_first() {
                        list.extend(others.iter().map(|other| Self {
                            path: first.to_string(),
                            reason: ProblemReason::DiffersOnlyByCase,
                            other_path: Some(other.to_string()),
                        }));
                    }
                }
                Problem::Link { path } => list.push(single(path, ProblemReason::Link)),
                Problem::Unreadable { path, .. } => {
                    list.push(single(path, ProblemReason::Unreadable));
                }
                Problem::Changed { path } => {
                    list.push(single(path, ProblemReason::StillBeingSaved));
                }
            }
        }
        list
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SharePreview {
    /// The number the new version will get.
    pub next_version: u64,
    pub changes: Vec<FileChange>,
    /// At most this much; content the storage already holds is not uploaded again.
    pub upload_bytes: u64,
    /// Sharing is refused while there are any.
    pub problems: Vec<FileProblem>,
    /// From the project's profile; they do not block sharing.
    pub warnings: Vec<Warning>,
    /// The Live Sets in the folder; empty for other kinds of projects.
    pub live_sets: Vec<LiveSetInfo>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveSetInfo {
    pub path: RelPath,
    /// Absent when the set could not be read. Members with an older Live cannot open it.
    pub saved_with: Option<LiveVersion>,
}

impl LiveSetInfo {
    pub(super) fn list(summary: profile::Summary) -> Vec<Self> {
        match summary.details {
            Details::None => Vec::new(),
            Details::LiveSets(sets) => (sets.into_iter())
                .map(|set| Self {
                    path: set.path,
                    saved_with: set.saved_with,
                })
                .collect(),
        }
    }
}

/// What happens to the files a folder that came back lacks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AbsentFiles {
    /// They are written from the version on this computer again.
    BringBack,
    /// They were removed on purpose and stay removed, as unshared changes.
    KeepRemoved,
}

impl From<AbsentFiles> for Absent {
    fn from(absent: AbsentFiles) -> Self {
        match absent {
            AbsentFiles::BringBack => Self::BringBack,
            AbsentFiles::KeepRemoved => Self::KeepRemoved,
        }
    }
}

/// The answer for the files a folder that came back lacks, and the files the person was shown:
/// the comparison's `only_shared`. When the folder lacks others by the time it is used, nothing
/// changes.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AbsentAnswer {
    pub choice: AbsentFiles,
    pub files: Vec<RelPath>,
}

/// What the person settled in a comparison of a folder, for
/// [`Register::use_folder`](super::Register::use_folder).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settled {
    /// The comparison's `target_version`.
    pub to: u64,
    /// The comparison's `shown`, so that the person's decision applies only to what they saw.
    pub shown: String,
    /// Choices for the files that differ; those without one keep both.
    pub choices: BTreeMap<RelPath, ConflictChoice>,
    pub absent: Option<AbsentAnswer>,
    /// The folder under a new name a project whose folder is missing was compared with.
    pub folder: Option<String>,
}

impl From<AbsentAnswer> for versions::AbsentAnswer {
    fn from(answer: AbsentAnswer) -> Self {
        Self {
            choice: answer.choice.into(),
            shown: answer.files.into_iter().collect(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ConflictChoice {
    /// The newer version's file takes the path and the local file is kept next to it under a
    /// conflict name.
    #[default]
    KeepBoth,
    KeepMine,
    TakeTheirs,
}

impl From<ConflictChoice> for Choice {
    fn from(choice: ConflictChoice) -> Self {
        match choice {
            ConflictChoice::KeepBoth => Self::KeepBoth,
            ConflictChoice::KeepMine => Self::KeepMine,
            ConflictChoice::TakeTheirs => Self::TakeTheirs,
        }
    }
}

impl From<Choice> for ConflictChoice {
    fn from(choice: Choice) -> Self {
        match choice {
            Choice::KeepBoth => Self::KeepBoth,
            Choice::KeepMine => Self::KeepMine,
            Choice::TakeTheirs => Self::TakeTheirs,
        }
    }
}

/// A path that both the local folder and the newer version changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Conflict {
    pub path: RelPath,
    /// The author of the newer version.
    pub theirs: Author,
    /// Absent when the local file was removed.
    pub mine_modified_at: Option<Timestamp>,
    /// Absent when the newer version removed the file.
    pub theirs_size_bytes: Option<u64>,
    pub choice: ConflictChoice,
    /// Where the local file is kept with "keep-both".
    pub copy: Option<RelPath>,
}

/// What getting the latest version, or restoring one, would do to the local folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangePreview {
    /// The version the folder will match afterwards.
    pub target_version: u64,
    pub changes: Vec<FileChange>,
    /// Local files with unshared content that will be replaced or removed; they are moved to
    /// the register's backup folder first.
    pub backed_up: Vec<RelPath>,
    /// Local changes that stay as they are.
    pub kept_local: Vec<RelPath>,
    pub conflicts: Vec<Conflict>,
    /// At most this much; content found on this computer is copied instead.
    pub download_bytes: u64,
    /// Whether a restore publishes a new version; false when the latest already matches.
    pub publishes: bool,
}

/// A folder of a project's name, compared with the shared version before it becomes the
/// project's folder. Nothing in it has changed yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderComparison {
    /// The version compared with; using the folder makes it this version.
    pub target_version: u64,
    /// The folder compared, directly in the register.
    pub folder: String,
    /// The project's own folder, back after it was missing, compared with the version on this
    /// computer. `only_shared` are then the files it lacks, and using it needs an
    /// [`AbsentFiles`] choice when there are any.
    pub folder_returned: bool,
    /// The folder that came back was read in full and found as it was: it is the project's
    /// folder again and nothing needs choosing.
    pub reconnected: bool,
    /// The same content on both sides.
    pub same: Vec<ComparedFile>,
    /// Added to the folder, unless the folder came back and they stay removed.
    pub only_shared: Vec<ComparedFile>,
    /// Stay as they are and become unshared changes.
    pub only_here: Vec<ComparedFile>,
    /// Files both sides have with different content, settled as chosen. `theirs` is the
    /// author of the compared version.
    pub conflicts: Vec<Conflict>,
    /// At most this much; content found in the folder under any name is copied instead.
    pub download_bytes: u64,
    /// False when no file in the folder holds content of the shared version, under any name,
    /// as when it is another project with the same name. A folder that came back counts files
    /// at the version's paths too.
    pub in_common: bool,
    /// The kind of project the shared version is, as `profile::Profile::id` names it.
    pub profile: String,
    /// Identifies the files the comparison read in the folder, for [`Settled::shown`].
    pub shown: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComparedFile {
    pub path: RelPath,
    pub size_bytes: u64,
}

impl ComparedFile {
    pub(super) fn list<'a>(files: impl IntoIterator<Item = &'a FileEntry>) -> Vec<Self> {
        (files.into_iter())
            .map(|file| Self {
                path: file.path.clone(),
                size_bytes: file.size,
            })
            .collect()
    }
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

/// After a download or an update.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Applied {
    /// The version the folder now matches.
    pub version: u64,
    /// Where local files with unshared content went, if any had to make way.
    pub backup: Option<BackupInfo>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Restored {
    /// The new version, or the latest when it already had this content.
    pub version: VersionInfo,
    pub published: bool,
    pub backup: Option<BackupInfo>,
}

/// Files the app moved aside while they held content that is not stored in the register.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupInfo {
    pub id: String,
    pub created_at: Timestamp,
    pub folder: PathBuf,
    /// Relative to `folder`; the first component is the project folder.
    pub files: Vec<PathBuf>,
    pub size_bytes: u64,
}

impl From<Backup> for BackupInfo {
    fn from(backup: Backup) -> Self {
        Self {
            id: backup.id,
            created_at: backup.created_at,
            folder: backup.path,
            files: backup.files,
            size_bytes: backup.size,
        }
    }
}

/// Content an interrupted operation fetched for a project; running it again uses it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StagedContent {
    pub project: ProjectId,
    pub size_bytes: u64,
    pub folder: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Member {
    pub id: MemberId,
    pub name: String,
}

/// How much the register takes in its storage.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageUsage {
    /// Sorted by name.
    pub projects: Vec<ProjectStorage>,
    pub total_bytes: u64,
}

/// Everything a project has stored: all its versions and their files. Erasing it frees this.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectStorage {
    pub id: ProjectId,
    pub name: String,
    pub in_trash: bool,
    pub versions: usize,
    pub size_bytes: u64,
}

impl From<maintenance::Usage> for StorageUsage {
    fn from(usage: maintenance::Usage) -> Self {
        Self {
            projects: (usage.projects.into_iter())
                .map(|project| ProjectStorage {
                    id: project.project,
                    name: project.name,
                    in_trash: project.in_trash,
                    versions: project.versions,
                    size_bytes: project.bytes,
                })
                .collect(),
            total_bytes: usage.total_bytes,
        }
    }
}

/// What erasing a project in the trash removes for good.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ErasePreview {
    pub project: ProjectId,
    pub name: String,
    pub versions: usize,
    pub frees_bytes: u64,
}

impl From<maintenance::Erasure> for ErasePreview {
    fn from(erasure: maintenance::Erasure) -> Self {
        Self {
            project: erasure.project,
            name: erasure.name,
            versions: erasure.versions,
            frees_bytes: erasure.bytes,
        }
    }
}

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

#[cfg(test)]
mod tests {
    use ulid::Ulid;

    use super::*;
    use crate::model::FORMAT_VERSION;

    #[test]
    fn storage_is_named_in_plain_words_for_each_provider() {
        let storage = |provider, host: Option<&str>| Storage {
            provider,
            name: "studio-files".into(),
            host: host.map(Into::into),
        };
        let cases = [
            (
                storage(StorageProvider::Google, None),
                "Google Cloud · studio-files",
                "with Google Cloud, in the storage space “studio-files”",
            ),
            (
                storage(StorageProvider::Amazon, None),
                "Amazon Web Services · studio-files",
                "with Amazon Web Services, in the storage space “studio-files”",
            ),
            (
                storage(StorageProvider::Azure, None),
                "Microsoft Azure · studio-files",
                "with Microsoft Azure, in the storage space “studio-files”",
            ),
            (
                storage(StorageProvider::Amazon, Some("files.example.com")),
                "files.example.com · studio-files",
                "at files.example.com, in the storage space “studio-files”",
            ),
        ];
        for (storage, summary, description) in cases {
            assert_eq!(storage.summary(), summary);
            assert_eq!(storage.describe(), description);
        }
    }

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
