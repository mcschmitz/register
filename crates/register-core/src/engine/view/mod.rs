//! What the engine hands to an application. The JSON form follows the field names of the
//! desktop app's `src/engine/types.ts`.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::activity::Activity;
use crate::maintenance;
use crate::model::{Author, FileEntry, MemberId, ProjectId, RegisterId, RelPath, Version};
use crate::profile::{self, Details, LiveVersion, Warning};
use crate::scan::{Diff, Problem, diff};
use crate::store::{Bucket, RemoteLocation};
use crate::timestamp::Timestamp;
use crate::versions::{self, Absent, Backup, Choice};

/// Bytes and files of distinct content among `entries`.
pub(super) fn totals<'a>(entries: impl IntoIterator<Item = &'a FileEntry>) -> (u64, u64) {
    let mut seen = HashSet::new();
    entries
        .into_iter()
        .filter(|entry| seen.insert(entry.hash))
        .fold((0, 0), |(bytes, files), entry| {
            (bytes + entry.size, files + 1)
        })
}
