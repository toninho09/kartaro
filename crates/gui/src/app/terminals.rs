//! The terminals of the Kartaro window (G-87): start, show, rename and close a terminal, the
//! sidebar items with the state of each terminal (G-88), the header and the confirmation at quit.
//! Doc: docs/gui/agents/workflow.md

use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    Animation, AnimationExt, AnyElement, ClickEvent, Context, ElementId, Entity, FontWeight, Transformation, Window,
    bounce, div, ease_in_out, percentage,
};
use gpui_component::WindowExt;
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::Input;
use gpui_component::menu::{ContextMenuExt, DropdownMenu, PopupMenuItem};
use gpui_component::tab::{Tab, TabBar};
use gpui_component::{ActiveTheme, Disableable, Icon, IconName, Sizable, h_flex, v_flex};
use kartaro_core::Status;
use kartaro_core::journal::{self, OrLog};
use kartaro_core::platform;
use kartaro_core::{AgentChoice, AgentSession, SessionOwner};

use super::detail::RunTarget;
use super::dialogs::DialogSpec;
use super::palette::Cmd;
use super::plan::PlanTab;
use super::{KartaroApp, Scope, tooltip_text};
use crate::terminal::{self, TerminalEvent, TerminalSession};
use crate::theme;
use crate::theme::px;

/// The width of the terminal dialogs.
const DIALOG_W: f32 = 400.;
/// The longest wait for the processes of a plan terminal that the app closes (P-40).
const PLAN_STOP_LIMIT: Duration = Duration::from_secs(10);

/// The tab of the right panel of the task dialog (G-90): the code or a terminal of the task.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum DetailTab {
    #[default]
    Code,
    Terminal(u64),
}

/// The action that waits for the answer of the confirmation dialog.
#[derive(Clone, Copy)]
pub(super) enum TerminalConfirm {
    /// Quit Kartaro and stop the running terminals.
    Quit,
    /// Close the terminal with this ID and stop its process.
    Close(u64),
}

/// A new ID for a terminal or a conversation. A terminal can go to another window (G-158), so all the
/// windows use one counter.
pub(super) fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// A terminal or a conversation that needs the human.
pub(crate) struct Bell {
    pub id: u64,
    pub title: String,
    /// The key of its project.
    pub home: Option<String>,
}

impl KartaroApp {
    /// Opens a terminal with the login shell. It starts in the repo folder of the current
    /// project, else in the home folder.
    pub(super) fn new_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let home = self.project().map(|p| p.key.clone());
        let repo = home.as_ref().and_then(|key| self.svc.repo_path(key).or_log("read.repo_path").flatten());
        let cwd = repo.unwrap_or_else(|| platform::user_home().unwrap_or_else(platform::root_dir));
        let (folder, folder_home) = (cwd.clone(), home.clone());
        // The main window has the terminals (G-158).
        if self.in_main(cx, move |app, window, cx| app.new_terminal_in(&folder, folder_home, window, cx)) {
            return;
        }
        self.new_terminal_in(&cwd, home, window, cx);
    }

    fn new_terminal_in(&mut self, cwd: &Path, home: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let title = cwd.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Terminal".into());
        if let Some(id) = self.start_terminal(title, cwd, None, None, cx) {
            if let Some(session) = self.terminal(id, cx) {
                session.update(cx, |s, _| s.home = home);
            }
            self.show_terminal(id, window, cx);
        }
    }

    /// Starts `program` (the login shell when `None`) in a new terminal. Returns its ID.
    /// `agent` is the project key and the task reference of a "Run agent" (G-91). The caller
    /// shows the terminal.
    pub(super) fn start_terminal(
        &mut self,
        title: String,
        cwd: &Path,
        program: Option<(String, Vec<String>)>,
        agent: Option<(String, Option<String>)>,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        let id = next_id();
        let started = match terminal::start(id, title, cwd, program) {
            Ok(started) => started,
            Err(e) => {
                self.error(format!("cannot start the terminal: {e}"), cx);
                return None;
            }
        };
        let session = cx.new(|cx| {
            let mut session = TerminalSession::new(started, cx);
            if let Some((project, reference)) = agent {
                session.home = Some(project.clone());
                session.project = Some(project);
                session.reference = reference;
            }
            session
        });
        self.watch_terminal(&session, cx);
        self.terminals.push(session);
        self.reload_terminal_tasks(cx);
        Some(id)
    }

    /// A change of state updates the sidebar, "Waiting for me" and the Dock badge (G-88).
    /// The subscription ends with the session or with the window.
    pub(super) fn watch_terminal(&self, session: &Entity<TerminalSession>, cx: &mut Context<Self>) {
        cx.subscribe(session, |this, _, _: &TerminalEvent, cx| {
            this.update_menubar(cx);
            this.fail_stopped_plans(cx);
            cx.notify();
        })
        .detach();
    }

    /// Reads the status of the tasks of the terminals of "Run agent" (G-88). `reload_counts`
    /// calls it, so the render reads no SQL.
    pub(super) fn reload_terminal_tasks(&mut self, cx: &gpui::App) {
        let now = kartaro_core::now();
        let refs: Vec<String> = self.terminals.iter().filter_map(|t| t.read(cx).reference.clone()).collect();
        self.terminal_tasks.clear();
        for reference in refs {
            if let Some(t) = journal::found("read.task", self.svc.task(&reference)) {
                let expired = t.lease_at.is_some_and(|l| kartaro_core::lease_expired(l, now));
                self.terminal_tasks.insert(reference, (t.status, expired, t.title));
            }
        }
    }

    /// The state of a terminal for the sidebar, the header and "Waiting for me" (G-88).
    pub(super) fn terminal_state(&self, s: &TerminalSession, cx: &gpui::App) -> TerminalState {
        let task = s.reference.as_ref().and_then(|r| self.terminal_tasks.get(r));
        if let Some(code) = s.exit_code {
            TerminalState::Exited(code)
        } else if task.is_some_and(|(status, ..)| *status == Status::AwaitingHuman) {
            TerminalState::Asks
        } else if s.bell {
            TerminalState::Bell
        } else if s.working(cx) {
            TerminalState::Working
        } else {
            TerminalState::Idle
        }
    }

    /// The terminals that rang the bell: their ID and name. A terminal whose task asks a
    /// question is not in the list: "Waiting for me" and the badge count the question (G-88).
    /// The terminals of all the projects that need the human: the ID, the name and the project key.
    pub(crate) fn bell_terminals(&self, cx: &gpui::App) -> Vec<Bell> {
        self.terminals
            .iter()
            .map(|t| t.read(cx))
            .filter(|s| self.terminal_state(s, cx) == TerminalState::Bell)
            .map(|s| Bell { id: s.id, title: s.title.to_string(), home: s.home.clone() })
            .chain(self.talks.iter().map(|t| t.read(cx)).filter(|t| t.needs_human()).map(|t| Bell {
                id: t.id,
                title: t.title.clone(),
                home: t.project.clone(),
            }))
            .collect()
    }

    /// The bells of "Waiting for me". The item of a plan already shows the question of its agent.
    pub(super) fn listed_bells(&self, cx: &gpui::App) -> Vec<Bell> {
        let mut bells = self.bell_terminals(cx);
        bells.retain(|b| {
            let plan = self.talk(b.id, cx).and_then(|t| t.read(cx).plan_of_question());
            plan.is_none_or(|id| !self.plan_asks.contains_key(&id))
        });
        bells
    }

    /// `true` when the sidebar and "Waiting for me" list a terminal of the project `home` (G-159).
    fn lists_terminal(&self, home: Option<&str>) -> bool {
        self.project().is_none_or(|p| Some(p.key.as_str()) == home)
    }

    /// Goes to the project of the terminal `id`, when the window shows a different project (G-159).
    fn show_home(&mut self, id: u64, cx: &mut Context<Self>) {
        let home = match (self.terminal(id, cx), self.talk(id, cx)) {
            (Some(session), _) => session.read(cx).home.clone(),
            (_, Some(talk)) => talk.read(cx).project.clone(),
            _ => return,
        };
        if self.lists_terminal(home.as_deref()) {
            return;
        }
        match self.projects.iter().find(|p| Some(&p.key) == home.as_ref()).map(|p| p.id) {
            Some(id) => self.open_view(Scope::Project(id), cx),
            None => self.open_all_projects(cx),
        }
    }

    /// Shows the terminal `id` in the main area and gives it the focus.
    pub(crate) fn show_terminal(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.ask_leave_team(move |this, window, cx| this.show_terminal(id, window, cx), window, cx) {
            return;
        }
        self.show_home(id, cx);
        if let Some(talk) = self.talk(id, cx) {
            return self.show_talk(&talk, window, cx);
        }
        let Some(session) = self.terminal(id, cx) else { return };
        // The terminal of an open plan shows on the page of the plan (G-113).
        if let Some(plan) = session.read(cx).plan.filter(|id| self.plans.iter().any(|p| p.id == *id)) {
            return self.open_plan(plan, PlanTab::Agent, window, cx);
        }
        self.close_plan_page(cx);
        // A dialog that stays open (for example "Discard changes?") keeps the focus.
        if !window.has_active_dialog(cx) {
            session.read(cx).focus_handle().clone().focus(window, cx);
        }
        self.terminal_open = Some(id);
        self.sync_terminal_visible(cx);
        cx.notify();
    }

    /// Shows the board again in the main area, in place of a terminal, a plan or a tab of the project.
    pub(super) fn hide_terminal(&mut self, cx: &mut Context<Self>) {
        self.terminal_open = None;
        self.plans_view = None;
        self.leave_schedules();
        self.leave_costs();
        self.leave_team();
        self.leave_chats();
        self.close_plan_page(cx);
        self.sync_terminal_visible(cx);
    }

    /// The terminal or the conversation in the main area, also on the page of a plan or on "Conversations".
    pub(super) fn main_terminal(&self, cx: &gpui::App) -> Option<u64> {
        self.terminal_open.or(self.plan_terminal(cx)).or(self.chat_talk(cx))
    }

    /// Sets `visible` of each terminal: the main area or the task dialog shows it (G-88, G-90).
    pub(super) fn sync_terminal_visible(&mut self, cx: &mut Context<Self>) {
        let (main, dialog) = (self.main_terminal(cx), self.dialog_terminal(cx));
        self.sync_talks_visible(main, dialog, cx);
        for t in &self.terminals {
            t.update(cx, |s, cx| {
                let shown = main == Some(s.id) || dialog == Some(s.id);
                s.set_visible(shown, cx)
            });
        }
        self.see_chat(cx);
    }

    /// The terminals of the task in the task dialog (G-90).
    fn task_terminals(&self, cx: &gpui::App) -> Vec<Entity<TerminalSession>> {
        let Some(reference) = self.detail.as_ref().map(|d| d.task.reference.clone()) else { return Vec::new() };
        self.terminals.iter().filter(|t| t.read(cx).reference.as_deref() == Some(reference.as_str())).cloned().collect()
    }

    /// `true` when the task in the task dialog has a terminal (G-90).
    pub(super) fn task_has_terminals(&self, cx: &gpui::App) -> bool {
        !self.task_terminals(cx).is_empty() || !self.task_talks(cx).is_empty()
    }

    /// The tab that the right panel of the task dialog shows (G-90): the chosen tab when it
    /// still exists, else the code, else the first terminal of the task.
    fn current_detail_tab(&self, cx: &gpui::App) -> Option<DetailTab> {
        let terminals = self.task_terminals(cx).into_iter().map(|t| t.read(cx).id);
        let terminals: Vec<u64> = terminals.chain(self.task_talks(cx).iter().map(|t| t.read(cx).id)).collect();
        if let DetailTab::Terminal(id) = self.detail_tab
            && terminals.contains(&id)
        {
            return Some(self.detail_tab);
        }
        if self.code.is_some() {
            return Some(DetailTab::Code);
        }
        terminals.first().map(|id| DetailTab::Terminal(*id))
    }

    /// The terminal that the task dialog shows, when the dialog is open and shows a terminal tab.
    pub(super) fn dialog_terminal(&self, cx: &gpui::App) -> Option<u64> {
        if !self.panel_visible(cx) {
            return None;
        }
        match self.current_detail_tab(cx) {
            Some(DetailTab::Terminal(id)) => Some(id),
            _ => None,
        }
    }

    /// Shows the terminal `id` in the right panel of the task dialog and gives it the focus (G-90).
    pub(super) fn show_detail_terminal(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.detail_tab = DetailTab::Terminal(id);
        self.code_hidden = false;
        if let Some(session) = self.terminal(id, cx) {
            session.read(cx).focus_handle().clone().focus(window, cx);
        } else {
            self.focus_talk(id, cx);
        }
        self.sync_terminal_visible(cx);
        cx.notify();
    }

    /// Shows a tab of the right panel of the task dialog (G-90).
    fn select_detail_tab(&mut self, tab: DetailTab, window: &mut Window, cx: &mut Context<Self>) {
        match tab {
            DetailTab::Terminal(id) => self.show_detail_terminal(id, window, cx),
            DetailTab::Code => {
                self.detail_tab = DetailTab::Code;
                self.sync_terminal_visible(cx);
                self.task_focus.focus(window, cx);
                cx.notify();
            }
        }
    }

    pub(super) fn terminal(&self, id: u64, cx: &gpui::App) -> Option<Entity<TerminalSession>> {
        self.terminals.iter().find(|t| t.read(cx).id == id).cloned()
    }

    /// The number of terminals with a running process.
    pub(crate) fn running_terminals(&self, cx: &gpui::App) -> usize {
        self.terminals.iter().filter(|t| t.read(cx).running()).count()
    }

    /// Closes the terminal `id`. A running process needs a confirmation first.
    pub(super) fn close_terminal(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        match self.terminal(id, cx) {
            Some(t) if t.read(cx).running() => self.open_terminal_confirm(TerminalConfirm::Close(id), window, cx),
            Some(_) => self.remove_terminal(id, window, cx),
            None => {}
        }
    }

    /// Stops the process of the terminal `id` and removes the terminal. The board shows again
    /// when the terminal was open.
    fn remove_terminal(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let shown = self.terminal_open == Some(id);
        self.stop_terminal(id, cx);
        if shown && !window.has_active_dialog(cx) {
            self.focus_main(window, cx);
        }
    }

    /// Closes the terminal of an open conversation, so that a new run can continue it (P-61).
    pub(super) fn close_conversation(&mut self, s: &AgentSession, cx: &mut Context<Self>) {
        let found = self.terminals.iter().map(|t| t.read(cx)).find(|t| match s.owner {
            SessionOwner::Run(run) => t.run == Some(run),
            _ => t.conversation == Some(s.id),
        });
        if let Some(id) = found.map(|t| t.id) {
            self.stop_terminal(id, cx);
        }
    }

    /// Closes the terminals of the workflow runs that are done (G-140). A terminal that shows,
    /// works or waits for an answer stays. The bell does not keep it: some CLIs ring at each end of a turn.
    pub(super) fn close_finished_terminals(&mut self, cx: &mut Context<Self>) {
        if !self.config.gui.close_finished_terminals {
            return;
        }
        let quiet =
            self.terminals.iter().map(|t| t.read(cx)).filter(|t| {
                !t.visible() && !matches!(self.terminal_state(t, cx), TerminalState::Asks) && !t.working(cx)
            });
        let runs: Vec<(u64, i64)> = quiet.filter_map(|t| Some((t.id, t.run?))).collect();
        for (id, run) in runs {
            let run = journal::found("read.run", self.svc.run(run));
            if run.is_some_and(|run| run.terminal_finished(kartaro_core::now())) {
                self.stop_terminal(id, cx);
            }
        }
    }

    /// `remove_terminal` without the focus.
    pub(super) fn stop_terminal(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(pos) = self.terminals.iter().position(|t| t.read(cx).id == id) else { return };
        let session = self.terminals.remove(pos);
        let (ended, conversation, plan, pid) = session.update(cx, |s, _| (s.shutdown(), s.conversation, s.plan, s.pid));
        // A plan terminal that still runs saves its use only after the end of all its processes
        // (P-40). A terminal whose process ended by itself reads the use now, as before.
        if let Some(id) = conversation {
            // The closed script cannot save the end. The dispatcher tries again after an error.
            std::thread::spawn(move || {
                if let Some(ended) = ended {
                    let _ = ended.join();
                }
                let saved = kartaro_core::Service::open(&kartaro_core::db::default_db_path())
                    .and_then(|mut svc| kartaro_core::session::end(&mut svc, id));
                if let Err(e) = saved {
                    eprintln!("kartaro: cannot save the end of the conversation: {e}");
                }
            });
        } else if let (Some(plan), Some(ended)) = (plan, ended) {
            self.wait_plan_end(plan, ended, pid, cx);
        }
        self.fail_stopped_plans(cx);
        if self.terminal_open == Some(id) {
            self.hide_terminal(cx);
        }
        self.sync_terminal_visible(cx);
        cx.notify();
    }

    /// Waits in the background for the end of the processes of the terminal of the plan `id`,
    /// then marks the plan as stopped. The GUI thread never waits (P-40).
    fn wait_plan_end(&mut self, id: i64, ended: JoinHandle<()>, pid: Option<u32>, cx: &mut Context<Self>) {
        plan_wait_starts(&mut self.plan_finishing, id);
        let (tx, done) = async_channel::bounded::<()>(1);
        std::thread::spawn(move || {
            let _ = ended.join();
            if let Some(pid) = pid {
                kartaro_core::run::wait_tree(pid, PLAN_STOP_LIMIT);
            }
            let _ = tx.send_blocking(());
        });
        cx.spawn(async move |_, cx| {
            if done.recv().await.is_err() {
                return;
            }
            super::windows::update_main(cx, |this, cx| {
                plan_wait_ends(&mut this.plan_finishing, id);
                this.fail_stopped_plans(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// `true` when a terminal runs (G-87) or a text is not saved (G-171).
    pub(super) fn asks_before_quit(&self, cx: &gpui::App) -> bool {
        self.running_terminals(cx) > 0 || self.any_unsaved_text(cx)
    }

    /// The question of `windows::quit`.
    pub(super) fn ask_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_terminal_confirm(TerminalConfirm::Quit, window, cx);
    }

    /// Stops all terminals. The quit hook waits for the returned threads.
    pub(crate) fn shutdown_terminals(&mut self, cx: &mut Context<Self>) -> Vec<JoinHandle<()>> {
        self.save_plan_page(cx);
        self.terminals.drain(..).filter_map(|t| t.update(cx, |s, _| s.shutdown())).collect()
    }

    /// The question opens over the open dialog, so a text in edit stays after "Cancel".
    fn open_terminal_confirm(&mut self, action: TerminalConfirm, window: &mut Window, cx: &mut Context<Self>) {
        // cmd-q again while the question is open.
        if self.quit_asked.upgrade().is_some() && matches!(action, TerminalConfirm::Quit) {
            return;
        }
        let (heading, note, button) = match action {
            TerminalConfirm::Quit => {
                let mut notes = Vec::new();
                match self.running_terminals(cx) {
                    0 => {}
                    1 => notes.push("1 terminal is running. Its process stops.".to_string()),
                    n => notes.push(format!("{n} terminals are running. Their processes stop.")),
                }
                if self.any_unsaved_text(cx) {
                    notes.push("Kartaro has text that is not saved.".into());
                }
                ("Quit Kartaro?", notes.join(" "), "Quit")
            }
            TerminalConfirm::Close(_) => {
                ("Close the terminal?", "Its process is running. The process stops.".to_string(), "Close")
            }
        };
        // The dialog owns the closure, so the mark ends with the dialog.
        let open = Rc::new(());
        if matches!(action, TerminalConfirm::Quit) {
            self.quit_asked = Rc::downgrade(&open);
        }
        let run = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            let _open = open;
            match action {
                TerminalConfirm::Quit => cx.quit(),
                TerminalConfirm::Close(id) => this.remove_terminal(id, window, cx),
            }
        };
        self.ask_delete(heading, note, button, run, window, cx);
    }

    pub(super) fn open_rename_terminal(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.terminal(id, cx) else { return };
        let title = session.read(cx).title.to_string();
        self.terminal_rename = Some(id);
        self.terminal_name_input.update(cx, |s, cx| {
            s.set_value(title, window, cx);
            s.focus(window, cx);
        });
        let spec = DialogSpec {
            width: DIALOG_W,
            title: |_, _, _| div().child("Rename terminal").into_any_element(),
            body: |app, _, cx| app.render_rename_terminal(cx),
            footer: None,
        };
        self.open_dialog(spec, window, cx);
    }

    fn render_rename_terminal(&self, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .gap_3()
            .py_1()
            .child(div().text_sm().child("Name"))
            .child(Input::new(&self.terminal_name_input))
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("terminal-rename-cancel")
                            .label("Cancel")
                            .ghost()
                            .small()
                            .on_click(cx.listener(|_, _, window, cx| window.close_dialog(cx))),
                    )
                    .child(
                        Button::new("terminal-rename-save")
                            .label("Save")
                            .primary()
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.save_terminal_name(window, cx))),
                    ),
            )
            .into_any_element()
    }

    fn save_terminal_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.terminal_name_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        if let Some(session) = self.terminal_rename.and_then(|id| self.terminal(id, cx)) {
            session.update(cx, |s, _| s.title = name.into());
        }
        window.close_dialog(cx);
        cx.notify();
    }

    /// The sidebar items of the terminals: the state icon, the name, a dot for unseen output,
    /// the status of the task of a "Run agent", and a tooltip with the state (G-88).
    pub(super) fn render_terminal_items(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let muted = cx.theme().muted_foreground;
        let weak = cx.entity().downgrade();
        let mut items = Vec::new();
        for session in &self.terminals {
            let s = session.read(cx);
            if !self.lists_terminal(s.home.as_deref()) {
                continue;
            }
            let (id, title) = (s.id, s.title.to_string());
            let state = self.terminal_state(s, cx);
            let open = self.main_terminal(cx) == Some(id);
            let unseen = s.unseen() && !open && s.running();
            let task = s.reference.as_ref().and_then(|r| self.terminal_tasks.get(r));
            let tooltip = self.terminal_tooltip(s, state);
            let mark = state_icon(state, ("terminal-state", id), cx);
            let task_mark = task.map(|(status, expired, _)| {
                if *expired && *status == Status::Doing {
                    Icon::new(gpui_kit_assets::IconName::Clock).xsmall().text_color(cx.theme().warning)
                } else {
                    theme::status_icon(*status, cx).xsmall()
                }
            });
            // The terminal shows the mark of its project (G-91).
            // In a project, all the terminals are of that project (G-159).
            let own = s.home.as_ref().filter(|_| self.current.is_none());
            let project = own.and_then(|k| self.projects.iter().find(|p| &p.key == k));
            let project_mark = project.map(|p| {
                div()
                    .id(("terminal-project", id))
                    .child(super::sidebar::project_mark(p, 16.))
                    .tooltip(tooltip_text(p.name.clone()))
            });
            let accent = theme::hex(theme::ACCENT);
            let (rename_app, close_app) = (weak.clone(), weak.clone());
            let item =
                super::sidebar::nav_item(("terminal-item", id).into(), mark, title, None, open, Cmd::Terminal(id), cx)
                    .when(unseen, |d| d.child(div().size(px(6.)).flex_none().rounded_full().bg(accent)))
                    .children(project_mark)
                    .children(task_mark)
                    .when(matches!(state, TerminalState::Exited(_)), |d| {
                        d.child(div().text_xs().text_color(muted).child("exited"))
                    })
                    .tooltip(tooltip_text(tooltip))
                    .context_menu(move |menu, _, _| {
                        let (rename_app, close_app) = (rename_app.clone(), close_app.clone());
                        menu.item(PopupMenuItem::new("Rename…").on_click(move |_, window, cx| {
                            let _ = rename_app.update(cx, |this, cx| this.open_rename_terminal(id, window, cx));
                        }))
                        .item(PopupMenuItem::new("Close").on_click(move |_, window, cx| {
                            let _ = close_app.update(cx, |this, cx| this.close_terminal(id, window, cx));
                        }))
                    });
            items.push(item.into_any_element());
        }
        for talk in &self.talks {
            let t = talk.read(cx);
            // The conversations with no card are on their own page (G-160).
            if t.chat() || !self.lists_terminal(t.project.as_deref()) {
                continue;
            }
            let (id, state) = (t.id, t.state());
            let (title, tip) = (t.title.clone(), t.state_text());
            let project = t.project.clone().filter(|_| self.current.is_none());
            let open = self.main_terminal(cx) == Some(id);
            let mark = state_icon(state, ("talk-state", id), cx);
            let project = project.and_then(|k| self.projects.iter().find(|p| p.key == k));
            let project_mark = project.map(|p| super::sidebar::project_mark(p, 16.));
            let item =
                super::sidebar::nav_item(("talk-item", id).into(), mark, title, None, open, Cmd::Terminal(id), cx);
            let item = item.children(project_mark).tooltip(tooltip_text(tip));
            items.push(item.into_any_element());
        }
        items
    }

    /// The text of the state, the status of the task and the title of the program.
    fn terminal_tooltip(&self, s: &TerminalSession, state: TerminalState) -> String {
        let mut parts = vec![match state {
            TerminalState::Exited(code) => format!("The process ended (exit {code})"),
            TerminalState::Asks => "Waits for your answer".to_string(),
            TerminalState::Bell => "Needs you (bell)".to_string(),
            TerminalState::Working => "Working".to_string(),
            TerminalState::Idle => "Idle".to_string(),
        }];
        if let Some(r) = &s.reference
            && let Some((status, expired, _)) = self.terminal_tasks.get(r)
        {
            let lease = if *expired { ", no signal for 2 h" } else { "" };
            parts.push(format!("{r}: {}{lease}", status.as_str()));
        }
        parts.extend(s.program_title.clone());
        parts.join(" · ")
    }

    /// The items of "Waiting for me" for the terminals that rang the bell (G-88).
    pub(super) fn render_bell_items(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let theme = cx.theme();
        let (muted, border, card) = (theme.muted_foreground, theme.border, theme.background);
        self.listed_bells(cx)
            .into_iter()
            .filter(|b| self.lists_terminal(b.home.as_deref()))
            .map(|Bell { id, title, .. }| {
                h_flex()
                    .id(("bell-terminal", id))
                    .w_full()
                    .gap_3()
                    .px_4()
                    .py_3()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(border)
                    .bg(card)
                    .child(Icon::new(IconName::Bell).small().text_color(theme::question_color()))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_sm().font_weight(FontWeight::MEDIUM).truncate().child(title))
                            .child(div().text_xs().text_color(muted).child(
                                self.talk(id, cx).map_or("The terminal rang the bell.", |t| t.read(cx).state_text()),
                            )),
                    )
                    .child(Button::new(("bell-open", id)).label("Open").small().on_click(
                        cx.listener(move |this, _: &ClickEvent, window, cx| this.show_terminal(id, window, cx)),
                    ))
                    .into_any_element()
            })
            .collect()
    }

    /// The main area for the open terminal: a header with the name, the state and "Close", and
    /// the terminal. `None` when no terminal is open.
    pub(super) fn render_terminal_main(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let id = self.terminal_open?;
        let (header, view) = if let Some(talk) = self.talk(id, cx) {
            (self.talk_header(&talk, cx), talk.into_any_element())
        } else {
            let session = self.terminal(id, cx)?;
            (self.terminal_header(&session, "main", cx), session.into_any_element())
        };
        let header = super::title_bar(header).pl(px(14.)).pr(px(10.));
        // The task dialog draws this terminal now: a view draws in one place only (G-90).
        let body = if self.dialog_terminal(cx) == Some(id) {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("Shown in the task dialog")
                .into_any_element()
        } else {
            view
        };
        Some(
            v_flex()
                .flex_1()
                .h_full()
                .min_w_0()
                .child(header)
                .child(div().flex_1().min_h_0().child(body))
                .into_any_element(),
        )
    }

    /// The header row of a terminal: the state icon, the name, the state and "Close".
    /// `place` keeps the element IDs unique in the window.
    pub(super) fn terminal_header(
        &self,
        session: &Entity<TerminalSession>,
        place: &'static str,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let s = session.read(cx);
        let (id, title) = (s.id, s.title.clone());
        let state = self.terminal_tooltip(s, self.terminal_state(s, cx));
        let icon = state_icon(
            self.terminal_state(s, cx),
            ElementId::NamedInteger(format!("terminal-header-state-{place}").into(), id),
            cx,
        );
        let muted = cx.theme().muted_foreground;
        h_flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .child(icon)
            .child(div().flex_none().text_sm().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(div().min_w_0().truncate().text_xs().text_color(muted).child(state))
            .child(div().flex_1())
            .child(
                Button::new(ElementId::NamedInteger(format!("terminal-close-{place}").into(), id))
                    .label("Close")
                    .outline()
                    .small()
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.close_terminal(id, window, cx))),
            )
    }

    /// The header and the view of the terminal or the conversation `id` in the task dialog.
    fn dialog_view(&self, id: u64, cx: &mut Context<Self>) -> Option<(gpui::Div, AnyElement)> {
        if let Some(talk) = self.talk(id, cx) {
            return Some((self.talk_header(&talk, cx), talk.into_any_element()));
        }
        let session = self.terminal(id, cx)?;
        Some((self.terminal_header(&session, "dialog", cx), session.into_any_element()))
    }

    /// The right panel of the task dialog (G-90): the tabs (the code and each terminal of the
    /// task, and `+` to run an agent in Kartaro), then the code or the terminal.
    pub(super) fn render_detail_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(d) = self.detail.clone() else { return div().into_any_element() };
        let terminals = self.task_terminals(cx);
        let current = self.current_detail_tab(cx);
        let mut tabs = Vec::new();
        let mut items: Vec<Tab> = Vec::new();
        if self.code.is_some() {
            tabs.push(DetailTab::Code);
            items.push(Tab::new().label("Code").prefix(Icon::new(gpui_kit_assets::IconName::Code).xsmall()));
        }
        for t in &terminals {
            let s = t.read(cx);
            tabs.push(DetailTab::Terminal(s.id));
            let icon = state_icon(self.terminal_state(s, cx), ("detail-tab-state", s.id), cx);
            items.push(Tab::new().label(s.title.clone()).prefix(icon));
        }
        let talks = self.task_talks(cx);
        for t in &talks {
            let t = t.read(cx);
            tabs.push(DetailTab::Terminal(t.id));
            let icon = state_icon(t.state(), ("detail-tab-state", t.id), cx);
            items.push(Tab::new().label(t.title.clone()).prefix(icon));
        }
        let selected = tabs.iter().position(|t| Some(*t) == current).unwrap_or(0);
        let runnable = super::detail::can_run(&d.task);
        let (reference, weak, agents) = (d.task.reference.clone(), cx.entity().downgrade(), self.config.run_agents());
        let run = Button::new("detail-run-agent")
            .icon(IconName::Plus)
            .ghost()
            .xsmall()
            .disabled(!runnable || agents.is_empty())
            .tooltip("Run an agent in Kartaro")
            .dropdown_menu(move |mut menu, _, _| {
                for (bin, name) in &agents {
                    let (weak, reference, bin) = (weak.clone(), reference.clone(), bin.clone());
                    menu = menu.item(PopupMenuItem::new(name.clone()).on_click(move |_, window, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            let mode = this.config.run_mode(&AgentChoice::of(&bin), None);
                            this.run_agent(RunTarget::Task(&reference), &bin, mode, window, cx)
                        });
                    }));
                }
                menu
            });
        let click = cx.entity().downgrade();
        let tab_bar = TabBar::new("detail-tabs")
            .underline()
            .xsmall()
            .selected_index(selected)
            .children(items)
            .suffix(div().px_1().child(run))
            .on_click(move |ix: &usize, window, cx| {
                let Some(tab) = tabs.get(*ix).copied() else { return };
                let _ = click.update(cx, |this, cx| this.select_detail_tab(tab, window, cx));
            });
        let body = match current {
            Some(DetailTab::Terminal(id)) => match self.dialog_view(id, cx) {
                Some((header, view)) => {
                    let header = header.flex_none().px_3().py_1();
                    v_flex()
                        .size_full()
                        .border_1()
                        .border_color(cx.theme().border)
                        .rounded(cx.theme().radius_lg)
                        .overflow_hidden()
                        .child(header)
                        .child(div().flex_1().min_h_0().child(view))
                        .into_any_element()
                }
                None => div().into_any_element(),
            },
            Some(DetailTab::Code) => self.render_code(window, cx),
            None => div().into_any_element(),
        };
        v_flex()
            .size_full()
            .min_w_0()
            .gap_2()
            .child(tab_bar)
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }
}

/// The state of a terminal (G-88), from the most to the least important.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TerminalState {
    /// The process ended with this exit code.
    Exited(i32),
    /// The task of the run is in `awaiting_human`.
    Asks,
    /// The program rang the bell.
    Bell,
    /// Output in the last 5 s.
    Working,
    /// No output for 5 s.
    Idle,
}

/// The steps of an animated icon. Each step draws the window again, so an animation at the full frame
/// rate costs much more. The loader has 8 lines.
const STEPS: usize = 8;

/// The animated icon of a state (G-88): a green loader that turns while the terminal works, a
/// bell in the question color that pulses when the terminal needs the human, and a still
/// terminal icon when it is idle or ended. `id` must be unique in the window.
pub(super) fn state_icon(state: TerminalState, id: impl Into<ElementId>, cx: &gpui::App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let still =
        |color| Icon::new(gpui_kit_assets::IconName::SquareTerminal).small().text_color(color).into_any_element();
    match state {
        TerminalState::Working => Icon::new(gpui_kit_assets::IconName::LoaderCircle)
            .small()
            .text_color(theme::hex(theme::GREEN))
            .with_animation(
                id,
                Animation::new(Duration::from_secs(1)).repeat_synced().with_steps(STEPS),
                |icon, delta| icon.transform(Transformation::rotate(percentage(delta))),
            )
            .into_any_element(),
        TerminalState::Asks | TerminalState::Bell => Icon::new(IconName::Bell)
            .small()
            .text_color(theme::question_color())
            .with_animation(
                id,
                Animation::new(Duration::from_millis(1400))
                    .repeat_synced()
                    .with_steps(STEPS)
                    .with_easing(bounce(ease_in_out)),
                |icon, delta| icon.opacity(1. - delta * 0.6),
            )
            .into_any_element(),
        TerminalState::Idle => still(muted),
        TerminalState::Exited(_) => still(muted.opacity(0.5)),
    }
}

/// Adds one mark of a wait for the plan `id`. Each wait of a plan has its own mark (P-40).
fn plan_wait_starts(mark: &mut Vec<i64>, id: i64) {
    mark.push(id);
}

/// Removes one mark of the plan `id`. A wait of the same plan that still runs keeps its mark
/// (P-40).
fn plan_wait_ends(mark: &mut Vec<i64>, id: i64) {
    if let Some(pos) = mark.iter().position(|plan| *plan == id) {
        mark.swap_remove(pos);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_waits_of_one_plan_need_two_ends() {
        let mut mark = Vec::new();
        plan_wait_starts(&mut mark, 7);
        plan_wait_starts(&mut mark, 7);
        plan_wait_ends(&mut mark, 7);
        assert_eq!(mark, vec![7], "the wait that still runs keeps the mark");
        plan_wait_ends(&mut mark, 7);
        assert!(mark.is_empty());
        plan_wait_ends(&mut mark, 7);
    }

    #[test]
    fn the_end_of_one_wait_keeps_the_mark_of_another_plan() {
        let mut mark = Vec::new();
        plan_wait_starts(&mut mark, 1);
        plan_wait_starts(&mut mark, 2);
        plan_wait_ends(&mut mark, 1);
        assert_eq!(mark, vec![2]);
    }
}
