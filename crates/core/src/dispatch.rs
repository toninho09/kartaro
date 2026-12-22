//! Starts the agents of the workflow (P-32). The board and `kartaro work` call `tick`. The
//! process of each run is `kartaro run-exec <id>` (`exec`): it holds a lock while the agent runs.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use crate::check::{group_alive, signal_group};
use crate::config::{self, Config, RunMode};
use crate::prompts::PromptKind;
use crate::run::{self, RunRequest};
use crate::session::{self, SessionOwner, Stores};
use crate::{
    Actor, AgentChoice, Candidate, Concurrency, Error, Run, RunState, ScheduleRun, ScheduleState, Service, merge,
    merge_check, models, schedule, worktree,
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

/// A run that the caller opens in a terminal: the run and the program with its arguments.
pub type TerminalStart = (Run, (String, Vec<String>));

impl Dispatcher {
    pub fn new(home: PathBuf, exe: PathBuf, terminals: bool, project: Option<String>) -> Self {
        Self { home, exe, terminals, project, kept: Vec::new(), stashes: None }
    }

    /// One step: updates the runs, removes the worktrees of finished cards and starts the cards
    /// that are ready. Returns the runs that started. The caller opens a terminal for each run
    /// that is not headless.
    pub fn tick(&mut self, svc: &mut Service, config: &Config) -> Result<Vec<TerminalStart>, Error> {
        let runs = runs_dir(&self.home);
        svc.settle_runs(|id| alive(&runs, &run_stem(id)))?;
        svc.settle_schedule_runs(|id| alive(&runs, &schedule_stem(id)))?;
        for s in svc.unfinished_sessions()? {
            let id = match s.owner {
                SessionOwner::Run(id) => id,
                SessionOwner::Task(_) => {
                    if !run::session_alive(&runs, s.id, s.started_at) {
                        session::finish(svc, &Stores::from_env(), &s, None)?;
                    }
                    continue;
                }
                SessionOwner::Schedule(id) => {
                    if !alive(&runs, &schedule_stem(id)) {
                        session::finish(svc, &Stores::from_env(), &s, None)?;
                    }
                    continue;
                }
                SessionOwner::Plan(_) => continue,
            };
            let run = svc.run(id)?;
            let end = run.ended_at.filter(|end| *end >= s.started_at);
            if !alive(&runs, &run_stem(id)) {
                // The process died and did not save its end. The end of a failed run is the time
                // when Kartaro saw it, not the end of the work.
                let end = end.filter(|_| run.state != RunState::Failed);
                session::finish(svc, &Stores::from_env(), &s, end)?;
            } else if let Some(end) = end.filter(|end| *end > s.started_at) {
                // The card is done and the CLI stays open in its terminal.
                session::measure(svc, &Stores::from_env(), &s, end)?;
            }
        }
        merge_check::recover(&self.home);
        self.drop_stashes(svc, config)?;
        self.clean_worktrees(svc)?;
        svc.fire_due(crate::now(), &schedule::local_zone(), self.project.as_deref())?;
        let mut started = Vec::new();
        for project in svc.list_projects()? {
            if self.project.as_ref().is_some_and(|key| *key != project.key) {
                continue;
            }
            while let Some(run) = svc.claim_schedule_run(&project.key, config)? {
                if let Err(e) = self.start_schedule(svc, config, &run) {
                    svc.end_schedule_run(run.id, Some(&e.to_string()))?;
                }
            }
            // Each start changes the slots, so the list is read again after it.
            while let Some(candidate) = self.next(svc, &project.key)? {
                let Some(run) = svc.claim_run(&candidate, config)? else { break };
                match self.start(svc, config, &run, &candidate) {
                    Ok(program) => started.push((svc.run(run.id)?, program)),
                    Err(e) => svc.end_run(run.id, &e.to_string())?,
                }
            }
        }
        Ok(started)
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

    fn next(&self, svc: &Service, key: &str) -> Result<Option<Candidate>, Error> {
        // The check of a merge uses the worktree of the card (P-42).
        let ready = |c: &Candidate| c.blocked.is_none() && (c.headless || self.terminals);
        Ok(queue(svc, key)?.into_iter().find(|c| ready(c) && !merge_check::working(&self.home, &c.reference)))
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
        std::fs::create_dir_all(&runs).map_err(io)?;
        let owner = SessionOwner::Run(run.id);
        // The answer of the human or "Continue": the agent keeps its conversation when it has one.
        let resume = candidate.resume.is_some() && run.can_continue;
        let agent = &run.choice.agent;
        let template = session::with_choice(&config.command_for(agent, run.mode()), &run.choice)?;
        let template = session::prepare(svc, owner, agent, &template, run.mode(), &folder, resume)?;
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
        std::fs::write(script(&runs, &run_stem(run.id)), run::script_text(&request, None)).map_err(io)?;
        let program = (self.exe.to_string_lossy().to_string(), vec!["run-exec".to_string(), run.id.to_string()]);
        if run.headless {
            self.spawn(&program.1).map_err(io)?;
        }
        Ok(program)
    }

    /// Starts `kartaro` with no terminal.
    fn spawn(&self, args: &[String]) -> std::io::Result<()> {
        let mut child = Command::new(&self.exe)
            .args(args)
            .env("KARTARO_HOME", &self.home)
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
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
        std::fs::write(script(&runs, &schedule_stem(run.id)), run::script_text(&request, None)).map_err(io)?;
        self.spawn(&["schedule-exec".to_string(), run.id.to_string()]).map_err(io)
    }

    /// Removes the worktrees and the merged branches of the finished cards. A worktree with changes stays, and the work
    /// log of the card says so.
    fn clean_worktrees(&mut self, svc: &mut Service) -> Result<(), Error> {
        let list = svc.finished_worktrees()?;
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
                let logs = svc.task_detail(&reference)?.logs;
                if !logs.iter().any(|l| l.body == line) {
                    svc.add_log(&Actor::Human, &reference, &line)?;
                }
                self.kept.push(folder);
            }
        }
        for old in svc.old_branches()? {
            let Some(repo) = svc.repo_path(&old.project)? else { continue };
            // The worktree stays for now, thus the branch stays too.
            if merge::open_in(&repo, &old.branch).is_some() {
                continue;
            }
            merge::delete_branch(&repo, &old.branch, &old.commit);
            svc.close_old_branch(old.merge_id)?;
        }
        Ok(())
    }
}

/// The cards that the workflow can start, with the branch check of the worktrees.
pub fn queue(svc: &Service, key: &str) -> Result<Vec<Candidate>, Error> {
    let mut list = svc.run_candidates(key)?;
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

fn script(runs: &Path, stem: &str) -> PathBuf {
    runs.join(format!("{stem}.sh"))
}

fn lock_file(runs: &Path, stem: &str) -> std::io::Result<File> {
    OpenOptions::new().create(true).truncate(false).write(true).open(runs.join(format!("{stem}.lock")))
}

/// `true` when the process of the run holds its lock, or when its headless agent still works. The
/// agent has its own process group, so it can continue when the process of the run is killed.
pub(crate) fn alive(runs: &Path, stem: &str) -> bool {
    let locked = File::open(runs.join(format!("{stem}.lock")))
        .is_ok_and(|file| matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock)));
    locked || agent_pid(&script(runs, stem)).is_some()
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
    let file = script(&runs, stem);
    if let Some(pid) = agent_pid(&file) {
        run::stop_group(pid, stop_grace(home));
        let _ = std::fs::remove_file(pid_file(&file));
    }
}

/// The process of a run (`kartaro run-exec <id>`): runs the script, waits for its end and saves
/// the result. A headless agent stops when the run is cancelled.
pub fn exec(svc: &mut Service, home: &Path, id: i64) -> Result<(), Error> {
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
    let cancelled = || {
        svc.run(id).is_ok_and(|r| !r.state.active() || r.state == RunState::Queued || r.started_at != run.started_at)
    };
    let result = run_script(
        &script(&runs, &run_stem(id)),
        log.as_deref(),
        &run.choice,
        run.folder.as_deref(),
        cancelled,
        || stop_grace(home),
    );
    let reason = match result {
        Ok(status) => match status.code() {
            Some(code) => format!("the agent ended (exit {code}) and did not finish the card"),
            None => "the agent was stopped".into(),
        },
        Err(e) => format!("cannot run the agent: {e}"),
    };
    // Before the end of the run, so that "Continue" shows with the failure.
    if let Some(s) = svc.last_session(SessionOwner::Run(id))? {
        let end = svc.run(id)?.ended_at.filter(|end| *end >= s.started_at).unwrap_or_else(crate::now);
        session::finish(svc, &Stores::from_env(), &s, Some(end))?;
    }
    svc.end_run_from(id, Some(run.started_at), &reason)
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
    let mut command = Command::new("/bin/sh");
    command.arg(script);
    if let Some(log) = log {
        let log = OpenOptions::new().create(true).append(true).open(log)?;
        let errors = log.try_clone()?;
        // The agent has its own process group, so a cancel stops its children too.
        command.stdin(Stdio::null()).stdout(log).stderr(errors).process_group(0);
    }
    models::check_profile(choice, Path::new(folder.unwrap_or_default())).map_err(std::io::Error::other)?;
    let mut child = command.spawn()?;
    if log.is_none() {
        return child.wait();
    }
    // Without the file, only the lock tells that the agent works.
    let _ = std::fs::write(pid_file(script), child.id().to_string());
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
    let _ = std::fs::remove_file(pid_file(script));
    result
}

/// The time that a cancelled agent has to end. The read is at the cancel, so a new value works at once.
pub fn stop_grace(home: &Path) -> Duration {
    config::load(home).unwrap_or_default().stop_grace()
}

/// Asks the process group of an agent to end, and kills it after `grace` (P-50). The shell of the
/// script can end before the agent, so this waits for the group.
fn stop(mut child: Child, grace: Duration) -> std::io::Result<ExitStatus> {
    let (group, end) = (child.id(), Instant::now() + grace);
    signal_group(group, "TERM");
    loop {
        // Collects the exit status. A process that ended stays in the group until then.
        child.try_wait()?;
        if !group_alive(group) {
            break;
        }
        if Instant::now() >= end {
            signal_group(group, "KILL");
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
    let cancelled = || svc.schedule_run(id).is_ok_and(|r| r.state == ScheduleState::Cancelled);
    let result = run_script(&script(&runs, &stem), Some(&log), &run.choice, run.folder.as_deref(), cancelled, || {
        stop_grace(home)
    });
    let error = match result {
        Ok(status) if status.success() => None,
        Ok(status) => Some(match status.code() {
            Some(code) => format!("the agent ended (exit {code})"),
            None => "the agent was stopped".into(),
        }),
        Err(e) => Some(format!("cannot run the agent: {e}")),
    };
    if let Some(s) = svc.last_session(SessionOwner::Schedule(id))? {
        session::finish(svc, &Stores::from_env(), &s, Some(crate::now()))?;
    }
    svc.end_schedule_run(id, error.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let file = script(&dir, "run-1");
        std::fs::write(&file, "sleep 30\ntrue\n").unwrap();
        assert!(!alive(&dir, "run-1"));
        let mut child = Command::new("/bin/sh").arg(&file).process_group(0).spawn().unwrap();
        std::fs::write(pid_file(&file), child.id().to_string()).unwrap();
        // `ps` shows the command of the parent until the shell starts.
        let end = Instant::now() + Duration::from_secs(5);
        while !alive(&dir, "run-1") && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(alive(&dir, "run-1"));
        // The same ID with a different command is not the agent.
        std::fs::write(pid_file(&script(&dir, "run-2")), child.id().to_string()).unwrap();
        assert!(!alive(&dir, "run-2"));
        signal_group(child.id(), "KILL");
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
