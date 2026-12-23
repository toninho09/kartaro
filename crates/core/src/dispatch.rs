//! Starts the agents of the workflow (P-32). The board and `kartaro work` call `tick`. The
//! process of each run is `kartaro run-exec <id>` (`exec`): it holds a lock while the agent runs.

use std::cell::Cell;
use std::collections::HashMap;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use crate::config::{self, Config, RunMode};
use crate::journal::{self, OrLog};
use crate::prompts::PromptKind;
use crate::run::{self, RunRequest};
use crate::service::limit_text;
use crate::session::{self, SessionOwner, Stores};
use crate::workflow::open_text;
use crate::{
    Actor, AgentChoice, AgentSession, Candidate, Concurrency, Error, OldBranch, Run, RunState, ScheduleRun,
    ScheduleState, Service, merge, merge_check, models, platform, quota, schedule, worktree,
};

/// The time between two looks at the old entries of `git stash`.
const STASH_INTERVAL: Duration = Duration::from_secs(3600);

/// The longest time between two steps while an agent works or a card waits for one.
const BUSY_PAUSE: Duration = Duration::from_secs(5);
/// The longest time between two steps while there is no work.
const IDLE_PAUSE: Duration = Duration::from_secs(60);

/// The files of the runs: `<home>/runs`.
pub struct Dispatcher {
    home: PathBuf,
    exe: PathBuf,
    /// `true` when the caller can open a terminal in Kartaro.
    terminals: bool,
    /// Only this project.
    project: Option<String>,
    /// The worktrees that git refused to remove. Each one gives one work log line.
    kept: Vec<PathBuf>,
    /// The time of the last look at the old entries of `git stash`.
    stashes: Option<Instant>,
}

/// The result of `Dispatcher::tick`.
#[derive(Default)]
pub struct Tick {
    /// The runs that started, also when there are errors.
    pub started: Vec<TerminalStart>,
    /// The parts of the step that failed.
    pub errors: Vec<String>,
}

impl Tick {
    /// The value of `result`. An error goes in the list and in the service log.
    fn check<T>(&mut self, part: &str, name: &str, result: Result<T, Error>) -> Option<T> {
        result
            .inspect_err(|e| {
                journal::error("dispatcher", name, format!("{part}: {e}"));
                self.errors.push(format!("{part} {name}: {e}").replace(" :", ":"));
            })
            .ok()
    }
}

/// A run that the caller opens in a terminal: the run and the program with its arguments.
pub type TerminalStart = (Run, (String, Vec<String>));

impl Dispatcher {
    pub fn new(home: PathBuf, exe: PathBuf, terminals: bool, project: Option<String>) -> Self {
        Self { home, exe, terminals, project, kept: Vec::new(), stashes: None }
    }

    /// One step: updates the runs, removes the worktrees of finished cards and starts the cards
    /// that are ready. The caller opens a terminal for each run that is not headless. An error stops
    /// only its own part: the other projects continue (A-30).
    pub fn tick(&mut self, svc: &mut Service, config: &Config) -> Tick {
        let mut tick = Tick::default();
        let runs = runs_dir(&self.home);
        tick.check("runs", "", svc.settle_runs(|id| alive(&runs, &run_stem(id))));
        tick.check("schedules", "", svc.settle_schedule_runs(|id| alive(&runs, &schedule_stem(id))));
        for s in tick.check("conversations", "", svc.unfinished_sessions()).unwrap_or_default() {
            tick.check("conversation", &s.id.to_string(), settle_session(svc, &runs, &s));
        }
        merge_check::recover(&self.home);
        tick.check("stashes", "", self.drop_stashes(svc, config));
        self.clean_worktrees(svc, &mut tick);
        tick.check("schedules", "", svc.fire_due(crate::now(), &schedule::local_zone(), self.project.as_deref()));
        for project in tick.check("projects", "", svc.list_projects()).unwrap_or_default() {
            if self.project.as_ref().is_some_and(|key| *key != project.key) {
                continue;
            }
            let result = self.start_project(svc, config, &project.key, &mut tick.started);
            tick.check("project", &project.key, result);
        }
        tick
    }

    /// Starts the schedules and the cards of one project that are ready.
    fn start_project(
        &self,
        svc: &mut Service,
        config: &Config,
        key: &str,
        started: &mut Vec<TerminalStart>,
    ) -> Result<(), Error> {
        while let Some(run) = svc.claim_schedule_run(key, config)? {
            if let Err(e) = self.start_schedule(svc, config, &run) {
                journal::error("schedule.start", key, &e);
                svc.end_schedule_run(run.id, Some(&e.to_string()))?;
            }
        }
        // Each start changes the slots, so the list is read again after it.
        while let Some(candidate) = self.next(svc, key, config)? {
            let Some(run) = svc.claim_run(&candidate, config)? else { break };
            match self.start(svc, config, &run, &candidate) {
                Ok(program) => started.push((svc.run(run.id)?, program)),
                Err(e) => {
                    journal::error("run.start", &run.reference, &e);
                    svc.end_run(run.id, &e.to_string())?;
                }
            }
        }
        Ok(())
    }

    /// The time until the next `tick`, when the database does not change before. The end of a process
    /// and a change in git do not change the database, so work in progress needs more steps.
    pub fn pause(&self, svc: &Service) -> Result<Duration, Error> {
        let (working, next_at) = svc.schedule_work()?;
        let mut busy = working
            || !svc.active_runs()?.is_empty()
            || svc.unfinished_sessions()?.iter().any(|s| !matches!(s.owner, SessionOwner::Plan(_)))
            || svc.finished_worktrees()?.iter().any(|(_, _, f)| f.is_dir() && !self.kept.contains(f));
        for project in svc.list_projects()? {
            busy = busy || !svc.run_candidates(&project.key)?.is_empty();
        }
        if busy {
            return Ok(BUSY_PAUSE);
        }
        let next = next_at.map_or(IDLE_PAUSE, |at| Duration::from_secs((at - crate::now()).max(1) as u64));
        Ok(next.min(IDLE_PAUSE))
    }

    /// Deletes the old changes of the merge checks from `git stash`, at the start and each hour (P-50).
    fn drop_stashes(&mut self, svc: &Service, config: &Config) -> Result<(), Error> {
        if config.merge_stash_days == 0 || self.stashes.is_some_and(|at| at.elapsed() < STASH_INTERVAL) {
            return Ok(());
        }
        self.stashes = Some(Instant::now());
        let before = crate::now() - i64::from(config.merge_stash_days) * 86400;
        for project in svc.list_projects()? {
            if self.project.as_ref().is_none_or(|key| *key == project.key)
                && let Some(repo) = svc.repo_path(&project.key)?
            {
                merge_check::drop_stashes(&repo, before);
            }
        }
        Ok(())
    }

    fn next(&self, svc: &Service, key: &str, config: &Config) -> Result<Option<Candidate>, Error> {
        // The check of a merge uses the worktree of the card (P-42).
        let ready = |c: &Candidate| c.blocked.is_none() && (c.headless || self.terminals);
        Ok(queue(svc, key, config)?.into_iter().find(|c| ready(c) && !merge_check::working(&self.home, &c.reference)))
    }

    /// Prepares the folder and the script. Starts the process of a headless run.
    fn start(
        &self,
        svc: &mut Service,
        config: &Config,
        run: &Run,
        candidate: &Candidate,
    ) -> Result<(String, Vec<String>), Error> {
        let repo = svc
            .repo_path(&run.project)?
            .ok_or_else(|| Error::Invalid("the repository folder does not exist".into()))?;
        // A run that starts again keeps its folder.
        let old = run.folder.as_ref().map(PathBuf::from).filter(|f| f.is_dir() && run.branch.is_none());
        let folder = if let Some(folder) = old {
            folder
        } else if candidate.concurrency == Concurrency::Worktree || run.branch.is_some() {
            let (key, number) = crate::parse_reference(&run.reference)?;
            let base = svc.workflow(&run.project)?.base_branch;
            let (folder, branch) = worktree::ensure(&repo, &self.home.join("worktrees"), key, number, &base)?;
            svc.set_run_folder(run.id, &folder, Some(&branch))?;
            folder
        } else {
            svc.set_run_folder(run.id, &repo, None)?;
            repo
        };
        let runs = runs_dir(&self.home);
        let io = |e: std::io::Error| Error::Invalid(format!("cannot start the agent: {e}"));
        platform::shell_ready().map_err(|e| io(std::io::Error::other(e)))?;
        std::fs::create_dir_all(&runs).map_err(io)?;
        let owner = SessionOwner::Run(run.id);
        // The answer of the human or "Continue": the agent keeps its conversation when it has one.
        let resume = candidate.resume.is_some() && run.can_continue;
        let agent = &run.choice.agent;
        let template = session::with_choice(&config.command_for(agent, run.mode()), &run.choice)?;
        // The conversation of the author, when it is in the same folder (P-61).
        let kept = match candidate.from.as_ref().filter(|s| !s.running && s.folder == folder) {
            Some(s) => session::adopt(svc, s, run.id, &template, run.mode())?,
            None => None,
        };
        let template = match kept {
            Some(command) => command,
            None => session::prepare(svc, owner, agent, &template, run.mode(), &folder, resume)?,
        };
        let own = if run.prompt.is_empty() { config.prompt(run.rule.prompt_kind()) } else { &run.prompt };
        let text = if resume { config.prompt(PromptKind::Continue) } else { own };
        let mut prompt = config::fill_prompt(text, &run.reference);
        if candidate.resume.is_some() && !resume {
            prompt += " ";
            prompt += &config::fill_prompt(config.prompt(PromptKind::Resume), &run.reference);
        }
        let request = RunRequest {
            reference: &run.reference,
            bin: agent,
            mode: run.mode(),
            template: &template,
            prompt: &prompt,
            repo: &folder,
            runs: &runs,
            exe: &self.exe,
            terminal: config.gui.terminal_app,
            session: None,
        };
        std::fs::write(platform::script_path(&runs, &run_stem(run.id)), platform::script_text(&request, None))
            .map_err(io)?;
        let program = (self.exe.to_string_lossy().to_string(), vec!["run-exec".to_string(), run.id.to_string()]);
        if run.headless {
            self.spawn(&program.1).map_err(io)?;
        }
        Ok(program)
    }

    /// Starts `kartaro` with no terminal.
    fn spawn(&self, args: &[String]) -> std::io::Result<()> {
        let mut command = Command::new(&self.exe);
        command.args(args).env("KARTARO_HOME", &self.home);
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let mut child = platform::spawn_tree(&mut command)?;
        // Collect the exit status, so the process does not stay as a zombie.
        std::thread::spawn(move || child.wait());
        Ok(())
    }

    /// Writes the script of an agent of a schedule (P-47) and starts its process. The agent works
    /// in the folder of the repository, also in a project with worktrees.
    fn start_schedule(&self, svc: &mut Service, config: &Config, run: &ScheduleRun) -> Result<(), Error> {
        let repo = svc
            .repo_path(&run.project)?
            .ok_or_else(|| Error::Invalid("the repository folder does not exist".into()))?;
        svc.set_schedule_run_folder(run.id, &repo)?;
        let runs = runs_dir(&self.home);
        let io = |e: std::io::Error| Error::Invalid(format!("cannot start the agent: {e}"));
        platform::shell_ready().map_err(|e| io(std::io::Error::other(e)))?;
        std::fs::create_dir_all(&runs).map_err(io)?;
        let mode = RunMode::Headless;
        let agent = &run.choice.agent;
        let template = session::with_choice(&config.command_for(agent, mode), &run.choice)?;
        let template = session::prepare(svc, SessionOwner::Schedule(run.id), agent, &template, mode, &repo, false)?;
        let request = RunRequest {
            reference: &run.project,
            bin: agent,
            mode,
            template: &template,
            prompt: &run.prompt,
            repo: &repo,
            runs: &runs,
            exe: &self.exe,
            terminal: config.gui.terminal_app,
            session: None,
        };
        std::fs::write(platform::script_path(&runs, &schedule_stem(run.id)), platform::script_text(&request, None))
            .map_err(io)?;
        self.spawn(&["schedule-exec".to_string(), run.id.to_string()]).map_err(io)
    }

    /// Removes the worktrees and the merged branches of the finished cards. A worktree with changes stays, and the work
    /// log of the card says so.
    fn clean_worktrees(&mut self, svc: &mut Service, tick: &mut Tick) {
        let list = tick.check("worktrees", "", svc.finished_worktrees()).unwrap_or_default();
        let runs = runs_dir(&self.home);
        // The CLI of a finished card can still be open in its terminal.
        let busy: Vec<_> =
            list.iter().filter(|(id, _, f)| f.is_dir() && alive(&runs, &run_stem(*id))).map(|x| x.2.clone()).collect();
        for (_, reference, folder) in list {
            let merging = merge_check::working(&self.home, &reference);
            if !folder.is_dir() || merging || busy.contains(&folder) || self.kept.contains(&folder) {
                continue;
            }
            if let Err(e) = worktree::remove(&folder) {
                let line = format!("the worktree {} stays: {e}", folder.display());
                journal::warn("worktree.remove", &reference, &line);
                self.kept.push(folder);
                tick.check("worktree", &reference, log_once(svc, &reference, &line));
            }
        }
        for old in tick.check("branches", "", svc.old_branches()).unwrap_or_default() {
            tick.check("branch", &old.branch, delete_old_branch(svc, &old));
        }
    }
}

/// Saves the end of a conversation whose process ended, or its use until now.
fn settle_session(svc: &mut Service, runs: &Path, s: &AgentSession) -> Result<(), Error> {
    let id = match s.owner {
        SessionOwner::Run(id) => id,
        SessionOwner::Task(_) => {
            if !run::session_alive(runs, s.id, s.started_at) {
                session::finish(svc, &Stores::from_env(), s, None)?;
            }
            return Ok(());
        }
        SessionOwner::Schedule(id) => {
            if !alive(runs, &schedule_stem(id)) {
                session::finish(svc, &Stores::from_env(), s, None)?;
            }
            return Ok(());
        }
        SessionOwner::Plan(_) => return Ok(()),
    };
    let run = svc.run(id)?;
    let end = run.ended_at.filter(|end| *end >= s.started_at);
    if !alive(runs, &run_stem(id)) {
        // The process died and did not save its end. The end of a failed run is the time
        // when Kartaro saw it, not the end of the work.
        let end = end.filter(|_| run.state != RunState::Failed);
        session::finish(svc, &Stores::from_env(), s, end)?;
    } else if let Some(end) = end.filter(|end| *end > s.started_at) {
        // The card is done and the CLI stays open in its terminal.
        session::measure(svc, &Stores::from_env(), s, end)?;
    }
    Ok(())
}

/// Adds a line to the work log of a card when the line is not there.
fn log_once(svc: &mut Service, reference: &str, line: &str) -> Result<(), Error> {
    if !svc.task_detail(reference)?.logs.iter().any(|l| l.body == line) {
        svc.add_log(&Actor::Human, reference, line)?;
    }
    Ok(())
}

/// Deletes a merged branch. A branch with a worktree stays for now.
fn delete_old_branch(svc: &mut Service, old: &OldBranch) -> Result<(), Error> {
    let Some(repo) = svc.repo_path(&old.project)? else { return Ok(()) };
    if merge::open_in(&repo, &old.branch).is_some() {
        return Ok(());
    }
    if !merge::delete_branch(&repo, &old.branch, &old.commit) {
        // For example, the branch has a new commit.
        journal::warn("branch.delete", &old.project, format!("{} stays", old.branch));
    }
    svc.close_old_branch(old.merge_id)
}

/// The cards that the workflow can start, with all the reasons why they wait. The open conversation of
/// the author (P-61) is the last reason, because the GUI then closes its terminal.
pub fn queue(svc: &Service, key: &str, config: &Config) -> Result<Vec<Candidate>, Error> {
    let mut list = checked_candidates(svc, key, config)?;
    for c in list.iter_mut().filter(|c| c.blocked.is_none()) {
        let Some(s) = c.from.as_ref().filter(|s| s.running) else { continue };
        let mode = if c.headless { RunMode::Headless } else { RunMode::Kartaro };
        let choice = config.resolve(c.choice.clone(), mode);
        // The start shows the error of a command that is not valid.
        let resumes = session::with_choice(&config.command_for(&s.agent, mode), &choice)
            .is_ok_and(|command| session::can_resume(&s.agent, &command, mode));
        if resumes {
            c.blocked = Some(open_text(&s.agent));
        }
    }
    Ok(list)
}

/// The candidates with the usage limits of the agents (P-56) and the branch check of the worktrees.
fn checked_candidates(svc: &Service, key: &str, config: &Config) -> Result<Vec<Candidate>, Error> {
    let mut list = svc.run_candidates(key)?;
    for c in list.iter_mut().filter(|c| c.blocked.is_none()) {
        let mode = if c.headless { RunMode::Headless } else { RunMode::Kartaro };
        let agent = config.resolve(c.choice.clone(), mode).limit_key();
        c.blocked = svc.agent_limit(&agent)?.map(|until| limit_text(&agent, until));
    }
    let ready = |c: &Candidate| c.blocked.is_none() && c.concurrency == Concurrency::Worktree;
    if !list.iter().any(ready) {
        return Ok(list);
    }
    let Some(repo) = svc.repo_path(key)? else { return Ok(list) };
    let base = svc.workflow(key)?.base_branch;
    let error = worktree::base_error(&repo, &base);
    for c in list.iter_mut().filter(|c| ready(c)) {
        c.blocked = error.clone();
        if error.is_some() {
            continue;
        }
        for (key, number) in svc.finished_dependencies(c.task_id)? {
            let merge = svc.last_merge(&key, number)?;
            if let Some(branch) = worktree::unmerged(&repo, &key, number, merge.as_ref(), &base) {
                c.blocked = Some(format!("merge {branch} first"));
                break;
            }
        }
    }
    Ok(list)
}

pub fn runs_dir(home: &Path) -> PathBuf {
    home.join("runs")
}

/// The output of a headless run.
pub fn log_path(home: &Path, id: i64) -> PathBuf {
    runs_dir(home).join(format!("{}.log", run_stem(id)))
}

/// The output of an agent of a schedule.
pub fn schedule_log_path(home: &Path, id: i64) -> PathBuf {
    runs_dir(home).join(format!("{}.log", schedule_stem(id)))
}

/// The name of the files of a run, with no extension.
fn run_stem(id: i64) -> String {
    format!("run-{id}")
}

fn schedule_stem(id: i64) -> String {
    format!("schedule-{id}")
}

/// The bytes that `last_output` reads at the end of a log.
const TAIL_BYTES: u64 = 8 * 1024;

/// The last line with text in the output of a headless run, with no terminal codes.
pub fn last_output(home: &Path, id: i64) -> Option<String> {
    last_output_in(&log_path(home, id))
}

/// `last_output` for the log file `log`.
pub fn last_output_in(log: &Path) -> Option<String> {
    let mut file = File::open(log).ok()?;
    let size = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(size.saturating_sub(TAIL_BYTES))).ok()?;
    let mut bytes = Vec::new();
    file.take(TAIL_BYTES).read_to_end(&mut bytes).ok()?;
    last_line(&String::from_utf8_lossy(&bytes))
}

/// The last line with text, at most 200 characters. A carriage return starts the line again.
fn last_line(text: &str) -> Option<String> {
    let mut plain = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                // CSI: the parameters, then one final character.
                Some('[') => {
                    chars.by_ref().find(|c| ('@'..='~').contains(c));
                }
                // OSC: ends with BEL or ESC \.
                Some(']') => {
                    let mut last = ' ';
                    chars.by_ref().find(|&c| {
                        let end = c == '\u{7}' || (last == '\u{1b}' && c == '\\');
                        last = c;
                        end
                    });
                }
                _ => {}
            },
            '\r' => plain.push('\n'),
            c if c == '\n' || !c.is_control() => plain.push(c),
            _ => plain.push(' '),
        }
    }
    let line = plain.lines().rev().map(str::trim).find(|l| !l.is_empty())?;
    Some(line.chars().take(200).collect())
}

fn lock_file(runs: &Path, stem: &str) -> std::io::Result<File> {
    OpenOptions::new().create(true).truncate(false).write(true).open(runs.join(format!("{stem}.lock")))
}

/// `true` when the process of the run holds its lock, or when its headless agent still works. The
/// agent has its own process group, so it can continue when the process of the run is killed.
pub(crate) fn alive(runs: &Path, stem: &str) -> bool {
    let locked = File::open(runs.join(format!("{stem}.lock")))
        .is_ok_and(|file| matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock)));
    locked || agent_pid(&platform::script_path(runs, stem)).is_some()
}

/// The file with the process ID of a headless agent, while it works.
fn pid_file(script: &Path) -> PathBuf {
    script.with_extension("pid")
}

/// The process ID in the PID file, when this process still runs `script`.
fn agent_pid(script: &Path) -> Option<u32> {
    let pid = std::fs::read_to_string(pid_file(script)).ok()?.trim().parse().ok()?;
    run::process_runs(pid, script).then_some(pid)
}

/// Stops the headless agent of a run that the human stopped, when the process of the run was killed.
/// With its process, the agent stops there (`exec`). It waits for the end of the agent.
pub fn stop_orphan(home: &Path, id: i64) {
    stop_orphan_of(home, &run_stem(id));
}

/// `stop_orphan` for the agent of a schedule.
pub fn stop_schedule_orphan(home: &Path, id: i64) {
    stop_orphan_of(home, &schedule_stem(id));
}

fn stop_orphan_of(home: &Path, stem: &str) {
    let runs = runs_dir(home);
    // The lock is free only without the process of the run. This also stops a new start for a moment.
    let Ok(lock) = File::open(runs.join(format!("{stem}.lock"))) else { return };
    if lock.try_lock_shared().is_err() {
        return;
    }
    let file = platform::script_path(&runs, stem);
    if let Some(pid) = agent_pid(&file) {
        run::stop_group(pid, stop_grace(home));
        journal::remove_file(&pid_file(&file));
    }
}

/// The headless runs with no sign of work for `minutes` (P-57): the ID of the run and the time of the
/// last sign. A sign is a write in the log, in the conversation or on the card. A run whose card
/// waits for the human is not in the list. 0 minutes gives an empty list.
pub fn quiet_runs(svc: &Service, home: &Path, minutes: u32) -> Result<HashMap<i64, i64>, Error> {
    let mut quiet = HashMap::new();
    if minutes == 0 {
        return Ok(quiet);
    }
    let (stores, limit) = (Stores::from_env(), crate::now() - i64::from(minutes) * 60);
    for run in svc.active_runs()?.into_iter().filter(|r| r.headless && r.state == RunState::Running) {
        let Some(card) = svc.card_activity(run.task_id)? else { continue };
        let mut last = card.max(run.started_at).max(session::modified(&log_path(home, run.id)).unwrap_or(0));
        // The search of the conversation reads folders, so it is only for a run that looks quiet.
        if last < limit
            && let Some(s) = svc.last_session(SessionOwner::Run(run.id))?
        {
            last = last.max(session::last_write(svc, &stores, &s)?.unwrap_or(0));
        }
        if last < limit {
            quiet.insert(run.id, last);
        }
    }
    Ok(quiet)
}

/// The work time of an agent (P-57). The time while the card waits for the human does not count.
struct WorkTimer {
    limit: Duration,
    worked: Cell<Duration>,
    last: Cell<Instant>,
}

impl WorkTimer {
    /// A limit of 0 is no limit.
    fn new(limit: Duration) -> Self {
        Self { limit, worked: Cell::default(), last: Cell::new(Instant::now()) }
    }

    /// Adds the time from the last call. `true` when the agent worked for the whole limit.
    fn tick(&self, waits: impl Fn() -> bool) -> bool {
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

    fn over(&self) -> bool {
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

fn exec_run(svc: &mut Service, home: &Path, id: i64, limit: Duration) -> Result<(), Error> {
    let io = |e: std::io::Error| Error::Invalid(format!("cannot run the agent: {e}"));
    let runs = runs_dir(home);
    let lock = lock_file(&runs, &run_stem(id)).map_err(io)?;
    // A dispatcher can hold the shared lock for a moment (`alive`), so wait for it.
    lock.lock().map_err(io)?;
    if !svc.begin_run(id)? {
        return Err(Error::Invalid(format!("the run {id} does not wait for a start")));
    }
    let run = svc.run(id)?;
    let log = run.headless.then(|| log_path(home, id));
    // A new start of the run can come before this process sees the stop. The run of a headless agent
    // ends before its process only when the human or a move of the card stops it (P-51).
    let timer = WorkTimer::new(limit);
    let cancelled = || {
        timer.tick(|| matches!(svc.card_activity(run.task_id), Ok(None)))
            || svc
                .run(id)
                .is_ok_and(|r| !r.state.active() || r.state == RunState::Queued || r.started_at != run.started_at)
    };
    journal::info("agent.start", &run.reference, format!("{} ({}, run {id})", run.choice.text(), run.rule.as_str()));
    let before = log.as_deref().map_or(0, size);
    let result = run_script(
        &platform::script_path(&runs, &run_stem(id)),
        log.as_deref(),
        &run.choice,
        run.folder.as_deref(),
        cancelled,
        || stop_grace(home),
    );
    let output = log.as_deref().map(|log| failed_output(log, before, &result)).unwrap_or_default();
    let ended = end_text(&result);
    let reason = match result {
        Ok(_) if timer.over() => timer.reason(),
        Ok(status) => match status.code() {
            Some(code) => format!("the agent ended (exit {code}) and did not finish the card"),
            None => "the agent was stopped".into(),
        },
        Err(e) => format!("cannot run the agent: {e}"),
    };
    journal::info("agent.end", &run.reference, format!("run {id}: {ended}"));
    // Before the end of the run, so that "Continue" shows with the failure.
    if let Some(s) = svc.last_session(SessionOwner::Run(id))? {
        let end = svc.run(id)?.ended_at.filter(|end| *end >= s.started_at).unwrap_or_else(crate::now);
        let stores = Stores::from_env();
        session::finish(svc, &stores, &s, Some(end))?;
        // In a terminal, the CLI stays open and shows the limit to the human.
        if run.headless
            && !timer.over()
            && let Some(until) = quota::limit_until(&stores, &s.agent, &session_id(svc, s.owner)?, &output)
            && svc.wait_for_limit(id, run.started_at, until)?
        {
            return Ok(());
        }
    }
    svc.end_run_from(id, Some(run.started_at), &reason)
}

/// How the process of an agent ended, for the service log.
fn end_text(result: &std::io::Result<ExitStatus>) -> String {
    result.as_ref().map_or_else(|e| format!("cannot run: {e}"), ToString::to_string)
}

/// The ID of the last conversation. Some CLIs have it only after `session::finish`.
fn session_id(svc: &Service, owner: SessionOwner) -> Result<String, Error> {
    Ok(svc.last_session(owner)?.map(|s| s.session).unwrap_or_default())
}

fn size(file: &Path) -> u64 {
    std::fs::metadata(file).map_or(0, |m| m.len())
}

/// The bytes that `failed_output` reads at the end of a log. An error can have a long stack trace.
const ERROR_BYTES: u64 = 64 * 1024;

/// The end of the text that a failed agent wrote after the first `before` bytes of its log. An older
/// start of the run can have an old error. Empty when the agent ended well: its answer can also have such a text.
fn failed_output(log: &Path, before: u64, result: &std::io::Result<ExitStatus>) -> String {
    if !matches!(result, Ok(status) if !status.success()) {
        return String::new();
    }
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
    config::load(home).or_log("config.load").unwrap_or_default().stop_grace()
}

/// Asks the process group of an agent to end, and kills it after `grace` (P-50). The shell of the
/// script can end before the agent, so this waits for the group.
fn stop(mut child: Child, grace: Duration) -> std::io::Result<ExitStatus> {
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
    let cancelled = || timer.tick(|| false) || svc.schedule_run(id).is_ok_and(|r| r.state == ScheduleState::Cancelled);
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
    let mut error = match result {
        Ok(_) if timer.over() => Some(timer.reason()),
        Ok(status) if status.success() => None,
        Ok(status) => Some(match status.code() {
            Some(code) => format!("the agent ended (exit {code})"),
            None => "the agent was stopped".into(),
        }),
        Err(e) => Some(format!("cannot run the agent: {e}")),
    };
    if let Some(s) = svc.last_session(SessionOwner::Schedule(id))? {
        let stores = Stores::from_env();
        session::finish(svc, &stores, &s, Some(crate::now()))?;
        // The run does not start again (rule 23), but the other agents of this CLI wait.
        if error.is_some()
            && !timer.over()
            && let Some(until) = quota::limit_until(&stores, &s.agent, &session_id(svc, s.owner)?, &output)
        {
            let key = run.choice.limit_key();
            svc.set_agent_limit(&key, until)?;
            error = Some(limit_text(&key, until));
        }
    }
    svc.end_schedule_run(id, error.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_limit_stops_an_agent_and_frees_the_slot() {
        let dir = std::env::temp_dir().join(format!("kartaro-limit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(runs_dir(&dir)).unwrap();
        let mut svc = Service::open(&dir.join("kartaro.db")).unwrap();
        svc.create_project("api", "API").unwrap();
        svc.link_repo("api", "path:/nowhere", Some(&dir)).unwrap();
        let work = crate::Rule { enabled: true, headless: true, ..Default::default() };
        svc.set_workflow(&Actor::Human, "api", crate::Workflow { work, ..Default::default() }).unwrap();
        svc.create_task(&Actor::Human, "api", crate::NewTask { title: "a".into(), ..Default::default() }).unwrap();
        let config = Config::default();
        let c = svc.run_candidates("api").unwrap().remove(0);
        let run = svc.claim_run(&c, &config).unwrap().unwrap();
        std::fs::write(platform::script_path(&runs_dir(&dir), &run_stem(run.id)), "sleep 60\n").unwrap();
        let start = Instant::now();
        exec_run(&mut svc, &dir, run.id, Duration::from_millis(600)).unwrap();
        assert!(start.elapsed() < Duration::from_secs(30));
        let run = svc.run(run.id).unwrap();
        assert_eq!((run.state, run.reason.as_str()), (RunState::Failed, "stopped after 0 min (time limit)"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_run_waits_for_the_usage_limit_of_its_agent() {
        let dir = std::env::temp_dir().join(format!("kartaro-usage-limit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("kartaro.db");
        let mut svc = Service::open(&file).unwrap();
        svc.create_project("api", "API").unwrap();
        svc.link_repo("api", "path:/nowhere", Some(&dir)).unwrap();
        let work = crate::Rule { enabled: true, headless: true, ..Default::default() };
        let wf = crate::Workflow { work, ..Default::default() };
        svc.set_workflow(&Actor::Human, "api", wf.clone()).unwrap();
        for title in ["a", "b", "c"] {
            svc.create_task(&Actor::Human, "api", crate::NewTask { title: title.into(), ..Default::default() })
                .unwrap();
        }
        let other = crate::TaskUpdate { agent: Some(Some(AgentChoice::of("pi"))), ..Default::default() };
        svc.update_task(&Actor::Human, "api#3", other).unwrap();
        let config = Config::default();
        let reasons = |svc: &Service| -> Vec<String> {
            queue(svc, "api", &config).unwrap().into_iter().map(|c| c.blocked.unwrap_or_default()).collect()
        };
        let start = |svc: &mut Service| {
            let c = queue(svc, "api", &config).unwrap().into_iter().find(|c| c.blocked.is_none()).unwrap();
            let run = svc.claim_run(&c, &config).unwrap().unwrap();
            assert!(svc.begin_run(run.id).unwrap());
            run
        };
        let run = start(&mut svc);
        let until = crate::now() + 3600;
        assert!(!svc.wait_for_limit(run.id, run.started_at - 1, until).unwrap(), "an old process");
        assert!(svc.wait_for_limit(run.id, run.started_at, until).unwrap());
        let waiting = svc.run(run.id).unwrap();
        assert_eq!((waiting.state, waiting.resume_at), (RunState::Queued, Some(until)));
        assert!(waiting.reason.starts_with("claude: usage limit until "), "{}", waiting.reason);
        // The shared folder can have changes, so the slot is not free.
        assert_eq!(reasons(&svc), [waiting.reason.as_str(), "waits for a free slot", "waits for a free slot"]);
        // With more slots, the cards of the same agent wait too. The other agent starts.
        let parallel = crate::Workflow { concurrency: Concurrency::Parallel, ..wf.clone() };
        svc.set_workflow(&Actor::Human, "api", parallel).unwrap();
        assert_eq!(reasons(&svc), [waiting.reason.as_str(), waiting.reason.as_str(), ""]);

        // After the reset, the same run starts, also with one slot.
        svc.set_workflow(&Actor::Human, "api", wf).unwrap();
        let past = |sql: &str| rusqlite::Connection::open(&file).unwrap().execute(sql, []).unwrap();
        past("UPDATE runs SET resume_at = 1");
        past("UPDATE agent_limits SET until = 1");
        let again = start(&mut svc);
        assert_eq!((again.id, again.resume_at), (run.id, None));

        // The human starts it now, before the reset. An agent cannot.
        assert!(svc.wait_for_limit(run.id, again.started_at, until).unwrap());
        assert!(svc.retry_run(&Actor::Agent("claude".into()), run.id, false).is_err());
        svc.retry_run(&Actor::Human, run.id, false).unwrap();
        assert_eq!(start(&mut svc).id, run.id);

        // A run in a worktree has its own folder, so its slot is free.
        svc.set_run_folder(run.id, &dir, Some("kartaro/api-1")).unwrap();
        let started = svc.run(run.id).unwrap().started_at;
        assert!(svc.wait_for_limit(run.id, started, until).unwrap());
        assert_eq!(reasons(&svc)[2], "");
        // A card that is done has no run to wait.
        svc.update_task(
            &Actor::Human,
            "api#1",
            crate::TaskUpdate { status: Some(crate::Status::Done), ..Default::default() },
        )
        .unwrap();
        svc.settle_runs(|_| false).unwrap();
        assert!(!svc.wait_for_limit(run.id, started, until).unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_output_of_a_failed_agent_gives_its_limit() {
        let dir = std::env::temp_dir().join(format!("kartaro-output-limit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(runs_dir(&dir)).unwrap();
        let mut svc = Service::open(&dir.join("kartaro.db")).unwrap();
        svc.create_project("api", "API").unwrap();
        svc.link_repo("api", "path:/nowhere", Some(&dir)).unwrap();
        let agent = |model: &str| AgentChoice { model: model.into(), ..AgentChoice::of("agy") };
        let work = crate::Rule { enabled: true, headless: true, choice: agent("m1"), ..Default::default() };
        let wf = crate::Workflow { work, concurrency: Concurrency::Parallel, ..Default::default() };
        svc.set_workflow(&Actor::Human, "api", wf).unwrap();
        for model in ["m1", "m1", "m2"] {
            let task =
                svc.create_task(&Actor::Human, "api", crate::NewTask { title: "a".into(), ..Default::default() });
            let other = crate::TaskUpdate { agent: Some(Some(agent(model))), ..Default::default() };
            svc.update_task(&Actor::Human, &task.unwrap().reference, other).unwrap();
        }
        let config = Config::default();
        let c = queue(&svc, "api", &config).unwrap().remove(0);
        let run = svc.claim_run(&c, &config).unwrap().unwrap();
        session::prepare(&mut svc, SessionOwner::Run(run.id), "agy", "agy -p {prompt}", RunMode::Headless, &dir, false)
            .unwrap();
        // The text of an older start does not count.
        std::fs::write(log_path(&dir, run.id), "quota reached. Resets in 90h.\n").unwrap();
        let text = "echo 'AGY_ERROR: {\"short_error\":\"Individual quota reached. Resets in 1h0m5s.\"}' >&2; exit 3\n";
        std::fs::write(platform::script_path(&runs_dir(&dir), &run_stem(run.id)), text).unwrap();
        exec_run(&mut svc, &dir, run.id, Duration::ZERO).unwrap();
        let run = svc.run(run.id).unwrap();
        assert_eq!(run.state, RunState::Queued);
        assert!(run.reason.starts_with("agy m1: usage limit until "), "{}", run.reason);
        assert!(run.resume_at.is_some_and(|at| at < crate::now() + 3700));
        // The other model has its own limit.
        let blocked: Vec<bool> = queue(&svc, "api", &config).unwrap().iter().map(|c| c.blocked.is_some()).collect();
        assert_eq!(blocked, [true, true, false]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_run_with_no_sign_of_work_is_quiet() {
        let dir = std::env::temp_dir().join(format!("kartaro-quiet-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(runs_dir(&dir)).unwrap();
        let file = dir.join("kartaro.db");
        let mut svc = Service::open(&file).unwrap();
        svc.create_project("api", "API").unwrap();
        svc.link_repo("api", "path:/nowhere", Some(&dir)).unwrap();
        let work = crate::Rule { enabled: true, headless: true, ..Default::default() };
        svc.set_workflow(&Actor::Human, "api", crate::Workflow { work, ..Default::default() }).unwrap();
        svc.create_task(&Actor::Human, "api", crate::NewTask { title: "a".into(), ..Default::default() }).unwrap();
        let c = svc.run_candidates("api").unwrap().remove(0);
        let run = svc.claim_run(&c, &Config::default()).unwrap().unwrap();
        svc.begin_run(run.id).unwrap();
        let quiet = |svc: &Service, minutes| quiet_runs(svc, &dir, minutes).unwrap().contains_key(&run.id);
        assert!(!quiet(&svc, 15));
        let sql = |text: &str| rusqlite::Connection::open(&file).unwrap().execute_batch(text).unwrap();
        sql("UPDATE runs SET started_at = 1; UPDATE tasks SET updated_at = 1; UPDATE events SET created_at = 1;");
        assert!(quiet(&svc, 15) && !quiet(&svc, 0));
        std::fs::write(log_path(&dir, run.id), "x").unwrap();
        assert!(!quiet(&svc, 15));
        std::fs::remove_file(log_path(&dir, run.id)).unwrap();
        sql("UPDATE tasks SET status = 'awaiting_human'");
        assert!(!quiet(&svc, 15));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_timer_does_not_count_the_wait_for_the_human() {
        let timer = WorkTimer::new(Duration::from_millis(40));
        std::thread::sleep(Duration::from_millis(60));
        assert!(!timer.tick(|| true));
        std::thread::sleep(Duration::from_millis(60));
        assert!(timer.tick(|| false) && timer.over());
        let none = WorkTimer::new(Duration::ZERO);
        assert!(!none.tick(|| false) && !none.over());
    }

    #[test]
    fn last_line_drops_the_terminal_codes() {
        assert_eq!(last_line("one\n\u{1b}[32mRunning tests\u{1b}[0m\n\n").as_deref(), Some("Running tests"));
        assert_eq!(last_line("10%\r55%\r").as_deref(), Some("55%"));
        assert_eq!(last_line("\u{1b}]0;title\u{7}a\u{1b}]8;;x\u{1b}\\b\tc").as_deref(), Some("ab c"));
        assert_eq!(last_line(" \n\u{1b}[0m"), None);
        assert_eq!(last_line(&"é".repeat(500)), Some("é".repeat(200)));
    }

    #[test]
    fn an_agent_without_its_run_process_is_alive() {
        let dir = std::env::temp_dir().join(format!("kartaro-orphan-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = platform::script_path(&dir, "run-1");
        std::fs::write(&file, "sleep 30\ntrue\n").unwrap();
        assert!(!alive(&dir, "run-1"));
        let mut child = platform::spawn_tree(Command::new(platform::posix_program("sh")).arg(&file)).unwrap();
        std::fs::write(pid_file(&file), child.id().to_string()).unwrap();
        // `ps` shows the command of the parent until the shell starts.
        let end = Instant::now() + Duration::from_secs(5);
        while !alive(&dir, "run-1") && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(alive(&dir, "run-1"));
        // The same ID with a different command is not the agent.
        std::fs::write(pid_file(&platform::script_path(&dir, "run-2")), child.id().to_string()).unwrap();
        assert!(!alive(&dir, "run-2"));
        platform::kill_tree(child.id());
        child.wait().unwrap();
        assert!(!alive(&dir, "run-1"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn last_output_reads_the_end_of_the_log() {
        let dir = std::env::temp_dir().join(format!("kartaro-last-output-{}", std::process::id()));
        std::fs::create_dir_all(runs_dir(&dir)).unwrap();
        assert_eq!(last_output(&dir, 1), None);
        std::fs::write(log_path(&dir, 1), "").unwrap();
        assert_eq!(last_output(&dir, 1), None);
        std::fs::write(log_path(&dir, 1), "é".repeat(9000) + "\nend\n").unwrap();
        assert_eq!(last_output(&dir, 1).as_deref(), Some("end"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
