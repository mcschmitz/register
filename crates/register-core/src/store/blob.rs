use std::path::{Path as FsPath, PathBuf};

use futures::{StreamExt, TryStreamExt, stream};
use object_store::path::Path;
use object_store::{ObjectStoreExt, WriteMultipart};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};

use super::{RemoteStore, Result, StoreError, keys, remote};
use crate::model::{ContentHash, ProjectId};

const MULTIPART_THRESHOLD: u64 = 32 * 1024 * 1024;
const PART_SIZE: usize = 8 * 1024 * 1024;
const PARTS_IN_FLIGHT: usize = 4;
const READ_CHUNK: usize = 1024 * 1024;
/// Downloads land in a temporary file with this prefix next to their destination.
pub const DOWNLOAD_TEMP_PREFIX: &str = ".register-download-";

#[derive(Debug, PartialEq, Eq)]
pub enum Uploaded {
    Stored,
    AlreadyPresent,
}

/// Moved since the previous call to a [`Progress`]: bytes, and files that are complete.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Transferred {
    pub bytes: u64,
    pub files: u64,
}

pub type Progress<'a> = &'a (dyn Fn(Transferred) + Send + Sync);

impl RemoteStore {
    /// Uploads `file`, whose content the caller hashed as `hash`. Fails with
    /// [`StoreError::FileChanged`] if the content read now hashes differently.
    pub async fn upload_blob(
        &self,
        project: ProjectId,
        file: &FsPath,
        hash: ContentHash,
        progress: Progress<'_>,
    ) -> Result<Uploaded> {
        let key = keys::blob(project, &hash);
        if self.exists(&key).await? {
            return Ok(Uploaded::AlreadyPresent);
        }
        let reader = tokio::fs::File::open(file).await?;
        self.store_blob(&key, reader, file, hash, progress).await
    }

    /// Like [`upload_blob`](Self::upload_blob), reading `reader`, which the caller opened from
    /// `file`.
    pub async fn upload_opened_blob(
        &self,
        project: ProjectId,
        reader: tokio::fs::File,
        file: &FsPath,
        hash: ContentHash,
        progress: Progress<'_>,
    ) -> Result<Uploaded> {
        let key = keys::blob(project, &hash);
        if self.exists(&key).await? {
            return Ok(Uploaded::AlreadyPresent);
        }
        self.store_blob(&key, reader, file, hash, progress).await
    }

    async fn store_blob(
        &self,
        key: &Path,
        mut reader: tokio::fs::File,
        file: &FsPath,
        hash: ContentHash,
        progress: Progress<'_>,
    ) -> Result<Uploaded> {
        let size = reader.metadata().await?.len();
        let uploaded = if size <= MULTIPART_THRESHOLD {
            self.upload_whole(key, &mut reader, file, hash, progress)
                .await
        } else {
            self.upload_parts(key, &mut reader, file, hash, progress)
                .await
        };
        match uploaded {
            Ok(()) => Ok(Uploaded::Stored),
            Err(StoreError::AlreadyExists(_)) => Ok(Uploaded::AlreadyPresent),
            // A member may not overwrite, so a blob someone else stored in the
            // meantime is refused rather than reported as existing.
            Err(StoreError::PermissionDenied(_)) if self.exists(key).await? => {
                Ok(Uploaded::AlreadyPresent)
            }
            Err(e) => Err(e),
        }
    }

    async fn upload_whole(
        &self,
        key: &Path,
        reader: &mut tokio::fs::File,
        file: &FsPath,
        hash: ContentHash,
        progress: Progress<'_>,
    ) -> Result<()> {
        let mut content = Vec::new();
        reader.read_to_end(&mut content).await?;
        if ContentHash::of(&content) != hash {
            return Err(StoreError::FileChanged(file.to_owned()));
        }
        let size = content.len() as u64;
        self.create(key, content.into()).await?;
        progress(Transferred {
            bytes: size,
            files: 1,
        });
        Ok(())
    }

    async fn upload_parts(
        &self,
        key: &Path,
        reader: &mut tokio::fs::File,
        file: &FsPath,
        hash: ContentHash,
        progress: Progress<'_>,
    ) -> Result<()> {
        let upload = self.inner.put_multipart(key).await.map_err(remote(key))?;
        let mut writer = WriteMultipart::new_with_chunk_size(upload, PART_SIZE);
        match stream_parts(reader, &mut writer, progress).await {
            Ok(actual) if actual == hash => {
                writer.finish().await.map_err(remote(key))?;
                progress(Transferred { bytes: 0, files: 1 });
                Ok(())
            }
            Ok(_) => {
                let _ = writer.abort().await;
                Err(StoreError::FileChanged(file.to_owned()))
            }
            Err(e) => {
                let _ = writer.abort().await;
                Err(e.into_store_error(key))
            }
        }
    }

    /// Writes the blob to `dest` only after its content has been verified;
    /// an existing file at `dest` is replaced. Stops as soon as more than `size` bytes
    /// arrive, so a replaced blob cannot fill the disk before its hash is checked.
    pub async fn download_blob(
        &self,
        project: ProjectId,
        hash: ContentHash,
        size: u64,
        dest: &FsPath,
        progress: Progress<'_>,
    ) -> Result<()> {
        let key = keys::blob(project, &hash);
        let dir = dest
            .parent()
            .ok_or_else(|| std::io::Error::other("download destination has no parent folder"))?;
        tokio::fs::create_dir_all(dir).await?;
        let mut body = self
            .inner
            .get(&key)
            .await
            .map_err(remote(&key))?
            .into_stream();
        let mut builder = tempfile::Builder::new();
        builder.prefix(DOWNLOAD_TEMP_PREFIX);
        // The default 0600 would make downloaded files owner-only; this lets
        // the umask decide, as for any newly created file.
        #[cfg(unix)]
        builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o666));
        let temp = builder.tempfile_in(dir)?;
        let mut writer = tokio::fs::File::from_std(temp.as_file().try_clone()?);
        let mut hasher = blake3::Hasher::new();
        let mut received = 0;
        while let Some(chunk) = body.try_next().await.map_err(remote(&key))? {
            received += chunk.len() as u64;
            if received > size {
                return Err(StoreError::Integrity(key));
            }
            hasher.update(&chunk);
            writer.write_all(&chunk).await?;
            progress(Transferred {
                bytes: chunk.len() as u64,
                files: 0,
            });
        }
        writer.sync_all().await?;
        drop(writer);
        if ContentHash::from(hasher.finalize()) != hash {
            return Err(StoreError::Integrity(key));
        }
        temp.persist(dest).map_err(|e| e.error)?;
        progress(Transferred { bytes: 0, files: 1 });
        Ok(())
    }

    /// Uploads up to `parallel` files at a time and stops at the first error.
    pub async fn upload_blobs(
        &self,
        project: ProjectId,
        files: impl IntoIterator<Item = (PathBuf, ContentHash)>,
        parallel: usize,
        progress: Progress<'_>,
    ) -> Result<Vec<Uploaded>> {
        stream::iter(files)
            .map(|(file, hash)| async move {
                self.upload_blob(project, &file, hash, progress).await
            })
            .buffered(parallel.max(1))
            .try_collect()
            .await
    }

    /// Downloads up to `parallel` blobs, given by hash and size, at a time and stops at the
    /// first error.
    pub async fn download_blobs(
        &self,
        project: ProjectId,
        blobs: impl IntoIterator<Item = (ContentHash, u64, PathBuf)>,
        parallel: usize,
        progress: Progress<'_>,
    ) -> Result<()> {
        stream::iter(blobs)
            .map(|(hash, size, dest)| async move {
                self.download_blob(project, hash, size, &dest, progress)
                    .await
            })
            .buffer_unordered(parallel.max(1))
            .try_collect()
            .await
    }
}

enum PartError {
    Read(std::io::Error),
    Upload(object_store::Error),
}

impl PartError {
    fn into_store_error(self, key: &object_store::path::Path) -> StoreError {
        match self {
            Self::Read(e) => e.into(),
            Self::Upload(e) => remote(key)(e),
        }
    }
}

async fn stream_parts(
    reader: &mut (impl AsyncRead + Unpin),
    writer: &mut WriteMultipart,
    progress: Progress<'_>,
) -> Result<ContentHash, PartError> {
    let mut hasher = blake3::Hasher::new();
    let mut buffer = vec![0; READ_CHUNK];
    loop {
        let read = reader.read(&mut buffer).await.map_err(PartError::Read)?;
        if read == 0 {
            return Ok(hasher.finalize().into());
        }
        hasher.update(&buffer[..read]);
        writer
            .wait_for_capacity(PARTS_IN_FLIGHT)
            .await
            .map_err(PartError::Upload)?;
        writer.write(&buffer[..read]);
        progress(Transferred {
            bytes: read as u64,
            files: 0,
        });
    }
}
