//! Waits for a change of the database with almost no work while nothing changes (A-24).
//! On Linux, inotify wakes the process at a write in the data folder. macOS checks
//! `PRAGMA data_version` at a short interval. See `platform::ChangeSignal`.
//! Doc: docs/architecture/runtime.md

use std::path::Path;
use std::time::{Duration, Instant};

use crate::platform::ChangeSignal;

/// SQLite writes the file a moment before the other connections see the commit. Thus the checks
/// after a signal are closer.
const SETTLE: Duration = Duration::from_millis(50);
const SETTLE_CHECK: Duration = Duration::from_millis(10);

/// The signal that the database file changed. Make it before the first read of the data.
pub struct Watch {
    signal: ChangeSignal,
    settle: Option<Instant>,
}

impl Watch {
    /// `db_path` is `None` for a database in memory.
    pub fn new(db_path: Option<&Path>) -> Self {
        Self { signal: ChangeSignal::new(db_path), settle: None }
    }

    /// Sleeps until it is time to check `data_version` again, `limit` at most.
    pub(crate) fn sleep(&mut self, limit: Duration) {
        if self.settle.is_some_and(|end| Instant::now() >= end) {
            self.settle = None;
        }
        let time = if self.settle.is_some() { SETTLE_CHECK } else { self.signal.interval() }.min(limit);
        if self.signal.wait(time) {
            self.settle = Some(Instant::now() + SETTLE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_checks_are_closer_only_for_a_time_after_a_signal() {
        let mut watch = Watch::new(None);
        let end = Instant::now() + Duration::from_secs(60);
        watch.settle = Some(end);
        let start = Instant::now();
        watch.sleep(Duration::from_secs(30));
        assert!(start.elapsed() < Duration::from_secs(10));
        // The time after the signal ended.
        watch.settle = Some(Instant::now());
        watch.sleep(Duration::from_millis(1));
        assert!(watch.settle.is_none_or(|settle| settle != end));
    }
}
