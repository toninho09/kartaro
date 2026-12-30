//! The process of one run: `kartaro run-exec`.
//! Doc: docs/business-rules/workflow/runs.md

use super::acp::talk;
use super::*;
use crate::CheckCommand;
use crate::acp::{End, Limits};
use crate::sandbox::Policy;
use crate::session::AgentSession;
use std::fs::TryLockError;
use std::time::SystemTime;

/// The work time of an agent (P-57). The time while the card waits for the human does not count.
pub(super) struct WorkTimer {
    limit: Duration,
    worked: Cell<Duration>,
    last: Cell<Instant>,
}

impl WorkTimer {
    /// A limit of 0 is no limit.
    pub(super) fn new(limit: Duration) -> Self {
        Self { limit, worked: Cell::default(), last: Cell::new(Instant::now()) }
    }

    /// Adds the time from the last call. `true` when the agent worked for the whole limit.
    pub(super) fn tick(&self, waits: impl Fn() -> bool) -> bool {
        if self.limit.is_zero() {
            return false;
        }
        let now = Instant::now();
        let step = now - self.last.replace(now);
        if !waits() {
            self.worked.set(self.worked.get() + step);
        }
        self.over()
    }

    pub(super) fn over(&self) -> bool {
        !self.limit.is_zero() && self.worked.get() >= self.limit
    }

    fn reason(&self) -> String {
        format!("stopped after {} min (time limit)", self.limit.as_secs() / 60)
    }
}

/// The time limit of the agents of a project.
fn work_limit(svc: &Service, key: &str) -> Result<Duration, Error> {
    Ok(Duration::from_secs(svc.workflow(key)?.max_minutes.max(0) as u64 * 60))
}

/// The process of a run (`kartaro run-exec <id>`): runs the script, waits for its end and saves
/// the result. A headless agent stops when the run is cancelled or at the time limit.
pub fn exec(svc: &mut Service, home: &Path, id: i64) -> Result<(), Error> {
    let limit = work_limit(svc, &svc.run(id)?.project)?;
    exec_run(svc, home, id, limit)
}

pub(super) fn exec_run(svc: &mut Service, home: &Path, id: i64, limit: Duration) -> Result<(), Error> {
    let io = |e: std::io::Error| Error::Invalid(format!("cannot run the agent: {e}"));
    let runs = runs_dir(home);
    let lock = lock_file(&runs, &run_stem(id)).map_err(io)?;
    // A dispatcher can hold the shared lock for a moment (`alive`), so wait for it.
    lock.lock().map_err(io)?;
    if !svc.begin_run(id)? {
        return Err(Error::Invalid(format!("the run {id} does not wait for a start")));
    }
    let run = svc.run(id)?;
    let log = run.headless().then(|| log_path(home, id));
    // A new start of the run can come before this process sees the stop. The run of a headless agent
    // ends before its process only when the human or a move of the card stops it (P-51).
    let stopped = |svc: &Service| match svc.run(id) {
        Ok(r) => !r.state.active() || r.state == RunState::Queued || r.started_at != run.started_at,
        Err(e) => deleted(&e),
    };
    let talk = svc.last_session(SessionOwner::Run(id))?.filter(|s| s.acp).map(|s| s.id);
    let setup = match (&run.folder, &run.branch) {
        (Some(folder), Some(_)) => {
            set_up(svc, home, &run.project, Path::new(folder), run.in_background(), talk, || stopped(svc))
        }
        _ => Ok(Some(CheckOutcome { passed: true, ..Default::default() })),
    };
    let setup = save_setup(svc, &run.reference, setup);
    // The setup does not use the time of the agent.
    let timer = WorkTimer::new(limit);
    if run.mode == RunMode::Acp
        && let Ok(()) = &setup
    {
        return exec_talk_run(svc, home, &run, &timer);
    }
    let cancelled = || timer.tick(|| matches!(svc.card_activity(run.task_id), Ok(None))) || stopped(svc);
    journal::info("agent.start", &run.reference, format!("{} ({}, run {id})", run.choice.text(), run.rule.as_str()));
    let before = log.as_deref().map_or(0, size);
    let ready = setup.is_ok();
    let result = setup.map_err(std::io::Error::other).and_then(|()| {
        run_script(
            &platform::script_path(&runs, &run_stem(id)),
            log.as_deref(),
            &run.choice,
            run.folder.as_deref(),
            cancelled,
            || stop_grace(home),
        )
    });
    let output = log.as_deref().map(|log| failed_output(log, before, &result)).unwrap_or_default();
    let ended = end_text(&result);
    let reason = match result {
        Ok(_) if timer.over() => timer.reason(),
        Ok(status) => match status.code() {
            Some(code) => format!("the agent ended (exit {code}) and did not finish the card"),
            None => "the agent was stopped".into(),
        },
        Err(e) if !ready => e.to_string(),
        Err(e) => format!("cannot run the agent: {e}"),
    };
    journal::info("agent.end", &run.reference, format!("run {id}: {ended}"));
    if svc.run(id).is_err_and(|e| deleted(&e)) {
        return Ok(());
    }
    // Before the end of the run, so that "Continue" shows with the failure.
    if let Some(s) = svc.last_session(SessionOwner::Run(id))? {
        let end = svc.run(id)?.ended_at.filter(|end| *end >= s.started_at).unwrap_or_else(crate::now);
        let stores = Stores::from_env();
        session::finish(svc, &stores, &s, Some(end))?;
        // In a terminal, the CLI stays open and shows the limit to the human.
        if run.headless()
            && ready
            && !timer.over()
            && let Some(until) = quota::limit_until(&stores, &s.agent, &session_id(svc, s.owner)?, &output)
            && svc.wait_for_limit(id, run.started_at, until)?
        {
            return Ok(());
        }
    }
    svc.end_run_from(id, Some(run.started_at), &reason)
}

/// `true` when the human deleted the card or the project of the run. Its agent stops. A failed read stops nothing.
fn deleted(e: &Error) -> bool {
    matches!(e, Error::NotFound(_))
}

/// The agent of a run in an ACP conversation (P-80). A finished run gives its slot free, as in a terminal,
/// and the conversation closes a short time later.
fn exec_talk_run(svc: &mut Service, home: &Path, run: &Run, timer: &WorkTimer) -> Result<(), Error> {
    let id = run.id;
    journal::info("agent.start", &run.reference, format!("{} ({}, run {id})", run.choice.text(), run.rule.as_str()));
    let stop = |svc: &Service, waits: bool| {
        let stopped = |r: Run| !(r.state.active() || r.state == RunState::Done) || r.state == RunState::Queued;
        timer.tick(|| waits || matches!(svc.card_activity(run.task_id), Ok(None)))
            || match svc.run(id) {
                Ok(r) => r.started_at != run.started_at || stopped(r),
                Err(e) => deleted(&e),
            }
    };
    let finished = |svc: &Service| svc.run_finished(id).unwrap_or(false);
    let limits = Limits {
        stop: &stop,
        finished: &finished,
        one_turn: false,
        fail: true,
        grace: Limits::GRACE,
        idle_chat: false,
    };
    let owner = SessionOwner::Run(id);
    let (end, output) = talk(svc, home, owner, limits);
    let reason = match &end {
        End::Stopped if timer.over() => timer.reason(),
        End::Stopped => "the agent was stopped".into(),
        End::Closed if finished(svc) => "the conversation closed after the end of the work".into(),
        End::Closed => "the conversation closed and the agent did not finish the card".into(),
        End::Failed(e) => e.clone(),
    };
    journal::info("agent.end", &run.reference, format!("run {id}: {reason}"));
    if svc.run(id).is_err_and(|e| deleted(&e)) {
        return Ok(());
    }
    if let Some(s) = svc.last_session(owner)? {
        let ended = svc.run(id)?.ended_at.filter(|end| *end >= s.started_at).unwrap_or_else(crate::now);
        super::acp::finish(svc, home, &s, Some(ended))?;
        if matches!(end, End::Failed(_))
            && let Some(until) = quota::limit_until(&Stores::from_env(), &s.agent, &session_id(svc, owner)?, &output)
            && svc.wait_for_limit(id, run.started_at, until)?
        {
            return Ok(());
        }
    }
    svc.end_run_from(id, Some(run.started_at), &reason)
}

/// The setup of the worktree of a "Run agent" (`kartaro session-setup`). The script calls it before the
/// agent. An error stops the script.
pub fn exec_session_setup(svc: &mut Service, home: &Path, id: i64) -> Result<(), Error> {
    let s = svc.session(id)?;
    set_up_session(svc, home, &s, false).map_err(Error::Invalid)
}

/// Runs the setup in the worktree of a "Run agent" (P-149). A failure goes to the work log of the card.
pub(super) fn set_up_session(svc: &mut Service, home: &Path, s: &AgentSession, background: bool) -> Result<(), String> {
    let (SessionOwner::Task(task), Some(_)) = (s.owner, &s.branch) else { return Ok(()) };
    let reference = svc.task_by_id(task).map_err(|e| e.to_string())?.ok_or("the card does not exist")?.reference;
    // A new start or a deleted card closes the conversation.
    let stop = || !svc.last_session(s.owner).is_ok_and(|l| l.is_some_and(|l| l.id == s.id));
    let setup = set_up(svc, home, &s.project, &s.folder, background, s.acp.then_some(s.id), stop);
    save_setup(svc, &reference, setup)
}

/// Runs the setup command of the project in the worktree `folder` (P-64).
fn set_up(
    svc: &Service,
    home: &Path,
    project: &str,
    folder: &Path,
    background: bool,
    talk: Option<i64>,
    stop: impl Fn() -> bool,
) -> Result<Option<CheckOutcome>, Error> {
    let Some(command) = svc.setup_for(project)? else {
        return Ok(Some(CheckOutcome { passed: true, ..Default::default() }));
    };
    let repo = svc.repo_path(project)?.ok_or_else(|| Error::Invalid("the repository folder does not exist".into()))?;
    if !background {
        println!("kartaro: setup of the worktree: {}", command.0);
    }
    let sandbox = svc.project_sandbox(project)?.map(|s| s.policy(folder, "", home, Some(&repo))).transpose()?;
    // The conversation shows why the agent does not start yet.
    let events = talk.map(|id| crate::acp::events_path(home, id));
    let show = |on| {
        events.iter().for_each(|path| {
            crate::acp::write_setup(path, on).or_log("acp.events");
        })
    };
    show(true);
    let outcome = one_setup(home, &repo, folder, &command, sandbox.as_ref(), stop);
    show(false);
    outcome
}

/// Runs `worktree::set_up` in one process at a time for each worktree: the reviewers of a card can start
/// together (P-124). The next process then finds that the command passed. `None`: `stop` ended the wait or
/// the command.
pub(super) fn one_setup(
    home: &Path,
    repo: &Path,
    folder: &Path,
    command: &CheckCommand,
    sandbox: Option<&Policy>,
    stop: impl Fn() -> bool,
) -> Result<Option<CheckOutcome>, Error> {
    let failed = |e: std::io::Error| Error::Invalid(format!("cannot lock the worktree: {e}"));
    let runs = runs_dir(home);
    std::fs::create_dir_all(&runs).map_err(failed)?;
    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    let lock = lock_file(&runs, &format!("setup-{name}")).map_err(failed)?;
    // The cleanup of the old run files must not delete a lock in use.
    lock.set_modified(SystemTime::now()).map_err(failed)?;
    while let Err(e) = lock.try_lock() {
        match e {
            TryLockError::Error(e) => return Err(failed(e)),
            TryLockError::WouldBlock if stop() => return Ok(None),
            TryLockError::WouldBlock => std::thread::sleep(Duration::from_millis(100)),
        }
    }
    worktree::set_up(repo, folder, command, sandbox, stop)
}

/// Saves the output of a failed setup in the work log of the card. The error is the reason of the run.
fn save_setup(svc: &mut Service, reference: &str, setup: Result<Option<CheckOutcome>, Error>) -> Result<(), String> {
    match setup {
        Ok(Some(o)) if o.passed => Ok(()),
        Ok(Some(o)) => {
            svc.record_check_failure(&Actor::Human, reference, &o).or_log("setup.log");
            Err(o.summary())
        }
        Ok(None) => Err("the setup was stopped".into()),
        Err(e) => Err(format!("setup failed: {e}")),
    }
}

/// How the process of an agent ended, for the service log.
fn end_text(result: &std::io::Result<ExitStatus>) -> String {
    result.as_ref().map_or_else(|e| format!("cannot run: {e}"), ToString::to_string)
}

/// The ID of the last conversation. Some CLIs have it only after `session::finish`.
pub(super) fn session_id(svc: &Service, owner: SessionOwner) -> Result<String, Error> {
    Ok(svc.last_session(owner)?.map(|s| s.session).unwrap_or_default())
}

pub(super) fn size(file: &Path) -> u64 {
    std::fs::metadata(file).map_or(0, |m| m.len())
}

/// The bytes that `failed_output` reads at the end of a log. An error can have a long stack trace.
const ERROR_BYTES: u64 = 64 * 1024;

/// The end of the text that a failed agent wrote after the first `before` bytes of its log. An older
/// start of the run can have an old error. Empty when the agent ended well: its answer can also have such a text.
pub(super) fn failed_output(log: &Path, before: u64, result: &std::io::Result<ExitStatus>) -> String {
    if !matches!(result, Ok(status) if !status.success()) {
        return String::new();
    }
    text_after(log, before)
}

/// The end of the text of `log` after its first `before` bytes.
pub(super) fn text_after(log: &Path, before: u64) -> String {
    let from = before.max(size(log).saturating_sub(ERROR_BYTES));
    let mut bytes = Vec::new();
    let read = File::open(log).and_then(|mut f| {
        f.seek(SeekFrom::Start(from))?;
        f.read_to_end(&mut bytes)
    });
    read.map_or(String::new(), |_| String::from_utf8_lossy(&bytes).into_owned())
}

/// Runs the script of an agent and waits for its end. With a `log`, the agent has no terminal and
/// stops when `cancelled` gives `true`. `grace` is the time that it then has to end.
fn run_script(
    script: &Path,
    log: Option<&Path>,
    choice: &AgentChoice,
    folder: Option<&str>,
    cancelled: impl Fn() -> bool,
    grace: impl Fn() -> Duration,
) -> std::io::Result<ExitStatus> {
    let (program, args) = platform::script_program(script);
    let mut command = Command::new(program);
    command.args(args);
    if let Some(log) = log {
        let log = platform::open_log(log)?;
        let errors = log.try_clone()?;
        command.stdin(Stdio::null()).stdout(log).stderr(errors);
    }
    models::check_profile(choice, Path::new(folder.unwrap_or_default())).map_err(std::io::Error::other)?;
    if log.is_none() {
        return command.spawn()?.wait();
    }
    // The agent has its own process tree, so a cancel stops its children too.
    let mut child = platform::spawn_tree(&mut command)?;
    // Without the file, only the lock tells that the agent works.
    std::fs::write(pid_file(script), child.id().to_string()).or_log("agent.pid");
    let result = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => {}
            Err(e) => break Err(e),
        }
        if cancelled() {
            break stop(child, grace());
        }
        std::thread::sleep(Duration::from_millis(500));
    };
    journal::remove_file(&pid_file(script));
    result
}

/// The time that a cancelled agent has to end. The read is at the cancel, so a new value works at once.
pub fn stop_grace(home: &Path) -> Duration {
    config::read(home).or_log("config.load").unwrap_or_default().stop_grace()
}

/// Asks the process group of an agent to end, and kills it after `grace` (P-50). The shell of the
/// script can end before the agent, so this waits for the group.
pub(super) fn stop(mut child: Child, grace: Duration) -> std::io::Result<ExitStatus> {
    let (group, end) = (child.id(), Instant::now() + grace);
    platform::ask_tree_to_stop(group);
    loop {
        // Collects the exit status. A process that ended stays in the group until then.
        child.try_wait()?;
        if !platform::tree_alive(group) {
            break;
        }
        if Instant::now() >= end {
            platform::kill_tree(group);
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    child.wait()
}

/// The config with the installed agents, for the choice of the reserve agent (P-95).
fn installed_config(home: &Path) -> Config {
    let mut config = config::read(home).or_log("config.load").unwrap_or_default();
    config.find_agents(platform::login_shell_path());
    config
}

/// The process of an agent of a schedule (`kartaro schedule-exec <id>`): runs the script, waits for
/// its end and saves the result.
pub fn exec_schedule(svc: &mut Service, home: &Path, id: i64) -> Result<(), Error> {
    let io = |e: std::io::Error| Error::Invalid(format!("cannot run the agent: {e}"));
    let runs = runs_dir(home);
    let stem = schedule_stem(id);
    let lock = lock_file(&runs, &stem).map_err(io)?;
    // A dispatcher can hold the shared lock for a moment (`alive`), so wait for it.
    lock.lock().map_err(io)?;
    if !svc.begin_schedule_run(id)? {
        return Err(Error::Invalid(format!("the run {id} of a schedule does not wait for a start")));
    }
    let run = svc.schedule_run(id)?;
    let log = schedule_log_path(home, id);
    let timer = WorkTimer::new(work_limit(svc, &run.project)?);
    if run.mode == Some(RunMode::Acp) {
        return exec_talk_schedule(svc, home, &run, &timer);
    }
    let cancelled = || timer.tick(|| false) || schedule_stopped(svc, id);
    journal::info("agent.start", &run.project, format!("{} (schedule run {id})", run.choice.text()));
    let before = size(&log);
    let result = run_script(
        &platform::script_path(&runs, &stem),
        Some(&log),
        &run.choice,
        run.folder.as_deref(),
        cancelled,
        || stop_grace(home),
    );
    let output = failed_output(&log, before, &result);
    journal::info("agent.end", &run.project, format!("schedule run {id}: {}", end_text(&result)));
    let error = match result {
        Ok(_) if timer.over() => Some(timer.reason()),
        Ok(status) if status.success() => None,
        Ok(status) => Some(match status.code() {
            Some(code) => format!("the agent ended (exit {code})"),
            None => "the agent was stopped".into(),
        }),
        Err(e) => Some(format!("cannot run the agent: {e}")),
    };
    if svc.schedule_run(id).is_err_and(|e| deleted(&e)) {
        return Ok(());
    }
    if let Some(s) = svc.last_session(SessionOwner::Schedule(id))? {
        let stores = Stores::from_env();
        session::finish(svc, &stores, &s, Some(crate::now()))?;
        if error.is_some()
            && !timer.over()
            && let Some(until) = quota::limit_until(&stores, &s.agent, &session_id(svc, s.owner)?, &output)
        {
            return svc.limit_schedule_run(id, until, &installed_config(home));
        }
    }
    svc.end_schedule_run(id, error.as_deref())
}

/// `true` when the human stopped the run `id` of a schedule or deleted its project.
fn schedule_stopped(svc: &Service, id: i64) -> bool {
    match svc.schedule_run(id) {
        Ok(r) => r.state == ScheduleState::Cancelled,
        Err(e) => deleted(&e),
    }
}

/// The agent of a schedule in an ACP conversation (P-80). It ends with its first turn.
fn exec_talk_schedule(svc: &mut Service, home: &Path, run: &ScheduleRun, timer: &WorkTimer) -> Result<(), Error> {
    let id = run.id;
    journal::info("agent.start", &run.project, format!("{} (schedule run {id})", run.choice.text()));
    let stop = |svc: &Service, waits: bool| timer.tick(|| waits) || schedule_stopped(svc, id);
    let limits = Limits {
        stop: &stop,
        finished: &|_| true,
        one_turn: true,
        fail: true,
        grace: Duration::ZERO,
        idle_chat: false,
    };
    let owner = SessionOwner::Schedule(id);
    let (end, output) = talk(svc, home, owner, limits);
    journal::info("agent.end", &run.project, format!("schedule run {id}: {end:?}"));
    let error = match end {
        End::Closed => None,
        End::Stopped if timer.over() => Some(timer.reason()),
        End::Stopped => Some("the agent was stopped".into()),
        End::Failed(e) => Some(e),
    };
    if svc.schedule_run(id).is_err_and(|e| deleted(&e)) {
        return Ok(());
    }
    if let Some(s) = svc.last_session(owner)? {
        super::acp::finish(svc, home, &s, Some(crate::now()))?;
        if error.is_some()
            && !timer.over()
            && let Some(until) = quota::limit_until(&Stores::from_env(), &s.agent, &session_id(svc, owner)?, &output)
        {
            return svc.limit_schedule_run(id, until, &installed_config(home));
        }
    }
    svc.end_schedule_run(id, error.as_deref())
}
