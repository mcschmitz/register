mod ableton;
mod generic;

use std::fs::File;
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
    /// Stable across releases; stored in local config.
    fn id(&self) -> &'static str;

    fn detects(&self, folder: &Path) -> bool;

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

/// The first specific profile that recognises `folder`, or [`Generic`].
pub fn detect(folder: &Path) -> &'static dyn Profile {
    PROFILES
        .iter()
        .copied()
        .find(|profile| profile.detects(folder))
        .unwrap_or(&Generic)
}

pub fn by_id(id: &str) -> Option<&'static dyn Profile> {
    PROFILES
        .iter()
        .copied()
        .chain([&Generic as &dyn Profile])
        .find(|profile| profile.id() == id)
}

/// Opens files of a version that is on disk in `folder`.
pub fn open_in(folder: &Path) -> impl Fn(&RelPath) -> io::Result<Box<dyn Read>> + '_ {
    move |path| Ok(Box::new(File::open(path.to_native(folder))?) as Box<dyn Read>)
}

/// Something the user should know before publishing. `set` is the Live Set the warning is
/// about; `sample` is the path as stored in that set.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Warning {
    /// The sample exists on this computer but outside the project, so others will not get it.
    /// Live's "Collect All and Save" copies it in. `pack` names the Live Pack it came from,
    /// which others could install instead.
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
    fn detect_falls_back_to_generic_and_ids_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("cut.mov"), "video").unwrap();

        let profile = detect(dir.path());

        assert_eq!(profile.id(), "generic");
        for id in ["generic", "ableton-live"] {
            assert_eq!(by_id(id).unwrap().id(), id);
        }
    }
}
