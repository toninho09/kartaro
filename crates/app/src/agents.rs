//! The start of the agents that the human asks for: "Run agent" on a card or a project (G-86, G-91),
//! "Continue" (P-45), the agent of a plan and the conversations. The workflow starts its agents in
//! `kartaro_core::dispatch`.

use std::path::{Path, PathBuf};

use kartaro_core::config::{self, Config, RunMode};
use kartaro_core::journal::OrLog;
use kartaro_core::prompts::PromptKind;
use kartaro_core::{
    AcpRequestKind, Actor, AgentChoice, Error, Plan, Service, SessionOwner, Status, Task, connect, db, dispatch,
    platform, run, session,
};

/// `true` when "Run agent" can work on the card.
pub fn can_run(t: &Task) -> bool {
    !t.human && !matches!(t.status, Status::Done | Status::Archived)
}

/// The modes of "Run agent" for the CLI `bin`, in menu order (G-86, G-87, P-80). `terminals`: the interface has
/// terminals.
pub fn run_modes(config: &Config, bin: &str, terminals: bool) -> Vec<RunMode> {
    use RunMode::{Acp, Headless, Kartaro, Terminal};
    let works = |mode: &RunMode| match mode {
        Acp => config.can_talk(bin),
        Terminal | Kartaro => terminals,
        Headless => true,
    };
    [Terminal, Kartaro, Acp, Headless].into_iter().filter(works).collect()
}

/// The label of a "Run agent" item in the palette, for example `Claude Code in terminal` (G-86).
pub fn run_label(name: &str, mode: RunMode) -> String {
    match mode {
        RunMode::Terminal => format!("{name} in terminal"),
        RunMode::Headless => format!("{name} headless"),
        RunMode::Kartaro => format!("{name} in Kartaro"),
        RunMode::Acp => format!("{name} in a conversation (ACP)"),
    }
}

/// The label of a mode in the "Run agent" submenu of an agent (G-89).
pub fn mode_label(mode: RunMode) -> &'static str {
    match mode {
        RunMode::Terminal => "In terminal",
        RunMode::Kartaro => "In Kartaro",
        RunMode::Acp => "Conversation (ACP)",
        RunMode::Headless => "Headless",
    }
}

/// What the start of an agent needs from the process.
pub struct Launcher<'a> {
    /// The data folder.
    pub home: PathBuf,
    /// The `kartaro` binary.
    pub exe: PathBuf,
    pub config: &'a Config,
}

/// What "Run agent" works on (G-91).
#[derive(Clone, Copy, Debug)]
pub enum RunTarget<'a> {
    /// A task: the agent gets the prompt of the task.
    Task(&'a str),
    /// A project: the agent starts with no prompt.
    Project(&'a str),
}

/// The agents of a field: the name and the CLI. The agent `current` stays, also when the menus do not show it.
pub fn options(config: &Config, current: &str) -> Vec<(String, String)> {
    let shown = config.run_agents();
    let mut agents = config.all_agents();
    agents.retain(|agent| agent.0 == current || shown.contains(agent));
    if !current.is_empty() && !agents.iter().any(|(bin, _)| bin == current) {
        agents.push((current.to_string(), current.to_string()));
    }
    agents.into_iter().map(|(bin, name)| (name, bin)).collect()
}

/// How the agent works now.
#[derive(Debug)]
pub enum Started {
    /// The conversation with this ID (ACP). Its process runs.
    Talk(i64),
    /// The interface must run the program in a terminal.
    Terminal(TerminalJob),
    /// The process runs in the background. The work log of the card has the path of its output.
    Background,
    /// The agent runs in the terminal app of the config.
    External,
}

/// A program for a terminal of the interface.
#[derive(Debug)]
pub struct TerminalJob {
    pub title: String,
    pub folder: PathBuf,
    pub program: (String, Vec<String>),
    pub project: String,
    pub reference: Option<String>,
    /// The saved conversation of "Run agent" (P-45). `None` for a project and for a plan.
    pub conversation: Option<i64>,
    pub member: Option<i64>,
}

impl TerminalJob {
    /// Saves that the terminal did not start.
    pub fn failed(&self, svc: &mut Service) {
        end(svc, self.conversation);
    }
}

fn end(svc: &mut Service, conversation: Option<i64>) {
    if let Some(id) = conversation {
        session::end(svc, id).or_log("conversation.end");
    }
}

/// One start of an agent CLI with a command (not ACP).
struct Job<'a> {
    /// The name of the run: the task reference, the project key or the name of the plan.
    name: &'a str,
    project: &'a str,
    choice: &'a AgentChoice,
    mode: RunMode,
    prompt: &'a str,
    folder: &'a Path,
}

/// The command of a job with its conversation, and the member that works.
struct Prepared {
    template: String,
    conversation: Option<i64>,
    member: Option<i64>,
}

impl<'a> Launcher<'a> {
    /// The launcher of this process.
    pub fn new(config: &'a Config) -> Result<Self, Error> {
        Ok(Self { home: db::home_dir(), exe: connect::kartaro_exe()?, config })
    }

    /// Starts the agent CLI `bin` for a task or a project. The command runs in the repo folder of the
    /// project. A project run has no headless mode and no conversation.
    pub fn run(&self, svc: &mut Service, target: RunTarget, bin: &str, mode: RunMode) -> Result<Started, Error> {
        let (project, card) = match target {
            RunTarget::Task(reference) => {
                let task = svc.task(reference)?;
                (task.project, Some((reference, task.id)))
            }
            RunTarget::Project(key) => (key.to_string(), None),
        };
        let folder = linked_folder(svc, &project)?;
        let prompt = match card {
            Some((reference, _)) => {
                let instructions = svc.project(&project)?.instructions;
                config::fill_prompt(&self.config.prompt_for(bin), reference, &instructions)
            }
            None => String::new(),
        };
        // A card with a member can run as the member (P-133). Else the defaults of the CLI (P-44).
        let choice = match card {
            Some((_, id)) => svc.run_agent_choice(id, bin)?,
            None => AgentChoice::of(bin),
        };
        let choice = self.config.resolve(choice, mode);
        if mode == RunMode::Acp {
            let (_, id) = card.ok_or_else(|| Error::Invalid("A conversation needs a card".into()))?;
            return self.talk(svc, SessionOwner::Task(id), &choice, &folder, &prompt, false);
        }
        let prompt = svc.member_prompt(choice.member, &prompt)?;
        let name = card.map_or(project.as_str(), |(reference, _)| reference);
        let job = Job { name, project: &project, choice: &choice, mode, prompt: &prompt, folder: &folder };
        let (started, saved) = self.launch(svc, &job, |svc, template| {
            let Some((_, id)) = card else {
                return Ok(Prepared { template, conversation: None, member: choice.member });
            };
            // The task can continue this conversation later (P-45).
            let owner = SessionOwner::Task(id);
            let template = session::prepare(svc, owner, bin, &template, mode, &folder, false, choice.member)?;
            let conversation = svc.last_session(owner)?.map(|s| s.id);
            Ok(Prepared { template, conversation, member: choice.member })
        })?;
        if mode == RunMode::Kartaro {
            let reference = card.map(|(reference, _)| reference.to_string());
            return Ok(terminal(format!("{bin} {name}"), &job, &started, reference, saved));
        }
        match (started.log, card) {
            (Some(log), Some((reference, _))) => {
                let line = format!("run of {bin} started (headless), log: {}", log.display());
                svc.add_log(&Actor::Human, reference, &line)?;
                Ok(Started::Background)
            }
            _ => Ok(Started::External),
        }
    }

    /// Opens the last conversation of "Run agent" of a card again (P-45). `None`: it runs already, or
    /// the card has none.
    pub fn resume(&self, svc: &mut Service, reference: &str) -> Result<Option<Started>, Error> {
        let task = svc.task(reference)?;
        // Read it again: a second click must not open the same conversation two times.
        let Some(s) = svc.task_conversation(task.id)? else { return Ok(None) };
        let mode = if s.acp { RunMode::Acp } else { RunMode::Kartaro };
        // A conversation that continues keeps its member, so it needs no choice of a member.
        let choice = self.config.resolve(AgentChoice::of(&s.agent), mode);
        if s.acp {
            return self.talk(svc, SessionOwner::Task(task.id), &choice, &s.folder, "", true).map(Some);
        }
        let job = Job { name: reference, project: &task.project, choice: &choice, mode, prompt: "", folder: &s.folder };
        let (started, saved) = self.launch(svc, &job, |svc, template| {
            let template = session::continue_task(svc, &s, &template)?;
            Ok(Prepared { template, conversation: Some(s.id), member: s.member })
        })?;
        let title = format!("{} {reference}", s.agent);
        Ok(Some(terminal(title, &job, &started, Some(reference.to_string()), saved)))
    }

    /// Starts the agent of a plan. With `resume`, the agent continues its conversation. An error does
    /// not change the plan.
    pub fn plan(&self, svc: &mut Service, plan: &Plan, kind: PromptKind, resume: bool) -> Result<Started, Error> {
        let folder = svc.repo_path(&plan.project)?;
        let folder = folder.ok_or_else(|| Error::Invalid(crate::merge::NO_FOLDER.into()))?;
        let text = svc.plan_prompt(self.config, kind, plan)?;
        let (owner, choice) = (SessionOwner::Plan(plan.id), &plan.choice);
        if self.config.run_mode(choice, None) == RunMode::Acp {
            return self.talk(svc, owner, choice, &folder, &text, resume);
        }
        // Only a new conversation gets the context of the member (P-135). A conversation keeps its member.
        let text = if resume { text } else { svc.member_prompt(choice.member, &text)? };
        let name = format!("{}-plan-{}", plan.project, plan.id);
        let mode = RunMode::Kartaro;
        let job = Job { name: &name, project: &plan.project, choice, mode, prompt: &text, folder: &folder };
        let (started, saved) = self.launch(svc, &job, |svc, template| {
            let agent = &choice.agent;
            let template = session::prepare(svc, owner, agent, &template, mode, &folder, resume, choice.member)?;
            // The end of the terminal ends the conversation of a plan, not the script.
            let member = svc.last_session(owner)?.and_then(|s| s.member);
            Ok(Prepared { template, conversation: None, member })
        })?;
        Ok(terminal(format!("{} plan {}", choice.agent, plan.project), &job, &started, None, saved))
    }

    /// Gives the prompt `kind` to the agent of `plan`: to its open conversation, else to a new start (P-105). An
    /// error of the start ends the plan, so the human can try again.
    pub fn ask_plan(&self, svc: &mut Service, plan: &Plan, kind: PromptKind, resume: bool) -> Result<Started, Error> {
        let last = match plan.chat {
            Some(chat) => Some(svc.session(chat)?),
            None => svc.last_session(SessionOwner::Plan(plan.id))?,
        };
        if let Some(s) = last.filter(|s| s.running && s.acp) {
            let text = svc.plan_prompt(self.config, kind, plan)?;
            svc.send_acp(s.id, AcpRequestKind::Message, &text)?;
            return Ok(Started::Talk(s.id));
        }
        let started = match plan.chat {
            Some(chat) => {
                let text = svc.plan_prompt(self.config, kind, plan)?;
                self.continue_chat(svc, chat, &text).map(|()| Started::Talk(chat))
            }
            None => self.plan(svc, plan, kind, resume),
        };
        if let Err(e) = &started {
            svc.fail_plan(plan.id, &e.to_string())?;
        }
        started
    }

    /// Starts a conversation of a project with its first message. `context` sends the text of the
    /// project too (P-89). Returns its ID.
    pub fn chat(
        &self,
        svc: &mut Service,
        project: &str,
        choice: &AgentChoice,
        context: bool,
        text: &str,
    ) -> Result<i64, Error> {
        let folder = linked_folder(svc, project)?;
        dispatch::start_chat(svc, &self.home, &self.exe, self.config, project, choice, &folder, context, text)
    }

    /// Starts the agent of an ended conversation again.
    pub fn continue_chat(&self, svc: &mut Service, id: i64, text: &str) -> Result<(), Error> {
        dispatch::continue_chat(svc, &self.home, &self.exe, self.config, id, text)
    }

    fn talk(
        &self,
        svc: &mut Service,
        owner: SessionOwner,
        choice: &AgentChoice,
        folder: &Path,
        prompt: &str,
        resume: bool,
    ) -> Result<Started, Error> {
        let (home, exe) = (&self.home, &self.exe);
        dispatch::start_talk(svc, home, exe, self.config, owner, choice, folder, prompt, resume).map(Started::Talk)
    }

    /// Writes the script of a job and starts it. A terminal in Kartaro starts later: the interface runs
    /// the script. `prepare` saves the conversation and gives the command for it.
    fn launch(
        &self,
        svc: &mut Service,
        job: &Job,
        prepare: impl FnOnce(&mut Service, String) -> Result<Prepared, Error>,
    ) -> Result<(run::Started, Prepared), Error> {
        let bin = &job.choice.agent;
        let template = session::with_choice(&self.config.command_for(bin, job.mode), job.choice)?;
        let sandbox = svc.sandbox_policy(job.project, job.folder, bin, &self.home)?;
        let saved = prepare(svc, template)?;
        let started = run::start(&run::RunRequest {
            reference: job.name,
            bin,
            mode: job.mode,
            template: &saved.template,
            prompt: job.prompt,
            repo: job.folder,
            runs: &self.home.join("runs"),
            exe: &self.exe,
            terminal: self.config.gui.terminal_app,
            session: saved.conversation,
            sandbox: sandbox.as_ref(),
            member: saved.member,
        });
        match started {
            Ok(started) => Ok((started, saved)),
            Err(e) => {
                end(svc, saved.conversation);
                Err(e)
            }
        }
    }
}

fn linked_folder(svc: &Service, project: &str) -> Result<PathBuf, Error> {
    svc.repo_path(project)?.ok_or_else(|| Error::Invalid("Link the repository folder first".into()))
}

fn terminal(title: String, job: &Job, started: &run::Started, reference: Option<String>, saved: Prepared) -> Started {
    Started::Terminal(TerminalJob {
        title,
        folder: job.folder.to_path_buf(),
        program: platform::script_program(&started.script),
        project: job.project.to_string(),
        reference,
        conversation: saved.conversation,
        member: saved.member,
    })
}
