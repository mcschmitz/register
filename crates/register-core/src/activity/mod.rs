//! Who is working on what. A member's app creates an activity event when one of its projects
//! gains unpublished changes and another when they are published or reverted. Events are only
//! ever created, so who is working now is derived from the latest event of each member.
//!
//! [`Monitor`] runs everything from one background task: it watches the register folder,
//! checks projects whose folders changed, writes this member's events and polls the bucket.

mod debounce;
mod events;
mod local;
mod monitor;
mod poll;
mod tracker;

#[cfg(test)]
mod tests;

use std::time::Duration;

use crate::model::ProjectId;

pub use events::{Activity, Working, read};
pub use monitor::{Control, Monitor};
pub use poll::{NewerVersion, PollReport};

#[derive(Clone, Debug)]
pub struct Settings {
    /// Events older than this are ignored, so an app that crashed stops marking a project as
    /// being worked on after it.
    pub window: Duration,
    /// While changes stay unpublished, the app repeats its event this often so that it does not
    /// expire. Shorter than `window`.
    pub refresh: Duration,
    pub poll_every: Duration,
    /// A changed folder is checked once nothing has changed in it for this long, so that a
    /// save that writes many files is checked once.
    pub quiet: Duration,
    /// A folder that keeps changing, as while recording, is checked at least this often.
    pub max_delay: Duration,
    /// Files modified more recently than this are not read: they may still be being written.
    /// Until they have been left alone this long, their project counts as changed.
    pub settle: Duration,
    /// Every project folder is checked this often while watching works, in case a change was
    /// not reported.
    pub rescan_watched: Duration,
    /// Every project folder is checked this often when the folder cannot be watched.
    pub rescan_unwatched: Duration,
}

impl Default for Settings {
    fn default() -> Self {
        const MINUTE: Duration = Duration::from_secs(60);
        Self {
            window: 12 * 60 * MINUTE,
            refresh: 4 * 60 * MINUTE,
            poll_every: MINUTE,
            quiet: Duration::from_secs(3),
            max_delay: MINUTE,
            settle: Duration::from_secs(30),
            rescan_watched: 5 * MINUTE,
            rescan_unwatched: 2 * MINUTE,
        }
    }
}

/// What [`Monitor::run`] reports, for the app to forward to its interface.
#[derive(Clone, Debug)]
pub enum Update {
    /// Whether changes in the register folder are noticed as they happen. When not, project
    /// folders are checked every [`Settings::rescan_unwatched`].
    Watching(bool),
    /// A project on this computer gained or lost unpublished changes, its folder went missing or
    /// came back, or it was checked for the first time. `others` are the other members working on it as of the last poll: when it is
    /// not empty and `has_changes` just became true, two people are changing the project.
    LocalChanges {
        project: ProjectId,
        has_changes: bool,
        others: Vec<Working>,
    },
    Polled(PollReport),
    /// Checking a folder, writing an event or polling failed. It is tried again later.
    Failed {
        project: Option<ProjectId>,
        /// The storage refused this member's access.
        refused: bool,
        reason: String,
    },
}
