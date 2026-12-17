use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::VersionInfo;
use crate::model::{Author, FileEntry, RelPath};
use crate::profile::{self, Details, LiveVersion, Warning};
use crate::scan::{Diff, Problem};
use crate::timestamp::Timestamp;
use crate::versions::{self, Absent, Backup, Choice};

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
    pub(in crate::engine) fn list(diff: &Diff) -> Vec<Self> {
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
    pub(in crate::engine) fn list(problems: &[Problem]) -> Vec<Self> {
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
    pub(in crate::engine) fn list(summary: profile::Summary) -> Vec<Self> {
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
/// [`Register::use_folder`](crate::engine::Register::use_folder).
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
    pub(in crate::engine) fn list<'a>(files: impl IntoIterator<Item = &'a FileEntry>) -> Vec<Self> {
        (files.into_iter())
            .map(|file| Self {
                path: file.path.clone(),
                size_bytes: file.size,
            })
            .collect()
    }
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
