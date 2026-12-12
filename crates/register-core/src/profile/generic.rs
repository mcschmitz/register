use std::path::Path;

use super::{Details, Opener, Profile, Summary, Warning};
use crate::model::FileEntry;

/// For folders no other profile recognises: ignores nothing beyond the built-in rules and
/// checks nothing.
#[derive(Clone, Copy, Debug, Default)]
pub struct Generic;

impl Profile for Generic {
    fn id(&self) -> &'static str {
        "generic"
    }

    fn detects(&self, _folder: &Path) -> bool {
        true
    }

    fn detects_files(&self, _files: &[FileEntry]) -> bool {
        true
    }

    fn ignore_patterns(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, _folder: &Path, _files: &[FileEntry]) -> Vec<Warning> {
        Vec::new()
    }

    fn summarize(&self, files: &[FileEntry], _open: Opener<'_>) -> Summary {
        Summary::new(files, Details::None)
    }
}
