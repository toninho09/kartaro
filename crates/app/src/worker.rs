//! The work of the process behind the board: the wait for a change of the database and the steps of the
//! dispatcher (P-32). Each interface runs them on its own background thread.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use kartaro_core::config::{Config, RunMode};
use kartaro_core::conflicts::{Conflicts, Detector};
use kartaro_core::dispatch::{self, Dispatcher, TerminalStart, Tick};
use kartaro_core::journal::{self, OrLog};
use kartaro_core::watch::Watch;
use kartaro_core::{AgentSession, Error, Service, platform};

/// The longest time between two calls of `watch_database`.
const HEARTBEAT: Duration = Duration::from_secs(5);

/// Why a card waits in a process with no terminals.
pub const NEEDS_APP: &str = "The agent of this card opens in a terminal. Open the Kartaro app to start it";

/// Waits for the changes of the database on its own thread (A-24), so an idle board uses no CPU.
/// Calls `changed` for a change and for each `HEARTBEAT`, until `changed` returns `false`.
pub fn watch_database(db: PathBuf, mut changed: impl FnMut() -> bool + Send + 'static) {
    std::thread::spawn(move || {
        let mut open: Option<(Service, Watch)> = None;
        let mut version = -1;
        loop {
            if open.is_none() {
                open = Service::open(&db).or_log("watch.open").map(|svc| {
                    let watch = svc.watch();
                    (svc, watch)
                });
            }
            let seen = open
                .as_mut()
                .and_then(|(svc, watch)| svc.wait_change(watch, version, Some(HEARTBEAT)).or_log("watch.wait"));
            match seen {
                Some(seen) => version = seen,
                // The next turn opens the database again.
                None => {
                    open = None;
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
            if !changed() {
                break;
            }
        }
    });
}

/// What the dispatcher knows about the cards and is not in the database.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Flow {
    /// Why the cards wait, by task ID.
    pub waiting: HashMap<i64, String>,
    /// The IDs of the cards in `waiting`, in the start order, project after project.
    pub queue: Vec<i64>,
    /// The cards that the workflow starts next, by task ID.
    pub next: HashSet<i64>,
    /// The runs with no sign of work, and the time of the last sign (P-57).
    pub quiet: HashMap<i64, i64>,
    /// The cards that change the same files (P-59).
    pub conflicts: Conflicts,
}

/// The dispatcher and its own database connection. It works on a background thread, because it
/// runs git and waits for the write lock.
pub struct Worker {
    svc: Service,
    home: PathBuf,
    dispatcher: Dispatcher,
    terminals: bool,
    version: i64,
    /// The time of the next step when the database does not change (`Dispatcher::pause`).
    next: Option<Instant>,
    detector: Detector,
    flow: Flow,
}

/// The result of a step.
pub struct StepResult {
    /// The runs that need a terminal.
    pub started: Vec<TerminalStart>,
    /// The open conversations that a new run continues (P-61).
    pub close: Vec<AgentSession>,
    /// A part whose look failed has the values of the step before.
    pub flow: Flow,
    /// What failed. The other parts of the result are correct.
    pub errors: Vec<String>,
}

impl Worker {
    /// `home` is the data folder, `exe` the program that the agents start for their tools. Without `terminals`,
    /// the runs that need a terminal in Kartaro wait for a process that has them.
    pub fn new(db: &Path, home: PathBuf, exe: PathBuf, terminals: bool) -> Result<Self, Error> {
        Ok(Self {
            svc: Service::open(db)?,
            dispatcher: Dispatcher::new(home.clone(), exe, terminals, None),
            home,
            terminals,
            version: -1,
            next: None,
            detector: Detector::default(),
            flow: Flow::default(),
        })
    }

    /// `None` when there is nothing to do.
    pub fn step(&mut self, config: &Config) -> Result<Option<StepResult>, Error> {
        let version = self.svc.data_version()?;
        if version == self.version && self.next.is_some_and(|at| Instant::now() < at) {
            return Ok(None);
        }
        // After an error, the next call tries again.
        (self.version, self.next) = (version, None);
        // The default agent must be an installed one (P-74). The first read of the PATH can take some seconds.
        let mut config = config.clone();
        config.find_agents(platform::login_shell_path());
        let config = &config;
        let Tick { started, mut errors } = self.dispatcher.tick(&mut self.svc, config);
        let mut check = |op: &str, e: Error| {
            journal::error("dispatcher", op, &e);
            errors.push(format!("{op}: {e}"));
        };
        let (mut waiting, mut queue_order, mut next_cards) = (HashMap::new(), Vec::new(), HashSet::new());
        let mut close = Vec::new();
        // An error here must not drop `started`: these runs wait for their terminals.
        for p in self.svc.list_projects().map_err(|e| check("projects", e)).unwrap_or_default() {
            match dispatch::queue(&self.svc, &p.key, config) {
                Ok(queue) => {
                    match dispatch::next_card(&self.svc, &p.key, &queue) {
                        Ok(id) => next_cards.extend(id),
                        Err(e) => check(&p.key, e),
                    }
                    for c in queue {
                        close.extend(c.open_conversation().cloned());
                        let app = !self.terminals && config.run_mode(&c.choice, c.mode) == RunMode::Kartaro;
                        let reason = c.blocked.or_else(|| app.then(|| NEEDS_APP.to_string()));
                        if let Some(reason) = reason {
                            queue_order.push(c.task_id);
                            waiting.insert(c.task_id, reason);
                        }
                    }
                }
                Err(e) => check(&p.key, e),
            }
        }
        (self.flow.waiting, self.flow.queue, self.flow.next) = (waiting, queue_order, next_cards);
        match dispatch::quiet_runs(&self.svc, &self.home, config.quiet_minutes) {
            Ok(quiet) => self.flow.quiet = quiet,
            Err(e) => check("quiet runs", e),
        }
        match self.detector.look(&self.svc) {
            Ok(conflicts) => self.flow.conflicts = conflicts.clone(),
            Err(e) => check("conflicts", e),
        }
        let pause = self.dispatcher.pause(&self.svc).map_err(|e| check("pause", e)).ok();
        if errors.is_empty() {
            self.next = pause.map(|pause| Instant::now() + pause);
        }
        Ok(Some(StepResult { started, close, flow: self.flow.clone(), errors }))
    }
}
