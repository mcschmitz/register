use std::collections::HashMap;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

use ulid::Ulid;
use unicode_normalization::UnicodeNormalization;

use crate::access::LOCAL_DIR;
use crate::model::ProjectId;
use crate::profile;
use crate::scan::{self, Glance, IgnoreRules};
use crate::versions::{Register, VersionsError};

/// A project on this computer as found by its last check.
#[derive(Clone, Debug)]
pub(super) struct Inspection {
    pub folder: String,
    pub checked_out: u64,
    /// The same as [`ProjectState::LocalChanges`](crate::versions::ProjectState) without asking
    /// the bucket for the latest version: files differ from the checked-out version, or the scan
    /// reported problems. While files are being written it is assumed, not confirmed.
    pub has_changes: bool,
    /// False while files that changed are still being written, so `has_changes` was decided
    /// without reading them. A later check settles it.
    pub settled: bool,
    /// Nothing is at the folder's name; see
    /// [`WorkingCopy::folder_missing`](crate::versions::WorkingCopy::folder_missing).
    pub missing: bool,
    /// A folder is at the name again but differs from what it held; see
    /// [`WorkingCopy::folder_returned`](crate::versions::WorkingCopy::folder_returned).
    pub returned: bool,
    pub rules: IgnoreRules,
}

/// `None` when the project is not on this computer. Waits while another operation uses the
/// project, so it runs in a task of its own.
///
/// Reads no file content while a changed file was modified less than `settle` before `now`,
/// as during a recording: such a folder counts as changed. Otherwise files whose metadata
/// differs from the project's scan cache are hashed once.
pub(super) async fn inspect(
    register: &Register,
    project: ProjectId,
    now: SystemTime,
    settle: Duration,
) -> Result<Option<Inspection>, VersionsError> {
    let mut copy = register.working_copy(project).await?;
    let (Some(path), Some(checked_out)) = (copy.folder(), copy.checked_out()) else {
        return Ok(None);
    };
    let base = checked_out.clone();
    let cache = copy.cache();
    let folder = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tracked = copy.tracked()?;
    let (rules, glance) = tokio::task::spawn_blocking(move || {
        scan::refuse_link(&path)?;
        let rules = profile::detect(&path).ignore_rules().keeping(&tracked);
        let glance = scan::glance(&path, &rules, &cache);
        Ok::<_, io::Error>((rules, glance))
    })
    .await
    .map_err(io::Error::other)??;
    let inspection = |has_changes, settled| Inspection {
        folder: folder.clone(),
        checked_out: base.number,
        has_changes,
        settled,
        missing: false,
        returned: false,
        rules: rules.clone(),
    };
    // Nobody is working on a folder that is not the project's until it has been compared.
    if copy.folder_returned().await? {
        return match copy.scan(&rules).await {
            Ok(scan) => Ok(Some(inspection(scan.files != base.files, true))),
            Err(VersionsError::FolderReturned(_)) => Ok(Some(Inspection {
                returned: true,
                ..inspection(false, true)
            })),
            Err(e) => Err(e),
        };
    }
    let glance = match glance {
        Ok(glance) => glance,
        // Nobody is working on a folder that is gone; its old name stays watched for its return.
        Err(_) if copy.folder_missing().await? => {
            return Ok(Some(Inspection {
                missing: true,
                ..inspection(false, true)
            }));
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Err(VersionsError::FolderNotFound(folder));
        }
        Err(e) => return Err(e.into()),
    };
    match glance {
        Glance::Known(files) => return Ok(Some(inspection(files != base.files, true))),
        Glance::Unknown { last_modified }
            if last_modified.is_some_and(|modified| {
                now.duration_since(modified)
                    .map_or(true, |age| age < settle)
            }) =>
        {
            return Ok(Some(inspection(true, false)));
        }
        Glance::Unknown { .. } => {}
    }
    let scan = copy.scan(&rules).await?;
    let has_changes = scan.files != base.files || !scan.problems.is_empty();
    Ok(Some(inspection(has_changes, true)))
}

/// The projects with local state, from the names of `.register/projects/<id>.json`.
pub(super) async fn on_disk(root: &Path) -> io::Result<Vec<ProjectId>> {
    let mut entries = match tokio::fs::read_dir(root.join(LOCAL_DIR).join("projects")).await {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut projects = Vec::new();
    while let Some(entry) = entries.next_entry().await? {
        if let Some(project) = state_file_project(&entry.file_name().to_string_lossy()) {
            projects.push(project);
        }
    }
    Ok(projects)
}

fn state_file_project(name: &str) -> Option<ProjectId> {
    Ulid::from_string(name.strip_suffix(".json")?)
        .ok()
        .map(ProjectId)
}

/// Which project a changed path in the register folder belongs to.
#[derive(Debug)]
pub(super) struct FolderMap {
    roots: Vec<PathBuf>,
    folders: HashMap<String, (ProjectId, IgnoreRules)>,
}

impl FolderMap {
    /// `root` as given and as the system resolves it: macOS reports changes under the resolved
    /// path (`/private/var/…` for `/var/…`).
    pub fn new(root: &Path) -> Self {
        let mut roots = vec![root.to_path_buf()];
        if let Ok(resolved) = std::fs::canonicalize(root)
            && resolved != root
        {
            roots.push(resolved);
        }
        Self {
            roots,
            folders: HashMap::new(),
        }
    }

    pub fn set(&mut self, project: ProjectId, inspection: Option<&Inspection>) {
        self.folders.retain(|_, (id, _)| *id != project);
        if let Some(inspection) = inspection {
            self.folders.insert(
                folder_key(&inspection.folder),
                (project, inspection.rules.clone()),
            );
        }
    }

    pub fn projects(&self) -> impl Iterator<Item = ProjectId> + '_ {
        self.folders.values().map(|(project, _)| *project)
    }

    /// A project whose files or whose local state changed. Files the scan ignores, such as
    /// analysis files Live writes when it opens a project, do not count.
    pub fn project_of(&self, path: &Path) -> Option<ProjectId> {
        let relative = self
            .roots
            .iter()
            .find_map(|root| path.strip_prefix(root).ok())?;
        let mut names = relative.components().map(|component| match component {
            Component::Normal(name) => Some(name.to_string_lossy()),
            _ => None,
        });
        let first = names.next()??;
        if first.eq_ignore_ascii_case(LOCAL_DIR) {
            let (Some(Some(dir)), Some(Some(file)), None) =
                (names.next(), names.next(), names.next())
            else {
                return None;
            };
            return dir
                .eq_ignore_ascii_case("projects")
                .then(|| state_file_project(&file))
                .flatten();
        }
        let (project, rules) = self.folders.get(&folder_key(&first))?;
        let rest: Vec<_> = names.collect::<Option<_>>()?;
        (!is_ignored(rules, &rest)).then_some(*project)
    }
}

/// Folder names compared as macOS and Windows compare them.
fn folder_key(name: &str) -> String {
    name.nfc().collect::<String>().to_lowercase()
}

/// Whether the path, or a folder it is in, is ignored. Whether a removed path was a folder is
/// unknown, so its last name is tried both ways.
fn is_ignored(rules: &IgnoreRules, names: &[std::borrow::Cow<'_, str>]) -> bool {
    let mut path = String::new();
    for (index, name) in names.iter().enumerate() {
        if index > 0 {
            path.push('/');
        }
        path.push_str(name);
        let last = index + 1 == names.len();
        if rules.is_ignored(&path, true) || (last && rules.is_ignored(&path, false)) {
            return true;
        }
    }
    false
}
