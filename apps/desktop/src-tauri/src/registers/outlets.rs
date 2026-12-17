use std::sync::{Arc, Mutex};
use std::time::Duration;

use register_core::engine::{
    Activity, ActivityUpdate, ProjectId, Register, RegisterId, SharedVersion, Timestamp,
};
use serde::Serialize;

use super::lock;
use crate::notices::{
    self, Announcement, Notice, Target, announce_both_changing, announce_versions,
};

/// New versions that arrive this close together, also from different registers, share one
/// system notification.
const GROUP_FOR: Duration = Duration::from_secs(3);

/// What the window hears about without asking.
#[derive(Clone, Debug, Serialize)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum Event {
    RegistersChanged,
    Activity {
        register: RegisterId,
        update: ActivityUpdate,
    },
    /// Also shown by the system while the window is in the background, if the person allows.
    Notice {
        register: RegisterId,
        notice: Notice,
    },
    /// A system notification was clicked: the window shows what it was about.
    Show {
        target: Target,
    },
}

pub type Listener = Box<dyn Fn(Event) + Send + Sync>;
/// Shows a system notification.
pub type Announcer = Box<dyn Fn(Announcement) + Send + Sync>;

/// Where what the monitors report goes: the window, and the system's notifications.
#[derive(Default)]
pub(super) struct Outlets {
    pub(super) listener: Mutex<Option<Listener>>,
    pub(super) announcer: Mutex<Option<Announcer>>,
    pub(super) background: Mutex<bool>,
    pub(super) notifications: Mutex<bool>,
    /// New versions waiting to be announced together.
    pub(super) pending: Mutex<Vec<(RegisterId, SharedVersion)>>,
}

impl Outlets {
    pub(super) fn send(&self, event: Event) {
        if let Some(listener) = &*lock(&self.listener) {
            listener(event);
        }
    }

    /// The window shows every notice; the system only while the window is in the background,
    /// so the person sees each one once where they are looking.
    fn announce(&self, announcement: Announcement) {
        if !(*lock(&self.notifications) && *lock(&self.background)) {
            return;
        }
        if let Some(announcer) = &*lock(&self.announcer) {
            announcer(announcement);
        }
    }

    pub(super) async fn both_changing(
        &self,
        register: &Register,
        project: ProjectId,
        others: Vec<Activity>,
    ) {
        let Ok(Some(name)) = register.local_name(project).await else {
            return;
        };
        let id = register.info().id;
        self.announce(announce_both_changing(
            id,
            project,
            &name,
            &others,
            Timestamp::now(),
        ));
        let notice = Notice::BothChanging {
            project,
            name,
            others,
        };
        self.send(Event::Notice {
            register: id,
            notice,
        });
    }

    /// A version that cannot be read now is left to the project list.
    pub(super) async fn new_versions(
        self: Arc<Self>,
        register: &Register,
        versions: Vec<(ProjectId, u64)>,
    ) {
        let mut read = Vec::new();
        for (project, number) in versions {
            if let Ok(Some(version)) = register.shared_version(project, number).await {
                read.push(version);
            }
        }
        let info = register.info();
        let versions = notices::worth_telling(read, info.me.id);
        if versions.is_empty() {
            return;
        }
        let first = {
            let mut pending = lock(&self.pending);
            let first = pending.is_empty();
            pending.extend(versions.iter().map(|version| (info.id, version.clone())));
            first
        };
        self.send(Event::Notice {
            register: info.id,
            notice: Notice::NewVersions { versions },
        });
        if first {
            tokio::time::sleep(GROUP_FOR).await;
            let together = std::mem::take(&mut *lock(&self.pending));
            if let Some(announcement) = announce_versions(&together) {
                self.announce(announcement);
            }
        }
    }
}
