use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use futures::FutureExt;
use ulid::Ulid;

use super::operation_tests::{backed_up, expect, project_files, publish_files, today};
use crate::model::ContentHash;
use crate::scan::{Diff, IgnoreRules};
use crate::store::keys;
use crate::versions::applying::CRASH_AFTER;
use crate::versions::tests::{entry, member, no_progress, rel, write};
use crate::versions::*;

const SHARED: [(&str, &str); 3] = [
    ("Song.als", "set 1"),
    ("Samples/kick.wav", "kick"),
    ("Samples/snare.wav", "snare"),
];

fn put(register: &Register, files: &[(&str, &str)]) {
    for (path, content) in files {
        write(register, &format!("Song/{path}"), content);
    }
}

async fn compare(copy: &mut WorkingCopy, choices: &Choices) -> Result<FolderPlan> {
    let stop = Arc::new(AtomicBool::new(false));
    (copy.compare_folder(None, choices, None, &IgnoreRules::default(), &|_| {}, stop)).await
}

#[tokio::test]
async fn folder_gets_the_files_only_shared_and_keeps_its_own_as_unshared_changes() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let project = ProjectId(Ulid::new());
    let v1 = publish_files(&alex, project, 1, &SHARED).await;
    put(
        &bo,
        &[
            ("Song.als", "set by Bo"),
            ("Samples/kick.wav", "kick"),
            ("extra.wav", "Bo's take"),
        ],
    );
    let rules = IgnoreRules::default();

    let mut copy = bo.working_copy(project).await.unwrap();
    let folder = compare(&mut copy, &Choices::new()).await.unwrap();
    let comparison = folder.comparison().clone();
    let applied = copy.use_folder(folder, &no_progress).await.unwrap();

    let copy_name = format!("Song (conflict, Bo, {}).als", today());
    assert_eq!(comparison.same, [entry("Samples/kick.wav", "kick")]);
    assert_eq!(comparison.only_here, [entry("extra.wav", "Bo's take")]);
    assert_eq!(
        comparison.plan.changes,
        Diff {
            added: vec![entry("Samples/snare.wav", "snare")],
            modified: vec![entry("Song.als", "set 1")],
            removed: Vec::new(),
        }
    );
    assert_eq!(paths_of(&comparison.plan.conflicts), ["Song.als"]);
    assert!(comparison.in_common);
    assert_eq!(applied.version, v1);
    assert!(applied.backup.is_none());
    assert_eq!(
        project_files(&bo),
        expect(&[
            ("Samples/kick.wav", "kick"),
            ("Samples/snare.wav", "snare"),
            ("Song.als", "set 1"),
            (&copy_name, "set by Bo"),
            ("extra.wav", "Bo's take"),
        ])
    );
    let status = copy.status(&rules).await.unwrap();
    assert_eq!(status.state, ProjectState::LocalChanges);
    assert_eq!(status.checked_out, Some(1));
    assert_eq!(
        status.changes,
        Diff {
            added: vec![
                entry(&copy_name, "set by Bo"),
                entry("extra.wav", "Bo's take")
            ],
            ..Diff::default()
        }
    );
}

#[tokio::test]
async fn content_already_in_the_folder_is_not_downloaded_under_any_name() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let project = ProjectId(Ulid::new());
    publish_files(&alex, project, 1, &SHARED).await;
    put(
        &bo,
        &[
            ("Song.als", "set 1"),
            ("old/kick copy.wav", "kick"),
            ("old/snare.wav", "snare"),
        ],
    );
    for content in ["set 1", "kick", "snare"] {
        let key = keys::blob(project, &ContentHash::of(content.as_bytes()));
        store.delete(&key).await.unwrap();
    }

    let mut copy = bo.working_copy(project).await.unwrap();
    let folder = compare(&mut copy, &Choices::new()).await.unwrap();
    assert_eq!(folder.comparison().download, (0, 0));
    copy.use_folder(folder, &no_progress).await.unwrap();

    assert_eq!(
        project_files(&bo),
        expect(&[
            ("Samples/kick.wav", "kick"),
            ("Samples/snare.wav", "snare"),
            ("Song.als", "set 1"),
            ("old/kick copy.wav", "kick"),
            ("old/snare.wav", "snare"),
        ])
    );
}

#[tokio::test]
async fn differing_files_are_settled_as_chosen_and_a_replaced_one_is_backed_up() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let project = ProjectId(Ulid::new());
    let shared = [("A.als", "a by Alex"), ("B.als", "b by Alex")];
    publish_files(&alex, project, 1, &shared).await;
    put(&bo, &[("A.als", "a by Bo"), ("B.als", "b by Bo")]);
    let choices = Choices::from([
        (rel("A.als"), Choice::KeepMine),
        (rel("B.als"), Choice::TakeTheirs),
    ]);

    let mut copy = bo.working_copy(project).await.unwrap();
    let folder = compare(&mut copy, &choices).await.unwrap();
    let applied = copy.use_folder(folder, &no_progress).await.unwrap();

    assert_eq!(
        project_files(&bo),
        expect(&[("A.als", "a by Bo"), ("B.als", "b by Alex")])
    );
    assert!(applied.backup.is_some());
    assert_eq!(backed_up(&bo), ["b by Bo"]);
    let status = copy.status(&IgnoreRules::default()).await.unwrap();
    assert_eq!(status.changes.modified, [entry("A.als", "a by Bo")]);
}

#[tokio::test]
async fn a_choice_for_a_file_that_does_not_differ_is_refused() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let project = ProjectId(Ulid::new());
    publish_files(&alex, project, 1, &SHARED).await;
    put(
        &bo,
        &[("Song.als", "set by Bo"), ("Samples/kick.wav", "kick")],
    );
    let before = project_files(&bo);
    let choices = Choices::from([(rel("Samples/kick.wav"), Choice::TakeTheirs)]);

    let mut copy = bo.working_copy(project).await.unwrap();
    let compared = compare(&mut copy, &choices).await;

    assert!(
        matches!(compared, Err(VersionsError::NotCompared(path)) if path == rel("Samples/kick.wav"))
    );
    assert_eq!(project_files(&bo), before);
}

#[tokio::test]
async fn interrupted_use_of_a_folder_loses_nothing_and_finishes_when_compared_again() {
    let mine = [
        ("Song.als", "set by Bo"),
        ("Samples/kick.wav", "kick"),
        ("extra.wav", "Bo's take"),
    ];
    let copy_name = format!("Song (conflict, Bo, {}).als", today());
    let expected = expect(&[
        ("Samples/kick.wav", "kick"),
        ("Samples/snare.wav", "snare"),
        ("Song.als", "set 1"),
        (&copy_name, "set by Bo"),
        ("extra.wav", "Bo's take"),
    ]);

    let mut crash_after = 0;
    loop {
        let store = RemoteStore::in_memory();
        let (_alex_dir, alex) = member("Alex", &store);
        let (_bo_dir, bo) = member("Bo", &store);
        let project = ProjectId(Ulid::new());
        let v1 = publish_files(&alex, project, 1, &SHARED).await;
        put(&bo, &mine);

        let mut copy = bo.working_copy(project).await.unwrap();
        let folder = compare(&mut copy, &Choices::new()).await.unwrap();
        CRASH_AFTER.set(Some(crash_after));
        let first = AssertUnwindSafe(copy.use_folder(folder, &no_progress))
            .catch_unwind()
            .await;
        CRASH_AFTER.set(None);
        if let Ok(done) = first {
            done.unwrap();
            assert_eq!(project_files(&bo), expected);
            break;
        }
        drop(copy);
        let mut copy = bo.working_copy(project).await.unwrap();
        assert_eq!(copy.checked_out(), None, "after step {crash_after}");
        let all: Vec<_> = (project_files(&bo).into_values())
            .chain(backed_up(&bo))
            .collect();
        for (_, content) in mine {
            assert!(
                all.contains(&content.to_owned()),
                "after step {crash_after}"
            );
        }
        let folder = compare(&mut copy, &Choices::new()).await.unwrap();
        copy.use_folder(folder, &no_progress).await.unwrap();
        assert_eq!(project_files(&bo), expected, "after step {crash_after}");
        assert_eq!(copy.checked_out(), Some(&v1));
        crash_after += 1;
    }
    assert!(crash_after >= 5, "only {crash_after} steps");
}

#[tokio::test]
async fn stopped_comparison_changes_nothing() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let project = ProjectId(Ulid::new());
    publish_files(&alex, project, 1, &SHARED).await;
    put(&bo, &[("Song.als", "set by Bo")]);
    let before = project_files(&bo);

    let mut copy = bo.working_copy(project).await.unwrap();
    let stop = Arc::new(AtomicBool::new(true));
    let compared = (copy.compare_folder(
        None,
        &Choices::new(),
        None,
        &IgnoreRules::default(),
        &|_| {},
        stop,
    ))
    .await;

    assert!(matches!(compared, Err(VersionsError::Cancelled)));
    assert_eq!(project_files(&bo), before);
    assert_eq!(copy.checked_out(), None);
}

#[cfg(not(windows))]
#[tokio::test]
async fn files_that_could_not_be_shared_block_the_comparison() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let project = ProjectId(Ulid::new());
    publish_files(&alex, project, 1, &SHARED).await;
    put(&bo, &[("Song.als", "set by Bo"), ("what?.wav", "take")]);

    let mut copy = bo.working_copy(project).await.unwrap();
    let compared = compare(&mut copy, &Choices::new()).await;

    assert!(matches!(&compared, Err(VersionsError::Blocked(problems)) if problems.len() == 1));
}

#[tokio::test]
async fn names_that_differ_only_by_case_from_the_shared_ones_block_and_change_nothing() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let project = ProjectId(Ulid::new());
    publish_files(&alex, project, 1, &SHARED).await;
    put(&bo, &[("song.als", "set 1"), ("samples/kick.wav", "kick")]);
    let before = project_files(&bo);

    let mut copy = bo.working_copy(project).await.unwrap();
    let compared = compare(&mut copy, &Choices::new()).await;

    let Err(VersionsError::Blocked(problems)) = compared else {
        panic!("{:?}", compared.map(|plan| plan.comparison().clone()));
    };
    assert_eq!(
        problems,
        [
            Problem::NameClash {
                paths: vec![rel("Samples"), rel("samples")]
            },
            Problem::NameClash {
                paths: vec![rel("Song.als"), rel("song.als")]
            },
        ]
    );
    assert_eq!(project_files(&bo), before);
}

#[tokio::test]
async fn files_read_by_the_comparison_are_not_read_again() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let project = ProjectId(Ulid::new());
    publish_files(&alex, project, 1, &SHARED).await;
    put(&bo, &[("extra.wav", "Bo's take")]);
    let native = bo.root().join("Song/extra.wav");
    let modified = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
    std::fs::File::options()
        .write(true)
        .open(&native)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    let mut copy = bo.working_copy(project).await.unwrap();
    compare(&mut copy, &Choices::new()).await.unwrap();

    // Same size and time: only reading the file could tell.
    std::fs::write(&native, "Bo's tak2").unwrap();
    let file = std::fs::File::options().write(true).open(&native).unwrap();
    file.set_modified(modified).unwrap();
    drop(file);
    let folder = compare(&mut copy, &Choices::new()).await.unwrap();
    copy.use_folder(folder, &no_progress).await.unwrap();

    let scan = copy.scan(&IgnoreRules::default()).await.unwrap();
    assert!(scan.files.contains(&entry("extra.wav", "Bo's take")));
}

fn paths_of(conflicts: &[Conflict]) -> Vec<&str> {
    conflicts.iter().map(|c| c.path.as_str()).collect()
}

#[tokio::test]
async fn identical_folder_ends_as_a_download_leaves_it() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let (_carol_dir, carol) = member("Carol", &store);
    let project = ProjectId(Ulid::new());
    let v1 = publish_files(&alex, project, 1, &SHARED).await;
    put(&bo, &SHARED);
    put(&carol, &SHARED);
    let rules = IgnoreRules::default();

    let mut bos = bo.working_copy(project).await.unwrap();
    let folder = compare(&mut bos, &Choices::new()).await.unwrap();
    let used = bos.use_folder(folder, &no_progress).await.unwrap();
    let mut carols = carol.working_copy(project).await.unwrap();
    let downloaded = carols.download(&rules, &no_progress).await.unwrap();

    assert_eq!(used.version, v1);
    assert_eq!(used.plan, downloaded.plan);
    assert!(used.backup.is_none() && downloaded.backup.is_none());
    assert_eq!(project_files(&bo), project_files(&carol));
    assert_eq!(bos.checked_out(), carols.checked_out());
    assert_eq!(
        bos.folder().unwrap().file_name(),
        carols.folder().unwrap().file_name()
    );
    assert_eq!(
        bos.status(&rules).await.unwrap().state,
        ProjectState::UpToDate
    );
    assert_eq!(backed_up(&bo), backed_up(&carol));
}

#[tokio::test]
async fn a_name_that_differs_only_by_case_from_a_shared_file_a_rule_ignores_blocks() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let project = ProjectId(Ulid::new());
    publish_files(&alex, project, 1, &[("take.wav.asd", "Alex's analysis")]).await;
    put(
        &bo,
        &[("Song.als", "set by Bo"), ("Take.wav.asd", "Bo's analysis")],
    );
    let before = project_files(&bo);
    let live = IgnoreRules::new(["*.asd"]).unwrap();

    let mut copy = bo.working_copy(project).await.unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let compared = (copy.compare_folder(None, &Choices::new(), None, &live, &|_| {}, stop)).await;

    let Err(VersionsError::Blocked(problems)) = compared else {
        panic!("{:?}", compared.map(|plan| plan.comparison().clone()));
    };
    assert_eq!(
        problems,
        [Problem::NameClash {
            paths: vec![rel("Take.wav.asd"), rel("take.wav.asd")]
        }]
    );
    assert_eq!(project_files(&bo), before);
}

#[tokio::test]
async fn a_copy_kept_under_a_name_a_rule_ignores_stays_listed_after_an_interruption() {
    let live = IgnoreRules::new(["*.asd"]).unwrap();
    let copy_name = format!("take.wav (conflict, Bo, {}).asd", today());
    let mut crash_after = 0;
    loop {
        let store = RemoteStore::in_memory();
        let (_alex_dir, alex) = member("Alex", &store);
        let (_bo_dir, bo) = member("Bo", &store);
        let project = ProjectId(Ulid::new());
        publish_files(&alex, project, 1, &[("take.wav.asd", "Alex's analysis")]).await;
        put(
            &bo,
            &[("Song.als", "set by Bo"), ("take.wav.asd", "Bo's analysis")],
        );
        let use_folder = async |copy: &mut WorkingCopy| {
            let stop = Arc::new(AtomicBool::new(false));
            let plan =
                (copy.compare_folder(None, &Choices::new(), None, &live, &|_| {}, stop)).await;
            copy.use_folder(plan.unwrap(), &no_progress).await
        };

        let mut copy = bo.working_copy(project).await.unwrap();
        CRASH_AFTER.set(Some(crash_after));
        let first = AssertUnwindSafe(use_folder(&mut copy)).catch_unwind().await;
        CRASH_AFTER.set(None);
        let finished = first.is_ok();
        drop(copy);
        let mut copy = bo.working_copy(project).await.unwrap();
        if !finished {
            use_folder(&mut copy).await.unwrap();
        }

        let added = copy.status(&live).await.unwrap().changes.added;
        assert_eq!(
            added,
            [
                entry("Song.als", "set by Bo"),
                entry(&copy_name, "Bo's analysis")
            ],
            "after step {crash_after}"
        );
        if finished {
            break;
        }
        crash_after += 1;
    }
    assert!(crash_after >= 3, "only {crash_after} steps");
}

#[tokio::test]
async fn an_interrupted_use_claims_no_folder_name() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let first = ProjectId(Ulid::new());
    publish_files(&alex, first, 1, &[("Song.als", "Alex's set")]).await;
    put(&bo, &[("Song.als", "Bo's set")]);
    let mut copy = bo.working_copy(first).await.unwrap();
    let folder = compare(&mut copy, &Choices::new()).await.unwrap();
    CRASH_AFTER.set(Some(0));
    let used = AssertUnwindSafe(copy.use_folder(folder, &no_progress))
        .catch_unwind()
        .await;
    CRASH_AFTER.set(None);
    assert!(used.is_err());
    drop(copy);
    let root = bo.root();
    std::fs::rename(root.join("Song"), root.join("Old Song")).unwrap();
    let second = ProjectId(Ulid::new());
    publish_files(&alex, second, 1, &[("Song.als", "a new song")]).await;

    let mut copy = bo.working_copy(second).await.unwrap();
    copy.download(&IgnoreRules::default(), &no_progress)
        .await
        .unwrap();

    assert_eq!(project_files(&bo), expect(&[("Song.als", "a new song")]));
}
