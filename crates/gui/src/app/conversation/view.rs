//! The view of one ACP conversation: the messages, the tool calls, the permission requests and
//! the message field.
//! Doc: docs/gui/agents/conversations.md

use std::ops::Range;

use gpui::prelude::*;
use gpui::{AnyElement, App, ClickEvent, Context, Div, ElementId, Entity, FontWeight, Stateful, Window, div, list};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{InputEvent, Textarea, TextareaState};
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::acp;
use kartaro_core::schedule::local_zone;
use kartaro_core::{AcpRequest, AcpRequestKind, TalkQuestion, WAKE_PREFIX, now};

use super::Conversation;
use super::events::{Item, Part, Tool, summary};
use crate::app::KartaroApp;
use crate::app::chats::chat_icon;
use crate::app::detail::markdown;
use crate::app::question::{AnswerForm, answered_question};
use crate::app::terminals::{TerminalState, state_icon};
use crate::app::widgets::tooltip_text;
use crate::theme;
use crate::theme::px;

/// The longest line of text, so that a wide window stays easy to read.
const TEXT_W: f32 = 820.;

impl Render for Conversation {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let input = self.input(window, cx);
        if std::mem::take(&mut self.focus_input) {
            input.update(cx, |s, cx| s.focus(window, cx));
        }
        let empty = self.log.items.is_empty();
        let muted = cx.theme().muted_foreground;
        let body = if empty {
            let text = match (self.running(), self.log.preparing) {
                (true, true) => "Running the worktree setup…",
                (true, false) => "The agent starts…",
                (false, _) => "The conversation has no messages.",
            };
            div().p_4().text_sm().text_color(muted).child(text).into_any_element()
        } else {
            list(self.list.clone(), cx.processor(|this, ix, _, cx| this.render_item(ix, cx)))
                .size_full()
                .into_any_element()
        };
        self.sync_forms(window, cx);
        let questions: Vec<AnyElement> = self.forms.iter().map(|f| render_form(f, cx)).collect();
        let requests: Vec<AnyElement> =
            acp::permissions(&self.requests).map(|r| self.render_permission(r, cx)).collect();
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .child(div().flex_1().min_h_0().child(body))
            .children(requests)
            .children(questions)
            .children((self.running() || self.chat()).then(|| self.render_input(&input, cx)))
    }
}

impl Conversation {
    /// Makes one form for each open question.
    fn sync_forms(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open: Vec<(i64, TalkQuestion)> =
            acp::questions(&self.requests).filter_map(|r| Some((r.id, r.question()?))).collect();
        self.forms.retain(|f| open.iter().any(|(id, _)| f.read(cx).id == *id));
        for (id, ask) in open {
            if !self.forms.iter().any(|f| f.read(cx).id == id) {
                let app = self.app.clone();
                self.forms.push(cx.new(|cx| AnswerForm::for_talk(app, id, ask, window, cx)));
            }
        }
    }

    fn input(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<TextareaState> {
        if let Some(input) = &self.input {
            return input.clone();
        }
        let input = cx.new(|cx| {
            TextareaState::new(window, cx).auto_grow(1, 8).submit_on_enter(true).placeholder("Message to the agent")
        });
        let id = self.id;
        cx.subscribe_in(&input, window, move |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::Change) {
                this.menu.text_changed();
                this.sync_mentions(cx);
                cx.notify();
            }
            if matches!(event, InputEvent::PressEnter { shift: false, .. }) {
                // The app changes this view, so it must run after this update.
                let app = this.app.clone();
                window.defer(cx, move |window, cx| {
                    let _ = app.update(cx, |app, cx| app.send_message(id, window, cx));
                });
            }
        })
        .detach();
        // A move of the cursor changes the word of `@`, with no change of the text.
        cx.observe(&input, |this, _, cx| this.sync_mentions(cx)).detach();
        if let Some(draft) = self.draft.take() {
            input.update(cx, |s, cx| {
                s.replace_all(draft, window, cx);
                s.set_selected_range(draft.len()..draft.len(), cx);
            });
        }
        self.input = Some(input.clone());
        self.sync_mentions(cx);
        input
    }

    /// One item. The first item of a group also has the line of the group. The other items of a closed
    /// group have no height.
    fn render_item(&mut self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let group = self.log.group(ix, self.detail);
        let open = group.as_ref().is_none_or(|g| self.open_groups.contains(&g.start));
        let line = group.as_ref().filter(|g| g.start == ix).map(|g| self.render_group(g.clone(), open, cx));
        if line.is_none() && !open {
            return div().into_any_element();
        }
        let content = open.then(|| self.render_content(ix, cx));
        let content = content.map(|c| div().w_full().when(group.is_some(), |d| d.pl_5()).child(c));
        div()
            .w_full()
            .px_4()
            .py_1p5()
            .child(v_flex().w_full().max_w(px(TEXT_W)).mx_auto().gap_3().children(line).children(content))
            .into_any_element()
    }

    /// The line of a group: what the agent did, and an icon while it works.
    fn render_group(&self, group: Range<usize>, open: bool, cx: &mut Context<Self>) -> AnyElement {
        let items = &self.log.items[group.clone()];
        let works = matches!(self.state(), TerminalState::Working | TerminalState::Asks)
            && group.end == self.log.items.len()
            && items.iter().any(|i| matches!(i, Item::Tool(t) if t.open()));
        let start = group.start;
        let toggle = cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
            if !this.open_groups.remove(&start) {
                this.open_groups.insert(start);
            }
            this.list.remeasure_items(this.log.work(start).unwrap_or(start..start + 1));
            cx.notify();
        });
        fold(("talk-group", start), open, Lucide::Wrench, summary(items), works.then_some("in_progress"), cx)
            .on_click(toggle)
            .into_any_element()
    }

    fn render_content(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(item) = self.log.items.get(ix) else { return div().into_any_element() };
        let theme = cx.theme();
        let (muted, border, radius) = (theme.muted_foreground, theme.border, theme.radius_lg);
        match item {
            Item::Question { state, questions, answers } => {
                let note = match state.as_str() {
                    "declined" => Some("You did not answer."),
                    "cancelled" => Some("The question was cancelled."),
                    _ => None,
                };
                let rows = questions.iter().enumerate().map(|(n, q)| {
                    let id = gpui::SharedString::from(format!("talk-q-{ix}-{n}"));
                    answered_question(q, answers.get(n), id, self.app.clone(), cx)
                });
                let note = note.map(|n| div().text_xs().text_color(muted).child(n));
                v_flex().gap_2().children(rows).children(note).into_any_element()
            }
            Item::User(text) if !text.starts_with(WAKE_PREFIX) => div()
                .px_3()
                .py_2()
                .rounded(radius)
                .bg(theme.secondary)
                .text_sm()
                .child(markdown(("talk-user", ix), text.clone()))
                .into_any_element(),
            Item::Agent(text) => div().text_sm().child(markdown(("talk-agent", ix), text.clone())).into_any_element(),
            Item::Thought(text) | Item::Context(text) | Item::User(text) => {
                let (icon, label) = match item {
                    Item::Context(_) => (Lucide::BookOpen, "Instructions and memory of the project"),
                    Item::User(_) => (Lucide::Kanban, "Message of Kartaro"),
                    _ => (Lucide::Brain, "Thinking"),
                };
                let open = self.open.contains(&ix);
                v_flex()
                    .gap_1()
                    .child(self.fold_item(ix, open, icon, label.into(), None, cx))
                    .when(open, |d| {
                        d.child(
                            div()
                                .pl_6()
                                .text_xs()
                                .text_color(muted)
                                .child(markdown(("talk-thought", ix), text.clone())),
                        )
                    })
                    .into_any_element()
            }
            Item::Tool(tool) => {
                // A change of a file is important, so its diff shows at once.
                let diff = tool.has_diff();
                let open = self.open.contains(&ix) != diff;
                let title = if tool.title.is_empty() { "Tool" } else { &tool.title };
                v_flex()
                    .rounded(radius)
                    .border_1()
                    .border_color(border)
                    .px_3()
                    .py_1p5()
                    .gap_1p5()
                    .child(self.fold_item(ix, open, Lucide::Wrench, title.to_string(), Some(&tool.status), cx))
                    .when(open, |d| d.child(tool_body(tool, cx)))
                    .into_any_element()
            }
            Item::Plan(steps) => v_flex()
                .gap_1()
                .text_sm()
                .children(steps.iter().map(|(text, status)| {
                    let done = status == "completed";
                    h_flex()
                        .gap_2()
                        .items_start()
                        .child(div().pt_1().child(status_icon(status, cx)))
                        .child(div().flex_1().min_w_0().when(done, |d| d.text_color(muted)).child(text.clone()))
                }))
                .into_any_element(),
            Item::Note(text) => h_flex()
                .gap_2()
                .text_xs()
                .text_color(muted)
                .child(Icon::new(IconName::Info).xsmall())
                .child(div().flex_1().min_w_0().child(text.clone()))
                .into_any_element(),
        }
    }

    /// The first line of the item `ix`, which opens and closes with a click.
    fn fold_item(
        &self,
        ix: usize,
        open: bool,
        icon: Lucide,
        title: String,
        status: Option<&str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let toggle = cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
            if !this.open.remove(&ix) {
                this.open.insert(ix);
            }
            this.list.remeasure_items(ix..ix + 1);
            cx.notify();
        });
        fold(("talk-fold", ix), open, icon, title, status, cx).on_click(toggle).into_any_element()
    }

    /// The question of the agent, with one button for each option.
    fn render_permission(&self, request: &AcpRequest, cx: &mut Context<Self>) -> AnyElement {
        let body: serde_json::Value = serde_json::from_str(&request.body).unwrap_or_default();
        // The request can have only the ID of a tool call that the conversation shows already.
        let id = body["toolCall"]["toolCallId"].as_str().unwrap_or_default();
        let known = self.log.items.iter().rev().find_map(|i| match i {
            Item::Tool(t) if t.id == id => Some(t.clone()),
            _ => None,
        });
        let mut tool = known.unwrap_or_default();
        tool.change(&body["toolCall"]);
        let (request, app) = (request.id, self.app.clone());
        let options = body["options"].as_array().cloned().unwrap_or_default();
        let buttons = options.into_iter().enumerate().filter_map(|(n, option)| {
            let value = option["optionId"].as_str()?.to_string();
            let label = option["name"].as_str().unwrap_or(&value).to_string();
            let app = app.clone();
            let button = Button::new(gpui::ElementId::NamedInteger(format!("permission-{request}").into(), n as u64));
            let button = button.label(label).small().on_click(move |_, _, cx| {
                let _ = app.update(cx, |app, cx| app.write(cx, |svc| svc.answer_permission(request, &value)));
            });
            Some(if option["kind"] == "allow_once" { button.primary() } else { button.outline() })
        });
        let title = if tool.title.is_empty() { "use a tool".to_string() } else { tool.title.clone() };
        div()
            .flex_none()
            .px_4()
            .py_1p5()
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(TEXT_W))
                    .mx_auto()
                    .gap_2()
                    .p_3()
                    .rounded(cx.theme().radius_lg)
                    .border_1()
                    .border_color(theme::question_color())
                    .child(
                        h_flex()
                            .gap_2()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .child(Icon::new(IconName::Bell).small().text_color(theme::question_color()))
                            .child(div().flex_1().min_w_0().child(format!("The agent asks for permission: {title}"))),
                    )
                    .child(
                        div()
                            .id(("permission-body", request as u64))
                            .max_h(px(220.))
                            .overflow_y_scroll()
                            .child(tool_body(&tool, cx)),
                    )
                    .child(h_flex().gap_2().flex_wrap().children(buttons)),
            )
            .into_any_element()
    }

    fn render_input(&self, input: &Entity<TextareaState>, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let queued = self.requests.iter().filter(|r| r.kind == AcpRequestKind::Message).count();
        let mut notes = Vec::new();
        if !self.running() {
            notes.push("The conversation ended. A message starts the agent again.".to_string());
        }
        if queued > 0 {
            notes.push(format!("{queued} waiting for the end of the turn"));
        }
        let (id, session) = (self.id, self.session.id);
        let (send_app, stop_app) = (self.app.clone(), self.app.clone());
        let working = matches!(self.state(), TerminalState::Working | TerminalState::Asks);
        let send = Button::new("talk-send").label("Send").primary().small().on_click(move |_, window, cx| {
            let _ = send_app.update(cx, |app, cx| app.send_message(id, window, cx));
        });
        let stop = Button::new("talk-stop").label("Stop turn").outline().small().on_click(move |_, _, cx| {
            let _ = stop_app.update(cx, |app, cx| app.send_talk(session, AcpRequestKind::Cancel, cx));
        });
        let buttons = h_flex()
            .gap_2()
            .child(div().flex_1().text_xs().text_color(muted).child(notes.join(" · ")))
            .when(working, |d| d.child(stop))
            .child(send);
        let column = v_flex().w_full().max_w(px(TEXT_W)).mx_auto().gap_1p5();
        let field = self.with_menu(Textarea::new(input), cx);
        let column = column.child(field).child(buttons).child(self.render_facts(cx));
        div().flex_none().px_4().py_2().child(column).into_any_element()
    }

    /// The line below the field: the agent, the model, the effort, the context, the cost and the limit.
    fn render_facts(&self, cx: &App) -> Div {
        let agent = &self.session.agent;
        let name = self
            .app
            .read_with(cx, |app, _| app.agent_name(agent, self.session.member))
            .unwrap_or_else(|_| agent.clone());
        // Each item starts with its separator, so a narrow window breaks the line between two items.
        let item = |text: String| div().child(format!("· {text}"));
        let cost = self.log.cost_text().map(|cost| {
            item(cost).id("talk-cost").tooltip(tooltip_text(
                "Total of this conversation, reported by the agent. With a subscription, it is not a charge.",
            ))
        });
        let limits = self
            .log
            .limit_text(now(), &local_zone())
            .map(|(text, times)| item(text).id("talk-limits").tooltip(tooltip_text(times)));
        h_flex()
            .flex_wrap()
            .gap_x_1()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(div().child(name))
            .children(self.log.facts().into_iter().map(item))
            .children(cost)
            .children(limits)
    }
}

fn render_form(form: &Entity<AnswerForm>, cx: &App) -> AnyElement {
    let body = div()
        .id(("talk-question", form.entity_id()))
        .w_full()
        .max_w(px(TEXT_W))
        .max_h(px(420.))
        .overflow_y_scroll()
        .mx_auto()
        .p_3()
        .rounded(cx.theme().radius_lg)
        .border_1()
        .border_color(theme::question_color())
        .child(form.clone());
    div().flex_none().px_4().py_1p5().child(body).into_any_element()
}

/// A line that opens and closes a part of the conversation.
fn fold(
    id: impl Into<ElementId>,
    open: bool,
    icon: Lucide,
    title: String,
    status: Option<&str>,
    cx: &App,
) -> Stateful<Div> {
    h_flex()
        .id(id)
        .gap_2()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .cursor_pointer()
        .child(Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).xsmall())
        .child(Icon::new(icon).xsmall())
        .child(div().flex_1().min_w_0().truncate().child(title))
        .children(status.map(|s| status_icon(s, cx)))
}

fn status_icon(status: &str, cx: &App) -> Icon {
    let (icon, color) = match status {
        "completed" => (Lucide::CircleCheck, theme::hex(theme::GREEN)),
        "failed" => (Lucide::CircleX, cx.theme().danger),
        "in_progress" => (Lucide::LoaderCircle, theme::hex(theme::GREEN)),
        _ => (Lucide::Clock, cx.theme().muted_foreground),
    };
    Icon::new(icon).xsmall().text_color(color)
}

/// The arguments, the output and the changes of a tool call.
fn tool_body(tool: &Tool, cx: &App) -> Div {
    let theme = cx.theme();
    let code = |text: &str| {
        div().w_full().font_family(theme.mono_font_family.clone()).text_xs().child(text.to_string()).into_any_element()
    };
    let mut parts = Vec::new();
    if !tool.input.is_empty() && !tool.has_diff() {
        parts.push(code(&tool.input));
    }
    for part in &tool.parts {
        match part {
            Part::Text(text) => {
                parts.push(div().text_color(theme.muted_foreground).child(code(text)).into_any_element())
            }
            Part::Diff { path, lines } => {
                parts.push(div().text_xs().text_color(theme.muted_foreground).child(path.clone()).into_any_element());
                let lines = lines.iter().map(|(mark, line)| {
                    let color = match mark {
                        '+' => Some(theme::hex(theme::GREEN)),
                        '-' => Some(theme.danger),
                        _ => None,
                    };
                    div().when_some(color, |d, c| d.bg(c.opacity(0.12))).child(code(&format!("{mark} {line}")))
                });
                parts.push(v_flex().w_full().children(lines).into_any_element());
            }
        }
    }
    v_flex().w_full().min_w_0().gap_1p5().children(parts)
}

impl KartaroApp {
    /// The header of a conversation: its state, its name and the button that ends it.
    pub(in crate::app) fn talk_header(&self, talk: &Entity<Conversation>, cx: &mut Context<Self>) -> Div {
        let t = talk.read(cx);
        let (id, running) = (t.id, t.running());
        let (title, text) = (t.title.clone(), t.state_text());
        let (delete, session) = (t.chat() && !running, t.session.id);
        // The next event wakes the coordinator in this conversation, so it stays.
        let fixed = delete && self.coordinator_chat() == Some(session);
        let icon = match t.chat() {
            true => chat_icon(t.state(), text, id, cx),
            false => state_icon(t.state(), ("talk-header-state", id), cx),
        };
        h_flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .child(icon)
            .child(div().min_w_0().truncate().text_sm().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(div().min_w_0().truncate().text_xs().text_color(cx.theme().muted_foreground).child(text))
            .child(div().flex_1())
            .children((!fixed).then(|| {
                Button::new(("talk-close", id))
                    .label(match (running, delete) {
                        (true, _) => "End conversation",
                        (false, true) => "Delete…",
                        (false, false) => "Close",
                    })
                    .outline()
                    .small()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if delete { this.ask_delete_chat(session, window, cx) } else { this.close_talk(id, window, cx) }
                    }))
            }))
    }
}
