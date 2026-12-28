//! What the server knows and the database does not have: why the cards wait for an agent, the notifications, and
//! the text of the conversations. The open pages get the news through `/events`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::thread::{JoinHandle, Thread};
use std::time::{Duration, Instant};

use kartaro_app::away::Away;
use kartaro_app::conversation::{self, Log};
use kartaro_app::marks::Names;
use kartaro_app::notices::{Notice, Notices};
use kartaro_app::runs::Runs;
use kartaro_app::talks::Talk;
use kartaro_app::work::ScheduleRuns;
use kartaro_app::worker::{Flow, StepResult, Worker, watch_database};
use kartaro_core::config::{self, Config, NotificationKind};
use kartaro_core::journal::{self, OrLog};
use kartaro_core::{Error, Service, acp, now};
use serde::Serialize;
use tokio::sync::{broadcast, watch};

use crate::pool::lock;

/// The news that a slow page can have open. A page that lost some of them reads the board again anyway.
const NEWS: usize = 256;
/// The time between two looks at the text of the open conversations.
const TEXT: Duration = Duration::from_millis(250);
/// The time between two looks at the board, when no conversation is open.
const LOOK: Duration = Duration::from_secs(1);
/// The time between two looks for the notification "no agent works", which needs no change of the board.
const IDLE: Duration = Duration::from_secs(5);
/// The conversations that stay in memory. The next read of another one reads its file from the start.
const LOGS: usize = 8;
/// The time that a step of the workflow has to end when the server stops.
const LAST_WAIT: Duration = Duration::from_secs(10);

/// A message for all the open pages.
#[derive(Clone, Debug)]
pub(crate) enum News {
    Notice(Arc<PageNotice>),
    /// The conversation with this ID has new text.
    Talk(i64),
}

/// A notification of a page.
#[derive(Debug, Serialize)]
pub(crate) struct PageNotice {
    title: String,
    body: String,
    /// The conversation of the notification. A page that shows it does not need the notification.
    #[serde(skip_serializing_if = "Option::is_none")]
    talk: Option<i64>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    error: bool,
}

impl PageNotice {
    /// The message for the script of the page.
    pub(crate) fn text(&self) -> String {
        serde_json::to_string(self).or_log("web.notice").unwrap_or_default()
    }
}

type SharedLog = Arc<Mutex<TalkLog>>;

pub(crate) struct Live {
    pub home: PathBuf,
    /// The last step of the dispatcher of this server.
    flow: Mutex<Arc<Flow>>,
    /// The number of the last event of the board, and the number of the changes of `flow` and of `config.toml`.
    changes: watch::Sender<(i64, u64)>,
    news: broadcast::Sender<News>,
    /// The content of the last conversations, and the time of its last use.
    logs: Mutex<HashMap<i64, (Instant, SharedLog)>>,
    /// The conversations whose agent did not get the answer of the human (G-169).
    late: Mutex<HashSet<i64>>,
    away: Mutex<Away>,
    /// The thread that looks for the news. It sleeps while no page is open.
    look: OnceLock<Thread>,
    stop: AtomicBool,
}

impl Live {
    pub(crate) fn new(db: &Path, home: &Path) -> Result<Arc<Self>, Error> {
        let svc = Service::open(db)?;
        let live = Arc::new(Self {
            home: home.to_path_buf(),
            flow: Mutex::default(),
            changes: watch::Sender::new((svc.last_seq()?, 0)),
            news: broadcast::Sender::new(NEWS),
            logs: Mutex::default(),
            late: Mutex::default(),
            away: Mutex::new(Away::open(home, true)),
            look: OnceLock::new(),
            stop: AtomicBool::new(false),
        });
        let board = Arc::downgrade(&live);
        let events = Service::open(db)?;
        let mut file = config::Follower::default();
        file.changed(home);
        watch_database(db.to_path_buf(), move || {
            // The server ended.
            let Some(live) = board.upgrade() else { return false };
            if let Some(seq) = events.last_seq().or_log("read.last_seq") {
                live.changes.send_if_modified(|(old, _)| std::mem::replace(old, seq) != seq);
            }
            // The window or an editor changed the columns, the filters or the places of the projects (A-55).
            if file.changed(&live.home) {
                live.changes.send_modify(|(_, number)| *number += 1);
            }
            true
        });
        let weak = Arc::downgrade(&live);
        let thread = std::thread::spawn(move || look_for_news(&weak, &svc));
        let _ = live.look.set(thread.thread().clone());
        Ok(live)
    }

    pub(crate) fn changes(&self) -> watch::Receiver<(i64, u64)> {
        self.changes.subscribe()
    }

    /// The news for a new page.
    pub(crate) fn news(&self) -> broadcast::Receiver<News> {
        let news = self.news.subscribe();
        if let Some(thread) = self.look.get() {
            thread.unpark();
        }
        news
    }

    pub(crate) fn flow(&self) -> Arc<Flow> {
        lock(&self.flow).clone()
    }

    /// The time with no use of the board, and what happened in it.
    pub(crate) fn away(&self) -> MutexGuard<'_, Away> {
        lock(&self.away)
    }

    pub(crate) fn is_late(&self, session: i64) -> bool {
        lock(&self.late).contains(&session)
    }

    /// Keeps the late answers, and tells the pages about a change.
    fn set_late(&self, now: HashSet<i64>) {
        let mut old = lock(&self.late);
        if *old != now {
            *old = now;
            drop(old);
            self.changes.send_modify(|(_, number)| *number += 1);
        }
    }

    fn set_flow(&self, flow: Flow) {
        let mut old = lock(&self.flow);
        if **old != flow {
            *old = Arc::new(flow);
            drop(old);
            self.changes.send_modify(|(_, number)| *number += 1);
        }
    }

    fn send(&self, notice: Notice, talk: Option<i64>, error: bool) {
        let Notice { title, body } = notice;
        // An error here tells that no page is open.
        let _ = self.news.send(News::Notice(Arc::new(PageNotice { title, body, talk, error })));
    }

    /// The content of the conversation `session`, with its new text.
    pub(crate) fn talk(&self, session: i64) -> SharedLog {
        let log = {
            let mut logs = lock(&self.logs);
            if !logs.contains_key(&session)
                && logs.len() >= LOGS
                && let Some(oldest) = logs.iter().min_by_key(|(_, (used, _))| *used).map(|(id, _)| *id)
            {
                logs.remove(&oldest);
            }
            let (used, log) = logs.entry(session).or_insert_with(|| (Instant::now(), Arc::default()));
            *used = Instant::now();
            log.clone()
        };
        lock(&log).read(&acp::events_path(&self.home, session));
        log
    }

    /// Starts the agents of the workflows and of the schedules, as the app does, until `end`. The agents that need
    /// a terminal wait for the app.
    pub(crate) fn start_agents(self: &Arc<Self>, db: &Path, exe: PathBuf) -> Result<JoinHandle<()>, Error> {
        let mut worker = Worker::new(db, self.home.clone(), exe, false)?;
        let (changed, changes) = mpsc::channel();
        watch_database(db.to_path_buf(), move || changed.send(()).is_ok());
        let live = self.clone();
        Ok(std::thread::spawn(move || {
            let mut last_error = String::new();
            loop {
                let text = live.step(&mut worker);
                // The same error shows one time.
                if !text.is_empty() && text != last_error {
                    live.send(Notice { title: "Workflow".into(), body: text.clone() }, None, true);
                }
                last_error = text;
                loop {
                    match changes.recv_timeout(TEXT) {
                        _ if live.stop.load(Ordering::Relaxed) => return,
                        Ok(()) => break,
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
                // This time collects the writes that come together.
                std::thread::sleep(LOOK);
                while changes.try_recv().is_ok() {}
            }
        }))
    }

    /// One step of the dispatcher. Gives the text of its errors.
    fn step(&self, worker: &mut Worker) -> String {
        // The user can be in the middle of an edit, so this moves no file.
        let config = match config::read(&self.home) {
            Ok(config) => config,
            Err(e) => return e,
        };
        match worker.step(&config) {
            Ok(Some(StepResult { flow, errors, .. })) => {
                self.set_flow(flow);
                errors.join("; ")
            }
            Ok(None) => String::new(),
            Err(e) => {
                journal::error("web.workflow", "", &e);
                e.to_string()
            }
        }
    }

    /// Ends the thread of `start_agents`. A step that started an agent must also write it in the board. The agents
    /// continue, because each one has its own process.
    pub(crate) async fn end(&self, agents: JoinHandle<()>) {
        self.stop.store(true, Ordering::Relaxed);
        let start = Instant::now();
        while !agents.is_finished() && start.elapsed() < LAST_WAIT {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        if let Some(thread) = self.look.get() {
            thread.unpark();
        }
    }
}

/// Sends the notifications and the news of the conversations while a page is open.
fn look_for_news(live: &Weak<Live>, svc: &Service) {
    let mut last: Option<Look> = None;
    loop {
        let Some(live) = live.upgrade() else { return };
        if live.news.receiver_count() == 0 {
            // The next page gets no old notifications.
            last = None;
            drop(live);
            std::thread::park();
            continue;
        }
        let look = last.get_or_insert_with(|| Look::new(svc));
        look.board(&live, svc);
        look.text(&live);
        let pause = if look.talks.is_empty() { LOOK } else { TEXT };
        drop(live);
        std::thread::sleep(pause);
    }
}

/// What the last look found.
struct Look {
    version: Option<i64>,
    config: Config,
    notices: Notices,
    runs: Runs,
    schedules: ScheduleRuns,
    talks: Vec<Talk>,
    /// The size of the file of each conversation.
    sizes: HashMap<i64, u64>,
    flow: Arc<Flow>,
    idle: Instant,
}

impl Look {
    fn new(svc: &Service) -> Self {
        Self {
            version: None,
            config: Config::default(),
            notices: Notices::new(svc),
            runs: Runs::default(),
            schedules: ScheduleRuns::default(),
            talks: Vec::new(),
            sizes: HashMap::new(),
            flow: Arc::default(),
            idle: Instant::now(),
        }
    }

    fn board(&mut self, live: &Live, svc: &Service) {
        let version = svc.data_version().or_log("read.data_version");
        let changed = version != self.version;
        let flow = live.flow();
        let new_flow = !Arc::ptr_eq(&flow, &self.flow);
        let idle = self.idle.elapsed() >= IDLE;
        if !changed && !new_flow && !idle {
            return;
        }
        if let Some(config) = config::read(&live.home).or_log("config.load") {
            self.config = config;
        }
        let mut found = Vec::new();
        if changed {
            let first = self.version.is_none();
            self.version = version;
            found = self.changes(svc);
            self.read_talks(live, svc, first);
        }
        let gui = &self.config.gui;
        if new_flow {
            self.flow = flow;
            found.extend(self.notices.quiet(gui, &self.runs, &self.flow.quiet, now()));
            found.extend(self.notices.conflicts(svc, gui, &self.flow.conflicts));
        }
        if idle {
            self.idle = Instant::now();
            let projects = svc.list_projects().or_log("read.projects").unwrap_or_default();
            found.extend(self.notices.idle(svc, gui, &projects, now()));
        }
        for notice in found {
            live.send(notice, None, false);
        }
    }

    /// The notifications of a change of the board, in the order of the app.
    fn changes(&mut self, svc: &Service) -> Vec<Notice> {
        let (notices, gui) = (&mut self.notices, &self.config.gui);
        let mut found = notices.events(svc, gui).or_log("read.events").unwrap_or_default();
        found.extend(notices.stalled(svc, gui));
        if self.runs.read(svc) {
            found.extend(notices.runs(gui, &self.runs, now()));
        }
        if let Some(requests) = svc.requests().or_log("read.requests") {
            found.extend(notices.requests(gui, requests.values()));
        }
        if let Some(plans) = svc.open_plans().or_log("read.open_plans") {
            found.extend(notices.plans(gui, &plans));
        }
        if self.schedules.read(svc) {
            let members = svc.all_members().or_log("read.members").unwrap_or_default();
            let names = Names { config: &self.config, members: &members };
            let agent = |r: &kartaro_core::ScheduleRun| names.agent(&r.choice.agent, r.choice.member);
            found.extend(notices.schedules(svc, gui, &self.schedules.list, agent));
        }
        let projects = svc.list_projects().or_log("read.projects").unwrap_or_default();
        found.extend(notices.progress(svc, gui, &projects, now()));
        found
    }

    /// Reads the open conversations. One that ended gives its last notification and leaves the list.
    fn read_talks(&mut self, live: &Live, svc: &Service, first: bool) {
        let Some(open) = svc.open_talks().or_log("read.open_talks") else { return };
        for session in &open {
            if !self.talks.iter().any(|t| t.session.id == session.id) {
                self.talks.push(Talk::new(session.clone()));
            }
        }
        let wanted = self.config.gui.notifies(NotificationKind::ConversationWaiting);
        self.talks.retain_mut(|talk| {
            let id = talk.session.id;
            let session = match open.iter().find(|s| s.id == id) {
                Some(session) => Some(session.clone()),
                None => journal::found("read.session", svc.session(id)),
            };
            let Some(session) = session else { return false };
            // The page knows which conversation it shows.
            let notice = talk.read(svc, session, false).filter(|_| wanted && !first);
            if let Some(notice) = notice {
                live.send(notice, Some(id), false);
            }
            talk.session.running
        });
        live.set_late(self.talks.iter().filter(|t| t.late_answer).map(|t| t.session.id).collect());
        self.sizes.retain(|id, _| self.talks.iter().any(|t| t.session.id == *id));
    }

    fn text(&mut self, live: &Live) {
        for talk in &self.talks {
            let id = talk.session.id;
            // The file does not exist before the first event.
            let size = std::fs::metadata(acp::events_path(&live.home, id)).map_or(0, |data| data.len());
            if self.sizes.insert(id, size) != Some(size) {
                let _ = live.news.send(News::Talk(id));
            }
        }
    }
}

/// The items of a conversation. Each change has a number, so a page asks only for the items after its own number.
pub(crate) struct TalkLog {
    /// Another start of the server, or a new read of the file, has other numbers.
    pub key: u64,
    offset: u64,
    pub log: Log,
    pub number: u64,
    /// The number of the last change of each item.
    pub changed: Vec<u64>,
}

impl Default for TalkLog {
    fn default() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let start = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        // The browser keeps the number in a text, so it does not lose digits.
        let key = (start.as_secs() << 20) + NEXT.fetch_add(1, Ordering::Relaxed);
        Self { key, offset: 0, log: Log::default(), number: 0, changed: Vec::new() }
    }
}

impl TalkLog {
    fn read(&mut self, file: &Path) {
        // The file does not exist before the first event.
        let Ok((events, next)) = conversation::read_from(file, self.offset) else { return };
        if next == self.offset {
            return;
        }
        self.offset = next;
        self.number += 1;
        for event in &events {
            if let Some(at) = self.log.apply(event) {
                self.changed.resize(self.log.items.len(), self.number);
                self.changed[at] = self.number;
            }
        }
    }

    /// The first index of each item that changed after `number`.
    pub(crate) fn changed_after(&self, number: u64) -> impl Iterator<Item = usize> + '_ {
        self.changed.iter().enumerate().filter(move |(_, at)| **at > number).map(|(ix, _)| ix)
    }
}

#[cfg(test)]
mod tests;
