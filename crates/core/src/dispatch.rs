//! Starts the agents of the workflow (P-32). The board and `kartaro work` call `tick`. The
//! process of each run is `kartaro run-exec <id>` (`exec`): it holds a lock while the agent runs.

use std::fs::{File, OpenOptions, TryLockError};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use crate::config::{self, Config};
use crate::run::{self, RunRequest};
use crate::{Actor, Candidate, Concurrency, Error, Run, RunState, Service, merge, worktree};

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
}

/// A run that the caller opens in a terminal: the run and the program with its arguments.
pub type TerminalStart = (Run, (String, Vec<String>));

impl Dispatcher {
    pub fn new(home: PathBuf, exe: PathBuf, terminals: bool, project: Option<String>) -> Self {
        Self { home, exe, terminals, project, kept: Vec::new() }
    }

    /// One step: updates the runs, removes the worktrees of finished cards and starts the cards
    /// that are ready. Returns the runs that started. The caller opens a terminal for each run
    /// that is not headless.
    pub fn tick(&mut self, svc: &mut Service, config: &Config) -> Result<Vec<TerminalStart>, Error> {
        let runs = runs_dir(&self.home);
        svc.settle_runs(|id| alive(&runs, id))?;
        self.clean_worktrees(svc)?;
        let mut started = Vec::new();
        for project in svc.list_projects()? {
            if self.project.as_ref().is_some_and(|key| *key != project.key) {
                continue;
            }
            // Each start changes the slots, so the list is read again after it.
            while let Some(candidate) = self.next(svc, &project.key)? {
                let Some(run) = svc.claim_run(&candidate)? else { break };
                match self.start(svc, config, &run, &candidate) {
                    Ok(program) => started.push((svc.run(run.id)?, program)),
                    Err(e) => svc.end_run(run.id, &e.to_string())?,
                }
            }
        }
        Ok(started)
    }

    fn next(&self, svc: &Service, key: &str) -> Result<Option<Candidate>, Error> {
        Ok(queue(svc, key)?.into_iter().find(|c| c.blocked.is_none() && (c.headless || self.terminals)))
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
        let mut prompt = config::fill_prompt(&run.prompt, &run.reference);
        if candidate.resume.is_some() {
            prompt += " You worked on this task before: continue from its current state and read the latest comments.";
        }
        let request = RunRequest {
            reference: &run.reference,
            bin: &run.agent,
            mode: run.mode(),
            template: &config.command_for(&run.agent, run.mode()),
            prompt: &prompt,
            repo: &folder,
            runs: &runs,
            exe: &self.exe,
            terminal: config.gui.terminal_app,
        };
        std::fs::write(script(&runs, run.id), run::script_text(&request, None)).map_err(io)?;
        let program = (self.exe.to_string_lossy().to_string(), vec!["run-exec".to_string(), run.id.to_string()]);
        if run.headless {
            let mut child = Command::new(&program.0)
                .args(&program.1)
                .env("KARTARO_HOME", &self.home)
                .process_group(0)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(io)?;
            // Collect the exit status, so the process does not stay as a zombie.
            std::thread::spawn(move || child.wait());
        }
        Ok(program)
    }

    /// Removes the worktrees and the merged branches of the finished cards. A worktree with changes stays, and the work
    /// log of the card says so.
    fn clean_worktrees(&mut self, svc: &mut Service) -> Result<(), Error> {
        let list = svc.finished_worktrees()?;
        let runs = runs_dir(&self.home);
        // The CLI of a finished card can still be open in its terminal.
        let busy: Vec<_> =
            list.iter().filter(|(id, _, f)| f.is_dir() && alive(&runs, *id)).map(|x| x.2.clone()).collect();
        for (_, reference, folder) in list {
            if !folder.is_dir() || busy.contains(&folder) || self.kept.contains(&folder) {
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
    runs_dir(home).join(format!("run-{id}.log"))
}

fn script(runs: &Path, id: i64) -> PathBuf {
    runs.join(format!("run-{id}.sh"))
}

fn lock_file(runs: &Path, id: i64) -> std::io::Result<File> {
    OpenOptions::new().create(true).truncate(false).write(true).open(runs.join(format!("run-{id}.lock")))
}

/// `true` when the process of the run holds its lock.
fn alive(runs: &Path, id: i64) -> bool {
    let Ok(file) = File::open(runs.join(format!("run-{id}.lock"))) else { return false };
    matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock))
}

/// The process of a run (`kartaro run-exec <id>`): runs the script, waits for its end and saves
/// the result. A headless agent stops when the run is cancelled.
pub fn exec(svc: &mut Service, home: &Path, id: i64) -> Result<(), Error> {
    let io = |e: std::io::Error| Error::Invalid(format!("cannot run the agent: {e}"));
    let runs = runs_dir(home);
    let lock = lock_file(&runs, id).map_err(io)?;
    // A dispatcher can hold the shared lock for a moment (`alive`), so wait for it.
    lock.lock().map_err(io)?;
    if !svc.begin_run(id)? {
        return Err(Error::Invalid(format!("the run {id} does not wait for a start")));
    }
    let run = svc.run(id)?;
    let mut command = Command::new("/bin/sh");
    command.arg(script(&runs, id));
    if run.headless {
        let log = OpenOptions::new().create(true).append(true).open(log_path(home, id)).map_err(io)?;
        let errors = log.try_clone().map_err(io)?;
        // The agent has its own process group, so a cancel stops its children too.
        command.stdin(Stdio::null()).stdout(log).stderr(errors).process_group(0);
    }
    let result = command.spawn().and_then(|mut child| {
        if !run.headless {
            return child.wait();
        }
        let mut stopped = false;
        loop {
            if let Some(status) = child.try_wait()? {
                return Ok(status);
            }
            if !stopped && svc.run(id).is_ok_and(|r| r.state == RunState::Cancelled) {
                let _ = Command::new("kill").args(["-TERM", "--", &format!("-{}", child.id())]).status();
                stopped = true;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    });
    let reason = match result {
        Ok(status) => match status.code() {
            Some(code) => format!("the agent ended (exit {code}) and did not finish the card"),
            None => "the agent was stopped".into(),
        },
        Err(e) => format!("cannot run the agent: {e}"),
    };
    svc.end_run(id, &reason)
}
