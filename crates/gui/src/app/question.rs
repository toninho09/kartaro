//! Agent questions: the answer form for the open question (a view that the task dialog shows),
//! and the read-only view of answered questions.
//! Doc: docs/gui/task-dialog/activity.md

use gpui::FontWeight;
use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, EventEmitter, KeyUpEvent, SharedString, WeakEntity, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, InputState};
use gpui_component::radio::Radio;
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex};
use kartaro_core::{Answer, Comment, Question, TalkQuestion, TaskDetail};

use super::KartaroApp;
use super::detail::rich_text;
use crate::theme;
use crate::theme::px;

/// The events of the answer form.
pub(super) enum AnswerFormEvent {
    /// The core accepted the answers.
    Sent,
}

/// The form for the open question of one task or one conversation: for each question, radios or checkboxes and an
/// "Other" field, then "Send answer". The core checks the answers.
pub(super) struct AnswerForm {
    /// The board view. It sends the answers to the core.
    app: WeakEntity<KartaroApp>,
    /// The task of the question. `None` for a question in a conversation.
    reference: Option<SharedString>,
    /// The plan of the question.
    plan: Option<i64>,
    /// The id of the question comment, of the request in a conversation or of the question of a plan.
    pub(super) id: i64,
    /// The text above the questions.
    message: String,
    questions: Vec<Question>,
    /// For each question: it accepts an answer that is not an option.
    other: Vec<bool>,
    /// For each question, the indexes of the selected options.
    selected: Vec<Vec<usize>>,
    /// The "Other" field of each question.
    others: Vec<Entity<InputState>>,
    /// The last error of "Send answer".
    error: Option<SharedString>,
}

impl AnswerForm {
    /// Makes the form for the questions of the comment `c` of the task `reference`.
    pub(super) fn new(
        app: WeakEntity<KartaroApp>,
        reference: &str,
        c: &Comment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let ask = TalkQuestion::new(c.questions.clone());
        Self::with(app, Some(reference.to_string().into()), c.id, ask, window, cx)
    }

    /// Makes the form for the question `id` of a conversation (P-83).
    pub(super) fn for_talk(
        app: WeakEntity<KartaroApp>,
        id: i64,
        ask: TalkQuestion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::with(app, None, id, ask, window, cx)
    }

    /// Makes the form for the question `id` of the plan `plan`.
    pub(super) fn for_plan(
        app: WeakEntity<KartaroApp>,
        plan: i64,
        id: i64,
        questions: Vec<Question>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut form = Self::with(app, None, id, TalkQuestion::new(questions), window, cx);
        form.plan = Some(plan);
        form
    }

    fn with(
        app: WeakEntity<KartaroApp>,
        reference: Option<SharedString>,
        id: i64,
        ask: TalkQuestion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = |q: &Question, cx: &mut Context<Self>, window: &mut Window| {
            let hint = if q.options.is_empty() { "Your answer…" } else { "Other answer…" };
            // A card always had this hint.
            let hint = if reference.is_some() { "Other answer…" } else { hint };
            cx.new(|cx| InputState::new(window, cx).placeholder(hint))
        };
        let others = ask.questions.iter().map(|q| input(q, cx, window)).collect();
        Self {
            app,
            reference,
            plan: None,
            id,
            message: ask.message,
            selected: vec![Vec::new(); ask.questions.len()],
            questions: ask.questions,
            other: ask.other,
            others,
            error: None,
        }
    }

    /// `true` when an "Other" field has text. The board asks before it closes the form.
    pub(super) fn has_text(&self, cx: &gpui::App) -> bool {
        self.others.iter().any(|i| !i.read(cx).value().trim().is_empty())
    }

    /// Selects the option `oi` of the question `qi`, or clears it. With no option, the "Other" text
    /// is the full answer.
    fn toggle_option(&mut self, qi: usize, oi: usize, multi: bool, cx: &mut Context<Self>) {
        let sel = &mut self.selected[qi];
        if let Some(p) = sel.iter().position(|&s| s == oi) {
            sel.remove(p);
        } else {
            if !multi {
                sel.clear();
            }
            sel.push(oi);
            sel.sort_unstable();
        }
        self.error = None;
        cx.notify();
    }

    /// Sends the answers. The core checks them against the questions.
    fn send_answer(&mut self, cx: &mut Context<Self>) {
        let answers: Vec<Answer> = self
            .questions
            .iter()
            .enumerate()
            .map(|(qi, q)| {
                let selected =
                    self.selected[qi].iter().filter_map(|&oi| q.options.get(oi).map(|o| o.label.clone())).collect();
                let other = self.others[qi].read(cx).value().trim().to_string();
                Answer { selected, other: (!other.is_empty()).then_some(other) }
            })
            .collect();
        let sent = self.app.update(cx, |app, cx| match &self.reference {
            Some(reference) => app.submit_answer(reference, &answers, cx),
            None => match self.plan {
                Some(plan) => app.try_write(cx, |svc| svc.answer_plan(plan, &answers)),
                None => app.try_write(cx, |svc| svc.answer_question(self.id, &answers)),
            },
        });
        let result = match sent {
            Ok(result) => result,
            // The board view is released. The app is closing.
            Err(_) => return,
        };
        match result {
            Ok(()) => cx.emit(AnswerFormEvent::Sent),
            Err(e) => {
                self.error = Some(e.to_string().into());
                cx.notify();
            }
        }
    }
}

impl AnswerForm {
    /// The human does not want to answer a question of a conversation.
    fn skip(&mut self, cx: &mut Context<Self>) {
        let id = self.id;
        let _ = self.app.update(cx, |app, cx| app.write(cx, |svc| svc.decline_question(id)));
    }
}

impl EventEmitter<AnswerFormEvent> for AnswerForm {}

impl Render for AnswerForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut list = v_flex().gap_4().pt_1();
        if !self.message.is_empty() {
            list = list.child(div().text_sm().child(self.message.clone()));
        }
        let (border, hover, accent) = (cx.theme().border, cx.theme().muted, theme::hex(theme::ACCENT));
        for (qi, q) in self.questions.iter().enumerate() {
            let mut options = v_flex().gap_1p5();
            for (oi, o) in q.options.iter().enumerate() {
                let checked = self.selected[qi].contains(&oi);
                let id = format!("answer-{qi}-{oi}");
                let multi = q.multi_select;
                let on_click = cx.listener(move |this, _: &bool, _, cx| this.toggle_option(qi, oi, multi, cx));
                let description = (!o.description.is_empty())
                    .then(|| div().text_xs().text_color(cx.theme().muted_foreground).child(o.description.clone()));
                let control = if multi {
                    Checkbox::new(id)
                        .label(o.label.clone())
                        .checked(checked)
                        .children(description)
                        .on_click(on_click)
                        .into_any_element()
                } else {
                    // The label of a `Radio` is as wide as the full row, and starts after the circle.
                    // This padding is the circle and the gap, thus a long label stays in the tile.
                    Radio::new(id)
                        .pr(gpui::rems(1.5))
                        .label(o.label.clone())
                        .checked(checked)
                        .children(description)
                        .on_click(on_click)
                        .into_any_element()
                };
                // Each option is a tile. The selected tile has the accent color (G-78).
                options = options.child(
                    div()
                        .id(SharedString::from(format!("answer-tile-{qi}-{oi}")))
                        // A checked `Radio` ignores the click and the space key. The tile clears it.
                        .when(checked && !multi, |d| {
                            d.on_click(cx.listener(move |this, _, _, cx| this.toggle_option(qi, oi, multi, cx)))
                                .on_key_up(cx.listener(move |this, e: &KeyUpEvent, _, cx| {
                                    if e.keystroke.key == "space" {
                                        this.toggle_option(qi, oi, multi, cx);
                                    }
                                }))
                        })
                        .px_3()
                        .py_2()
                        .rounded(px(8.))
                        .border_1()
                        .when(checked, |d| d.border_color(accent.opacity(0.6)).bg(accent.opacity(0.08)))
                        .when(!checked, |d| d.border_color(border).hover(move |d| d.bg(hover.opacity(0.6))))
                        .child(control),
                );
            }
            list = list.child(
                v_flex()
                    .gap_2()
                    .child(question_title(q, SharedString::from(format!("answer-q-{qi}")), self.app.clone(), cx))
                    .child(options)
                    .when(self.other[qi], |d| d.child(Input::new(&self.others[qi]).small())),
            );
        }
        list.children(
            self.error
                .clone()
                .map(|e| div().text_sm().text_color(crate::theme::text_color(cx.theme().danger, cx)).child(e)),
        )
        .child(
            h_flex()
                .gap_2()
                .child(
                    Button::new("send-answer")
                        .icon(IconName::Check)
                        .label("Send answer")
                        .primary()
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| this.send_answer(cx))),
                )
                .when(self.reference.is_none() && self.plan.is_none(), |d| {
                    let skip = Button::new("skip-answer").label("Skip").outline().small();
                    d.child(
                        skip.tooltip("The agent continues without your answer")
                            .on_click(cx.listener(|this, _, _, cx| this.skip(cx))),
                    )
                }),
        )
    }
}

impl KartaroApp {
    /// Sends the answers of a task to the core. The board and the open task dialog reload.
    pub(super) fn submit_answer(
        &mut self,
        reference: &str,
        answers: &[Answer],
        cx: &mut Context<Self>,
    ) -> Result<(), kartaro_core::Error> {
        self.try_write(cx, |svc| svc.answer(reference, answers)).map(|_| ())
    }

    /// Makes the answer form agree with the open question of `d`. A new question makes a new
    /// form. No open question removes the form.
    pub(super) fn sync_answer_form(&mut self, d: &TaskDetail, window: &mut Window, cx: &mut Context<Self>) {
        let app = cx.weak_entity();
        match open_question(d) {
            Some(c) if self.answer_form.as_ref().is_none_or(|f| f.read(cx).id != c.id) => {
                self.answer_form = Some(cx.new(|cx| AnswerForm::new(app, &d.task.reference, c, window, cx)));
            }
            Some(_) => {}
            None => self.answer_form = None,
        }
    }
}

/// The last question of the task when it has no answer. `None` when the task does not ask.
/// The rule is in the core.
pub(crate) fn open_question(d: &TaskDetail) -> Option<&Comment> {
    kartaro_core::open_question(d.task.status, &d.comment_list)
}

/// An answered question: the questions with the options, and the selected options marked.
pub(super) fn render_answered(q: &Comment, answer: Option<&Comment>, cx: &Context<KartaroApp>) -> AnyElement {
    let mut list = v_flex().gap_2().pt_1();
    for (qi, question) in q.questions.iter().enumerate() {
        let a = answer.and_then(|a| a.answers.get(qi));
        let id = SharedString::from(format!("answered-q-{}-{qi}", q.id));
        // The human can keep the answer for the later tasks (P-43).
        let save = a.map(|a| {
            let text = kartaro_core::answer_note(question, a);
            Button::new(SharedString::from(format!("remember-{}-{qi}", q.id)))
                .icon(gpui_kit_assets::IconName::BookOpen)
                .label("Save to memory")
                .ghost()
                .xsmall()
                .tooltip("All the agents of the project read it")
                .on_click(cx.listener(move |this, _, _, cx| this.remember_answer(&text, cx)))
        });
        let answered = answered_question(question, a, id, cx.weak_entity(), cx);
        list = list.child(answered.child(h_flex().children(save)));
    }
    list.into_any_element()
}

/// A question with its options. The answer is marked.
pub(super) fn answered_question(
    question: &Question,
    answer: Option<&Answer>,
    id: SharedString,
    app: WeakEntity<KartaroApp>,
    cx: &App,
) -> gpui::Div {
    let mut pills = h_flex().gap_1().flex_wrap();
    for o in &question.options {
        let chosen = answer.is_some_and(|a| a.selected.contains(&o.label));
        pills = pills.child(pill(o.label.clone(), chosen, cx));
    }
    if let Some(other) = answer.and_then(|a| a.other.clone()) {
        pills = pills.child(pill(other, true, cx));
    }
    v_flex().gap_1().child(question_title(question, id, app, cx)).child(pills)
}

/// The header chip and the question text, with Markdown and clickable task references.
pub(super) fn question_title(
    q: &Question,
    id: SharedString,
    app: WeakEntity<KartaroApp>,
    cx: &App,
) -> impl IntoElement + use<> {
    let color = theme::question_color();
    h_flex()
        .gap_2()
        .items_start()
        // The question badge (G-78).
        .child(
            div()
                .size(px(18.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(color)
                .text_size(px(11.))
                .line_height(px(18.))
                .font_weight(FontWeight::BOLD)
                .text_color(gpui::black().opacity(0.8))
                .child("?"),
        )
        .when(!q.header.is_empty(), |d| {
            d.child(
                div()
                    .flex_none()
                    .px_2()
                    .rounded_full()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .bg(color.opacity(0.14))
                    .text_color(theme::text_color(color, cx))
                    .child(q.header.clone()),
            )
        })
        .child(div().flex_1().min_w_0().text_sm().font_weight(FontWeight::MEDIUM).child(rich_text(
            id,
            &q.question,
            app,
            cx,
        )))
}

/// An option label. A chosen option has the accent color and a check icon.
fn pill(label: String, chosen: bool, cx: &App) -> impl IntoElement + use<> {
    let t = cx.theme();
    h_flex()
        .min_w_0()
        .max_w_full()
        .gap_1()
        .px_2()
        .py_0p5()
        .rounded(px(10.))
        .text_xs()
        .border_1()
        .when(chosen, |d| d.border_color(t.primary).text_color(t.primary).child(Icon::new(IconName::Check).xsmall()))
        .when(!chosen, |d| d.border_color(t.border).text_color(t.muted_foreground))
        .child(div().min_w_0().child(label))
}
