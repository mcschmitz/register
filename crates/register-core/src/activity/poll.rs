use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::Duration;

use object_store::path::Path;
use ulid::Ulid;

use super::events::{self, Activity, EventCache, Working};
use crate::model::ProjectId;
use crate::store::{RemoteStore, StoreError, keys};
use crate::timestamp::Timestamp;

/// What changed in the bucket since the previous poll.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PollReport {
    /// Projects whose latest version number changed, including new projects; on the first
    /// poll, every project.
    pub latest_changed: Vec<(ProjectId, u64)>,
    /// Projects on this computer whose checked-out version is older than the latest. Each new
    /// latest version is reported once.
    pub newer_versions: Vec<NewerVersion>,
    /// Projects whose activity changed, with who is working on them now (possibly nobody).
    pub activity_changed: Vec<(ProjectId, Vec<Working>)>,
    /// Activity events in the window that could not be read.
    pub unreadable_events: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NewerVersion {
    pub project: ProjectId,
    pub checked_out: u64,
    pub latest: u64,
}

#[derive(Debug, Default)]
pub(super) struct Poller {
    latest: Option<HashMap<ProjectId, u64>>,
    reported_newer: HashMap<ProjectId, u64>,
    activity: Activity,
    cache: EventCache,
}

impl Poller {
    pub fn activity(&self) -> &Activity {
        &self.activity
    }

    /// Two listing requests while nothing happened: the version keys of all projects and the
    /// recent activity events. Each new activity event costs one more request, once.
    pub async fn poll(
        &mut self,
        store: &RemoteStore,
        checked_out: &HashMap<ProjectId, u64>,
        now: Timestamp,
        window: Duration,
    ) -> Result<PollReport, StoreError> {
        let latest = latest_versions(store).await?;
        let listed = events::fetch(store, now, window, &mut self.cache).await?;
        let mut activity = events::derive(&listed, now, window);
        let mut report = PollReport {
            unreadable_events: activity.unreadable,
            ..PollReport::default()
        };

        let previous = self.latest.take();
        report.latest_changed = (latest.iter())
            .filter(|(project, number)| {
                previous.as_ref().and_then(|p| p.get(project)) != Some(number)
            })
            .map(|(project, number)| (*project, *number))
            .collect();
        report.latest_changed.sort_unstable();
        self.reported_newer
            .retain(|project, reported| latest.get(project) == Some(reported));
        for (&project, &number) in &latest {
            let Some(&checked_out) = checked_out.get(&project) else {
                continue;
            };
            if checked_out < number && self.reported_newer.insert(project, number) != Some(number) {
                report.newer_versions.push(NewerVersion {
                    project,
                    checked_out,
                    latest: number,
                });
            }
        }
        report
            .newer_versions
            .sort_unstable_by_key(|newer| newer.project);
        self.latest = Some(latest);

        keep_earlier_since(&self.activity.projects, &mut activity.projects);
        let projects: BTreeSet<_> = (self.activity.projects.keys())
            .chain(activity.projects.keys())
            .copied()
            .collect();
        for project in projects {
            let current = activity.projects.get(&project);
            if self.activity.projects.get(&project) != current {
                report
                    .activity_changed
                    .push((project, current.cloned().unwrap_or_default()));
            }
        }
        self.activity = activity;
        Ok(report)
    }
}

/// A member who was already working keeps the time from the previous poll, so that repeated
/// events, whose derived times differ by the moments spent writing them, do not count as a
/// change.
fn keep_earlier_since(
    previous: &BTreeMap<ProjectId, Vec<Working>>,
    current: &mut BTreeMap<ProjectId, Vec<Working>>,
) {
    for (project, working) in current {
        let Some(before) = previous.get(project) else {
            continue;
        };
        for member in working.iter_mut() {
            if let Some(earlier) = before.iter().find(|b| b.member == member.member) {
                member.since = earlier.since;
            }
        }
        working.sort_by_key(|working| (working.since, working.member.id, working.device));
    }
}

/// The highest version number of every project, from one recursive listing of `projects/`.
async fn latest_versions(store: &RemoteStore) -> Result<HashMap<ProjectId, u64>, StoreError> {
    let mut latest = HashMap::new();
    for object in store.list_all(&keys::projects(), None).await? {
        let Some((project, number)) = version_key(&object.location) else {
            continue;
        };
        let highest = latest.entry(project).or_insert(number);
        *highest = number.max(*highest);
    }
    Ok(latest)
}

fn version_key(key: &Path) -> Option<(ProjectId, u64)> {
    let project = ProjectId(Ulid::from_string(key.parts().nth(1)?.as_ref()).ok()?);
    let number = keys::version_number(key)?;
    (number > 0 && *key == keys::version(project, number)).then_some((project, number))
}
