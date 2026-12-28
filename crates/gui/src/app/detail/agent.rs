//! The agents of a card: start, continue, and the conversation of the last run.

use super::*;
use kartaro_app::agents::{Launcher, RunTarget, Started, TerminalJob};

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

    /// Starts the agent CLI `bin` for a task or a project (G-86, G-91). The command runs in the
    /// repo folder of the project. A task run gets the prompt of the task; a project run gets no
    /// prompt and has no headless mode. A headless run adds a start line to the work log. A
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
        let config = self.config.clone();
        let started = self.try_write(cx, |svc| Launcher::new(&config)?.run(svc, target, bin, mode));
        let started = match started {
            Ok(started) => started,
            Err(e) => return self.error(e.to_string(), cx),
        };
        let (reference, name) = match target {
            RunTarget::Task(reference) => (Some(reference), reference),
            RunTarget::Project(key) => (None, key),
        };
        let id = match started {
            Started::Background => return self.notice(format!("Started {bin} for {name}"), cx),
            Started::External => {
                let app = self.config.gui.terminal_app.label();
                return self.notice(format!("Started {bin} for {name} in {app}"), cx);
            }
            Started::Talk(session) => self.talk_of_session(session, cx),
            Started::Terminal(job) => self.start_job(job, cx),
        };
        // `start_job` shows its error.
        let Some(id) = id else { return };
        match reference {
            Some(reference) => self.show_task_terminal(reference, id, window, cx),
            None => self.show_terminal(id, window, cx),
        }
    }

    /// Runs the program of an agent in a new terminal. Returns its ID.
    pub(in crate::app) fn start_job(&mut self, job: TerminalJob, cx: &mut Context<Self>) -> Option<u64> {
        let agent = (job.project.clone(), job.reference.clone());
        let id = self.start_terminal(job.title.clone(), &job.folder, Some(job.program.clone()), Some(agent), cx);
        match id.and_then(|id| self.terminal(id, cx)) {
            // Only a terminal of "Run agent" has a saved conversation.
            Some(t) if job.reference.is_some() => {
                t.update(cx, |t, _| (t.conversation, t.member) = (job.conversation, job.member));
            }
            Some(_) => {}
            None => job.failed(&mut self.svc),
        }
        id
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
        let config = self.config.clone();
        let id = match self.try_write(cx, |svc| Launcher::new(&config)?.resume(svc, reference)) {
            Ok(Some(Started::Talk(session))) => self.talk_of_session(session, cx),
            Ok(Some(Started::Terminal(job))) => self.start_job(job, cx),
            Ok(_) => None,
            Err(e) => return self.error(e.to_string(), cx),
        };
        if let Some(id) = id {
            self.show_task_terminal(reference, id, window, cx);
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
            ("open outside Kartaro", None)
        } else if s.session.is_empty() {
            ("cannot continue: conversation not found", None)
        } else {
            let go = cx.listener(move |this, _, window, cx| this.continue_agent(&reference, window, cx));
            let tip = "Open the conversation with the agent again, in Kartaro";
            ("ended", Some(Button::new("agent-continue").label("Continue").tooltip(tip).on_click(go)))
        };
        let text = format!("{state} · started {} ago", age(s.created_at, now()));
        let row = h_flex()
            .gap_2()
            .text_sm()
            .child(Icon::new(Lucide::Bot).small().text_color(cx.theme().muted_foreground))
            .child(self.names().agent(&s.agent, s.member))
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
