use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use chrono::{DateTime, TimeDelta, Utc};
use futures::future::BoxFuture;
use futures::stream::BoxStream;
use futures::{FutureExt, StreamExt};
use object_store::memory::InMemory;
use object_store::path::Path;
use object_store::{ObjectMeta, ObjectStore, ObjectStoreExt, PutPayload};
use tempfile::TempDir;
use ulid::Ulid;

use super::*;
use crate::model::{Author, ContentHash, FORMAT_VERSION, MemberId, SettingsRecord};
use crate::scan::IgnoreRules;
use crate::store::RemoteStore;
use crate::timestamp::Timestamp;
use crate::versions::PublishOutcome;

type Hook = Box<dyn FnOnce() -> BoxFuture<'static, ()> + Send>;

/// An in-memory bucket with a clock tests move forward, which stamps what is written. It can
/// stop accepting changes part-way, refuse deletes, and run a hook before writing one key, as
/// while an app writing it sleeps.
#[derive(Default)]
struct State {
    inner: InMemory,
    ahead: Mutex<TimeDelta>,
    written: Mutex<HashMap<Path, DateTime<Utc>>>,
    changes: AtomicUsize,
    changes_allowed: Mutex<Option<usize>>,
    refuse_delete: bool,
    before_put: Mutex<Option<(Path, Hook)>>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl State {
    fn stamped(&self, mut meta: ObjectMeta) -> ObjectMeta {
        if let Some(at) = locked(&self.written).get(&meta.location) {
            meta.last_modified = *at;
        }
        meta
    }

    fn change(&self, location: &Path) -> object_store::Result<()> {
        let done = self.changes.fetch_add(1, Ordering::SeqCst);
        if locked(&self.changes_allowed).is_some_and(|allowed| done >= allowed) {
            return Err(object_store::Error::Generic {
                store: "test",
                source: format!("interrupted before changing {location}").into(),
            });
        }
        Ok(())
    }

    fn stop_after(&self, changes: Option<usize>) {
        self.changes.store(0, Ordering::SeqCst);
        *locked(&self.changes_allowed) = changes;
    }
}

#[derive(Clone)]
struct Bucket(Arc<State>);

impl std::fmt::Debug for Bucket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Bucket")
    }
}

impl std::fmt::Display for Bucket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Bucket")
    }
}

#[async_trait::async_trait]
impl ObjectStore for Bucket {
    async fn put_opts(
        &self,
        location: &Path,
        payload: PutPayload,
        opts: object_store::PutOptions,
    ) -> object_store::Result<object_store::PutResult> {
        self.0.change(location)?;
        let hook = {
            let mut before_put = locked(&self.0.before_put);
            match before_put.take() {
                Some((key, hook)) if key == *location => Some(hook),
                other => {
                    *before_put = other;
                    None
                }
            }
        };
        if let Some(hook) = hook {
            hook().await;
        }
        let put = self.0.inner.put_opts(location, payload, opts).await?;
        let now = Utc::now() + *locked(&self.0.ahead);
        locked(&self.0.written).insert(location.clone(), now);
        Ok(put)
    }

    async fn put_multipart_opts(
        &self,
        location: &Path,
        opts: object_store::PutMultipartOptions,
    ) -> object_store::Result<Box<dyn object_store::MultipartUpload>> {
        self.0.change(location)?;
        self.0.inner.put_multipart_opts(location, opts).await
    }

    async fn get_opts(
        &self,
        location: &Path,
        options: object_store::GetOptions,
    ) -> object_store::Result<object_store::GetResult> {
        let mut got = self.0.inner.get_opts(location, options).await?;
        got.meta = self.0.stamped(got.meta);
        Ok(got)
    }

    fn delete_stream(
        &self,
        locations: BoxStream<'static, object_store::Result<Path>>,
    ) -> BoxStream<'static, object_store::Result<Path>> {
        let state = self.0.clone();
        locations
            .then(move |location| {
                let state = state.clone();
                async move {
                    let location = location?;
                    if state.refuse_delete {
                        return Err(object_store::Error::PermissionDenied {
                            path: location.to_string(),
                            source: "no delete".into(),
                        });
                    }
                    state.change(&location)?;
                    object_store::ObjectStoreExt::delete(&state.inner, &location).await?;
                    Ok(location)
                }
            })
            .boxed()
    }

    fn list(&self, prefix: Option<&Path>) -> BoxStream<'static, object_store::Result<ObjectMeta>> {
        let state = self.0.clone();
        let listed = self.0.inner.list(prefix);
        listed.map(move |meta| Ok(state.stamped(meta?))).boxed()
    }

    async fn list_with_delimiter(
        &self,
        prefix: Option<&Path>,
    ) -> object_store::Result<object_store::ListResult> {
        let mut listed = self.0.inner.list_with_delimiter(prefix).await?;
        listed.objects = (listed.objects.into_iter())
            .map(|meta| self.0.stamped(meta))
            .collect();
        Ok(listed)
    }

    async fn copy_opts(
        &self,
        from: &Path,
        to: &Path,
        options: object_store::CopyOptions,
    ) -> object_store::Result<()> {
        self.0.change(to)?;
        self.0.inner.copy_opts(from, to, options).await
    }
}

/// One member's app on a shared bucket.
struct App {
    _root: TempDir,
    register: versions::Register,
    maintenance: Maintenance,
}

impl App {
    fn new(store: &RemoteStore, name: &str) -> Self {
        let root = tempfile::tempdir().unwrap();
        let author = Author {
            id: MemberId(Ulid::new()),
            name: name.into(),
        };
        let register = versions::Register::new(root.path(), store.clone(), author);
        Self {
            maintenance: Maintenance::new(register.clone()),
            register,
            _root: root,
        }
    }

    fn root(&self) -> &std::path::Path {
        self.register.root()
    }

    async fn add(&self, folder: &str, files: &[(&str, &str)]) -> Version {
        std::fs::create_dir_all(self.root().join(folder)).unwrap();
        for (path, content) in files {
            let path = self.root().join(folder).join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        }
        let rules = IgnoreRules::default();
        (self.register.add_project(folder, "", &rules, &|_| {}))
            .await
            .unwrap()
    }

    async fn trash(&self, project: ProjectId, retention: TrashRetention) -> Version {
        match self.register.trash(project, "", retention).await.unwrap() {
            PublishOutcome::Published(marker) => marker,
            PublishOutcome::SomeonePublishedFirst => panic!("not trashed"),
        }
    }

    async fn pass(&self) -> Erased {
        let time = self.maintenance.storage_time().await.unwrap();
        self.maintenance.erase_expired(time).await.unwrap()
    }

    async fn erase_now(&self, project: ProjectId) {
        let time = self.maintenance.storage_time().await.unwrap();
        self.maintenance.erase_now(project, time).await.unwrap();
    }
}

struct Fixture {
    bucket: Arc<State>,
    store: RemoteStore,
    app: App,
}

impl Fixture {
    fn new() -> Self {
        Self::with(State::default())
    }

    fn with(state: State) -> Self {
        let bucket = Arc::new(state);
        let store = RemoteStore::new(Arc::new(Bucket(bucket.clone())), "").unwrap();
        let app = App::new(&store, "Kim");
        Self { bucket, store, app }
    }

    fn wait(&self, days: i64) {
        *locked(&self.bucket.ahead) += TimeDelta::days(days);
    }

    /// Every key under the project's version records and content.
    async fn keys_of(&self, project: ProjectId) -> Vec<Path> {
        let mut found = (self.store.list_all(&keys::project(project), None).await).unwrap();
        let blobs = keys::project_blobs(project);
        found.extend(self.store.list_all(&blobs, None).await.unwrap());
        found.into_iter().map(|object| object.location).collect()
    }

    /// Only the erased record is left, and the project reads as gone.
    async fn assert_erased(&self, project: ProjectId) {
        let keys = self.keys_of(project).await;
        assert_eq!(keys.len(), 1, "{keys:?}");
        let (_, number) = keys::version_key(&keys[0]).unwrap();
        let register = &self.app.register;
        assert!(register.read_record(project, number).await.unwrap().erased);
        let read = register.read_version(project, number).await;
        assert!(matches!(read, Err(VersionsError::ProjectNotFound)));
        let listed = register.projects().await.unwrap();
        assert!(listed.projects.iter().all(|p| p.id != project));
    }
}

/// Two files: two blobs and, once added, one version record.
const SONG: &[(&str, &str)] = &[("Song.als", "set"), ("Samples/kick.wav", "kick")];

#[tokio::test]
async fn trash_whose_time_ran_out_is_erased_with_everything_it_stored() {
    let f = Fixture::new();
    let trashed = f.app.add("Song", SONG).await.project;
    let same_files = f.app.add("Copy", SONG).await.project;
    f.app.trash(trashed, TrashRetention::Days(10)).await;

    f.wait(9);
    assert_eq!(f.app.pass().await, Erased::default());
    f.wait(2);
    let erased = f.app.pass().await;

    assert_eq!(erased.erased, [trashed]);
    f.assert_erased(trashed).await;
    assert_eq!(f.keys_of(same_files).await.len(), 3);
}

#[test]
fn erase_date_comes_from_the_trash_record_itself() {
    let at = Timestamp::from_unix(1_796_843_100, 250_000_000).unwrap();
    let marker = |retention| Version {
        format: FORMAT_VERSION,
        project: ProjectId(Ulid::new()),
        number: 2,
        name: "Song".into(),
        author: Author {
            id: MemberId(Ulid::new()),
            name: "Kim".into(),
        },
        created_at: at,
        message: String::new(),
        restored_from: None,
        deleted: true,
        trash_retention: retention,
        erased: false,
        files: Vec::new(),
    };

    let on = |marker| erased_on(&marker, at).map(|time| time.to_string());
    assert_eq!(on(marker(None)).unwrap(), "2027-01-08T19:05:00.250Z");
    let one_day = marker(Some(TrashRetention::Days(1)));
    assert_eq!(on(one_day).unwrap(), "2026-12-10T19:05:00.250Z");
    let long = marker(Some(TrashRetention::Days(9000)));
    assert_eq!(on(long).unwrap(), "2027-12-09T19:05:00.250Z");
    assert_eq!(erased_on(&marker(Some(TrashRetention::Never)), at), None);
}

#[tokio::test]
async fn trash_kept_until_erased_by_hand_is_erased_only_on_request() {
    let f = Fixture::new();
    let project = f.app.add("Song", SONG).await.project;
    f.app.trash(project, TrashRetention::Never).await;

    f.wait(1000);
    assert_eq!(f.app.pass().await, Erased::default());
    let preview = f.app.maintenance.preview_erase(project).await.unwrap();
    f.app.erase_now(project).await;

    assert_eq!((preview.versions, preview.name.as_str()), (2, "Song"));
    f.assert_erased(project).await;
}

#[tokio::test]
async fn bringing_back_first_stops_the_erase_and_erasing_first_stops_bringing_back() {
    let f = Fixture::new();
    let back = f.app.add("Back", SONG).await.project;
    let gone = f.app.add("Gone", SONG).await.project;
    let marker = f.app.trash(back, TrashRetention::DEFAULT).await;
    f.app.trash(gone, TrashRetention::DEFAULT).await;

    // An app read the marker, then someone brought the project back.
    f.app.register.bring_back(back, "").await.unwrap();
    assert!(!f.app.maintenance.erase(&marker).await.unwrap());
    f.wait(31);
    f.app.pass().await;

    assert_eq!(f.keys_of(back).await.len(), 5);
    let brought_back = f.app.register.bring_back(gone, "").await;
    assert!(matches!(brought_back, Err(VersionsError::ProjectNotFound)));
}

#[tokio::test]
async fn apps_erasing_at_once_leave_one_erased_record() {
    let f = Fixture::new();
    let other = App::new(&f.store, "Sam");
    let project = f.app.add("Song", SONG).await.project;
    f.app.trash(project, TrashRetention::DEFAULT).await;
    f.wait(31);

    let (first, second) = tokio::join!(f.app.pass(), other.pass());

    assert!(first.erased == [project] || second.erased == [project]);
    f.assert_erased(project).await;
}

#[tokio::test]
async fn an_interrupted_erase_never_leaves_a_project_in_the_trash_without_its_files() {
    let setup = async || {
        let f = Fixture::new();
        let project = f.app.add("Song", SONG).await.project;
        f.app.trash(project, TrashRetention::DEFAULT).await;
        f.wait(31);
        let time = f.app.maintenance.storage_time().await.unwrap();
        (f, project, time)
    };
    let (f, _, time) = setup().await;
    f.bucket.stop_after(None);
    f.app.maintenance.erase_expired(time).await.unwrap();
    let changes = f.bucket.changes.load(Ordering::SeqCst);

    for allowed in 0..changes {
        let (f, project, time) = setup().await;
        f.bucket.stop_after(Some(allowed));
        let interrupted = f.app.maintenance.erase_expired(time).await;
        assert!(interrupted.is_err(), "{allowed} of {changes}");
        f.bucket.stop_after(None);
        let latest = f.app.register.latest(project).await.unwrap().unwrap();
        if f.app.register.read_version(project, latest).await.is_ok() {
            assert_eq!(f.keys_of(project).await.len(), 4, "{allowed} of {changes}");
        }

        f.app.pass().await;
        f.assert_erased(project).await;
    }
}

#[tokio::test]
async fn what_arrives_after_the_erase_is_deleted_by_the_next_pass() {
    let f = Fixture::new();
    let project = f.app.add("Song", SONG).await.project;
    f.app.trash(project, TrashRetention::DEFAULT).await;
    f.wait(31);
    f.app.pass().await;

    // An app that slept through the erase finishes uploading and publishing below it.
    let late = keys::blob(project, &ContentHash::of(b"late"));
    f.store.create_json(&late, &1).await.unwrap();
    f.store
        .create_json(&keys::version(project, 2), &1)
        .await
        .unwrap();
    let swept = f.app.pass().await;

    assert_eq!(swept.swept, [project]);
    f.assert_erased(project).await;
}

#[tokio::test]
async fn an_erase_the_owner_undid_is_not_repeated_by_an_app_that_saw_it() {
    let f = Fixture::new();
    let project = f.app.add("Song", SONG).await.project;
    let marker = f.app.trash(project, TrashRetention::DEFAULT).await;
    let mut kept = Vec::new();
    for key in f.keys_of(project).await {
        let bytes = f
            .bucket
            .inner
            .get(&key)
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap();
        kept.push((key, bytes));
    }
    f.wait(31);
    f.app.pass().await;

    // The owner restores what soft delete kept, deletes the erased record and puts the project
    // back at once, under the number the erased record had.
    for (key, bytes) in kept {
        f.bucket.inner.put(&key, bytes.into()).await.unwrap();
    }
    let erased_record = keys::version(project, marker.number + 1);
    f.bucket.inner.delete(&erased_record).await.unwrap();
    let owner = App::new(&f.store, "Owner");
    let put_back = owner.register.bring_back(project, "").await.unwrap();
    assert!(matches!(put_back, PublishOutcome::Published(_)));
    f.app.pass().await;

    assert_eq!(f.keys_of(project).await.len(), 5);
}

#[tokio::test]
async fn a_member_sharing_through_the_erase_keeps_their_files_and_sees_the_project_gone() {
    let f = Fixture::new();
    let kim = Arc::new(App::new(&f.store, "Kim"));
    let sam = App::new(&f.store, "Sam");
    let project = kim.add("Song", SONG).await.project;
    let mut copy = sam.register.working_copy(project).await.unwrap();
    copy.download(&IgnoreRules::default(), &|_| {})
        .await
        .unwrap();
    let edited = sam.root().join("Song").join("Song.als");
    std::fs::write(&edited, "set by Sam").unwrap();
    // Sam's app sleeps after checking the project and before uploading; meanwhile Kim trashes
    // and erases it, which frees the number Sam's version takes.
    let upload = keys::blob(project, &ContentHash::of(b"set by Sam"));
    let erase: Hook = Box::new(move || {
        async move {
            kim.trash(project, TrashRetention::DEFAULT).await;
            kim.erase_now(project).await;
        }
        .boxed()
    });
    *locked(&f.bucket.before_put) = Some((upload, erase));

    let rules = IgnoreRules::default();
    let shared = copy.publish("", None, &rules, &|_| {});

    let PublishOutcome::Published(late) = shared.await.unwrap() else {
        panic!("Sam's app was told someone shared first");
    };
    drop(copy);
    assert_eq!(std::fs::read_to_string(&edited).unwrap(), "set by Sam");
    let latest = sam.register.latest(project).await.unwrap().unwrap();
    assert!(late.number < latest);
    let read = sam.register.read_version(project, latest).await;
    assert!(matches!(read, Err(VersionsError::ProjectNotFound)));
    assert!(sam.register.projects().await.unwrap().projects.is_empty());
    sam.pass().await;
    f.assert_erased(project).await;
    assert_eq!(std::fs::read_to_string(&edited).unwrap(), "set by Sam");
}

#[tokio::test]
async fn a_project_whose_latest_version_cannot_be_read_is_left_alone() {
    let f = Fixture::new();
    let project = f.app.add("Song", SONG).await.project;
    let marker = f.app.trash(project, TrashRetention::DEFAULT).await;
    let mut newer = serde_json::to_value(&marker).unwrap();
    newer["number"] = 3.into();
    newer["format"] = (FORMAT_VERSION + 1).into();
    (f.store
        .create_json(&keys::version(project, 3), &newer)
        .await)
        .unwrap();
    f.wait(31);

    assert_eq!(f.app.pass().await, Erased::default());
    assert_eq!(f.keys_of(project).await.len(), 5);
}

#[tokio::test]
async fn a_member_who_has_the_project_keeps_its_folder_as_a_plain_one() {
    let f = Fixture::new();
    let member = App::new(&f.store, "Sam");
    let project = f.app.add("Song", SONG).await.project;
    let mut copy = member.register.working_copy(project).await.unwrap();
    copy.download(&IgnoreRules::default(), &|_| {})
        .await
        .unwrap();
    drop(copy);
    f.app.trash(project, TrashRetention::DEFAULT).await;
    f.app.erase_now(project).await;

    member.pass().await;

    let kick = member.root().join("Song").join("Samples").join("kick.wav");
    assert_eq!(std::fs::read_to_string(kick).unwrap(), "kick");
    let copy = member.register.working_copy(project).await.unwrap();
    assert_eq!(copy.folder(), None);
    drop(copy);
    let added_again = member.add("Song", &[]).await;
    assert_ne!(added_again.project, project);
}

#[tokio::test]
async fn the_latest_readable_setting_applies_brought_into_range() {
    let f = Fixture::new();
    let maintenance = &f.app.maintenance;
    let current = async || maintenance.trash_retention().await.unwrap();
    assert_eq!(current().await, TrashRetention::DEFAULT);

    let set = maintenance
        .set_trash_retention(TrashRetention::Days(9000))
        .await;
    assert_eq!(set.unwrap(), TrashRetention::Days(TrashRetention::MAX_DAYS));
    let short = SettingsRecord {
        format: FORMAT_VERSION,
        trash_retention: TrashRetention::Days(0),
    };
    (f.store.create_json(&keys::setting(2), &short).await).unwrap();
    let shortest = TrashRetention::Days(TrashRetention::MIN_DAYS);
    assert_eq!(current().await, shortest);
    (f.store.create_json(&keys::setting(3), &"damaged").await).unwrap();
    let newer = SettingsRecord {
        format: FORMAT_VERSION + 1,
        trash_retention: TrashRetention::Never,
    };
    (f.store.create_json(&keys::setting(4), &newer).await).unwrap();

    assert_eq!(current().await, shortest);
}

#[tokio::test]
async fn owner_devices_changing_the_setting_at_once_both_succeed() {
    let f = Fixture::new();
    let laptop = App::new(&f.store, "Kim");

    let (first, second) = tokio::join!(
        f.app
            .maintenance
            .set_trash_retention(TrashRetention::Days(7)),
        laptop
            .maintenance
            .set_trash_retention(TrashRetention::Never),
    );

    first.unwrap();
    second.unwrap();
    let records = f.store.list(&keys::settings()).await.unwrap().objects;
    assert_eq!(records.len(), 2);
    let now = f.app.maintenance.trash_retention().await.unwrap();
    assert!([TrashRetention::Days(7), TrashRetention::Never].contains(&now));
}

#[tokio::test]
async fn access_that_cannot_delete_erases_nothing() {
    let f = Fixture::with(State {
        refuse_delete: true,
        ..State::default()
    });
    let project = f.app.add("Song", SONG).await.project;
    f.app.trash(project, TrashRetention::DEFAULT).await;
    f.wait(31);

    let time = f.app.maintenance.storage_time().await.unwrap();

    assert!(!time.can_delete);
    let pass = f.app.maintenance.erase_expired(time).await.unwrap();
    assert_eq!(pass, Erased::default());
    assert_eq!(f.keys_of(project).await.len(), 4);
}

#[tokio::test]
async fn usage_is_what_each_project_stores_and_leaves_erased_ones_out() {
    let f = Fixture::new();
    let song = f.app.add("Song", SONG).await.project;
    let gone = f.app.add("Gone", SONG).await.project;
    f.app.trash(gone, TrashRetention::DEFAULT).await;
    f.app.erase_now(gone).await;

    let usage = f.app.maintenance.usage().await.unwrap();

    let listed = f.store.list_all(&keys::project(song), None).await.unwrap();
    let blobs = f
        .store
        .list_all(&keys::project_blobs(song), None)
        .await
        .unwrap();
    let bytes: u64 = listed.iter().chain(&blobs).map(|o| o.size).sum();
    let only = &usage.projects[..];
    assert_eq!(only.len(), 1);
    assert_eq!(
        (only[0].project, only[0].versions, only[0].bytes),
        (song, 1, bytes)
    );
    let everything = f.store.list_all(&Path::default(), None).await.unwrap();
    let total: u64 = everything.iter().map(|o| o.size).sum();
    assert_eq!(usage.total_bytes, total);
}
