//! Agent questions in the task dialog: the answer form for the open question,
//! and the read-only view of answered questions.

use gpui::FontWeight;
use gpui::prelude::*;
use gpui::{AnyElement, Context, SharedString, Window, div, px};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::Input;
use gpui_component::radio::Radio;
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex};
use kartaro_core::{Answer, Comment, Question};

use super::KartaroApp;

/// The selections of the answer form. It belongs to one question comment.
pub(super) struct AnswerForm {
    comment_id: i64,
    /// For each question, the indexes of the selected options.
    selected: Vec<Vec<usize>>,
    error: Option<SharedString>,
}

impl KartaroApp {
    /// The form for the open question: radios or checkboxes, an "Other" field for each question,
    /// and "Send answer".
    pub(super) fn render_answer_form(&mut self, c: &Comment, cx: &mut Context<Self>) -> AnyElement {
        let form = self.answer_form.as_ref().filter(|f| f.comment_id == c.id);
        let error = form.and_then(|f| f.error.clone());
        let mut list = v_flex().gap_3().pt_1();
        for (qi, q) in c.questions.iter().enumerate() {
            let selected = form.and_then(|f| f.selected.get(qi)).cloned().unwrap_or_default();
            let mut options = v_flex().gap_1p5();
            for (oi, o) in q.options.iter().enumerate() {
                let checked = selected.contains(&oi);
                let id = ("answer", qi * 10 + oi);
                let multi = q.multi_select;
                let n = c.questions.len();
                let cid = c.id;
                let on_click = cx.listener(move |this, _: &bool, _, cx| this.toggle_option(cid, n, qi, oi, multi, cx));
                let description = (!o.description.is_empty())
                    .then(|| div().text_xs().text_color(cx.theme().muted_foreground).child(o.description.clone()));
                options = if multi {
                    options.child(
                        Checkbox::new(id)
                            .label(o.label.clone())
                            .checked(checked)
                            .children(description)
                            .on_click(on_click),
                    )
                } else {
                    options.child(
                        Radio::new(id).label(o.label.clone()).checked(checked).children(description).on_click(on_click),
                    )
                };
            }
            list = list.child(
                v_flex()
                    .gap_2()
                    .child(question_title(q, cx))
                    .child(options)
                    .child(Input::new(&self.answer_others[qi]).small()),
            );
        }
        list.children(error.map(|e| div().text_sm().text_color(cx.theme().danger).child(e)))
            .child(
                h_flex().child(
                    Button::new("send-answer")
                        .icon(IconName::Check)
                        .label("Send answer")
                        .primary()
                        .small()
                        .on_click(cx.listener(|this, _, window, cx| this.send_answer(window, cx))),
                ),
            )
            .into_any_element()
    }

    fn toggle_option(&mut self, comment_id: i64, n: usize, qi: usize, oi: usize, multi: bool, cx: &mut Context<Self>) {
        if self.answer_form.as_ref().is_none_or(|f| f.comment_id != comment_id) {
            self.answer_form = Some(AnswerForm { comment_id, selected: vec![Vec::new(); n], error: None });
        }
        let Some(form) = &mut self.answer_form else { return };
        let sel = &mut form.selected[qi];
        if let Some(p) = sel.iter().position(|&s| s == oi) {
            sel.remove(p);
        } else {
            if !multi {
                sel.clear();
            }
            sel.push(oi);
            sel.sort_unstable();
        }
        form.error = None;
        cx.notify();
    }

    /// Sends the answers of the form. The core checks them against the question.
    fn send_answer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = &self.detail else { return };
        let Some(c) = d.comment_list.iter().rev().find(|c| c.kind == kartaro_core::CommentKind::Question) else {
            return;
        };
        let (reference, cid) = (d.task.reference.clone(), c.id);
        let form = self.answer_form.as_ref().filter(|f| f.comment_id == cid);
        let answers: Vec<Answer> = c
            .questions
            .iter()
            .enumerate()
            .map(|(qi, q)| {
                let selected = form
                    .and_then(|f| f.selected.get(qi))
                    .map(|s| s.iter().filter_map(|&oi| q.options.get(oi).map(|o| o.label.clone())).collect())
                    .unwrap_or_default();
                let other = self.answer_others[qi].read(cx).value().trim().to_string();
                Answer { selected, other: (!other.is_empty()).then_some(other) }
            })
            .collect();
        match self.try_write(cx, |svc| svc.answer(&reference, &answers)) {
            Ok(_) => self.clear_answer_form(window, cx),
            Err(e) => {
                let n = answers.len();
                let form = self.answer_form.get_or_insert(AnswerForm {
                    comment_id: cid,
                    selected: vec![Vec::new(); n],
                    error: None,
                });
                form.error = Some(e.to_string().into());
                cx.notify();
            }
        }
    }

    /// Clears the selections and the "Other" fields.
    pub(super) fn clear_answer_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.answer_form = None;
        for input in &self.answer_others {
            input.update(cx, |s, cx| s.set_value("", window, cx));
        }
    }
}

/// An answered question: the questions with the options, and the selected options marked.
pub(super) fn render_answered(q: &Comment, answer: Option<&Comment>, cx: &Context<KartaroApp>) -> AnyElement {
    let mut list = v_flex().gap_2().pt_1();
    for (qi, question) in q.questions.iter().enumerate() {
        let a = answer.and_then(|a| a.answers.get(qi));
        let mut pills = h_flex().gap_1().flex_wrap();
        for o in &question.options {
            let chosen = a.is_some_and(|a| a.selected.contains(&o.label));
            pills = pills.child(pill(o.label.clone(), chosen, cx));
        }
        if let Some(other) = a.and_then(|a| a.other.clone()) {
            pills = pills.child(pill(other, true, cx));
        }
        list = list.child(v_flex().gap_1().child(question_title(question, cx)).child(pills));
    }
    list.into_any_element()
}

/// The header chip and the question text.
fn question_title(q: &Question, cx: &Context<KartaroApp>) -> impl IntoElement + use<> {
    h_flex()
        .gap_2()
        .items_start()
        .when(!q.header.is_empty(), |d| {
            d.child(
                div()
                    .flex_none()
                    .px_1p5()
                    .rounded(px(4.))
                    .text_xs()
                    .bg(cx.theme().muted)
                    .text_color(cx.theme().muted_foreground)
                    .child(q.header.clone()),
            )
        })
        .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(q.question.clone()))
}

/// An option label. A chosen option has the accent color and a check icon.
fn pill(label: String, chosen: bool, cx: &Context<KartaroApp>) -> impl IntoElement + use<> {
    let t = cx.theme();
    h_flex()
        .gap_1()
        .px_2()
        .py_0p5()
        .rounded(px(10.))
        .text_xs()
        .border_1()
        .when(chosen, |d| d.border_color(t.primary).text_color(t.primary).child(Icon::new(IconName::Check).xsmall()))
        .when(!chosen, |d| d.border_color(t.border).text_color(t.muted_foreground))
        .child(label)
}
