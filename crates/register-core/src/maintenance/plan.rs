use std::collections::{BTreeMap, HashSet};

use chrono::{DateTime, TimeDelta, Utc};
use object_store::path::Path;
use ulid::Ulid;

use super::survey::{Record, Survey};
use super::{MaintenanceError, QUARANTINE, Request, Result, YOUNG};
use crate::model::{ContentHash, ProjectId};
use crate::store::keys;

/// What a pass erases, from one survey of the register. Previews show it; running carries out
/// the same plan.
#[derive(Debug, Default)]
pub struct Plan {
    /// Version records to delete, per project.
    pub erasures: Vec<Erasure>,
    /// Content no remaining version refers to, moved to `erasing/`.
    pub quarantine: Vec<Content>,
    /// While any exists, nothing is deleted.
    pub blocked: Vec<Blocked>,
    /// Content a version refers to again, with the copies it can come back from.
    pub(super) repair: Vec<(ContentHash, Vec<Ulid>)>,
    /// Copies whose original is gone and whose quarantine has not started yet.
    pub(super) mark: Vec<(ContentHash, Ulid)>,
    /// Copies past their quarantine, their markers and leftover clock objects.
    pub(super) delete: Vec<Path>,
    /// The content the erased versions refer to, quarantined even when young.
    pub(super) erased_content: HashSet<ContentHash>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Erasure {
    pub project: ProjectId,
    pub name: String,
    /// Oldest first.
    pub numbers: Vec<u64>,
    /// All of the project's versions: it leaves the register.
    pub whole: bool,
    pub bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Content {
    pub hash: ContentHash,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blocked {
    pub project: ProjectId,
    pub number: u64,
    pub reason: Unreadable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unreadable {
    Damaged(String),
    NewerFormat(u32),
}

impl Plan {
    /// Bytes the erased versions and the quarantined content stop taking in the register.
    pub fn frees_bytes(&self) -> u64 {
        let records: u64 = self.erasures.iter().map(|erasure| erasure.bytes).sum();
        records
            + self
                .quarantine
                .iter()
                .map(|content| content.size)
                .sum::<u64>()
    }
}

/// The versions `request` erases.
pub(super) fn select(
    survey: &Survey,
    request: Request,
    now: DateTime<Utc>,
) -> Result<Vec<Erasure>> {
    let erasure =
        |project: ProjectId, records: &BTreeMap<u64, Record>, numbers: Vec<u64>| Erasure {
            project,
            name: (survey.latest_readable(project)).map_or_else(String::new, |v| v.name.clone()),
            whole: numbers.len() == records.len(),
            bytes: numbers.iter().map(|n| records[n].stored.size).sum(),
            numbers,
        };
    let in_trash = |records: &BTreeMap<u64, Record>| {
        let (_, latest) = records.last_key_value()?;
        latest.content.as_ref().ok().filter(|v| v.deleted)?;
        Some(latest.stored.at)
    };
    match request {
        Request::Expired => {
            let keep = TimeDelta::days(survey.trash_days.into());
            Ok((survey.projects.iter())
                .filter(|(_, records)| {
                    in_trash(records)
                        .and_then(|trashed| trashed.checked_add_signed(keep))
                        .is_some_and(|expires| expires <= now)
                })
                .map(|(&project, records)| {
                    erasure(project, records, records.keys().copied().collect())
                })
                .collect())
        }
        Request::Erase(project) => {
            let records =
                (survey.projects.get(&project)).ok_or(MaintenanceError::ProjectNotFound)?;
            in_trash(records).ok_or(MaintenanceError::NotInTrash)?;
            Ok(vec![erasure(
                project,
                records,
                records.keys().copied().collect(),
            )])
        }
        Request::Prune { project, below } => {
            let records =
                (survey.projects.get(&project)).ok_or(MaintenanceError::ProjectNotFound)?;
            // A trash marker is only ever published on top of a version with files, so the one
            // before the latest is also what bringing the project back restores.
            let kept: Vec<u64> = records.keys().rev().take(2).copied().collect();
            let numbers: Vec<u64> = (records.keys())
                .filter(|number| **number < below && !kept.contains(number))
                .copied()
                .collect();
            Ok(match numbers.is_empty() {
                true => Vec::new(),
                false => vec![erasure(project, records, numbers)],
            })
        }
    }
}

/// What to do with every piece of content once `erasures` are gone. `also_erased` is content
/// that versions erased earlier in the same pass referred to.
pub(super) fn plan(
    survey: &Survey,
    erasures: Vec<Erasure>,
    also_erased: &HashSet<ContentHash>,
    now: DateTime<Utc>,
) -> Plan {
    let is_erased = |project: &ProjectId, number: &u64| {
        (erasures.iter()).any(|e| e.project == *project && e.numbers.contains(number))
    };
    let mut plan = Plan {
        erased_content: also_erased.clone(),
        ..Plan::default()
    };
    let mut referenced = HashSet::new();
    for (project, records) in &survey.projects {
        for (number, record) in records {
            let version = match &record.content {
                Ok(version) => version,
                Err(reason) => {
                    plan.blocked.push(Blocked {
                        project: *project,
                        number: *number,
                        reason: reason.clone(),
                    });
                    continue;
                }
            };
            let hashes = version.files.iter().map(|file| file.hash);
            match is_erased(project, number) {
                true => plan.erased_content.extend(hashes),
                false => referenced.extend(hashes),
            }
        }
    }
    plan.erasures = erasures;
    let older_than = |at: DateTime<Utc>, age: TimeDelta| now - at >= age;

    for (hash, blob) in &survey.blobs {
        let collectable = older_than(blob.at, YOUNG) || plan.erased_content.contains(hash);
        if !referenced.contains(hash) && collectable {
            plan.quarantine.push(Content {
                hash: *hash,
                size: blob.size,
            });
        }
    }
    plan.quarantine.sort_by_key(|content| content.hash);

    for (hash, quarantined) in &survey.erasing {
        let expired = |copy: &Ulid| {
            (quarantined.gone.get(copy)).is_some_and(|&gone| older_than(gone, QUARANTINE))
        };
        let delete = |copy: &Ulid| {
            plan.delete.push(keys::erasing_copy(hash, *copy));
            plan.delete.push(keys::erasing_gone(hash, *copy));
        };
        if survey.blobs.contains_key(hash) {
            quarantined
                .copies
                .keys()
                .filter(|c| expired(c))
                .for_each(delete);
        } else if referenced.contains(hash) {
            if !quarantined.copies.is_empty() {
                let copies = quarantined.copies.keys().copied().collect();
                plan.repair.push((*hash, copies));
            }
        } else {
            let unmarked: Vec<_> = (quarantined.copies.keys())
                .filter(|copy| !quarantined.gone.contains_key(copy))
                .map(|copy| (*hash, *copy))
                .collect();
            if unmarked.is_empty() && quarantined.copies.keys().all(expired) {
                quarantined.copies.keys().for_each(delete);
            }
            plan.mark.extend(unmarked);
        }
        let leftover = (quarantined.gone.iter())
            .filter(|(copy, gone)| {
                !quarantined.copies.contains_key(copy) && older_than(**gone, QUARANTINE)
            })
            .map(|(copy, _)| keys::erasing_gone(hash, *copy));
        plan.delete.extend(leftover);
    }
    let clocks = survey.clocks.iter();
    plan.delete.extend(
        clocks
            .filter(|(_, at)| older_than(*at, YOUNG))
            .map(|(key, _)| key.clone()),
    );
    plan.delete.sort();
    plan.delete.dedup();
    plan
}
