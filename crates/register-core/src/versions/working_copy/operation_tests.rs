use std::collections::BTreeMap;
use std::panic::AssertUnwindSafe;
use std::path::Path;

use futures::FutureExt;
use proptest::prelude::*;
use ulid::Ulid;

use crate::model::{ContentHash, TrashRetention};
use crate::scan::Diff;
use crate::scan::IgnoreRules;
use crate::store::keys;
use crate::timestamp::Timestamp;
use crate::versions::applying::{AT_STEP, CRASH_AFTER};
use crate::versions::tests::{
    add_song, check_out_song, entry, member, no_progress, publish, rel, write,
};
use crate::versions::*;

/// Every file below `dir` with its content, by `/`-separated path.
fn contents(dir: &Path) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let relative = path.strip_prefix(dir).unwrap();
            let parts: Vec<_> = relative.iter().map(|c| c.to_str().unwrap()).collect();
            let content = std::fs::read_to_string(&path).unwrap_or_default();
            found.insert(parts.join("/"), content);
        }
    }
    found
}

pub(super) fn project_files(register: &Register) -> BTreeMap<String, String> {
    contents(&register.root().join("Song"))
}

pub(super) fn backed_up(register: &Register) -> Vec<String> {
    let backups = register.root().join(".register/backups");
    let mut found: Vec<_> = contents(&backups).into_values().collect();
    found.sort();
    found
}

pub(super) fn expect(files: &[(&str, &str)]) -> BTreeMap<String, String> {
    (files.iter())
        .map(|(path, content)| ((*path).to_owned(), (*content).to_owned()))
        .collect()
}

/// Publishes exactly these files as version `number` of the Song project, as another
/// member's app would.
pub(super) async fn publish_files(
    register: &Register,
    project: ProjectId,
    number: u64,
    files: &[(&str, &str)],
) -> Version {
    let dir = tempfile::tempdir().unwrap();
    let mut entries: Vec<_> = (files.iter())
        .map(|(path, content)| entry(path, content))
        .collect();
    for (_, content) in files {
        let hash = ContentHash::of(content.as_bytes());
        std::fs::write(dir.path().join(hash.to_string()), content).unwrap();
    }
    let blobs = entries
        .iter()
        .map(|e| (dir.path().join(e.hash.to_string()), e.hash));
    (register.store)
        .upload_blobs(project, blobs, 4, &no_progress)
        .await
        .unwrap();
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    let version = register.new_version(project, number, "Song".into(), "", entries);
    assert!(register.create_version(&version).await.unwrap());
    version
}

/// A member's copy of `version` whose folder holds `files`.
async fn check_out(register: &Register, version: &Version, files: &[(&str, &str)]) -> WorkingCopy {
    std::fs::create_dir_all(register.root().join("Song")).unwrap();
    for (path, content) in files {
        write(register, &format!("Song/{path}"), content);
    }
    let mut copy = register.working_copy(version.project).await.unwrap();
    copy.set_checked_out("Song", version.clone()).await.unwrap();
    copy
}

fn borrowed(files: &[(String, String)]) -> Vec<(&str, &str)> {
    files
        .iter()
        .map(|(p, c)| (p.as_str(), c.as_str()))
        .collect()
}

pub(super) fn today() -> String {
    Timestamp::now()
        .local_date()
        .strftime("%Y-%m-%d")
        .to_string()
}

#[tokio::test]
async fn update_follows_the_three_way_table_with_each_resolution() {
    let same = |content| [content; 3];
    // (name, base, local, remote, after [keep both, keep mine, take theirs]); "" means absent
    // and "c+b" means c at the path and b in the conflict copy.
    let rows = [
        ("unchanged", "a", "a", "a", same("a")),
        ("same-edit-both", "a", "b", "b", same("b")),
        ("same-add-both", "", "a", "a", same("a")),
        ("removed-both", "a", "", "", same("")),
        ("remote-edit", "a", "a", "b", same("b")),
        ("remote-add", "", "", "a", same("a")),
        ("remote-remove", "a", "a", "", same("")),
        ("local-edit", "a", "b", "a", same("b")),
        ("local-add", "", "a", "", same("a")),
        ("local-remove", "a", "", "a", same("")),
        ("both-edit", "a", "b", "c", ["c+b", "b", "c"]),
        ("both-add", "", "a", "b", ["b+a", "a", "b"]),
        ("local-edit-remote-remove", "a", "b", "", ["b", "b", ""]),
        ("local-remove-remote-edit", "a", "", "b", ["b", "", "b"]),
    ];
    let date = today();
    let taken = format!("both-add (conflict, Bo, {date}).wav");
    let content = |row: &str, letter: &str| format!("{row} {letter}");
    let side = |column: usize| -> Vec<(String, String)> {
        (rows.iter())
            .filter_map(|row| {
                let letter = [row.1, row.2, row.3][column];
                (!letter.is_empty()).then(|| (format!("{}.wav", row.0), content(row.0, letter)))
            })
            .collect()
    };
    let (base, mut local, remote) = (side(0), side(1), side(2));
    local.push((taken.clone(), "taken".into()));

    for (column, choice) in [Choice::KeepBoth, Choice::KeepMine, Choice::TakeTheirs]
        .into_iter()
        .enumerate()
    {
        let store = RemoteStore::in_memory();
        let (_alex_dir, alex) = member("Alex", &store);
        let (_bo_dir, bo) = member("Bo", &store);
        let project = ProjectId(Ulid::new());
        let v1 = publish_files(&alex, project, 1, &borrowed(&base)).await;
        let v2 = publish_files(&alex, project, 2, &borrowed(&remote)).await;
        let mut copy = check_out(&bo, &v1, &borrowed(&local)).await;
        let choices: Choices = (rows.iter())
            .map(|row| (RelPath::new(&format!("{}.wav", row.0)).unwrap(), choice))
            .collect();
        let rules = IgnoreRules::default();

        let preview = copy.preview_update(&choices, &rules).await.unwrap();
        let applied = copy
            .update(2, &choices, &rules, &no_progress)
            .await
            .unwrap();

        assert_eq!(applied.plan, preview);
        assert_eq!((preview.from, preview.to), (Some(1), 2));
        assert_eq!(preview.conflicts.len(), 4, "{choice:?}");
        assert_eq!(copy.checked_out(), Some(&v2));
        let mut expected = BTreeMap::from([(taken.clone(), "taken".to_owned())]);
        for (row, _, _, _, after) in &rows {
            let (at_path, in_copy) = after[column].split_once('+').unwrap_or((after[column], ""));
            if !at_path.is_empty() {
                expected.insert(format!("{row}.wav"), content(row, at_path));
            }
            if !in_copy.is_empty() {
                let suffix = if *row == "both-add" { ", 2" } else { "" };
                let copy = format!("{row} (conflict, Bo, {date}{suffix}).wav");
                expected.insert(copy, content(row, in_copy));
            }
        }
        let expected_backup: &[&str] = match choice {
            Choice::TakeTheirs => &["both-add a", "both-edit b", "local-edit-remote-remove b"],
            _ => &[],
        };
        assert_eq!(project_files(&bo), expected, "{choice:?}");
        assert_eq!(backed_up(&bo), expected_backup, "{choice:?}");
        assert_eq!(applied.backup.is_some(), !expected_backup.is_empty());
    }
}

#[tokio::test]
async fn interrupted_update_converges_when_run_again() {
    let base = [
        ("Song.als", "set 1"),
        ("kick.wav", "kick 1"),
        ("old.wav", "old"),
        ("Samples/snare.wav", "snare"),
    ];
    let remote = [
        ("Song.als", "set 2"),
        ("kick.wav", "kick 2"),
        ("Old.wav", "old"),
        ("new.wav", "new"),
    ];
    let local = [
        ("Song.als", "set 1 by Bo"),
        ("kick.wav", "kick 1"),
        ("old.wav", "old"),
        ("Samples/snare.wav", "snare"),
        ("notes.txt", "notes"),
    ];
    let copy_name = format!("Song (conflict, Bo, {}).als", today());
    let expected = expect(&[
        ("Old.wav", "old"),
        ("Song.als", "set 2"),
        (&copy_name, "set 1 by Bo"),
        ("kick.wav", "kick 2"),
        ("new.wav", "new"),
        ("notes.txt", "notes"),
    ]);
    let rules = IgnoreRules::default();

    let mut crash_after = 0;
    loop {
        let store = RemoteStore::in_memory();
        let (_alex_dir, alex) = member("Alex", &store);
        let (_bo_dir, bo) = member("Bo", &store);
        let project = ProjectId(Ulid::new());
        let v1 = publish_files(&alex, project, 1, &base).await;
        let v2 = publish_files(&alex, project, 2, &remote).await;
        let mut copy = check_out(&bo, &v1, &local).await;

        CRASH_AFTER.set(Some(crash_after));
        let first = AssertUnwindSafe(copy.update(2, &Choices::new(), &rules, &no_progress))
            .catch_unwind()
            .await;
        CRASH_AFTER.set(None);
        if let Ok(done) = first {
            done.unwrap();
            assert_eq!(project_files(&bo), expected);
            break;
        }
        let all: Vec<_> = (project_files(&bo).into_values())
            .chain(backed_up(&bo))
            .collect();
        assert!(
            all.contains(&"set 1 by Bo".to_owned()),
            "after step {crash_after}"
        );
        drop(copy);
        let mut copy = bo.working_copy(project).await.unwrap();
        copy.update(2, &Choices::new(), &rules, &no_progress)
            .await
            .unwrap();
        assert_eq!(project_files(&bo), expected, "after step {crash_after}");
        assert_eq!(copy.checked_out(), Some(&v2));
        crash_after += 1;
    }
    assert!(crash_after >= 10, "only {crash_after} steps");
}

/// Paths that clash by case or as file and folder, so that updates rename, swap and block.
const UNIVERSE: [&str; 6] = ["a.wav", "A.wav", "s", "s/a.wav", "S/b.wav", "t/u.wav"];

/// Drops paths that could not be files side by side with an earlier one on macOS or Windows.
fn valid_tree(
    contents: Vec<Option<usize>>,
    pool: &[&'static str],
) -> Vec<(&'static str, &'static str)> {
    let prefixes = |path: &'static str| {
        let folders = path
            .match_indices('/')
            .map(move |(end, _)| (&path[..end], false));
        folders.chain([(path, true)])
    };
    let clash = |a: &'static str, b: &'static str| {
        prefixes(a).any(|(a, a_is_file)| {
            prefixes(b).any(|(b, b_is_file)| {
                a.eq_ignore_ascii_case(b) && (a != b || a_is_file != b_is_file)
            })
        })
    };
    let mut kept: Vec<(&str, &str)> = Vec::new();
    for (path, content) in UNIVERSE.into_iter().zip(contents) {
        if let Some(content) = content
            && !kept.iter().any(|(other, _)| clash(path, other))
        {
            kept.push((path, pool[content]));
        }
    }
    kept
}

const STORED: [&str; 3] = ["one", "two", "three"];
const LOCAL: [&str; 5] = ["one", "two", "three", "mine 1", "mine 2"];

async fn content_after_update(
    base: &[(&str, &str)],
    local: &[(&str, &str)],
    remote: &[(&str, &str)],
    choices: Choices,
    crash_after: Option<usize>,
) -> (Vec<String>, Vec<String>) {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let project = ProjectId(Ulid::new());
    let v1 = publish_files(&alex, project, 1, base).await;
    publish_files(&alex, project, 2, remote).await;
    let mut copy = check_out(&bo, &v1, local).await;
    let mut only_local = Vec::new();
    for (_, content) in local {
        let blob = keys::blob(project, &ContentHash::of(content.as_bytes()));
        if !store.exists(&blob).await.unwrap() {
            only_local.push((*content).to_owned());
        }
    }
    let rules = IgnoreRules::default();

    CRASH_AFTER.set(crash_after);
    let first = AssertUnwindSafe(copy.update(2, &choices, &rules, &no_progress))
        .catch_unwind()
        .await;
    CRASH_AFTER.set(None);
    if first.is_err() {
        drop(copy);
        let mut copy = bo.working_copy(project).await.unwrap();
        let _ = copy.update(2, &Choices::new(), &rules, &no_progress).await;
    }
    let after = project_files(&bo)
        .into_values()
        .chain(backed_up(&bo))
        .collect();
    (only_local, after)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 96, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn update_never_loses_content_that_exists_only_locally(
        base in prop::collection::vec(prop::option::of(0..3usize), UNIVERSE.len()),
        local in prop::collection::vec(prop::option::of(0..5usize), UNIVERSE.len()),
        remote in prop::collection::vec(prop::option::of(0..3usize), UNIVERSE.len()),
        choices in prop::collection::vec(0..3usize, UNIVERSE.len()),
        crash_after in prop::option::weighted(0.75, 0..12usize),
    ) {
        let choices: Choices = UNIVERSE
            .iter()
            .zip(choices)
            .map(|(path, choice)| {
                let choice = [Choice::KeepBoth, Choice::KeepMine, Choice::TakeTheirs][choice];
                (RelPath::new(path).unwrap(), choice)
            })
            .collect();
        let (base, local, remote) = (
            valid_tree(base, &STORED),
            valid_tree(local, &LOCAL),
            valid_tree(remote, &STORED),
        );
        let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
        let (only_local, after) = runtime.block_on(
            content_after_update(&base, &local, &remote, choices, crash_after),
        );
        for content in only_local {
            prop_assert!(after.contains(&content), "{content:?} lost: {after:?}");
        }
    }
}

#[tokio::test]
async fn download_fills_a_missing_or_partly_downloaded_folder_only() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let (_carol_dir, carol) = member("Carol", &store);
    let v1 = add_song(&alex).await;
    let rules = IgnoreRules::default();
    write(&bo, "Song/Song.als", "set 1");
    write(&carol, "Song/notes.txt", "Carol's own song");

    let mut bos_copy = bo.working_copy(v1.project).await.unwrap();
    let applied = bos_copy.download(&rules, &no_progress).await.unwrap();
    let mut carols_copy = carol.working_copy(v1.project).await.unwrap();
    let refused = carols_copy.download(&rules, &no_progress).await;

    assert_eq!(applied.version, v1);
    assert_eq!(applied.plan.from, None);
    assert_eq!(
        applied.plan.changes,
        Diff {
            added: vec![entry("Samples/kick.wav", "kick 1")],
            ..Diff::default()
        }
    );
    let state = bos_copy.status(&rules).await.unwrap().state;
    assert_eq!(state, ProjectState::UpToDate);
    assert_eq!(project_files(&bo), project_files(&alex));
    assert!(matches!(refused, Err(VersionsError::FolderInUse(_))));
    assert_eq!(
        project_files(&carol),
        expect(&[("notes.txt", "Carol's own song")])
    );
}

#[tokio::test]
async fn files_a_download_placed_are_not_read_by_the_next_scan() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let v1 = add_song(&alex).await;
    let mut copy = bo.working_copy(v1.project).await.unwrap();
    copy.download(&IgnoreRules::default(), &no_progress)
        .await
        .unwrap();

    // Same size and time: only reading the file could tell.
    let native = bo.root().join("Song/Song.als");
    let modified = std::fs::metadata(&native).unwrap().modified().unwrap();
    std::fs::write(&native, "set X").unwrap();
    let file = std::fs::File::options().write(true).open(&native).unwrap();
    file.set_modified(modified).unwrap();
    drop(file);

    let scan = copy.scan(&IgnoreRules::default()).await.unwrap();
    assert_eq!(scan.files, v1.files);
}

#[tokio::test]
async fn restore_publishes_an_old_version_as_previewed_and_keeps_unpublished_content() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let rules = IgnoreRules::default();
    let v1 = add_song(&alex).await;
    write(&alex, "Song/Song.als", "set 2");
    publish(&alex, v1.project, "second").await;
    write(&alex, "Song/Song.als", "set 3 draft");
    write(&alex, "Song/vox.wav", "vox draft");
    let mut copy = alex.working_copy(v1.project).await.unwrap();

    let preview = copy.preview_restore(1, &rules).await.unwrap();
    let restored = copy.restore(1, "back", &rules, &no_progress).await.unwrap();
    let preview_again = copy.preview_restore(1, &rules).await.unwrap();
    let again = copy.restore(1, "back", &rules, &no_progress).await.unwrap();

    assert!(preview.publishes);
    assert_eq!(restored.plan, preview.plan);
    assert_eq!((preview.plan.from, preview.plan.to), (Some(2), 1));
    assert_eq!(
        preview.plan.changes,
        Diff {
            modified: vec![entry("Song.als", "set 1")],
            removed: vec![entry("vox.wav", "vox draft")],
            ..Diff::default()
        }
    );
    assert!(!preview_again.publishes && preview_again.plan.changes.is_empty());
    let RestoreOutcome::Published(v3) = restored.outcome else {
        panic!("{:?}", restored.outcome);
    };
    assert_eq!((v3.number, v3.restored_from), (3, Some(1)));
    assert_eq!(v3.files, v1.files);
    assert_eq!(
        project_files(&alex),
        expect(&[("Samples/kick.wav", "kick 1"), ("Song.als", "set 1")])
    );
    assert_eq!(backed_up(&alex), ["set 3 draft", "vox draft"]);
    assert_eq!(again.outcome, RestoreOutcome::AlreadyLatest);
    assert_eq!(copy.checked_out(), Some(&v3));
    assert_eq!(alex.latest(v1.project).await.unwrap(), Some(3));
}

#[tokio::test]
async fn restore_whose_record_would_be_too_large_changes_nothing_in_the_folder() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let v1 = add_song(&alex).await;
    write(&alex, "Song/Song.als", "set 2");
    publish(&alex, v1.project, "second").await;
    let v1_size = serde_json::to_vec(&v1).unwrap().len() as u64;
    let tight = Register::new(
        alex.root(),
        store.clone().with_max_json_size(v1_size),
        alex.author().clone(),
    );
    write(&alex, "Song/Song.als", "set 3 draft");
    let mut copy = tight.working_copy(v1.project).await.unwrap();

    let error = (copy.restore(1, "back", &IgnoreRules::default(), &no_progress))
        .await
        .unwrap_err();

    assert!(
        matches!(error, VersionsError::TooManyFiles { .. }),
        "{error:?}"
    );
    assert_eq!(
        project_files(&alex),
        expect(&[("Samples/kick.wav", "kick 1"), ("Song.als", "set 3 draft")])
    );
    assert!(backed_up(&alex).is_empty());
    assert_eq!(copy.checked_out().map(|v| v.number), Some(2));
}

#[tokio::test]
async fn older_version_is_restored_on_top_of_a_damaged_latest_version() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let rules = IgnoreRules::default();
    let v1 = add_song(&alex).await;
    let damaged = keys::version(v1.project, 2);
    store.create_json(&damaged, &"not a version").await.unwrap();
    let mut alexs_copy = alex.working_copy(v1.project).await.unwrap();
    let mut bos_copy = bo.working_copy(v1.project).await.unwrap();

    let update = alexs_copy.preview_update(&Choices::new(), &rules).await;
    let restored = bos_copy.restore(1, "", &rules, &no_progress).await.unwrap();
    let updated = alexs_copy
        .update(3, &Choices::new(), &rules, &no_progress)
        .await
        .unwrap();

    assert!(matches!(
        update,
        Err(VersionsError::DamagedVersion { number: 2, .. })
    ));
    let RestoreOutcome::Published(v3) = restored.outcome else {
        panic!("{:?}", restored.outcome);
    };
    assert_eq!((v3.number, v3.restored_from), (3, Some(1)));
    assert_eq!(project_files(&bo), project_files(&alex));
    assert_eq!(updated.version, v3);
    assert!(updated.plan.changes.is_empty());
}

#[tokio::test]
async fn old_version_opens_as_a_copy_outside_the_project() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let v1 = add_song(&alex).await;
    write(&alex, "Song/Song.als", "set 2");
    publish(&alex, v1.project, "second").await;
    let elsewhere = tempfile::tempdir().unwrap();
    let dest = elsewhere.path().join("Song v1");

    let copy = alex.working_copy(v1.project).await.unwrap();
    let opened = copy.open_copy(1, &dest, &no_progress).await.unwrap();

    assert_eq!(opened, v1);
    assert_eq!(
        contents(&dest),
        expect(&[("Samples/kick.wav", "kick 1"), ("Song.als", "set 1")])
    );
    assert_eq!(project_files(&alex)["Song.als"], "set 2");
}

#[tokio::test]
async fn update_refuses_an_older_version_and_leaves_the_checked_out_one_alone() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let rules = IgnoreRules::default();
    let v1 = add_song(&alex).await;
    write(&alex, "Song/Song.als", "set 2");
    publish(&alex, v1.project, "second").await;
    write(&alex, "Song/Song.als", "set 3 draft");
    let mut copy = alex.working_copy(v1.project).await.unwrap();
    let v2 = copy.checked_out().unwrap().clone();

    let older = copy.update(1, &Choices::new(), &rules, &no_progress).await;
    let same = (copy.update(2, &Choices::new(), &rules, &no_progress)).await;

    assert!(
        matches!(
            older,
            Err(VersionsError::OlderThanCheckedOut {
                to: 1,
                checked_out: 2
            })
        ),
        "{older:?}"
    );
    let same = same.unwrap();
    assert_eq!(same.version, v2);
    assert!(same.plan.changes.is_empty() && same.plan.conflicts.is_empty());
    assert_eq!(project_files(&alex)["Song.als"], "set 3 draft");
}

#[tokio::test]
async fn staged_content_of_an_interrupted_update_is_reported_and_removed() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let rules = IgnoreRules::default();
    let v1 = add_song(&alex).await;
    let project = v1.project;
    write(&alex, "Song/Song.als", "set 2");
    publish(&alex, project, "").await;
    let (bos, rules_ref) = (&bo, &rules);
    let interrupt = move || async move {
        let mut copy = bos.working_copy(project).await.unwrap();
        CRASH_AFTER.set(Some(0));
        let choices = Choices::new();
        let update = AssertUnwindSafe(copy.update(2, &choices, rules_ref, &no_progress));
        assert!(update.catch_unwind().await.is_err());
        CRASH_AFTER.set(None);
        copy
    };
    drop(check_out_song(&bo, &v1).await);

    let copy = interrupt().await;
    let while_open = bo.staged().await.unwrap();
    drop(copy);
    let left = bo.staged().await.unwrap();
    bo.remove_staged(project).await.unwrap();
    let after_removal = bo.staged().await.unwrap();
    let mut copy = interrupt().await;
    copy.free_up_space(false, &rules).await.unwrap();
    let after_free_up = bo.staged().await.unwrap();

    assert_eq!(while_open, []);
    assert_eq!(left, [Staged { project, size: 5 }]);
    assert_eq!(after_removal, []);
    assert_eq!(after_free_up, []);
}

#[tokio::test]
async fn damaged_content_staged_by_an_interrupted_update_is_not_installed() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let rules = IgnoreRules::default();
    let v1 = add_song(&alex).await;
    let project = v1.project;
    write(&alex, "Song/Song.als", "set 2");
    publish(&alex, project, "").await;
    let choices = Choices::new();
    let mut copy = check_out_song(&bo, &v1).await;
    CRASH_AFTER.set(Some(0));
    let update = AssertUnwindSafe(copy.update(2, &choices, &rules, &no_progress));
    assert!(update.catch_unwind().await.is_err());
    CRASH_AFTER.set(None);
    drop(copy);
    let staged = (bo.root().join(".register/staging"))
        .join(project.to_string())
        .join(ContentHash::of(b"set 2").to_string());
    std::fs::write(&staged, "set X").unwrap();

    let mut copy = bo.working_copy(project).await.unwrap();
    copy.update(2, &choices, &rules, &no_progress)
        .await
        .unwrap();

    assert_eq!(project_files(&bo)["Song.als"], "set 2");
}

#[tokio::test]
async fn update_to_a_trashed_version_leaves_the_folder_alone() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let v1 = add_song(&alex).await;
    let mut copy = check_out_song(&bo, &v1).await;
    write(&bo, "Song/Song.als", "set 1 by Bo");
    let before = project_files(&bo);
    alex.trash(v1.project, "", TrashRetention::DEFAULT)
        .await
        .unwrap();

    let preview = copy
        .preview_update(&Choices::new(), &IgnoreRules::default())
        .await;
    let update = (copy.update(2, &Choices::new(), &IgnoreRules::default(), &no_progress)).await;

    assert!(matches!(preview, Err(VersionsError::InTrash)));
    assert!(matches!(update, Err(VersionsError::InTrash)));
    assert_eq!(project_files(&bo), before);
    assert_eq!(copy.checked_out(), Some(&v1));
}

#[tokio::test]
async fn free_up_space_keeps_what_is_not_stored_and_asks_first_for_unpublished_changes() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let rules = IgnoreRules::new(["Backup/"]).unwrap();
    let project = add_song(&alex).await.project;
    write(&alex, "Song/Backup/Song [old].als", "auto-saved");
    write(&alex, "Song/Song.als", "set 2 draft");
    let mut copy = alex.working_copy(project).await.unwrap();

    let refused = copy.free_up_space(false, &rules).await;
    assert!(matches!(refused, Err(VersionsError::UnpublishedChanges)));
    assert_eq!(project_files(&alex).len(), 3);

    let kept = copy.free_up_space(true, &rules).await.unwrap().unwrap();

    assert!(!alex.root().join("Song").exists());
    let files: Vec<_> = (kept.files.iter())
        .map(|file| file.to_str().unwrap().replace('\\', "/"))
        .collect();
    assert_eq!(files, ["Song/Backup/Song [old].als", "Song/Song.als"]);
    let state = copy.status(&rules).await.unwrap().state;
    assert_eq!(state, ProjectState::NotDownloaded);
    assert_eq!(alex.backups().await.unwrap(), std::slice::from_ref(&kept));
    alex.remove_backup(&kept.id).await.unwrap();
    assert_eq!(alex.backups().await.unwrap(), []);
}

#[tokio::test]
async fn free_up_space_keeps_a_replaced_file_whose_size_and_time_match_the_stored_one() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let rules = IgnoreRules::default();
    let v1 = add_song(&alex).await;
    let mut copy = bo.working_copy(v1.project).await.unwrap();
    copy.download(&rules, &no_progress).await.unwrap();
    let native = bo.root().join("Song/Song.als");
    let modified = std::fs::metadata(&native).unwrap().modified().unwrap();
    std::fs::write(&native, "set X").unwrap();
    let file = std::fs::File::options().write(true).open(&native).unwrap();
    file.set_modified(modified).unwrap();
    drop(file);

    copy.free_up_space(false, &rules).await.unwrap();

    assert_eq!(backed_up(&bo), ["set X"]);
}

/// macOS stores both spellings as one file.
#[cfg(not(target_vendor = "apple"))]
#[tokio::test]
async fn backup_files_whose_names_differ_only_by_accent_encoding_are_both_kept() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let project = ProjectId(Ulid::new());
    let stored = ContentHash::of(b"kick 1");
    let blob = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(blob.path(), "kick 1").unwrap();
    (alex.store)
        .upload_blobs(project, [(blob.path().to_owned(), stored)], 1, &no_progress)
        .await
        .unwrap();
    let mut backup = crate::versions::applying::backups::BackupDir::new(alex.root(), "Song");
    let folder = backup.folder().await.unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("Cafe\u{301}.wav"), "kick 1").unwrap();
    std::fs::write(folder.join("Caf\u{e9}.wav"), "kick 2").unwrap();

    let kept = backup
        .settle(&alex, project, &HashSet::from([stored]))
        .await;

    assert_eq!(kept.unwrap().unwrap().files.len(), 2);
    assert_eq!(backed_up(&alex), ["kick 1", "kick 2"]);
}

#[tokio::test]
async fn file_that_cannot_be_moved_stops_the_update_with_nothing_changed() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let v1 = add_song(&alex).await;
    let mut copy = check_out_song(&bo, &v1).await;
    write(&alex, "Song/Song.als", "set 2");
    write(&alex, "Song/Samples/kick.wav", "kick 2");
    publish(&alex, v1.project, "").await;
    let before = project_files(&bo);
    let folder = bo.root().join("Song");
    // Samples/kick.wav is moved aside first and must be put back.
    #[cfg(unix)]
    let _locked = {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
        let restore = Restore(folder.clone());
        if std::fs::write(folder.join("probe"), "").is_ok() {
            eprintln!("skipped: permissions are not enforced for this user");
            return;
        }
        restore
    };
    #[cfg(windows)]
    let _locked = {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::File::options()
            .read(true)
            .share_mode(1) // FILE_SHARE_READ, as an audio app reading a file
            .open(folder.join("Song.als"))
            .unwrap()
    };

    let error = copy
        .update(2, &Choices::new(), &IgnoreRules::default(), &no_progress)
        .await
        .unwrap_err();

    assert!(
        matches!(&error, VersionsError::CannotChangeFile { path, .. } if path == "Song/Song.als"),
        "{error:?}"
    );
    assert_eq!(project_files(&bo), before);
    assert_eq!(bo.backups().await.unwrap(), []);
    assert_eq!(copy.checked_out(), Some(&v1));
}

#[cfg(unix)]
struct Restore(std::path::PathBuf);

#[cfg(unix)]
impl Drop for Restore {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
    }
}

#[cfg(unix)]
#[tokio::test]
async fn unreadable_paths_are_left_alone_and_stop_an_update_that_changes_them() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let rules = IgnoreRules::default();
    let v1 = add_song(&alex).await;
    let mut copy = check_out_song(&bo, &v1).await;
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("kick.wav"), "kick 1").unwrap();
    std::fs::remove_dir_all(bo.root().join("Song/Samples")).unwrap();
    std::os::unix::fs::symlink(outside.path(), bo.root().join("Song/Samples")).unwrap();
    write(&alex, "Song/Song.als", "set 2");
    publish(&alex, v1.project, "").await;

    copy.update(2, &Choices::new(), &rules, &no_progress)
        .await
        .unwrap();
    write(&alex, "Song/Samples/kick.wav", "kick 3");
    publish(&alex, v1.project, "").await;
    let blocked = copy.update(3, &Choices::new(), &rules, &no_progress).await;

    let Err(VersionsError::Blocked(problems)) = blocked else {
        panic!("{blocked:?}");
    };
    assert_eq!(
        problems,
        [Problem::Link {
            path: rel("Samples")
        }]
    );
    assert!(bo.root().join("Song/Samples").is_symlink());
    assert_eq!(contents(outside.path()), expect(&[("kick.wav", "kick 1")]));
    assert_eq!(project_files(&bo)["Song.als"], "set 2");
    assert_eq!(copy.checked_out().unwrap().number, 2);
}

#[tokio::test]
async fn update_refuses_a_folder_that_became_a_link_and_leaves_everything_as_it_was() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let v1 = add_song(&alex).await;
    let mut copy = check_out_song(&bo, &v1).await;
    write(&alex, "Song/Samples/kick.wav", "kick 2");
    write(&alex, "Song/Samples/snare.wav", "snare");
    publish(&alex, v1.project, "").await;
    let library = tempfile::tempdir().unwrap();
    std::fs::write(library.path().join("kick.wav"), "my kick").unwrap();
    let samples = bo.root().join("Song/Samples");
    let swapped = std::sync::Once::new();
    let swap_while_downloading = |_| {
        swapped.call_once(|| {
            std::fs::remove_dir_all(&samples).unwrap();
            crate::scan::link_folder(library.path(), &samples);
        });
    };

    let update = copy
        .update(
            2,
            &Choices::new(),
            &IgnoreRules::default(),
            &swap_while_downloading,
        )
        .await;

    assert!(
        matches!(&update, Err(VersionsError::Link(path)) if path == "Song/Samples"),
        "{update:?}"
    );
    assert_eq!(contents(library.path()), expect(&[("kick.wav", "my kick")]));
    assert_eq!(project_files(&bo)["Song.als"], "set 1");
    assert_eq!(bo.backups().await.unwrap(), []);
    assert_eq!(copy.checked_out(), Some(&v1));
}

#[tokio::test]
async fn a_project_folder_that_is_a_link_is_refused() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let rules = IgnoreRules::default();
    let v1 = add_song(&alex).await;
    let mut copy = check_out_song(&bo, &v1).await;
    let elsewhere = tempfile::tempdir().unwrap();
    let moved = elsewhere.path().join("Song");
    std::fs::rename(bo.root().join("Song"), &moved).unwrap();
    crate::scan::link_folder(&moved, &bo.root().join("Song"));

    let freed = copy.free_up_space(true, &rules).await;

    assert!(
        matches!(&freed, Err(VersionsError::Link(path)) if path == "Song"),
        "{freed:?}"
    );
    assert_eq!(
        contents(&moved),
        expect(&[("Samples/kick.wav", "kick 1"), ("Song.als", "set 1")])
    );
    assert!(bo.root().join("Song").is_symlink());
    assert_eq!(copy.checked_out(), Some(&v1));
}

#[tokio::test]
async fn update_whose_result_has_names_differing_only_by_case_is_refused() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let v1 = add_song(&alex).await;
    let mut copy = check_out_song(&bo, &v1).await;
    write(&alex, "Song/Loops/a.wav", "loop a");
    publish(&alex, v1.project, "").await;
    write(&bo, "Song/loops/b.wav", "loop b");
    let before = project_files(&bo);

    let update = copy
        .update(2, &Choices::new(), &IgnoreRules::default(), &no_progress)
        .await;

    let Err(VersionsError::Blocked(problems)) = update else {
        panic!("{update:?}");
    };
    assert_eq!(
        problems,
        [Problem::NameClash {
            paths: vec![rel("Loops"), rel("loops")]
        }]
    );
    assert_eq!(project_files(&bo), before);
}

#[tokio::test]
async fn names_whose_case_changed_elsewhere_are_renamed_without_losing_files() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let rules = IgnoreRules::default();
    let project = ProjectId(Ulid::new());
    let v1 = [("Kick.wav", "kick"), ("samples/a.wav", "a")];
    let v1 = publish_files(&alex, project, 1, &v1).await;
    let v2 = [("kick.wav", "kick"), ("Samples/a.wav", "a")];
    let v2 = publish_files(&alex, project, 2, &v2).await;
    let mut copy = check_out(&bo, &v1, &[("Kick.wav", "kick"), ("samples/a.wav", "a")]).await;
    write(&bo, "Song/samples/.DS_Store", "finder");

    copy.update(2, &Choices::new(), &rules, &no_progress)
        .await
        .unwrap();

    let scan = copy.scan(&rules).await.unwrap();
    assert_eq!(scan.files, v2.files);
    assert_eq!(scan.problems, []);
    assert_eq!(
        copy.status(&rules).await.unwrap().state,
        ProjectState::UpToDate
    );
}

#[tokio::test]
async fn a_folder_renamed_while_an_update_finishes_stays_missing_and_is_not_shared_empty() {
    let store = RemoteStore::in_memory();
    let (_dir, bo) = member("Bo", &store);
    let rules = IgnoreRules::default();
    let project = ProjectId(Ulid::new());
    let v1 = publish_files(&bo, project, 1, &[("old.wav", "old"), ("stay.wav", "stay")]).await;
    publish_files(&bo, project, 2, &[("new.wav", "new"), ("stay.wav", "stay")]).await;
    let mut copy = check_out(&bo, &v1, &[("old.wav", "old"), ("stay.wav", "stay")]).await;
    let (song, renamed) = (bo.root().join("Song"), bo.root().join("Song 2"));
    AT_STEP.set(Some(Box::new(move || {
        if song.join("new.wav").exists() {
            std::fs::rename(&song, &renamed).unwrap();
        }
    })));

    let updated = copy.update(2, &Choices::new(), &rules, &no_progress).await;
    AT_STEP.set(None);

    assert!(updated.is_ok(), "{updated:?}");
    assert!(copy.folder_missing().await.unwrap());
    let shared = copy.publish("emptied", None, &rules, &no_progress).await;
    assert!(
        matches!(shared, Err(VersionsError::FolderNotFound(_))),
        "{shared:?}"
    );
    assert_eq!(bo.latest(project).await.unwrap(), Some(2));
}

#[tokio::test]
async fn a_changed_file_kept_where_the_newer_version_removed_it_stays_listed_and_is_shared() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let project = ProjectId(Ulid::new());
    let v1 = publish_files(
        &alex,
        project,
        1,
        &[("Song.als", "set"), ("take.wav.asd", "a")],
    )
    .await;
    publish_files(&alex, project, 2, &[("Song.als", "set")]).await;
    let mut copy = check_out(&bo, &v1, &[("Song.als", "set"), ("take.wav.asd", "Bo's")]).await;
    let live = IgnoreRules::new(["*.asd"]).unwrap();

    copy.update(2, &Choices::new(), &live, &no_progress)
        .await
        .unwrap();
    drop(copy);
    let mut copy = bo.working_copy(project).await.unwrap();
    let status = copy.status(&live).await.unwrap();
    let published = copy.publish("", None, &live, &no_progress).await.unwrap();

    assert_eq!(status.changes.added, [entry("take.wav.asd", "Bo's")]);
    let PublishOutcome::Published(v3) = published else {
        panic!("{published:?}");
    };
    assert!(v3.files.contains(&entry("take.wav.asd", "Bo's")));
}

#[tokio::test]
async fn a_kept_file_is_tracked_by_its_versions_once_shared_and_not_after_it_is_removed() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let project = ProjectId(Ulid::new());
    let v1 = publish_files(
        &alex,
        project,
        1,
        &[("Song.als", "set"), ("take.wav.asd", "a")],
    )
    .await;
    publish_files(&alex, project, 2, &[("Song.als", "set")]).await;
    let mut copy = check_out(&bo, &v1, &[("Song.als", "set"), ("take.wav.asd", "Bo's")]).await;
    let live = IgnoreRules::new(["*.asd"]).unwrap();
    copy.update(2, &Choices::new(), &live, &no_progress)
        .await
        .unwrap();
    copy.publish("mine", None, &live, &no_progress)
        .await
        .unwrap();
    std::fs::remove_file(bo.root().join("Song/take.wav.asd")).unwrap();
    copy.publish("gone", None, &live, &no_progress)
        .await
        .unwrap();

    write(&bo, "Song/take.wav.asd", "made again by Live");
    let status = copy.status(&live).await.unwrap();

    assert_eq!(status.state, ProjectState::UpToDate);
}

#[tokio::test]
async fn a_kept_file_shared_under_another_letter_case_is_no_longer_kept_once_removed() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let project = ProjectId(Ulid::new());
    let v1 = publish_files(
        &alex,
        project,
        1,
        &[("Song.als", "set"), ("take.wav.asd", "a")],
    )
    .await;
    publish_files(&alex, project, 2, &[("Song.als", "set")]).await;
    let mut copy = check_out(&bo, &v1, &[("Song.als", "set"), ("take.wav.asd", "Bo's")]).await;
    let live = IgnoreRules::new(["*.asd"]).unwrap();
    copy.update(2, &Choices::new(), &live, &no_progress)
        .await
        .unwrap();
    let song = bo.root().join("Song");
    std::fs::rename(song.join("take.wav.asd"), song.join("Take.wav.asd")).unwrap();
    copy.publish("mine", None, &live, &no_progress)
        .await
        .unwrap();
    std::fs::remove_file(song.join("Take.wav.asd")).unwrap();
    copy.publish("gone", None, &live, &no_progress)
        .await
        .unwrap();

    write(&bo, "Song/Take.wav.asd", "made again by Live");
    let status = copy.status(&live).await.unwrap();

    assert_eq!(status.state, ProjectState::UpToDate);
}
