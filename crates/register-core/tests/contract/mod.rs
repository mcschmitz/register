//! The remote store's contract, shared by the emulator and real-bucket tests.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use object_store::ObjectStore;
use object_store::path::Path;
use register_core::model::{ContentHash, ProjectId};
use register_core::store::{CreateOutcome, RemoteStore, StoreError, Transferred, Uploaded, keys};
use ulid::Ulid;

const ABOVE_MULTIPART_THRESHOLD: usize = 40 * 1024 * 1024;

pub fn fresh_register(bucket: &Arc<dyn ObjectStore>) -> (RemoteStore, Path) {
    let prefix = Ulid::new().to_string();
    let store = RemoteStore::new(bucket.clone(), &prefix).unwrap();
    (store, Path::from(prefix))
}

pub async fn create_if_absent_keeps_the_first_write(bucket: Arc<dyn ObjectStore>) {
    let (store, _) = fresh_register(&bucket);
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
    assert!(matches!(
        store
            .read_json::<String>(&keys::version(ProjectId(Ulid::new()), 1))
            .await,
        Err(StoreError::NotFound(_))
    ));
}

pub async fn assert_listing(store: &RemoteStore, first: ProjectId, second: ProjectId) {
    let versions = store.list(&keys::versions(first)).await.unwrap();
    let mut numbers: Vec<_> = versions
        .objects
        .iter()
        .filter_map(|o| keys::version_number(&o.location))
        .collect();
    numbers.sort_unstable();
    assert_eq!(numbers, [1, 2, 3]);

    let projects = store.list(&keys::projects()).await.unwrap();
    let mut listed: Vec<_> = projects
        .common_prefixes
        .iter()
        .filter_map(keys::project_id)
        .collect();
    listed.sort();
    let mut expected = [first, second];
    expected.sort();
    assert_eq!(listed, expected);
}

pub async fn listing_returns_one_level(bucket: Arc<dyn ObjectStore>) {
    let (store, _) = fresh_register(&bucket);
    let (first, second) = (ProjectId(Ulid::new()), ProjectId(Ulid::new()));
    for number in [3, 1, 2] {
        store
            .create_json(&keys::version(first, number), &number)
            .await
            .unwrap();
    }
    store
        .create_json(&keys::version(second, 1), &1)
        .await
        .unwrap();

    assert_listing(&store, first, second).await;
}

pub async fn blob_above_the_multipart_threshold_round_trips(bucket: Arc<dyn ObjectStore>) {
    let (store, _) = fresh_register(&bucket);
    let work = tempfile::tempdir().unwrap();
    let content: Vec<u8> = (0..ABOVE_MULTIPART_THRESHOLD)
        .map(|i| (i % 251) as u8)
        .collect();
    let hash = ContentHash::of(&content);
    let source = work.path().join("take.wav");
    std::fs::write(&source, &content).unwrap();

    let moved = AtomicU64::new(0);
    let count = |n: Transferred| {
        moved.fetch_add(n.bytes, Ordering::Relaxed);
    };
    assert_eq!(
        store.upload_blob(&source, hash, &count).await.unwrap(),
        Uploaded::Stored
    );
    assert_eq!(
        store.upload_blob(&source, hash, &count).await.unwrap(),
        Uploaded::AlreadyPresent
    );
    let dest = work.path().join("copy").join("take.wav");
    store.download_blob(hash, &dest, &count).await.unwrap();

    assert_eq!(std::fs::read(&dest).unwrap(), content);
    assert_eq!(moved.into_inner(), 2 * content.len() as u64);
}

/// A register the owner has written to and the member can read and add to.
pub async fn register_shared_with_member(
    owner: Arc<dyn ObjectStore>,
    member: &Arc<dyn ObjectStore>,
) -> (RemoteStore, RemoteStore, Path) {
    let (owner_store, prefix) = fresh_register(&owner);
    let member_store = RemoteStore::new(member.clone(), prefix.as_ref()).unwrap();
    let key = keys::register();

    owner_store.create_json(&key, &"owner").await.unwrap();
    assert_eq!(
        member_store.read_json::<String>(&key).await.unwrap(),
        "owner"
    );
    let added = keys::version(ProjectId(Ulid::new()), 1);
    assert_eq!(
        member_store.create_json(&added, &1).await.unwrap(),
        CreateOutcome::Created
    );
    (owner_store, member_store, prefix.join(key.as_ref()))
}

/// Members' apps erase what nobody needs any more, including what others wrote.
pub async fn member_can_delete(owner: Arc<dyn ObjectStore>, member: Arc<dyn ObjectStore>) {
    let (owner_store, member_store, _) = register_shared_with_member(owner, &member).await;

    member_store.delete(&keys::register()).await.unwrap();
    member_store.delete(&keys::register()).await.unwrap();
    assert!(!owner_store.exists(&keys::register()).await.unwrap());
}

pub async fn copy_if_absent_keeps_the_first(bucket: Arc<dyn ObjectStore>) {
    let (store, _) = fresh_register(&bucket);
    let project = ProjectId(Ulid::new());
    let key = |number| keys::version(project, number);
    store.create_json(&key(1), &1).await.unwrap();
    store.create_json(&key(2), &2).await.unwrap();

    assert_eq!(
        store.copy_new(&key(1), &key(3)).await.unwrap(),
        CreateOutcome::Created
    );
    assert_eq!(
        store.copy_new(&key(2), &key(3)).await.unwrap(),
        CreateOutcome::AlreadyExists
    );
    assert_eq!(store.read_json::<u32>(&key(3)).await.unwrap(), 1);
    assert!(matches!(
        store.copy_new(&key(4), &key(5)).await,
        Err(StoreError::NotFound(_))
    ));
}
