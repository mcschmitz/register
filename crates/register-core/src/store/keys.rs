//! Object keys of the remote layout, relative to the register's prefix.

use object_store::path::Path;
use ulid::Ulid;

use crate::model::{ContentHash, ProjectId};

pub fn register() -> Path {
    Path::from("register.json")
}

pub fn blob(hash: &ContentHash) -> Path {
    let hex = hash.to_string();
    Path::from_iter(["blobs", &hex[..2], &hex])
}

pub fn projects() -> Path {
    Path::from("projects")
}

pub fn versions(project: ProjectId) -> Path {
    Path::from_iter(["projects", &project.to_string(), "v"])
}

pub fn version(project: ProjectId, number: u64) -> Path {
    versions(project).join(format!("{number:08}.json"))
}

/// Flat and named by time, so that the recent events of every project are one listing.
pub fn activities() -> Path {
    Path::from("activity")
}

pub fn activity(event: Ulid) -> Path {
    activities().join(format!("{event}.json"))
}

/// The event id of an `activity/<ulid>.json` key.
pub fn activity_id(key: &Path) -> Option<Ulid> {
    let id = Ulid::from_string(key.filename()?.strip_suffix(".json")?).ok()?;
    (*key == activity(id)).then_some(id)
}

/// The project a `projects/<id>` listing entry belongs to.
pub fn project_id(dir: &Path) -> Option<ProjectId> {
    Ulid::from_string(dir.filename()?).ok().map(ProjectId)
}

/// The number of a `projects/<id>/v/<number>.json` key.
pub fn version_number(key: &Path) -> Option<u64> {
    let digits = key.filename()?.strip_suffix(".json")?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// Content on its way to being erased; see `maintenance`.
pub fn erasing() -> Path {
    Path::from("erasing")
}

fn erasing_blob(hash: &ContentHash) -> Path {
    erasing().join("blobs").join(hash.to_string())
}

/// One copy of a blob whose original was removed. Copies are named uniquely, so that apps
/// erasing at the same time never replace or delete each other's copy.
pub fn erasing_copy(hash: &ContentHash, copy: Ulid) -> Path {
    erasing_blob(hash).join(copy.to_string())
}

/// Created once the original of `copy` is seen to be gone; its storage timestamp is when the
/// quarantine of that copy started.
pub fn erasing_gone(hash: &ContentHash, copy: Ulid) -> Path {
    erasing_blob(hash).join(format!("{copy}.gone"))
}

/// A throwaway object whose storage timestamp tells the storage's time.
pub fn erasing_clock(probe: Ulid) -> Path {
    erasing().join("clock").join(format!("{probe}.json"))
}

/// What an object under `erasing/` is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Erasing {
    Copy(ContentHash, Ulid),
    Gone(ContentHash, Ulid),
    Clock,
}

pub fn erasing_kind(key: &Path) -> Option<Erasing> {
    let parts: Vec<_> = key.parts().collect();
    let kind = match parts.as_slice() {
        [_, clock, name] if clock.as_ref() == "clock" => {
            let id = Ulid::from_string(name.as_ref().strip_suffix(".json")?).ok()?;
            (*key == erasing_clock(id)).then_some(Erasing::Clock)?
        }
        [_, blobs, hash, name] if blobs.as_ref() == "blobs" => {
            let hash: ContentHash = hash.as_ref().parse().ok()?;
            match name.as_ref().strip_suffix(".gone") {
                Some(id) => Erasing::Gone(hash, Ulid::from_string(id).ok()?),
                None => Erasing::Copy(hash, Ulid::from_string(name.as_ref()).ok()?),
            }
        }
        _ => return None,
    };
    let canonical = match kind {
        Erasing::Copy(hash, copy) => erasing_copy(&hash, copy),
        Erasing::Gone(hash, copy) => erasing_gone(&hash, copy),
        Erasing::Clock => key.clone(),
    };
    (parts.first()?.as_ref() == "erasing" && *key == canonical).then_some(kind)
}

/// The hash of a `blobs/<first 2 hex>/<hash>` key.
pub fn blob_hash(key: &Path) -> Option<ContentHash> {
    let hash: ContentHash = key.filename()?.parse().ok()?;
    (*key == blob(&hash)).then_some(hash)
}

/// The project and number of a `projects/<id>/v/<number>.json` key.
pub fn version_key(key: &Path) -> Option<(ProjectId, u64)> {
    let parts: Vec<_> = key.parts().collect();
    let [_, id, _, _] = parts.as_slice() else {
        return None;
    };
    let project = ProjectId(Ulid::from_string(id.as_ref()).ok()?);
    let number = version_number(key).filter(|&number| number > 0)?;
    (*key == version(project, number)).then_some((project, number))
}
