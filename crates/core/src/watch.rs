//! Waits for a change of the database with almost no work while nothing changes (A-24).
//! On Linux, inotify wakes the process at a write in the data folder. The other systems check
//! `PRAGMA data_version` at a short interval.

use std::path::Path;
use std::time::{Duration, Instant};

/// The time between two checks when the system gives no signal.
#[cfg(not(target_os = "linux"))]
const CHECK: Duration = Duration::from_millis(100);
/// The time between two checks with inotify. It is only for a lost signal.
#[cfg(target_os = "linux")]
const CHECK: Duration = Duration::from_secs(5);
/// SQLite writes the file a moment before the other connections see the commit. Thus the checks
/// after a signal are closer.
const SETTLE: Duration = Duration::from_millis(50);
const SETTLE_CHECK: Duration = Duration::from_millis(10);

/// The signal that the database file changed. Make it before the first read of the data.
pub struct Watch {
    #[cfg(target_os = "linux")]
    events: Option<rustix::fd::OwnedFd>,
    settle: Option<Instant>,
}

impl Watch {
    /// `db_path` is `None` for a database in memory.
    pub fn new(db_path: Option<&Path>) -> Self {
        #[cfg(not(target_os = "linux"))]
        let _ = db_path;
        Self {
            #[cfg(target_os = "linux")]
            events: db_path.and_then(Path::parent).and_then(|dir| inotify(dir).ok()),
            settle: None,
        }
    }

    /// Sleeps until it is time to check `data_version` again, `limit` at most.
    pub(crate) fn sleep(&mut self, limit: Duration) {
        if self.settle.is_some_and(|end| Instant::now() >= end) {
            self.settle = None;
        }
        let time = if self.settle.is_some() { SETTLE_CHECK } else { self.interval() }.min(limit);
        if self.signal(time) {
            self.settle = Some(Instant::now() + SETTLE);
        }
    }

    #[cfg(not(target_os = "linux"))]
    fn interval(&self) -> Duration {
        CHECK
    }

    /// Without inotify (the user has too many watches), the check is each 100 ms.
    #[cfg(target_os = "linux")]
    fn interval(&self) -> Duration {
        if self.events.is_some() { CHECK } else { Duration::from_millis(100) }
    }

    #[cfg(not(target_os = "linux"))]
    fn signal(&mut self, time: Duration) -> bool {
        std::thread::sleep(time);
        false
    }

    /// `true` when a file changed before the end of `time`.
    #[cfg(target_os = "linux")]
    fn signal(&mut self, time: Duration) -> bool {
        use rustix::event::{PollFd, PollFlags, Timespec, poll};
        let Some(fd) = &self.events else {
            std::thread::sleep(time);
            return false;
        };
        let timeout = Timespec { tv_sec: time.as_secs() as i64, tv_nsec: time.subsec_nanos().into() };
        if !matches!(poll(&mut [PollFd::new(fd, PollFlags::IN)], Some(&timeout)), Ok(1..)) {
            return false;
        }
        // The content of the events has no use. The read makes the signal quiet again.
        let mut bytes = [0u8; 4096];
        while matches!(rustix::io::read(fd, &mut bytes), Ok(1..)) {}
        true
    }
}

/// Watches the folder, not the `-wal` file: SQLite can delete this file and make it again.
#[cfg(target_os = "linux")]
fn inotify(dir: &Path) -> rustix::io::Result<rustix::fd::OwnedFd> {
    use rustix::fs::inotify::{CreateFlags, WatchFlags, add_watch, init};
    let fd = init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC)?;
    add_watch(&fd, dir, WatchFlags::MODIFY | WatchFlags::ONLYDIR)?;
    Ok(fd)
}
