//! Everything that talks to a bucket. Apps never overwrite: every write this module offers is
//! create-if-absent. Deleting is for erasing only (`maintenance`).

mod blob;
pub mod keys;
mod location;
mod refusal;

use std::sync::Arc;
use std::{fmt, io};

use futures::TryStreamExt;
use object_store::client::{HttpError, HttpErrorKind};
use object_store::local::LocalFileSystem;
use object_store::memory::InMemory;
use object_store::path::Path;
use object_store::prefix::PrefixStore;
use object_store::{ListResult, ObjectMeta, ObjectStore, ObjectStoreExt, PutMode, PutPayload};
use serde::Serialize;
use serde::de::DeserializeOwned;

pub use blob::{DOWNLOAD_TEMP_PREFIX, Progress, Transferred, Uploaded};
pub use location::{Bucket, Credential, RemoteLocation, Secret};
use refusal::ListingRefused;

/// A register's bucket, scoped to its prefix: every key is relative to it.
#[derive(Clone)]
pub struct RemoteStore {
    inner: Arc<dyn ObjectStore>,
    max_json_size: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum CreateOutcome {
    Created,
    AlreadyExists,
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("{0} was not found")]
    NotFound(Path),
    #[error("{0} already exists")]
    AlreadyExists(Path),
    #[error("access to {0} was refused")]
    PermissionDenied(Path),
    #[error("the storage could not be reached")]
    Unreachable(#[source] object_store::Error),
    #[error("the storage request failed")]
    Storage(#[source] object_store::Error),
    #[error("the downloaded content of {0} is damaged")]
    Integrity(Path),
    #[error("{} changed while it was being uploaded", .0.display())]
    FileChanged(std::path::PathBuf),
    #[error("{0} is too large to be a register record")]
    TooLarge(Path),
    #[error("{key} could not be read")]
    InvalidJson {
        key: Path,
        #[source]
        source: serde_json::Error,
    },
    #[error("the storage location is not valid: {0}")]
    InvalidLocation(String),
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// Records are written by other members, so their size is not trusted. Writing refuses what
/// reading refuses.
const MAX_JSON_SIZE: u64 = 32 * 1024 * 1024;

pub type Result<T, E = StoreError> = std::result::Result<T, E>;

impl RemoteStore {
    pub fn connect(location: &RemoteLocation, credential: &Credential) -> Result<Self> {
        Self::new(
            location::build(&location.bucket, credential)?,
            &location.prefix,
        )
    }

    pub fn new(store: Arc<dyn ObjectStore>, prefix: &str) -> Result<Self> {
        if prefix.is_empty() {
            return Ok(Self::with(store));
        }
        let prefix = Path::parse(prefix).map_err(|e| StoreError::InvalidLocation(e.to_string()))?;
        Ok(Self::with(Arc::new(PrefixStore::new(store, prefix))))
    }

    fn with(inner: Arc<dyn ObjectStore>) -> Self {
        Self {
            inner,
            max_json_size: MAX_JSON_SIZE,
        }
    }

    pub fn in_memory() -> Self {
        Self::with(Arc::new(InMemory::new()))
    }

    #[cfg(test)]
    pub(crate) fn with_max_json_size(self, max_json_size: u64) -> Self {
        Self {
            max_json_size,
            ..self
        }
    }

    /// `dir` must exist.
    pub fn local(dir: &std::path::Path) -> Result<Self> {
        let store = LocalFileSystem::new_with_prefix(dir)
            .map_err(|e| StoreError::InvalidLocation(e.to_string()))?;
        Ok(Self::with(Arc::new(store)))
    }

    /// Fails with [`StoreError::TooLarge`] when readers would refuse the record, so a caller
    /// can find out before doing work that depends on it.
    pub fn check_json_size<T: Serialize>(&self, key: &Path, value: &T) -> Result<()> {
        if self.json_size(key, value)? > self.max_json_size {
            return Err(StoreError::TooLarge(key.clone()));
        }
        Ok(())
    }

    /// How many bytes the record takes once encoded, without keeping the encoding.
    pub fn json_size<T: Serialize>(&self, key: &Path, value: &T) -> Result<u64> {
        let mut counter = ByteCounter(0);
        serde_json::to_writer(&mut counter, value).map_err(|source| StoreError::InvalidJson {
            key: key.clone(),
            source,
        })?;
        Ok(counter.0)
    }

    pub fn max_json_size(&self) -> u64 {
        self.max_json_size
    }

    pub async fn create_json<T: Serialize>(&self, key: &Path, value: &T) -> Result<CreateOutcome> {
        let body = serde_json::to_vec(value).map_err(|source| StoreError::InvalidJson {
            key: key.clone(),
            source,
        })?;
        if body.len() as u64 > self.max_json_size {
            return Err(StoreError::TooLarge(key.clone()));
        }
        match self.create(key, body.into()).await {
            Ok(()) => Ok(CreateOutcome::Created),
            Err(StoreError::AlreadyExists(_)) => Ok(CreateOutcome::AlreadyExists),
            Err(e) => Err(e),
        }
    }

    pub async fn read_json<T: DeserializeOwned>(&self, key: &Path) -> Result<T> {
        let object = self.inner.get(key).await.map_err(remote(key))?;
        if object.meta.size > self.max_json_size {
            return Err(StoreError::TooLarge(key.clone()));
        }
        let mut body = object.into_stream();
        let mut bytes = Vec::new();
        while let Some(chunk) = body.try_next().await.map_err(remote(key))? {
            if (bytes.len() + chunk.len()) as u64 > self.max_json_size {
                return Err(StoreError::TooLarge(key.clone()));
            }
            bytes.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&bytes).map_err(|source| StoreError::InvalidJson {
            key: key.clone(),
            source,
        })
    }

    /// One level below `prefix`: the objects directly in it and the
    /// sub-prefixes that contain more.
    pub async fn list(&self, prefix: &Path) -> Result<ListResult> {
        self.inner
            .list_with_delimiter(Some(prefix))
            .await
            .map_err(remote(prefix))
    }

    /// Every object below `prefix` at any depth. With `after`, only those whose key sorts after
    /// it; the storage itself skips the others.
    pub async fn list_all(&self, prefix: &Path, after: Option<&Path>) -> Result<Vec<ObjectMeta>> {
        let objects = match after {
            Some(offset) => self.inner.list_with_offset(Some(prefix), offset),
            None => self.inner.list(Some(prefix)),
        };
        objects.try_collect().await.map_err(remote(prefix))
    }

    pub async fn exists(&self, key: &Path) -> Result<bool> {
        Ok(self.head(key).await?.is_some())
    }

    pub async fn head(&self, key: &Path) -> Result<Option<ObjectMeta>> {
        match self.inner.head(key).await {
            Ok(meta) => Ok(Some(meta)),
            Err(object_store::Error::NotFound { .. }) => Ok(None),
            Err(e) => Err(remote(key)(e)),
        }
    }

    /// A key that is already gone counts as deleted, so a repeated or concurrent erase succeeds.
    pub async fn delete(&self, key: &Path) -> Result<()> {
        match self.inner.delete(key).await {
            Ok(()) | Err(object_store::Error::NotFound { .. }) => Ok(()),
            Err(e) => Err(remote(key)(e)),
        }
    }

    /// Amazon answers a create that met a delete of the same key with a conflict, which reads
    /// as existing although the key is free afterwards; the create is then tried once more.
    async fn create(&self, key: &Path, payload: PutPayload) -> Result<()> {
        match self.create_once(key, payload.clone()).await {
            Err(StoreError::AlreadyExists(_)) if !self.exists(key).await? => {
                self.create_once(key, payload).await
            }
            other => other,
        }
    }

    /// A member may not overwrite, so a provider can refuse a create on an
    /// existing key as denied rather than as existing; both mean it exists.
    async fn create_once(&self, key: &Path, payload: PutPayload) -> Result<()> {
        let result = self
            .inner
            .put_opts(key, payload, PutMode::Create.into())
            .await
            .map(drop)
            .map_err(remote(key));
        match result {
            Err(StoreError::PermissionDenied(_)) if self.exists(key).await? => {
                Err(StoreError::AlreadyExists(key.clone()))
            }
            other => other,
        }
    }
}

impl fmt::Debug for RemoteStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RemoteStore({})", self.inner)
    }
}

struct ByteCounter(u64);

impl io::Write for ByteCounter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0 += buf.len() as u64;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn remote(key: &Path) -> impl FnOnce(object_store::Error) -> StoreError + '_ {
    move |error| match error {
        object_store::Error::NotFound { .. } => StoreError::NotFound(key.clone()),
        object_store::Error::AlreadyExists { .. } | object_store::Error::Precondition { .. } => {
            StoreError::AlreadyExists(key.clone())
        }
        object_store::Error::PermissionDenied { .. }
        | object_store::Error::Unauthenticated { .. } => StoreError::PermissionDenied(key.clone()),
        other if caused_by::<ListingRefused>(&other).is_some() => {
            StoreError::PermissionDenied(key.clone())
        }
        other if is_connectivity(&other) => StoreError::Unreachable(other),
        other => StoreError::Storage(other),
    }
}

fn is_connectivity(error: &object_store::Error) -> bool {
    caused_by::<HttpError>(error).is_some_and(|http| {
        matches!(
            http.kind(),
            HttpErrorKind::Connect | HttpErrorKind::Timeout | HttpErrorKind::Interrupted
        )
    })
}

fn caused_by<E: std::error::Error + 'static>(error: &object_store::Error) -> Option<&E> {
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(current) = source {
        if let Some(found) = current.downcast_ref() {
            return Some(found);
        }
        source = current.source();
    }
    None
}

#[cfg(test)]
mod tests;
