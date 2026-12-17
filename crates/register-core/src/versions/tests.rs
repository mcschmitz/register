use std::sync::Arc;
use std::time::Duration;

use object_store::ObjectStoreExt;
use object_store::memory::InMemory;
use tempfile::TempDir;
use ulid::Ulid;

use super::*;
use crate::access::LOCAL_DIR;
use crate::model::{ContentHash, MemberId, TrashRetention};
use crate::scan::IgnoreRules;
use crate::scan::{Scan, ScanCache};
use crate::store::{Transferred, keys};
use crate::timestamp::Timestamp;

pub(super) fn no_progress(_: Transferred) {}

pub(super) fn member(name: &str, store: &RemoteStore) -> (TempDir, Register) {
    let root = tempfile::tempdir().unwrap();
    let author = Author {
        id: MemberId(Ulid::new()),
        name: name.into(),
    };
    let register = Register::new(root.path(), store.clone(), author);
    (root, register)
}

pub(super) fn write(register: &Register, path: &str, content: &str) {
    let native = register.root().join(path);
    std::fs::create_dir_all(native.parent().unwrap()).unwrap();
    std::fs::write(native, content).unwrap();
}

pub(super) fn rel(path: &str) -> RelPath {
    RelPath::new(path).unwrap()
}

pub(super) fn entry(path: &str, content: &str) -> FileEntry {
    FileEntry {
        path: rel(path),
        size: content.len() as u64,
        hash: ContentHash::of(content.as_bytes()),
    }
}

pub(super) fn paths(entries: &[FileEntry]) -> Vec<&str> {
    entries.iter().map(|e| e.path.as_str()).collect()
}

pub(super) async fn add_song(register: &Register) -> Version {
    write(register, "Song/Song.als", "set 1");
    write(register, "Song/Samples/kick.wav", "kick 1");
    register
        .add_project("Song", "first", &IgnoreRules::default(), &no_progress)
        .await
        .unwrap()
}

/// Puts version 1 of the Song project in `register`, as a download would.
pub(super) async fn check_out_song(register: &Register, v1: &Version) -> WorkingCopy {
    write(register, "Song/Song.als", "set 1");
    write(register, "Song/Samples/kick.wav", "kick 1");
    let mut copy = register.working_copy(v1.project).await.unwrap();
    copy.set_checked_out("Song", v1.clone()).await.unwrap();
    copy
}

pub(super) async fn publish(
    register: &Register,
    project: ProjectId,
    message: &str,
) -> PublishOutcome {
    let mut copy = register.working_copy(project).await.unwrap();
    copy.publish(message, None, &IgnoreRules::default(), &no_progress)
        .await
        .unwrap()
}

#[tokio::test]
async fn racing_publishes_create_one_version_and_the_other_keeps_its_changes() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let rules = IgnoreRules::default();
    let v1 = add_song(&alex).await;
    let mut bos_copy = check_out_song(&bo, &v1).await;
    let mut alexs_copy = alex.working_copy(v1.project).await.unwrap();
    write(&alex, "Song/Song.als", "set 2 by Alex");
    write(&bo, "Song/Samples/kick.wav", "kick 2 by Bo");

    let alexs = alexs_copy.prepare("Alex", None, &rules, &no_progress);
    let alexs = alexs.await.unwrap().unwrap();
    let bos = bos_copy.prepare("Bo", None, &rules, &no_progress);
    let bos = bos.await.unwrap().unwrap();
    let alex_outcome = alexs_copy.commit(alexs.clone()).await.unwrap();
    let bo_outcome = bos_copy.commit(bos).await.unwrap();

    assert_eq!(alex_outcome, PublishOutcome::Published(alexs.clone()));
    assert_eq!(bo_outcome, PublishOutcome::SomeonePublishedFirst);
    assert_eq!(alex.read_version(v1.project, 2).await.unwrap(), alexs);
    drop(bos_copy);
    let mut bos_copy = bo.working_copy(v1.project).await.unwrap();
    assert_eq!(bos_copy.checked_out(), Some(&v1));
    let status = bos_copy.status(&rules).await.unwrap();
    assert_eq!(status.state, ProjectState::LocalChangesAndNewerVersion);
    assert_eq!(
        status.changes.modified,
        [entry("Samples/kick.wav", "kick 2 by Bo")]
    );
}

#[tokio::test]
async fn publishing_from_an_older_version_uploads_nothing() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let v1 = add_song(&alex).await;
    let mut bos_copy = check_out_song(&bo, &v1).await;
    write(&alex, "Song/Song.als", "set 2");
    publish(&alex, v1.project, "Alex").await;
    write(&bo, "Song/Song.als", "set 2 by Bo");

    let outcome = bos_copy
        .publish("Bo", None, &IgnoreRules::default(), &no_progress)
        .await
        .unwrap();

    assert_eq!(outcome, PublishOutcome::SomeonePublishedFirst);
    let bos_content = keys::blob(v1.project, &ContentHash::of(b"set 2 by Bo"));
    assert!(!store.exists(&bos_content).await.unwrap());
}

#[tokio::test]
async fn create_reported_as_existing_counts_when_the_stored_record_is_this_one() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let version = alex.new_version(ProjectId(Ulid::new()), 1, "Song".into(), "", Vec::new());

    assert!(alex.create_version(&version).await.unwrap());
    assert!(alex.create_version(&version).await.unwrap());
    let other = Version {
        message: "someone else's".into(),
        ..version
    };
    assert!(!alex.create_version(&other).await.unwrap());
}

#[tokio::test]
async fn interrupted_publish_is_settled_when_the_project_is_next_opened() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let rules = IgnoreRules::default();
    let project = add_song(&alex).await.project;
    let interrupt = |content: &'static str, created: bool| {
        let (alex, rules) = (&alex, &rules);
        async move {
            write(alex, "Song/Song.als", content);
            let mut copy = alex.working_copy(project).await.unwrap();
            let version = copy.prepare(content, None, rules, &no_progress);
            let version = version.await.unwrap().unwrap();
            copy.state.as_mut().unwrap().publishing = Some(version.clone());
            copy.save().await.unwrap();
            if created {
                alex.create_version(&version).await.unwrap();
            }
            version
        }
    };

    let v2 = interrupt("set 2", true).await;
    assert_eq!(
        alex.working_copy(project).await.unwrap().checked_out(),
        Some(&v2)
    );

    interrupt("set 3", false).await;
    assert_eq!(
        alex.working_copy(project).await.unwrap().checked_out(),
        Some(&v2)
    );
    let stored = state::load(alex.root(), project).await.unwrap().unwrap();
    assert_eq!(stored.publishing, None);
}

#[tokio::test]
async fn files_of_the_checked_out_version_stay_listed_when_a_rule_would_ignore_them() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    write(&alex, "Song/take.wav", "take");
    write(&alex, "Song/take.wav.asd", "analysis");
    let v1 = (alex.add_project("Song", "first", &IgnoreRules::default(), &no_progress))
        .await
        .unwrap();
    write(&alex, "Song/kick.wav.asd", "new analysis");
    let live = IgnoreRules::new(["*.asd"]).unwrap();

    let mut copy = alex.working_copy(v1.project).await.unwrap();
    let status = copy.status(&live).await.unwrap();

    assert_eq!(status.state, ProjectState::UpToDate);
    assert_eq!(status.changes, crate::scan::Diff::default());
}

#[tokio::test]
async fn status_reports_each_local_state() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let rules = IgnoreRules::default();
    let v1 = add_song(&alex).await;
    let mut bos_copy = bo.working_copy(v1.project).await.unwrap();
    let mut alexs_copy = alex.working_copy(v1.project).await.unwrap();

    let bo_state = bos_copy.status(&rules).await.unwrap().state;
    assert_eq!(bo_state, ProjectState::NotDownloaded);
    let alex_state = alexs_copy.status(&rules).await.unwrap().state;
    assert_eq!(alex_state, ProjectState::UpToDate);

    write(&alex, "Song/Song.als", "set 2 draft");
    let alex_state = alexs_copy.status(&rules).await.unwrap().state;
    assert_eq!(alex_state, ProjectState::LocalChanges);

    drop(bos_copy);
    let mut bos_copy = check_out_song(&bo, &v1).await;
    write(&bo, "Song/Samples/kick.wav", "kick 2");
    bos_copy
        .publish("kick", None, &rules, &no_progress)
        .await
        .unwrap();
    let alex_state = alexs_copy.status(&rules).await.unwrap().state;
    assert_eq!(alex_state, ProjectState::LocalChangesAndNewerVersion);

    write(&alex, "Song/Song.als", "set 1");
    let alex_state = alexs_copy.status(&rules).await.unwrap().state;
    assert_eq!(alex_state, ProjectState::NewerVersion);
}

#[test]
fn files_that_could_not_be_read_are_not_counted_as_removed() {
    let base = [
        entry("Samples/kick.wav", "kick"),
        entry("Samples/snare.wav", "snare"),
        entry("Song.als", "set"),
        entry("old.wav", "old"),
    ];
    let scan = Scan {
        files: Vec::new(),
        problems: vec![
            Problem::Link {
                path: rel("Samples"),
            },
            Problem::Unreadable {
                path: rel("Song.als"),
                error: "in use".into(),
            },
        ],
        cache: ScanCache::default(),
    };

    let changes = working_copy::unpublished_changes(&base, &scan);

    assert_eq!(paths(&changes.removed), ["old.wav"]);
}

#[cfg(not(windows))]
#[tokio::test]
async fn publishing_is_refused_while_the_scan_reports_problems() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let project = add_song(&alex).await.project;
    write(&alex, "Song/what?.wav", "take");

    let mut copy = alex.working_copy(project).await.unwrap();
    let error = copy
        .publish("", None, &IgnoreRules::default(), &no_progress)
        .await
        .unwrap_err();

    assert!(matches!(&error, VersionsError::Blocked(problems) if problems.len() == 1));
    assert_eq!(alex.latest(project).await.unwrap(), Some(1));
}

#[tokio::test]
async fn version_whose_record_readers_would_refuse_is_refused_before_any_upload() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let v1 = add_song(&alex).await;
    let v1_size = serde_json::to_vec(&v1).unwrap().len() as u64;
    let (_dir, tight) = member("Alex", &store.clone().with_max_json_size(v1_size));
    let mut copy = check_out_song(&tight, &v1).await;
    write(&tight, "Song/Samples/snare.wav", "snare");

    let error = copy
        .publish("", None, &IgnoreRules::default(), &no_progress)
        .await
        .unwrap_err();

    assert!(
        matches!(error, VersionsError::TooManyFiles { files: 3 }),
        "{error:?}"
    );
    let snare = ContentHash::of(b"snare");
    assert!(!store.exists(&keys::blob(v1.project, &snare)).await.unwrap());
    assert_eq!(tight.latest(v1.project).await.unwrap(), Some(1));
}

#[tokio::test]
async fn note_that_tips_the_record_over_the_limit_is_reported_as_the_note() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let v1 = add_song(&alex).await;
    let room_for_one_more_file = serde_json::to_vec(&v1).unwrap().len() as u64 + 300;
    let (_dir, tight) = member(
        "Alex",
        &store.clone().with_max_json_size(room_for_one_more_file),
    );
    let mut copy = check_out_song(&tight, &v1).await;
    write(&tight, "Song/Samples/snare.wav", "snare");

    let error = copy
        .publish(
            &"x".repeat(1000),
            None,
            &IgnoreRules::default(),
            &no_progress,
        )
        .await
        .unwrap_err();

    assert!(matches!(error, VersionsError::NoteTooLong), "{error:?}");
}

#[tokio::test]
async fn record_that_fits_only_without_any_note_is_reported_as_too_many_files() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let v1 = add_song(&alex).await;
    let version = alex.new_version(v1.project, 2, v1.name.clone(), "x", v1.files.clone());
    let size = serde_json::to_vec(&version).unwrap().len() as u64;
    let (_dir, tight) = member("Alex", &store.clone().with_max_json_size(size - 1));

    let error = tight.check_record_size(&version).unwrap_err();

    assert!(
        matches!(error, VersionsError::TooManyFiles { files: 2 }),
        "{error:?}"
    );
}

#[tokio::test]
async fn publishing_an_unchanged_folder_is_refused() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let project = add_song(&alex).await.project;

    let mut copy = alex.working_copy(project).await.unwrap();
    let error = copy
        .publish("", None, &IgnoreRules::default(), &no_progress)
        .await
        .unwrap_err();

    assert!(matches!(error, VersionsError::NothingToPublish));
}

#[tokio::test]
async fn history_lists_each_version_with_its_changes() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let started = Timestamp::now();
    let project = add_song(&alex).await.project;
    write(&alex, "Song/Song.als", "set 2");
    write(&alex, "Song/vox.wav", "vox");
    std::fs::remove_file(alex.root().join("Song/Samples/kick.wav")).unwrap();
    publish(&alex, project, "vocals").await;

    let history = alex.history(project).await.unwrap();

    let summary: Vec<_> = history
        .iter()
        .map(|entry| {
            let HistoryEntry::Version {
                version,
                published_at,
                changes,
            } = entry
            else {
                panic!("{entry:?}");
            };
            assert!(*published_at >= started && version.author == *alex.author());
            (
                version.number,
                version.message.as_str(),
                paths(&changes.added),
                paths(&changes.modified),
                paths(&changes.removed),
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            (
                1,
                "first",
                vec!["Samples/kick.wav", "Song.als"],
                vec![],
                vec![]
            ),
            (
                2,
                "vocals",
                vec!["vox.wav"],
                vec!["Song.als"],
                vec!["Samples/kick.wav"]
            ),
        ]
    );
}

#[tokio::test]
async fn sharers_count_readable_versions_and_keep_the_latest_name_across_batches() {
    let storage = TempDir::new().unwrap();
    let store = RemoteStore::local(storage.path()).unwrap();
    let (_dir, alex) = member("Alex", &store);
    let project = ProjectId(Ulid::new());
    let last = PARALLEL_TRANSFERS as u64 + 1;
    let start = std::time::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    for number in 1..=last + 2 {
        let mut version = alex.new_version(project, number, "Song".into(), "", Vec::new());
        if number == last {
            version.author.name = "Alexandra".into();
            version.created_at = Timestamp::default();
        } else if number == last + 1 {
            version.format = FORMAT_VERSION + 1;
        } else if number == last + 2 {
            version.deleted = true;
            version.erased = true;
        }
        alex.create_version(&version).await.unwrap();
        let key = keys::version(project, number);
        File::options()
            .write(true)
            .open(storage.path().join(key.as_ref()))
            .unwrap()
            .set_modified(start + Duration::from_secs(number * 2))
            .unwrap();
    }

    let found = sharers(&store).await.unwrap();
    let [sharer] = found.as_slice() else {
        panic!("expected one author")
    };
    assert_eq!(sharer.versions, last as usize);
    assert_eq!(sharer.author.name, "Alexandra");
    assert_eq!(
        Some(sharer.last_shared),
        Timestamp::from_system_time(start + Duration::from_secs(last * 2))
    );
}

#[tokio::test]
async fn history_marks_unreadable_versions_and_keeps_the_others() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let v1 = add_song(&alex).await;
    let damaged = keys::version(v1.project, 2);
    store.create_json(&damaged, &"not a version").await.unwrap();
    let mut files = v1.files.clone();
    files.retain(|file| file.path.as_str() != "Song.als");
    let v3 = alex.new_version(v1.project, 3, "Song".into(), "", files);
    alex.create_version(&v3).await.unwrap();

    let history = alex.history(v1.project).await.unwrap();

    let [
        HistoryEntry::Version { .. },
        HistoryEntry::Unreadable {
            number: 2,
            reason: VersionsError::DamagedVersion { .. },
            ..
        },
        HistoryEntry::Version { changes, .. },
    ] = &history[..]
    else {
        panic!("{history:?}");
    };
    assert_eq!(paths(&changes.removed), ["Song.als"]);
    assert!(changes.added.is_empty() && changes.modified.is_empty());
}

#[tokio::test]
async fn project_with_an_unreadable_latest_version_is_listed_apart() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    add_song(&alex).await;
    write(&alex, "Demo/Demo.als", "demo");
    let demo = alex
        .add_project("Demo", "", &IgnoreRules::default(), &no_progress)
        .await
        .unwrap()
        .project;
    let damaged = keys::version(demo, 2);
    store.create_json(&damaged, &"not a version").await.unwrap();

    let list = alex.projects().await.unwrap();

    let names: Vec<_> = list.projects.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Song"]);
    assert!(
        matches!(
            &list.unreadable[..],
            [UnreadableProject {
                id,
                latest: 2,
                reason: VersionsError::DamagedVersion { .. }
            }] if *id == demo
        ),
        "{list:?}"
    );
}

#[tokio::test]
async fn trashed_project_can_be_brought_back_by_any_member() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let v1 = add_song(&alex).await;
    let project = v1.project;

    let PublishOutcome::Published(trashed) = alex
        .trash(project, "done", TrashRetention::DEFAULT)
        .await
        .unwrap()
    else {
        panic!("not trashed");
    };
    assert!(trashed.deleted && trashed.files.is_empty());
    let listed = |latest, trashed| ProjectSummary {
        id: project,
        name: "Song".into(),
        latest,
        trashed,
    };
    assert_eq!(bo.projects().await.unwrap().projects, [listed(2, true)]);
    assert!(matches!(
        alex.trash(project, "", TrashRetention::DEFAULT).await,
        Err(VersionsError::AlreadyInTrash)
    ));

    let PublishOutcome::Published(back) = bo.bring_back(project, "").await.unwrap() else {
        panic!("not brought back");
    };
    assert_eq!((back.restored_from, back.deleted), (Some(1), false));
    assert_eq!(back.files, v1.files);
    assert_eq!(alex.projects().await.unwrap().projects, [listed(3, false)]);
    assert!(matches!(
        bo.bring_back(project, "").await,
        Err(VersionsError::NotInTrash)
    ));
}

#[tokio::test]
async fn bringing_back_a_project_whose_files_were_erased_is_refused() {
    let bucket = Arc::new(InMemory::new());
    let store = RemoteStore::new(bucket.clone(), "").unwrap();
    let (_dir, alex) = member("Alex", &store);
    let v1 = add_song(&alex).await;
    alex.trash(v1.project, "", TrashRetention::DEFAULT)
        .await
        .unwrap();
    let blob = keys::blob(v1.project, &v1.files[0].hash);
    bucket.delete(&blob).await.unwrap();

    let error = alex.bring_back(v1.project, "").await.unwrap_err();

    assert!(matches!(error, VersionsError::MissingContent), "{error:?}");
}

#[tokio::test]
async fn adding_a_folder_whose_name_is_in_use_is_refused() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let rules = IgnoreRules::default();
    add_song(&alex).await;
    write(&bo, "song/Song.als", "Bo's own song");

    let again = alex.add_project("Song", "", &rules, &no_progress).await;
    let same_name = bo.add_project("song", "", &rules, &no_progress).await;

    assert!(matches!(again, Err(VersionsError::AlreadyAProject(_))));
    assert!(matches!(same_name, Err(VersionsError::NameTaken(_))));
}

#[tokio::test]
async fn version_records_are_checked_against_their_key() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let files = vec![entry("a.wav", "a"), entry("b.wav", "b")];
    type Change = fn(&mut Version);
    let cases: [(&str, Change); 11] = [
        ("valid", |_| {}),
        ("other number", |v| v.number = 2),
        ("other project", |v| v.project = ProjectId(Ulid::new())),
        ("unsorted files", |v| v.files.reverse()),
        ("duplicate path", |v| {
            v.files[1].path = v.files[0].path.clone()
        }),
        ("name outside the register", |v| v.name = "..".into()),
        ("Windows short name of .register", |v| {
            v.name = "REGIST~1".into()
        }),
        ("HFS+ ignores a character of", |v| {
            v.name = ".reg\u{200c}ister".into()
        }),
        ("letter that folds to .register", |v| {
            v.name = ".regi\u{17f}ter".into()
        }),
        ("deleted with files", |v| v.deleted = true),
        ("newer format", |v| v.format = FORMAT_VERSION + 1),
    ];

    for (case, change) in cases {
        let project = ProjectId(Ulid::new());
        let mut version = alex.new_version(project, 1, "Song".into(), "", files.clone());
        change(&mut version);
        store
            .create_json(&keys::version(project, 1), &version)
            .await
            .unwrap();

        let read = alex.read_version(project, 1).await;

        match read {
            Ok(_) => assert_eq!(case, "valid"),
            Err(VersionsError::DamagedVersion { .. } | VersionsError::UnsupportedFormat { .. }) => {
                assert_ne!(case, "valid");
            }
            Err(other) => panic!("{case}: {other:?}"),
        }
    }
}

#[tokio::test]
async fn a_local_record_whose_folder_is_not_a_project_folder_is_damaged() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let v1 = add_song(&alex).await;
    let record =
        (alex.root().join(LOCAL_DIR).join("projects")).join(format!("{}.json", v1.project));
    let saved = std::fs::read(&record).unwrap();
    let outside = tempfile::tempdir().unwrap();
    let mut state: serde_json::Value = serde_json::from_slice(&saved).unwrap();
    state["folder"] = outside.path().to_str().unwrap().into();
    std::fs::write(&record, state.to_string()).unwrap();

    let elsewhere = alex.working_copy(v1.project).await;

    assert!(
        matches!(elsewhere, Err(VersionsError::DamagedState(_))),
        "{elsewhere:?}"
    );

    // A name no rule knows that the file system resolves to Register's own folder.
    #[cfg(unix)]
    {
        std::fs::write(&record, &saved).unwrap();
        let song = alex.root().join("Song");
        std::fs::remove_dir_all(&song).unwrap();
        std::os::unix::fs::symlink(alex.root().join(LOCAL_DIR), &song).unwrap();

        let own_folder = alex.working_copy(v1.project).await;

        assert!(
            matches!(own_folder, Err(VersionsError::DamagedState(_))),
            "{own_folder:?}"
        );
    }
}

#[tokio::test]
async fn another_process_on_the_register_waits_for_a_project_in_use() {
    let store = RemoteStore::in_memory();
    let (dir, alex) = member("Alex", &store);
    let v1 = add_song(&alex).await;
    let other_process = Register::new(dir.path(), store.clone(), alex.author().clone());
    let in_use = alex.working_copy(v1.project).await.unwrap();

    let while_in_use = tokio::time::timeout(
        Duration::from_millis(200),
        other_process.working_copy(v1.project),
    )
    .await;
    drop(in_use);
    let afterwards = tokio::time::timeout(
        Duration::from_secs(10),
        other_process.working_copy(v1.project),
    )
    .await;

    assert!(while_in_use.is_err());
    assert!(afterwards.is_ok_and(|copy| copy.is_ok()));
}
