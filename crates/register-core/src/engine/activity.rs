use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use tokio::sync::mpsc;

use super::{Register, Result};
use crate::activity::{self, Control, Settings, Update, Working};
use crate::maintenance::Maintenance;
use crate::model::{Author, DeviceId, MemberId, ProjectId};
use crate::timestamp::Timestamp;
use crate::versions::VersionsError;

/// Another member, or this member on another computer, with unshared changes in a project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Activity {
    pub member: Author,
    /// From the storage's timestamps, not from the member's clock.
    pub since: Timestamp,
    /// This member, working on another computer.
    pub elsewhere: bool,
}

/// Who this app works as: the member, in this register folder on this computer.
#[derive(Clone, Copy, Debug)]
struct Me {
    member: MemberId,
    device: DeviceId,
}

impl Me {
    /// Other members' activity, and this member's on other computers. An event without a
    /// device, from an app before devices were told apart, may be this computer's own.
    fn others(self, working: Vec<Working>) -> Vec<Activity> {
        (working.into_iter())
            .filter(|working| {
                working.member.id != self.member
                    || working.device.is_some_and(|device| device != self.device)
            })
            .map(|working| Activity {
                elsewhere: working.member.id == self.member,
                member: working.member,
                since: working.since,
            })
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectActivity {
    pub project: ProjectId,
    /// Possibly nobody.
    pub others: Vec<Activity>,
}

/// A version as an app tells its member about it: which project, who shared it, their note.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedVersion {
    pub project: ProjectId,
    /// The project's folder name in this version.
    pub name: String,
    pub number: u64,
    pub author: Author,
    pub message: String,
    /// Moved the project to the trash.
    pub deleted: bool,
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
    /// A project on this computer gained or lost unshared changes, its folder went missing or
    /// came back, or it was checked for the first time. When `others` is not empty and `has_changes` just became true, two people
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
        /// The storage refused this member's access.
        refused: bool,
        reason: String,
    },
}

impl ActivityUpdate {
    fn new(update: Update, me: Me) -> Self {
        match update {
            Update::Watching(watching) => Self::Watching { watching },
            Update::LocalChanges {
                project,
                has_changes,
                others: working,
            } => Self::LocalChanges {
                project,
                has_changes,
                others: me.others(working),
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
                        others: me.others(working),
                    })
                    .collect(),
            },
            Update::Failed {
                project,
                refused,
                reason,
            } => Self::Failed {
                project,
                refused,
                reason,
            },
        }
    }
}

/// How often each app erases projects whose time in the trash has run out.
const ERASE_EVERY: Duration = Duration::from_secs(6 * 60 * 60);

/// Watches the register folder, tells other members while this one has unshared changes and
/// polls the register. Also erases projects whose time in the trash has run out, as every
/// member's app does. Steered through its [`Control`].
pub struct Monitor {
    inner: activity::Monitor,
    me: Me,
    maintenance: Arc<Maintenance>,
    first_erase: Duration,
}

impl Monitor {
    /// Runs until every [`Control`] is dropped. Spawn it as one background task.
    pub async fn run(self, on_update: impl Fn(ActivityUpdate) + Send) {
        let Self {
            inner,
            me,
            maintenance,
            first_erase,
        } = self;
        let (sender, mut receiver) = mpsc::unbounded_channel();
        let forward = async move {
            while let Some(update) = receiver.recv().await {
                on_update(ActivityUpdate::new(update, me));
            }
        };
        // Stopping in the middle of erasing is safe: the next pass finishes it.
        tokio::select! {
            ((), ()) = async { tokio::join!(inner.run(sender), forward) } => {}
            () = erase_expired(&maintenance, first_erase) => {}
        }
    }
}

/// Failures, such as being offline, are left for the next pass.
async fn erase_expired(maintenance: &Maintenance, first: Duration) {
    tokio::time::sleep(first).await;
    loop {
        if let Ok(time) = maintenance.storage_time().await {
            let _ = maintenance.erase_expired(time).await;
        }
        tokio::time::sleep(ERASE_EVERY).await;
    }
}

impl Register {
    /// `Settings::default()` suits an app; tests shorten the intervals. The first erase pass
    /// runs after the first poll interval.
    pub fn monitor(&self, settings: Settings) -> (Monitor, Control) {
        let first_erase = settings.poll_every;
        let (inner, control) = activity::Monitor::new(self.versions.clone(), settings);
        let monitor = Monitor {
            inner,
            me: Me {
                member: self.config.member.id,
                device: self.versions.device(),
            },
            maintenance: self.maintenance.clone(),
            first_erase,
        };
        (monitor, control)
    }

    /// One version record, as for telling the member about a [`NewerVersion`]: one read.
    /// `None` when the project has been erased.
    pub async fn shared_version(
        &self,
        project: ProjectId,
        number: u64,
    ) -> Result<Option<SharedVersion>> {
        let version = match self.versions.read_version(project, number).await {
            Ok(version) => version,
            Err(VersionsError::ProjectNotFound) => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        Ok(Some(SharedVersion {
            project,
            name: version.name,
            number,
            author: version.author,
            message: version.message,
            deleted: version.deleted,
        }))
    }

    /// The name of a project on this computer, from its local state; no request. `None` when
    /// it is not on this computer. Waits while an operation of this app uses the project.
    pub async fn local_name(&self, project: ProjectId) -> Result<Option<String>> {
        let copy = self.versions.working_copy(project).await?;
        Ok(copy.checked_out().map(|version| version.name.clone()))
    }

    /// Who else is working on which project now.
    pub(super) async fn others_working(&self) -> Result<Vec<ProjectActivity>> {
        let window = Settings::default().window;
        let now = Timestamp::now();
        let read = activity::read(self.versions.store(), now, window).await?;
        let me = Me {
            member: self.config.member.id,
            device: self.versions.device(),
        };
        Ok((read.projects.into_iter())
            .map(|(project, working)| ProjectActivity {
                project,
                others: me.others(working),
            })
            .filter(|project| !project.others.is_empty())
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use ulid::Ulid;

    use super::*;

    #[test]
    fn this_computer_is_left_out_and_another_computer_of_the_same_member_is_marked() {
        let me = Me {
            member: MemberId(Ulid::new()),
            device: DeviceId(Ulid::new()),
        };
        let author = |id, name: &str| Author {
            id,
            name: name.into(),
        };
        let working = |member: Author, device| Working {
            member,
            device,
            since: Timestamp::now(),
        };
        let (mia, sam) = (
            author(me.member, "Mia"),
            author(MemberId(Ulid::new()), "Sam"),
        );
        let laptop = DeviceId(Ulid::new());

        let others = me.others(vec![
            working(mia.clone(), Some(me.device)),
            working(mia.clone(), None),
            working(mia.clone(), Some(laptop)),
            working(sam.clone(), Some(DeviceId(Ulid::new()))),
        ]);

        let shown: Vec<_> = others
            .iter()
            .map(|o| (&o.member.name[..], o.elsewhere))
            .collect();
        assert_eq!(shown, [("Mia", true), ("Sam", false)]);
    }
}
