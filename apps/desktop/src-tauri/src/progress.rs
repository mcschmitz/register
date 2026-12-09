use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use register_core::engine::{Phase, Progress};

const EVERY: Duration = Duration::from_millis(100);

/// Passes progress on at most every 100 ms, and whenever the phase changes, so a fast
/// transfer does not flood the window.
pub struct Throttled<F> {
    send: F,
    last: Mutex<Option<(Instant, Phase)>>,
}

impl<F: Fn(Progress) + Send + Sync> Throttled<F> {
    pub fn new(send: F) -> Self {
        Self {
            send,
            last: Mutex::new(None),
        }
    }

    pub fn report(&self, progress: Progress) {
        let now = Instant::now();
        {
            let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
            let due = match *last {
                None => true,
                Some((at, phase)) => phase != progress.phase || now.duration_since(at) >= EVERY,
            };
            if !due {
                return;
            }
            *last = Some((now, progress.phase));
        }
        (self.send)(progress);
    }
}
