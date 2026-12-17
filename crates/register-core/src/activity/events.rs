use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;

use futures::{StreamExt, TryStreamExt, stream};
use object_store::ObjectMeta;
use ulid::Ulid;

use crate::model::{
    ActivityEvent, ActivityState, Author, DeviceId, FORMAT_VERSION, MemberId, ProjectId,
};
use crate::store::{RemoteStore, StoreError, keys};
use crate::timestamp::Timestamp;

/// A member with unpublished changes in a project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Working {
    pub member: Author,
    /// `None` for an app from before devices were told apart.
    pub device: Option<DeviceId>,
    /// From the storage's timestamps, not from the member's clock.
    pub since: Timestamp,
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
const CLOCK_MARGIN: Duration = Duration::from_secs(24 * 60 * 60);
const MAX_EVENT_SIZE: u64 = 4096;
const MAX_NAME_CHARS: usize = 200;
const MAX_WORKING_FOR: u64 = 400 * 24 * 60 * 60;
const PARALLEL_READS: usize = 8;

/// Who is working on what now. Makes one listing request plus one read per recent event.
pub async fn read(
    store: &RemoteStore,
    now: Timestamp,
    window: Duration,
) -> Result<Activity, StoreError> {
    let listed = fetch(store, now, window, &mut EventCache::default()).await?;
    Ok(derive(&listed, now, window))
}

pub(super) async fn write(
    store: &RemoteStore,
    project: ProjectId,
    member: &Author,
    device: DeviceId,
    state: ActivityState,
) -> Result<(), StoreError> {
    let event = ActivityEvent {
        format: FORMAT_VERSION,
        project,
        member: member.clone(),
        device: Some(device),
        state,
    };
    store
        .create_json(&keys::activity(Ulid::new()), &event)
        .await
        .map(drop)
}

#[derive(Clone, Debug)]
pub(super) struct Listed {
    pub stored_at: Timestamp,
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
    now: Timestamp,
    window: Duration,
    cache: &mut EventCache,
) -> Result<Vec<Listed>, StoreError> {
    let oldest = now.saturating_sub(window).saturating_sub(CLOCK_MARGIN);
    let oldest_ms = u64::try_from(oldest.unix_millis()).unwrap_or(0);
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
                stored_at: Timestamp::stored(&object),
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

/// The latest event of each member's device in each project decides; events the storage
/// received more than `window` before `now` are ignored. An event without a device, from an
/// app before devices were told apart, counts only while it is newer than the member's events
/// that name one: once that app is updated, its own older event no longer stands for it.
pub(super) fn derive(listed: &[Listed], now: Timestamp, window: Duration) -> Activity {
    type Key = (ProjectId, MemberId, Option<DeviceId>);
    let cutoff = now.saturating_sub(window);
    let order = |listed: &Listed| (listed.stored_at, listed.id);
    let mut latest: HashMap<Key, (&Listed, &ActivityEvent)> = HashMap::new();
    let mut activity = Activity::default();
    for listed in listed.iter().filter(|listed| listed.stored_at > cutoff) {
        let Some(event) = &listed.event else {
            activity.unreadable += 1;
            continue;
        };
        latest
            .entry((event.project, event.member.id, event.device))
            .and_modify(|current| {
                if order(listed) > order(current.0) {
                    *current = (listed, event);
                }
            })
            .or_insert((listed, event));
    }
    let mut newest_named: HashMap<(ProjectId, MemberId), (Timestamp, Ulid)> = HashMap::new();
    for ((project, member, device), (listed, _)) in &latest {
        if device.is_some() {
            let newest = newest_named
                .entry((*project, *member))
                .or_insert(order(listed));
            *newest = (*newest).max(order(listed));
        }
    }
    latest.retain(|(project, member, device), (listed, _)| {
        device.is_some()
            || newest_named
                .get(&(*project, *member))
                .is_none_or(|newest| order(listed) > *newest)
    });
    for (listed, event) in latest.into_values() {
        if let ActivityState::Working { for_seconds } = event.state {
            activity
                .projects
                .entry(event.project)
                .or_default()
                .push(Working {
                    member: event.member.clone(),
                    device: event.device,
                    since: listed
                        .stored_at
                        .saturating_sub(Duration::from_secs(for_seconds)),
                });
        }
    }
    for working in activity.projects.values_mut() {
        working.sort_by_key(|working| (working.since, working.member.id, working.device));
    }
    activity
}
