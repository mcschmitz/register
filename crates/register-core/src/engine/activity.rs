use chrono::{DateTime, Utc};
use serde::Serialize;
use tokio::sync::mpsc;

use super::{Register, Result};
use crate::activity::{self, Control, Settings, Update, Working};
use crate::model::{Author, MemberId, ProjectId};

/// Another member with unshared changes in a project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Activity {
    pub member: Author,
    /// From the storage's timestamps, not from the member's clock.
    pub since: DateTime<Utc>,
}

impl From<Working> for Activity {
    fn from(working: Working) -> Self {
        Self {
            member: working.member,
            since: working.since,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectActivity {
    pub project: ProjectId,
    /// Possibly nobody.
    pub others: Vec<Activity>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LatestVersion {
    pub project: ProjectId,
    pub latest: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewerVersion {
    pub project: ProjectId,
    pub local_version: u64,
    pub latest: u64,
}

/// What a running [`Monitor`] reports.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum ActivityUpdate {
    /// Whether changes in the register folder are noticed as they happen; when not, project
    /// folders are checked every few minutes.
    Watching { watching: bool },
    /// A project on this computer gained or lost unshared changes, or was checked for the
    /// first time. When `others` is not empty and `has_changes` just became true, two people
    /// are changing the project.
    LocalChanges {
        project: ProjectId,
        has_changes: bool,
        others: Vec<Activity>,
    },
    /// What changed in the register since the previous poll. On the first poll every project
    /// is in `latest_changed`.
    Polled {
        latest_changed: Vec<LatestVersion>,
        newer_versions: Vec<NewerVersion>,
        activity_changed: Vec<ProjectActivity>,
    },
    /// Checking a folder, telling others or polling failed; it is tried again later.
    Failed {
        project: Option<ProjectId>,
        reason: String,
    },
}

fn others(working: Vec<Working>, me: MemberId) -> Vec<Activity> {
    (working.into_iter())
        .filter(|working| working.member.id != me)
        .map(Into::into)
        .collect()
}

impl ActivityUpdate {
    fn new(update: Update, me: MemberId) -> Self {
        match update {
            Update::Watching(watching) => Self::Watching { watching },
            Update::LocalChanges {
                project,
                has_changes,
                others: working,
            } => Self::LocalChanges {
                project,
                has_changes,
                others: others(working, me),
            },
            Update::Polled(report) => Self::Polled {
                latest_changed: (report.latest_changed.into_iter())
                    .map(|(project, latest)| LatestVersion { project, latest })
                    .collect(),
                newer_versions: (report.newer_versions.into_iter())
                    .map(|newer| NewerVersion {
                        project: newer.project,
                        local_version: newer.checked_out,
                        latest: newer.latest,
                    })
                    .collect(),
                activity_changed: (report.activity_changed.into_iter())
                    .map(|(project, working)| ProjectActivity {
                        project,
                        others: others(working, me),
                    })
                    .collect(),
            },
            Update::Failed { project, reason } => Self::Failed { project, reason },
        }
    }
}

/// Watches the register folder, tells other members while this one has unshared changes and
/// polls the register. Steered through its [`Control`].
pub struct Monitor {
    inner: activity::Monitor,
    me: MemberId,
}

impl Monitor {
    /// Runs until every [`Control`] is dropped. Spawn it as one background task.
    pub async fn run(self, on_update: impl Fn(ActivityUpdate) + Send) {
        let (sender, mut receiver) = mpsc::unbounded_channel();
        let forward = async move {
            while let Some(update) = receiver.recv().await {
                on_update(ActivityUpdate::new(update, self.me));
            }
        };
        tokio::join!(self.inner.run(sender), forward);
    }
}

impl Register {
    /// `Settings::default()` suits an app; tests shorten the intervals.
    pub fn monitor(&self, settings: Settings) -> (Monitor, Control) {
        let (inner, control) = activity::Monitor::new(self.versions.clone(), settings);
        let me = self.config.member.id;
        (Monitor { inner, me }, control)
    }

    /// Who else is working on which project now.
    pub(super) async fn others_working(&self) -> Result<Vec<ProjectActivity>> {
        let window = Settings::default().window;
        let now = Utc::now();
        let read = activity::read(self.versions.store(), now, window).await?;
        let me = self.config.member.id;
        Ok((read.projects.into_iter())
            .map(|(project, working)| ProjectActivity {
                project,
                others: others(working, me),
            })
            .filter(|project| !project.others.is_empty())
            .collect())
    }
}
