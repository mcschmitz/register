use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use notify::{Config, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio::time::{MissedTickBehavior, interval, interval_at, sleep_until};

use super::debounce::Debouncer;
use super::local::{self, FolderMap, Inspection};
use super::tracker::Tracker;
use super::{Settings, Update};
use crate::model::ProjectId;
use crate::timestamp::Timestamp;
use crate::versions::{Register, VersionsError};

/// Watches a register, keeps this member's activity events up to date and polls the bucket.
/// The app runs [`Monitor::run`] as one background task and steers it through [`Control`].
#[derive(Debug)]
pub struct Monitor {
    tracker: Tracker,
    commands: mpsc::UnboundedReceiver<Command>,
}

#[derive(Clone, Debug)]
pub struct Control {
    commands: mpsc::UnboundedSender<Command>,
}

#[derive(Debug)]
enum Command {
    Poll,
    Check(ProjectId),
    PollEvery(Duration),
}

impl Control {
    /// Polls without waiting for the next minute, as when the app's window comes to the front.
    pub fn poll_now(&self) {
        let _ = self.commands.send(Command::Poll);
    }

    /// Changes how often the bucket is polled from now on, as to poll less while the app's
    /// window is in the background. Each poll costs two listing requests.
    pub fn set_poll_every(&self, every: Duration) {
        let _ = self.commands.send(Command::PollEvery(every));
    }

    /// Checks the project's folder soon. Changes are noticed without this; it is for the app to
    /// get an answer quickly, as after it changed the folder itself.
    pub fn check(&self, project: ProjectId) {
        let _ = self.commands.send(Command::Check(project));
    }
}

type Changes = mpsc::UnboundedReceiver<notify::Result<notify::Event>>;

impl Monitor {
    pub fn new(register: Register, settings: Settings) -> (Self, Control) {
        let (sender, commands) = mpsc::unbounded_channel();
        let monitor = Self {
            tracker: Tracker::new(register, settings),
            commands,
        };
        (monitor, Control { commands: sender })
    }

    /// Runs until every [`Control`] is dropped or `updates` is closed.
    ///
    /// A project is checked in a task of its own, because checking waits while a publish or
    /// update is using the project. Changes noticed meanwhile lead to one more check once that
    /// one is done; polling and other projects carry on.
    pub async fn run(self, updates: mpsc::UnboundedSender<Update>) {
        let Self {
            mut tracker,
            mut commands,
        } = self;
        let settings = tracker.settings.clone();
        let (sender, mut changes): (_, Changes) = mpsc::unbounded_channel();
        let watching = watch(tracker.register.root(), sender);
        let rescan_every = match watching {
            Ok(_) => settings.rescan_watched,
            Err(_) => settings.rescan_unwatched,
        };
        if updates.send(Update::Watching(watching.is_ok())).is_err() {
            return;
        }
        let mut poll = interval(settings.poll_every);
        let mut rescan = interval(rescan_every);
        poll.set_missed_tick_behavior(MissedTickBehavior::Delay);
        rescan.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut debouncer = Debouncer::new(settings.quiet, settings.max_delay);
        let mut settling = Debouncer::new(settings.settle, settings.settle);
        let mut checks = Checks::default();

        loop {
            let due = [debouncer.next_due(), settling.next_due()]
                .into_iter()
                .flatten()
                .min();
            let produced = tokio::select! {
                command = commands.recv() => match command {
                    None => break,
                    Some(Command::Poll) => tracker.poll(Timestamp::now()).await,
                    Some(Command::Check(project)) => {
                        checks.start(&tracker, project);
                        Vec::new()
                    }
                    Some(Command::PollEvery(every)) => {
                        let every = every.max(Duration::from_secs(1));
                        poll = interval_at(tokio::time::Instant::now() + every, every);
                        poll.set_missed_tick_behavior(MissedTickBehavior::Delay);
                        Vec::new()
                    }
                },
                Some(change) = changes.recv() => {
                    let now = Instant::now();
                    for project in changed_projects(&tracker.folders, change) {
                        debouncer.changed(project, now);
                    }
                    Vec::new()
                },
                () = sleep_until(due.unwrap_or_else(Instant::now).into()), if due.is_some() => {
                    let now = Instant::now();
                    for project in debouncer.take_due(now).into_iter().chain(settling.take_due(now)) {
                        checks.start(&tracker, project);
                    }
                    Vec::new()
                },
                Some((project, inspection)) = checks.next() => {
                    let produced = tracker.checked(project, inspection, Timestamp::now()).await;
                    if checks.again.remove(&project) {
                        checks.start(&tracker, project);
                    } else if tracker.unsettled(project) {
                        settling.changed(project, Instant::now());
                    }
                    produced
                },
                _ = poll.tick() => {
                    let produced = tracker.poll(Timestamp::now()).await;
                    for project in tracker.unchecked() {
                        checks.start(&tracker, project);
                    }
                    produced
                },
                _ = rescan.tick() => {
                    match local::on_disk(tracker.register.root()).await {
                        Ok(on_disk) => {
                            let known: Vec<_> = tracker.folders.projects().collect();
                            for project in on_disk.into_iter().chain(known) {
                                checks.start(&tracker, project);
                            }
                            Vec::new()
                        }
                        Err(e) => vec![Update::Failed {
                            project: None,
                            refused: false,
                            reason: e.to_string(),
                        }],
                    }
                },
            };
            if produced
                .into_iter()
                .any(|update| updates.send(update).is_err())
            {
                break;
            }
        }
    }
}

/// One recursive watch on the register folder rather than one per project: macOS allows a
/// process few watched roots, and new project folders are covered without watching them.
fn watch(
    root: &Path,
    changes: mpsc::UnboundedSender<notify::Result<notify::Event>>,
) -> notify::Result<RecommendedWatcher> {
    // Without access events, the scans of a check do not trigger further checks.
    let config = Config::default()
        .with_event_kinds(EventKindMask::CORE)
        .with_follow_symlinks(false);
    let mut watcher = RecommendedWatcher::new(
        move |event| {
            let _ = changes.send(event);
        },
        config,
    )?;
    watcher.watch(root, RecursiveMode::Recursive)?;
    Ok(watcher)
}

/// When the system lost track of changes, every known project may have changed.
fn changed_projects(
    folders: &FolderMap,
    change: notify::Result<notify::Event>,
) -> HashSet<ProjectId> {
    match change {
        Ok(event) if !event.need_rescan() => (event.paths.iter())
            .filter_map(|path| folders.project_of(path))
            .collect(),
        _ => folders.projects().collect(),
    }
}

#[derive(Debug, Default)]
struct Checks {
    tasks: JoinSet<Result<Option<Inspection>, VersionsError>>,
    running: HashMap<tokio::task::Id, ProjectId>,
    /// Asked for while a check of the project was running.
    again: HashSet<ProjectId>,
}

impl Checks {
    fn start(&mut self, tracker: &Tracker, project: ProjectId) {
        if self.running.values().any(|running| *running == project) {
            self.again.insert(project);
            return;
        }
        let register = tracker.register.clone();
        let settle = tracker.settings.settle;
        let task = (self.tasks).spawn(async move {
            local::inspect(&register, project, SystemTime::now(), settle).await
        });
        self.running.insert(task.id(), project);
    }

    async fn next(&mut self) -> Option<(ProjectId, Result<Option<Inspection>, VersionsError>)> {
        let (id, inspection) = match self.tasks.join_next_with_id().await? {
            Ok((id, inspection)) => (id, inspection),
            Err(e) => (e.id(), Err(std::io::Error::other(e).into())),
        };
        let project = self.running.remove(&id)?;
        Some((project, inspection))
    }
}
