use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

use super::events::{self, Working};
use super::local::{FolderMap, Inspection};
use super::poll::Poller;
use super::{Settings, Update};
use crate::model::{ActivityState, ProjectId};
use crate::store::StoreError;
use crate::timestamp::Timestamp;
use crate::versions::{Register, VersionsError};

/// This member's activity in a project as last written, or as found in the bucket at start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Mine {
    pub since: Timestamp,
    pub written: Timestamp,
}

/// Everything the monitor knows, without timers or watching, so that tests can drive it with
/// any clock.
#[derive(Debug)]
pub(super) struct Tracker {
    pub register: Register,
    pub settings: Settings,
    pub folders: FolderMap,
    /// Every project checked so far; `None` when it is not on this computer.
    local: HashMap<ProjectId, Option<Inspection>>,
    working: HashMap<ProjectId, Mine>,
    /// Until the first poll, this member's earlier events are unknown, and nothing is written.
    polled: bool,
    poller: Poller,
}

impl Tracker {
    pub fn new(register: Register, settings: Settings) -> Self {
        Self {
            folders: FolderMap::new(register.root()),
            register,
            settings,
            local: HashMap::new(),
            working: HashMap::new(),
            polled: false,
            poller: Poller::default(),
        }
    }

    /// Records the result of [`inspect`](super::local::inspect) and writes an event if this
    /// member's activity in the project changed.
    pub async fn checked(
        &mut self,
        project: ProjectId,
        inspection: Result<Option<Inspection>, VersionsError>,
        now: Timestamp,
    ) -> Vec<Update> {
        let inspection = match inspection {
            Ok(inspection) => inspection,
            Err(e) => {
                return vec![Update::Failed {
                    project: Some(project),
                    refused: false,
                    reason: e.to_string(),
                }];
            }
        };
        self.folders.set(project, inspection.as_ref());
        let had = self.has_changes(project);
        let was_away = self.away(project);
        let has = inspection.as_ref().is_some_and(|i| i.has_changes);
        let away = inspection
            .as_ref()
            .map_or((false, false), |i| (i.missing, i.returned));
        self.local.insert(project, inspection);
        let mut updates = Vec::new();
        if had != Some(has) || was_away.is_some_and(|was| was != away) {
            let others = (self.poller.activity().projects.get(&project))
                .map(|working| {
                    working
                        .iter()
                        .filter(|w| !self.is_mine(w))
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            updates.push(Update::LocalChanges {
                project,
                has_changes: has,
                others,
            });
        }
        updates.extend(self.reconcile(project, now).await);
        updates
    }

    /// Polls the bucket, then writes what this member's activity needs: events that are due
    /// again, and closing events for activity a crashed app left behind.
    pub async fn poll(&mut self, now: Timestamp) -> Vec<Update> {
        let checked_out = (self.local.iter())
            .filter_map(|(project, inspection)| Some((*project, inspection.as_ref()?.checked_out)))
            .collect();
        let polled = self
            .poller
            .poll(
                self.register.store(),
                &checked_out,
                now,
                self.settings.window,
            )
            .await;
        let report = match polled {
            Ok(report) => report,
            Err(e) => {
                return vec![Update::Failed {
                    project: None,
                    refused: matches!(e, StoreError::PermissionDenied(_)),
                    reason: e.to_string(),
                }];
            }
        };
        if !self.polled {
            self.polled = true;
            for (project, working) in &self.poller.activity().projects {
                if let Some(mine) = working.iter().find(|w| self.is_mine(w)) {
                    self.working.insert(
                        *project,
                        Mine {
                            since: mine.since,
                            written: mine.since,
                        },
                    );
                }
            }
        }
        let mut updates = vec![Update::Polled(report)];
        let projects: BTreeSet<_> = self
            .working
            .keys()
            .chain(self.local.keys())
            .copied()
            .collect();
        for project in projects {
            updates.extend(self.reconcile(project, now).await);
        }
        updates
    }

    /// Whether the last check of the project left its answer to a later check.
    pub fn unsettled(&self, project: ProjectId) -> bool {
        (self.local.get(&project).and_then(Option::as_ref)).is_some_and(|i| !i.settled)
    }

    /// Projects this member's activity is open for although they were never checked, such as
    /// one whose local copy was removed while the app was closed.
    pub fn unchecked(&self) -> Vec<ProjectId> {
        (self.working.keys())
            .filter(|project| !self.local.contains_key(project))
            .copied()
            .collect()
    }

    /// Whether the folder was missing, and whether it came back differing; `None` until the
    /// project has been checked.
    fn away(&self, project: ProjectId) -> Option<(bool, bool)> {
        let inspection = self.local.get(&project)?;
        Some(
            inspection
                .as_ref()
                .map_or((false, false), |i| (i.missing, i.returned)),
        )
    }

    /// Written by this register folder, or by this member's app from before devices were told
    /// apart, which may have been this one.
    fn is_mine(&self, working: &Working) -> bool {
        working.member.id == self.register.author().id
            && working
                .device
                .is_none_or(|device| device == self.register.device())
    }

    /// `None` until the project has been checked.
    fn has_changes(&self, project: ProjectId) -> Option<bool> {
        let inspection = self.local.get(&project)?;
        Some(inspection.as_ref().is_some_and(|i| i.has_changes))
    }

    async fn reconcile(&mut self, project: ProjectId, now: Timestamp) -> Option<Update> {
        if !self.polled {
            return None;
        }
        let has_changes = self.has_changes(project)?;
        let mine = self.working.get(&project).copied();
        let state = decide(mine, has_changes, now, &self.settings)?;
        let store = self.register.store();
        let (author, device) = (self.register.author(), self.register.device());
        if let Err(e) = events::write(store, project, author, device, state).await {
            return Some(Update::Failed {
                project: Some(project),
                refused: matches!(e, StoreError::PermissionDenied(_)),
                reason: e.to_string(),
            });
        }
        match state {
            ActivityState::Working { for_seconds } => self.working.insert(
                project,
                Mine {
                    since: now.saturating_sub(Duration::from_secs(for_seconds)),
                    written: now,
                },
            ),
            ActivityState::Idle => self.working.remove(&project),
        };
        None
    }
}

/// The event to write, if any, for this member's activity in a project.
pub(super) fn decide(
    mine: Option<Mine>,
    has_changes: bool,
    now: Timestamp,
    settings: &Settings,
) -> Option<ActivityState> {
    match (mine, has_changes) {
        (None, false) => None,
        (Some(_), false) => Some(ActivityState::Idle),
        (None, true) => Some(ActivityState::Working { for_seconds: 0 }),
        (Some(mine), true)
            if now
                .since(mine.written)
                .is_some_and(|waited| waited >= settings.refresh) =>
        {
            let working_for = now.since(mine.since).map_or(0, |working| working.as_secs());
            Some(ActivityState::Working {
                for_seconds: working_for,
            })
        }
        (Some(_), true) => None,
    }
}
