use std::time::Duration;

use register_core::engine::{Author, Error, MemberId};
use serde_json::Value;
use tokio::time::{sleep, timeout};

use crate::Failure;

pub(super) enum Check {
    Ready,
    Retry(&'static str),
    Failed(&'static str),
}

impl Check {
    pub(super) fn command_error(error: Failure) -> Self {
        match error {
            Failure::Engine(Error::Offline) => Self::Retry("offline"),
            error if refused(&error) => Self::Failed("access denied"),
            Failure::Engine(Error::StorageFailed) => Self::Failed("storage failure"),
            Failure::Engine(Error::ProviderFailed) => Self::Failed("provider failure"),
            Failure::Engine(Error::InviteCode(_) | Error::SetupCode(_)) | Failure::Input(_) => {
                Self::Failed("invalid input")
            }
            Failure::Engine(Error::Io(_)) => Self::Failed("local I/O error"),
            _ => Self::Failed("unexpected command failure"),
        }
    }
}

pub(super) async fn eventually(
    what: &'static str,
    seconds: u64,
    check: impl AsyncFnMut() -> Check,
) {
    eprintln!("Checking {what}");
    if let Err(message) = wait(what, seconds, check).await {
        // Live tests suppress panic messages because they can quote provider responses.
        eprintln!("{message}");
        panic!()
    }
}

async fn wait(
    what: &'static str,
    seconds: u64,
    mut check: impl AsyncFnMut() -> Check,
) -> Result<(), String> {
    let mut last = "no response";
    let result = timeout(Duration::from_secs(seconds), async {
        loop {
            match check().await {
                Check::Ready => return Ok(()),
                Check::Failed(reason) => return Err(reason),
                Check::Retry(reason) => last = reason,
            }
            sleep(Duration::from_secs(5)).await;
        }
    })
    .await;
    match result {
        Ok(Ok(())) => Ok(()),
        Ok(Err(reason)) => Err(format!("Failed checking {what}: {reason}")),
        Err(_) => Err(format!("Timed out checking {what}: {last}")),
    }
}

pub(super) fn join(result: Result<Value, Failure>) -> Check {
    match result {
        Ok(info) if info["isOwner"] == false && info["me"]["name"] == "Alex" => Check::Ready,
        Ok(_) => Check::Failed("unexpected join result"),
        Err(Failure::Engine(Error::InviteRefused)) => Check::Retry("invite refused"),
        Err(error) => Check::command_error(error),
    }
}

/// Refused, whether or not the access was given just now.
pub(super) fn refused(error: &Failure) -> bool {
    matches!(
        error,
        Failure::Engine(Error::AccessDenied | Error::AccessNotActive)
    )
}

pub(super) fn projects(result: Result<Value, Failure>) -> Check {
    match result {
        Ok(list) if list["projects"][0]["name"] == "Song" => Check::Ready,
        Ok(_) => Check::Failed("unexpected project list"),
        Err(error) if refused(&error) => Check::Retry("access denied"),
        Err(error) => Check::command_error(error),
    }
}

pub(super) fn members(result: Result<Value, Failure>, id: MemberId, present: bool) -> Check {
    let list = match result {
        Ok(list) => list,
        Err(error) => return Check::command_error(error),
    };
    let Ok(members) = serde_json::from_value::<Vec<Author>>(list) else {
        return Check::Failed("invalid member list");
    };
    match (members.iter().find(|member| member.id == id), present) {
        (None, false) => Check::Ready,
        (None, true) => Check::Retry("member missing"),
        (Some(_), false) => Check::Retry("member still listed"),
        (Some(member), true) if member.name == "Alex" => Check::Ready,
        (Some(member), true) if member.name.is_empty() => Check::Retry("member name pending"),
        _ => Check::Failed("unexpected member name"),
    }
}

#[tokio::test(start_paused = true)]
async fn join_retries_until_the_new_member_has_access() {
    let mut replies = [
        Err(Failure::Engine(Error::InviteRefused)),
        Ok(serde_json::json!({"isOwner": false, "me": {"name": "Alex"}})),
    ]
    .into_iter();
    wait("join", 60, async || join(replies.next().unwrap()))
        .await
        .unwrap();
    assert_eq!(replies.len(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_damaged_invitation_fails_on_the_first_attempt() {
    let error = Error::InviteCode(register_core::engine::InviteError::Damaged);
    let mut failure = Some(Failure::Engine(error));
    let result = wait("join", 60, async || join(Err(failure.take().unwrap()))).await;
    assert_eq!(result.unwrap_err(), "Failed checking join: invalid input");
}

#[tokio::test(start_paused = true)]
async fn timeout_reports_the_last_completed_check_even_during_a_request() {
    let mut replies = [Error::Offline, Error::AccessNotActive].into_iter();
    let result = wait("list", 12, async || match replies.next() {
        Some(error) => projects(Err(error.into())),
        None => std::future::pending().await,
    })
    .await;
    assert_eq!(
        result.unwrap_err(),
        "Timed out checking list: access denied"
    );
}

#[test]
fn a_failed_listing_is_not_retried_as_if_it_were_refused() {
    let check = projects(Err(Error::StorageFailed.into()));
    assert!(matches!(check, Check::Failed("storage failure")));
}

#[test]
fn a_malformed_list_cannot_confirm_removal() {
    let list = serde_json::json!([{"name": "Alex"}]);
    let id = MemberId(ulid::Ulid::nil());
    assert!(matches!(members(Ok(list), id, false), Check::Failed(_)));
}
