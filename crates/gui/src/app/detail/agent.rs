//! The agents of a card: start, continue, and the conversation of the last run.
//! Doc: docs/gui/task-dialog/activity.md

use super::*;
use crate::app::workflow::member_text;
use kartaro_core::ToolProfile;

/// The text of a start, with the warning after it.
fn with_warning(text: String, warning: Option<String>) -> String {
    warning.map_or(text.clone(), |warning| format!("{text}. {warning}"))
}

impl KartaroApp {
    /// The instructions of the project `key` from the projects in memory (G-67).
    pub(in crate::app) fn project_instructions(&self, key: &str) -> &str {
        self.projects
            .iter()
            .chain(&self.archived_projects)
            .find(|p| p.key == key)
            .map_or("", |p| p.instructions.as_str())
    }

    /// The "Copy prompt for" prompts of the task `reference`, one per agent (G-46). It runs when
    /// the menu opens, and reads the instructions of the project from memory (G-67, P-69).
    pub(in crate::app) fn task_prompts(&self, reference: &str) -> Vec<(String, String)> {
        let key = reference.split_once('#').map_or("", |(key, _)| key);
        let instructions = self.project_instructions(key);
        self.agent_names
            .iter()
            .map(|agent| {
                let text = config::fill_prompt(&self.config.prompt_for(agent), reference, instructions);
                (agent.clone(), text)
            })
            .collect()
    }

    /// Starts the agent CLI `bin` for a task or a project (G-86, G-91). The command of
    /// a task runs in the worktree of the card when the project uses worktrees (P-149), else in the repo
    /// folder. A task run gets the prompt of the task; a project run gets no prompt, runs in the repo
    /// folder and has no headless mode. A headless run adds a start line to the work log. A
    /// Kartaro run opens a terminal in the window (G-87): a task run in the task dialog (G-90),
    /// a project run in the main area.
    pub(in crate::app) fn run_agent(
        &mut self,
        target: RunTarget,
        bin: &str,
        mode: config::RunMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The main window has the terminals (G-158).
        if mode == config::RunMode::Kartaro && self.is_extra() {
            let (task, name) = match target {
                RunTarget::Task(reference) => (true, reference.to_string()),
                RunTarget::Project(key) => (false, key.to_string()),
            };
            let bin = bin.to_string();
            self.in_main(cx, move |app, window, cx| {
                let target = if task { RunTarget::Task(&name) } else { RunTarget::Project(&name) };
                app.run_agent(target, &bin, mode, window, cx);
            });
            return;
        }
        let (project, reference, task) = match target {
            RunTarget::Task(reference) => match self.svc.task(reference) {
                Ok(t) => (t.project, Some(reference), Some(t.id)),
                Err(e) => return self.error(e.to_string(), cx),
            },
            RunTarget::Project(key) => (key.to_string(), None, None),
        };
        let repo = match self.svc.repo_path(&project) {
            Ok(Some(repo)) => repo,
            Ok(None) => return self.need_repo(&project, window, cx),
            Err(e) => return self.error(e.to_string(), cx),
        };
        let data = kartaro_core::db::home_dir();
        let folder = match reference.map(|r| kartaro_core::dispatch::card_folder(&self.svc, &data, r, None)) {
            None => repo,
            Some(Ok(folder)) => folder,
            Some(Err(e)) => return self.error(e.to_string(), cx),
        };
        // A warning does not stop the start (P-150).
        let warning = reference
            .and_then(|r| kartaro_core::dispatch::missing_code(&self.svc, r).or_log("agent.warning"))
            .flatten();
        if mode == config::RunMode::Acp {
            let (Some(reference), Some(task)) = (reference, task) else {
                return self.error("A conversation needs a card", cx);
            };
            let prompt = self.config.prompt_for(bin);
            let prompt = config::fill_prompt(&prompt, reference, self.project_instructions(&project));
            return match self.start_task_talk(task, bin, &folder, &prompt, false, cx) {
                Ok(id) => {
                    if let Some(id) = id {
                        self.show_task_terminal(reference, id, window, cx);
                    }
                    if let Some(warning) = warning {
                        self.notice(warning, cx);
                    }
                }
                Err(e) => self.error(e.to_string(), cx),
            };
        }
        // The name of the run: the task reference, else the project key.
        let name = reference.unwrap_or(&project);
        let exe = match connect::kartaro_exe() {
            Ok(exe) => exe,
            Err(e) => return self.error(e.to_string(), cx),
        };
        // A card with a member can run as the member (P-133). Else the defaults of the CLI (P-44).
        let choice = match task.map(|task| self.svc.run_agent_choice(task, bin)).transpose() {
            Ok(choice) => choice.unwrap_or_else(|| AgentChoice::of(bin)),
            Err(e) => return self.error(e.to_string(), cx),
        };
        let choice = self.config.resolve(choice, mode);
        let template = self.config.command_for(bin, mode);
        let template = match session::with_choice(&template, &choice) {
            Ok(template) => template,
            Err(e) => return self.error(e.to_string(), cx),
        };
        let prompt = reference
            .map(|r| {
                let instructions = self.project_instructions(&project);
                config::fill_prompt(&self.config.prompt_for(bin), r, instructions)
            })
            .unwrap_or_default();
        let prompt = match self.svc.member_prompt(choice.member, &prompt) {
            Ok(prompt) => prompt,
            Err(e) => return self.error(e.to_string(), cx),
        };
        let runs = data.join("runs");
        let sandbox = match self.svc.sandbox_policy(&project, &folder, bin, &data) {
            Ok(sandbox) => sandbox,
            Err(e) => return self.error(e.to_string(), cx),
        };
        // The task can continue this conversation later (P-45).
        let (template, saved) = match task.map(SessionOwner::Task) {
            None => (template, None),
            Some(owner) => {
                let command =
                    session::prepare(&mut self.svc, owner, bin, &template, mode, &folder, false, choice.member);
                match command.and_then(|c| Ok((c, self.svc.last_session(owner)?))) {
                    Ok(prepared) => prepared,
                    Err(e) => return self.error(e.to_string(), cx),
                }
            }
        };
        let profile = match task.map(SessionOwner::Task).map(|owner| ToolProfile::of(&self.svc, owner)).transpose() {
            Ok(profile) => profile.unwrap_or_default(),
            Err(e) => return self.error(e.to_string(), cx),
        };
        let setup = saved.as_ref().is_some_and(|s| s.branch.is_some());
        let saved = saved.map(|s| s.id);
        let request = run::RunRequest {
            reference: name,
            bin,
            mode,
            template: &template,
            prompt: &prompt,
            repo: &folder,
            runs: &runs,
            exe: &exe,
            terminal: self.config.gui.terminal_app,
            session: saved,
            setup,
            sandbox: sandbox.as_ref(),
            member: choice.member,
            profile,
        };
        match run::start(&request) {
            Ok(started) if mode == config::RunMode::Kartaro => {
                let program = kartaro_core::platform::script_program(&started.script);
                let title = format!("{bin} {name}");
                let agent = (project.clone(), reference.map(str::to_string));
                let Some(id) = self.start_terminal(title, &folder, Some(program), Some(agent), cx) else {
                    if let Some(Err(e)) = saved.map(|id| session::end(&mut self.svc, id)) {
                        eprintln!("kartaro: cannot save the end of the conversation: {e}");
                    }
                    return;
                };
                self.set_terminal_conversation(id, saved, choice.member, cx);
                match reference {
                    Some(reference) => self.show_task_terminal(reference, id, window, cx),
                    None => self.show_terminal(id, window, cx),
                }
                if let Some(warning) = warning {
                    self.notice(warning, cx);
                }
            }
            Ok(started) => match (started.log, reference) {
                (Some(log), Some(reference)) => {
                    let line = format!("run of {bin} started (headless), log: {}", log.display());
                    if self.write(cx, |svc| svc.add_log(&Actor::Human, reference, &line)) {
                        self.notice(with_warning(format!("Started {bin} for {reference}"), warning), cx);
                    }
                }
                _ => {
                    let text = format!("Started {bin} for {name} in {}", self.config.gui.terminal_app.label());
                    self.notice(with_warning(text, warning), cx)
                }
            },
            Err(e) => {
                if let Some(Err(e)) = saved.map(|id| session::end(&mut self.svc, id)) {
                    eprintln!("kartaro: cannot save the end of the conversation: {e}");
                }
                self.error(e.to_string(), cx)
            }
        }
    }

    /// Starts or continues an ACP conversation of a task (P-80). Returns the ID of its view.
    fn start_task_talk(
        &mut self,
        task: i64,
        bin: &str,
        folder: &std::path::Path,
        prompt: &str,
        resume: bool,
        cx: &mut Context<Self>,
    ) -> Result<Option<u64>, Error> {
        // A conversation that continues keeps its member, so it needs no choice of a member.
        let choice = if resume { AgentChoice::of(bin) } else { self.svc.run_agent_choice(task, bin)? };
        let choice = self.config.resolve(choice, config::RunMode::Acp);
        let exe = connect::kartaro_exe()?;
        let (home, owner) = (kartaro_core::db::home_dir(), SessionOwner::Task(task));
        let id = kartaro_core::dispatch::start_talk(
            &mut self.svc,
            &home,
            &exe,
            &self.config,
            owner,
            &choice,
            folder,
            prompt,
            resume,
        )?;
        Ok(self.talk_of_session(id, cx))
    }

    /// Shows the terminal `id` in a tab of the task dialog (G-90). Opens the dialog first when it
    /// does not show this task.
    fn show_task_terminal(&mut self, reference: &str, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        // The conversation runs now, so "Continue" must go (P-45).
        self.reload(cx);
        self.detail_tab = crate::app::terminals::DetailTab::Terminal(id);
        let shows = |this: &Self| this.detail.as_ref().is_some_and(|d| d.task.reference == reference);
        let open = window.has_active_dialog(cx) && shows(self);
        if !open && self.open_reference(reference, window, cx).is_err() {
            return;
        }
        if shows(self) {
            self.show_detail_terminal(id, window, cx);
        }
    }

    /// Opens the last conversation of "Run agent" again, in a terminal of the task dialog (P-45).
    fn continue_agent(&mut self, reference: &str, window: &mut Window, cx: &mut Context<Self>) {
        // A conversation shows in each window. A terminal shows only in the main window (G-158).
        let acp = self.detail.as_ref().and_then(|d| d.conversation.as_ref()).is_some_and(|s| s.acp);
        let task = reference.to_string();
        if !acp && self.in_main(cx, move |app, window, cx| app.continue_agent(&task, window, cx)) {
            return;
        }
        match self.start_conversation(reference, cx) {
            Ok(Some(id)) => self.show_task_terminal(reference, id, window, cx),
            // `start_terminal` shows its error.
            Ok(None) => {}
            Err(e) => self.error(e.to_string(), cx),
        }
    }

    fn start_conversation(&mut self, reference: &str, cx: &mut Context<Self>) -> Result<Option<u64>, Error> {
        let mode = config::RunMode::Kartaro;
        let task = self.svc.task(reference)?;
        // Read it again: a second click must not open the same conversation two times.
        let Some(s) = self.svc.task_conversation(task.id)? else { return Ok(None) };
        let data = kartaro_core::db::home_dir();
        // Kartaro removes the worktree of a finished card, so it can be necessary to make it again.
        let folder = kartaro_core::dispatch::card_folder(&self.svc, &data, reference, Some(&s))?;
        if s.acp {
            return self.start_task_talk(task.id, &s.agent, &folder, "", true, cx);
        }
        let choice = self.config.resolve(AgentChoice::of(&s.agent), mode);
        let sandbox = self.svc.sandbox_policy(&task.project, &folder, &s.agent, &data)?;
        let exe = connect::kartaro_exe()?;
        let template = session::with_choice(&self.config.command_for(&s.agent, mode), &choice)?;
        let template = session::continue_task(&mut self.svc, &s, &template)?;
        let request = run::RunRequest {
            reference,
            bin: &s.agent,
            mode,
            template: &template,
            prompt: "",
            repo: &folder,
            runs: &data.join("runs"),
            exe: &exe,
            terminal: self.config.gui.terminal_app,
            session: Some(s.id),
            setup: s.branch.is_some(),
            sandbox: sandbox.as_ref(),
            member: s.member,
            profile: ToolProfile::of(&self.svc, s.owner)?,
        };
        let started = run::start(&request).inspect_err(|_| {
            session::end(&mut self.svc, s.id).or_log("conversation.end");
        })?;
        let program = kartaro_core::platform::script_program(&started.script);
        let agent = (task.project, Some(reference.to_string()));
        let id = self.start_terminal(format!("{} {reference}", s.agent), &folder, Some(program), Some(agent), cx);
        match id {
            Some(id) => self.set_terminal_conversation(id, Some(s.id), s.member, cx),
            None => session::end(&mut self.svc, s.id)?,
        }
        Ok(id)
    }

    fn set_terminal_conversation(
        &self,
        id: u64,
        conversation: Option<i64>,
        member: Option<i64>,
        cx: &mut Context<Self>,
    ) {
        if let Some(t) = self.terminal(id, cx) {
            t.update(cx, |t, _| (t.conversation, t.member) = (conversation, member));
        }
    }

    /// The running terminal of the saved conversation `id`.
    fn conversation_terminal(&self, id: i64, cx: &gpui::App) -> Option<u64> {
        let runs = |t: &&gpui::Entity<crate::terminal::TerminalSession>| {
            t.read(cx).conversation == Some(id) && t.read(cx).running()
        };
        self.terminals.iter().find(runs).map(|t| t.read(cx).id)
    }

    /// The last conversation of "Run agent" (P-45): "Show terminal" while it runs in Kartaro, and
    /// "Continue" after its end.
    pub(super) fn conversation_section(&self, d: &TaskDetail, cx: &mut Context<Self>) -> Option<AnyElement> {
        let s = d.conversation.as_ref()?;
        let reference = d.task.reference.clone();
        let talk = self.talks.iter().map(|t| t.read(cx)).find(|t| t.session.id == s.id && t.running()).map(|t| t.id);
        let terminal = self.conversation_terminal(s.id, cx).or(talk);
        let conversation = s.id;
        let in_main = self.main_app().is_some_and(|m| m.read(cx).conversation_terminal(conversation, cx).is_some());
        let (state, button) = if in_main {
            let show = cx.listener(move |this, _, _, cx| {
                let reference = reference.clone();
                this.in_main(cx, move |app, window, cx| {
                    if let Some(id) = app.conversation_terminal(conversation, cx) {
                        app.show_task_terminal(&reference, id, window, cx);
                    }
                });
            });
            let tip = "The agent runs in the main window";
            ("running", Some(Button::new("agent-show-main").label("Show terminal").tooltip(tip).on_click(show)))
        } else if let Some(id) = terminal {
            let show = cx.listener(move |this, _, window, cx| this.show_task_terminal(&reference, id, window, cx));
            let button = Button::new("agent-show")
                .label(if s.acp { "Show conversation" } else { "Show terminal" })
                .tooltip("The agent still runs")
                .on_click(show);
            ("running", Some(button))
        } else if s.running {
            ("open outside Kartaro: close it there to continue here", None)
        } else if s.session.is_empty() {
            // A new conversation starts in the mode of the lost one (G-d20261230-11).
            let (bin, acp) = (s.agent.clone(), s.acp);
            let start = cx.listener(move |this, _, window, cx| {
                let mode = if acp { config::RunMode::Acp } else { config::RunMode::Terminal };
                this.run_agent(RunTarget::Task(&reference), &bin, mode, window, cx);
            });
            let button =
                can_run(&d.task).then(|| Button::new("agent-new").label("Start a new conversation").on_click(start));
            ("cannot continue: conversation not found", button)
        } else {
            let go = cx.listener(move |this, _, window, cx| this.continue_agent(&reference, window, cx));
            let tip = "Open the conversation with the agent again, in Kartaro";
            ("ended", Some(Button::new("agent-continue").label("Continue").tooltip(tip).on_click(go)))
        };
        let text = format!("{state} · started {} ago", age(s.created_at, now()));
        let agent = self.agent_name(&s.agent, s.member);
        let row = h_flex()
            .gap_2()
            .text_sm()
            .child(Icon::new(Lucide::Bot).small().text_color(cx.theme().muted_foreground))
            .child(member_text("conversation-member", agent.clone(), &agent, s.member, cx))
            .child(div().text_xs().text_color(cx.theme().muted_foreground).child(text))
            .child(div().flex_1())
            .children(button.map(|b| b.outline().xsmall()));
        // With runs, the section "Workflow" shows the total of the card.
        let spent = d.total_spent.text().filter(|_| d.runs.is_empty());
        let spent = spent.map(|text| div().pl_6().text_xs().text_color(cx.theme().muted_foreground).child(text));
        Some(v_flex().gap_2().child(section_label("Conversation", cx)).child(row).children(spent).into_any_element())
    }

    /// Copies the ready prompt of `agent` for the open task (G-46).
    pub(super) fn copy_agent_prompt(&mut self, agent: &str, text: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
        self.notice(format!("Prompt copied for {agent}"), cx);
    }
}

/// `true` when "Run agent" can start an agent for the task: not human-only and not finished (G-86).
pub(in crate::app) fn can_run(t: &Task) -> bool {
    !t.human && !matches!(t.status, Status::Done | Status::Archived)
}

/// What a "Run agent" works on (G-91).
#[derive(Clone, Copy)]
pub(in crate::app) enum RunTarget<'a> {
    /// A task: the agent gets the prompt of the task.
    Task(&'a str),
    /// A project: the agent starts with no prompt.
    Project(&'a str),
}

/// The modes of "Run agent" for the CLI `bin`, in menu order (G-86, G-87, P-80).
pub(in crate::app) fn run_modes(config: &config::Config, bin: &str) -> Vec<config::RunMode> {
    use config::RunMode::{Acp, Headless, Kartaro, Terminal};
    [Terminal, Kartaro, Acp, Headless].into_iter().filter(|m| *m != Acp || config.can_talk(bin)).collect()
}

/// The label of a "Run agent" item in the palette, for example `Claude Code in terminal` (G-86).
pub(in crate::app) fn run_label(name: &str, mode: config::RunMode) -> String {
    match mode {
        config::RunMode::Terminal => format!("{name} in terminal"),
        config::RunMode::Headless => format!("{name} headless"),
        config::RunMode::Kartaro => format!("{name} in Kartaro"),
        config::RunMode::Acp => format!("{name} in a conversation (ACP)"),
    }
}

/// The label of a mode in the "Run agent" submenu of an agent (G-89).
pub(in crate::app) fn mode_label(mode: config::RunMode) -> &'static str {
    match mode {
        config::RunMode::Terminal => "In terminal",
        config::RunMode::Kartaro => "In Kartaro",
        config::RunMode::Acp => "Conversation (ACP)",
        config::RunMode::Headless => "Headless",
    }
}
