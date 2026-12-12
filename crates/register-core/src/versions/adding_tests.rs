use std::fmt;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::stream::BoxStream;
use object_store::memory::InMemory;
use object_store::path::Path;
use object_store::{
    CopyOptions, GetOptions, GetResult, ListResult, MultipartUpload, ObjectMeta, ObjectStore,
    PutMultipartOptions, PutOptions, PutPayload, PutResult,
};

use super::tests::{member, no_progress, write};
use super::*;
use crate::scan::IgnoreRules;

/// Lets a number of creates through, then fails them as a lost connection would, or holds
/// those under a prefix until they are released or the request is dropped.
#[derive(Debug, Default)]
struct Gate {
    inner: InMemory,
    puts: AtomicUsize,
    allowed: Mutex<Option<usize>>,
    hold: Mutex<Option<&'static str>>,
    held: tokio::sync::Notify,
    release: tokio::sync::Notify,
}

impl Gate {
    fn allow(&self, puts: Option<usize>) {
        self.puts.store(0, Ordering::SeqCst);
        *self.allowed.lock().unwrap() = puts;
    }

    fn hold(&self, prefix: &'static str) {
        *self.hold.lock().unwrap() = Some(prefix);
    }

    fn puts(&self) -> usize {
        self.puts.load(Ordering::SeqCst)
    }
}

impl fmt::Display for Gate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Gate")
    }
}

#[async_trait::async_trait]
impl ObjectStore for Gate {
    async fn put_opts(
        &self,
        location: &Path,
        payload: PutPayload,
        opts: PutOptions,
    ) -> object_store::Result<PutResult> {
        let hold = *self.hold.lock().unwrap();
        if hold.is_some_and(|prefix| location.as_ref().starts_with(prefix)) {
            self.held.notify_one();
            self.release.notified().await;
        }
        let done = self.puts.fetch_add(1, Ordering::SeqCst);
        if self
            .allowed
            .lock()
            .unwrap()
            .is_some_and(|allowed| done >= allowed)
        {
            return Err(object_store::Error::Generic {
                store: "test",
                source: "connection lost".into(),
            });
        }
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
        self.inner.get_opts(location, options).await
    }

    fn delete_stream(
        &self,
        locations: BoxStream<'static, object_store::Result<Path>>,
    ) -> BoxStream<'static, object_store::Result<Path>> {
        self.inner.delete_stream(locations)
    }

    fn list(&self, prefix: Option<&Path>) -> BoxStream<'static, object_store::Result<ObjectMeta>> {
        self.inner.list(prefix)
    }

    fn list_with_offset(
        &self,
        prefix: Option<&Path>,
        offset: &Path,
    ) -> BoxStream<'static, object_store::Result<ObjectMeta>> {
        self.inner.list_with_offset(prefix, offset)
    }

    async fn list_with_delimiter(&self, prefix: Option<&Path>) -> object_store::Result<ListResult> {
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

fn gated() -> (Arc<Gate>, RemoteStore) {
    let gate = Arc::new(Gate::default());
    let store = RemoteStore::new(gate.clone(), "").unwrap();
    (gate, store)
}

fn write_song(register: &Register) {
    write(register, "Song/Song.als", "set 1");
    write(register, "Song/Samples/kick.wav", "kick 1");
    write(register, "Song/Samples/snare.wav", "snare 1");
}

async fn finish(register: &Register, project: ProjectId) -> Result<Version> {
    let mut turn = register.add_turn(project).await?;
    (register.finish_add(&mut turn, &IgnoreRules::default(), &no_progress)).await
}

#[tokio::test]
async fn interrupted_add_is_continued_after_a_restart_without_sending_stored_content_again() {
    // Three files and the version record: cut off during the upload, and at the record.
    for (allowed, sent_again) in [(1, 3), (3, 1)] {
        let (gate, store) = gated();
        let (dir, alex) = member("Alex", &store);
        write_song(&alex);
        let project = alex.start_add("Song", "first").await.unwrap();
        gate.allow(Some(allowed));
        assert!(finish(&alex, project).await.is_err());

        let restarted = Register::new(dir.path(), store.clone(), alex.author().clone());
        let adding = restarted.adding().await.unwrap();
        assert_eq!(
            adding,
            [Adding {
                project,
                folder: "Song".into(),
                message: "first".into(),
            }]
        );
        assert_eq!(restarted.projects().await.unwrap().projects, []);
        gate.allow(None);
        let version = finish(&restarted, project).await.unwrap();

        assert_eq!((version.number, version.files.len()), (1, 3));
        assert_eq!(gate.puts(), sent_again, "cut off after {allowed}");
        assert_eq!(restarted.adding().await.unwrap(), []);
    }
}

#[tokio::test]
async fn cancelling_an_add_while_it_uploads_leaves_the_folder_and_shares_nothing() {
    let (gate, store) = gated();
    let (_dir, alex) = member("Alex", &store);
    write_song(&alex);
    let project = alex.start_add("Song", "first").await.unwrap();
    gate.hold("blobs/");

    let (stopped, cancelled) = tokio::join!(finish(&alex, project), async {
        gate.held.notified().await;
        alex.cancel_add(project).await
    });

    assert!(cancelled.unwrap());
    assert!(
        matches!(stopped, Err(VersionsError::Cancelled)),
        "{stopped:?}"
    );
    assert_eq!(alex.adding().await.unwrap(), []);
    assert_eq!(alex.latest(project).await.unwrap(), None);
    let kick = std::fs::read_to_string(alex.root().join("Song/Samples/kick.wav")).unwrap();
    assert_eq!(kick, "kick 1");
    assert!(alex.start_add("Song", "again").await.is_ok());
}

#[tokio::test]
async fn cancelling_an_add_that_is_creating_its_version_waits_and_reports_it_shared() {
    let (gate, store) = gated();
    let (_dir, alex) = member("Alex", &store);
    write_song(&alex);
    let project = alex.start_add("Song", "first").await.unwrap();
    gate.hold("projects/");

    let (shared, cancelled) = tokio::join!(finish(&alex, project), async {
        gate.held.notified().await;
        let release = async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            gate.release.notify_one();
        };
        tokio::join!(alex.cancel_add(project), release).0
    });

    assert_eq!(shared.unwrap().number, 1);
    assert!(!cancelled.unwrap());
    assert_eq!(alex.latest(project).await.unwrap(), Some(1));
    assert_eq!(alex.adding().await.unwrap(), []);
}

#[tokio::test]
async fn adds_upload_one_at_a_time() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    write_song(&alex);
    write(&alex, "Beat/Beat.als", "beat");
    let song = alex.start_add("Song", "first").await.unwrap();
    let beat = alex.start_add("Beat", "first").await.unwrap();
    let song_turn = alex.add_turn(song).await.unwrap();
    let waiting = tokio::spawn({
        let alex = alex.clone();
        async move { alex.add_turn(beat).await.map(drop) }
    });

    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!waiting.is_finished());
    drop(song_turn);

    waiting.await.unwrap().unwrap();
}

#[tokio::test]
async fn a_folder_being_added_is_claimed_but_is_no_project_yet() {
    let store = RemoteStore::in_memory();
    let (_dir, alex) = member("Alex", &store);
    write_song(&alex);
    let project = alex.start_add("Song", "first").await.unwrap();

    let again = alex.start_add("Song", "second").await.unwrap();

    assert_eq!(again, project);
    assert_eq!(alex.projects().await.unwrap().projects, []);
    let folders = state::folders(alex.root(), None).await.unwrap();
    assert_eq!(folders, ["Song"]);
}
