use std::collections::{BTreeMap, BTreeSet, HashSet};

use jiff::civil::Date;

use crate::model::{FileEntry, RelPath};
use crate::scan::{Diff, Problem, Resolution, classify};

/// How to settle a path that both the folder and the newer version changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Choice {
    /// The newer version's file takes the path and the local file is kept next to it under a
    /// conflict name. When only one side still has a file, that file is kept.
    #[default]
    KeepBoth,
    KeepMine,
    TakeTheirs,
}

/// Choices for conflicting paths; a conflict without one is settled with [`Choice::KeepBoth`].
pub type Choices = BTreeMap<RelPath, Choice>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    pub path: RelPath,
    /// `None` when the file was removed from the folder.
    pub mine: Option<FileEntry>,
    /// `None` when the newer version removed it.
    pub theirs: Option<FileEntry>,
    pub choice: Choice,
    /// Where the local file is kept with [`Choice::KeepBoth`].
    pub copy: Option<RelPath>,
}

/// What an update changes in the project folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdatePlan {
    /// The checked-out version; `None` for a download.
    pub from: Option<u64>,
    pub to: u64,
    /// `added` and `modified` are written from the version, `removed` are local files taken
    /// away. Local files renamed to keep both are only in `conflicts`.
    pub changes: Diff,
    pub conflicts: Vec<Conflict>,
}

/// The disk operations of one update, download or restore.
#[derive(Debug, Default)]
pub(in crate::versions) struct Plan {
    /// Local files renamed so that the version's file can take their path.
    pub copies: Vec<(RelPath, RelPath)>,
    /// Local files moved out of the way because they are removed or replaced.
    pub displaced: Vec<RelPath>,
    pub writes: Vec<FileEntry>,
    pub changes: Diff,
    pub conflicts: Vec<Conflict>,
    /// The folder's files afterwards, except those the scan could not read.
    result: BTreeSet<RelPath>,
}

impl Plan {
    /// Leaves out writing `paths`, files only the version has, keeping every other decision
    /// as planned with them.
    pub(in crate::versions) fn leave_out(&mut self, paths: &BTreeSet<RelPath>) {
        self.writes.retain(|write| !paths.contains(&write.path));
        (self.changes.added).retain(|added| !paths.contains(&added.path));
    }

    fn keep(&mut self, mine: Option<&FileEntry>) {
        if let Some(mine) = mine {
            self.result.insert(mine.path.clone());
        }
    }

    fn take(&mut self, mine: Option<&FileEntry>, theirs: Option<&FileEntry>) {
        if let Some(mine) = mine {
            self.displaced.push(mine.path.clone());
        }
        match (mine, theirs) {
            (_, Some(theirs)) => self.write(theirs, mine.is_some()),
            (Some(mine), None) => self.changes.removed.push(mine.clone()),
            (None, None) => {}
        }
    }

    fn write(&mut self, theirs: &FileEntry, replaces: bool) {
        self.writes.push(theirs.clone());
        self.result.insert(theirs.path.clone());
        let changes = match replaces {
            true => &mut self.changes.modified,
            false => &mut self.changes.added,
        };
        changes.push(theirs.clone());
    }
}

/// Names the local file of a conflict `name (conflict, <member>, <date>).ext`.
pub(in crate::versions) struct ConflictNames<'a> {
    pub member: &'a str,
    pub date: Date,
    /// Whether anything is on disk at a path, including files a scan does not list.
    pub exists: &'a dyn Fn(&RelPath) -> bool,
}

const MAX_NAME_BYTES: usize = 255;
const MAX_MEMBER_CHARS: usize = 40;
const MAX_COPIES: u32 = 999;

impl ConflictNames<'_> {
    fn free(&self, path: &RelPath, taken: &HashSet<String>) -> Option<RelPath> {
        (1..=MAX_COPIES)
            .filter_map(|n| self.name(path, n))
            .find(|copy| !taken.contains(&lower(copy)) && !(self.exists)(copy))
    }

    fn name(&self, path: &RelPath, n: u32) -> Option<RelPath> {
        let (folder, file) = match path.as_str().rsplit_once('/') {
            Some((folder, file)) => (Some(folder), file),
            None => (None, path.as_str()),
        };
        let (stem, extension) = match file.rfind('.') {
            Some(dot) if dot > 0 => file.split_at(dot),
            _ => (file, ""),
        };
        let member: String = (self.member.chars())
            .filter(|c| !c.is_control())
            .map(|c| match c {
                '/' | '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*' => '_',
                c => c,
            })
            .take(MAX_MEMBER_CHARS)
            .collect();
        let mut tag = String::from(" (conflict, ");
        if !member.trim().is_empty() {
            tag += &format!("{}, ", member.trim());
        }
        tag += &self.date.strftime("%Y-%m-%d").to_string();
        if n > 1 {
            tag += &format!(", {n}");
        }
        tag.push(')');
        let mut stem = stem.to_owned();
        while stem.len() + tag.len() + extension.len() > MAX_NAME_BYTES && stem.pop().is_some() {}
        let name = format!("{stem}{tag}{extension}");
        RelPath::new(&match folder {
            Some(folder) => format!("{folder}/{name}"),
            None => name,
        })
        .ok()
    }
}

/// Decides, per path, how the folder gets from `local` to `target` given the version it was
/// based on. Fails with the problems that stop it: unreadable paths the target changes, and
/// names that could not be files side by side.
pub(in crate::versions) fn plan(
    base: &[FileEntry],
    local: &[FileEntry],
    problems: Vec<Problem>,
    target: &[FileEntry],
    choices: &Choices,
    names: &ConflictNames<'_>,
) -> Result<Plan, Vec<Problem>> {
    let (base, local, target) = (by_path(base), by_path(local), by_path(target));
    let unread = unread(&problems);
    let mut blocking = BTreeSet::new();
    let paths: BTreeSet<&RelPath> = (base.keys().chain(local.keys()).chain(target.keys()))
        .copied()
        .collect();
    let mut taken: HashSet<String> = paths.iter().map(|path| lower(path)).collect();
    let mut plan = Plan::default();
    let mut unnamed = Vec::new();
    for path in paths {
        let (mine, theirs) = (local.get(path).copied(), target.get(path).copied());
        let base_hash = base.get(path).map(|entry| entry.hash);
        let theirs_hash = theirs.map(|entry| entry.hash);
        let key = lower(path);
        let overlapping: Vec<usize> = (unread.iter())
            .filter(|(_, unread)| within(&key, unread) || within(unread, &key))
            .map(|(problem, _)| *problem)
            .collect();
        if !overlapping.is_empty() {
            if base_hash != theirs_hash {
                blocking.extend(overlapping);
            }
            continue;
        }
        match classify(base_hash, mine.map(|entry| entry.hash), theirs_hash) {
            Resolution::NothingToDo | Resolution::KeepLocal => plan.keep(mine),
            Resolution::TakeRemote => plan.take(mine, theirs),
            Resolution::Conflict => {
                let choice = choices.get(path).copied().unwrap_or_default();
                let mut copy = None;
                match (choice, mine, theirs) {
                    (Choice::TakeTheirs, ..) | (Choice::KeepBoth, None, _) => {
                        plan.take(mine, theirs);
                    }
                    (Choice::KeepMine, ..) | (Choice::KeepBoth, _, None) => plan.keep(mine),
                    (Choice::KeepBoth, Some(_), Some(theirs)) => match names.free(path, &taken) {
                        Some(name) => {
                            taken.insert(lower(&name));
                            plan.copies.push((path.clone(), name.clone()));
                            plan.result.insert(name.clone());
                            plan.write(theirs, true);
                            copy = Some(name);
                        }
                        None => unnamed.push(path.clone()),
                    },
                }
                plan.conflicts.push(Conflict {
                    path: path.clone(),
                    mine: mine.cloned(),
                    theirs: theirs.cloned(),
                    choice,
                    copy,
                });
            }
        }
    }
    let mut blocked: Vec<Problem> = (problems.into_iter().enumerate())
        .filter(|(index, _)| blocking.contains(index))
        .map(|(_, problem)| problem)
        .collect();
    blocked.extend(clashes(&plan.result));
    blocked.extend(
        unnamed
            .into_iter()
            .map(|path| Problem::NameClash { paths: vec![path] }),
    );
    if blocked.is_empty() {
        Ok(plan)
    } else {
        Err(blocked)
    }
}

/// Lowercased paths a scan reported but could not list, with the index of their problem.
fn unread(problems: &[Problem]) -> Vec<(usize, String)> {
    let mut unread = Vec::new();
    for (index, problem) in problems.iter().enumerate() {
        match problem {
            Problem::Link { path }
            | Problem::Unreadable { path, .. }
            | Problem::Changed { path } => {
                unread.push((index, lower(path)));
            }
            Problem::NameClash { paths } => {
                unread.extend(paths.iter().map(|path| (index, lower(path))));
            }
            // Such a name cannot be part of any version.
            Problem::InvalidName { .. } => {}
        }
    }
    unread
}

/// Groups of paths that cannot be files side by side on macOS or Windows: they differ only
/// by case, or one is a file where another needs a folder.
fn clashes(paths: &BTreeSet<RelPath>) -> Vec<Problem> {
    #[derive(Default)]
    struct Name<'a> {
        spellings: BTreeSet<&'a str>,
        file: Option<&'a str>,
        inside: Option<&'a str>,
    }
    let mut names: BTreeMap<String, Name> = BTreeMap::new();
    for path in paths {
        let full = path.as_str();
        for (end, _) in full.match_indices('/') {
            let name = names.entry(full[..end].to_lowercase()).or_default();
            name.spellings.insert(&full[..end]);
            name.inside.get_or_insert(full);
        }
        let name = names.entry(full.to_lowercase()).or_default();
        name.spellings.insert(full);
        name.file = Some(full);
    }
    let mut reported: Vec<&str> = Vec::new();
    let mut problems = Vec::new();
    for (key, name) in &names {
        if reported.iter().any(|folder| within(key, folder)) {
            continue;
        }
        let paths: Vec<&str> = match (name.spellings.len(), name.file, name.inside) {
            (2.., ..) => name.spellings.iter().copied().collect(),
            (_, Some(file), Some(inside)) => vec![file, inside],
            _ => continue,
        };
        reported.push(key);
        problems.push(Problem::NameClash {
            paths: paths
                .into_iter()
                .filter_map(|p| RelPath::new(p).ok())
                .collect(),
        });
    }
    problems
}

fn within(path: &str, file_or_folder: &str) -> bool {
    path.strip_prefix(file_or_folder)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

fn lower(path: &RelPath) -> String {
    path.as_str().to_lowercase()
}

fn by_path(entries: &[FileEntry]) -> BTreeMap<&RelPath, &FileEntry> {
    entries.iter().map(|entry| (&entry.path, entry)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conflict_copy_carries_the_date_it_is_given_as_year_month_day() {
        let names = ConflictNames {
            member: "Bo",
            date: jiff::civil::date(2026, 1, 9),
            exists: &|_| false,
        };
        let path = RelPath::new("Song/Song.als").unwrap();

        let first = names.name(&path, 1).unwrap();
        let second = names.name(&path, 2).unwrap();

        assert_eq!(first.as_str(), "Song/Song (conflict, Bo, 2026-01-09).als");
        assert_eq!(
            second.as_str(),
            "Song/Song (conflict, Bo, 2026-01-09, 2).als"
        );
    }
}
