//! What a member is told when the storage refuses their access.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures::stream::{self, BoxStream, StreamExt};
use object_store::path::Path as Key;
use object_store::{
    CopyOptions, Error as ObjectError, GetOptions, GetResult, ListResult, MultipartUpload,
    ObjectMeta, ObjectStore, PutMultipartOptions, PutOptions, PutPayload, PutResult,
};
use register_core::engine::*;
use register_core::provision::ProvisionError;
use register_core::store::StoreError;

/// Storage that refuses every request.
#[derive(Debug)]
struct Refusing;

fn refused<T>() -> object_store::Result<T> {
    Err(ObjectError::PermissionDenied {
        path: String::new(),
        source: "refused".into(),
    })
}

impl fmt::Display for Refusing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Refusing")
    }
}

#[async_trait::async_trait]
impl ObjectStore for Refusing {
    async fn put_opts(
        &self,
        _: &Key,
        _: PutPayload,
        _: PutOptions,
    ) -> object_store::Result<PutResult> {
        refused()
    }

    async fn put_multipart_opts(
        &self,
        _: &Key,
        _: PutMultipartOptions,
    ) -> object_store::Result<Box<dyn MultipartUpload>> {
        refused()
    }

    async fn get_opts(&self, _: &Key, _: GetOptions) -> object_store::Result<GetResult> {
        refused()
    }

    fn delete_stream(
        &self,
        _: BoxStream<'static, object_store::Result<Key>>,
    ) -> BoxStream<'static, object_store::Result<Key>> {
        stream::iter([refused()]).boxed()
    }

    fn list(&self, _: Option<&Key>) -> BoxStream<'static, object_store::Result<ObjectMeta>> {
        stream::iter([refused()]).boxed()
    }

    async fn list_with_delimiter(&self, _: Option<&Key>) -> object_store::Result<ListResult> {
        refused()
    }

    async fn copy_opts(&self, _: &Key, _: &Key, _: CopyOptions) -> object_store::Result<()> {
        refused()
    }
}

/// The local folder until it starts to refuse registers opened from then on.
struct Storage {
    folder: local::Folder,
    refuses: AtomicBool,
}

impl Provider for Storage {
    fn store(
        &self,
        location: &RemoteLocation,
        key: &Credential,
    ) -> Result<RemoteStore, StoreError> {
        match self.refuses.load(Ordering::SeqCst) {
            true => RemoteStore::new(Arc::new(Refusing), ""),
            false => self.folder.store(location, key),
        }
    }

    fn provisioner(
        &self,
        location: &RemoteLocation,
        key: &Credential,
    ) -> Result<Box<dyn Provisioner>, ProvisionError> {
        self.folder.provisioner(location, key)
    }
}

/// The storage of a register, with Alex's engine, folder and invite code to it.
async fn invited(home: &Path) -> (Arc<Storage>, Engine, PathBuf, InviteCode) {
    let storage = Arc::new(Storage {
        folder: local::Folder(home.join("storage")),
        refuses: false.into(),
    });
    let on = |computer: &str| {
        let folder = home.join(computer);
        std::fs::create_dir(&folder).unwrap();
        let keys = local::Keys(home.join(format!("{computer} keys")));
        (Engine::new(Arc::new(keys), storage.clone()), folder)
    };
    let (owner, band) = on("owner");
    let register = (owner.create_register(&local::setup(), "Band", "Kim", &band))
        .await
        .unwrap();
    let code = register.invite("Alex", None).await.unwrap();
    let (alex, folder) = on("alex");
    (storage, alex, folder, code)
}

/// Alex's engine and folder, just after they joined storage that now refuses them.
async fn just_joined(home: &Path) -> (Engine, PathBuf) {
    let (storage, alex, folder, code) = invited(home).await;
    (alex.join_register(code.expose(), None, &folder))
        .await
        .unwrap();
    storage.refuses.store(true, Ordering::SeqCst);
    (alex, folder)
}

#[tokio::test]
async fn joining_with_a_code_the_storage_refuses_blames_the_code() {
    let home = tempfile::tempdir().unwrap();
    let (storage, alex, folder, code) = invited(home.path()).await;
    storage.refuses.store(true, Ordering::SeqCst);

    let result = alex.join_register(code.expose(), None, &folder).await;

    assert!(matches!(result.err(), Some(Error::InviteRefused)));
}

#[tokio::test]
async fn a_refusal_means_access_is_not_active_yet_until_some_minutes_after_joining() {
    let home = tempfile::tempdir().unwrap();
    let (alex, folder) = just_joined(home.path()).await;

    let soon = alex.open(&folder).unwrap().projects().await;
    let joined = Timestamp::now().saturating_sub(Duration::from_secs(11 * 60));
    std::fs::write(folder.join(".register/new-access"), joined.to_string()).unwrap();
    let later = alex.open(&folder).unwrap().projects().await;

    assert!(matches!(soon, Err(Error::AccessNotActive)), "{soon:?}");
    assert!(matches!(later, Err(Error::AccessDenied)), "{later:?}");
}

#[tokio::test]
async fn the_monitor_tells_a_refusal_from_being_offline() {
    let home = tempfile::tempdir().unwrap();
    let (alex, folder) = just_joined(home.path()).await;
    let (monitor, _control) = alex.open(&folder).unwrap().monitor(Settings::default());
    let (sender, mut updates) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(monitor.run(move |update| {
        let _ = sender.send(update);
    }));

    let failed = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            if let ActivityUpdate::Failed { refused, .. } = updates.recv().await.unwrap() {
                return refused;
            }
        }
    });
    assert!(failed.await.unwrap());
}
