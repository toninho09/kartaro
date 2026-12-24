//! The page "Conversations" of a project (P-89, G-160): the conversations with the agents that need no card.
//! The list is on the left. The right side has the selected conversation, or the fields of a new one.

use gpui::prelude::*;
use gpui::{AnyElement, Context, ElementId, Entity, FontWeight, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{InputEvent, Textarea, TextareaState};
use gpui_component::menu::{ContextMenuExt, PopupMenuItem};
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::config::RunMode;
use kartaro_core::journal::OrLog;
use kartaro_core::{Actor, AgentChoice, AgentSession, age, connect, db, dispatch, now};

use super::dialogs::{CONFIRM_W, DialogSpec};
use super::terminals::{TerminalState, state_icon};
use super::{AgentMenu, AgentPicker, KartaroApp, Scope};
use crate::theme;
use crate::theme::px;

const LIST_W: f32 = 260.;

#[derive(Default)]
pub(super) struct ChatsView {
    /// The project whose page is open.
    open: Option<i64>,
    /// The conversation on the right (`AgentSession::id`). `None`: the fields of a new one.
    shown: Option<i64>,
    /// The conversations of the current project, also when the page is not open.
    list: Vec<AgentSession>,
    form: Option<ChatForm>,
    /// The conversation of the dialog "Delete".
    confirm: Option<i64>,
}

/// The fields of a new conversation.
struct ChatForm {
    project: String,
    picker: Entity<AgentPicker>,
    input: Entity<TextareaState>,
    /// The agent also gets the instructions and the memory of the project.
    context: bool,
}

/// The state of a conversation of a project. It has the icon of a message, not of a terminal.
pub(super) fn chat_icon(state: TerminalState, id: impl Into<ElementId>, cx: &gpui::App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let color = match state {
        TerminalState::Idle => muted,
        TerminalState::Exited(_) => muted.opacity(0.5),
        _ => return state_icon(state, id, cx),
    };
    Icon::new(Lucide::MessageSquare).small().text_color(color).into_any_element()
}

impl KartaroApp {
    pub(super) fn chats_open(&self) -> bool {
        self.chats.open.is_some_and(|id| self.scope == Some(Scope::Project(id)))
    }

    /// The number of conversations of the project whose agent runs.
    pub(super) fn chats_running(&self) -> usize {
        self.chats.list.iter().filter(|s| s.running).count()
    }

    /// Shows the page with the conversation `shown`, or with the fields of a new one.
    pub(super) fn show_chats(&mut self, shown: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
        let Some((project, key)) = self.project().map(|p| (p.id, p.key.clone())) else { return };
        self.hide_terminal(cx);
        self.show_own_board(cx);
        self.chats.open = Some(project);
        self.chats.shown = shown;
        // The board and its selection are not on the screen.
        self.selection.clear();
        if self.chats.form.as_ref().is_none_or(|f| f.project != key) {
            self.chats.form = Some(self.new_chat_form(key, window, cx));
        }
        let view = shown.and_then(|id| self.talk_of_session(id, cx));
        self.reload_chats();
        // It also reads the title and the requests of a conversation that ended.
        self.reload_talks(cx);
        if !window.has_active_dialog(cx) {
            match (view, &self.chats.form) {
                (Some(id), _) => _ = self.focus_talk(id, cx),
                (None, Some(form)) => form.input.update(cx, |s, cx| s.focus(window, cx)),
                _ => {}
            }
        }
        cx.notify();
    }

    fn new_chat_form(&self, project: String, window: &mut Window, cx: &mut Context<Self>) -> ChatForm {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx).auto_grow(3, 12).submit_on_enter(true).placeholder("Message to the agent")
        });
        cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { shift: false, .. }) {
                this.start_chat(window, cx);
            }
        })
        .detach();
        let picker = AgentPicker::new(AgentMenu::Agents, window, cx);
        let choice = AgentChoice::of(self.config.default_agent());
        picker.update(cx, |p, cx| p.sync(&choice, Some(RunMode::Acp), Some(&project), cx));
        ChatForm { project, picker, input, context: false }
    }

    pub(super) fn leave_chats(&mut self) {
        self.chats.open = None;
    }

    pub(super) fn reload_chats(&mut self) {
        let key = self.project().map(|p| p.key.clone());
        self.chats.list = key.and_then(|key| self.svc.chats(&key).or_log("read.chats")).unwrap_or_default();
        // Another window can delete it.
        if self.chats.shown.is_some_and(|id| !self.chats.list.iter().any(|s| s.id == id)) {
            self.chats.shown = None;
        }
    }

    /// The view of the conversation that the page shows now.
    pub(super) fn chat_talk(&self, cx: &gpui::App) -> Option<u64> {
        let hidden = self.terminal_open.is_some() || self.plan_page.is_some() || !self.chats_open();
        let shown = self.chats.shown.filter(|_| !hidden)?;
        self.talks.iter().map(|t| t.read(cx)).find(|t| t.session.id == shown).map(|t| t.id)
    }

    /// Starts the agent with the first message. After an error, the text stays in the field.
    fn start_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.chats.form else { return };
        let (project, input, context) = (form.project.clone(), form.input.clone(), form.context);
        let text = input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        if self.config.run_agents().is_empty() {
            return self.error("Connect an agent CLI, or show one in Settings > Agents", cx);
        }
        let choice = self.config.resolve(form.picker.read(cx).choice.clone(), RunMode::Acp);
        let folder = match self.svc.repo_path(&project) {
            Ok(Some(folder)) => folder,
            Ok(None) => return self.error("Link the repository folder first", cx),
            Err(e) => return self.error(e.to_string(), cx),
        };
        let (home, exe) = (db::home_dir(), connect::kartaro_exe().unwrap_or_else(|_| "kartaro".into()));
        let svc = &mut self.svc;
        let started = dispatch::start_chat(svc, &home, &exe, &self.config, &project, &choice, &folder, context, &text);
        match started {
            Ok(id) => {
                input.update(cx, |s, cx| s.set_value("", window, cx));
                // Each conversation has its own choice.
                if let Some(form) = &mut self.chats.form {
                    form.context = false;
                }
                self.show_chats(Some(id), window, cx);
            }
            Err(e) => {
                // A process that did not start can leave a conversation in the list.
                self.reload_chats();
                self.error(e.to_string(), cx)
            }
        }
    }

    /// Starts the agent of an ended conversation again. `false`: the text must stay in the field.
    pub(super) fn continue_chat(&mut self, id: i64, text: &str, cx: &mut Context<Self>) -> bool {
        let (home, exe) = (db::home_dir(), connect::kartaro_exe().unwrap_or_else(|_| "kartaro".into()));
        let started = dispatch::continue_chat(&mut self.svc, &home, &exe, &self.config, id, text);
        self.reload_chats();
        self.reload_talks(cx);
        cx.notify();
        started.map_err(|e| self.error(e.to_string(), cx)).is_ok()
    }

    pub(super) fn confirm_delete_chat(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        self.chats.confirm = Some(id);
        let spec = DialogSpec {
            width: CONFIRM_W,
            title: |_, _, _| Self::title_part("Confirm"),
            body: |app, _, cx| app.render_delete_chat(cx),
            footer: None,
        };
        self.open_dialog(spec, window, cx);
    }

    fn render_delete_chat(&self, cx: &mut Context<Self>) -> AnyElement {
        let chat = self.chats.confirm.and_then(|id| self.chats.list.iter().find(|s| s.id == id));
        let Some(chat) = chat else { return div().into_any_element() };
        let id = chat.id;
        v_flex()
            .gap_4()
            .py_2()
            .child(
                div()
                    .text_base()
                    .font_weight(FontWeight::MEDIUM)
                    .child(format!("Delete \u{201c}{}\u{201d}?", chat.title)),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child("Its messages go away. Its cost stays in the project. You cannot undo this."),
            )
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("chat-delete-cancel")
                            .label("Cancel")
                            .ghost()
                            .small()
                            .on_click(cx.listener(|_, _, window, cx| window.close_dialog(cx))),
                    )
                    .child(Button::new("chat-delete-confirm").label("Delete").danger().small().on_click(cx.listener(
                        move |this, _, window, cx| {
                            window.close_dialog(cx);
                            this.delete_chat(id, cx);
                        },
                    ))),
            )
            .into_any_element()
    }

    fn delete_chat(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.write(cx, |svc| svc.delete_chat(&Actor::Human, id)) {
            self.talks.retain(|t| t.read(cx).session.id != id);
            self.reload_chats();
            self.notice("Deleted the conversation", cx);
        }
    }

    /// The page, in place of the board.
    pub(super) fn render_chats(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.chats_open() {
            return None;
        }
        let header = self.render_header(cx);
        let rows: Vec<AnyElement> = self.chats.list.iter().map(|s| self.render_chat_row(s, cx)).collect();
        let talk = self.chat_talk(cx).and_then(|id| self.talk(id, cx));
        let content = match talk {
            Some(talk) => {
                let top = self.talk_header(&talk, cx).flex_none().px_4().py_1p5();
                v_flex().size_full().child(top).child(div().flex_1().min_h_0().child(talk)).into_any_element()
            }
            None => self.render_new_chat(cx),
        };
        let (new, theme) = (self.chats.shown.is_none(), cx.theme());
        let (muted, border) = (theme.muted_foreground, theme.border);
        let button = Button::new("chat-new")
            .icon(IconName::Plus)
            .label("New conversation")
            .small()
            .w_full()
            .map(|b| if new { b.outline() } else { b.primary() })
            .on_click(cx.listener(|this, _, window, cx| this.show_chats(None, window, cx)));
        let empty = rows.is_empty();
        let list = v_flex()
            .w(px(LIST_W))
            .flex_none()
            .h_full()
            .border_r_1()
            .border_color(border)
            .child(div().flex_none().p_2().child(button))
            .child(
                v_flex()
                    .id("chat-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_2()
                    .pb_2()
                    .gap_0p5()
                    .when(empty, |d| {
                        d.child(div().px_2().py_1().text_xs().text_color(muted).child("No conversations yet"))
                    })
                    .children(rows),
            );
        Some(
            v_flex()
                .id("chats")
                .key_context("Chats")
                .track_focus(&self.board_focus)
                .flex_1()
                .h_full()
                .min_w_0()
                .child(header)
                .child(
                    h_flex()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .items_start()
                        .child(list)
                        .child(div().flex_1().min_w_0().h_full().child(content)),
                )
                .into_any_element(),
        )
    }

    fn render_chat_row(&self, s: &AgentSession, cx: &mut Context<Self>) -> AnyElement {
        let (id, key, running) = (s.id, s.id as u64, s.running);
        let talk = self.talks.iter().map(|t| t.read(cx)).find(|t| t.session.id == id && t.running());
        let state = match talk {
            Some(talk) => talk.state(),
            None if running => TerminalState::Working,
            None => TerminalState::Exited(0),
        };
        let mark = chat_icon(state, ("chat-state", key), cx);
        let theme = cx.theme();
        let (muted, hover, active) = (theme.muted_foreground, theme.accent, self.chats.shown == Some(id));
        let note = format!("{} · {}", self.agent_label(&s.agent), age(s.started_at, now()));
        let app = cx.weak_entity();
        h_flex()
            .id(("chat-row", key))
            .w_full()
            .px_2()
            .py_1p5()
            .gap_2()
            .rounded(theme.radius)
            .cursor_pointer()
            .when(active, |d| d.bg(theme::hex(theme::ACCENT).opacity(0.14)))
            .when(!active, |d| d.hover(move |d| d.bg(hover)))
            .on_click(cx.listener(move |this, _, window, cx| this.show_chats(Some(id), window, cx)))
            .child(div().flex_none().child(mark))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_sm().truncate().child(s.title.clone()))
                    .child(div().text_xs().text_color(muted).truncate().child(note)),
            )
            .context_menu(move |menu, _, _| {
                let app = app.clone();
                // The agent must end first.
                menu.item(PopupMenuItem::new("Delete…").disabled(running).on_click(move |_, window, cx| {
                    let _ = app.update(cx, |this, cx| this.confirm_delete_chat(id, window, cx));
                }))
            })
            .into_any_element()
    }

    fn render_new_chat(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(form) = &self.chats.form else { return div().into_any_element() };
        let muted = cx.theme().muted_foreground;
        let note = if form.context {
            "The agent works in the repository folder of the project. It gets the instructions and the memory of \
             the project before your first message."
        } else {
            "The agent works in the repository folder of the project and gets only your message. It needs no card."
        };
        let context = Checkbox::new("chat-context")
            .label("Send the instructions and the memory of the project")
            .checked(form.context)
            .on_click(cx.listener(|this, value: &bool, _, cx| {
                if let Some(form) = &mut this.chats.form {
                    form.context = *value;
                    cx.notify();
                }
            }));
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .p_4()
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(620.))
                    .gap_3()
                    .child(div().text_base().font_weight(FontWeight::SEMIBOLD).child("New conversation"))
                    .child(Textarea::new(&form.input))
                    .child(
                        h_flex().gap_2().child(div().flex_1().min_w_0().child(form.picker.clone())).child(
                            Button::new("chat-start")
                                .label("Send")
                                .primary()
                                .small()
                                .on_click(cx.listener(|this, _, window, cx| this.start_chat(window, cx))),
                        ),
                    )
                    .child(context)
                    .child(div().text_xs().text_color(muted).child(note)),
            )
            .into_any_element()
    }
}
