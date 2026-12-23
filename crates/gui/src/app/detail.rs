//! The task dialog and the "New card" dialog. Both use the same task fields.

use gpui::FontWeight;
use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClipboardEntry, ClipboardItem, Context, ElementId, ExternalPaths, KeyDownEvent, Pixels,
    SharedString, WeakEntity, Window, div, img,
};
use gpui_component::WindowExt;
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, Textarea};
use gpui_component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_component::resizable::{h_resizable, resizable_panel};
use gpui_component::switch::Switch;
use gpui_component::text::TextView;
use gpui_component::{ActiveTheme, Disableable, Icon, IconName, Sizable, h_flex, v_flex};
use kartaro_core::journal::OrLog;
use kartaro_core::{
    Actor, AgentChoice, Attachment, CommentKind, Error, HUMAN, SessionOwner, Status, Step, Task, TaskDetail,
    TaskUpdate, age, now, size_text,
};
use kartaro_core::{config, connect, run, session};

use super::dialogs::{PendingDiscard, TASK_W};
use crate::theme::px;

/// The smallest and the largest width of the task side of the split task dialog.
const TASK_MIN_W: f32 = 420.;
const TASK_MAX_W: f32 = 900.;
/// The smallest width of the code and terminal side of the split task dialog.
const PANEL_MIN_W: f32 = 360.;
use super::{KartaroApp, avatar, copy, owner_chip, priority_bars, question, section_label, tooltip_text};
use crate::theme;
use gpui_kit_assets::IconName as Lucide;

const LABEL_W: f32 = 108.;

/// The text field that receives the Markdown of a new attachment (P-19).
#[derive(Clone, Copy)]
pub(super) enum PasteTarget {
    Description,
    Reply,
}

/// `true` when the clipboard has an image or file paths.
fn has_file_payload(item: &ClipboardItem) -> bool {
    item.entries().iter().any(|entry| match entry {
        ClipboardEntry::Image(_) => true,
        ClipboardEntry::ExternalPaths(paths) => !paths.paths().is_empty(),
        ClipboardEntry::String(_) => false,
    })
}

/// The Markdown reference of an attachment: an image or a link.
fn attachment_markdown(a: &Attachment) -> String {
    if a.mime.starts_with("image/") {
        format!("![{}]({})", a.name, a.file)
    } else {
        format!("[{}]({})", a.name, a.file)
    }
}

/// Runs when the user selects a value in a property menu.
pub(super) type OnPick<T> = fn(&mut KartaroApp, T, &mut Context<KartaroApp>);

/// The values loaded into the task dialog fields. The close guard compares the fields with these.
#[derive(Clone, PartialEq)]
pub(super) struct DetailBaseline {
    pub(super) title: String,
    pub(super) description: String,
    pub(super) tags: String,
    pub(super) waits: String,
    pub(super) parent: String,
    pub(super) steps: Vec<Step>,
}

impl KartaroApp {
    // ------------------------------------------------------------ task dialog

    pub(super) fn render_detail_title(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(t) = self.detail.as_ref().map(|d| &d.task) else { return div().into_any_element() };
        let reference = t.reference.clone();
        let status = t.status;
        // The reference has the key, so the name comes after it. An archived project has only the key here.
        let project = self.projects.iter().find(|p| p.key == t.project).map_or(&t.project, |p| &p.name).clone();
        let weak = cx.entity().downgrade();
        let prompts = self.task_prompts(&reference);
        let menu_reference = reference.clone();
        let runnable = can_run(t);
        let more = Button::new("detail-more").icon(IconName::Ellipsis).ghost().xsmall().tooltip("More").dropdown_menu(
            move |menu, window, cx| {
                fill_task_menu(menu, menu_reference.clone(), prompts.clone(), runnable, weak.clone(), window, cx)
            },
        );
        let code = self.code_toggle(cx);
        let mono = cx.theme().mono_font_family.clone();
        let muted = cx.theme().muted_foreground;
        h_flex()
            .gap_2()
            .text_sm()
            // The dialog draws its close button in the top right corner. This
            // padding keeps the "More" button clear of it (G-55).
            .pr(px(28.))
            .child(status_pill(status, cx))
            .child(div().font_weight(FontWeight::MEDIUM).font_family(mono).child(reference))
            .child(div().text_color(muted).child(project))
            .child(div().flex_1())
            .children(code)
            .child(more)
            .into_any_element()
    }

    /// Copies the text `text` to the clipboard and shows the "Copied" toast (G-38, G-68).
    fn copy_text(&mut self, text: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
        self.notice("Copied", cx);
    }

    /// Copies the task `reference` as Markdown (G-38).
    fn copy_markdown_of(&mut self, reference: &str, cx: &mut Context<Self>) {
        match self.svc.task_detail(reference) {
            Ok(d) => {
                let text = copy::task_markdown(&d);
                self.copy_text(&text, cx);
            }
            Err(e) => self.error(e.to_string(), cx),
        }
    }

    /// The "Copy prompt for" prompts of the task `reference`, one per agent (G-46). It reads the
    /// agent names of the last reload: a card calls it at each render.
    pub(super) fn task_prompts(&self, reference: &str) -> Vec<(String, String)> {
        self.agent_names
            .iter()
            .map(|agent| {
                let text = config::fill_prompt(&self.config.prompt_for(agent), reference);
                (agent.clone(), text)
            })
            .collect()
    }

    /// Starts the agent CLI `bin` for a task or a project (G-86, G-91). The command runs in the
    /// repo folder of the project. A task run gets the prompt of the task; a project run gets no
    /// prompt and has no headless mode. A headless run adds a start line to the work log. A
    /// Kartaro run opens a terminal in the window (G-87): a task run in the task dialog (G-90),
    /// a project run in the main area.
    pub(super) fn run_agent(
        &mut self,
        target: RunTarget,
        bin: &str,
        mode: config::RunMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (project, reference, task) = match target {
            RunTarget::Task(reference) => match self.svc.task(reference) {
                Ok(t) => (t.project, Some(reference), Some(t.id)),
                Err(e) => return self.error(e.to_string(), cx),
            },
            RunTarget::Project(key) => (key.to_string(), None, None),
        };
        let repo = match self.svc.repo_path(&project) {
            Ok(Some(repo)) => repo,
            Ok(None) => return self.error("Link the repository folder first", cx),
            Err(e) => return self.error(e.to_string(), cx),
        };
        // The name of the run: the task reference, else the project key.
        let name = reference.unwrap_or(&project);
        let exe = connect::kartaro_exe().unwrap_or_else(|_| "kartaro".into());
        // The defaults of the CLI (P-44).
        let choice = self.config.resolve(AgentChoice::of(bin), mode);
        let template = self.config.command_for(bin, mode);
        let template = match session::with_choice(&template, &choice) {
            Ok(template) => template,
            Err(e) => return self.error(e.to_string(), cx),
        };
        let prompt = reference.map(|r| config::fill_prompt(&self.config.prompt_for(bin), r)).unwrap_or_default();
        let runs = kartaro_core::db::home_dir().join("runs");
        // The task can continue this conversation later (P-45).
        let (template, saved) = match task.map(SessionOwner::Task) {
            None => (template, None),
            Some(owner) => {
                let command = session::prepare(&mut self.svc, owner, bin, &template, mode, &repo, false);
                match command.and_then(|c| Ok((c, self.svc.last_session(owner)?.map(|s| s.id)))) {
                    Ok(prepared) => prepared,
                    Err(e) => return self.error(e.to_string(), cx),
                }
            }
        };
        let request = run::RunRequest {
            reference: name,
            bin,
            mode,
            template: &template,
            prompt: &prompt,
            repo: &repo,
            runs: &runs,
            exe: &exe,
            terminal: self.config.gui.terminal_app,
            session: saved,
        };
        match run::start(&request) {
            Ok(started) if mode == config::RunMode::Kartaro => {
                let program = kartaro_core::platform::script_program(&started.script);
                let title = format!("{bin} {name}");
                let agent = (project.clone(), reference.map(str::to_string));
                let Some(id) = self.start_terminal(title, &repo, Some(program), Some(agent), cx) else {
                    if let Some(Err(e)) = saved.map(|id| session::end(&mut self.svc, id)) {
                        eprintln!("kartaro: cannot save the end of the conversation: {e}");
                    }
                    return;
                };
                self.set_terminal_conversation(id, saved, cx);
                match reference {
                    Some(reference) => self.show_task_terminal(reference, id, window, cx),
                    None => self.show_terminal(id, window, cx),
                }
            }
            Ok(started) => match (started.log, reference) {
                (Some(log), Some(reference)) => {
                    let line = format!("run of {bin} started (headless), log: {}", log.display());
                    if self.write(cx, |svc| svc.add_log(&Actor::Human, reference, &line)) {
                        self.notice(format!("Started {bin} for {reference}"), cx);
                    }
                }
                _ => self.notice(format!("Started {bin} for {name} in {}", self.config.gui.terminal_app.label()), cx),
            },
            Err(e) => {
                if let Some(Err(e)) = saved.map(|id| session::end(&mut self.svc, id)) {
                    eprintln!("kartaro: cannot save the end of the conversation: {e}");
                }
                self.error(e.to_string(), cx)
            }
        }
    }

    /// Shows the terminal `id` in a tab of the task dialog (G-90). Opens the dialog first when it
    /// does not show this task.
    fn show_task_terminal(&mut self, reference: &str, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        // The conversation runs now, so "Continue" must go (P-45).
        self.reload(cx);
        self.detail_tab = super::terminals::DetailTab::Terminal(id);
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
        let choice = self.config.resolve(AgentChoice::of(&s.agent), mode);
        let template = session::with_choice(&self.config.command_for(&s.agent, mode), &choice)?;
        let template = session::continue_task(&mut self.svc, &s, &template)?;
        let request = run::RunRequest {
            reference,
            bin: &s.agent,
            mode,
            template: &template,
            prompt: "",
            repo: &s.folder,
            runs: &kartaro_core::db::home_dir().join("runs"),
            exe: &connect::kartaro_exe().unwrap_or_else(|_| "kartaro".into()),
            terminal: self.config.gui.terminal_app,
            session: Some(s.id),
        };
        let started = run::start(&request).inspect_err(|_| {
            session::end(&mut self.svc, s.id).or_log("conversation.end");
        })?;
        let program = kartaro_core::platform::script_program(&started.script);
        let agent = (task.project, Some(reference.to_string()));
        let id = self.start_terminal(format!("{} {reference}", s.agent), &s.folder, Some(program), Some(agent), cx);
        match id {
            Some(id) => self.set_terminal_conversation(id, Some(s.id), cx),
            None => session::end(&mut self.svc, s.id)?,
        }
        Ok(id)
    }

    fn set_terminal_conversation(&self, id: u64, conversation: Option<i64>, cx: &mut Context<Self>) {
        if let Some(t) = self.terminal(id, cx) {
            t.update(cx, |t, _| t.conversation = conversation);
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
    fn conversation_section(&self, d: &TaskDetail, cx: &mut Context<Self>) -> Option<AnyElement> {
        let s = d.conversation.as_ref()?;
        let reference = d.task.reference.clone();
        let terminal = self.conversation_terminal(s.id, cx);
        let (state, button) = if let Some(id) = terminal {
            let show = cx.listener(move |this, _, window, cx| this.show_task_terminal(&reference, id, window, cx));
            let button =
                Button::new("agent-show").label("Show terminal").tooltip("The agent still runs").on_click(show);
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
            .child(self.agent_label(&s.agent))
            .child(div().text_xs().text_color(cx.theme().muted_foreground).child(text))
            .child(div().flex_1())
            .children(button.map(|b| b.outline().xsmall()));
        // With runs, the section "Workflow" shows the total of the card.
        let spent = d.total_spent.text().filter(|_| d.runs.is_empty());
        let spent = spent.map(|text| div().pl_6().text_xs().text_color(cx.theme().muted_foreground).child(text));
        Some(v_flex().gap_2().child(section_label("Conversation", cx)).child(row).children(spent).into_any_element())
    }

    /// Copies the ready prompt of `agent` for the open task (G-46).
    fn copy_agent_prompt(&mut self, agent: &str, text: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
        self.notice(format!("Prompt copied for {agent}"), cx);
    }

    pub(super) fn render_detail(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.discard.is_some() {
            return self.render_discard(cx);
        }
        let Some(d) = self.detail.clone() else {
            return muted("This task does not exist anymore.", cx);
        };
        self.sync_answer_form(&d, window, cx);
        self.sync_detail_fields(&d.task, window, cx);
        let t = &d.task;
        let status = status_menu(
            t.status,
            |this, s, cx| {
                if let Some(r) = this.detail.as_ref().map(|d| d.task.reference.clone()) {
                    this.move_task(&r, s, None, cx);
                }
            },
            cx,
        );
        let priority = priority_menu(
            t.priority,
            |this, p, cx| {
                this.update_selected(TaskUpdate { priority: Some(p), ..Default::default() }, cx);
            },
            cx,
        );
        let owner = match &t.owner {
            Some(o) => h_flex()
                .gap_2()
                .items_center()
                .child(owner_chip(o, "detail-owner"))
                .child(
                    Button::new("release")
                        .icon(gpui_kit_assets::IconName::CornerUpLeft)
                        .label("Release")
                        .ghost()
                        .xsmall()
                        .tooltip("Release to Todo")
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(r) = this.detail.as_ref().map(|d| d.task.reference.clone()) {
                                this.move_task(&r, Status::Todo, None, cx);
                            }
                        })),
                )
                .into_any_element(),
            None => muted("Nobody", cx),
        };
        let human = Switch::new("human").checked(t.human).small().on_click(cx.listener(|this, value: &bool, _, cx| {
            this.update_selected(TaskUpdate { human: Some(*value), ..Default::default() }, cx);
        }));
        let mut properties = v_flex()
            .gap_0p5()
            .child(property(Lucide::CircleDashed, "Status", status, cx))
            .child(property(Lucide::Flag, "Priority", priority, cx))
            .child(property(Lucide::CircleUser, "Owner", owner, cx))
            .child(property(Lucide::User, "Human only", human.into_any_element(), cx))
            .when(self.detail_agent, |d| d.child(property(Lucide::Bot, "Agent", self.agent_field(t, cx), cx)))
            .child(property(Lucide::Tag, "Tags", Input::new(&self.tags_input).small().into_any_element(), cx))
            .child(property(Lucide::Link, "Waits on", self.waits_field(&t.waits_on, t.waiting, cx), cx))
            .child(property(Lucide::ListChecks, "Steps", self.steps_field(cx), cx));
        // One level of subtasks (P-30): a task with subtasks has no parent, and a subtask has no subtasks.
        if t.children.1 == 0 {
            properties = properties.child(property(Lucide::CornerDownRight, "Parent", self.parent_field(t, cx), cx));
        }
        if t.parent.is_none() {
            properties = properties.child(property(Lucide::ListTree, "Subtasks", self.subtasks_field(&d, cx), cx));
        }
        if !d.blocks.is_empty() {
            let links = ref_links(d.blocks.iter().map(|b| (b.reference.as_str(), Some(b.status))), cx);
            properties = properties.child(property(Lucide::Hash, "Blocks", links, cx));
        }

        // The activity is a timeline: one avatar for each entry, on a line (G-78).
        // The activity is one timeline, oldest first: the changes, the log lines and the comments (G-84).
        // The second key keeps the order change, log line, comment for the entries with the same time.
        let mut entries: Vec<(i64, u8, AnyElement, AnyElement, Option<SharedString>)> = Vec::new();
        let now = now();
        for (i, change) in d.changes.iter().rev().enumerate() {
            let (name, actor_tooltip) = if change.actor_kind == HUMAN {
                (HUMAN, "Human".to_string())
            } else {
                (change.actor_name.as_str(), format!("Agent: {}", change.actor_name))
            };
            let mark = div().id(("change-avatar", i)).tooltip(tooltip_text(actor_tooltip)).child(avatar(name, 24.));
            let line = div().pt(px(3.)).text_sm().child(change.line(now));
            entries.push((change.created_at, 0, mark.into_any_element(), line.into_any_element(), None));
        }
        // The GUI only reads the work log; agents and the CLI write it (G-81).
        for entry in &d.logs {
            let author = if entry.author_kind == HUMAN { HUMAN } else { entry.author.as_str() };
            let tooltip =
                if entry.author_kind == HUMAN { "Human".to_string() } else { format!("Agent: {}", entry.author) };
            let mark =
                div().id(("log-avatar", entry.id as u64)).tooltip(tooltip_text(tooltip)).child(avatar(author, 24.));
            let muted = cx.theme().muted_foreground;
            let body = v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(
                    h_flex()
                        .gap_1()
                        .text_xs()
                        .child(owner_chip(&entry.author, ("log-author", entry.id as u64)))
                        .child(div().text_color(muted).child("logged"))
                        .child(div().text_color(muted).child(format!("· {} ago", age(entry.created_at, now)))),
                )
                .child(div().w_full().text_sm().child(entry.body.clone()));
            entries.push((entry.created_at, 1, mark.into_any_element(), body.into_any_element(), None));
        }
        let open_id = question::open_question(&d).map(|q| q.id);
        for c in &d.comment_list {
            let question = c.kind == CommentKind::Question;
            let kind = match c.kind {
                CommentKind::Question => Some("asked"),
                CommentKind::Answer => Some("answered"),
                CommentKind::Note => None,
            };
            let editing = self.editing_comment == Some(c.id);
            let group = SharedString::from(format!("comment-{}", c.id));
            let mut header = h_flex()
                .gap_1()
                .text_xs()
                .child(owner_chip(&c.author, ("comment-author", c.id as u64)))
                .children(kind.map(|k| div().text_color(cx.theme().muted_foreground).child(k)))
                .child(div().text_color(cx.theme().muted_foreground).child(format!("· {} ago", age(c.created_at, now))))
                .when(c.edited_at.is_some(), |d| {
                    d.child(div().text_color(cx.theme().muted_foreground).child("(edited)"))
                })
                .when_some(c.note.as_ref(), |d, n| {
                    let state = if c.open_note() { "open" } else { "resolved" };
                    let place = format!("on {}:{} · round {} · {state}", n.path, n.lines(), n.round);
                    d.child(div().text_color(cx.theme().muted_foreground).truncate().child(place))
                });
            if c.kind == CommentKind::Note && !editing {
                let edit_id = c.id;
                let edit_body = c.body.clone();
                let delete_id = c.id;
                let confirmed = self.confirm_delete_comment == Some(c.id);
                header = header.child(div().flex_1()).child(
                    h_flex()
                        .gap_1()
                        .opacity(0.)
                        .group_hover(group.clone(), |s| s.opacity(1.))
                        .child(Button::new(("edit-comment", c.id as u64)).label("Edit").ghost().xsmall().on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.start_edit_comment(edit_id, &edit_body, window, cx)
                            }),
                        ))
                        .child(
                            Button::new(("delete-comment", c.id as u64))
                                .label(if confirmed { "Click again to delete" } else { "Delete" })
                                .danger()
                                .when(!confirmed, |b| b.ghost())
                                .xsmall()
                                .on_click(
                                    cx.listener(move |this, _, _, cx| this.delete_comment_clicked(delete_id, cx)),
                                ),
                        ),
                );
            }
            let mut body = v_flex().flex_1().min_w_0().gap_1().child(header);
            let open = open_id == Some(c.id);
            if editing {
                let id = c.id;
                body = body.child(
                    v_flex().gap_2().child(Textarea::new(&self.comment_edit)).child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("save-comment")
                                    .label("Save")
                                    .primary()
                                    .small()
                                    .on_click(cx.listener(move |this, _, _, cx| this.save_edit_comment(id, cx))),
                            )
                            .child(
                                Button::new("cancel-comment")
                                    .label("Cancel")
                                    .ghost()
                                    .small()
                                    .on_click(cx.listener(|this, _, _, cx| this.cancel_edit_comment(cx))),
                            ),
                    ),
                );
            } else if open {
                body = body.child(muted("Answer it at the top", cx));
            } else if question && !c.questions.is_empty() {
                let answer = kartaro_core::answer_of(&d.comment_list, c.id);
                body = body.child(question::render_answered(c, answer, cx));
            } else if c.kind == CommentKind::Answer && !c.answers.is_empty() {
                // The question above shows the selected options.
                body = body.child(muted("Sent the answer", cx));
            } else {
                if let Some(n) = &c.note {
                    body = body.child(quoted_line(n, cx));
                }
                let app = cx.weak_entity();
                let body_text = rich_text(format!("comment-body-{}", c.id), &c.body, app, cx);
                body = body.child(div().w_full().text_sm().child(body_text));
            }
            let author = if c.author_kind == HUMAN { HUMAN } else { c.author.as_str() };
            let mut mark = avatar(author, 24.);
            if question {
                let color = theme::question_color();
                mark = mark.bg(color).border_color(color).text_color(gpui::white());
            }
            let mark = div()
                .id(("comment-avatar", c.id as u64))
                .tooltip(tooltip_text(if c.author_kind == HUMAN {
                    "Human".to_string()
                } else {
                    format!("Agent: {}", c.author)
                }))
                .child(mark);
            entries.push((c.created_at, 2, mark.into_any_element(), body.into_any_element(), Some(group)));
        }
        entries.sort_by_key(|entry| (entry.0, entry.1));
        let line_color = cx.theme().border;
        let last = entries.len().saturating_sub(1);
        let mut activity = v_flex();
        for (i, (_, _, mark, body, group)) in entries.into_iter().enumerate() {
            activity = activity.child(
                h_flex()
                    .when_some(group, |d, g| d.group(g))
                    .items_stretch()
                    .gap_3()
                    .child(
                        v_flex()
                            .flex_none()
                            .items_center()
                            .child(mark)
                            .when(i < last, |d| d.child(div().w(px(1.)).flex_1().min_h(px(8.)).bg(line_color))),
                    )
                    .child(div().flex_1().min_w_0().when(i < last, |d| d.pb_4()).child(body)),
            );
        }
        if d.changes.is_empty() && d.comment_list.is_empty() && d.logs.is_empty() {
            activity = activity.child(muted("No activity yet", cx));
        }

        let created = format!("Created by {} · {} ago", t.created_by, age(t.created_at, now));
        let body = v_flex()
            .gap_4()
            .pb_2()
            // The agent waits for this answer, so it is the first thing in the dialog (G-121).
            .children(self.answer_form.clone().map(|form| {
                let color = theme::question_color();
                div()
                    .p_3()
                    .rounded(cx.theme().radius_lg)
                    .border_1()
                    .border_color(color.opacity(0.4))
                    .bg(color.opacity(0.06))
                    .child(form)
            }))
            .child(self.task_text(cx))
            .child(self.attachments_section(&d.attachments, cx))
            .child(v_flex().gap_2().child(section_label("Properties", cx)).child(properties))
            .children(self.runs_section(&d, cx))
            .children(self.conversation_section(&d, cx))
            .child(
                v_flex()
                    .gap_3()
                    .child(section_label("Activity", cx))
                    .child(div().text_xs().text_color(cx.theme().muted_foreground).child(created))
                    .child(activity),
            );

        let root = v_flex()
            .id("detail")
            .key_context("TaskDialog")
            .track_focus(&self.task_focus)
            .on_key_down(cx.listener(Self::on_task_key));
        if !self.panel_visible(cx) {
            return root.child(body).into_any_element();
        }
        // The split task dialog: the task on the left, the code and the terminals on the right
        // (G-80, G-90). Each side scrolls alone. The user drags the divider to change the width
        // of the two sides, in the limits of `TASK_MIN_W` and `PANEL_MIN_W`.
        let code = self.render_detail_panel(window, cx);
        // `min_h_0` and `overflow_hidden` keep both sides as tall as the dialog (G-90).
        root.size_full()
            .min_h_0()
            .overflow_hidden()
            .child(
                h_resizable("detail-split")
                    .child(
                        resizable_panel()
                            .size(px(TASK_W - 48.))
                            .size_range(px(TASK_MIN_W)..px(TASK_MAX_W))
                            .fixed()
                            .child(
                                div().id("detail-task").size_full().min_h_0().overflow_y_scroll().pr_4().child(body),
                            ),
                    )
                    .child(
                        resizable_panel()
                            .size_range(px(PANEL_MIN_W)..Pixels::MAX)
                            .child(div().size_full().min_w_0().min_h_0().pl_4().pb_2().child(code)),
                    ),
            )
            .into_any_element()
    }

    /// The reply box and the actions of the task, under the dialog body. They do not scroll (G-121).
    pub(super) fn render_detail_footer(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if self.discard.is_some() {
            return div().into_any_element();
        }
        let Some(d) = self.detail.clone() else { return div().into_any_element() };
        let t = &d.task;
        let review = t.status == Status::Review;
        // A delete of a parent also deletes its subtasks (P-30).
        let delete_label: SharedString = match (self.confirm_delete, t.children.1) {
            (false, _) => "Delete".into(),
            (true, 0) => "Click again to delete".into(),
            (true, 1) => "Click again to delete with 1 subtask".into(),
            (true, n) => format!("Click again to delete with {n} subtasks").into(),
        };
        let edited = self.fields_edited(cx);
        let mut actions = h_flex()
            .w_full()
            .gap_2()
            .child(
                Button::new("save")
                    .icon(IconName::Check)
                    .label("Save")
                    .small()
                    // In review, "Approve" is the one main action (G-121).
                    .map(|b| if review { b.outline() } else { b.primary() })
                    .disabled(!edited)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.save_detail(cx);
                    })),
            )
            .child(
                Button::new("delete")
                    .icon(IconName::Delete)
                    .label(delete_label)
                    .danger()
                    .when(!self.confirm_delete, |b| b.ghost())
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| this.delete_detail(window, cx))),
            )
            .child(div().flex_1())
            .child(
                Button::new("send")
                    .label("Comment")
                    .outline()
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| this.send_reply(window, cx))),
            );
        if review {
            let approve_ref = t.reference.clone();
            let changes_ref = t.reference.clone();
            let branch = self.review_branches.contains_key(&t.id);
            actions = actions
                .child(
                    Button::new("request-changes-task")
                        .icon(gpui_kit_assets::IconName::MessageSquare)
                        .label("Request changes")
                        .outline()
                        .small()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.request_changes(&changes_ref, window, cx);
                        })),
                )
                .child(
                    Button::new("approve-task")
                        .icon(IconName::Check)
                        .label(if branch { "Approve and merge…" } else { "Approve" })
                        .primary()
                        .small()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.approve(&approve_ref, window, cx);
                        })),
                );
        }
        let weak = cx.weak_entity();
        let on_paste = move |item: &ClipboardItem, window: &mut Window, cx: &mut App| {
            if !has_file_payload(item) {
                return false;
            }
            let _ = weak.update(cx, |this, cx| this.paste_attachment(item, PasteTarget::Reply, window, cx));
            true
        };
        v_flex()
            .id("detail-reply")
            .w_full()
            .gap_2()
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.drop_attachments(paths, PasteTarget::Reply, window, cx);
            }))
            .child(Textarea::new(&self.reply).on_paste(on_paste))
            .child(actions)
            .into_any_element()
    }

    /// Adds the files of `paths` as attachments and inserts their Markdown reference (P-19).
    fn drop_attachments(
        &mut self,
        paths: &ExternalPaths,
        target: PasteTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(reference) = self.detail.as_ref().map(|d| d.task.reference.clone()) else { return };
        let mut snippets = Vec::new();
        for path in paths.paths() {
            self.add_path_attachment(path, &reference, &mut snippets, cx);
        }
        if !snippets.is_empty() {
            self.insert_markdown(target, &snippets.join("\n"), window, cx);
        }
    }

    /// Adds the image or files of a clipboard item as attachments and inserts their Markdown (P-19).
    fn paste_attachment(
        &mut self,
        item: &ClipboardItem,
        target: PasteTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(reference) = self.detail.as_ref().map(|d| d.task.reference.clone()) else { return };
        let mut snippets = Vec::new();
        for entry in item.entries() {
            match entry {
                ClipboardEntry::Image(image) => {
                    let name = format!("image.{}", image.format.extension());
                    let mime = image.format.mime_type();
                    match self.try_write(cx, |svc| {
                        svc.add_attachment_bytes(&Actor::Human, &reference, &name, Some(mime), &image.bytes)
                    }) {
                        Ok(a) => snippets.push(attachment_markdown(&a)),
                        Err(e) => self.error(e.to_string(), cx),
                    }
                }
                ClipboardEntry::ExternalPaths(paths) => {
                    for path in paths.paths() {
                        self.add_path_attachment(path, &reference, &mut snippets, cx);
                    }
                }
                ClipboardEntry::String(_) => {}
            }
        }
        if !snippets.is_empty() {
            self.insert_markdown(target, &snippets.join("\n"), window, cx);
        }
    }

    fn add_path_attachment(
        &mut self,
        path: &std::path::Path,
        reference: &str,
        snippets: &mut Vec<String>,
        cx: &mut Context<Self>,
    ) {
        if path.is_dir() {
            return;
        }
        match self.try_write(cx, |svc| svc.add_attachment(&Actor::Human, reference, path)) {
            Ok(a) => snippets.push(attachment_markdown(&a)),
            Err(e) => self.error(e.to_string(), cx),
        }
    }

    /// Inserts a Markdown reference in the description or the reply box at the cursor.
    fn insert_markdown(&mut self, target: PasteTarget, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let input = match target {
            PasteTarget::Description => self.description.clone(),
            PasteTarget::Reply => self.reply.clone(),
        };
        input.update(cx, |state, cx| {
            let current = state.value();
            let insert =
                if current.is_empty() || current.ends_with('\n') { format!("{text}\n") } else { format!("\n{text}\n") };
            state.insert(insert, window, cx);
        });
    }

    /// The list of attached files with thumbnails and delete buttons (P-19).
    fn attachments_section(&self, attachments: &[Attachment], cx: &mut Context<Self>) -> AnyElement {
        if attachments.is_empty() {
            return div().into_any_element();
        }
        let theme = cx.theme();
        let mut list = v_flex().gap_2();
        for a in attachments {
            let id = a.id;
            let thumb = if a.mime.starts_with("image/") {
                div()
                    .flex_none()
                    .size(px(72.))
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(theme.border)
                    .overflow_hidden()
                    .child(img(std::path::PathBuf::from(&a.file)).size_full().object_fit(gpui::ObjectFit::Contain))
                    .into_any_element()
            } else {
                div()
                    .flex_none()
                    .size(px(72.))
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(theme.border)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(gpui_kit_assets::IconName::FileText).small().text_color(theme.muted_foreground))
                    .into_any_element()
            };
            list = list.child(
                h_flex()
                    .id(("attachment", a.id as u64))
                    .gap_3()
                    .items_center()
                    .child(thumb)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(div().text_sm().font_weight(FontWeight::MEDIUM).truncate().child(a.name.clone()))
                            .child(
                                div()
                                    .id(("attachment-path", a.id as u64))
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .truncate()
                                    .tooltip(tooltip_text(a.file.clone()))
                                    .child(format!("{} · {}", size_text(a.size), a.file)),
                            ),
                    )
                    .child(
                        Button::new(("delete-attachment", a.id as u64))
                            .label("Delete")
                            .danger()
                            .ghost()
                            .xsmall()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let Some(reference) = this.detail.as_ref().map(|d| d.task.reference.clone()) else {
                                    return;
                                };
                                this.write(cx, |svc| svc.delete_attachment(&reference, id));
                            })),
                    ),
            );
        }
        v_flex().gap_2().child(section_label("Attachments", cx)).child(list).into_any_element()
    }

    /// With the focus on the dialog body (not in a field), `j`/`k` and the up/down arrows select
    /// the next or the previous card of the column and show it.
    fn on_task_key(&mut self, ev: &KeyDownEvent, window: &mut gpui::Window, cx: &mut Context<Self>) {
        if !self.task_focus.is_focused(window) || ev.keystroke.modifiers.modified() {
            return;
        }
        let (c, r) = self.cursor;
        // The columns can change after the key event, for example when a filter gives fewer columns.
        let Some(column) = self.columns.get(c) else { return };
        let row = match ev.keystroke.key.as_str() {
            "j" | "down" => (r + 1).min(column.len().saturating_sub(1)),
            "k" | "up" => r.saturating_sub(1),
            _ => return,
        };
        cx.stop_propagation();
        if row == r {
            return;
        }
        if self.has_unsaved_changes(cx) {
            let reference = column[row].reference.clone();
            self.open_discard(PendingDiscard::Switch(reference), window, cx);
        } else {
            self.select(c, row, window, cx);
        }
    }

    /// `true` when a field that "Save" writes differs from the value it was loaded with.
    fn fields_edited(&self, cx: &Context<Self>) -> bool {
        self.detail_baseline.as_ref().is_some_and(|base| {
            base.title.as_str() != &*self.title_input.read(cx).value()
                || base.parent.as_str() != self.parent_input.read(cx).value().trim()
                || base.description.as_str() != &*self.description.read(cx).value()
                || base.tags.as_str() != &*self.tags_input.read(cx).value()
                || base.waits.as_str() != &*self.waits_input.read(cx).value()
                || base.steps != self.steps
        })
    }

    /// `true` when a field of the open dialog differs from the value it was loaded with.
    /// The text of a reply, of a line note, of a comment in edit or of an answer form also counts.
    pub(super) fn has_unsaved_changes(&self, cx: &Context<Self>) -> bool {
        let reply = !self.reply.read(cx).value().trim().is_empty();
        // The edit box keeps its text after a cancel, so only a comment in edit counts.
        let comment = self.editing_comment.is_some() && !self.comment_edit.read(cx).value().trim().is_empty();
        let answer = self.answer_form.as_ref().is_some_and(|f| f.read(cx).has_text(cx));
        if self.detail_baseline.is_some() {
            return self.fields_edited(cx) || reply || comment || answer || self.has_note_text(cx);
        }
        if self.new_card.is_some() {
            return !self.title_input.read(cx).value().trim().is_empty()
                || !self.description.read(cx).value().trim().is_empty();
        }
        if let Some((name, key)) = &self.project_form {
            return [name, key].iter().any(|s| !s.read(cx).value().trim().is_empty());
        }
        self.plan_has_changes(cx) || self.schedule_has_changes(cx)
    }

    /// Puts a change of another writer in the fields that the user did not edit. An edited field
    /// keeps its text.
    fn sync_detail_fields(&mut self, t: &Task, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut base) = self.detail_baseline.clone() else { return };
        let mut fields = [
            (&self.title_input, &mut base.title, t.title.clone()),
            (&self.tags_input, &mut base.tags, t.tags.join(", ")),
            (&self.waits_input, &mut base.waits, t.waits_on.join(", ")),
            (&self.parent_input, &mut base.parent, t.parent.clone().unwrap_or_default()),
        ];
        for (input, base, new) in &mut fields {
            if **base != *new && input.read(cx).value().as_str() == base.as_str() {
                input.update(cx, |s, cx| s.set_value(new.clone(), window, cx));
                **base = new.clone();
            }
        }
        if base.description != t.description && self.description.read(cx).value().as_str() == base.description {
            self.description.update(cx, |s, cx| s.set_value(t.description.clone(), window, cx));
            base.description = t.description.clone();
        }
        if base.steps != t.steps && self.steps == base.steps {
            self.steps = t.steps.clone();
            base.steps = t.steps.clone();
        }
        self.detail_baseline = Some(base);
    }

    /// The baseline of the open task dialog fields.
    pub(super) fn baseline_from_fields(&self, cx: &Context<Self>) -> DetailBaseline {
        DetailBaseline {
            title: self.title_input.read(cx).value().to_string(),
            description: self.description.read(cx).value().to_string(),
            tags: self.tags_input.read(cx).value().to_string(),
            waits: self.waits_input.read(cx).value().to_string(),
            parent: self.parent_input.read(cx).value().trim().to_string(),
            steps: self.steps.clone(),
        }
    }

    /// The agent of the workflow for this card, and its options (P-41, P-44).
    fn agent_field(&self, t: &Task, cx: &mut Context<Self>) -> AnyElement {
        let choice = t.agent.clone().unwrap_or_default();
        self.card_picker.update(cx, |p, cx| p.sync(&choice, None, Some(&t.project), cx));
        self.card_picker.clone().into_any_element()
    }

    // --------------------------------------------------------- new card dialog

    pub(super) fn render_new_card(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if self.discard.is_some() {
            return self.render_discard(cx);
        }
        let Some(n) = &self.new_card else { return div().into_any_element() };
        let status = status_menu(
            n.status,
            |this, s, cx| {
                if let Some(n) = &mut this.new_card {
                    n.status = s;
                }
                cx.notify();
            },
            cx,
        );
        let priority = priority_menu(
            n.priority,
            |this, p, cx| {
                if let Some(n) = &mut this.new_card {
                    n.priority = p;
                }
                cx.notify();
            },
            cx,
        );
        let human = Switch::new("new-human").checked(n.human).small().on_click(cx.listener(|this, v: &bool, _, cx| {
            if let Some(n) = &mut this.new_card {
                n.human = *v;
            }
            cx.notify();
        }));
        let error = n.error.clone();
        let properties = v_flex()
            .gap_1()
            .child(property(Lucide::CircleDashed, "Status", status, cx))
            .child(property(Lucide::Flag, "Priority", priority, cx))
            .child(property(Lucide::User, "Human only", human.into_any_element(), cx))
            .child(property(Lucide::Tag, "Tags", Input::new(&self.tags_input).small().into_any_element(), cx))
            .child(property(Lucide::Link, "Waits on", self.waits_field(&[], false, cx), cx));
        v_flex()
            .gap_4()
            .pb_2()
            .child(self.task_text(cx))
            .child(v_flex().gap_2().child(section_label("Properties", cx)).child(properties))
            .children(error.map(|e| div().text_sm().text_color(cx.theme().danger).child(e)))
            .into_any_element()
    }

    pub(super) fn render_new_card_footer(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if self.discard.is_some() {
            return div().into_any_element();
        }
        h_flex()
            .w_full()
            .gap_2()
            .justify_end()
            .child(
                Button::new("card-cancel")
                    .label("Cancel")
                    .ghost()
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| this.try_close_dialog(window, cx))),
            )
            .child(
                Button::new("card-create")
                    .icon(IconName::Plus)
                    .label("Create card")
                    .primary()
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| this.create_card(window, cx))),
            )
            .into_any_element()
    }

    // -------------------------------------------------------- comment editing

    /// Adds a step from the step input to the checklist of the open task.
    pub(super) fn add_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.step_input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        self.steps.push(Step { text, done: false });
        self.step_input.update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }

    /// Marks a step of the open task as done or not done.
    fn set_step_done(&mut self, index: usize, done: bool, cx: &mut Context<Self>) {
        if let Some(step) = self.steps.get_mut(index) {
            step.done = done;
            cx.notify();
        }
    }

    /// Removes a step of the open task.
    fn remove_step(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.steps.len() {
            self.steps.remove(index);
            cx.notify();
        }
    }

    /// The checklist of the open task: a checkbox for each step, a field and "Add", and a remove button.
    fn steps_field(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut list = v_flex().w_full().gap_1();
        for (i, step) in self.steps.iter().enumerate() {
            list = list.child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        Checkbox::new(("step", i))
                            .checked(step.done)
                            .label(step.text.clone())
                            .on_click(cx.listener(move |this, value: &bool, _, cx| this.set_step_done(i, *value, cx))),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new(("remove-step", i))
                            .icon(IconName::Close)
                            .ghost()
                            .xsmall()
                            .tooltip("Remove step")
                            .on_click(cx.listener(move |this, _, _, cx| this.remove_step(i, cx))),
                    ),
            );
        }
        list.child(
            h_flex().gap_2().child(div().flex_1().child(Input::new(&self.step_input).small())).child(
                Button::new("add-step")
                    .icon(IconName::Plus)
                    .label("Add")
                    .outline()
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| this.add_step(window, cx))),
            ),
        )
        .into_any_element()
    }

    fn start_edit_comment(&mut self, id: i64, body: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.editing_comment = Some(id);
        self.confirm_delete_comment = None;
        self.comment_edit.update(cx, |s, cx| s.set_value(body.to_string(), window, cx));
        cx.notify();
    }

    fn cancel_edit_comment(&mut self, cx: &mut Context<Self>) {
        self.editing_comment = None;
        cx.notify();
    }

    fn save_edit_comment(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(reference) = self.detail.as_ref().map(|d| d.task.reference.clone()) else { return };
        let body = self.comment_edit.read(cx).value().trim().to_string();
        if self.write(cx, |svc| svc.update_comment(&Actor::Human, &reference, id, &body)) {
            self.editing_comment = None;
            cx.notify();
        }
    }

    fn delete_comment_clicked(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.confirm_delete_comment != Some(id) {
            self.confirm_delete_comment = Some(id);
            return cx.notify();
        }
        self.confirm_delete_comment = None;
        let Some(reference) = self.detail.as_ref().map(|d| d.task.reference.clone()) else { return };
        if self.write(cx, |svc| svc.delete_comment(&Actor::Human, &reference, id)) && self.editing_comment == Some(id) {
            self.editing_comment = None;
        }
    }

    // ----------------------------------------------------------------- shared

    /// The large title field and the description with Edit/Preview.
    fn task_text(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let preview = self.desc_preview;
        let desc = self.description.read(cx).value().to_string();
        let body = if preview {
            let inner = if desc.trim().is_empty() {
                div().text_sm().text_color(cx.theme().muted_foreground).child("No description.").into_any_element()
            } else {
                let app = cx.weak_entity();
                div().w_full().text_sm().child(rich_text("description-preview", &desc, app, cx)).into_any_element()
            };
            div().w_full().min_h(px(72.)).child(inner).into_any_element()
        } else {
            let weak = cx.weak_entity();
            let on_paste = move |item: &ClipboardItem, window: &mut Window, cx: &mut App| {
                if !has_file_payload(item) {
                    return false;
                }
                let _ = weak.update(cx, |this, cx| this.paste_attachment(item, PasteTarget::Description, window, cx));
                true
            };
            Textarea::new(&self.description).appearance(false).on_paste(on_paste).into_any_element()
        };
        v_flex()
            .id("detail-text")
            .gap_2()
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.drop_attachments(paths, PasteTarget::Description, window, cx);
            }))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    // The default line has the height of the text, so the font of Windows loses the end of a "g".
                    .child(
                        Input::new(&self.title_input)
                            .appearance(false)
                            .large()
                            .text_xl()
                            .line_height(gpui::relative(1.4))
                            .px_0(),
                    ),
            )
            .child(
                h_flex().child(
                    h_flex()
                        .p_0p5()
                        .gap_0p5()
                        .rounded(cx.theme().radius)
                        .bg(cx.theme().muted)
                        .child(segment("desc-edit", "Edit", !preview, cx).on_click(cx.listener(|this, _, _, cx| {
                            this.desc_preview = false;
                            cx.notify();
                        })))
                        .child(segment("desc-preview", "Preview", preview, cx).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.desc_preview = true;
                                cx.notify();
                            },
                        ))),
                ),
            )
            .child(body)
    }

    /// The "Parent" field (P-30). The ID is a link to the parent task.
    fn parent_field(&self, t: &Task, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .w_full()
            .gap_1()
            .child(Input::new(&self.parent_input).small())
            .children(t.parent.as_deref().map(|p| ref_links([(p, None)], cx)))
            .into_any_element()
    }

    /// The "Subtasks" field (P-30): a link for each subtask, with its status, and "Add subtask".
    fn subtasks_field(&self, d: &TaskDetail, cx: &mut Context<Self>) -> AnyElement {
        let reference = d.task.reference.clone();
        let add = Button::new("add-subtask")
            .icon(gpui_kit_assets::IconName::Plus)
            .label("Add subtask")
            .ghost()
            .xsmall()
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_new_card(Status::Todo, Some(reference.clone()), window, cx);
            }));
        let mut list = v_flex().w_full().gap_0p5();
        if !d.subtasks.is_empty() {
            let (done, total) = d.task.children;
            list = list
                .child(muted(format!("{done} of {total} finished"), cx))
                .child(ref_links(d.subtasks.iter().map(|t| (t.reference.as_str(), Some(t.status))), cx));
        }
        list.child(h_flex().child(add)).into_any_element()
    }

    /// The "Waits on" field. The IDs are links to the tasks. With `waiting`, a warning shows under it.
    fn waits_field(&self, refs: &[String], waiting: bool, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .w_full()
            .gap_1()
            .child(Input::new(&self.waits_input).small())
            .when(!refs.is_empty(), |d| d.child(ref_links(refs.iter().map(|r| (r.as_str(), None)), cx)))
            .when(waiting, |d| {
                d.child(
                    h_flex()
                        .gap_1()
                        .text_xs()
                        .text_color(cx.theme().warning)
                        .child(Icon::new(gpui_kit_assets::IconName::Link).xsmall())
                        .child("Waits on tasks or subtasks that are not finished"),
                )
            })
            .into_any_element()
    }
}

/// The visible IDs as links. A click opens the task dialog of that task. A status shows as a dot.
fn ref_links<'a>(
    refs: impl IntoIterator<Item = (&'a str, Option<Status>)>,
    cx: &mut Context<KartaroApp>,
) -> AnyElement {
    let app = cx.weak_entity();
    let mut row = h_flex().flex_wrap().gap_1();
    for (reference, status) in refs {
        let mark = match status {
            Some(s) => theme::status_icon(s, cx).xsmall().into_any_element(),
            None => Icon::new(gpui_kit_assets::IconName::Link).xsmall().into_any_element(),
        };
        row = row.child(ref_chip(reference.to_string(), reference.to_string().into(), mark, app.clone(), cx));
    }
    row.into_any_element()
}

/// A link to a task: the reference and a status dot or a link icon. A click opens the dialog of the task.
fn ref_chip(
    id: impl Into<ElementId>,
    reference: SharedString,
    mark: AnyElement,
    app: WeakEntity<KartaroApp>,
    cx: &App,
) -> AnyElement {
    let hover_bg = cx.theme().accent;
    let target = reference.to_string();
    div()
        .id(id)
        .px_1p5()
        .py_0p5()
        .rounded_sm()
        .text_sm()
        .text_color(cx.theme().primary)
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .on_click(move |_, window, cx| {
            let _ = app.update(cx, |this, cx| this.open_reference(&target, window, cx));
        })
        .child(h_flex().gap_1().items_center().child(mark).child(reference))
        .into_any_element()
}

/// A menu button for the status. `on_pick` runs with the selected status.
fn status_menu(current: Status, on_pick: OnPick<Status>, cx: &mut Context<KartaroApp>) -> AnyElement {
    let weak = cx.entity().downgrade();
    Button::new("status")
        .child(
            h_flex()
                .gap_2()
                .child(theme::status_icon(current, cx).xsmall())
                .child(current.label())
                .child(Icon::new(IconName::ChevronDown).xsmall()),
        )
        .ghost()
        .small()
        .dropdown_menu(move |mut menu, _, _| {
            for s in Status::ALL {
                let weak = weak.clone();
                let item = PopupMenuItem::new(s.label()).icon(status_menu_icon(s)).checked(s == current);
                menu = menu.item(item.on_click(move |_, _, cx| {
                    let _ = weak.update(cx, |this, cx| on_pick(this, s, cx));
                }));
            }
            menu
        })
        .into_any_element()
}

/// A menu button for the priority: None or P0–P3. `on_pick` runs with the selected priority.
pub(super) fn priority_menu(
    current: Option<u8>,
    on_pick: OnPick<Option<u8>>,
    cx: &mut Context<KartaroApp>,
) -> AnyElement {
    let weak = cx.entity().downgrade();
    let label = |p: Option<u8>| p.map_or("None".to_string(), |p| format!("P{p}"));
    Button::new("priority")
        .child(
            h_flex()
                .gap_2()
                .children(current.map(|p| priority_bars(p, cx)))
                .child(
                    div()
                        .when(current.is_some(), |d| d.text_color(theme::priority_color(current, cx)))
                        .font_weight(FontWeight::MEDIUM)
                        .child(label(current)),
                )
                .child(Icon::new(IconName::ChevronDown).xsmall()),
        )
        .ghost()
        .small()
        .dropdown_menu(move |mut menu, _, _| {
            for p in [None, Some(0u8), Some(1), Some(2), Some(3)] {
                let weak = weak.clone();
                menu = menu.item(PopupMenuItem::new(label(p)).checked(p == current).on_click(move |_, _, cx| {
                    let _ = weak.update(cx, |this, cx| on_pick(this, p, cx));
                }));
            }
            menu
        })
        .into_any_element()
}

/// A property row: an icon and a fixed-width label, then the value (G-78).
fn property(
    icon: Lucide,
    label: &'static str,
    value: AnyElement,
    cx: &Context<KartaroApp>,
) -> impl IntoElement + use<> {
    let muted = cx.theme().muted_foreground;
    h_flex()
        .min_h(px(34.))
        .gap_2()
        .px_2()
        .rounded(cx.theme().radius)
        .hover(|d| d.bg(cx.theme().muted.opacity(0.6)))
        .child(
            h_flex()
                .w(px(LABEL_W))
                .flex_none()
                .gap_2()
                .text_sm()
                .text_color(muted)
                .child(Icon::new(icon).xsmall())
                .child(label),
        )
        .child(h_flex().flex_1().min_w_0().child(value))
}

/// The icon of a status in a menu. A menu item draws its icon in the text color, thus it has no status color.
fn status_menu_icon(status: Status) -> Icon {
    Icon::new(theme::status_icon_name(status))
}

/// The status in a tinted pill: the icon and the name, in the status color (G-78).
fn status_pill(status: Status, cx: &App) -> impl IntoElement + use<> {
    let color = theme::status_color(status, cx);
    h_flex()
        .flex_none()
        .gap_1()
        .h(px(22.))
        .px_2()
        .rounded_full()
        .bg(color.opacity(0.14))
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color)
        .child(theme::status_icon(status, cx).xsmall())
        .child(status.label())
}

/// The code lines of a line note, in mono, with a bar in the color of its side (G-80). A note on
/// one line shows its line number; a note on many lines shows all its lines (G-82).
fn quoted_line(n: &kartaro_core::LineRef, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let color = if n.side == kartaro_core::Side::Old { theme.red } else { theme.green };
    let number = (!n.is_range()).then(|| {
        div().flex_none().w(px(36.)).px_1().text_right().text_color(theme.muted_foreground).child(n.line.to_string())
    });
    let lines = v_flex()
        .flex_1()
        .min_w_0()
        .px_1()
        .py_0p5()
        .children(n.code.lines().map(|line| div().truncate().child(line.trim_end().to_string())));
    h_flex()
        .w_full()
        .items_stretch()
        .rounded(px(4.))
        .overflow_hidden()
        .bg(theme.muted)
        .text_xs()
        .font_family(theme.mono_font_family.clone())
        .child(div().flex_none().w(px(3.)).min_h(px(20.)).bg(color))
        .children(number)
        .child(lines)
        .into_any_element()
}

/// One button of a segmented control. The selected button is a raised surface (G-78).
pub(super) fn segment(id: &'static str, label: &'static str, selected: bool, cx: &App) -> gpui::Stateful<gpui::Div> {
    let theme = cx.theme();
    let surface = theme.popover;
    let hover = theme.foreground;
    div()
        .id(id)
        .px_3()
        .h(px(24.))
        .flex()
        .items_center()
        .rounded(theme.radius - px(2.))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .when(selected, |d| d.bg(surface).shadow(theme::card_shadow(cx)).text_color(theme.foreground))
        .when(!selected, |d| d.text_color(theme.muted_foreground).hover(move |d| d.text_color(hover)))
        .child(label)
}

/// Muted small text.
fn muted(text: impl Into<SharedString>, cx: &Context<KartaroApp>) -> AnyElement {
    div().text_sm().text_color(cx.theme().muted_foreground).child(text.into()).into_any_element()
}

/// One part of a text: Markdown text, or a task reference `key#number`.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Segment {
    Text(String),
    Reference(String),
}

/// Splits `text` at task references. The pattern is `[a-z][a-z0-9_-]*#[0-9]+`.
/// `#12` alone and `api#` stay text. Punctuation after a reference stays text.
fn segments(text: &str) -> Vec<Segment> {
    let bytes = text.as_bytes();
    let mut parts = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_lowercase() {
            let mut j = i + 1;
            while j < bytes.len() {
                let b = bytes[j];
                if !(b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-') {
                    break;
                }
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'#' {
                let mut k = j + 1;
                while k < bytes.len() && bytes[k].is_ascii_digit() {
                    k += 1;
                }
                if k > j + 1 {
                    if start < i {
                        parts.push(Segment::Text(text[start..i].to_string()));
                    }
                    parts.push(Segment::Reference(text[i..k].to_string()));
                    start = k;
                    i = k;
                    continue;
                }
            }
        }
        i += 1;
    }
    if start < bytes.len() {
        parts.push(Segment::Text(text[start..].to_string()));
    }
    parts
}

/// Renders `text` with Markdown. Agents write the text, so a click opens only the links of `safe_link`.
pub(super) fn markdown(id: impl Into<ElementId>, text: impl Into<SharedString>) -> TextView {
    TextView::markdown(id, text).on_link_click(|url, _, _, cx| {
        if safe_link(url) {
            cx.open_url(url);
        }
    })
}

/// `true` for a link to the web or to an email address. Other links can start a local file or an app.
fn safe_link(url: &str) -> bool {
    url.split_once(':').is_some_and(|(scheme, _)| {
        ["http", "https", "mailto"].iter().any(|allowed| scheme.eq_ignore_ascii_case(allowed))
    })
}

/// Renders `text` with Markdown, and with task references (`key#number`) as links in the
/// style of `ref_links`. A click on a reference opens its task dialog. `base` makes the IDs unique.
pub(super) fn rich_text(
    base: impl Into<SharedString>,
    text: &str,
    app: WeakEntity<KartaroApp>,
    cx: &App,
) -> AnyElement {
    let base: SharedString = base.into();
    let parts = segments(text);
    if parts.iter().all(|p| matches!(p, Segment::Text(_))) {
        return markdown(base, text.to_string()).w_full().into_any_element();
    }
    let mut row = h_flex().flex_wrap().items_center().gap_1().text_sm();
    for (i, part) in parts.into_iter().enumerate() {
        match part {
            Segment::Text(text) => {
                if !text.is_empty() {
                    let id = SharedString::from(format!("{base}-t{i}"));
                    row = row.child(markdown(id, text));
                }
            }
            Segment::Reference(reference) => {
                let mark = Icon::new(gpui_kit_assets::IconName::Link).xsmall().into_any_element();
                row = row.child(ref_chip(format!("{base}-r{i}"), reference.into(), mark, app.clone(), cx));
            }
        }
    }
    row.into_any_element()
}

/// `true` when "Run agent" can start an agent for the task: not human-only and not finished (G-86).
pub(super) fn can_run(t: &Task) -> bool {
    !t.human && !matches!(t.status, Status::Done | Status::Archived)
}

/// What a "Run agent" works on (G-91).
#[derive(Clone, Copy)]
pub(super) enum RunTarget<'a> {
    /// A task: the agent gets the prompt of the task.
    Task(&'a str),
    /// A project: the agent starts with no prompt.
    Project(&'a str),
}

/// The modes of "Run agent", in menu order (G-86, G-87).
pub(super) const RUN_MODES: [config::RunMode; 3] =
    [config::RunMode::Terminal, config::RunMode::Kartaro, config::RunMode::Headless];

/// The label of a "Run agent" item in the palette, for example `Claude Code in terminal` (G-86).
pub(super) fn run_label(name: &str, mode: config::RunMode) -> String {
    match mode {
        config::RunMode::Terminal => format!("{name} in terminal"),
        config::RunMode::Headless => format!("{name} headless"),
        config::RunMode::Kartaro => format!("{name} in Kartaro"),
    }
}

/// The label of a mode in the "Run agent" submenu of an agent (G-89).
pub(super) fn mode_label(mode: config::RunMode) -> &'static str {
    match mode {
        config::RunMode::Terminal => "In terminal",
        config::RunMode::Kartaro => "In Kartaro",
        config::RunMode::Headless => "Headless",
    }
}

/// The items of a card menu: "Copy reference", "Copy as Markdown", "Open in floating window"
/// and "Copy prompt for" (G-38, G-46). The task dialog and the card context menu share it (G-63).
pub(super) fn fill_task_menu(
    mut menu: PopupMenu,
    reference: String,
    prompts: Vec<(String, String)>,
    runnable: bool,
    app: WeakEntity<KartaroApp>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let copy_app = app.clone();
    let copy_ref = reference.clone();
    menu = menu.item(PopupMenuItem::new("Copy reference").on_click(move |_, _, cx| {
        let copy_ref = copy_ref.clone();
        let _ = copy_app.update(cx, |this, cx| this.copy_text(&copy_ref, cx));
    }));
    let markdown_app = app.clone();
    let markdown_ref = reference.clone();
    menu = menu.item(PopupMenuItem::new("Copy as Markdown").on_click(move |_, _, cx| {
        let markdown_ref = markdown_ref.clone();
        let _ = markdown_app.update(cx, |this, cx| this.copy_markdown_of(&markdown_ref, cx));
    }));
    let float_app = app.clone();
    let float_ref = reference.clone();
    menu = menu.item(PopupMenuItem::new("Open in floating window").on_click(move |_, _, cx| {
        let float_ref = float_ref.clone();
        let _ = float_app.update(cx, |this, cx| this.open_floating(&float_ref, cx));
    }));
    // "Run agent" (G-86, G-89): one submenu for each CLI, with one item for each mode.
    // The items are disabled for human-only and finished tasks.
    let run_app = app.clone();
    let agents = app.upgrade().map(|a| a.read(cx).config.run_agents()).unwrap_or_default();
    let run_ref = reference;
    if !agents.is_empty() {
        menu = menu.submenu("Run agent", window, cx, move |mut menu, window, cx| {
            for (bin, name) in &agents {
                let (run_app, run_ref, bin) = (run_app.clone(), run_ref.clone(), bin.clone());
                menu = menu.submenu(name.clone(), window, cx, move |mut menu, _, _| {
                    for mode in RUN_MODES {
                        let (run_app, run_ref, bin) = (run_app.clone(), run_ref.clone(), bin.clone());
                        let item = PopupMenuItem::new(mode_label(mode)).disabled(!runnable);
                        menu = menu.item(item.on_click(move |_, window, cx| {
                            let _ = run_app.update(cx, |this, cx| {
                                this.run_agent(RunTarget::Task(&run_ref), &bin, mode, window, cx)
                            });
                        }));
                    }
                    menu
                });
            }
            menu
        });
    }
    if !prompts.is_empty() {
        menu = menu.submenu("Copy prompt for", window, cx, move |mut menu, _, _| {
            for (agent, text) in prompts.clone() {
                let send_app = app.clone();
                let click_agent = agent.clone();
                menu = menu.item(PopupMenuItem::new(agent).on_click(move |_, _, cx| {
                    let click_agent = click_agent.clone();
                    let text = text.clone();
                    let _ = send_app.update(cx, |this, cx| this.copy_agent_prompt(&click_agent, &text, cx));
                }));
            }
            menu
        });
    }
    menu
}

#[cfg(test)]
mod tests {
    use super::{Segment, safe_link, segments};

    #[test]
    fn only_web_and_email_links_open() {
        for url in ["https://example.com", "HTTP://example.com", "mailto:a@example.com"] {
            assert!(safe_link(url), "{url}");
        }
        for url in ["file:///tmp/x.command", "ssh://host", "vscode://file/x", "/tmp/x", "docs/a.md", ""] {
            assert!(!safe_link(url), "{url}");
        }
    }

    #[test]
    fn splits_task_references() {
        assert_eq!(segments("api#12"), [Segment::Reference("api#12".into())]);
        assert_eq!(segments("#12"), [Segment::Text("#12".into())]);
        assert_eq!(segments("api#"), [Segment::Text("api#".into())]);
        assert_eq!(segments("x_y-1#7"), [Segment::Reference("x_y-1#7".into())]);
        assert_eq!(segments("api#12,"), [Segment::Reference("api#12".into()), Segment::Text(",".into())]);
        assert_eq!(
            segments("See api#3 and web#4."),
            [
                Segment::Text("See ".into()),
                Segment::Reference("api#3".into()),
                Segment::Text(" and ".into()),
                Segment::Reference("web#4".into()),
                Segment::Text(".".into()),
            ]
        );
    }
}
