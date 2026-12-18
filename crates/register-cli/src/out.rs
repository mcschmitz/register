use std::sync::Mutex;

use register_core::engine::{self, Phase, Warning};
use serde::Serialize;
use serde_json::json;

use crate::text::{access_notes, problem_texts, size, to_text, warning_text};

pub(super) enum Out {
    Text,
    Json,
    #[cfg(test)]
    Capture(std::sync::OnceLock<serde_json::Value>),
}

impl Out {
    #[cfg(test)]
    pub(super) fn into_result(self) -> serde_json::Value {
        let Self::Capture(result) = self else {
            unreachable!()
        };
        result.into_inner().expect("command emitted no result")
    }

    pub(super) fn owner_access_replaced(
        &self,
        replaced: &engine::OwnerAccessReplaced,
        done: String,
    ) {
        let result = json!({
            "register": replaced.register.info(),
            "storageProblems": problem_texts(&replaced.storage_problems),
            "membersConfirmed": replaced.member_rights == engine::MemberRights::Confirmed,
        });
        self.print(&result, |_| {
            done + &access_notes(&replaced.storage_problems, replaced.member_rights, "saved")
        });
    }

    pub(super) fn owned_register(&self, owned: &engine::OwnedRegister) {
        let result = json!({
            "register": owned.register,
            "registerName": owned.register_name,
            "storage": owned.storage,
            "identities": owned.identities,
            "storageProblems": problem_texts(&owned.storage_problems),
            "membersConfirmed": owned.member_rights == engine::MemberRights::Confirmed,
        });
        self.print(&result, |_| {
            let mut lines = vec![format!(
                "Opens {} as its owner; its files are kept {}",
                owned.register_name,
                owned.storage.describe()
            )];
            if owned.identities.is_empty() {
                lines.push("Nobody shared a version yet; choose your name with --me.".into());
            } else {
                lines
                    .push("Who you can be: --as with the id, or --me NAME for someone new:".into());
                lines.extend(owned.identities.iter().map(|known| {
                    let versions = match known.versions {
                        1 => "1 version".to_owned(),
                        n => format!("{n} versions"),
                    };
                    format!(
                        "{}  {}  {versions}, the last on {}",
                        known.member.id,
                        known.member.name,
                        known.last_shared.utc_minutes()
                    )
                }));
            }
            lines.join("\n")
                + &access_notes(&owned.storage_problems, owned.member_rights, "accepted")
        });
    }

    pub(super) fn print<T: Serialize>(&self, value: &T, text: impl FnOnce(&T) -> String) {
        #[cfg(test)]
        if let Self::Capture(result) = self {
            let value = serde_json::to_value(value)
                .unwrap_or_else(|_| panic!("command result could not be captured as JSON"));
            assert!(
                result.set(value).is_ok(),
                "command emitted multiple results"
            );
            return;
        }
        if matches!(self, Self::Json) {
            match serde_json::to_string_pretty(value) {
                Ok(json) => println!("{json}"),
                Err(e) => eprintln!("register: the result could not be written as JSON: {e}"),
            }
        } else {
            let text = text(value);
            if !text.is_empty() {
                println!("{text}");
            }
        }
    }

    pub(super) fn warn(&self, warnings: &[Warning]) {
        if matches!(self, Self::Text) {
            for warning in warnings {
                eprintln!("warning: {}", warning_text(warning));
            }
        }
    }

    pub(super) fn progress(&self, progress: engine::Progress) {
        if matches!(self, Self::Text) {
            eprintln!(
                "{}: {} of {} files, {} of {}",
                to_text(&progress.phase),
                progress.done_files,
                progress.total_files,
                size(progress.done_bytes),
                size(progress.total_bytes)
            );
        }
    }
}

/// Passes on progress only when the phase or the number of finished files changes.
pub(super) struct Reported<'a> {
    inner: engine::OnProgress<'a>,
    last: Mutex<Option<(Phase, u64)>>,
}

impl<'a> Reported<'a> {
    pub(super) fn new(inner: engine::OnProgress<'a>) -> Self {
        Self {
            inner,
            last: Mutex::new(None),
        }
    }

    pub(super) fn report(&self, progress: engine::Progress) {
        let key = Some((progress.phase, progress.done_files));
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        if *last != key {
            *last = key;
            (self.inner)(progress);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Out;

    #[test]
    fn null_is_a_result() {
        let out = Out::Capture(Default::default());
        out.print(&(), |_| unreachable!());
        assert!(out.into_result().is_null());
    }

    #[test]
    #[should_panic(expected = "command emitted no result")]
    fn missing_result_is_detected() {
        Out::Capture(Default::default()).into_result();
    }

    #[test]
    #[should_panic(expected = "command emitted multiple results")]
    fn duplicate_result_is_detected() {
        let out = Out::Capture(Default::default());
        out.print(&(), |_| unreachable!());
        out.print(&(), |_| unreachable!());
    }
}
