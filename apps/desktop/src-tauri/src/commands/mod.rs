//! What the window can ask for. Each command maps onto one call of `register_core::engine`.

pub(super) mod app;
pub(super) mod backups;
pub(super) mod owner;
pub(super) mod projects;
pub(super) mod register_list;
pub(super) mod settings;

use register_core::engine::Progress;
use tauri::ipc::Channel;

use crate::problem::Problem;
use crate::progress::Throttled;

type Answer<T> = Result<T, Problem>;

fn reporter(channel: &Channel<Progress>) -> Throttled<impl Fn(Progress) + Send + Sync + '_> {
    Throttled::new(move |progress| {
        let _ = channel.send(progress);
    })
}

fn open(result: Result<(), tauri_plugin_opener::Error>) -> Answer<()> {
    result.map_err(|_| {
        Problem::new(
            "cannot-open",
            "This computer couldn’t open it. Try again, or open it yourself.",
        )
    })
}
