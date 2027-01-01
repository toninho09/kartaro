//! Starts the agents of the workflow. The board and `kartaro work` call `tick`. The
//! process of each run is `kartaro run-exec <id>` (`exec`): it holds a lock while the agent runs.
//! Doc: docs/business-rules.md

use std::cell::Cell;
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use crate::check::CheckOutcome;
use crate::config::{self, Config, RunMode};
use crate::journal::{self, OrLog};
use crate::prompts::PromptKind;
use crate::run::{self, RunRequest, ToolProfile};
use crate::service::check_message;
use crate::session::{self, SessionOwner, Stores};
use crate::workflow::open_text;
use crate::{
    Actor, AgentChoice, AgentSession, Candidate, Concurrency, Error, OldBranch, Run, RunState, ScheduleRun,
    ScheduleState, Service, Status, merge, merge_check, models, platform, quota, schedule, worktree,
};

mod acp;
mod alerts;
mod checks;
mod coordinator;
mod draft_review;
mod exec;
mod logs;
mod merges;
mod process;
mod requests;

pub(crate) use acp::chat_choice;
pub use acp::{continue_chat, exec_talk, exec_talk_with, start_chat, start_talk};
pub use alerts::exec_alerts;
pub use checks::exec_checks;
use checks::{check_stem, hold_board, next_check};
pub use exec::{exec, exec_schedule, exec_session_setup, stop_grace};
pub use logs::{last_output, last_output_in, log_path, runs_dir, schedule_log_path};
use logs::{run_stem, schedule_stem};
pub use merges::exec_merges;
pub(crate) use merges::merge_stem;
use merges::{approve_cards, next_merge, next_plan_merge};
use process::pid_file;
pub(crate) use process::{alive, lock_file};
pub use process::{quiet_runs, stop_orphan, stop_schedule_orphan};
use requests::request_stem;
pub use requests::{exec_requests, look_at_request, update_from_server};

/// The time between two looks at the old entries of `git stash`.
const STASH_INTERVAL: Duration = Duration::from_secs(3600);

/// The longest time between two steps while an agent works or a card waits for one.
const BUSY_PAUSE: Duration = Duration::from_secs(5);
/// The time that the process of a conversation has to take its lock.
const TALK_START_SECS: i64 = 30;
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
    /// The conflict files of the review checks, by the commits of the card and the target.
    review_checks: HashMap<(String, String), Vec<String>>,
    /// The lock that tells `check-exec` that this board is open. The first step takes it.
    board: Option<crate::lock::LockFile>,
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
        Self {
            home,
            exe,
            terminals,
            project,
            kept: Vec::new(),
            stashes: None,
            review_checks: HashMap::new(),
            board: None,
        }
    }

    /// One step: updates the runs, removes the worktrees of finished cards and starts the cards
    /// that are ready. The caller opens a terminal for each run that is not headless. An error stops
    /// only its own part: the other projects continue (A-30).
    pub fn tick(&mut self, svc: &mut Service, config: &Config) -> Tick {
        let mut tick = Tick::default();
        let runs = runs_dir(&self.home);
        if self.board.is_none() {
            let held = hold_board(&runs).map_err(|e| Error::Invalid(format!("cannot lock the board: {e}")));
            self.board = tick.check("board", "", held);
        }
        tick.check("runs", "", svc.settle_runs(|id| alive(&runs, &run_stem(id))));
        tick.check("schedules", "", svc.settle_schedule_runs(|id| alive(&runs, &schedule_stem(id))));
        for s in tick.check("conversations", "", svc.unfinished_sessions()).unwrap_or_default() {
            tick.check("conversation", &s.id.to_string(), settle_session(svc, &self.home, &s));
        }
        tick.check("retries", "", svc.retry_stopped_runs());
        merge_check::recover(&self.home);
        tick.check("stashes", "", self.drop_stashes(svc, config));
        self.clean_worktrees(svc, &mut tick);
        tick.check("schedules", "", svc.fire_due(crate::now(), &schedule::local_zone(), self.project.as_deref()));
        for project in tick.check("projects", "", svc.list_projects()).unwrap_or_default() {
            if self.project.as_ref().is_some_and(|key| *key != project.key) {
                continue;
            }
            // `start_project` gives the error of a workflow that is not valid.
            if svc.workflow(&project.key).is_ok_and(|wf| wf.auto_approve) {
                tick.check("approvals", &project.key, approve_cards(svc, &project.key));
            }
            tick.check("merge queue", &project.key, self.start_merges(svc, &project.key));
            tick.check("checks", &project.key, self.start_checks(svc, &project.key));
            tick.check("pull requests", &project.key, self.start_requests(svc, &project.key));
            tick.check("plan changes", &project.key, self.start_plan_changes(svc, config, &project.key));
            tick.check("plan reviews", &project.key, self.start_draft_reviews(svc, config, &project.key));
            tick.check("coordinator", &project.key, self.run_coordinator(svc, config, &project.key));
            let result = self.start_project(svc, config, &project.key, &mut tick.started);
            tick.check("project", &project.key, result);
        }
        // After the other parts, so that their events go out in this step.
        tick.check("alerts", "", self.start_alerts(svc));
        tick
    }

    /// Starts the process of the merge queue when a card can merge and no process works.
    fn start_merges(&self, svc: &Service, key: &str) -> Result<(), Error> {
        let idle = next_merge(svc, &self.home, key)?.is_none() && next_plan_merge(svc, &self.home, key)?.is_none();
        if idle || alive(&runs_dir(&self.home), &merge_stem(key)) {
            return Ok(());
        }
        let args = ["merge-exec".to_string(), key.to_string()];
        self.spawn(&args).map_err(|e| Error::Invalid(format!("cannot start the merge queue: {e}")))
    }

    /// Starts the process that checks the cards in review, when one waits for its check.
    fn start_checks(&self, svc: &Service, key: &str) -> Result<(), Error> {
        if next_check(svc, &self.home, key)?.is_none() || alive(&runs_dir(&self.home), &check_stem(key)) {
            return Ok(());
        }
        let args = ["check-exec".to_string(), key.to_string()];
        self.spawn(&args).map_err(|e| Error::Invalid(format!("cannot start the check: {e}")))
    }

    /// Starts the process that looks at the pull requests, when one is due.
    fn start_requests(&self, svc: &Service, key: &str) -> Result<(), Error> {
        if svc.due_requests(key)?.is_empty() || alive(&runs_dir(&self.home), &request_stem(key)) {
            return Ok(());
        }
        let args = ["request-exec".to_string(), key.to_string()];
        self.spawn(&args).map_err(|e| Error::Invalid(format!("cannot look at the pull requests: {e}")))
    }

    fn start_plan_changes(&self, svc: &mut Service, config: &Config, key: &str) -> Result<(), Error> {
        while let Some(request) = svc.claim_plan_change_request(key)? {
            if let Err(error) = self.start_plan_change(svc, config, &request) {
                journal::error("plan.change.start", key, &error);
                svc.fail_plan_change_request(request.id, &error.to_string())?;
            }
        }
        Ok(())
    }

    fn start_plan_change(
        &self,
        svc: &mut Service,
        config: &Config,
        request: &crate::PlanChangeRequest,
    ) -> Result<(), Error> {
        let plan = svc.plan(request.plan)?;
        if let Some(chat) = plan.chat {
            return acp::request_chat_change(svc, &self.home, &self.exe, config, chat, request);
        }
        let owner = SessionOwner::Plan(plan.id);
        let last = svc.last_session(owner)?;
        if let Some(s) = last.as_ref().filter(|s| s.running && s.acp) {
            return svc.start_plan_change_request(request, s);
        }
        let repo = svc
            .repo_path(&plan.project)?
            .ok_or_else(|| Error::Invalid("the repository folder does not exist".into()))?;
        let mode = config.schedule_mode(&plan.choice, None);
        let resume = last.as_ref().is_some_and(|s| s.continues_in(mode));
        if mode == RunMode::Acp {
            return acp::start_plan_change(svc, &self.home, &self.exe, config, &plan, &repo, request, resume);
        }
        let agent = &plan.choice.agent;
        let command = config.command_for(agent, mode);
        if command.is_empty() {
            return Err(Error::Invalid(format!("{agent} has no headless command")));
        }
        let template = session::with_choice(&command, &plan.choice)?;
        let sandbox = svc.sandbox_policy(&plan.project, &repo, agent, &self.home)?;
        let prompt = request.prompt();
        let prompt = if resume { prompt } else { svc.member_prompt(plan.choice.member, &prompt)? };
        let template = session::prepare(svc, owner, agent, &template, mode, &repo, resume, plan.choice.member)?;
        let s = svc.last_session(owner)?.ok_or_else(|| Error::NotFound("no conversation".into()))?;
        let run = RunRequest {
            reference: &format!("{}-plan-{}", plan.project, plan.id),
            bin: agent,
            mode,
            template: &template,
            prompt: &prompt,
            repo: &repo,
            runs: &runs_dir(&self.home),
            exe: &self.exe,
            terminal: config.gui.terminal_app,
            session: Some(s.id),
            setup: false,
            sandbox: sandbox.as_ref(),
            member: s.member,
            profile: ToolProfile::of(svc, owner)?,
        };
        let result = svc.start_plan_change_request(request, &s).and_then(|()| run::start(&run).map(|_| ()));
        if let Err(e) = &result {
            svc.fail_plan_change_request(request.id, &e.to_string())?;
            session::finish(svc, &Stores::from_env(), &s, None)?;
        }
        result
    }

    /// Starts the schedules and the cards of one project that are ready.
    fn start_project(
        &mut self,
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
        // A card of a plan with many agents updates its plan branch from the base first.
        self.update_plan_branches(svc, config, key)?;
        // Each start changes the slots, so the list is read again after it.
        while let Some(candidate) = self.next(svc, key, config)? {
            if self.conflict_before_review(svc, key, &candidate)? {
                continue;
            }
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

    /// Sends a card back to `todo` when its branch conflicts with the target before the first review run
    /// of a round. Returns `true` when the card went back.
    fn conflict_before_review(&mut self, svc: &mut Service, key: &str, candidate: &Candidate) -> Result<bool, Error> {
        let Some(card) = svc.review_branches()?.remove(&candidate.task_id) else { return Ok(false) };
        if !svc.first_review_of_round(candidate)? {
            return Ok(false);
        }
        let Some(repo) = svc.repo_path(key)? else { return Ok(false) };
        let target = match svc.shared_plan_branch_of(&candidate.reference)? {
            Some(branch) => branch,
            None => svc.automatic_target(key, svc.card_base(candidate.task_id)?)?,
        };
        let pair = (
            merge::branch_commit(&repo, &card.branch).unwrap_or_default(),
            merge::branch_commit(&repo, &target).unwrap_or_default(),
        );
        let conflicts = if let Some(conflicts) = self.review_checks.get(&pair) {
            conflicts.clone()
        } else {
            match merge::preview_card(&repo, &card, &target) {
                Ok(preview) => {
                    let pair = (preview.branch_commit.clone(), preview.target_commit.clone());
                    self.review_checks.insert(pair, preview.conflicts.clone());
                    preview.conflicts
                }
                Err(e) => {
                    journal::error("review.conflict", &candidate.reference, &e);
                    return Ok(false);
                }
            }
        };
        if conflicts.is_empty() {
            return Ok(false);
        }
        let why = format!("conflict with {target}");
        let comment = merge::conflict_comment_into("this card", &target, Some(&card.branch), &conflicts);
        let actor = Actor::Agent("kartaro".into());
        svc.return_conflict(&actor, &candidate.reference, &card.branch, &why, &comment)
    }

    /// Updates the plan branches that hold a card for the base branch. A conflict
    /// keeps the card blocked; a busy merge queue makes it wait. A successful update starts the card.
    fn update_plan_branches(&self, svc: &mut Service, config: &Config, key: &str) -> Result<(), Error> {
        for c in checked_candidates(svc, key, config)? {
            let (Some(branch), Some(why)) = (svc.shared_plan_branch_of(&c.reference)?, c.blocked.as_deref()) else {
                continue;
            };
            let base = svc.card_base(c.task_id)?;
            let base_name = if base.is_empty() { "the base branch" } else { base.as_str() };
            let cause = format!("merge {base_name} into {branch} first");
            if why == cause || why.starts_with(&format!("{cause}: ")) {
                svc.update_plan_branch_auto_for_task(c.task_id)?;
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
            || svc.merge_queue()?.iter().any(|q| q.reason.is_empty())
            || svc.plan_merges()?.iter().any(|q| q.reason.is_empty())
            || svc.unfinished_sessions()?.iter().any(|s| s.acp || !matches!(s.owner, SessionOwner::Plan(_)))
            || svc.plan_change_work()?
            || svc.draft_review_work()?
            || svc.finished_worktrees()?.iter().any(|(_, _, f)| f.is_dir() && !self.kept.contains(f));
        for project in svc.list_projects()? {
            busy =
                busy || !svc.run_candidates(&project.key)?.is_empty() || !svc.pending_checks(&project.key)?.is_empty();
        }
        if busy {
            return Ok(BUSY_PAUSE);
        }
        let next_at = next_at.into_iter().chain(svc.next_coordinator_try()?).min();
        let next = next_at.map_or(IDLE_PAUSE, |at| Duration::from_secs((at - crate::now()).max(1) as u64));
        let next = self.alert_pause(svc)?.map_or(next, |alert| alert.min(next));
        Ok(next.min(IDLE_PAUSE))
    }

    /// Deletes the old changes of the merge checks from `git stash`, at the start and each hour.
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
        // The check of a merge uses the worktree of the card.
        let ready = |c: &Candidate| {
            c.blocked.is_none() && (self.terminals || config.run_mode(&c.choice, c.mode) != RunMode::Kartaro)
        };
        for c in queue(svc, key, config)?.into_iter().filter(ready) {
            // The name of the worktree of a card is also the name of the lock of its merge.
            if !merge_check::working(&self.home, &svc.card_worktree(&c.reference)?) {
                return Ok(Some(c));
            }
        }
        Ok(None)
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
            let (folder, branch) = ensure_worktree(svc, &self.home, &repo, &run.project, &run.reference)?;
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
        let program = (self.exe.to_string_lossy().to_string(), vec!["run-exec".to_string(), run.id.to_string()]);
        // The answer of the human or "Continue": the agent keeps its conversation when it has one.
        let resume = candidate.resume.is_some() && run.can_continue;
        // The conversation of the author, when it is in the same folder.
        let kept = candidate.from.as_ref();
        let kept = kept.filter(|s| !s.running && s.folder == folder && s.continues_in(run.mode));
        let prompt = run_prompt(svc, config, run, candidate, kept, resume)?;
        if run.mode == RunMode::Acp {
            acp::prepare(svc, &self.home, &self.exe, config, owner, &run.choice, &folder, &prompt, kept, resume)?;
            self.spawn(&program.1).map_err(io)?;
            return Ok(program);
        }
        let agent = &run.choice.agent;
        let template = session::with_choice(&config.command_for(agent, run.mode), &run.choice)?;
        let kept = match kept {
            Some(s) => session::adopt(svc, s, run.id, &template, run.mode)?,
            None => None,
        };
        // Only a new conversation gets the context of the member.
        let new = kept.is_none() && !resume;
        let template = match kept {
            Some(command) => command,
            None => session::prepare(svc, owner, agent, &template, run.mode, &folder, resume, run.choice.member)?,
        };
        let prompt = if new { svc.member_prompt(run.choice.member, &prompt)? } else { prompt };
        // A conversation that continues keeps its member.
        let member = svc.last_session(owner)?.and_then(|s| s.member);
        let sandbox = svc.sandbox_policy(&run.project, &folder, agent, &self.home)?;
        svc.set_run_sandbox(run.id, sandbox.is_some())?;
        let request = RunRequest {
            reference: &run.reference,
            bin: agent,
            mode: run.mode,
            template: &template,
            prompt: &prompt,
            repo: &folder,
            runs: &runs,
            exe: &self.exe,
            terminal: config.gui.terminal_app,
            session: None,
            setup: false,
            sandbox: sandbox.as_ref(),
            member,
            profile: ToolProfile::of(svc, owner)?,
        };
        run::write_script(&request, &platform::new_script_path(&runs, &run_stem(run.id)), None).map_err(io)?;
        if run.in_background() {
            self.spawn(&program.1).map_err(io)?;
        }
        Ok(program)
    }

    /// Starts `kartaro` with no terminal.
    fn spawn(&self, args: &[String]) -> std::io::Result<()> {
        spawn(&self.exe, &self.home, args)
    }

    /// Writes the script of an agent of a schedule and starts its process. The agent works
    /// in the folder of the repository, also in a project with worktrees. `{project_instructions}`
    /// in the prompt gets the instructions of the project now.
    fn start_schedule(&self, svc: &mut Service, config: &Config, run: &ScheduleRun) -> Result<(), Error> {
        let instructions = svc.project(&run.project)?.instructions;
        let mut prompt = config::fill_project_instructions(&run.prompt, &instructions, str::to_string);
        if prompt.is_empty() {
            return Err(Error::Invalid("the prompt cannot be empty".into()));
        }
        // Only the reserve agent starts a run again.
        if run.folder.is_some() {
            prompt += "\n\nAnother agent started this work and stopped at its usage limit. Look at git status and \
                       the last commits to see what is done, and continue from there.";
        }
        let repo = svc
            .repo_path(&run.project)?
            .ok_or_else(|| Error::Invalid("the repository folder does not exist".into()))?;
        svc.set_schedule_run_folder(run.id, &repo)?;
        let runs = runs_dir(&self.home);
        let io = |e: std::io::Error| Error::Invalid(format!("cannot start the agent: {e}"));
        platform::shell_ready().map_err(|e| io(std::io::Error::other(e)))?;
        std::fs::create_dir_all(&runs).map_err(io)?;
        let args = ["schedule-exec".to_string(), run.id.to_string()];
        let mode = run.mode.unwrap_or(RunMode::Headless);
        if mode == RunMode::Acp {
            let owner = SessionOwner::Schedule(run.id);
            acp::prepare(svc, &self.home, &self.exe, config, owner, &run.choice, &repo, &prompt, None, false)?;
            return self.spawn(&args).map_err(io);
        }
        let agent = &run.choice.agent;
        let template = session::with_choice(&config.command_for(agent, mode), &run.choice)?;
        let owner = SessionOwner::Schedule(run.id);
        let member = run.choice.member;
        let template = session::prepare(svc, owner, agent, &template, mode, &repo, false, member)?;
        let prompt = svc.member_prompt(member, &prompt)?;
        let sandbox = svc.sandbox_policy(&run.project, &repo, agent, &self.home)?;
        let request = RunRequest {
            reference: &run.project,
            bin: agent,
            mode,
            template: &template,
            prompt: &prompt,
            repo: &repo,
            runs: &runs,
            exe: &self.exe,
            terminal: config.gui.terminal_app,
            session: None,
            setup: false,
            sandbox: sandbox.as_ref(),
            member,
            profile: ToolProfile::of(svc, owner)?,
        };
        run::write_script(&request, &platform::new_script_path(&runs, &schedule_stem(run.id)), None).map_err(io)?;
        self.spawn(&args).map_err(io)
    }

    /// Removes the worktrees and the merged branches of the finished cards. A worktree with changes stays, and the work
    /// log of the card says so.
    fn clean_worktrees(&mut self, svc: &mut Service, tick: &mut Tick) {
        let list = tick.check("worktrees", "", svc.finished_worktrees()).unwrap_or_default();
        let runs = runs_dir(&self.home);
        // The CLI of a finished card can still be open in its terminal.
        let busy: Vec<_> = list
            .iter()
            .filter(|(id, _, f)| f.is_dir() && id.is_some_and(|id| alive(&runs, &run_stem(id))))
            .map(|x| x.2.clone())
            .collect();
        for (_, reference, folder) in list {
            let name = folder.file_name().unwrap_or_default().to_string_lossy();
            let merging = merge_check::working(&self.home, &name);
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

/// The worktree of a card and its branch. Makes them when they do not exist.
fn ensure_worktree(
    svc: &Service,
    home: &Path,
    repo: &Path,
    project: &str,
    reference: &str,
) -> Result<(PathBuf, String), Error> {
    let name = svc.card_worktree(reference)?;
    let root = home.join("worktrees");
    let task_id = svc.task(reference)?.id;
    let mut base = svc.card_base(task_id)?;
    // The cards of a plan with one branch start at the branch of the plan. The first start
    // of a plan makes its branch. A branch with that name and its own commits is old work.
    if let Some(plan) = svc.shared_plan(task_id)? {
        let plan_branch = worktree::branch(&plan);
        if let Some(tip) = merge::branch_commit(repo, &plan_branch)
            && let Some((last, last_id)) = svc.last_plan_merge(task_id, &plan_branch)?
        {
            let base_commit = worktree::base_commit(repo, &base).ok_or_else(|| {
                if base.is_empty() {
                    Error::Invalid("the repository has no commit".into())
                } else {
                    Error::Invalid(format!("the base branch {base} does not exist"))
                }
            })?;
            let clean = tip == last || merge::is_ancestor(repo, &tip, &base_commit);
            let card = svc.last_card_merge_into_plan(task_id, &plan_branch)?;
            let new_card_work = matches!(card, Some((ref commit, id)) if id > last_id && *commit == tip);
            if !clean && !new_card_work {
                return Err(Error::Invalid(format!(
                    "the branch {plan_branch} has commits after the last merge of the plan"
                )));
            }
            if clean && tip != base_commit {
                merge::move_branch(repo, &plan_branch, &tip, &base_commit, "kartaro: plan branch")?;
            }
        }
        if !svc.plan_started(task_id)? {
            worktree::check_unused(repo, &root, &plan, &base)?;
        }
        base = worktree::ensure_branch(repo, &plan, &base)?;
        let card_branch = worktree::branch(&name);
        if let Some(tip) = merge::branch_commit(repo, &card_branch)
            && svc.card_merge_commit(task_id, &card_branch, &plan_branch)?.as_deref() == Some(tip.as_str())
        {
            if let Some(folder) = merge::open_in(repo, &card_branch) {
                worktree::remove(&folder)?;
            }
            if !merge::delete_branch(repo, &card_branch, &tip) {
                return Err(Error::Invalid(format!("the branch {card_branch} stays")));
            }
        }
    }
    if !svc.knows_branch(project, &worktree::branch(&name))? {
        worktree::check_unused(repo, &root, &name, &base)?;
    }
    worktree::ensure(repo, &root, &name, &base)
}

/// The folder of "Run agent" on a card: the worktree of the card when the project uses worktrees,
/// else the folder of the repository. With `last`, the folder of this conversation, which continues.
pub fn card_folder(
    svc: &Service,
    home: &Path,
    reference: &str,
    last: Option<&session::AgentSession>,
) -> Result<PathBuf, Error> {
    if let Some(s) = last
        && (s.branch.is_none() || s.folder.is_dir())
    {
        return Ok(s.folder.clone());
    }
    let project = svc.task(reference)?.project;
    let repo = svc.repo_path(&project)?.ok_or_else(|| Error::Invalid("the repository folder does not exist".into()))?;
    if last.is_none() && svc.workflow(&project)?.concurrency != Concurrency::Worktree {
        return Ok(repo);
    }
    // The check of a merge uses the worktree of the card.
    if merge_check::working(home, &svc.card_worktree(reference)?) {
        return Err(Error::Invalid(format!("a merge uses the worktree of {reference}")));
    }
    let (folder, _) = ensure_worktree(svc, home, &repo, &project, reference)?;
    if last.is_some_and(|s| s.folder != folder) {
        return Err(Error::Invalid("the folder of the conversation does not exist".into()));
    }
    Ok(folder)
}

/// The warning of "Run agent" on a card: the worktree can start without the code of a dependency.
/// `None` when the project does not use worktrees or no code is missing.
pub fn missing_code(svc: &Service, reference: &str) -> Result<Option<String>, Error> {
    let task = svc.task(reference)?;
    let wf = svc.workflow(&task.project)?;
    if wf.concurrency != Concurrency::Worktree {
        return Ok(None);
    }
    if task.waiting {
        return Ok(Some(format!("{reference} waits on work that is not finished: its code can be missing")));
    }
    let Some(repo) = svc.repo_path(&task.project)? else { return Ok(None) };
    let base = svc.card_base(task.id)?;
    if worktree::base_error(&repo, &base).is_some() {
        return Ok(None);
    }
    let text = unmerged_dependency(svc, &repo, &base, task.id, &mut Unmerged::default())?;
    Ok(text.map(|text| format!("The code of a dependency of {reference} can be missing: {text}")))
}

/// The text that the agent of a run gets.
/// `kept` is the conversation that the run continues.
fn run_prompt(
    svc: &Service,
    config: &Config,
    run: &Run,
    candidate: &Candidate,
    kept: Option<&AgentSession>,
    resume: bool,
) -> Result<String, Error> {
    let instructions = svc.project(&run.project)?.instructions;
    let own = if run.prompt.is_empty() { config.prompt(run.rule.prompt_kind()) } else { &run.prompt };
    let text = if resume { config.prompt(PromptKind::Continue) } else { own };
    let moves = if text.contains("{moves}") { svc.run_moves(run)? } else { String::new() };
    let mut prompt = config::fill_project_instructions(text, &instructions, |part| {
        part.replace("{ref}", &run.reference).replace("{moves}", &moves)
    });
    // A custom prompt gets the instruction of Kartaro as a separate part.
    if !resume
        && let Some(instruction) = crate::prompts::custom_instruction(run.rule.prompt_kind())
        && !prompt.contains(instruction)
    {
        prompt += "\n\n";
        prompt += instruction;
    }
    // The second review of a card by the same reviewer reads only the changes since its last review.
    // A custom prompt also gets the text.
    let again = !resume
        && run.rule == crate::RuleKind::Review
        && svc.changes_since(run.task_id, run.reviewer)?.is_some_and(|c| c.text.is_some() || c.too_large);
    if again {
        let text = crate::prompts::REVIEW_AGAIN.replace("{ref}", &run.reference).replace("{run}", &run.id.to_string());
        prompt += "\n\n";
        prompt += &text;
    }
    // The author read the card at the start of its last run. The comments from that time on can be new.
    if run.rule == crate::RuleKind::Changes
        && let Some(s) = kept
        && read_card(svc, s, run.task_id)?
    {
        let since = svc.last_comment_before(run.task_id, s.started_at)?;
        prompt += "\n\n";
        prompt += &crate::prompts::READ_SINCE.replace("{ref}", &run.reference).replace("{since}", &since.to_string());
    }
    // A prompt with no `{moves}` must still have the number: reviewers can work at the same time.
    if moves.is_empty() && run.rule == crate::RuleKind::Review && svc.parallel_review(run.task_id)? {
        prompt += "\n\n";
        prompt += &crate::service::run_number_line(run.id);
    }
    // The agent has work in the folder when the run started before, or when the card is in
    // `doing`: the human sends the card to the agent again. A new run of a card in
    // `todo` or `review` starts clean.
    if candidate.resume.is_some()
        && !resume
        && (run.folder.is_some() || svc.task(&run.reference)?.status == Status::Doing)
    {
        prompt += "\n\n";
        prompt += &config::fill_prompt(config.prompt(PromptKind::Resume), &run.reference, &instructions);
    }
    if matches!(run.rule, crate::RuleKind::Work | crate::RuleKind::Changes)
        && let Some(plan) = svc.task(&run.reference)?.plan
    {
        prompt += &format!(
            "\n\nIf your work shows that another card of plan {plan} is wrong, use propose_plan_change with id {} unless the human refused a proposal from this card and has not asked again.",
            run.reference
        );
    }
    Ok(prompt)
}

/// `true` when the last work of the conversation was on this card. The conversation of a plan can be on another card.
fn read_card(svc: &Service, s: &AgentSession, task_id: i64) -> Result<bool, Error> {
    Ok(match s.owner {
        SessionOwner::Run(id) => svc.run(id)?.task_id == task_id,
        SessionOwner::Task(id) => id == task_id,
        _ => false,
    })
}

/// Starts `kartaro` with no terminal.
fn spawn(exe: &Path, home: &Path, args: &[String]) -> std::io::Result<()> {
    let mut child = spawn_process(exe, home, args, Stdio::null())?;
    // Collect the exit status, so the process does not stay as a zombie.
    std::thread::spawn(move || child.wait());
    Ok(())
}

fn spawn_process(exe: &Path, home: &Path, args: &[String], errors: Stdio) -> std::io::Result<Child> {
    let mut command = Command::new(exe);
    command.args(args).env("KARTARO_HOME", home);
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(errors);
    platform::spawn_tree(&mut command)
}

/// Saves the end of a conversation whose process ended, or its use until now.
fn settle_session(svc: &mut Service, home: &Path, s: &AgentSession) -> Result<(), Error> {
    let runs = &runs_dir(home);
    let talks = matches!(
        s.owner,
        SessionOwner::Task(_) | SessionOwner::Plan(_) | SessionOwner::Chat(_) | SessionOwner::DraftReview(_)
    );
    if s.acp && talks {
        // A new process needs a moment to take its lock.
        if !alive(runs, &acp::talk_stem(s.id)) && crate::now() - s.started_at > TALK_START_SECS {
            svc.fail_coordinator(s.id, None)?;
            acp::finish(svc, home, s, None)?;
            svc.end_draft_review_agent(s.id, "the agent process stopped", None)?;
            if let SessionOwner::Plan(id) = s.owner
                && !svc.plan_waits_for_answer(id)?
            {
                svc.fail_plan(id, "the agent process stopped")?;
            }
        }
        return Ok(());
    }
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
                acp::finish(svc, home, s, None)?;
            }
            return Ok(());
        }
        // A chat always uses ACP.
        SessionOwner::Plan(plan) => {
            let reviewed = svc.plan_reviewed(plan)?;
            if (reviewed || svc.plan_change_session(s.id)?) && !run::session_alive(runs, s.id, s.started_at) {
                session::finish(svc, &Stores::from_env(), s, None)?;
                svc.end_draft_review_agent(s.id, "the agent ended", None)?;
                if reviewed && !svc.plan_waits_for_answer(plan)? {
                    svc.fail_plan(plan, "the agent ended")?;
                }
            }
            return Ok(());
        }
        SessionOwner::DraftReview(_) => {
            if !run::session_alive(runs, s.id, s.started_at) {
                session::finish(svc, &Stores::from_env(), s, None)?;
                svc.end_draft_review_agent(s.id, "the agent ended with no verdict", None)?;
            }
            return Ok(());
        }
        SessionOwner::Chat(_) => return Ok(()),
    };
    let run = svc.run(id)?;
    let end = run.ended_at.filter(|end| *end >= s.started_at);
    if !alive(runs, &run_stem(id)) {
        // The process died and did not save its end. The end of a failed run is the time
        // when Kartaro saw it, not the end of the work.
        let end = end.filter(|_| run.state != RunState::Failed);
        acp::finish(svc, home, s, end)?;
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
    // The cards of a plan can have one branch, so an earlier card can delete it.
    let exists = merge::branch_commit(&repo, &old.branch).is_some();
    if exists && !merge::delete_branch(&repo, &old.branch, &old.commit) {
        // For example, the branch has a new commit.
        journal::warn("branch.delete", &old.project, format!("{} stays", old.branch));
    }
    svc.close_old_branch(old.merge_id)
}

/// The cards that the workflow can start, with all the reasons why they wait. The open conversation of
/// the author is the last reason, because the GUI then closes its terminal.
pub fn queue(svc: &Service, key: &str, config: &Config) -> Result<Vec<Candidate>, Error> {
    let mut list = checked_candidates(svc, key, config)?;
    for c in list.iter_mut().filter(|c| c.blocked.is_none()) {
        let Some(s) = c.from.as_ref().filter(|s| s.running) else { continue };
        let mode = config.run_mode(&c.choice, c.mode);
        let choice = config.resolve(c.choice.clone(), mode);
        // The start shows the error of a command that is not valid.
        let resumes = session::with_choice(&config.command_for(&s.agent, mode), &choice)
            .is_ok_and(|command| mode == RunMode::Acp || session::can_resume(&s.agent, &command, mode))
            && s.continues_in(mode);
        c.blocked = Some(open_text(&s.agent));
        // The run makes a new conversation, so the board does not close this terminal.
        if !resumes {
            c.from = None;
        }
    }
    Ok(list)
}

/// The card that the workflow of the project starts next: the first candidate that can start
/// now, else the first candidate with no obstacle of its own. `queue` comes from `queue`. A run
/// also needs a free slot and an agent under its usage limit, so those limits do not move the card.
pub fn next_card(svc: &Service, key: &str, queue: &[Candidate]) -> Result<Option<i64>, Error> {
    if let Some(c) = queue.iter().find(|c| c.blocked.is_none()) {
        return Ok(Some(c.task_id));
    }
    // The checks run git. The empty base is the default and is valid: it is the `HEAD` of the
    // repository. With no linked folder, or when the base branch was deleted, no card waits on a
    // merge: the first card stays the next card.
    let repo = if queue.iter().any(|c| !c.held) { svc.repo_path(key)? } else { None };
    let mut errors = BaseErrors::new();
    let mut found = Unmerged::default();
    for c in queue.iter().filter(|c| !c.held) {
        let waits_merge = match (&repo, c.concurrency) {
            (Some(repo), Concurrency::Worktree) => {
                let base = svc.card_base(c.task_id)?;
                // With no base branch, no card waits on a merge.
                base_error(&mut errors, repo, &base).is_none()
                    && (plan_branch_error(svc, repo, &base, c.task_id)?.is_some()
                        || unmerged_dependency(svc, repo, &base, c.task_id, &mut found)?.is_some())
            }
            // A card of a plan with one branch cannot start in a project with no worktrees now.
            (Some(repo), _) => left_worktrees(svc, repo, c.task_id)?.is_some(),
            _ => false,
        };
        if !waits_merge {
            return Ok(Some(c.task_id));
        }
    }
    Ok(None)
}

/// The results of `worktree::base_error` in one pass, by base. Most cards have the same base, and each
/// check runs git.
type BaseErrors = HashMap<String, Option<String>>;

fn base_error(errors: &mut BaseErrors, repo: &Path, base: &str) -> Option<String> {
    errors.entry(base.to_string()).or_insert_with(|| worktree::base_error(repo, base)).clone()
}

/// Why a card of a plan with one branch cannot start: the branch of the plan has commits after the
/// last merge of the plan. `None`: the card can start.
fn plan_branch_error(svc: &Service, repo: &Path, base: &str, task_id: i64) -> Result<Option<String>, Error> {
    let Some(plan) = svc.shared_plan(task_id)? else { return Ok(None) };
    let branch = worktree::branch(&plan);
    let Some(tip) = merge::branch_commit(repo, &branch) else { return Ok(None) };
    let Some((last, last_id)) = svc.last_plan_merge(task_id, &branch)? else { return Ok(None) };
    let base_commit = worktree::base_commit(repo, base);
    if tip == last || base_commit.as_deref().is_some_and(|base| merge::is_ancestor(repo, &tip, base)) {
        return Ok(None);
    }
    if let Some((commit, id)) = svc.last_card_merge_into_plan(task_id, &branch)?
        && id > last_id
        && commit == tip
    {
        return Ok(None);
    }
    Ok(Some(format!("the branch {branch} has commits after the last merge of the plan")))
}

/// Why a card of a plan with one branch cannot start in a project with no worktrees now: the branch
/// of the plan exists. `None`: the card can start.
fn left_worktrees(svc: &Service, repo: &Path, task_id: i64) -> Result<Option<String>, Error> {
    let Some(plan) = svc.shared_plan(task_id)? else { return Ok(None) };
    let branch = worktree::branch(&plan);
    Ok(merge::branch_commit(repo, &branch)
        .map(|_| format!("the plan has its branch {branch}; use worktrees again, or archive the cards of the plan")))
}

/// The candidates of `Service::start_candidates` with the branch check of the worktrees.
fn checked_candidates(svc: &Service, key: &str, config: &Config) -> Result<Vec<Candidate>, Error> {
    let mut list = svc.start_candidates(key, config)?;
    let free = |c: &Candidate| c.blocked.is_none();
    let worktree = |c: &Candidate| free(c) && c.concurrency == Concurrency::Worktree;
    if !list.iter().any(free) {
        return Ok(list);
    }
    let Some(repo) = svc.repo_path(key)? else { return Ok(list) };
    let mut errors = BaseErrors::new();
    let mut found = Unmerged::default();
    for c in list.iter_mut().filter(|c| free(c)) {
        if !worktree(c) {
            // A card of a plan with one branch starts in a worktree. In a project with no worktrees now, it waits.
            c.blocked = left_worktrees(svc, &repo, c.task_id)?;
            continue;
        }
        let base = svc.card_base(c.task_id)?;
        c.blocked = base_error(&mut errors, &repo, &base);
        if c.blocked.is_some() {
            continue;
        }
        if let Some(text) = plan_branch_error(svc, &repo, &base, c.task_id)? {
            c.blocked = Some(text);
            continue;
        }
        if let Some(text) = unmerged_dependency(svc, &repo, &base, c.task_id, &mut found)? {
            c.blocked = Some(text);
        }
    }
    Ok(list)
}

/// The results of `worktree::unmerged` in one pass, by worktree name, merge commit and target. All the
/// cards of a plan can wait for all the cards of another plan, and each check runs git.
type Unmerged = HashMap<(String, Option<String>, String), Option<String>>;

/// The first dependency of the card whose code is not in the base branch, for worktrees.
/// The caller checks the folder and the base branch first.
fn unmerged_dependency(
    svc: &Service,
    repo: &Path,
    base: &str,
    task_id: i64,
    found: &mut Unmerged,
) -> Result<Option<String>, Error> {
    let dependencies = svc.finished_dependencies(task_id)?;
    if dependencies.is_empty() {
        return Ok(None);
    }
    // The branch of a plan can be older than the merge of the dependency.
    let plan = svc.plan_branch(task_id)?;
    let plan = plan.as_deref().filter(|branch| merge::branch_commit(repo, branch).is_some());
    for d in dependencies {
        let merge = svc.last_merge(&d.project, d.number)?;
        let mut unmerged = |target: &str| {
            let key = (d.name.clone(), merge.as_ref().map(|m| m.commit.clone()), target.to_string());
            found.entry(key).or_insert_with(|| worktree::unmerged(repo, &d.name, merge.as_ref(), target)).clone()
        };
        // The code of a dependency in the same plan goes into the branch of the plan, not into the base.
        if d.same_plan {
            if let Some(branch) = plan.and_then(&mut unmerged) {
                return Ok(Some(format!("merge {branch} first")));
            }
            continue;
        }
        if let Some(branch) = unmerged(base) {
            return Ok(Some(format!("merge {branch} first")));
        }
        if let Some(plan) = &plan
            && unmerged(plan).is_some()
        {
            let mut text =
                format!("merge {} into {plan} first", if base.is_empty() { "the base branch" } else { base });
            if let Some(files) = svc.plan_conflict_files(task_id, repo, base, plan)?
                && !files.is_empty()
            {
                text = format!("{text}: {}", files.join(", "));
            }
            return Ok(Some(text));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests;
