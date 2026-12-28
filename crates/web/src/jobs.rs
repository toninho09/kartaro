//! The long work of the server: a check, a merge, a push. It continues when the browser closes. Its end goes to
//! all the open pages.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kartaro_core::check::CheckOutcome;
use kartaro_core::merge::Preview;
use kartaro_core::{Error, journal};
use tokio::sync::broadcast;

use crate::actions::Reply;
use crate::pool::lock;
use crate::{App, Browser};

/// The news that a slow page can have open. A page that lost some of them reads the board again anyway.
const NEWS: usize = 64;
/// The time that the work has to end when the server stops.
const LAST_WAIT: Duration = Duration::from_secs(10);

/// A message for the open pages.
#[derive(Clone)]
pub(crate) struct News {
    /// The login that started the work. The other logins only get the end of the work.
    session: u64,
    reply: Arc<Reply>,
}

impl News {
    /// The message for a page of the login `session`.
    pub(crate) fn text(&self, session: u64) -> String {
        if self.session == session {
            return self.reply.text();
        }
        Reply { job: self.reply.job.clone(), done: self.reply.done, ..Default::default() }.text()
    }
}

/// Work that did not end.
pub(crate) struct Job {
    /// The branch that gets the code.
    pub target: String,
    start: Instant,
    stop: AtomicBool,
}

impl Job {
    pub(crate) fn secs(&self) -> u64 {
        self.start.elapsed().as_secs()
    }
}

/// A check that failed, with the code that it had.
struct Failure {
    target: String,
    commits: (String, String),
    outcome: CheckOutcome,
}

pub(crate) struct Jobs {
    busy: Mutex<HashMap<String, Arc<Job>>>,
    failures: Mutex<HashMap<String, Failure>>,
    news: broadcast::Sender<News>,
}

fn commits(preview: &Preview) -> (String, String) {
    (preview.branch_commit.clone(), preview.target_commit.clone())
}

impl Jobs {
    pub(crate) fn new() -> Self {
        Self { busy: Mutex::default(), failures: Mutex::default(), news: broadcast::Sender::new(NEWS) }
    }

    pub(crate) fn news(&self) -> broadcast::Receiver<News> {
        self.news.subscribe()
    }

    pub(crate) fn busy(&self, key: &str) -> Option<Arc<Job>> {
        lock(&self.busy).get(key).cloned()
    }

    pub(crate) fn fail(&self, key: &str, target: &str, preview: &Preview, outcome: CheckOutcome) {
        let failure = Failure { target: target.into(), commits: commits(preview), outcome };
        lock(&self.failures).insert(key.into(), failure);
    }

    /// The failed check of this code. A new commit needs a new check.
    pub(crate) fn failure(&self, key: &str, target: &str, preview: &Preview) -> Option<CheckOutcome> {
        let failures = lock(&self.failures);
        let failure = failures.get(key).filter(|f| f.target == target && f.commits == commits(preview))?;
        Some(failure.outcome.clone())
    }

    /// Stops the check of the work. `false`: the work ended already.
    pub(crate) fn stop(&self, key: &str) -> bool {
        self.busy(key).map(|job| job.stop.store(true, Ordering::Relaxed)).is_some()
    }

    /// Stops the checks and waits for the end of the work, for `LAST_WAIT` at most. A check is a process of its own,
    /// so it would continue after the server. A merge must not stop between git and the board.
    pub(crate) async fn end(&self) {
        let start = Instant::now();
        while start.elapsed() < LAST_WAIT {
            let busy: Vec<_> = lock(&self.busy).values().cloned().collect();
            if busy.is_empty() {
                return;
            }
            busy.iter().for_each(|job| job.stop.store(true, Ordering::Relaxed));
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

/// Runs `work` on a thread of its own and sends its reply to the pages. An error when the same work did not end.
pub(crate) fn start(
    app: &Arc<App>,
    who: &Browser,
    key: String,
    target: &str,
    work: impl FnOnce(&App, &AtomicBool) -> Result<Reply, Error> + Send + 'static,
) -> Result<Reply, Error> {
    let job = Arc::new(Job { target: target.into(), start: Instant::now(), stop: AtomicBool::new(false) });
    {
        let mut busy = lock(&app.jobs.busy);
        if busy.contains_key(&key) {
            return Err(Error::Invalid("Kartaro works on it already.".into()));
        }
        busy.insert(key.clone(), job.clone());
    }
    lock(&app.jobs.failures).remove(&key);
    let (app, session) = (app.clone(), who.session.id);
    std::thread::spawn(move || {
        // After a panic, the human can try again.
        let result = catch_unwind(AssertUnwindSafe(|| work(&app, &job.stop)));
        lock(&app.jobs.busy).remove(&key);
        let reply = match result {
            Ok(Ok(reply)) => reply,
            Ok(Err(e)) => {
                journal::error("web.job", &key, &e);
                Reply { error: Some(e.to_string()), ..Default::default() }
            }
            Err(_) => Reply {
                error: Some("The work has an error. The service log has more data.".into()),
                ..Default::default()
            },
        };
        // An error of the send: no page is open.
        let _ = app.jobs.news.send(News { session, reply: Arc::new(Reply { job: Some(key), ..reply }) });
    });
    Ok(Reply { stay: true, ..Default::default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_server_stops_its_work_and_waits_for_it() {
        let jobs = Arc::new(Jobs::new());
        jobs.end().await;
        let job = Arc::new(Job { target: "main".into(), start: Instant::now(), stop: AtomicBool::new(false) });
        lock(&jobs.busy).insert("merge api#1".into(), job.clone());
        let ended = Arc::new(AtomicBool::new(false));
        let (work, end) = (jobs.clone(), ended.clone());
        std::thread::spawn(move || {
            while !job.stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(5));
            }
            std::thread::sleep(Duration::from_millis(60));
            end.store(true, Ordering::Relaxed);
            lock(&work.busy).clear();
        });
        jobs.end().await;
        assert!(ended.load(Ordering::Relaxed) && jobs.busy("merge api#1").is_none());
    }
}
