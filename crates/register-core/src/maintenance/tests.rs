use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use chrono::{DateTime, TimeDelta, Utc};
use futures::StreamExt;
use futures::stream::BoxStream;
use object_store::memory::InMemory;
use object_store::path::Path;
use object_store::{ObjectStore, ObjectStoreExt, PutPayload};
use tempfile::TempDir;
use ulid::Ulid;

use super::*;
use crate::model::{
    Author, ContentHash, FORMAT_VERSION, FileEntry, MemberId, RegisterId, RegisterRecord, RelPath,
    Version,
};
use crate::store::{RemoteStore, keys};

type Hook = Box<dyn FnOnce(&InMemory) + Send>;

/// An in-memory bucket with a clock tests move forward, which stamps what is written. It can
/// stop accepting changes part-way, refuse deletes as a key made before members could delete
/// does, and run a hook at the first delete.
#[derive(Default)]
struct State {
    inner: InMemory,
    ahead: Mutex<TimeDelta>,
    written: Mutex<HashMap<Path, DateTime<Utc>>>,
    changes: AtomicUsize,
    changes_allowed: Mutex<Option<usize>>,
    refuse_delete: bool,
    on_first_delete: Mutex<Option<Hook>>,
}

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl State {
    fn now(&self) -> DateTime<Utc> {
        Utc::now() + *locked(&self.ahead)
    }

    fn stamp(&self, location: &Path) {
        let now = self.now();
        locked(&self.written).insert(location.clone(), now);
    }

    fn stamped(&self, mut meta: object_store::ObjectMeta) -> object_store::ObjectMeta {
        if let Some(at) = locked(&self.written).get(&meta.location) {
            meta.last_modified = *at;
        }
        meta
    }

    fn change(&self, location: &Path) -> object_store::Result<()> {
        let done = self.changes.fetch_add(1, Ordering::SeqCst);
        let allowed = *locked(&self.changes_allowed);
        if allowed.is_some_and(|allowed| done >= allowed) {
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
        let put = self.0.inner.put_opts(location, payload, opts).await?;
        self.0.stamp(location);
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
                    let hook = locked(&state.on_first_delete).take();
                    if let Some(hook) = hook {
                        hook(&state.inner);
                    }
                    state.inner.delete(&location).await?;
                    Ok(location)
                }
            })
            .boxed()
    }

    fn list(
        &self,
        prefix: Option<&Path>,
    ) -> BoxStream<'static, object_store::Result<object_store::ObjectMeta>> {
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
        self.0.inner.copy_opts(from, to, options).await?;
        self.0.stamp(to);
        Ok(())
    }
}

struct Fixture {
    bucket: Arc<State>,
    store: RemoteStore,
    maintenance: Maintenance,
    _root: TempDir,
}

impl Fixture {
    async fn new(state: State, trash_days: Option<u32>) -> Self {
        let bucket = Arc::new(state);
        let store = RemoteStore::new(Arc::new(Bucket(bucket.clone())), "").unwrap();
        let record = RegisterRecord {
            format: FORMAT_VERSION,
            id: RegisterId(Ulid::new()),
            name: "Band".into(),
            trash_days,
        };
        store.create_json(&keys::register(), &record).await.unwrap();
        let root = tempfile::tempdir().unwrap();
        let author = Author {
            id: MemberId(Ulid::new()),
            name: "Alex".into(),
        };
        let register = crate::versions::Register::new(root.path(), store.clone(), author);
        Self {
            bucket,
            store,
            maintenance: Maintenance::new(register),
            _root: root,
        }
    }

    async fn plain() -> Self {
        Self::new(State::default(), None).await
    }

    async fn blob(&self, content: &str) -> FileEntry {
        let hash = ContentHash::of(content.as_bytes());
        self.bucket
            .inner
            .put(&keys::blob(&hash), content.to_owned().into())
            .await
            .unwrap();
        self.bucket.stamp(&keys::blob(&hash));
        FileEntry {
            path: RelPath::new(&format!("{content}.wav")).unwrap(),
            size: content.len() as u64,
            hash,
        }
    }

    /// Creates the versions of a project, each listing some of `files`; `None` is a trash
    /// marker.
    async fn project(&self, versions: &[Option<&[&FileEntry]>]) -> ProjectId {
        let project = ProjectId(Ulid::new());
        for (index, files) in versions.iter().enumerate() {
            self.version(project, index as u64 + 1, *files).await;
        }
        project
    }

    async fn version(&self, project: ProjectId, number: u64, files: Option<&[&FileEntry]>) {
        let mut files: Vec<FileEntry> =
            files.unwrap_or_default().iter().copied().cloned().collect();
        files.sort_by(|a, b| a.path.cmp(&b.path));
        let version = Version {
            format: FORMAT_VERSION,
            project,
            number,
            name: format!("Song {}", &project.to_string()[20..]),
            author: Author {
                id: MemberId(Ulid::new()),
                name: "Sam".into(),
            },
            created_at: Utc::now(),
            message: String::new(),
            restored_from: None,
            deleted: files.is_empty(),
            files,
        };
        let key = keys::version(project, number);
        self.store.create_json(&key, &version).await.unwrap();
    }

    fn wait(&self, days: i64) {
        *locked(&self.bucket.ahead) += TimeDelta::days(days);
    }

    async fn run(&self, request: Request) -> Result<Plan> {
        let time = self.maintenance.storage_time().await?;
        self.maintenance.run(request, time).await
    }

    async fn preview(&self, request: Request) -> Plan {
        let time = self.maintenance.storage_time().await.unwrap();
        self.maintenance.preview(request, time.now).await.unwrap()
    }

    async fn numbers(&self, project: ProjectId) -> Vec<u64> {
        let listed = self.store.list(&keys::versions(project)).await.unwrap();
        let mut numbers: Vec<u64> = (listed.objects.iter())
            .filter_map(|object| keys::version_key(&object.location))
            .map(|(_, number)| number)
            .collect();
        numbers.sort_unstable();
        numbers
    }

    async fn stored(&self, file: &FileEntry) -> bool {
        self.store.exists(&keys::blob(&file.hash)).await.unwrap()
    }

    /// Objects under `erasing/blobs/` for the file: copies and markers.
    async fn erasing(&self, file: &FileEntry) -> Vec<keys::Erasing> {
        let all = (self.store.list_all(&keys::erasing(), None).await).unwrap();
        (all.iter())
            .filter_map(|object| keys::erasing_kind(&object.location))
            .filter(|kind| match kind {
                keys::Erasing::Copy(hash, _) | keys::Erasing::Gone(hash, _) => *hash == file.hash,
                keys::Erasing::Clock => false,
            })
            .collect()
    }

    /// Every version that can be read has all its content in `blobs/`.
    async fn no_version_lacks_content(&self) {
        for object in self.store.list_all(&keys::projects(), None).await.unwrap() {
            let Ok(version) = self.store.read_json::<Version>(&object.location).await else {
                continue;
            };
            for file in &version.files {
                assert!(
                    self.stored(file).await,
                    "{} lost {}",
                    object.location,
                    file.path
                );
            }
        }
    }
}

fn copies(erasing: &[keys::Erasing]) -> usize {
    (erasing.iter())
        .filter(|kind| matches!(kind, keys::Erasing::Copy(..)))
        .count()
}

#[tokio::test]
async fn trash_whose_time_ran_out_is_erased_and_its_own_content_moved_aside() {
    let f = Fixture::new(State::default(), Some(10)).await;
    let (own, shared) = (f.blob("bass").await, f.blob("kick").await);
    let trashed = f.project(&[Some(&[&own, &shared]), None]).await;
    let live = f.project(&[Some(&[&shared])]).await;

    f.wait(9);
    let early = f.run(Request::Expired).await.unwrap();
    assert!(early.erasures.is_empty());
    assert_eq!(f.numbers(trashed).await, [1, 2]);

    f.wait(2);
    let preview = f.preview(Request::Expired).await;
    let erased = f.run(Request::Expired).await.unwrap();

    assert_eq!(erased.erasures, preview.erasures);
    assert_eq!(erased.quarantine, preview.quarantine);
    assert_eq!(erased.erasures[0].numbers, [1, 2]);
    assert!(erased.erasures[0].whole);
    assert_eq!(erased.frees_bytes(), preview.frees_bytes());
    assert!(f.numbers(trashed).await.is_empty());
    assert_eq!(f.numbers(live).await, [1]);
    assert!(!f.stored(&own).await);
    assert_eq!(copies(&f.erasing(&own).await), 1);
    assert!(f.stored(&shared).await);
    assert!(f.erasing(&shared).await.is_empty());
}

#[tokio::test]
async fn content_a_version_refers_to_again_comes_back_from_erasing() {
    let f = Fixture::plain().await;
    let sample = f.blob("snare").await;
    let trashed = f.project(&[Some(&[&sample]), None]).await;
    f.run(Request::Erase(trashed)).await.unwrap();
    assert!(!f.stored(&sample).await);

    // Published by an app that saw the sample stored before it was moved.
    f.project(&[Some(&[&sample])]).await;
    f.wait(6);
    f.run(Request::Expired).await.unwrap();

    assert!(f.stored(&sample).await);
    f.no_version_lacks_content().await;
}

#[tokio::test]
async fn erased_content_is_deleted_for_good_only_once_gone_for_the_quarantine() {
    let f = Fixture::plain().await;
    let sample = f.blob("hat").await;
    let trashed = f.project(&[Some(&[&sample]), None]).await;
    f.run(Request::Erase(trashed)).await.unwrap();
    let copy = f.erasing(&sample).await;

    f.wait(6);
    f.run(Request::Expired).await.unwrap();
    assert_eq!(f.erasing(&sample).await, copy);

    f.wait(2);
    f.run(Request::Expired).await.unwrap();
    assert!(f.erasing(&sample).await.is_empty());
    assert!(!f.stored(&sample).await);
}

#[tokio::test]
async fn quarantine_starts_when_a_pass_sees_the_original_gone() {
    let f = Fixture::plain().await;
    let sample = f.blob("tom").await;
    let copy = keys::erasing_copy(&sample.hash, Ulid::new());
    (f.store.copy_new(&keys::blob(&sample.hash), &copy).await).unwrap();
    // Left by an app that stopped right after deleting the original.
    f.store.delete(&keys::blob(&sample.hash)).await.unwrap();

    f.wait(100);
    f.run(Request::Expired).await.unwrap();
    assert_eq!(f.erasing(&sample).await.len(), 2);

    f.wait(6);
    f.run(Request::Expired).await.unwrap();
    assert_eq!(f.erasing(&sample).await.len(), 2);
    f.wait(2);
    f.run(Request::Expired).await.unwrap();
    assert!(f.erasing(&sample).await.is_empty());
}

#[tokio::test]
async fn unreferenced_content_is_moved_aside_only_once_old() {
    let f = Fixture::plain().await;
    let upload = f.blob("left by an interrupted publish").await;

    f.wait(6);
    f.run(Request::Expired).await.unwrap();
    assert!(f.stored(&upload).await);

    f.wait(2);
    f.run(Request::Expired).await.unwrap();
    assert!(!f.stored(&upload).await);
    assert_eq!(copies(&f.erasing(&upload).await), 1);
}

#[tokio::test]
async fn nothing_is_deleted_while_a_version_cannot_be_read() {
    let f = Fixture::plain().await;
    let (sample, orphan) = (f.blob("clap").await, f.blob("orphan").await);
    let trashed = f.project(&[Some(&[&sample]), None]).await;
    let newer = ProjectId(Ulid::new());
    let mut record = serde_json::to_value(Version {
        format: FORMAT_VERSION,
        project: newer,
        number: 1,
        name: "Newer".into(),
        author: Author {
            id: MemberId(Ulid::new()),
            name: "Sam".into(),
        },
        created_at: Utc::now(),
        message: String::new(),
        restored_from: None,
        deleted: false,
        files: Vec::new(),
    })
    .unwrap();
    record["format"] = (FORMAT_VERSION + 1).into();
    (f.store.create_json(&keys::version(newer, 1), &record).await).unwrap();

    f.wait(100);
    let refused = f.run(Request::Erase(trashed)).await;
    assert!(matches!(refused, Err(MaintenanceError::Blocked(ref b)) if b.len() == 1));
    f.run(Request::Expired).await.unwrap();

    assert_eq!(f.numbers(trashed).await, [1, 2]);
    assert!(f.stored(&sample).await && f.stored(&orphan).await);
}

#[tokio::test]
async fn an_interrupted_erase_never_leaves_a_version_without_its_content() {
    let setup = async || {
        let f = Fixture::plain().await;
        let (a, b, shared) = (f.blob("a").await, f.blob("b").await, f.blob("s").await);
        let trashed = (f.project(&[Some(&[&a, &shared]), Some(&[&b, &shared]), None])).await;
        f.project(&[Some(&[&shared])]).await;
        (f, trashed, [a, b, shared])
    };
    let (f, _, _) = setup().await;
    f.wait(31);
    let time = f.maintenance.storage_time().await.unwrap();
    f.bucket.stop_after(None);
    f.maintenance.run(Request::Expired, time).await.unwrap();
    let changes = f.bucket.changes.load(Ordering::SeqCst);

    for allowed in 0..changes {
        let (f, trashed, [a, b, shared]) = setup().await;
        f.wait(31);
        let time = f.maintenance.storage_time().await.unwrap();
        f.bucket.stop_after(Some(allowed));
        let interrupted = f.maintenance.run(Request::Expired, time).await;
        assert!(interrupted.is_err(), "{allowed} of {changes}");
        f.no_version_lacks_content().await;
        let left = f.numbers(trashed).await;
        assert!(left.is_empty() || left.last() == Some(&3), "{left:?}");

        f.bucket.stop_after(None);
        f.run(Request::Expired).await.unwrap();
        assert!(f.numbers(trashed).await.is_empty());
        assert!(!f.stored(&a).await && copies(&f.erasing(&a).await) > 0);
        assert!(!f.stored(&b).await && copies(&f.erasing(&b).await) > 0);
        assert!(f.stored(&shared).await);
    }
}

#[tokio::test]
async fn apps_erasing_the_same_project_at_once_lose_nothing_needed() {
    let f = Fixture::plain().await;
    let (own, shared) = (f.blob("pad").await, f.blob("vox").await);
    let trashed = f.project(&[Some(&[&own, &shared]), None]).await;
    f.project(&[Some(&[&shared])]).await;
    let other = Maintenance::new(f.maintenance.register.clone());

    f.wait(31);
    let time = f.maintenance.storage_time().await.unwrap();
    let (first, second) = tokio::join!(
        f.maintenance.run(Request::Expired, time),
        other.run(Request::Expired, time),
    );

    first.unwrap();
    second.unwrap();
    assert!(f.numbers(trashed).await.is_empty());
    assert!(f.stored(&shared).await);
    assert!(!f.stored(&own).await && copies(&f.erasing(&own).await) > 0);
    f.wait(8);
    f.run(Request::Expired).await.unwrap();
    assert!(f.erasing(&own).await.is_empty());
}

#[tokio::test]
async fn a_project_brought_back_during_the_erase_keeps_its_trash_marker_and_content() {
    let f = Fixture::plain().await;
    let sample = f.blob("choir").await;
    let trashed = f.project(&[Some(&[&sample]), None]).await;
    let brought_back = serde_json::to_vec(&Version {
        format: FORMAT_VERSION,
        project: trashed,
        number: 3,
        name: "Choir".into(),
        author: Author {
            id: MemberId(Ulid::new()),
            name: "Sam".into(),
        },
        created_at: Utc::now(),
        message: String::new(),
        restored_from: Some(1),
        deleted: false,
        files: vec![sample.clone()],
    })
    .unwrap();
    let hook: Hook = Box::new(move |inner| {
        let key = keys::version(trashed, 3);
        futures::executor::block_on(inner.put(&key, brought_back.into())).unwrap();
    });
    f.wait(31);
    let time = f.maintenance.storage_time().await.unwrap();
    *locked(&f.bucket.on_first_delete) = Some(hook);

    f.maintenance.run(Request::Expired, time).await.unwrap();

    assert_eq!(f.numbers(trashed).await, [2, 3]);
    assert!(f.stored(&sample).await);
}

#[tokio::test]
async fn pruning_keeps_the_two_latest_versions() {
    let f = Fixture::plain().await;
    let (old, kept) = (f.blob("demo").await, f.blob("final").await);
    let project = (f.project(&[Some(&[&old]), Some(&[&old]), Some(&[&kept]), None])).await;

    let prune = Request::Prune { project, below: 4 };
    let pruned = f.run(prune).await.unwrap();

    assert_eq!(pruned.erasures[0].numbers, [1, 2]);
    assert!(!pruned.erasures[0].whole);
    assert_eq!(f.numbers(project).await, [3, 4]);
    assert!(!f.stored(&old).await);
    assert!(f.stored(&kept).await);
}

#[tokio::test]
async fn usage_counts_shared_content_in_each_project_and_as_own_in_none() {
    let f = Fixture::plain().await;
    let (own, shared) = (f.blob("own").await, f.blob("shared").await);
    let orphan = f.blob("orphan").await;
    let first = f.project(&[Some(&[&own, &shared])]).await;
    f.project(&[Some(&[&shared]), None]).await;

    let usage = f.maintenance.usage().await.unwrap();

    let first = (usage.projects.iter())
        .find(|p| p.project == first)
        .unwrap();
    let record_bytes = first.bytes - own.size - shared.size;
    assert_eq!(first.own_bytes, record_bytes + own.size);
    let second = (usage.projects.iter()).find(|p| p.in_trash).unwrap();
    assert_eq!(
        (second.versions, second.own_bytes),
        (2, second.bytes - shared.size)
    );
    assert_eq!(usage.unreferenced_bytes, orphan.size);
    assert_eq!(usage.erasing_bytes, 0);
    let listed = f.store.list_all(&Path::default(), None).await.unwrap();
    assert_eq!(
        usage.total_bytes,
        listed.iter().map(|o| o.size).sum::<u64>()
    );
}

#[tokio::test]
async fn access_that_cannot_delete_only_puts_content_back() {
    let state = State {
        refuse_delete: true,
        ..State::default()
    };
    let f = Fixture::new(state, None).await;
    let (sample, other) = (f.blob("rim").await, f.blob("ride").await);
    let trashed = f.project(&[Some(&[&other]), None]).await;
    f.project(&[Some(&[&sample])]).await;
    let copy = keys::erasing_copy(&sample.hash, Ulid::new());
    (f.store.copy_new(&keys::blob(&sample.hash), &copy).await).unwrap();
    f.bucket
        .inner
        .delete(&keys::blob(&sample.hash))
        .await
        .unwrap();

    f.wait(31);
    let time = f.maintenance.storage_time().await.unwrap();
    assert!(!time.can_delete);
    f.maintenance.run(Request::Expired, time).await.unwrap();

    assert_eq!(f.numbers(trashed).await, [1, 2]);
    assert!(f.stored(&sample).await && f.stored(&other).await);
}
