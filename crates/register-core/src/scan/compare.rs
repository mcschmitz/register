use std::collections::BTreeMap;

use crate::model::{ContentHash, FileEntry, RelPath};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Diff {
    /// Entries from the new manifest.
    pub added: Vec<FileEntry>,
    /// Entries from the new manifest.
    pub modified: Vec<FileEntry>,
    /// Entries from the old manifest.
    pub removed: Vec<FileEntry>,
}

impl Diff {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.modified.is_empty() && self.removed.is_empty()
    }
}

pub fn diff(old: &[FileEntry], new: &[FileEntry]) -> Diff {
    let old = by_path(old);
    let new = by_path(new);
    let mut diff = Diff::default();
    for (path, entry) in &new {
        match old.get(path) {
            None => diff.added.push((*entry).clone()),
            Some(before) if before.hash != entry.hash => diff.modified.push((*entry).clone()),
            Some(_) => {}
        }
    }
    diff.removed = old
        .iter()
        .filter(|(path, _)| !new.contains_key(*path))
        .map(|(_, entry)| (*entry).clone())
        .collect();
    diff
}

/// What Update does with one path, given the checked-out version (base), the folder (local)
/// and the latest version (remote).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolution {
    /// Local and remote already agree.
    NothingToDo,
    /// Only the remote side changed: write its file, or remove the local one if remote has none.
    TakeRemote,
    /// Only the local side changed: it stays an unpublished change.
    KeepLocal,
    /// Both sides changed the path differently.
    Conflict,
}

pub fn classify(
    base: Option<ContentHash>,
    local: Option<ContentHash>,
    remote: Option<ContentHash>,
) -> Resolution {
    if local == remote {
        Resolution::NothingToDo
    } else if local == base {
        Resolution::TakeRemote
    } else if remote == base {
        Resolution::KeepLocal
    } else {
        Resolution::Conflict
    }
}

/// Classifies every path in the three manifests, leaving out paths with nothing to do.
pub fn three_way(
    base: &[FileEntry],
    local: &[FileEntry],
    remote: &[FileEntry],
) -> BTreeMap<RelPath, Resolution> {
    let base = by_path(base);
    let local = by_path(local);
    let remote = by_path(remote);
    let hash = |side: &BTreeMap<&RelPath, &FileEntry>, path| side.get(path).map(|e| e.hash);
    base.keys()
        .chain(local.keys())
        .chain(remote.keys())
        .filter_map(|&path| {
            let resolution = classify(hash(&base, path), hash(&local, path), hash(&remote, path));
            (resolution != Resolution::NothingToDo).then(|| (path.clone(), resolution))
        })
        .collect()
}

fn by_path(entries: &[FileEntry]) -> BTreeMap<&RelPath, &FileEntry> {
    entries.iter().map(|entry| (&entry.path, entry)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, content: &str) -> FileEntry {
        FileEntry {
            path: RelPath::new(path).unwrap(),
            size: content.len() as u64,
            hash: ContentHash::of(content.as_bytes()),
        }
    }

    fn paths(entries: &[FileEntry]) -> Vec<&str> {
        entries.iter().map(|e| e.path.as_str()).collect()
    }

    #[test]
    fn diff_lists_added_modified_and_removed_files() {
        let old = [
            entry("bass.wav", "1"),
            entry("kick.wav", "1"),
            entry("Song.als", "1"),
        ];
        let new = [
            entry("kick.wav", "1"),
            entry("Song.als", "2"),
            entry("vox.wav", "1"),
        ];

        let diff = diff(&old, &new);

        assert_eq!(paths(&diff.added), ["vox.wav"]);
        assert_eq!(paths(&diff.modified), ["Song.als"]);
        assert_eq!(paths(&diff.removed), ["bass.wav"]);
    }

    #[test]
    fn three_way_follows_the_update_table() {
        // Each path is one row: (name, base, local, remote, expected); "" means absent.
        use Resolution::*;
        let rows = [
            ("unchanged", "a", "a", "a", NothingToDo),
            ("same-edit-both", "a", "b", "b", NothingToDo),
            ("same-add-both", "", "a", "a", NothingToDo),
            ("removed-both", "a", "", "", NothingToDo),
            ("remote-edit", "a", "a", "b", TakeRemote),
            ("remote-add", "", "", "a", TakeRemote),
            ("remote-remove", "a", "a", "", TakeRemote),
            ("local-edit", "a", "b", "a", KeepLocal),
            ("local-add", "", "a", "", KeepLocal),
            ("local-remove", "a", "", "a", KeepLocal),
            ("both-edit", "a", "b", "c", Conflict),
            ("both-add", "", "a", "b", Conflict),
            ("local-edit-remote-remove", "a", "b", "", Conflict),
            ("local-remove-remote-edit", "a", "", "b", Conflict),
        ];
        let side = |column: usize| -> Vec<FileEntry> {
            rows.iter()
                .filter_map(|row| {
                    let content = [row.1, row.2, row.3][column];
                    (!content.is_empty()).then(|| entry(row.0, content))
                })
                .collect()
        };

        let plan = three_way(&side(0), &side(1), &side(2));

        for (name, .., expected) in rows {
            let actual = plan.get(&RelPath::new(name).unwrap()).copied();
            let expected = (expected != NothingToDo).then_some(expected);
            assert_eq!(actual, expected, "{name}");
        }
    }
}
