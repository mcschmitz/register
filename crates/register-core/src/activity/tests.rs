use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime};

use futures::stream::BoxStream;
use object_store::memory::InMemory;
use object_store::path::Path;
use object_store::{
    CopyOptions, GetOptions, GetResult, ListResult, MultipartUpload, ObjectMeta, ObjectStore,
    PutMultipartOptions, PutOptions, PutPayload, PutResult,
};
use tempfile::TempDir;
use ulid::Ulid;

use super::debounce::Debouncer;
use super::events::Listed;
use super::local::{FolderMap, Inspection, inspect};
use super::tracker::{Mine, Tracker, decide};
use super::*;
use crate::model::{ActivityEvent, FORMAT_VERSION};
use crate::model::{ActivityState, Author, DeviceId, MemberId, Version};
use crate::profile::{Ableton, Profile};
use crate::scan::IgnoreRules;
use crate::store::{RemoteStore, Transferred, keys};
use crate::timestamp::Timestamp;
use crate::versions::{Choices, Register};

fn no_progress(_: Transferred) {}

fn member(name: &str, store: &RemoteStore) -> (TempDir, Register) {
    let root = tempfile::tempdir().unwrap();
    let author = Author {
        id: MemberId(Ulid::new()),
        name: name.into(),
    };
    let register = Register::new(root.path(), store.clone(), author);
    (root, register)
}

fn write(register: &Register, path: &str, content: &str) {
    let native = register.root().join(path);
    std::fs::create_dir_all(native.parent().unwrap()).unwrap();
    std::fs::write(native, content).unwrap();
}

fn write_at(register: &Register, path: &str, content: &str, modified: SystemTime) {
    write(register, path, content);
    std::fs::File::options()
        .write(true)
        .open(register.root().join(path))
        .unwrap()
        .set_modified(modified)
        .unwrap();
}

fn an_hour_ago() -> SystemTime {
    SystemTime::now() - Duration::from_secs(3600)
}

async fn add_song(register: &Register) -> Version {
    write_at(register, "Song/Song.als", "set 1", an_hour_ago());
    register
        .add_project("Song", "first", &IgnoreRules::default(), &no_progress)
        .await
        .unwrap()
}

/// A check made once every file has been left alone long enough to be read.
async fn check(tracker: &mut Tracker, project: ProjectId, now: Timestamp) -> Vec<Update> {
    let settle = tracker.settings.settle;
    let later = SystemTime::now() + settle;
    let inspection = inspect(&tracker.register, project, later, settle).await;
    tracker.checked(project, inspection, now).await
}

async fn working_on(store: &RemoteStore, project: ProjectId) -> Vec<String> {
    let activity = read(store, Timestamp::now(), Settings::default().window)
        .await
        .unwrap();
    (activity.projects.get(&project).into_iter().flatten())
        .map(|working| working.member.name.clone())
        .collect()
}

#[test]
fn debouncer_waits_for_quiet_but_not_longer_than_the_max_delay() {
    let second = Duration::from_secs(1);
    let start = Instant::now();
    let mut debouncer = Debouncer::new(3 * second, 10 * second);

    for elapsed in 0..9 {
        debouncer.changed("song", start + elapsed * second);
        assert!(debouncer.take_due(start + elapsed * second).is_empty());
    }
    assert_eq!(debouncer.next_due(), Some(start + 10 * second));
    assert_eq!(debouncer.take_due(start + 10 * second), ["song"]);

    debouncer.changed("song", start + 20 * second);
    assert!(debouncer.take_due(start + 22 * second).is_empty());
    assert_eq!(debouncer.take_due(start + 23 * second), ["song"]);
    assert_eq!(debouncer.next_due(), None);
}

#[test]
fn working_is_repeated_before_the_window_ends_with_the_original_start() {
    let settings = Settings::default();
    let refresh = settings.refresh;
    let start = Timestamp::from_unix(1_796_843_100, 250_000_000).unwrap();
    let mine = Some(Mine {
        since: start,
        written: start,
    });

    let early = start
        .checked_add(refresh - Duration::from_millis(1))
        .unwrap();
    assert_eq!(decide(mine, true, early, &settings), None);
    assert_eq!(
        decide(mine, true, start.checked_add(refresh).unwrap(), &settings),
        Some(ActivityState::Working {
            for_seconds: refresh.as_secs()
        })
    );
}

#[tokio::test]
async fn each_members_latest_event_decides_and_times_come_from_the_storage() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let project = ProjectId(Ulid::new());
    let working = |for_seconds| ActivityState::Working { for_seconds };

    let before = Timestamp::now();
    events::write(&store, project, alex.author(), alex.device(), working(600))
        .await
        .unwrap();
    let after = Timestamp::now();
    events::write(&store, project, bo.author(), bo.device(), working(0))
        .await
        .unwrap();
    events::write(
        &store,
        project,
        bo.author(),
        bo.device(),
        ActivityState::Idle,
    )
    .await
    .unwrap();

    let activity = read(&store, Timestamp::now(), Settings::default().window)
        .await
        .unwrap();
    let [alex_working] = &activity.projects[&project][..] else {
        panic!("only Alex should be working: {activity:?}");
    };
    assert_eq!(&alex_working.member, alex.author());
    let ten_minutes = Duration::from_secs(600);
    assert!(alex_working.since >= before.saturating_sub(ten_minutes + Duration::from_secs(1)));
    assert!(alex_working.since <= after.saturating_sub(ten_minutes));
}

#[test]
fn events_count_from_the_window_edge_and_work_starts_when_the_event_says() {
    let window = Duration::from_secs(600);
    let now = Timestamp::from_unix(1_796_843_100, 250_000_000).unwrap();
    let project = ProjectId(Ulid::new());
    let listed = |name: &str, age: Duration, for_seconds| Listed {
        stored_at: now.saturating_sub(age),
        id: Ulid::new(),
        event: Some(ActivityEvent {
            format: FORMAT_VERSION,
            project,
            member: Author {
                id: MemberId(Ulid::new()),
                name: name.into(),
            },
            device: None,
            state: ActivityState::Working { for_seconds },
        }),
    };
    let at_the_edge = listed("Alex", window, 0);
    let inside = listed("Bo", window - Duration::from_millis(1), 90);

    let activity = events::derive(&[at_the_edge, inside], now, window);

    let [bo] = &activity.projects[&project][..] else {
        panic!("only Bo should be working: {activity:?}");
    };
    assert_eq!(bo.since.to_string(), "2026-12-09T18:53:30.251Z");
}

#[tokio::test]
async fn activity_older_than_the_window_is_ignored() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let project = ProjectId(Ulid::new());
    let window = Settings::default().window;
    events::write(
        &store,
        project,
        alex.author(),
        alex.device(),
        ActivityState::Working { for_seconds: 0 },
    )
    .await
    .unwrap();

    let later = Timestamp::now()
        .checked_add(window + Duration::from_secs(1))
        .unwrap();
    assert_eq!(
        read(&store, later, window).await.unwrap(),
        Activity::default()
    );
}

#[tokio::test]
async fn an_unreadable_event_does_not_hide_the_others() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let project = ProjectId(Ulid::new());
    let forged = serde_json::json!({
        "format": 1,
        "project": project,
        "member": {"id": MemberId(Ulid::new()), "name": "Bo\u{7}"},
        "state": "working",
        "for_seconds": 0,
    });
    store
        .create_json(&keys::activity(Ulid::new()), &forged)
        .await
        .unwrap();
    events::write(
        &store,
        project,
        alex.author(),
        alex.device(),
        ActivityState::Working { for_seconds: 0 },
    )
    .await
    .unwrap();

    let activity = read(&store, Timestamp::now(), Settings::default().window)
        .await
        .unwrap();
    assert_eq!(activity.unreadable, 1);
    assert_eq!(activity.projects[&project].len(), 1);
}

#[tokio::test]
async fn local_changes_open_activity_and_publishing_closes_it() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let project = add_song(&alex).await.project;
    events::write(
        &store,
        project,
        bo.author(),
        bo.device(),
        ActivityState::Working { for_seconds: 0 },
    )
    .await
    .unwrap();
    let mut tracker = Tracker::new(alex.clone(), Settings::default());
    tracker.poll(Timestamp::now()).await;
    check(&mut tracker, project, Timestamp::now()).await;
    assert_eq!(working_on(&store, project).await, ["Bo"]);

    write(&alex, "Song/Song.als", "set 2");
    let updates = check(&mut tracker, project, Timestamp::now()).await;
    let [
        Update::LocalChanges {
            has_changes: true,
            others,
            ..
        },
    ] = &updates[..]
    else {
        panic!("expected local changes: {updates:?}");
    };
    assert_eq!(&others[0].member, bo.author());
    assert_eq!(working_on(&store, project).await, ["Bo", "Alex"]);

    let mut copy = alex.working_copy(project).await.unwrap();
    copy.publish("second", None, &IgnoreRules::default(), &no_progress)
        .await
        .unwrap();
    drop(copy);
    check(&mut tracker, project, Timestamp::now()).await;
    assert_eq!(working_on(&store, project).await, ["Bo"]);
}

#[tokio::test]
async fn a_folder_that_went_missing_closes_activity_and_stays_watched_under_its_name() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let project = add_song(&alex).await.project;
    let mut tracker = Tracker::new(alex.clone(), Settings::default());
    tracker.poll(Timestamp::now()).await;
    write(&alex, "Song/Song.als", "set 2");
    check(&mut tracker, project, Timestamp::now()).await;
    assert_eq!(working_on(&store, project).await, ["Alex"]);

    std::fs::rename(alex.root().join("Song"), alex.root().join("Song 2")).unwrap();
    let updates = check(&mut tracker, project, Timestamp::now()).await;

    assert!(
        matches!(
            &updates[..],
            [Update::LocalChanges {
                has_changes: false,
                ..
            }]
        ),
        "{updates:?}"
    );
    assert_eq!(working_on(&store, project).await, Vec::<String>::new());
    let returned = alex.root().join("Song/Song.als");
    assert_eq!(tracker.folders.project_of(&returned), Some(project));
}

#[tokio::test]
async fn a_folder_without_changes_going_missing_and_coming_back_is_reported_both_times() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let project = add_song(&alex).await.project;
    let mut tracker = Tracker::new(alex.clone(), Settings::default());
    check(&mut tracker, project, Timestamp::now()).await;
    let (song, renamed) = (alex.root().join("Song"), alex.root().join("Song 2"));
    let unchanged = |updates: &[Update]| {
        matches!(
            updates,
            [Update::LocalChanges {
                has_changes: false,
                ..
            }]
        )
    };

    std::fs::rename(&song, &renamed).unwrap();
    let gone = check(&mut tracker, project, Timestamp::now()).await;
    std::fs::rename(&renamed, &song).unwrap();
    let back = check(&mut tracker, project, Timestamp::now()).await;

    assert!(unchanged(&gone), "{gone:?}");
    assert!(unchanged(&back), "{back:?}");
}

#[tokio::test]
async fn a_folder_back_with_other_files_counts_as_unchanged_until_compared() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let project = add_song(&alex).await.project;
    let mut tracker = Tracker::new(alex.clone(), Settings::default());
    tracker.poll(Timestamp::now()).await;
    check(&mut tracker, project, Timestamp::now()).await;
    std::fs::rename(alex.root().join("Song"), alex.root().join("Song 2")).unwrap();
    check(&mut tracker, project, Timestamp::now()).await;

    write_at(&alex, "Song/Song.als", "someone else's", an_hour_ago());
    let back = check(&mut tracker, project, Timestamp::now()).await;

    assert!(
        matches!(
            &back[..],
            [Update::LocalChanges {
                has_changes: false,
                ..
            }]
        ),
        "{back:?}"
    );
    assert_eq!(working_on(&store, project).await, Vec::<String>::new());
    let changed = alex.root().join("Song/Song.als");
    assert_eq!(tracker.folders.project_of(&changed), Some(project));
}

#[tokio::test]
async fn a_project_given_its_folder_under_a_new_name_is_watched_there() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let project = add_song(&alex).await.project;
    let mut tracker = Tracker::new(alex.clone(), Settings::default());
    check(&mut tracker, project, Timestamp::now()).await;
    std::fs::rename(alex.root().join("Song"), alex.root().join("Song 2")).unwrap();
    check(&mut tracker, project, Timestamp::now()).await;

    let mut copy = alex.working_copy(project).await.unwrap();
    let (rules, stop) = (IgnoreRules::default(), Arc::new(AtomicBool::new(false)));
    let choices = Choices::new();
    (copy.compare_renamed("Song 2", &choices, None, &rules, &|_| {}, stop))
        .await
        .unwrap();
    drop(copy);
    check(&mut tracker, project, Timestamp::now()).await;

    let changed = alex.root().join("Song 2/Song.als");
    assert_eq!(tracker.folders.project_of(&changed), Some(project));
}

#[tokio::test]
async fn a_file_being_written_counts_as_changed_without_being_read() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let project = add_song(&alex).await.project;
    let settle = Settings::default().settle;
    let inspect_at = async |now| {
        (inspect(&alex, project, now, settle).await)
            .unwrap()
            .unwrap()
    };
    let before = inspect_at(SystemTime::now()).await;
    assert!(!before.has_changes);

    // The same content saved again: only reading the file could show that nothing changed.
    let saved_at = SystemTime::now() - Duration::from_secs(600);
    write_at(&alex, "Song/Song.als", "set 1", saved_at);
    let writing = inspect_at(saved_at + Duration::from_secs(1)).await;
    assert!(writing.has_changes);
    assert!(!writing.settled);

    let settled = inspect_at(saved_at + settle).await;
    assert!(!settled.has_changes);
    assert!(settled.settled);
}

#[tokio::test]
async fn files_the_app_downloaded_are_not_changes_but_an_edit_right_after_is() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let project = add_song(&alex).await.project;
    let mut tracker = Tracker::new(bo.clone(), Settings::default());
    tracker.poll(Timestamp::now()).await;
    let mut check_now = async || {
        let settle = tracker.settings.settle;
        let inspection = inspect(&bo, project, SystemTime::now(), settle).await;
        tracker.checked(project, inspection, Timestamp::now()).await
    };
    let has_changes = |updates: Vec<Update>| match &updates[..] {
        [Update::LocalChanges { has_changes, .. }] => *has_changes,
        _ => panic!("expected local changes: {updates:?}"),
    };

    let mut copy = bo.working_copy(project).await.unwrap();
    copy.download(&IgnoreRules::default(), &no_progress)
        .await
        .unwrap();
    drop(copy);
    assert!(!has_changes(check_now().await));
    assert!(working_on(&store, project).await.is_empty());

    write(&bo, "Song/Song.als", "set 2");
    assert!(has_changes(check_now().await));
    assert_eq!(working_on(&store, project).await, ["Bo"]);
}

#[tokio::test]
async fn activity_a_crashed_app_left_open_is_closed_after_the_first_poll() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let project = add_song(&alex).await.project;
    events::write(
        &store,
        project,
        alex.author(),
        alex.device(),
        ActivityState::Working { for_seconds: 0 },
    )
    .await
    .unwrap();

    let mut tracker = Tracker::new(alex.clone(), Settings::default());
    check(&mut tracker, project, Timestamp::now()).await;
    assert_eq!(working_on(&store, project).await, ["Alex"]);
    tracker.poll(Timestamp::now()).await;
    assert!(working_on(&store, project).await.is_empty());
}

#[tokio::test]
async fn the_same_member_working_on_another_computer_counts_as_someone_else() {
    let store = RemoteStore::in_memory();
    let (_dir, desk) = member("Alex", &store);
    let project = add_song(&desk).await.project;
    let working = ActivityState::Working { for_seconds: 0 };
    events::write(&store, project, desk.author(), desk.device(), working)
        .await
        .unwrap();
    let laptop = desk.clone().with_device(DeviceId(Ulid::new()));
    let mut tracker = Tracker::new(laptop.clone(), Settings::default());
    tracker.poll(Timestamp::now()).await;
    check(&mut tracker, project, Timestamp::now()).await;

    write(&laptop, "Song/Song.als", "set 2");
    let updates = check(&mut tracker, project, Timestamp::now()).await;

    let [Update::LocalChanges { others, .. }] = &updates[..] else {
        panic!("expected local changes: {updates:?}");
    };
    let others: Vec<_> = others.iter().map(|w| (&w.member, w.device)).collect();
    assert_eq!(others, [(desk.author(), Some(desk.device()))]);
}

#[test]
fn each_device_counts_and_an_older_event_without_one_gives_way() {
    let window = Duration::from_secs(600);
    let now = Timestamp::now();
    let project = ProjectId(Ulid::new());
    let alex = Author {
        id: MemberId(Ulid::new()),
        name: "Alex".into(),
    };
    let event = |age: u64, device: Option<DeviceId>, state| Listed {
        stored_at: now.saturating_sub(Duration::from_secs(age)),
        id: Ulid::new(),
        event: Some(ActivityEvent {
            format: FORMAT_VERSION,
            project,
            member: alex.clone(),
            device,
            state,
        }),
    };
    let working = ActivityState::Working { for_seconds: 0 };
    let (desk, laptop) = (DeviceId(Ulid::new()), DeviceId(Ulid::new()));
    let on_both = [
        event(30, Some(desk), working),
        event(20, Some(laptop), working),
    ];
    // The desk's app before it was updated, then the updated one closing its activity.
    let updated = [
        event(30, None, working),
        event(20, Some(desk), ActivityState::Idle),
    ];
    let still_older_app = [
        event(20, Some(desk), ActivityState::Idle),
        event(10, None, working),
    ];

    let devices = |listed: &[Listed]| -> Vec<Option<DeviceId>> {
        let activity = events::derive(listed, now, window);
        let working = activity.projects.get(&project).into_iter().flatten();
        working.map(|working| working.device).collect()
    };

    assert_eq!(devices(&on_both), [Some(desk), Some(laptop)]);
    assert_eq!(devices(&updated), []);
    assert_eq!(devices(&still_older_app), [None]);
}

#[tokio::test]
async fn a_poll_reports_what_changed_since_the_previous_one() {
    let store = RemoteStore::in_memory();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    let v1 = add_song(&alex).await;
    let project = v1.project;
    write(&bo, "Song/Song.als", "set 1");
    let mut bos_copy = bo.working_copy(project).await.unwrap();
    bos_copy.set_checked_out("Song", v1).await.unwrap();
    drop(bos_copy);
    write(&alex, "Song/Song.als", "set 2");
    let mut alexs_copy = alex.working_copy(project).await.unwrap();
    alexs_copy
        .publish("second", None, &IgnoreRules::default(), &no_progress)
        .await
        .unwrap();
    drop(alexs_copy);

    let mut tracker = Tracker::new(bo.clone(), Settings::default());
    check(&mut tracker, project, Timestamp::now()).await;
    let first = polled(tracker.poll(Timestamp::now()).await);
    assert_eq!(first.latest_changed, [(project, 2)]);
    assert_eq!(
        first.newer_versions,
        [NewerVersion {
            project,
            checked_out: 1,
            latest: 2
        }]
    );
    assert_eq!(
        polled(tracker.poll(Timestamp::now()).await),
        PollReport::default()
    );

    events::write(
        &store,
        project,
        alex.author(),
        alex.device(),
        ActivityState::Working { for_seconds: 0 },
    )
    .await
    .unwrap();
    let third = polled(tracker.poll(Timestamp::now()).await);
    assert_eq!(third.activity_changed.len(), 1);
    assert_eq!(&third.activity_changed[0].1[0].member, alex.author());
}

fn polled(updates: Vec<Update>) -> PollReport {
    match &updates[..] {
        [Update::Polled(report)] => report.clone(),
        _ => panic!("expected only a poll report: {updates:?}"),
    }
}

#[tokio::test]
async fn a_poll_where_nothing_happened_makes_two_list_requests() {
    let counting = Arc::new(Counting::default());
    let store = RemoteStore::new(counting.clone(), "").unwrap();
    let (_alex_dir, alex) = member("Alex", &store);
    let (_bo_dir, bo) = member("Bo", &store);
    for name in ["One", "Two", "Three"] {
        write(&alex, &format!("{name}/{name}.als"), "set");
        let project = alex
            .add_project(name, "first", &IgnoreRules::default(), &no_progress)
            .await
            .unwrap()
            .project;
        events::write(
            &store,
            project,
            alex.author(),
            alex.device(),
            ActivityState::Working { for_seconds: 0 },
        )
        .await
        .unwrap();
    }
    let mut tracker = Tracker::new(bo, Settings::default());
    tracker.poll(Timestamp::now()).await;

    let (lists, reads) = (counting.lists(), counting.reads());
    tracker.poll(Timestamp::now()).await;
    assert_eq!(counting.lists() - lists, 2);
    assert_eq!(counting.reads() - reads, 0);
}

#[test]
fn changes_count_for_the_project_whose_folder_or_state_they_touch() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let project = ProjectId(Ulid::new());
    let mut folders = FolderMap::new(root);
    let inspection = Inspection {
        folder: "Song".into(),
        checked_out: 1,
        has_changes: false,
        settled: true,
        missing: false,
        returned: false,
        rules: Ableton.ignore_rules(),
    };
    folders.set(project, Some(&inspection));
    let at = |path: &str| path.split('/').fold(root.to_path_buf(), |p, c| p.join(c));
    let state_file = format!(".register/projects/{project}.json");

    assert_eq!(
        folders.project_of(&at("Song/Samples/kick.wav")),
        Some(project)
    );
    assert_eq!(folders.project_of(&at("song/Song.als")), Some(project));
    assert_eq!(folders.project_of(&at(&state_file)), Some(project));
    for unrelated in [
        "Song/Samples/kick.wav.asd",
        "Song/Backup/Song [2026-12-09 190500].als",
        "Song/.DS_Store",
        ".register/backups/1/Song/Song.als",
        "Other/file.wav",
    ] {
        assert_eq!(folders.project_of(&at(unrelated)), None, "{unrelated}");
    }
}

#[tokio::test]
async fn a_shared_file_its_profile_ignores_still_counts_as_a_change_in_the_project() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    write_at(&alex, "Song/take.wav.asd", "analysis", an_hour_ago());
    let project = add_song(&alex).await.project;

    let inspection = (inspect(&alex, project, SystemTime::now(), Duration::ZERO).await)
        .unwrap()
        .unwrap();
    let mut folders = FolderMap::new(alex.root());
    folders.set(project, Some(&inspection));

    assert!(!inspection.has_changes);
    let at = |path: &str| {
        path.split('/')
            .fold(alex.root().to_path_buf(), |p, c| p.join(c))
    };
    assert_eq!(folders.project_of(&at("Song/take.wav.asd")), Some(project));
    assert_eq!(folders.project_of(&at("Song/other.wav.asd")), None);
}

#[tokio::test]
async fn the_monitor_reports_changes_made_in_a_project_folder() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    let project = add_song(&alex).await.project;
    let fast = Duration::from_millis(50);
    let settings = Settings {
        quiet: fast,
        max_delay: fast,
        ..Settings::default()
    };
    let (monitor, control) = Monitor::new(alex.clone(), settings);
    let (sender, mut updates) = tokio::sync::mpsc::unbounded_channel();
    let running = tokio::spawn(monitor.run(sender));
    // Folders are rescanned only every few minutes, so the change below has to be noticed by
    // watching.
    assert!(matches!(updates.recv().await, Some(Update::Watching(true))));

    let mut next_local_change = async || loop {
        match updates.recv().await.unwrap() {
            Update::LocalChanges { has_changes, .. } => return has_changes,
            Update::Failed { reason, .. } => panic!("{reason}"),
            _ => {}
        }
    };
    let timeout = Duration::from_secs(30);
    assert!(
        !tokio::time::timeout(timeout, next_local_change())
            .await
            .unwrap()
    );
    write(&alex, "Song/Song.als", "set 2");
    assert!(
        tokio::time::timeout(timeout, next_local_change())
            .await
            .unwrap()
    );
    assert_eq!(working_on(&store, project).await, ["Alex"]);

    drop(control);
    running.await.unwrap();
}

/// Counts the requests a store receives: listings, and reads of objects or their metadata.
#[derive(Debug, Default)]
struct Counting {
    inner: InMemory,
    lists: AtomicUsize,
    reads: AtomicUsize,
}

impl Counting {
    fn lists(&self) -> usize {
        self.lists.load(Ordering::SeqCst)
    }

    fn reads(&self) -> usize {
        self.reads.load(Ordering::SeqCst)
    }
}

impl fmt::Display for Counting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Counting({})", self.inner)
    }
}

#[async_trait::async_trait]
impl ObjectStore for Counting {
    async fn put_opts(
        &self,
        location: &Path,
        payload: PutPayload,
        opts: PutOptions,
    ) -> object_store::Result<PutResult> {
        self.inner.put_opts(location, payload, opts).await
    }

    async fn put_multipart_opts(
        &self,
        location: &Path,
        opts: PutMultipartOptions,
    ) -> object_store::Result<Box<dyn MultipartUpload>> {
        self.inner.put_multipart_opts(location, opts).await
    }

    async fn get_opts(
        &self,
        location: &Path,
        options: GetOptions,
    ) -> object_store::Result<GetResult> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        self.inner.get_opts(location, options).await
    }

    fn delete_stream(
        &self,
        locations: BoxStream<'static, object_store::Result<Path>>,
    ) -> BoxStream<'static, object_store::Result<Path>> {
        self.inner.delete_stream(locations)
    }

    fn list(&self, prefix: Option<&Path>) -> BoxStream<'static, object_store::Result<ObjectMeta>> {
        self.lists.fetch_add(1, Ordering::SeqCst);
        self.inner.list(prefix)
    }

    fn list_with_offset(
        &self,
        prefix: Option<&Path>,
        offset: &Path,
    ) -> BoxStream<'static, object_store::Result<ObjectMeta>> {
        self.lists.fetch_add(1, Ordering::SeqCst);
        self.inner.list_with_offset(prefix, offset)
    }

    async fn list_with_delimiter(&self, prefix: Option<&Path>) -> object_store::Result<ListResult> {
        self.lists.fetch_add(1, Ordering::SeqCst);
        self.inner.list_with_delimiter(prefix).await
    }

    async fn copy_opts(
        &self,
        from: &Path,
        to: &Path,
        options: CopyOptions,
    ) -> object_store::Result<()> {
        self.inner.copy_opts(from, to, options).await
    }
}
