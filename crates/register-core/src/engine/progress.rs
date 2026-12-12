use std::sync::{Mutex, PoisonError};

use serde::Serialize;

use crate::store::Transferred;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    /// Waiting until the operations before it are done.
    Waiting,
    /// Reading the folder and the register; totals are not known yet.
    Preparing,
    /// Reading every file of a folder, to compare it with a version.
    Reading,
    Uploading,
    Downloading,
    Finishing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub phase: Phase,
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub done_files: u64,
    pub total_files: u64,
}

/// Called from whichever thread moves data; it should return quickly.
pub type OnProgress<'a> = &'a (dyn Fn(Progress) + Send + Sync);

pub(super) struct Reporter<'a> {
    on_progress: OnProgress<'a>,
    state: Mutex<State>,
}

struct State {
    progress: Progress,
    /// Takes over from `Preparing` with the first transfer.
    transfer: Phase,
}

impl<'a> Reporter<'a> {
    pub fn new(on_progress: OnProgress<'a>) -> Self {
        let current = Progress {
            phase: Phase::Preparing,
            done_bytes: 0,
            total_bytes: 0,
            done_files: 0,
            total_files: 0,
        };
        on_progress(current);
        Self {
            on_progress,
            state: Mutex::new(State {
                progress: current,
                transfer: Phase::Preparing,
            }),
        }
    }

    /// `totals` are bytes and files; transfers never push the done counts past them. The done
    /// counts start again from zero, preparing until the first transfer.
    pub fn expect(&self, transfer: Phase, (total_bytes, total_files): (u64, u64)) {
        self.update(|state| {
            state.transfer = transfer;
            state.progress.phase = Phase::Preparing;
            state.progress.done_bytes = 0;
            state.progress.done_files = 0;
            state.progress.total_bytes = total_bytes;
            state.progress.total_files = total_files;
        });
    }

    pub fn transferred(&self, moved: Transferred) {
        self.update(|state| {
            let progress = &mut state.progress;
            progress.phase = state.transfer;
            progress.done_bytes = (progress.done_bytes + moved.bytes).min(progress.total_bytes);
            progress.done_files = (progress.done_files + moved.files).min(progress.total_files);
        });
    }

    /// Content that was already in place is never transferred, so the counts end at the totals.
    pub fn finish(&self) {
        self.update(|state| {
            let progress = &mut state.progress;
            progress.phase = Phase::Finishing;
            progress.done_bytes = progress.total_bytes;
            progress.done_files = progress.total_files;
        });
    }

    fn update(&self, change: impl FnOnce(&mut State)) {
        let snapshot = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            change(&mut state);
            state.progress
        };
        (self.on_progress)(snapshot);
    }
}
