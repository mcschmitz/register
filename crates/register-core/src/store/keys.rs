//! Object keys of the remote layout, relative to the register's prefix.

use object_store::path::Path;
use ulid::Ulid;

use crate::model::{ContentHash, ProjectId};

pub fn register() -> Path {
    Path::from("register.json")
}

/// Every project's content, one folder per project.
pub fn blobs() -> Path {
    Path::from("blobs")
}

/// A project's content. Outside `projects/`, so that listing every version record stays one
/// request per 1,000 versions however many files the projects hold.
pub fn project_blobs(project: ProjectId) -> Path {
    blobs().join(project.to_string())
}

pub fn blob(project: ProjectId, hash: &ContentHash) -> Path {
    let hex = hash.to_string();
    project_blobs(project).join(&hex[..2]).join(hex)
}

pub fn projects() -> Path {
    Path::from("projects")
}

/// Everything under `projects/` that belongs to the project.
pub fn project(project: ProjectId) -> Path {
    projects().join(project.to_string())
}

pub fn versions(project: ProjectId) -> Path {
    self::project(project).join("v")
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

/// The register's settings, a numbered sequence like a project's versions.
pub fn settings() -> Path {
    Path::from("settings")
}

pub fn setting(number: u64) -> Path {
    settings().join(format!("{number:08}.json"))
}

pub fn clocks() -> Path {
    Path::from("clock")
}

/// A throwaway object whose storage timestamp tells the storage's time.
pub fn clock(probe: Ulid) -> Path {
    clocks().join(format!("{probe}.json"))
}

/// The project whose content or versions a key holds.
pub fn owner(key: &Path) -> Option<ProjectId> {
    let mut parts = key.parts();
    let area = parts.next()?;
    if area.as_ref() != "projects" && area.as_ref() != "blobs" {
        return None;
    }
    Ulid::from_string(parts.next()?.as_ref())
        .ok()
        .map(ProjectId)
}

/// The project a `projects/<id>` or `blobs/<id>` listing entry belongs to.
pub fn project_id(dir: &Path) -> Option<ProjectId> {
    Ulid::from_string(dir.filename()?).ok().map(ProjectId)
}

/// The number of a `projects/<id>/v/<number>.json` or `settings/<number>.json` key.
pub fn version_number(key: &Path) -> Option<u64> {
    let digits = key.filename()?.strip_suffix(".json")?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// The project and number of a `projects/<id>/v/<number>.json` key.
pub fn version_key(key: &Path) -> Option<(ProjectId, u64)> {
    let project = ProjectId(Ulid::from_string(key.parts().nth(1)?.as_ref()).ok()?);
    let number = version_number(key).filter(|&number| number > 0)?;
    (*key == version(project, number)).then_some((project, number))
}
