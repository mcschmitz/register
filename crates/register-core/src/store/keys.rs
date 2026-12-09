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

pub fn activities(project: ProjectId) -> Path {
    Path::from_iter(["activity", &project.to_string()])
}

pub fn activity(project: ProjectId, event: Ulid) -> Path {
    activities(project).join(format!("{event}.json"))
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
