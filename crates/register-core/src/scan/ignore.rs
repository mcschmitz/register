use std::collections::HashSet;
use std::sync::Arc;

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
///
/// Supplied patterns never hide a tracked path, or a folder on the way to one: a file that is
/// part of a version stays visible when a profile that ignores it applies later.
#[derive(Clone, Debug)]
pub struct IgnoreRules {
    built_in: Patterns,
    supplied: Patterns,
    /// NFC paths and the folders they are in, lowercased as the update plan compares paths, so
    /// that a name differing only by case is listed too and reported as clashing.
    tracked: Arc<HashSet<String>>,
}

#[derive(Clone, Debug)]
struct Patterns {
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
        let built_in = BUILT_IN
            .iter()
            .map(|p| (*p).to_owned())
            .chain([format!("{}*", crate::store::DOWNLOAD_TEMP_PREFIX)]);
        Ok(Self {
            built_in: Patterns::new(built_in)?,
            supplied: Patterns::new(patterns.into_iter().map(|p| p.as_ref().to_owned()))?,
            tracked: Arc::default(),
        })
    }

    /// These rules, with `paths` tracked too.
    pub fn keeping<'a>(&self, paths: impl IntoIterator<Item = &'a RelPath>) -> Self {
        let mut tracked = (*self.tracked).clone();
        for path in paths {
            let full = path.as_str().to_lowercase();
            tracked.extend(
                full.match_indices('/')
                    .map(|(end, _)| full[..end].to_owned()),
            );
            tracked.insert(full);
        }
        Self {
            tracked: Arc::new(tracked),
            ..self.clone()
        }
    }

    /// `path` is `/`-separated and relative to the project folder; its last component is the
    /// name being tested.
    pub fn is_ignored(&self, path: &str, is_folder: bool) -> bool {
        let path: String = path.nfc().collect();
        self.built_in.matches(&path, is_folder)
            || (self.supplied.matches(&path, is_folder)
                && !self.tracked.contains(&path.to_lowercase()))
    }
}

impl Patterns {
    fn new(patterns: impl Iterator<Item = String>) -> Result<Self, InvalidPattern> {
        let mut names = GlobSetBuilder::new();
        let mut folder_names = GlobSetBuilder::new();
        let mut paths = GlobSetBuilder::new();
        let mut folder_paths = GlobSetBuilder::new();
        for pattern in patterns {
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

    fn matches(&self, path: &str, is_folder: bool) -> bool {
        let name = path.rsplit('/').next().unwrap_or(path);
        self.names.is_match(name)
            || self.paths.is_match(path)
            || (is_folder && (self.folder_names.is_match(name) || self.folder_paths.is_match(path)))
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
    fn tracked_paths_override_supplied_patterns_but_not_built_in_ones() {
        let tracked = ["Backup/take.wav.asd", ".DS_Store"].map(|path| RelPath::new(path).unwrap());
        let rules = IgnoreRules::new(["*.asd", "Backup/"])
            .unwrap()
            .keeping(&tracked);

        assert!(!rules.is_ignored("backup/Take.wav.ASD", false));
        assert!(!rules.is_ignored("Backup", true));
        assert!(!rules.is_ignored("Backup/take.wav.asd", false));
        assert!(rules.is_ignored("Backup/kick.wav.asd", false));
        assert!(rules.is_ignored("other.asd", false));
        assert!(rules.is_ignored(".DS_Store", false));
    }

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
