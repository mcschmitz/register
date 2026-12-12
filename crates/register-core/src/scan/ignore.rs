use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use unicode_normalization::UnicodeNormalization;

use crate::model::RelPath;

/// Files the operating system or other apps leave behind, plus Register's own folder.
const BUILT_IN: &[&str] = &[
    ".register",
    // macOS
    ".DS_Store",
    "._*",
    ".Spotlight-V100",
    ".Trashes",
    ".fseventsd",
    ".TemporaryItems",
    ".apdisk",
    "Icon\r",
    // Windows
    "Thumbs.db",
    "ehthumbs.db",
    "desktop.ini",
    "$RECYCLE.BIN",
    "System Volume Information",
    // Temporary and lock files
    "*.tmp",
    "*.temp",
    "~$*",
    "*~",
];

/// Which files a scan skips: the built-in list plus patterns supplied by the caller.
///
/// Patterns are globs matched without regard to case. A pattern without `/` matches a file or
/// folder name at any depth; one with `/` matches the path from the project folder. A trailing
/// `/` restricts the pattern to folders. Everything inside an ignored folder is ignored.
#[derive(Clone, Debug)]
pub struct IgnoreRules {
    names: GlobSet,
    folder_names: GlobSet,
    paths: GlobSet,
    folder_paths: GlobSet,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("ignore pattern {pattern:?} is not valid: {reason}")]
pub struct InvalidPattern {
    pub pattern: String,
    pub reason: String,
}

impl IgnoreRules {
    pub fn new<I, S>(patterns: I) -> Result<Self, InvalidPattern>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut names = GlobSetBuilder::new();
        let mut folder_names = GlobSetBuilder::new();
        let mut paths = GlobSetBuilder::new();
        let mut folder_paths = GlobSetBuilder::new();
        let built_in = BUILT_IN
            .iter()
            .map(|p| (*p).to_owned())
            .chain([format!("{}*", crate::store::DOWNLOAD_TEMP_PREFIX)]);
        let supplied = patterns.into_iter().map(|p| p.as_ref().to_owned());
        for pattern in built_in.chain(supplied) {
            let normalized: String = pattern.nfc().collect();
            let (body, folders_only) = match normalized.strip_suffix('/') {
                Some(body) => (body, true),
                None => (normalized.as_str(), false),
            };
            let (body, anchored) = match body.strip_prefix('/') {
                Some(body) => (body, true),
                None => (body, body.contains('/')),
            };
            let glob = GlobBuilder::new(body)
                .case_insensitive(true)
                .literal_separator(true)
                .backslash_escape(true)
                .build()
                .map_err(|e| InvalidPattern {
                    pattern: pattern.clone(),
                    reason: e.kind().to_string(),
                })?;
            let set = match (anchored, folders_only) {
                (false, false) => &mut names,
                (false, true) => &mut folder_names,
                (true, false) => &mut paths,
                (true, true) => &mut folder_paths,
            };
            set.add(glob);
        }
        let build = |builder: GlobSetBuilder| {
            builder.build().map_err(|e| InvalidPattern {
                pattern: e.glob().unwrap_or_default().to_owned(),
                reason: e.kind().to_string(),
            })
        };
        Ok(Self {
            names: build(names)?,
            folder_names: build(folder_names)?,
            paths: build(paths)?,
            folder_paths: build(folder_paths)?,
        })
    }

    /// Whether a scan leaves out the file `path`, by its name or a folder it is in.
    pub fn leaves_out(&self, path: &RelPath) -> bool {
        let full = path.as_str();
        (full.match_indices('/')).any(|(end, _)| self.is_ignored(&full[..end], true))
            || self.is_ignored(full, false)
    }

    /// `path` is `/`-separated and relative to the project folder; its last component is the
    /// name being tested.
    pub fn is_ignored(&self, path: &str, is_folder: bool) -> bool {
        let path: String = path.nfc().collect();
        let name = path.rsplit('/').next().unwrap_or(&path);
        self.names.is_match(name)
            || self.paths.is_match(&path)
            || (is_folder
                && (self.folder_names.is_match(name) || self.folder_paths.is_match(&path)))
    }
}

impl Default for IgnoreRules {
    fn default() -> Self {
        Self::new(std::iter::empty::<&str>()).expect("built-in ignore patterns are valid")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supplied_patterns_match_names_paths_and_folders() {
        let rules = IgnoreRules::new(["*.asd", "Backup/", "/Samples/Recorded/*.wav"]).unwrap();

        assert!(rules.is_ignored("Samples/Kick.ASD", false));
        assert!(rules.is_ignored("Backup", true));
        assert!(!rules.is_ignored("Backup", false));
        assert!(rules.is_ignored("Samples/Recorded/take.wav", false));
        assert!(!rules.is_ignored("Samples/Recorded/old/take.wav", false));
        assert!(!rules.is_ignored("Other/Samples/Recorded/take.wav", false));
        assert!(!rules.is_ignored("Song.als", false));
    }

    #[test]
    fn invalid_pattern_is_rejected() {
        let error = IgnoreRules::new(["[unclosed"]).unwrap_err();
        assert_eq!(error.pattern, "[unclosed");
    }
}
