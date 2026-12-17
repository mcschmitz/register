use std::collections::BTreeMap;
use std::fs::{self, File, Metadata};
use std::io::{self, Read};
use std::path::Path;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use crate::model::{ContentHash, RelPath};
use crate::timestamp::Timestamp;

/// Hashes from earlier scans, so files whose size and modification time have not changed are
/// not read again.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ScanCache(BTreeMap<RelPath, CachedHash>);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct CachedHash {
    size: u64,
    modified: Timestamp,
    hash: ContentHash,
}

/// A file modified this soon before a scan could be modified again without its time changing
/// (FAT-formatted drives store times in 2-second steps), so its hash is not cached.
const SETTLE_TIME: Duration = Duration::from_secs(3);

/// How far [`backdate`] moves a time back: [`SETTLE_TIME`] plus room for the time being rounded
/// to 2 seconds when it is set and when the file was written.
const BACKDATE: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Stamp {
    pub size: u64,
    pub modified: Option<SystemTime>,
}

impl Stamp {
    pub fn of(metadata: &Metadata) -> Self {
        Self {
            size: metadata.len(),
            modified: metadata.modified().ok(),
        }
    }
}

impl ScanCache {
    pub(super) fn get(&self, path: &RelPath, stamp: Stamp) -> Option<ContentHash> {
        let cached = self.0.get(path)?;
        let modified = Timestamp::from_system_time(stamp.modified?)?;
        (cached.size == stamp.size && cached.modified == modified).then_some(cached.hash)
    }

    /// No change made to the file after `hash` was taken can give it a time before `known_at`.
    pub(super) fn insert(
        &mut self,
        path: RelPath,
        stamp: Stamp,
        hash: ContentHash,
        known_at: SystemTime,
    ) {
        let Some(modified) = stamp.modified else {
            return;
        };
        let settled = known_at
            .duration_since(modified)
            .is_ok_and(|age| age >= SETTLE_TIME);
        if let (true, Some(modified)) = (settled, Timestamp::from_system_time(modified)) {
            self.0.insert(
                path,
                CachedHash {
                    size: stamp.size,
                    modified,
                    hash,
                },
            );
        }
    }

    /// `file` holds `hash` and has only been moved to `path` since it was backdated.
    pub(crate) fn insert_backdated(&mut self, path: RelPath, file: Backdated, hash: ContentHash) {
        self.insert(path, file.stamp, hash, file.written);
    }

    pub(crate) fn extend(&mut self, other: ScanCache) {
        self.0.extend(other.0);
    }

    #[cfg(test)]
    pub(super) fn contains(&self, path: &RelPath) -> bool {
        self.0.contains_key(path)
    }
}

/// A file whose time [`backdate`] moved back.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Backdated {
    stamp: Stamp,
    written: SystemTime,
}

/// Moves the modification time of `file`, which the app has written and nothing else writes to
/// yet, back to before it was written, so that its hash can be cached without reading it: any
/// later change gives it a time after it was written.
pub(crate) fn backdate(file: &Path) -> io::Result<Backdated> {
    let handle = File::options().write(true).open(file)?;
    let written = handle.metadata()?.modified()?;
    let earlier = written
        .checked_sub(BACKDATE)
        .ok_or_else(|| io::Error::other("modification time out of range"))?;
    handle.set_modified(earlier)?;
    drop(handle);
    Ok(Backdated {
        stamp: Stamp::of(&fs::symlink_metadata(file)?),
        written,
    })
}

pub(super) enum HashError {
    Io(io::Error),
    Changed,
}

impl From<io::Error> for HashError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

const BUFFER_SIZE: usize = 256 * 1024;

/// Hashes the file and confirms it still matches `expected`, the stamp taken before reading,
/// so a file another app is writing is reported rather than recorded half-written.
pub(super) fn hash_file(mut file: File, expected: Stamp) -> Result<ContentHash, HashError> {
    let mut hasher = blake3::Hasher::new();
    let mut buffer = vec![0; BUFFER_SIZE];
    let mut read = 0u64;
    loop {
        let n = match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        };
        hasher.update(&buffer[..n]);
        read += n as u64;
    }
    if read != expected.size || Stamp::of(&file.metadata()?) != expected {
        return Err(HashError::Changed);
    }
    Ok(hasher.finalize().into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_that_changes_after_its_stamp_was_taken_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Song.als");
        std::fs::write(&path, b"first save").unwrap();
        let stamp = Stamp::of(&std::fs::metadata(&path).unwrap());

        std::fs::write(&path, b"second save, still being written").unwrap();

        assert!(matches!(
            hash_file(File::open(&path).unwrap(), stamp),
            Err(HashError::Changed)
        ));
    }

    #[test]
    fn cache_written_by_earlier_releases_is_read_and_written_back_unchanged() {
        let hash = ContentHash::of(b"abc");
        let text = format!(
            r#"{{"Song.als":{{"size":3,"modified":"2026-12-09T19:05:00.123456700Z","hash":"{hash}"}}}}"#
        );

        let cache: ScanCache = serde_json::from_str(&text).unwrap();

        assert_eq!(serde_json::to_string(&cache).unwrap(), text);
        let modified = SystemTime::UNIX_EPOCH + Duration::new(1_796_843_100, 123_456_700);
        let stamp = Stamp {
            size: 3,
            modified: Some(modified),
        };
        assert_eq!(
            cache.get(&RelPath::new("Song.als").unwrap(), stamp),
            Some(hash)
        );
    }
}
