use std::path::Path as FsPath;
use std::sync::Arc;

use object_store::ObjectStoreExt;
use object_store::memory::InMemory;
use ulid::Ulid;

use super::*;
use crate::model::{ContentHash, ProjectId};

const SONG: ProjectId = ProjectId(Ulid::nil());

fn no_progress(_: Transferred) {}

fn write_file(dir: &FsPath, name: &str, content: &[u8]) -> (std::path::PathBuf, ContentHash) {
    let path = dir.join(name);
    std::fs::write(&path, content).unwrap();
    (path, ContentHash::of(content))
}

#[tokio::test]
async fn create_json_does_not_replace_an_existing_object() {
    let store = RemoteStore::in_memory();
    let key = keys::register();

    assert_eq!(
        store.create_json(&key, &"first").await.unwrap(),
        CreateOutcome::Created
    );
    assert_eq!(
        store.create_json(&key, &"second").await.unwrap(),
        CreateOutcome::AlreadyExists
    );
    assert_eq!(store.read_json::<String>(&key).await.unwrap(), "first");
}

/// Refuses every write to an existing key as denied, the way a bucket may
/// answer a member who lacks delete permission, and new keys when `read_only`.
/// Answers its first `conflicts` creates as existing without storing anything, as Amazon
/// answers a create that met a delete of the same key.
#[derive(Debug, Default)]
struct MemberBucket {
    inner: InMemory,
    read_only: bool,
    conflicts: std::sync::atomic::AtomicU32,
}

impl std::fmt::Display for MemberBucket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MemberBucket")
    }
}

#[async_trait::async_trait]
impl ObjectStore for MemberBucket {
    async fn put_opts(
        &self,
        location: &Path,
        payload: PutPayload,
        opts: object_store::PutOptions,
    ) -> object_store::Result<object_store::PutResult> {
        use std::sync::atomic::Ordering;
        let conflict = (self.conflicts)
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .is_ok();
        if conflict {
            return Err(object_store::Error::AlreadyExists {
                path: location.to_string(),
                source: "a delete of the same key was under way".into(),
            });
        }
        if self.read_only || self.inner.head(location).await.is_ok() {
            return Err(object_store::Error::PermissionDenied {
                path: location.to_string(),
                source: "member".into(),
            });
        }
        self.inner.put_opts(location, payload, opts).await
    }

    async fn put_multipart_opts(
        &self,
        location: &Path,
        opts: object_store::PutMultipartOptions,
    ) -> object_store::Result<Box<dyn object_store::MultipartUpload>> {
        self.inner.put_multipart_opts(location, opts).await
    }

    async fn get_opts(
        &self,
        location: &Path,
        options: object_store::GetOptions,
    ) -> object_store::Result<object_store::GetResult> {
        self.inner.get_opts(location, options).await
    }

    fn delete_stream(
        &self,
        locations: futures::stream::BoxStream<'static, object_store::Result<Path>>,
    ) -> futures::stream::BoxStream<'static, object_store::Result<Path>> {
        self.inner.delete_stream(locations)
    }

    fn list(
        &self,
        prefix: Option<&Path>,
    ) -> futures::stream::BoxStream<'static, object_store::Result<object_store::ObjectMeta>> {
        self.inner.list(prefix)
    }

    async fn list_with_delimiter(&self, prefix: Option<&Path>) -> object_store::Result<ListResult> {
        self.inner.list_with_delimiter(prefix).await
    }

    async fn copy_opts(
        &self,
        from: &Path,
        to: &Path,
        options: object_store::CopyOptions,
    ) -> object_store::Result<()> {
        self.inner.copy_opts(from, to, options).await
    }
}

#[tokio::test]
async fn create_refused_as_denied_reports_existing_and_missing_objects_apart() {
    let bucket = MemberBucket::default();
    let key = keys::register();
    bucket.inner.put(&key, "\"first\"".into()).await.unwrap();
    let store = RemoteStore::new(Arc::new(bucket), "").unwrap();

    assert_eq!(
        store.create_json(&key, &"second").await.unwrap(),
        CreateOutcome::AlreadyExists
    );

    let read_only = RemoteStore::new(
        Arc::new(MemberBucket {
            read_only: true,
            ..MemberBucket::default()
        }),
        "",
    )
    .unwrap();
    assert!(matches!(
        read_only.create_json(&key, &"first").await,
        Err(StoreError::PermissionDenied(_))
    ));
}

#[tokio::test]
async fn create_reported_as_existing_on_a_free_key_is_tried_once_more() {
    let bucket = MemberBucket {
        conflicts: 1.into(),
        ..MemberBucket::default()
    };
    let store = RemoteStore::new(Arc::new(bucket), "").unwrap();
    let key = keys::register();

    assert_eq!(
        store.create_json(&key, &"first").await.unwrap(),
        CreateOutcome::Created
    );
    assert_eq!(store.read_json::<String>(&key).await.unwrap(), "first");
}

#[tokio::test]
async fn multipart_blob_round_trips_through_local_backend() {
    let bucket = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let store = RemoteStore::local(bucket.path()).unwrap();
    let above_multipart_threshold = 40 * 1024 * 1024;
    let content: Vec<u8> = (0..above_multipart_threshold)
        .map(|i| (i % 251) as u8)
        .collect();
    let (source, hash) = write_file(work.path(), "take.wav", &content);

    let moved = std::sync::Mutex::new(Transferred::default());
    let count = |n: Transferred| {
        let mut moved = moved.lock().unwrap();
        moved.bytes += n.bytes;
        moved.files += n.files;
    };
    assert_eq!(
        store
            .upload_blob(SONG, &source, hash, &count)
            .await
            .unwrap(),
        Uploaded::Stored
    );
    let dest = work.path().join("copy").join("take.wav");
    store
        .download_blob(SONG, hash, content.len() as u64, &dest, &count)
        .await
        .unwrap();

    assert_eq!(std::fs::read(&dest).unwrap(), content);
    assert_eq!(
        moved.into_inner().unwrap(),
        Transferred {
            bytes: 2 * content.len() as u64,
            files: 2,
        }
    );
}

#[tokio::test]
async fn existing_blob_is_not_uploaded_again() {
    let store = RemoteStore::in_memory();
    let work = tempfile::tempdir().unwrap();
    let (source, hash) = write_file(work.path(), "a.als", b"project");

    assert_eq!(
        store
            .upload_blob(SONG, &source, hash, &no_progress)
            .await
            .unwrap(),
        Uploaded::Stored
    );
    let uploaded = store
        .upload_blobs(SONG, [(source.clone(), hash)], 4, &|_| {
            panic!("transferred again")
        })
        .await
        .unwrap();
    assert_eq!(uploaded, [Uploaded::AlreadyPresent]);
}

#[tokio::test]
async fn upload_refuses_a_file_that_no_longer_matches_its_hash() {
    let store = RemoteStore::in_memory();
    let work = tempfile::tempdir().unwrap();
    let (source, _) = write_file(work.path(), "a.als", b"edited after scan");
    let scanned = ContentHash::of(b"as scanned");

    let error = store
        .upload_blob(SONG, &source, scanned, &no_progress)
        .await
        .unwrap_err();
    assert!(matches!(error, StoreError::FileChanged(_)), "{error:?}");
    assert!(!store.exists(&keys::blob(SONG, &scanned)).await.unwrap());
}

#[tokio::test]
async fn corrupted_blob_is_rejected_and_leaves_no_file() {
    let store = RemoteStore::in_memory();
    let hash = ContentHash::of(b"original");
    store
        .inner
        .put(&keys::blob(SONG, &hash), b"tampered".as_slice().into())
        .await
        .unwrap();
    let work = tempfile::tempdir().unwrap();
    let dest = work.path().join("a.als");

    let error = store
        .download_blobs(SONG, [(hash, 8, dest.clone())], 2, &no_progress)
        .await
        .unwrap_err();
    assert!(matches!(error, StoreError::Integrity(_)), "{error:?}");
    assert_eq!(std::fs::read_dir(work.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn blob_longer_than_its_size_is_refused_before_it_is_written() {
    let store = RemoteStore::in_memory();
    let hash = ContentHash::of(b"kick");
    let replaced = vec![0; 1 << 20];
    store
        .inner
        .put(&keys::blob(SONG, &hash), replaced.into())
        .await
        .unwrap();
    let work = tempfile::tempdir().unwrap();
    let written = std::sync::atomic::AtomicU64::new(0);
    let count = |n: Transferred| {
        written.fetch_add(n.bytes, std::sync::atomic::Ordering::Relaxed);
    };

    let error = (store.download_blob(SONG, hash, 4, &work.path().join("kick.wav"), &count))
        .await
        .unwrap_err();

    assert!(matches!(error, StoreError::Integrity(_)), "{error:?}");
    assert_eq!(written.into_inner(), 0);
}

#[tokio::test]
async fn registers_under_different_prefixes_do_not_see_each_other() {
    let bucket: Arc<dyn object_store::ObjectStore> = Arc::new(InMemory::new());
    let band = RemoteStore::new(bucket.clone(), "band").unwrap();
    let solo = RemoteStore::new(bucket, "solo").unwrap();
    let project = ProjectId(Ulid::new());

    band.create_json(&keys::version(project, 1), &1)
        .await
        .unwrap();

    assert!(matches!(
        solo.read_json::<u32>(&keys::version(project, 1)).await,
        Err(StoreError::NotFound(_))
    ));
    assert!(
        solo.list(&keys::versions(project))
            .await
            .unwrap()
            .objects
            .is_empty()
    );
    let listed = band.list(&keys::versions(project)).await.unwrap().objects;
    assert_eq!(listed.len(), 1);
    assert_eq!(keys::version_number(&listed[0].location), Some(1));
}

#[test]
fn version_keys_are_zero_padded_and_parse_back() {
    let project = ProjectId(Ulid::new());
    let key = keys::version(project, 12);

    assert_eq!(key.as_ref(), format!("projects/{project}/v/00000012.json"));
    assert_eq!(keys::version_number(&key), Some(12));
    assert_eq!(keys::version_number(&keys::register()), None);
}

#[test]
fn credentials_do_not_show_secrets_in_debug_output() {
    let credential = Credential::S3AccessKey {
        access_key_id: "AKIAEXAMPLE".into(),
        secret_access_key: Secret::new("very-secret-key"),
    };

    let debug = format!("{credential:?}");
    assert!(!debug.contains("AKIAEXAMPLE"));
    assert!(!debug.contains("very-secret-key"));
}

#[tokio::test]
async fn oversized_record_is_refused_before_reading_it() {
    let store = RemoteStore::in_memory().with_max_json_size(64);
    let key = keys::register();
    let oversized = vec![b' '; store.max_json_size() as usize + 1];
    store.inner.put(&key, oversized.into()).await.unwrap();

    let error = store.read_json::<String>(&key).await.unwrap_err();
    assert!(matches!(error, StoreError::TooLarge(_)), "{error:?}");
}

#[tokio::test]
async fn record_is_stored_up_to_the_size_readers_accept() {
    let key = keys::register();
    let store = RemoteStore::in_memory().with_max_json_size(64);
    let at_the_limit = "x".repeat(62);

    let outcome = store.create_json(&key, &at_the_limit).await.unwrap();

    assert_eq!(outcome, CreateOutcome::Created);
    assert_eq!(store.read_json::<String>(&key).await.unwrap(), at_the_limit);
}

#[tokio::test]
async fn record_above_the_size_readers_accept_is_refused_and_not_stored() {
    let key = keys::register();
    let store = RemoteStore::in_memory().with_max_json_size(64);

    let error = store.create_json(&key, &"x".repeat(63)).await.unwrap_err();

    assert!(matches!(error, StoreError::TooLarge(_)), "{error:?}");
    assert!(!store.exists(&key).await.unwrap());
}

#[cfg(unix)]
#[tokio::test]
async fn downloaded_file_gets_the_permissions_of_a_newly_created_file() {
    use std::os::unix::fs::PermissionsExt;

    let store = RemoteStore::in_memory();
    let work = tempfile::tempdir().unwrap();
    let (source, hash) = write_file(work.path(), "kick.wav", b"sample");
    store
        .upload_blob(SONG, &source, hash, &no_progress)
        .await
        .unwrap();

    let dest = work.path().join("downloaded.wav");
    store
        .download_blob(SONG, hash, 6, &dest, &no_progress)
        .await
        .unwrap();

    let mode = |path: &FsPath| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&dest), mode(&source));
}

#[test]
fn only_connection_failures_are_reported_as_unreachable() {
    let failure = |kind| object_store::Error::Generic {
        store: "S3",
        source: Box::new(object_store::client::HttpError::new(
            kind,
            std::io::Error::other("failed"),
        )),
    };
    let key = keys::register();

    assert!(matches!(
        remote(&key)(failure(object_store::client::HttpErrorKind::Connect)),
        StoreError::Unreachable(_)
    ));
    assert!(matches!(
        remote(&key)(failure(object_store::client::HttpErrorKind::Decode)),
        StoreError::Storage(_)
    ));
}
