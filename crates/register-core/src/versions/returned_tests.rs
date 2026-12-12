use std::collections::BTreeSet;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, SystemTime};

use futures::FutureExt;

use super::apply::CRASH_AFTER;
use super::existing::CLAIM_READ;
use super::operation_tests::{backed_up, expect, project_files};
use super::tests::{add_song, entry, member, no_progress, rel, write};
use super::*;
use crate::scan::IgnoreRules;

/// Song with version 1 on this computer, whose folder was renamed to "Song 2" while Register
/// looked.
async fn song_gone(register: &Register) -> Version {
    let v1 = add_song(register).await;
    std::fs::rename(register.root().join("Song"), register.root().join("Song 2")).unwrap();
    drop(register.working_copy(v1.project).await.unwrap());
    v1
}

/// A new folder "Song" holding `files`, as when another copy is put in its place.
fn another_song(register: &Register, files: &[(&str, &str)]) {
    for (path, content) in files {
        write(register, &format!("Song/{path}"), content);
    }
}

fn age(register: &Register, path: &str) {
    let file = std::fs::File::options()
        .write(true)
        .open(register.root().join(path))
        .unwrap();
    let an_hour_ago = SystemTime::now() - Duration::from_secs(3600);
    file.set_modified(an_hour_ago).unwrap();
}

async fn status(register: &Register, project: ProjectId) -> Result<Status> {
    let mut copy = register.working_copy(project).await?;
    copy.status(&IgnoreRules::default()).await
}

/// Compares the folder that came back, answering `absent` for the files a first comparison
/// shows it lacks.
async fn compare_back(
    copy: &mut WorkingCopy,
    choices: &Choices,
    absent: Option<Absent>,
) -> Result<FolderPlan> {
    let Some(choice) = absent else {
        return compare_answered(copy, choices, None).await;
    };
    let shown = compare_answered(copy, &Choices::new(), None).await?;
    let shown = (shown.comparison().only_shared.iter())
        .map(|file| file.path.clone())
        .collect();
    compare_answered(copy, choices, Some(AbsentAnswer { choice, shown })).await
}

async fn compare_answered(
    copy: &mut WorkingCopy,
    choices: &Choices,
    absent: Option<AbsentAnswer>,
) -> Result<FolderPlan> {
    let stop = Arc::new(AtomicBool::new(false));
    let rules = IgnoreRules::default();
    (copy.compare_folder(None, choices, absent, &rules, &|_| {}, stop)).await
}

#[tokio::test]
async fn an_unchanged_folder_its_hashes_cannot_vouch_for_reconnects_once_compared() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    // Written just now, so the files' hashes were never saved and metadata cannot vouch for them.
    let v1 = song_gone(&alex).await;
    std::fs::rename(alex.root().join("Song 2"), alex.root().join("Song")).unwrap();

    let checked = status(&alex, v1.project).await;
    let mut copy = alex.working_copy(v1.project).await.unwrap();
    let folder = compare_back(&mut copy, &Choices::new(), None)
        .await
        .unwrap();
    let comparison = folder.comparison().clone();
    copy.use_folder(folder, &no_progress).await.unwrap();
    drop(copy);

    assert!(
        matches!(checked, Err(VersionsError::FolderReturned(_))),
        "{checked:?}"
    );
    assert!(comparison.reconnected);
    let status = status(&alex, v1.project).await.unwrap();
    assert_eq!(status.state, ProjectState::UpToDate);
}

#[tokio::test]
async fn a_folder_back_as_it_was_last_read_keeps_its_unshared_changes() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let v1 = add_song(&alex).await;
    write(&alex, "Song/Song.als", "set 2");
    write(&alex, "Song/take.wav", "take");
    for path in ["Song/Song.als", "Song/Samples/kick.wav", "Song/take.wav"] {
        age(&alex, path);
    }
    status(&alex, v1.project).await.unwrap();
    std::fs::rename(alex.root().join("Song"), alex.root().join("Song 2")).unwrap();
    drop(alex.working_copy(v1.project).await.unwrap());

    std::fs::rename(alex.root().join("Song 2"), alex.root().join("Song")).unwrap();

    let status = status(&alex, v1.project).await.unwrap();
    assert_eq!(status.state, ProjectState::LocalChanges);
    assert_eq!(status.changes.added, [entry("take.wav", "take")]);
    assert_eq!(status.changes.modified, [entry("Song.als", "set 2")]);
}

#[tokio::test]
async fn a_differing_folder_that_comes_back_is_not_used_until_compared_even_after_a_restart() {
    let store = RemoteStore::in_memory();
    let (dir, alex) = member("Alex", &store);
    let v1 = song_gone(&alex).await;
    another_song(&alex, &[("Song.als", "someone else's")]);
    age(&alex, "Song/Song.als");

    let refused = status(&alex, v1.project).await;
    let mut copy = alex.working_copy(v1.project).await.unwrap();
    let rules = IgnoreRules::default();
    let shared = copy.publish("emptied", None, &rules, &no_progress).await;
    drop(copy);
    let restarted = Register::new(dir.path(), store.clone(), alex.author().clone());
    let after_restart = status(&restarted, v1.project).await;
    let checked_again = status(&restarted, v1.project).await;

    for result in [refused.map(|_| ()), shared.map(|_| ())] {
        assert!(matches!(result, Err(VersionsError::FolderReturned(ref f)) if f == "Song"));
    }
    for result in [after_restart, checked_again] {
        assert!(
            matches!(result, Err(VersionsError::FolderReturned(_))),
            "{result:?}"
        );
    }
    assert_eq!(alex.latest(v1.project).await.unwrap(), Some(1));
}

#[tokio::test]
async fn a_folder_replaced_while_register_never_saw_it_missing_holds_ordinary_changes() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let v1 = add_song(&alex).await;

    std::fs::rename(alex.root().join("Song"), alex.root().join("Song 2")).unwrap();
    another_song(&alex, &[("Song.als", "set 2")]);

    let status = status(&alex, v1.project).await.unwrap();
    assert_eq!(status.state, ProjectState::LocalChanges);
    assert_eq!(
        status.changes.removed,
        [entry("Samples/kick.wav", "kick 1")]
    );
}

#[tokio::test]
async fn files_a_returned_folder_lacks_need_an_answer_before_it_is_used() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let v1 = song_gone(&alex).await;
    another_song(&alex, &[("Song.als", "set 2")]);
    let before = project_files(&alex);

    let mut copy = alex.working_copy(v1.project).await.unwrap();
    let folder = compare_back(&mut copy, &Choices::new(), None)
        .await
        .unwrap();
    let comparison = folder.comparison().clone();
    let used = copy.use_folder(folder, &no_progress).await;

    assert!(comparison.returned);
    assert!(comparison.in_common);
    assert_eq!(comparison.to, 1);
    assert_eq!(
        comparison.only_shared,
        [entry("Samples/kick.wav", "kick 1")]
    );
    let conflicts: Vec<_> = comparison.plan.conflicts.iter().map(|c| &c.path).collect();
    assert_eq!(conflicts, [&rel("Song.als")]);
    assert!(
        matches!(used, Err(VersionsError::AbsentNotChosen)),
        "{used:?}"
    );
    assert_eq!(project_files(&alex), before);
    assert!(copy.folder_returned().await.unwrap());
}

#[tokio::test]
async fn files_brought_back_join_the_folder_at_the_version_on_this_computer() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let v1 = song_gone(&alex).await;
    another_song(&alex, &[("Song.als", "set 2"), ("take.wav", "take")]);
    let choices = Choices::from([(rel("Song.als"), Choice::KeepMine)]);

    let mut copy = alex.working_copy(v1.project).await.unwrap();
    let absent = Some(Absent::BringBack);
    let folder = compare_back(&mut copy, &choices, absent).await.unwrap();
    copy.use_folder(folder, &no_progress).await.unwrap();
    drop(copy);

    let expected = expect(&[
        ("Samples/kick.wav", "kick 1"),
        ("Song.als", "set 2"),
        ("take.wav", "take"),
    ]);
    assert_eq!(project_files(&alex), expected);
    let status = status(&alex, v1.project).await.unwrap();
    assert_eq!(status.checked_out, Some(1));
    assert_eq!(status.changes.added, [entry("take.wav", "take")]);
    assert_eq!(status.changes.modified, [entry("Song.als", "set 2")]);
    assert!(status.changes.removed.is_empty());
    assert_eq!(alex.latest(v1.project).await.unwrap(), Some(1));
}

#[tokio::test]
async fn files_kept_removed_stay_out_of_the_folder_as_its_removals() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let v1 = song_gone(&alex).await;
    another_song(&alex, &[("Song.als", "set 1")]);

    let mut copy = alex.working_copy(v1.project).await.unwrap();
    let absent = Some(Absent::KeepRemoved);
    let folder = compare_back(&mut copy, &Choices::new(), absent)
        .await
        .unwrap();
    copy.use_folder(folder, &no_progress).await.unwrap();
    drop(copy);

    assert_eq!(project_files(&alex), expect(&[("Song.als", "set 1")]));
    let status = status(&alex, v1.project).await.unwrap();
    assert_eq!(status.state, ProjectState::LocalChanges);
    assert_eq!(
        status.changes.removed,
        [entry("Samples/kick.wav", "kick 1")]
    );
}

#[tokio::test]
async fn an_interrupted_use_of_a_returned_folder_leaves_it_to_be_compared_again() {
    let mine = [("Song.als", "set 2"), ("take.wav", "take")];
    let copy_name = format!(
        "Song (conflict, Alex, {}).als",
        super::operation_tests::today()
    );
    let expected = expect(&[
        ("Samples/kick.wav", "kick 1"),
        ("Song.als", "set 1"),
        (&copy_name, "set 2"),
        ("take.wav", "take"),
    ]);
    let absent = Some(Absent::BringBack);

    let mut crash_after = 0;
    loop {
        let store = RemoteStore::in_memory();
        let (_dir, alex) = member("Alex", &store);
        let v1 = song_gone(&alex).await;
        another_song(&alex, &mine);

        let mut copy = alex.working_copy(v1.project).await.unwrap();
        let folder = compare_back(&mut copy, &Choices::new(), absent)
            .await
            .unwrap();
        CRASH_AFTER.set(Some(crash_after));
        let first = AssertUnwindSafe(copy.use_folder(folder, &no_progress))
            .catch_unwind()
            .await;
        CRASH_AFTER.set(None);
        if let Ok(done) = first {
            done.unwrap();
            assert_eq!(project_files(&alex), expected);
            break;
        }
        drop(copy);
        let mut copy = alex.working_copy(v1.project).await.unwrap();
        assert!(
            copy.folder_returned().await.unwrap(),
            "after step {crash_after}"
        );
        let all: Vec<_> = (project_files(&alex).into_values())
            .chain(backed_up(&alex))
            .collect();
        for (_, content) in mine {
            assert!(
                all.contains(&content.to_owned()),
                "after step {crash_after}"
            );
        }
        let folder = compare_back(&mut copy, &Choices::new(), absent)
            .await
            .unwrap();
        copy.use_folder(folder, &no_progress).await.unwrap();
        assert_eq!(project_files(&alex), expected, "after step {crash_after}");
        assert!(!copy.folder_returned().await.unwrap());
        crash_after += 1;
    }
    assert!(crash_after >= 3, "only {crash_after} steps");
}

#[tokio::test]
async fn only_a_missing_project_takes_a_folder_no_other_project_claims() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let v1 = add_song(&alex).await;
    write(&alex, "Beat/Beat.als", "beat");
    let rules = IgnoreRules::default();
    alex.add_project("Beat", "first", &rules, &no_progress)
        .await
        .unwrap();
    write(&alex, "Spare/Song.als", "set 1");
    let compare = async |folder: &str| {
        let mut copy = alex.working_copy(v1.project).await.unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let choices = Choices::new();
        (copy.compare_renamed(folder, &choices, None, &rules, &|_| {}, stop))
            .await
            .map(|_| ())
    };

    let while_there = compare("Spare").await;
    std::fs::rename(alex.root().join("Song"), alex.root().join("Song 2")).unwrap();
    let claimed = compare("Beat").await;

    assert!(
        matches!(while_there, Err(VersionsError::FolderNotMissing)),
        "{while_there:?}"
    );
    assert!(
        matches!(claimed, Err(VersionsError::AlreadyAProject(_))),
        "{claimed:?}"
    );
}

#[tokio::test]
async fn a_folder_back_with_less_than_the_last_scan_found_is_compared() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let v1 = add_song(&alex).await;
    age(&alex, "Song/Song.als");
    status(&alex, v1.project).await.unwrap();
    std::fs::rename(alex.root().join("Song"), alex.root().join("Song 2")).unwrap();
    drop(alex.working_copy(v1.project).await.unwrap());

    // Only the file whose hash was saved comes back; the other was too recent to be saved.
    std::fs::create_dir_all(alex.root().join("Song")).unwrap();
    std::fs::rename(
        alex.root().join("Song 2/Song.als"),
        alex.root().join("Song/Song.als"),
    )
    .unwrap();
    let partial = status(&alex, v1.project).await;
    std::fs::remove_file(alex.root().join("Song/Song.als")).unwrap();
    let empty = status(&alex, v1.project).await;
    let mut copy = alex.working_copy(v1.project).await.unwrap();
    let rules = IgnoreRules::default();
    let shared = copy.publish("emptied", None, &rules, &no_progress).await;

    for result in [partial, empty] {
        assert!(
            matches!(result, Err(VersionsError::FolderReturned(_))),
            "{result:?}"
        );
    }
    assert!(
        matches!(shared, Err(VersionsError::FolderReturned(_))),
        "{shared:?}"
    );
}

#[tokio::test]
async fn listing_missing_folders_notes_that_the_folder_was_gone() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let v1 = add_song(&alex).await;
    std::fs::rename(alex.root().join("Song"), alex.root().join("Song 2")).unwrap();

    let missing = alex.missing_folders().await.unwrap();
    another_song(&alex, &[("Song.als", "set 1")]);

    assert_eq!(missing, std::slice::from_ref(&v1));
    let status = status(&alex, v1.project).await;
    assert!(
        matches!(status, Err(VersionsError::FolderReturned(_))),
        "{status:?}"
    );
}

#[tokio::test]
async fn files_kept_removed_must_be_the_ones_shown() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let v1 = song_gone(&alex).await;
    another_song(&alex, &[("Song.als", "set 2")]);
    let mut copy = alex.working_copy(v1.project).await.unwrap();
    let shown = compare_back(&mut copy, &Choices::new(), None)
        .await
        .unwrap();
    let shown = shown
        .comparison()
        .only_shared
        .iter()
        .map(|f| f.path.clone())
        .collect();
    std::fs::remove_file(alex.root().join("Song/Song.als")).unwrap();
    let before = project_files(&alex);

    let answer = Some(AbsentAnswer {
        choice: Absent::KeepRemoved,
        shown,
    });
    let compared = compare_answered(&mut copy, &Choices::new(), answer).await;

    assert!(
        matches!(compared, Err(VersionsError::AbsentChanged)),
        "{:?}",
        compared.err()
    );
    assert_eq!(project_files(&alex), before);
    assert!(copy.folder_returned().await.unwrap());
}

#[tokio::test]
async fn a_name_differing_only_by_case_from_a_file_kept_removed_still_blocks() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let v1 = song_gone(&alex).await;
    another_song(&alex, &[("song.als", "set 1")]);
    let mut copy = alex.working_copy(v1.project).await.unwrap();
    let shown = [rel("Samples/kick.wav"), rel("Song.als")].into();

    let answer = Some(AbsentAnswer {
        choice: Absent::KeepRemoved,
        shown,
    });
    let compared = compare_answered(&mut copy, &Choices::new(), answer).await;

    assert!(
        matches!(compared, Err(VersionsError::Blocked(_))),
        "{:?}",
        compared.err()
    );
}

#[tokio::test]
async fn a_file_kept_removed_keeps_its_name_from_conflict_copies() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let copy_name = format!(
        "Song (conflict, Alex, {}).als",
        super::operation_tests::today()
    );
    write(&alex, "Song/Song.als", "set 1");
    write(&alex, &format!("Song/{copy_name}"), "an older copy");
    let rules = IgnoreRules::default();
    let v1 = (alex.add_project("Song", "first", &rules, &no_progress))
        .await
        .unwrap();
    std::fs::rename(alex.root().join("Song"), alex.root().join("Song 2")).unwrap();
    drop(alex.working_copy(v1.project).await.unwrap());
    another_song(&alex, &[("Song.als", "mine")]);

    let mut copy = alex.working_copy(v1.project).await.unwrap();
    let absent = Some(Absent::KeepRemoved);
    let folder = compare_back(&mut copy, &Choices::new(), absent)
        .await
        .unwrap();
    copy.use_folder(folder, &no_progress).await.unwrap();
    drop(copy);

    let numbered = copy_name.replace(").als", ", 2).als");
    let expected = expect(&[("Song.als", "set 1"), (&numbered, "mine")]);
    assert_eq!(project_files(&alex), expected);
    let status = status(&alex, v1.project).await.unwrap();
    assert_eq!(status.changes.removed, [entry(&copy_name, "an older copy")]);
}

#[cfg(unix)]
#[tokio::test]
async fn a_record_that_cannot_be_written_still_lets_the_folder_be_read() {
    use std::os::unix::fs::PermissionsExt;
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let v1 = add_song(&alex).await;
    for path in ["Song/Song.als", "Song/Samples/kick.wav"] {
        age(&alex, path);
    }
    status(&alex, v1.project).await.unwrap();
    let mut copy = alex.working_copy(v1.project).await.unwrap();
    copy.state.as_mut().unwrap().seen = None;
    copy.save().await.unwrap();
    drop(copy);
    let (song, away) = (alex.root().join("Song"), alex.root().join("Song 2"));
    let records = alex.root().join(".register/projects");
    let set_mode = |mode| {
        std::fs::set_permissions(&records, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    set_mode(0o555);
    if tempfile::tempfile_in(&records).is_ok() {
        // Permissions do not bind this user (root), so there is nothing to show.
        set_mode(0o755);
        return;
    }

    // The digest cannot be recorded.
    let unchanged = status(&alex, v1.project).await;
    // Nor the note that the folder went missing.
    std::fs::rename(&song, &away).unwrap();
    let gone = status(&alex, v1.project).await;
    set_mode(0o755);
    drop(alex.working_copy(v1.project).await.unwrap());
    std::fs::rename(&away, &song).unwrap();
    set_mode(0o555);
    // Nor can reconnecting clear that note.
    let back = status(&alex, v1.project).await;
    set_mode(0o755);

    assert_eq!(unchanged.unwrap().state, ProjectState::UpToDate);
    assert!(
        matches!(gone, Err(VersionsError::FolderNotFound(_))),
        "{gone:?}"
    );
    assert_eq!(back.unwrap().state, ProjectState::UpToDate);
}

#[cfg(unix)]
#[tokio::test]
async fn a_digest_the_record_holds_is_replaced_or_the_read_fails() {
    use std::os::unix::fs::PermissionsExt;
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let v1 = add_song(&alex).await;
    for path in ["Song/Song.als", "Song/Samples/kick.wav"] {
        age(&alex, path);
    }
    let kick = alex.root().join("Song/Samples/kick.wav");
    std::fs::remove_file(&kick).unwrap();
    status(&alex, v1.project).await.unwrap();
    // Back, but too recent to be cached: only the digest changes.
    std::fs::write(&kick, "kick 1").unwrap();
    let records = alex.root().join(".register/projects");
    let set_mode = |mode| {
        std::fs::set_permissions(&records, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    set_mode(0o555);
    if tempfile::tempfile_in(&records).is_ok() {
        // Permissions do not bind this user (root), so there is nothing to show.
        set_mode(0o755);
        return;
    }

    let mut copy = alex.working_copy(v1.project).await.unwrap();
    let rules = IgnoreRules::default();
    let read = copy.status(&rules).await;
    let again = copy.status(&rules).await;
    set_mode(0o755);

    assert!(read.is_err(), "{read:?}");
    assert!(again.is_err(), "{again:?}");
}

async fn compare_renamed(
    register: &Register,
    project: ProjectId,
    folder: &str,
    absent: Option<AbsentAnswer>,
    stop: bool,
) -> Result<FolderComparison> {
    let mut copy = register.working_copy(project).await?;
    let (rules, stop) = (IgnoreRules::default(), Arc::new(AtomicBool::new(stop)));
    let choices = Choices::new();
    let plan = copy.compare_renamed(folder, &choices, absent, &rules, &|_| {}, stop);
    Ok(plan.await?.comparison().clone())
}

fn copy_song_into(register: &Register, folder: &str, files: &[(&str, &str)], at: SystemTime) {
    for (path, content) in files {
        let path = format!("{folder}/{path}");
        write(register, &path, content);
        let file = std::fs::File::options()
            .write(true)
            .open(register.root().join(&path))
            .unwrap();
        file.set_modified(at).unwrap();
    }
}

#[tokio::test]
async fn two_projects_never_take_the_same_folder() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let song = song_gone(&alex).await.project;
    write(&alex, "Other/Song.als", "set 1");
    write(&alex, "Other/Samples/kick.wav", "kick 1");
    let rules = IgnoreRules::default();
    let other = (alex.add_project("Other", "first", &rules, &no_progress))
        .await
        .unwrap()
        .project;
    std::fs::rename(alex.root().join("Other"), alex.root().join("Other 2")).unwrap();
    drop(alex.working_copy(other).await.unwrap());

    let (a, b) = tokio::join!(
        compare_renamed(&alex, song, "Song 2", None, false),
        compare_renamed(&alex, other, "Song 2", None, false),
    );

    let taken = [&a, &b].iter().filter(|r| r.is_ok()).count();
    let refused = [&a, &b]
        .iter()
        .filter(|r| matches!(r, Err(VersionsError::AlreadyAProject(_))))
        .count();
    assert_eq!((taken, refused), (1, 1), "{a:?} {b:?}");
}

#[tokio::test]
async fn a_candidate_is_never_read_with_another_candidates_hashes() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let v1 = song_gone(&alex).await;
    std::fs::remove_dir_all(alex.root().join("Song 2")).unwrap();
    let an_hour_ago = SystemTime::now() - Duration::from_secs(3600);
    let first = [
        ("Song.als", "set 1"),
        ("Samples/kick.wav", "kick 1"),
        ("x.txt", "x"),
    ];
    copy_song_into(&alex, "First", &first, an_hour_ago);
    let second = [("Song.als", "set 2"), ("Samples/kick.wav", "kick 1")];
    copy_song_into(&alex, "Second", &second, an_hour_ago);

    compare_renamed(&alex, v1.project, "First", None, false)
        .await
        .unwrap();
    let compared = compare_renamed(&alex, v1.project, "Second", None, false)
        .await
        .unwrap();

    assert!(!compared.reconnected);
    let conflicts: Vec<_> = compared.plan.conflicts.iter().map(|c| &c.path).collect();
    assert_eq!(conflicts, [&rel("Song.als")]);
}

#[tokio::test]
async fn a_rejected_answer_or_a_stop_leaves_the_project_without_the_new_folder() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let v1 = add_song(&alex).await;
    for path in ["Song/Song.als", "Song/Samples/kick.wav"] {
        age(&alex, path);
    }
    status(&alex, v1.project).await.unwrap();
    std::fs::rename(alex.root().join("Song"), alex.root().join("Song 2")).unwrap();
    drop(alex.working_copy(v1.project).await.unwrap());
    let kick = alex.root().join("Song 2/Samples/kick.wav");
    std::fs::rename(&kick, alex.root().join("kick.wav")).unwrap();
    let shown = compare_renamed(&alex, v1.project, "Song 2", None, false)
        .await
        .unwrap()
        .only_shared
        .iter()
        .map(|file| file.path.clone())
        .collect();
    std::fs::rename(alex.root().join("kick.wav"), &kick).unwrap();

    let answer = Some(AbsentAnswer {
        choice: Absent::KeepRemoved,
        shown,
    });
    let rejected = compare_renamed(&alex, v1.project, "Song 2", answer, false).await;
    let after_rejection = status(&alex, v1.project).await;
    let stopped = compare_renamed(&alex, v1.project, "Song 2", None, true).await;
    let after_stop = status(&alex, v1.project).await;

    assert!(
        matches!(rejected, Err(VersionsError::AbsentChanged)),
        "{rejected:?}"
    );
    assert!(
        matches!(stopped, Err(VersionsError::Cancelled)),
        "{stopped:?}"
    );
    for after in [after_rejection, after_stop] {
        assert!(
            matches!(after, Err(VersionsError::FolderNotFound(ref f)) if f == "Song"),
            "{after:?}"
        );
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_new_folder_name_that_cannot_be_recorded_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let v1 = song_gone(&alex).await;
    let records = alex.root().join(".register/projects");
    let set_mode = |mode| {
        std::fs::set_permissions(&records, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    set_mode(0o555);
    if tempfile::tempfile_in(&records).is_ok() {
        // Permissions do not bind this user (root), so there is nothing to show.
        set_mode(0o755);
        return;
    }

    let taken = compare_renamed(&alex, v1.project, "Song 2", None, false).await;
    set_mode(0o755);
    let after = status(&alex, v1.project).await;

    assert!(taken.is_err(), "{taken:?}");
    assert!(
        matches!(after, Err(VersionsError::FolderNotFound(ref f)) if f == "Song"),
        "{after:?}"
    );
}

/// Song gone, and its files back under "Song 2" with times old enough for their hashes to be
/// kept, so that a comparison leaves them in its cache.
async fn song_renamed_settled(register: &Register) -> Version {
    let v1 = song_gone(register).await;
    let an_hour_ago = SystemTime::now() - Duration::from_secs(3600);
    for path in ["Song 2/Song.als", "Song 2/Samples/kick.wav"] {
        let file = std::fs::File::options()
            .write(true)
            .open(register.root().join(path))
            .unwrap();
        file.set_modified(an_hour_ago).unwrap();
    }
    v1
}

/// Compares "Song 2" for `project` while the claim lock is held, runs `meanwhile` once the
/// comparison has read the folder and waits for the lock, then lets it go on.
async fn compare_while_claims_wait(
    register: &Register,
    project: ProjectId,
    stop: Arc<AtomicBool>,
    meanwhile: impl FnOnce(),
) -> Result<FolderComparison> {
    let claims = register.lock_claims().await;
    let compared = async {
        let mut copy = register.working_copy(project).await?;
        let (rules, choices) = (IgnoreRules::default(), Choices::new());
        let plan = copy.compare_renamed("Song 2", &choices, None, &rules, &|_| {}, stop);
        Ok(plan.await?.comparison().clone())
    };
    let release = async {
        while !compared_read(register) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        meanwhile();
        drop(claims);
    };
    tokio::join!(compared, release).0
}

fn compared_read(register: &Register) -> bool {
    let compared = register.compared.lock().unwrap();
    compared.as_ref().is_some()
}

/// Replaces "Song 2" with a folder holding `files`, each with the size and modification time
/// of the file it replaces.
fn put_in_place_of_song_2(register: &Register, files: &[(&str, &str)]) {
    let root = register.root();
    std::fs::rename(root.join("Song 2"), root.join("Song 3")).unwrap();
    for (path, content) in files {
        let before = std::fs::metadata(root.join("Song 3").join(path)).unwrap();
        assert_eq!(before.len(), content.len() as u64);
        write(register, &format!("Song 2/{path}"), content);
        let file = std::fs::File::options()
            .write(true)
            .open(root.join("Song 2").join(path))
            .unwrap();
        file.set_modified(before.modified().unwrap()).unwrap();
    }
}

#[tokio::test]
async fn a_folder_put_in_place_of_a_compared_one_is_read_again() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let v1 = song_gone(&alex).await;
    write(&alex, "Song 2/Song.als", "set 2");
    let an_hour_ago = SystemTime::now() - Duration::from_secs(3600);
    for path in ["Song 2/Song.als", "Song 2/Samples/kick.wav"] {
        let file = std::fs::File::options()
            .write(true)
            .open(alex.root().join(path))
            .unwrap();
        file.set_modified(an_hour_ago).unwrap();
    }
    let first = compare_renamed(&alex, v1.project, "Song 2", None, false).await;
    assert!(!first.unwrap().reconnected);

    put_in_place_of_song_2(
        &alex,
        &[("Song.als", "set 1"), ("Samples/kick.wav", "kick 1")],
    );
    let compared = compare_renamed(&alex, v1.project, "Song 2", None, false).await;

    let compared = compared.unwrap();
    assert!(compared.plan.conflicts.is_empty(), "{compared:?}");
    assert!(compared.reconnected);
}

#[tokio::test]
async fn a_folder_put_in_place_of_a_compared_one_while_its_claim_waits_is_not_taken() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let v1 = song_renamed_settled(&alex).await;

    let stop = Arc::new(AtomicBool::new(false));
    let compared = compare_while_claims_wait(&alex, v1.project, stop, || {
        put_in_place_of_song_2(
            &alex,
            &[("Song.als", "set 2"), ("Samples/kick.wav", "kick 2")],
        );
    })
    .await;

    assert!(
        matches!(compared, Err(VersionsError::ChangedSinceCompared(ref f)) if f == "Song 2"),
        "{compared:?}"
    );
    let after = status(&alex, v1.project).await;
    assert!(
        matches!(after, Err(VersionsError::FolderNotFound(ref f)) if f == "Song"),
        "{after:?}"
    );
}

#[tokio::test]
async fn a_stop_once_the_claim_has_read_the_folder_takes_no_folder() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let v1 = song_renamed_settled(&alex).await;

    let stop = Arc::new(AtomicBool::new(false));
    let stopping = stop.clone();
    let compared = compare_with_claim_read(&alex, v1.project, stop, move || {
        stopping.store(true, std::sync::atomic::Ordering::Relaxed);
    })
    .await;

    assert!(
        matches!(compared, Err(VersionsError::Cancelled)),
        "{compared:?}"
    );
    let after = status(&alex, v1.project).await;
    assert!(
        matches!(after, Err(VersionsError::FolderNotFound(ref f)) if f == "Song"),
        "{after:?}"
    );
}

#[tokio::test]
async fn a_folder_put_in_place_of_one_read_before_is_never_vouched_for_by_saved_hashes() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let v1 = add_song(&alex).await;
    for path in ["Song/Song.als", "Song/Samples/kick.wav"] {
        age(&alex, path);
    }
    status(&alex, v1.project).await.unwrap();
    std::fs::rename(alex.root().join("Song"), alex.root().join("Song 2")).unwrap();
    drop(alex.working_copy(v1.project).await.unwrap());
    write(&alex, "Song 2/extra.txt", "extra");
    compare_renamed(&alex, v1.project, "Song 2", None, false)
        .await
        .unwrap();

    put_in_place_of_song_2(
        &alex,
        &[("Song.als", "set 2"), ("Samples/kick.wav", "kick 2")],
    );
    let compared = compare_renamed(&alex, v1.project, "Song 2", None, false).await;

    let compared = compared.unwrap();
    assert!(!compared.reconnected);
    assert_eq!(compared.plan.conflicts.len(), 2, "{compared:?}");
}

/// Compares "Song 2" for the project of `register`, running `meanwhile` once the claim has read
/// the folder again.
async fn compare_with_claim_read(
    register: &Register,
    project: ProjectId,
    stop: Arc<AtomicBool>,
    meanwhile: impl FnOnce() + 'static,
) -> Result<FolderComparison> {
    CLAIM_READ.set(Some(Box::new(meanwhile)));
    let mut copy = register.working_copy(project).await?;
    let (rules, choices) = (IgnoreRules::default(), Choices::new());
    let compared = (copy.compare_renamed("Song 2", &choices, None, &rules, &|_| {}, stop)).await;
    CLAIM_READ.set(None);
    Ok(compared?.comparison().clone())
}

#[tokio::test]
async fn a_folder_moved_away_while_the_claim_reads_it_is_not_taken() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let v1 = song_renamed_settled(&alex).await;
    let root = alex.root().to_path_buf();

    let stop = Arc::new(AtomicBool::new(false));
    let compared = compare_with_claim_read(&alex, v1.project, stop, move || {
        std::fs::rename(root.join("Song 2"), root.join("Song 3")).unwrap();
        std::fs::create_dir_all(root.join("Song 2")).unwrap();
        std::fs::write(root.join("Song 2/notes.txt"), "someone else's").unwrap();
    })
    .await;

    assert!(
        matches!(compared, Err(VersionsError::ChangedSinceCompared(ref f)) if f == "Song 2"),
        "{compared:?}"
    );
    let after = status(&alex, v1.project).await;
    assert!(
        matches!(after, Err(VersionsError::FolderNotFound(ref f)) if f == "Song"),
        "{after:?}"
    );
}

#[tokio::test]
async fn a_project_whose_folder_is_back_before_the_claim_keeps_it() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let v1 = song_renamed_settled(&alex).await;
    let root = alex.root().to_path_buf();

    let stop = Arc::new(AtomicBool::new(false));
    let compared = compare_with_claim_read(&alex, v1.project, stop, move || {
        std::fs::create_dir_all(root.join("Song")).unwrap();
        std::fs::write(root.join("Song/notes.txt"), "notes").unwrap();
    })
    .await;

    assert!(
        matches!(compared, Err(VersionsError::FolderNotMissing)),
        "{compared:?}"
    );
    let after = status(&alex, v1.project).await;
    assert!(
        matches!(after, Err(VersionsError::FolderReturned(ref f)) if f == "Song"),
        "{after:?}"
    );
}

#[cfg(not(windows))]
#[tokio::test]
async fn a_comparison_that_is_blocked_keeps_no_folder_open() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let v1 = song_gone(&alex).await;
    write(&alex, "Song 2/what?.wav", "take");

    let compared = compare_renamed(&alex, v1.project, "Song 2", None, false).await;

    assert!(
        matches!(compared, Err(VersionsError::Blocked(_))),
        "{compared:?}"
    );
    assert!(!compared_read(&alex));
}

#[tokio::test]
async fn files_brought_back_are_written_even_into_a_folder_as_it_was_last_read() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let v1 = add_song(&alex).await;
    std::fs::remove_file(alex.root().join("Song/Samples/kick.wav")).unwrap();
    status(&alex, v1.project).await.unwrap();
    std::fs::rename(alex.root().join("Song"), alex.root().join("Song 2")).unwrap();
    drop(alex.working_copy(v1.project).await.unwrap());

    let mut copy = alex.working_copy(v1.project).await.unwrap();
    let (rules, choices, stop) = (IgnoreRules::default(), Choices::new(), Arc::default());
    let absent = Some(AbsentAnswer {
        choice: Absent::BringBack,
        shown: BTreeSet::from([rel("Samples/kick.wav")]),
    });
    let plan = copy.compare_renamed("Song 2", &choices, absent, &rules, &|_| {}, stop);
    let plan = plan.await.unwrap();
    assert!(!plan.comparison().reconnected);
    copy.use_folder(plan, &no_progress).await.unwrap();
    drop(copy);

    let kick = std::fs::read_to_string(alex.root().join("Song 2/Samples/kick.wav"));
    assert_eq!(kick.unwrap(), "kick 1");
    let status = status(&alex, v1.project).await.unwrap();
    assert_eq!(status.state, ProjectState::UpToDate);
}

#[tokio::test]
async fn a_folder_replaced_while_its_claim_waits_is_not_taken() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let v1 = song_renamed_settled(&alex).await;
    let root = alex.root().to_path_buf();

    let stop = Arc::new(AtomicBool::new(false));
    let compared = compare_while_claims_wait(&alex, v1.project, stop, || {
        std::fs::rename(root.join("Song 2"), root.join("Song 3")).unwrap();
        std::fs::create_dir_all(root.join("Song 2")).unwrap();
        std::fs::write(root.join("Song 2/notes.txt"), "someone else's").unwrap();
    })
    .await;

    assert!(
        matches!(compared, Err(VersionsError::ChangedSinceCompared(ref f)) if f == "Song 2"),
        "{compared:?}"
    );
    let after = status(&alex, v1.project).await;
    assert!(
        matches!(after, Err(VersionsError::FolderNotFound(ref f)) if f == "Song"),
        "{after:?}"
    );
}

#[tokio::test]
async fn a_stop_while_the_claim_waits_takes_no_folder() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let v1 = song_renamed_settled(&alex).await;

    let stop = Arc::new(AtomicBool::new(false));
    let stopping = stop.clone();
    let compared = compare_while_claims_wait(&alex, v1.project, stop, move || {
        stopping.store(true, std::sync::atomic::Ordering::Relaxed);
    })
    .await;

    assert!(
        matches!(compared, Err(VersionsError::Cancelled)),
        "{compared:?}"
    );
    let after = status(&alex, v1.project).await;
    assert!(
        matches!(after, Err(VersionsError::FolderNotFound(ref f)) if f == "Song"),
        "{after:?}"
    );
}

#[tokio::test]
async fn a_folder_already_claimed_by_an_unfinished_use_is_compared_again() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let v1 = song_gone(&alex).await;
    std::fs::remove_file(alex.root().join("Song 2/Samples/kick.wav")).unwrap();
    // As a use of "Song 2" leaves the record when it stops after claiming the folder.
    let mut copy = alex.working_copy(v1.project).await.unwrap();
    let state = copy.state.as_mut().unwrap();
    (state.folder, state.gone) = ("Song 2".to_owned(), true);
    copy.save().await.unwrap();
    drop(copy);

    let compared = compare_renamed(&alex, v1.project, "Song 2", None, false).await;

    let compared = compared.unwrap();
    assert!(compared.returned);
    assert_eq!(compared.only_shared, [entry("Samples/kick.wav", "kick 1")]);
}
