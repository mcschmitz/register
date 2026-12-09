use std::collections::HashMap;
use std::hash::Hash;
use std::time::{Duration, Instant};

/// Turns bursts of changes into one check per burst.
#[derive(Debug)]
pub(super) struct Debouncer<K> {
    quiet: Duration,
    max_delay: Duration,
    /// When the first and the last change of the current burst were seen.
    pending: HashMap<K, (Instant, Instant)>,
}

impl<K: Copy + Eq + Hash> Debouncer<K> {
    pub fn new(quiet: Duration, max_delay: Duration) -> Self {
        Self {
            quiet,
            max_delay,
            pending: HashMap::new(),
        }
    }

    pub fn changed(&mut self, key: K, now: Instant) {
        self.pending
            .entry(key)
            .and_modify(|(_, last)| *last = now)
            .or_insert((now, now));
    }

    pub fn next_due(&self) -> Option<Instant> {
        self.pending
            .values()
            .map(|&(first, last)| self.due(first, last))
            .min()
    }

    /// The keys that have been quiet for long enough, or waited too long, and forgets them.
    pub fn take_due(&mut self, now: Instant) -> Vec<K> {
        let due: Vec<K> = (self.pending.iter())
            .filter(|(_, (first, last))| self.due(*first, *last) <= now)
            .map(|(key, _)| *key)
            .collect();
        for key in &due {
            self.pending.remove(key);
        }
        due
    }

    fn due(&self, first: Instant, last: Instant) -> Instant {
        (last + self.quiet).min(first + self.max_delay)
    }
}
