mod cache;
mod compare;
mod ignore;
mod links;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use rayon::prelude::*;

use crate::model::{ContentHash, FileEntry, InvalidPath, RelPath};
use cache::{HashError, Stamp, hash_file};

pub use cache::ScanCache;
pub(crate) use cache::backdate;
pub use compare::{Diff, Resolution, classify, diff, three_way};
pub use ignore::{IgnoreRules, InvalidPattern};
#[cfg(test)]
pub(crate) use links::link_folder;
pub(crate) use links::{LinkOnTheWay, open_inside, refuse_link, refuse_links};
use links::{open_below, refuse_links_below};

#[derive(Debug)]
pub struct Scan {
    /// Sorted by path, no duplicates.
    pub files: Vec<FileEntry>,
    pub problems: Vec<Problem>,
    /// Pass to the next scan of the same folder.
    pub cache: ScanCache,
}

/// Something in the folder that could not become part of the manifest. Files with a problem
/// are left out of [`Scan::files`] unless the variant says otherwise.
#[derive(Debug, PartialEq, Eq)]
pub enum Problem {
    /// The name cannot be used on every system. `path` is `/`-separated and relative to the
    /// project folder. A folder with such a name is reported once and not looked into.
    InvalidName {
        path: String,
        reason: InvalidPath,
    },
    /// These paths would be the same file on macOS or Windows, because they differ only by
    /// case or by how accented letters are encoded. The files stay in [`Scan::files`] except
    /// for exact duplicates, of which one is kept.
    NameClash {
        paths: Vec<RelPath>,
    },
    /// A symbolic link or junction, also where an ignore rule matches its name. It is not
    /// followed.
    Link {
        path: RelPath,
    },
    Unreadable {
        path: RelPath,
        error: String,
    },
    /// The file changed while it was being read, typically because an app is still saving it.
    Changed {
        path: RelPath,
    },
}

/// Fails only when `root` itself cannot be read; everything below it is reported in
/// [`Scan::problems`].
pub fn scan(root: &Path, rules: &IgnoreRules, cache: &ScanCache) -> io::Result<Scan> {
    scan_watched(
        root,
        rules,
        cache,
        &Watch {
            on_file: &|_| {},
            stop: &AtomicBool::new(false),
        },
    )
}

/// Follows a [`scan_watched`] that reads every file of a large folder.
pub struct Watch<'a> {
    /// Called with each file's size once it is read or found in the cache.
    pub on_file: &'a (dyn Fn(u64) + Sync),
    /// Once set, the scan stops reading and fails with [`io::ErrorKind::Interrupted`].
    pub stop: &'a AtomicBool,
}

/// Like [`scan`], reporting each file and stopping when asked.
pub fn scan_watched(
    root: &Path,
    rules: &IgnoreRules,
    cache: &ScanCache,
    watch: &Watch<'_>,
) -> io::Result<Scan> {
    let started = SystemTime::now();
    let mut walk = Walk {
        rules,
        files: Vec::new(),
        names: Vec::new(),
        problems: Vec::new(),
    };
    walk.folder(root, None)?;

    let hashed: Vec<_> = walk
        .files
        .into_par_iter()
        .map(|(path, native)| {
            if watch.stop.load(Ordering::Relaxed) {
                return (path, Err(HashError::Changed));
            }
            let result = hash_with_cache(root, &path, &native, cache);
            (watch.on_file)(result.as_ref().map_or(0, |(stamp, _)| stamp.size));
            (path, result)
        })
        .collect();
    if watch.stop.load(Ordering::Relaxed) {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "the scan was stopped",
        ));
    }

    let mut files = Vec::with_capacity(hashed.len());
    let mut new_cache = ScanCache::default();
    let mut problems = walk.problems;
    for (path, result) in hashed {
        match result {
            Ok((stamp, hash)) => {
                new_cache.insert(path.clone(), stamp, hash, started);
                files.push(FileEntry {
                    path,
                    size: stamp.size,
                    hash,
                });
            }
            Err(HashError::Changed) => problems.push(Problem::Changed { path }),
            Err(HashError::Io(e)) => problems.push(Problem::Unreadable {
                path,
                error: e.to_string(),
            }),
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    files.dedup_by(|a, b| a.path == b.path);
    problems.extend(name_clashes(&walk.names));

    Ok(Scan {
        files,
        problems,
        cache: new_cache,
    })
}

/// A folder's files as far as they can be told without reading any of them.
#[derive(Debug, PartialEq, Eq)]
pub enum Glance {
    /// Every file is in the cache with its current size and modification time. Sorted by path.
    Known(Vec<FileEntry>),
    /// Only a [`scan`] can tell: a file is new or its size or time changed, or the folder has
    /// something a scan reports as a problem. `last_modified` is the latest modification time of
    /// the files that are not in the cache.
    Unknown { last_modified: Option<SystemTime> },
}

/// Like [`scan`], but reads only folder listings and file metadata, so it is cheap even while
/// an app is writing large files.
pub fn glance(root: &Path, rules: &IgnoreRules, cache: &ScanCache) -> io::Result<Glance> {
    let mut walk = Walk {
        rules,
        files: Vec::new(),
        names: Vec::new(),
        problems: Vec::new(),
    };
    walk.folder(root, None)?;
    let mut known = walk.problems.is_empty() && name_clashes(&walk.names).is_empty();
    let mut last_modified = None;
    let mut files = Vec::with_capacity(walk.files.len());
    for (path, native) in walk.files {
        let relative = native.strip_prefix(root).unwrap_or(&native);
        let stamp = (refuse_links_below(root, relative).ok())
            .and_then(|()| fs::symlink_metadata(&native).ok())
            .filter(fs::Metadata::is_file)
            .map(|metadata| Stamp::of(&metadata));
        match stamp.and_then(|stamp| Some((stamp, cache.get(&path, stamp)?))) {
            Some((stamp, hash)) => files.push(FileEntry {
                path,
                size: stamp.size,
                hash,
            }),
            None => {
                known = false;
                last_modified = last_modified.max(stamp.and_then(|stamp| stamp.modified));
            }
        }
    }
    if !known {
        return Ok(Glance::Unknown { last_modified });
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(Glance::Known(files))
}

struct Walk<'a> {
    rules: &'a IgnoreRules,
    files: Vec<(RelPath, PathBuf)>,
    /// Every non-folder entry that has a valid name, for detecting clashes.
    names: Vec<RelPath>,
    problems: Vec<Problem>,
}

impl Walk<'_> {
    fn folder(&mut self, native: &Path, path: Option<&RelPath>) -> io::Result<()> {
        let mut entries = fs::read_dir(native)?.collect::<io::Result<Vec<_>>>()?;
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            self.entry(&entry, path);
        }
        Ok(())
    }

    fn entry(&mut self, entry: &fs::DirEntry, parent: Option<&RelPath>) {
        let join = |name: &str| match parent {
            Some(parent) => format!("{parent}/{name}"),
            None => name.to_owned(),
        };
        let file_name = entry.file_name();
        let display = join(&file_name.to_string_lossy());
        let file_type = entry.file_type();
        let is_link = file_type.as_ref().is_ok_and(fs::FileType::is_symlink);
        let is_folder = file_type.as_ref().is_ok_and(|t| t.is_dir());
        if !is_link && self.rules.is_ignored(&display, is_folder) {
            return;
        }

        let path = match file_name.to_str() {
            Some(name) => RelPath::new(&join(name)),
            None => Err(InvalidPath::Component {
                component: file_name.to_string_lossy().into_owned(),
                reason: "contains characters that are not valid text",
            }),
        };
        let path = match path {
            Ok(path) => path,
            Err(reason) => {
                self.problems.push(Problem::InvalidName {
                    path: display,
                    reason,
                });
                return;
            }
        };

        if is_folder {
            if let Err(e) = self.folder(&entry.path(), Some(&path)) {
                self.problems.push(Problem::Unreadable {
                    path,
                    error: e.to_string(),
                });
            }
            return;
        }
        self.names.push(path.clone());
        let problem = match file_type {
            Ok(t) if t.is_file() => {
                self.files.push((path, entry.path()));
                return;
            }
            Ok(t) if t.is_symlink() => Problem::Link { path },
            Ok(_) => Problem::Unreadable {
                path,
                error: "not a regular file".to_owned(),
            },
            Err(e) => Problem::Unreadable {
                path,
                error: e.to_string(),
            },
        };
        self.problems.push(problem);
    }
}

fn hash_with_cache(
    root: &Path,
    path: &RelPath,
    native: &Path,
    cache: &ScanCache,
) -> Result<(Stamp, ContentHash), HashError> {
    let relative = native.strip_prefix(root).map_err(io::Error::other)?;
    refuse_links_below(root, relative)?;
    let metadata = fs::symlink_metadata(native)?;
    if !metadata.is_file() {
        return Err(HashError::Changed);
    }
    let stamp = Stamp::of(&metadata);
    let hash = match cache.get(path, stamp) {
        Some(hash) => hash,
        None => hash_file(open_below(root, relative)?, stamp)?,
    };
    Ok((stamp, hash))
}

/// Groups paths, and the folders they are in, that only differ by case. Exact duplicates come
/// from names that differ only by Unicode normalization, which `RelPath` has already folded.
fn name_clashes(names: &[RelPath]) -> Vec<Problem> {
    let mut spellings: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
    let mut seen = BTreeSet::new();
    let mut duplicates = BTreeMap::<&RelPath, usize>::new();
    for name in names {
        if !seen.insert(name) {
            *duplicates.entry(name).or_insert(1) += 1;
        }
        let full = name.as_str();
        let folder_ends = full.match_indices('/').map(|(i, _)| i);
        for end in folder_ends.chain([full.len()]) {
            let prefix = &full[..end];
            spellings
                .entry(prefix.to_lowercase())
                .or_default()
                .insert(prefix);
        }
    }

    let clashing: Vec<_> = spellings
        .iter()
        .filter(|(_, spellings)| spellings.len() > 1)
        .collect();
    let inside_clashing_folder = |key: &str| {
        clashing.iter().any(|(folder, _)| {
            key.strip_prefix(folder.as_str())
                .is_some_and(|rest| rest.starts_with('/'))
        })
    };
    let case = clashing
        .iter()
        .filter(|(key, _)| !inside_clashing_folder(key))
        .map(|(_, spellings)| Problem::NameClash {
            paths: spellings
                .iter()
                .filter_map(|s| RelPath::new(s).ok())
                .collect(),
        });
    let exact = duplicates
        .into_iter()
        .map(|(path, count)| Problem::NameClash {
            paths: vec![path.clone(); count],
        });
    case.chain(exact).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn write(root: &Path, path: &str, content: &str) -> PathBuf {
        let native = root.join(path);
        fs::create_dir_all(native.parent().unwrap()).unwrap();
        fs::write(&native, content).unwrap();
        native
    }

    fn write_old(root: &Path, path: &str, content: &str) -> PathBuf {
        let native = write(root, path, content);
        set_modified(&native, SystemTime::now() - Duration::from_secs(3600));
        native
    }

    fn set_modified(native: &Path, time: SystemTime) {
        fs::File::options()
            .write(true)
            .open(native)
            .unwrap()
            .set_modified(time)
            .unwrap();
    }

    fn scan_dir(root: &Path) -> Scan {
        scan(root, &IgnoreRules::default(), &ScanCache::default()).unwrap()
    }

    fn file_paths(scan: &Scan) -> Vec<&str> {
        scan.files.iter().map(|f| f.path.as_str()).collect()
    }

    fn rel(path: &str) -> RelPath {
        RelPath::new(path).unwrap()
    }

    #[test]
    fn scan_lists_nested_files_sorted_with_size_and_hash() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "Song.als", "song");
        write(dir.path(), "Samples/Recorded/take 1.wav", "take");
        write(dir.path(), "Samples/kick.wav", "");

        let scan = scan_dir(dir.path());

        let entry = |path: &str, content: &str| FileEntry {
            path: rel(path),
            size: content.len() as u64,
            hash: ContentHash::of(content.as_bytes()),
        };
        assert_eq!(
            scan.files,
            [
                entry("Samples/Recorded/take 1.wav", "take"),
                entry("Samples/kick.wav", ""),
                entry("Song.als", "song"),
            ]
        );
        assert_eq!(scan.problems, []);
    }

    #[test]
    fn junk_files_register_folder_and_supplied_rules_are_ignored() {
        let dir = tempfile::tempdir().unwrap();
        for junk in [
            ".DS_Store",
            "._Song.als",
            "Samples/Thumbs.db",
            "desktop.ini",
            "~$notes.docx",
            "render.tmp",
            ".register/projects/x.json",
            "Samples/.register-download-01JEMQ5Z1V8Q",
            "Backup/Song [2026-12-01].als",
        ] {
            write(dir.path(), junk, "junk");
        }
        write(dir.path(), "Song.als", "song");
        let rules = IgnoreRules::new(["Backup/"]).unwrap();

        let scan = scan(dir.path(), &rules, &ScanCache::default()).unwrap();

        assert_eq!(file_paths(&scan), ["Song.als"]);
        assert_eq!(scan.problems, []);
    }

    #[test]
    fn unchanged_file_is_not_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let native = write_old(dir.path(), "Song.als", "first");
        let first = scan_dir(dir.path());
        let stored = serde_json::to_string(&first.cache).unwrap();

        let modified = fs::metadata(&native).unwrap().modified().unwrap();
        fs::write(&native, "other").unwrap();
        set_modified(&native, modified);
        let cache: ScanCache = serde_json::from_str(&stored).unwrap();
        let second = scan(dir.path(), &IgnoreRules::default(), &cache).unwrap();

        assert_eq!(second.files[0].hash, ContentHash::of(b"first"));
    }

    #[test]
    fn recently_modified_file_is_not_cached() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "Song.als", "saving");

        let scan = scan_dir(dir.path());

        assert_eq!(file_paths(&scan), ["Song.als"]);
        assert!(!scan.cache.contains(&rel("Song.als")));
    }

    #[test]
    fn decomposed_names_are_listed_composed_and_still_read() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "Sa\u{308}tze/U\u{308}ber.wav", "audio");

        let scan = scan_dir(dir.path());

        assert_eq!(file_paths(&scan), ["S\u{e4}tze/\u{dc}ber.wav"]);
        assert_eq!(scan.files[0].hash, ContentHash::of(b"audio"));
    }

    #[test]
    fn paths_that_differ_only_by_case_or_encoding_clash() {
        let names = [
            rel("Samples/a.wav"),
            rel("samples/b.wav"),
            rel("SAMPLES/c.wav"),
            rel("Kick.wav"),
            rel("kick.wav"),
            rel("\u{fc}ber.wav"),
            rel("u\u{308}ber.wav"),
            rel("Song.als"),
        ];

        let problems = name_clashes(&names);

        assert_eq!(
            problems,
            [
                Problem::NameClash {
                    paths: vec![rel("Kick.wav"), rel("kick.wav")]
                },
                Problem::NameClash {
                    paths: vec![rel("SAMPLES"), rel("Samples"), rel("samples")]
                },
                Problem::NameClash {
                    paths: vec![rel("\u{fc}ber.wav"); 2]
                },
            ]
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn names_that_are_not_portable_are_reported() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "what?.wav", "a");
        write(dir.path(), "Mix: final/take.wav", "a");
        write(dir.path(), "Song.als", "song");

        let scan = scan_dir(dir.path());

        assert_eq!(file_paths(&scan), ["Song.als"]);
        let reported: Vec<_> = scan
            .problems
            .iter()
            .map(|p| match p {
                Problem::InvalidName { path, .. } => path.as_str(),
                other => panic!("unexpected {other:?}"),
            })
            .collect();
        assert_eq!(reported, ["Mix: final", "what?.wav"]);
    }

    #[test]
    fn links_are_reported_even_when_ignored_and_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        write(outside.path(), "secret.wav", "outside");
        link_folder(outside.path(), &dir.path().join("Linked"));
        link_folder(outside.path(), &dir.path().join("Backup"));
        let rules = IgnoreRules::new(["Backup"]).unwrap();

        let scan = scan(dir.path(), &rules, &ScanCache::default()).unwrap();

        assert_eq!(scan.files, []);
        assert_eq!(
            scan.problems,
            [
                Problem::Link {
                    path: rel("Backup")
                },
                Problem::Link {
                    path: rel("Linked")
                }
            ]
        );
    }

    #[test]
    fn unreadable_file_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let native = write(dir.path(), "Song.als", "song");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&native, fs::Permissions::from_mode(0o000)).unwrap();
            if fs::File::open(&native).is_ok() {
                eprintln!("skipped: permissions are not enforced for this user");
                return;
            }
        }
        #[cfg(windows)]
        let _locked = {
            use std::os::windows::fs::OpenOptionsExt;
            fs::File::options()
                .read(true)
                .share_mode(0)
                .open(&native)
                .unwrap()
        };

        let scan = scan_dir(dir.path());

        assert_eq!(scan.files, []);
        assert!(matches!(
            &scan.problems[..],
            [Problem::Unreadable { path, .. }] if path.as_str() == "Song.als"
        ));
    }
}
