mod ableton;
mod generic;

use std::io::{self, Read};
use std::path::Path;

use serde::Serialize;

use crate::model::{FileEntry, RelPath};
use crate::scan::IgnoreRules;

pub use ableton::{Ableton, LiveVersion};
pub use generic::Generic;

/// Opens a file of the version being summarised, wherever its content is: the project folder or
/// downloaded blobs.
pub type Opener<'a> = &'a dyn Fn(&RelPath) -> io::Result<Box<dyn Read>>;

/// Knowledge about one kind of project. Every method is safe on folders and files that come
/// from someone else's machine; problems become warnings, never errors.
pub trait Profile: Send + Sync {
    /// Stable across releases, for the app to tell profiles apart.
    fn id(&self) -> &'static str;

    fn detects(&self, folder: &Path) -> bool;

    /// Whether a folder holding `files` would be recognised, judging by their paths alone.
    fn detects_files(&self, files: &[FileEntry]) -> bool;

    /// In the syntax of [`IgnoreRules`], in addition to the built-in patterns.
    fn ignore_patterns(&self) -> &'static [&'static str];

    /// Runs before publishing; `files` is the scan of `folder`. Warnings do not block
    /// publishing.
    fn check(&self, folder: &Path, files: &[FileEntry]) -> Vec<Warning>;

    fn summarize(&self, files: &[FileEntry], open: Opener<'_>) -> Summary;

    fn ignore_rules(&self) -> IgnoreRules {
        IgnoreRules::new(self.ignore_patterns()).expect("profile ignore patterns are valid")
    }
}

const PROFILES: &[&dyn Profile] = &[&Ableton];

/// The first specific profile that recognises `folder`, or [`Generic`]. Nothing stores the
/// choice: it is made again from the folder on every scan, so every member's app agrees on it.
pub fn detect(folder: &Path) -> &'static dyn Profile {
    if crate::scan::refuse_link(folder).is_err() {
        return &Generic;
    }
    PROFILES
        .iter()
        .copied()
        .find(|profile| profile.detects(folder))
        .unwrap_or(&Generic)
}

/// The profile `folder` gets once it also holds `files`, as when a version is written into it.
pub fn detect_with(folder: &Path, files: &[FileEntry]) -> &'static dyn Profile {
    if crate::scan::refuse_link(folder).is_err() {
        return &Generic;
    }
    PROFILES
        .iter()
        .copied()
        .find(|profile| profile.detects(folder) || profile.detects_files(files))
        .unwrap_or(&Generic)
}

/// Opens files of a version that is on disk in `folder`.
pub fn open_in(folder: &Path) -> impl Fn(&RelPath) -> io::Result<Box<dyn Read>> + '_ {
    move |path| Ok(Box::new(crate::scan::open_inside(folder, path)?) as Box<dyn Read>)
}

/// Something the user should know before publishing. `set` is the Live Set the warning is
/// about; `sample` is the path as stored in that set.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Warning {
    /// The sample is outside the project, so others will not get it from Register. With
    /// `pack`, it belongs to that Live Pack, which others can install. Without, it is a file only
    /// on this computer, which Live's "Collect All and Save" copies into the project.
    SampleOutsideProject {
        set: RelPath,
        sample: String,
        pack: Option<String>,
    },
    /// Others will not get the sample: it is not among the project's files and was not found
    /// elsewhere on this computer either.
    SampleMissing { set: RelPath, sample: String },
    /// The set could not be read, so its samples were not checked.
    SetUnreadable { set: RelPath, reason: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Summary {
    pub files: usize,
    pub bytes: u64,
    pub details: Details,
}

impl Summary {
    fn new(files: &[FileEntry], details: Details) -> Self {
        Self {
            files: files.len(),
            bytes: files.iter().map(|f| f.size).sum(),
            details,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "items", rename_all = "snake_case")]
pub enum Details {
    None,
    LiveSets(Vec<LiveSet>),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LiveSet {
    pub path: RelPath,
    /// `None` when the set could not be read. Members whose Live is older cannot open it.
    pub saved_with: Option<LiveVersion>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_prefers_a_specific_profile_and_falls_back_to_generic() {
        let video = tempfile::tempdir().unwrap();
        std::fs::write(video.path().join("cut.mov"), "video").unwrap();
        let live = tempfile::tempdir().unwrap();
        std::fs::write(live.path().join("Song.als"), "").unwrap();

        assert_eq!(detect(video.path()).id(), "generic");
        assert_eq!(detect(live.path()).id(), "ableton-live");
    }
}
