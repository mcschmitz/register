use register_core::engine::{
    self, BackupInfo, ChangePreview, FileChange, FileProblem, FolderComparison, ProjectStatus,
    ProjectSummary, RelPath, SharePreview, VersionInfo, Warning,
};
use serde::Serialize;

pub(super) const OWN_SETUP_CODE_ONLY: &str = "A setup code is your owner access: whoever has one that \
    still works can open your register as its owner. Paste only a code you made yourself, in \
    your own account. A code someone else sent you can lead you into their storage.";

pub(super) fn others_after(mode: engine::OwnerAccessMode) -> &'static str {
    match mode {
        engine::OwnerAccessMode::AddOne => {
            "It gives this computer owner access and leaves your other computers theirs."
        }
        engine::OwnerAccessMode::ReplaceAll => {
            "It ends your owner access on every other computer: use it after a computer was \
             lost or a setup code may have leaked."
        }
    }
}

pub(super) fn devices_text(devices: &engine::OwnerDevices) -> String {
    let mut lines: Vec<String> = (devices.devices.iter())
        .map(|device| {
            let mut line = format!(
                "{}  {}",
                device.id,
                device.name.as_deref().unwrap_or("(no name)")
            );
            if let Some(added) = device.added {
                line.push_str(&format!(", added {}", added.local_date()));
            }
            if device.this_computer {
                line.push_str("  (this computer)");
            }
            line
        })
        .collect();
    lines.push(match devices.ending_takes_effect {
        engine::EndingTakesEffect::WithinAMinute => {
            "Ending a computer's owner access takes effect within a minute.".into()
        }
        engine::EndingTakesEffect::WithinAnHour => {
            "Ending a computer's owner access can take up to an hour to take effect.".into()
        }
    });
    lines.join("\n")
}

pub(super) fn list_text(list: &engine::ProjectList) -> String {
    let mut lines: Vec<String> = (list.projects.iter())
        .map(|p| {
            let local = p.local_version.map(|v| format!(", here v{v}"));
            let local = local.or_else(|| p.existing_folder.then(|| ", folder here".to_owned()));
            format!(
                "{}  v{}  {}{}{}{}",
                p.name,
                p.latest.number,
                to_text(&p.status),
                local.unwrap_or_default(),
                missing_text(p),
                activity_text(&p.activity)
            )
        })
        .collect();
    lines.extend(
        list.unreadable
            .iter()
            .map(|p| format!("{}  {}", p.id, p.reason)),
    );
    lines.join("\n")
}

pub(super) fn status_text(d: &engine::ProjectDetail) -> String {
    let mut lines = vec![
        format!("{}  {}", d.summary.name, to_text(&d.summary.status)),
        format!("latest: {}", version_text(&d.summary.latest)),
    ];
    lines[0] += &activity_text(&d.summary.activity);
    if let Some(local) = d.summary.local_version {
        lines.push(format!("here: v{local}"));
    }
    if d.summary.existing_folder {
        lines.push(format!(
            "a folder {:?} is here; `compare` it with the shared version",
            d.summary.name
        ));
    }
    if d.summary.status == ProjectStatus::FolderReturned {
        lines.push(format!(
            "The folder {:?} is back but differs from v{}, the version on this \
             computer. Nothing uses it until you `compare` it with that version; \
             to keep it out, rename it.",
            folder_name(&d.summary),
            d.summary.local_version.unwrap_or_default(),
        ));
    }
    if d.summary.status == ProjectStatus::FolderMissing {
        lines.push(format!(
            "There is no folder {:?} in the register folder anymore. If it was renamed \
             or moved, give it its old name back inside the register folder. If it was \
             deleted, download the project again: a new folder {:?} gets the latest \
             version, and nothing else changes.",
            folder_name(&d.summary),
            d.summary.name,
        ));
        lines.push(format!(
            "If it is in the register folder under another name, use it there: \
             `register compare {:?} --folder NAME`; the name others see stays.",
            d.summary.name
        ));
    }
    lines.extend(d.local_file_changes.iter().map(change_text));
    lines.extend(d.problems.iter().map(problem_text));
    lines.join("\n")
}

pub(super) fn new_folder_text(f: &engine::NewFolder) -> String {
    let hint = (f.missing_project.as_ref()).map(|project| {
        format!(
            "  (holds the files of {project:?}, whose folder is missing; to \
             keep it as that project, give it its old name back or use it \
             with `register compare {project:?} --folder {:?}`)",
            f.name
        )
    });
    format!(
        "{}  {} files, {}{}",
        f.name,
        f.file_count,
        size(f.size_bytes),
        hint.unwrap_or_default()
    )
}

fn folder_name(project: &ProjectSummary) -> String {
    (project.folder.as_deref())
        .and_then(|folder| folder.file_name())
        .map_or_else(
            || project.name.clone(),
            |name| name.to_string_lossy().into_owned(),
        )
}

fn missing_text(project: &ProjectSummary) -> String {
    let folder = folder_name(project);
    if project.folder.is_some() && folder != project.name {
        return match project.status {
            ProjectStatus::FolderMissing => format!(", no folder {folder:?}"),
            _ => format!(", in folder {folder:?}"),
        };
    }
    match project.status {
        ProjectStatus::FolderMissing => format!(", no folder {:?}", folder_name(project)),
        ProjectStatus::FolderReturned => {
            format!(", folder {:?} is back; compare it", folder_name(project))
        }
        _ => String::new(),
    }
}

/// The JSON name of a value, such as "up-to-date".
pub(super) fn to_text<T: Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(text)) => text,
        _ => String::new(),
    }
}

pub(super) fn problem_texts(problems: &[engine::BucketProblem]) -> Vec<String> {
    problems.iter().map(ToString::to_string).collect()
}

/// What the owner should know about new owner access, each on a line of its own.
pub(super) fn access_notes(
    problems: &[engine::BucketProblem],
    rights: engine::MemberRights,
    kept: &str,
) -> String {
    let mut notes = String::new();
    if !problems.is_empty() {
        notes += &format!(
            "\nThe storage is not set up safely: {}. Restore these settings at the provider.",
            problem_texts(problems).join(", ")
        );
    }
    if rights == engine::MemberRights::Unconfirmed {
        notes += &format!(
            "\nThe provider could not say whether this access can invite and remove members. It \
             is {kept} anyway. If inviting or removing a member keeps failing, the user guide \
             explains what to check."
        );
    }
    notes
}

pub(super) fn version_text(v: &VersionInfo) -> String {
    let mut text = format!(
        "v{}  {}  {}",
        v.number,
        v.published_at.unwrap_or(v.created_at).utc_minutes(),
        v.author.name
    );
    if v.deleted {
        text += "  moved to the trash";
    }
    if let Some(from) = v.restored_from {
        text += &format!("  restored v{from}");
    }
    let c = &v.changes;
    text += &format!("  +{} ~{} -{}", c.added, c.changed, c.removed);
    if !v.message.is_empty() {
        text += &format!("  {}", v.message);
    }
    text
}

fn activity_text(activity: &[engine::Activity]) -> String {
    let working: Vec<String> = (activity.iter())
        .map(|a| format!("{} working since {}", a.member.name, a.since.utc_minutes()))
        .collect();
    working.iter().map(|w| format!("  {w}")).collect()
}

pub(super) fn update_text(update: &engine::ActivityUpdate) -> String {
    use engine::ActivityUpdate as U;
    match update {
        U::Watching { watching: true } => "watching the register folder".into(),
        U::Watching { watching: false } => {
            "cannot watch the register folder; checking it regularly".into()
        }
        U::LocalChanges {
            project,
            has_changes,
            others,
        } => format!(
            "{project}: {}{}",
            if *has_changes {
                "unshared changes"
            } else {
                "no unshared changes"
            },
            activity_text(others)
        ),
        U::Polled {
            latest_changed,
            newer_versions,
            activity_changed,
        } => {
            let mut lines: Vec<String> = (latest_changed.iter())
                .map(|l| format!("{}: latest is v{}", l.project, l.latest))
                .collect();
            lines.extend(newer_versions.iter().map(|n| {
                format!(
                    "{}: v{} is newer than v{} here",
                    n.project, n.latest, n.local_version
                )
            }));
            lines.extend(activity_changed.iter().map(|a| match a.others.is_empty() {
                true => format!("{}: nobody else is working on it", a.project),
                false => format!("{}:{}", a.project, activity_text(&a.others)),
            }));
            lines.join("\n")
        }
        U::Failed {
            project: Some(project),
            reason,
            ..
        } => format!("{project}: {reason}"),
        U::Failed {
            project: None,
            reason,
            ..
        } => reason.clone(),
    }
}

fn change_text(change: &FileChange) -> String {
    format!("{:>8}  {}", to_text(&change.kind), change.path)
}

pub(super) fn problem_text(problem: &FileProblem) -> String {
    let other = problem.other_path.as_ref().map(|o| format!(" and {o}"));
    format!(
        " problem  {}{}: {}",
        problem.path,
        other.unwrap_or_default(),
        to_text(&problem.reason)
    )
}

pub(super) fn warning_text(warning: &Warning) -> String {
    match warning {
        Warning::SampleOutsideProject { set, sample, pack } => match pack {
            Some(pack) => format!("{set}: {sample} comes from the Live Pack {pack}"),
            None => format!("{set}: {sample} is outside the project"),
        },
        Warning::SampleMissing { set, sample } => format!("{set}: {sample} is missing"),
        Warning::SetUnreadable { set, reason } => format!("{set} could not be read: {reason}"),
    }
}

pub(super) fn share_preview_text(p: &SharePreview) -> String {
    let mut lines = vec![format!(
        "v{}: up to {} to upload",
        p.next_version,
        size(p.upload_bytes)
    )];
    lines.extend(p.changes.iter().map(change_text));
    lines.extend(p.problems.iter().map(problem_text));
    lines.extend((p.warnings.iter()).map(|w| format!(" warning  {}", warning_text(w))));
    lines.join("\n")
}

pub(super) fn change_preview_text(p: &ChangePreview) -> String {
    let mut lines = vec![format!(
        "v{}: up to {} to download",
        p.target_version,
        size(p.download_bytes)
    )];
    lines.extend(p.changes.iter().map(change_text));
    for conflict in &p.conflicts {
        let copy = conflict
            .copy
            .as_ref()
            .map(|c| format!(", yours kept as {c}"));
        lines.push(format!(
            "conflict  {} ({}{})",
            conflict.path,
            to_text(&conflict.choice),
            copy.unwrap_or_default()
        ));
    }
    lines.extend(p.backed_up.iter().map(|path| format!("  backup  {path}")));
    lines.extend(p.kept_local.iter().map(|path| format!("    kept  {path}")));
    lines.join("\n")
}

pub(super) fn list(paths: &[RelPath]) -> String {
    let paths: Vec<&str> = paths.iter().map(RelPath::as_str).collect();
    paths.join(", ")
}

/// A comparison as the command shows it, with the code for the files a folder that came back
/// lacks, which `--missing` gives back.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Compared {
    #[serde(flatten)]
    pub(super) comparison: FolderComparison,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) missing_code: Option<String>,
}

pub(super) fn comparison_text(shown: &Compared) -> String {
    let c = &shown.comparison;
    if c.reconnected {
        return format!(
            "the folder {:?} is as this computer had it at v{}; it is the project's folder on \
             this computer now",
            c.folder, c.target_version
        );
    }
    let only_shared = match c.folder_returned {
        true => "not in the folder",
        false => "only shared",
    };
    let mut lines = vec![format!(
        "compared with v{}: {} the same, {} {only_shared}, {} only here, {} different; up to {} \
         to download",
        c.target_version,
        c.same.len(),
        c.only_shared.len(),
        c.only_here.len(),
        c.conflicts.len(),
        size(c.download_bytes)
    )];
    if !c.in_common && c.folder_returned {
        lines.push(format!(
            "nothing in this folder is in v{}; if it is another project, rename it",
            c.target_version
        ));
    } else if !c.in_common {
        lines.push(
            "nothing in this folder is in the shared version; if it is another project, rename \
             it and download the shared one instead"
                .to_owned(),
        );
    }
    if let Some(code) = &shown.missing_code {
        lines.push(format!(
            "the folder lacks files of this version; with --use, say whether they come back \
             (--absent bring-back) or stay removed (--absent keep-removed), with --missing {code}"
        ));
    }
    lines.extend(c.only_shared.iter().map(|f| format!("+ {}", f.path)));
    lines.extend(
        c.only_here
            .iter()
            .map(|f| format!("  {}  (only here, stays)", f.path)),
    );
    for conflict in &c.conflicts {
        let copy = conflict
            .copy
            .as_ref()
            .map(|c| format!(", yours kept as {c}"));
        lines.push(format!(
            "~ {}  (different; {}{})",
            conflict.path,
            to_text(&conflict.choice),
            copy.unwrap_or_default()
        ));
    }
    lines.join("\n")
}

pub(super) fn backup_text(backup: Option<&BackupInfo>) -> String {
    backup
        .map(|b| format!("; unshared files were moved to {}", b.folder.display()))
        .unwrap_or_default()
}

pub(super) fn size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1000 {
        return format!("{bytes} bytes");
    }
    let mut value = bytes as f64 / 1000.0;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}
