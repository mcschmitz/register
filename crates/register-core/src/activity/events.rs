use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use futures::{StreamExt, TryStreamExt, stream};
use object_store::ObjectMeta;
use ulid::Ulid;

use crate::model::{ActivityEvent, ActivityState, Author, FORMAT_VERSION, MemberId, ProjectId};
use crate::store::{RemoteStore, StoreError, keys};

/// A member with unpublished changes in a project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Working {
    pub member: Author,
    /// From the storage's timestamps, not from the member's clock.
    pub since: DateTime<Utc>,
}

/// Who is working on which project according to the events of the last
/// [`Settings::window`](super::Settings::window).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Activity {
    /// Oldest first. Projects nobody is working on are absent.
    pub projects: BTreeMap<ProjectId, Vec<Working>>,
    /// Events that could not be read. They do not hide the others.
    pub unreadable: usize,
}

/// Events are listed by the time in their name, which the writer's clock set: a member whose
/// clock is behind by more than this is not seen.
const CLOCK_MARGIN: TimeDelta = TimeDelta::days(1);
const MAX_EVENT_SIZE: u64 = 4096;
const MAX_NAME_CHARS: usize = 200;
const MAX_WORKING_FOR: u64 = 400 * 24 * 60 * 60;
const PARALLEL_READS: usize = 8;

/// Who is working on what now. Makes one listing request plus one read per recent event.
pub async fn read(
    store: &RemoteStore,
    now: DateTime<Utc>,
    window: Duration,
) -> Result<Activity, StoreError> {
    let listed = fetch(store, now, window, &mut EventCache::default()).await?;
    Ok(derive(&listed, now, window))
}

pub(super) async fn write(
    store: &RemoteStore,
    project: ProjectId,
    member: &Author,
    state: ActivityState,
) -> Result<(), StoreError> {
    let event = ActivityEvent {
        format: FORMAT_VERSION,
        project,
        member: member.clone(),
        state,
    };
    store
        .create_json(&keys::activity(Ulid::new()), &event)
        .await
        .map(drop)
}

#[derive(Clone, Debug)]
pub(super) struct Listed {
    pub stored_at: DateTime<Utc>,
    pub id: Ulid,
    /// `None` when it could not be read.
    pub event: Option<ActivityEvent>,
}

/// Events already read, which never change.
#[derive(Debug, Default)]
pub(super) struct EventCache(HashMap<Ulid, Option<ActivityEvent>>);

/// The events that may be within `window`, reading only those not in `cache`.
pub(super) async fn fetch(
    store: &RemoteStore,
    now: DateTime<Utc>,
    window: Duration,
    cache: &mut EventCache,
) -> Result<Vec<Listed>, StoreError> {
    let oldest = before(before(now, delta(window)), CLOCK_MARGIN);
    let oldest_ms = u64::try_from(oldest.timestamp_millis()).unwrap_or(0);
    let offset = keys::activities().join(Ulid::from_parts(oldest_ms, 0).to_string());
    let objects: Vec<(Ulid, ObjectMeta)> = store
        .list_all(&keys::activities(), Some(&offset))
        .await?
        .into_iter()
        .filter_map(|object| Some((keys::activity_id(&object.location)?, object)))
        .collect();
    let unread: Vec<_> = (objects.iter())
        .filter(|(id, _)| !cache.0.contains_key(id))
        .cloned()
        .collect();
    let read: Vec<_> =
        stream::iter(unread)
            .map(|(id, object)| async move {
                Ok::<_, StoreError>((id, read_event(store, &object).await?))
            })
            .buffer_unordered(PARALLEL_READS)
            .try_collect()
            .await?;
    for (id, event) in read {
        if let Some(event) = event {
            cache.0.insert(id, event);
        }
    }
    let listed: Vec<_> = objects
        .into_iter()
        .filter_map(|(id, object)| {
            Some(Listed {
                stored_at: object.last_modified,
                id,
                event: cache.0.get(&id)?.clone(),
            })
        })
        .collect();
    let still_listed: HashSet<Ulid> = listed.iter().map(|listed| listed.id).collect();
    cache.0.retain(|id, _| still_listed.contains(id));
    Ok(listed)
}

/// `Ok(None)` when the event is gone; `Ok(Some(None))` when it cannot be read.
async fn read_event(
    store: &RemoteStore,
    object: &ObjectMeta,
) -> Result<Option<Option<ActivityEvent>>, StoreError> {
    if object.size > MAX_EVENT_SIZE {
        return Ok(Some(None));
    }
    match store.read_json::<ActivityEvent>(&object.location).await {
        Ok(event) => Ok(Some(is_valid(&event).then_some(event))),
        Err(StoreError::InvalidJson { .. } | StoreError::TooLarge(_)) => Ok(Some(None)),
        Err(StoreError::NotFound(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Another member's app wrote the event.
fn is_valid(event: &ActivityEvent) -> bool {
    let name = &event.member.name;
    (1..=FORMAT_VERSION).contains(&event.format)
        && !name.trim().is_empty()
        && name.chars().count() <= MAX_NAME_CHARS
        && !name.chars().any(char::is_control)
        && match event.state {
            ActivityState::Working { for_seconds } => for_seconds <= MAX_WORKING_FOR,
            ActivityState::Idle => true,
        }
}

/// The latest event of each member in each project decides; events the storage received more
/// than `window` before `now` are ignored.
pub(super) fn derive(listed: &[Listed], now: DateTime<Utc>, window: Duration) -> Activity {
    let cutoff = before(now, delta(window));
    let mut latest: HashMap<(ProjectId, MemberId), (&Listed, &ActivityEvent)> = HashMap::new();
    let mut activity = Activity::default();
    for listed in listed.iter().filter(|listed| listed.stored_at > cutoff) {
        let Some(event) = &listed.event else {
            activity.unreadable += 1;
            continue;
        };
        let order = |listed: &Listed| (listed.stored_at, listed.id);
        latest
            .entry((event.project, event.member.id))
            .and_modify(|current| {
                if order(listed) > order(current.0) {
                    *current = (listed, event);
                }
            })
            .or_insert((listed, event));
    }
    for (listed, event) in latest.into_values() {
        if let ActivityState::Working { for_seconds } = event.state {
            activity
                .projects
                .entry(event.project)
                .or_default()
                .push(Working {
                    member: event.member.clone(),
                    since: before(listed.stored_at, seconds(for_seconds)),
                });
        }
    }
    for working in activity.projects.values_mut() {
        working.sort_by_key(|working| (working.since, working.member.id));
    }
    activity
}

pub(super) fn delta(duration: Duration) -> TimeDelta {
    TimeDelta::from_std(duration).unwrap_or(TimeDelta::MAX)
}

pub(super) fn seconds(seconds: u64) -> TimeDelta {
    delta(Duration::from_secs(seconds))
}

pub(super) fn before(time: DateTime<Utc>, delta: TimeDelta) -> DateTime<Utc> {
    time.checked_sub_signed(delta)
        .unwrap_or(DateTime::<Utc>::MIN_UTC)
}
