//! When to tell the person about other members' work, and what to say. Everything here comes
//! from what a register's monitor reports; reading a new version's record is the only request.

use std::collections::HashMap;

use register_core::engine::{
    Activity, ActivityUpdate, LatestVersion, MemberId, NewerVersion, ProjectId, RegisterId,
    SharedVersion, Timestamp,
};
use serde::Serialize;

/// What the window shows and, while it is in the background, the system announces.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum Notice {
    /// The person started changing a project that others are changing too.
    BothChanging {
        project: ProjectId,
        name: String,
        others: Vec<Activity>,
    },
    /// Others shared new versions of projects on this computer.
    NewVersions { versions: Vec<SharedVersion> },
}

/// What a register's monitor update calls for.
#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    Nothing,
    Warn {
        project: ProjectId,
        others: Vec<Activity>,
    },
    /// Read these versions, then tell about those [`worth_telling`].
    Read(Vec<(ProjectId, u64)>),
}

/// What one register's monitor reported before, so that each notice is given once.
#[derive(Debug, Default)]
pub struct Tracker {
    has_changes: HashMap<ProjectId, bool>,
    /// Who the person was last warned about, per project.
    warned: HashMap<ProjectId, Vec<Activity>>,
    polled: bool,
}

impl Tracker {
    pub fn update(&mut self, update: &ActivityUpdate) -> Next {
        match update {
            ActivityUpdate::LocalChanges {
                project,
                has_changes,
                others,
            } => self.local_changes(*project, *has_changes, others),
            ActivityUpdate::Polled {
                latest_changed,
                newer_versions,
                ..
            } => self.polled(latest_changed, newer_versions),
            ActivityUpdate::Watching { .. } | ActivityUpdate::Failed { .. } => Next::Nothing,
        }
    }

    /// Warns when the project just gained changes while others are changing it, unless the
    /// person was already warned about the same people working since the same time. The first
    /// report of a project only says how it was found, so it never warns.
    fn local_changes(
        &mut self,
        project: ProjectId,
        has_changes: bool,
        others: &[Activity],
    ) -> Next {
        let had = self.has_changes.insert(project, has_changes);
        let started = had == Some(false) && has_changes;
        if !started || others.is_empty() || self.warned.get(&project).is_some_and(|w| w == others) {
            return Next::Nothing;
        }
        self.warned.insert(project, others.to_vec());
        Next::Warn {
            project,
            others: others.to_vec(),
        }
    }

    /// A version is new when its project's latest number changed since the previous poll. The
    /// first poll reports every project, and versions shared while the app was closed, or
    /// noticed only once a project was first checked, are left to the project list.
    fn polled(&mut self, latest_changed: &[LatestVersion], newer: &[NewerVersion]) -> Next {
        if !std::mem::replace(&mut self.polled, true) {
            return Next::Nothing;
        }
        let versions: Vec<_> = (newer.iter())
            .filter(|newer| {
                (latest_changed.iter()).any(|changed| {
                    changed.project == newer.project && changed.latest == newer.latest
                })
            })
            .map(|newer| (newer.project, newer.latest))
            .collect();
        match versions.is_empty() {
            true => Next::Nothing,
            false => Next::Read(versions),
        }
    }
}

/// Versions another member shared; moving a project to the trash is not a new version to get.
pub fn worth_telling(versions: Vec<SharedVersion>, me: MemberId) -> Vec<SharedVersion> {
    (versions.into_iter())
        .filter(|version| version.author.id != me && !version.deleted)
        .collect()
}

/// A system notification and where clicking it leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Announcement {
    pub title: String,
    pub body: String,
    pub target: Target,
}

/// Where the app goes when a notification is clicked. No register means the list of registers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    pub register: Option<RegisterId>,
    pub project: Option<ProjectId>,
}

const MOST_LINES: usize = 4;

/// One notification for every new version that arrived together, from one or more registers.
pub fn announce_versions(versions: &[(RegisterId, SharedVersion)]) -> Option<Announcement> {
    let (first_register, first) = versions.first()?;
    let one_register = versions.iter().all(|(r, _)| r == first_register);
    if let [(register, version)] = versions {
        let body = match version.message.trim() {
            "" => format!("{} shared version {}.", version.author.name, version.number),
            note => format!(
                "{} shared version {}: {note}",
                version.author.name, version.number
            ),
        };
        return Some(Announcement {
            title: format!("New version of {}", version.name),
            body,
            target: Target {
                register: Some(*register),
                project: Some(version.project),
            },
        });
    }
    let mut lines: Vec<String> = (versions.iter().take(MOST_LINES))
        .map(|(_, version)| match version.message.trim() {
            "" => format!("{} · {}", version.name, version.author.name),
            note => format!("{} · {}: {note}", version.name, version.author.name),
        })
        .collect();
    if versions.len() > MOST_LINES {
        lines.push(format!("and {} more", versions.len() - MOST_LINES));
    }
    Some(Announcement {
        title: format!("{} new versions", versions.len()),
        body: lines.join("\n"),
        target: Target {
            register: one_register.then_some(*first_register),
            project: (versions.iter())
                .all(|(_, v)| v.project == first.project)
                .then_some(first.project),
        },
    })
}

pub fn announce_both_changing(
    register: RegisterId,
    project: ProjectId,
    name: &str,
    others: &[Activity],
    now: Timestamp,
) -> Announcement {
    let names: Vec<&str> = (others.iter().enumerate())
        .map(|(index, other)| who(other, index == 0))
        .collect();
    let started: Vec<String> = (others.iter().enumerate())
        .map(|(index, other)| match index {
            0 => format!("{} started {}", who(other, true), ago(other.since, now)),
            _ => format!("{} {}", who(other, false), ago(other.since, now)),
        })
        .collect();
    let (verb, all, order) = match others.len() {
        1 => ("is", "Both", "second"),
        _ => ("are", "All", "later"),
    };
    Announcement {
        title: format!("{} {verb} also changing {name}", listed(&names)),
        body: format!(
            "{}. {all} of you are changing it now: whoever shares {order} will be asked what to \
             keep.",
            listed(&started)
        ),
        target: Target {
            register: Some(register),
            project: Some(project),
        },
    }
}

/// The person's name, or their own other computer.
fn who(other: &Activity, first: bool) -> &str {
    match (other.elsewhere, first) {
        (true, true) => "Your other computer",
        (true, false) => "your other computer",
        (false, _) => &other.member.name,
    }
}

fn listed<S: AsRef<str>>(items: &[S]) -> String {
    match items {
        [] => String::new(),
        [one] => one.as_ref().to_owned(),
        [rest @ .., last] => {
            let rest: Vec<&str> = rest.iter().map(AsRef::as_ref).collect();
            format!("{} and {}", rest.join(", "), last.as_ref())
        }
    }
}

/// Without a clock time: the system notification cannot know how this person reads times.
fn ago(since: Timestamp, now: Timestamp) -> String {
    let minutes = now.since(since).map_or(0, |elapsed| elapsed.as_secs() / 60);
    let count = |n: u64, unit: &str| match n {
        1 => format!("1 {unit} ago"),
        n => format!("{n} {unit}s ago"),
    };
    match minutes {
        0 => "just now".to_owned(),
        1..60 => count(minutes, "minute"),
        60..1440 => count(minutes / 60, "hour"),
        _ => count(minutes / 1440, "day"),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use register_core::engine::Author;
    use ulid::Ulid;

    use super::*;

    fn project() -> ProjectId {
        ProjectId(Ulid::new())
    }

    fn member(name: &str) -> Author {
        Author {
            id: MemberId(Ulid::new()),
            name: name.to_owned(),
        }
    }

    fn working(name: &str, minutes: u64) -> Activity {
        Activity {
            member: member(name),
            since: now().saturating_sub(Duration::from_secs(minutes * 60)),
            elsewhere: false,
        }
    }

    fn now() -> Timestamp {
        Timestamp::from_unix(1_800_000_000, 0).unwrap()
    }

    fn local(project: ProjectId, has_changes: bool, others: &[Activity]) -> ActivityUpdate {
        ActivityUpdate::LocalChanges {
            project,
            has_changes,
            others: others.to_vec(),
        }
    }

    fn polled(latest: &[(ProjectId, u64)], newer: &[(ProjectId, u64)]) -> ActivityUpdate {
        ActivityUpdate::Polled {
            latest_changed: (latest.iter())
                .map(|&(project, latest)| LatestVersion { project, latest })
                .collect(),
            newer_versions: (newer.iter())
                .map(|&(project, latest)| NewerVersion {
                    project,
                    local_version: 1,
                    latest,
                })
                .collect(),
            activity_changed: Vec::new(),
        }
    }

    fn shared(name: &str, author: &Author, note: &str) -> SharedVersion {
        SharedVersion {
            project: project(),
            name: name.to_owned(),
            number: 3,
            author: author.clone(),
            message: note.to_owned(),
            deleted: false,
        }
    }

    #[test]
    fn warns_when_the_person_starts_changing_a_project_others_are_changing() {
        let (mut tracker, song, alex) = (Tracker::default(), project(), [working("Alex", 30)]);
        assert_eq!(tracker.update(&local(song, false, &alex)), Next::Nothing);
        assert_eq!(
            tracker.update(&local(song, true, &alex)),
            Next::Warn {
                project: song,
                others: alex.to_vec()
            }
        );
    }

    #[test]
    fn does_not_warn_about_changes_found_when_the_project_is_first_checked() {
        let mut tracker = Tracker::default();
        let update = local(project(), true, &[working("Alex", 30)]);
        assert_eq!(tracker.update(&update), Next::Nothing);
    }

    #[test]
    fn does_not_warn_when_nobody_else_is_changing_the_project() {
        let (mut tracker, song) = (Tracker::default(), project());
        tracker.update(&local(song, false, &[]));
        assert_eq!(tracker.update(&local(song, true, &[])), Next::Nothing);
    }

    #[test]
    fn warns_once_while_the_same_people_keep_working() {
        let (mut tracker, song, alex) = (Tracker::default(), project(), [working("Alex", 30)]);
        for has_changes in [false, true, false] {
            tracker.update(&local(song, has_changes, &alex));
        }
        assert_eq!(tracker.update(&local(song, true, &alex)), Next::Nothing);
        let again = [working("Alex", 5)];
        tracker.update(&local(song, false, &again));
        assert!(matches!(
            tracker.update(&local(song, true, &again)),
            Next::Warn { .. }
        ));
    }

    #[test]
    fn asks_for_versions_whose_project_changed_since_the_previous_poll() {
        let (mut tracker, song, beat) = (Tracker::default(), project(), project());
        assert_eq!(
            tracker.update(&polled(&[(song, 2), (beat, 5)], &[(song, 2)])),
            Next::Nothing
        );
        let update = polled(&[(song, 3)], &[(song, 3), (beat, 5)]);
        assert_eq!(tracker.update(&update), Next::Read(vec![(song, 3)]));
    }

    #[test]
    fn tells_only_about_versions_others_shared() {
        let (me, alex) = (member("Mia"), member("Alex"));
        let mut trashed = shared("Beat", &alex, "");
        trashed.deleted = true;
        let theirs = shared("Song", &alex, "louder");
        let versions = vec![shared("Mine", &me, ""), trashed, theirs.clone()];
        assert_eq!(worth_telling(versions, me.id), [theirs]);
    }

    #[test]
    fn announces_one_version_with_its_note() {
        let register = RegisterId(Ulid::new());
        let version = shared("Song", &member("Alex"), "louder");
        let announced = announce_versions(&[(register, version.clone())]).unwrap();
        assert_eq!(
            (announced.title.as_str(), announced.body.as_str()),
            ("New version of Song", "Alex shared version 3: louder")
        );
        assert_eq!(announced.target.project, Some(version.project));
    }

    #[test]
    fn groups_versions_that_arrive_together() {
        let (studio, band) = (RegisterId(Ulid::new()), RegisterId(Ulid::new()));
        let alex = member("Alex");
        let versions: Vec<_> = ["A", "B", "C", "D", "E"]
            .into_iter()
            .map(|name| (studio, shared(name, &alex, "")))
            .chain([(band, shared("F", &alex, "mix"))])
            .collect();
        let announced = announce_versions(&versions).unwrap();
        assert_eq!(announced.title, "6 new versions");
        assert_eq!(
            announced.body,
            "A · Alex\nB · Alex\nC · Alex\nD · Alex\nand 2 more"
        );
        let nowhere_in_particular = Target {
            register: None,
            project: None,
        };
        assert_eq!(announced.target, nowhere_in_particular);
    }

    #[test]
    fn says_who_else_is_changing_the_project_and_since_when() {
        let others = [working("Alex", 135), working("Sam", 1)];
        let (register, song) = (RegisterId(Ulid::new()), project());
        let announced = announce_both_changing(register, song, "Song", &others, now());
        assert_eq!(announced.title, "Alex and Sam are also changing Song");
        assert_eq!(
            announced.body,
            "Alex started 2 hours ago and Sam 1 minute ago. All of you are changing it now: \
             whoever shares later will be asked what to keep."
        );
    }

    #[test]
    fn calls_the_persons_own_other_computer_by_that_name() {
        let mine = Activity {
            elsewhere: true,
            ..working("Mia", 20)
        };
        let others = [working("Alex", 135), mine];
        let (register, song) = (RegisterId(Ulid::new()), project());
        let announced = announce_both_changing(register, song, "Song", &others, now());
        assert_eq!(
            announced.title,
            "Alex and your other computer are also changing Song"
        );
        assert!(!announced.body.contains("Mia"), "{}", announced.body);
    }
}
