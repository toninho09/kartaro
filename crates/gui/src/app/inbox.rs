//! The "Waiting for me" feed: the open questions of the agents, newest first. Each item shows
//! the answer form, so the user answers from the feed (G-64).
//! Doc: docs/gui/layout/views.md

use gpui::FontWeight;
use gpui::prelude::*;
use gpui::{AnyElement, Context, SharedString, Window, div, linear_color_stop, linear_gradient};
use gpui_component::button::Button;
use gpui_component::{ActiveTheme, Icon, IconName, Sizable};
use gpui_component::{h_flex, v_flex};
use kartaro_core::{InboxItem, Status, age, now};

use super::detail::rich_text;
use super::question::AnswerForm;
use super::{KartaroApp, owner_chip, tooltip_text};
use crate::theme;
use crate::theme::px;

/// The height of a collapsed description.
const COLLAPSED_H: f32 = 96.;

/// `true` when a description does not fit in the collapsed height.
fn is_long(description: &str) -> bool {
    description.trim().lines().count() > 4 || description.chars().count() > 320
}

impl KartaroApp {
    /// Makes the forms agree with the items of the feed. A new question makes a new form. An
    /// item that leaves the feed (for example an answered question) drops its form. The search box
    /// and a selected project only hide items: their forms stay, so the text that the user typed stays too.
    pub(super) fn sync_inbox_forms(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.project().is_none() && self.search.read(cx).value().trim().is_empty() {
            self.inbox_forms.retain(|f| self.inbox.iter().any(|i| i.question.id == f.read(cx).id));
        }
        let app = cx.weak_entity();
        for item in &self.inbox {
            let known = self.inbox_forms.iter().any(|f| f.read(cx).id == item.question.id);
            if known {
                continue;
            }
            let form = cx.new(|cx| AnswerForm::new(app.clone(), &item.task.reference, &item.question, window, cx));
            self.inbox_forms.push(form);
        }
    }

    /// The feed: the terminals that rang the bell (G-88), then the questions. The empty message
    /// shows when nothing waits.
    pub(super) fn render_inbox(&self, cx: &mut Context<Self>) -> AnyElement {
        let bells = self.render_bell_items(cx);
        let plans = self.render_plan_items(cx);
        let notes = self.render_note_items(cx);
        let theme = cx.theme();
        if self.inbox.is_empty() && bells.is_empty() && plans.is_empty() && notes.is_empty() {
            let green = theme::hex(theme::GREEN);
            return v_flex()
                .flex_1()
                .h_full()
                .items_center()
                .justify_center()
                .gap_3()
                .child(
                    div()
                        .size(px(56.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(green.opacity(0.14))
                        .border_1()
                        .border_color(green.opacity(0.3))
                        .child(Icon::new(IconName::CircleCheck).large().text_color(green)),
                )
                .child(div().text_base().font_weight(FontWeight::SEMIBOLD).child("All clear"))
                .child(div().text_sm().text_color(theme.muted_foreground).child("No question waits for you."))
                .into_any_element();
        }
        // The feed is a centered column (G-78).
        h_flex()
            .flex_1()
            .h_full()
            .min_w_0()
            .min_h_0()
            .justify_center()
            .child(
                v_flex()
                    .id("inbox")
                    .w_full()
                    .min_w_0()
                    .max_w(px(760.))
                    .h_full()
                    .min_h_0()
                    .gap_3()
                    .px_1()
                    .py_1()
                    .overflow_y_scroll()
                    .children(bells)
                    .children(self.inbox.iter().map(|item| self.render_inbox_item(item, cx)))
                    .children(plans)
                    .children(notes),
            )
            .into_any_element()
    }

    /// One item of the feed: the card reference, the project, the agent and the age of the
    /// question; the title of the card (a click opens the card); the description of the card;
    /// then the answer form.
    fn render_inbox_item(&self, item: &InboxItem, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let task = &item.task;
        let question = &item.question;
        let form = self.inbox_forms.iter().find(|f| f.read(cx).id == question.id);
        let question_color = theme::question_color();
        let status_icon = theme::status_icon(Status::AwaitingHuman, cx).xsmall();
        let mono = theme.mono_font_family.clone();
        let reference: SharedString = task.reference.clone().into();
        let id = format!("inbox-{}", question.id);
        let the_age = age(question.created_at, now());
        // The description is Markdown, the same view as the task dialog.
        // A long description starts collapsed, so the question and its answer stay in view.
        let long = is_long(&task.description);
        let question_id = question.id;
        let expanded = self.inbox_expanded.contains(&question_id);
        let description = (!task.description.trim().is_empty()).then(|| {
            let text = rich_text(format!("{id}-description"), &task.description, cx.weak_entity(), cx);
            v_flex()
                .w_full()
                .gap_1()
                .items_start()
                .child(
                    div()
                        .w_full()
                        .text_sm()
                        .when(long && !expanded, |d| d.max_h(px(COLLAPSED_H)).overflow_hidden())
                        .child(text),
                )
                .when(long, |d| {
                    d.child(
                        Button::new(("show-more", question_id as u64))
                            .label(if expanded { "Show less" } else { "Show more" })
                            .outline()
                            .xsmall()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !this.inbox_expanded.remove(&question_id) {
                                    this.inbox_expanded.insert(question_id);
                                }
                                cx.notify();
                            })),
                    )
                })
        });
        let header = h_flex()
            .flex_none()
            .gap_2()
            .items_center()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(status_icon)
            .child(div().font_weight(FontWeight::MEDIUM).font_family(mono).child(task.reference.clone()))
            .child(div().child(task.project.clone()))
            .child(owner_chip(&question.author, format!("{id}-owner"), cx))
            .child(div().flex_1())
            .child(
                div()
                    .id(SharedString::from(format!("{id}-age")))
                    .tooltip(tooltip_text(format!("The agent asked {the_age} ago")))
                    .child(the_age),
            );
        let title = div()
            .id(SharedString::from(format!("{id}-title")))
            .text_base()
            .font_weight(FontWeight::SEMIBOLD)
            .cursor_pointer()
            .hover(move |d| d.text_color(theme.primary))
            .tooltip(tooltip_text("Open the card"))
            .on_click(cx.listener(move |this, _, window, cx| {
                let _ = this.open_reference(&reference, window, cx);
            }))
            .child(crate::app::widgets::plain_title(&task.title));
        h_flex()
            .flex_none()
            .w_full()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(theme.border)
            .bg(linear_gradient(
                90.,
                linear_color_stop(theme.popover.blend(question_color.opacity(0.07)), 0.),
                linear_color_stop(theme.popover, 0.35),
            ))
            .shadow(theme::card_shadow(cx))
            .overflow_hidden()
            .relative()
            // The strip of the cards in `awaiting_human`.
            .child(super::board::attention_bar(question_color))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .px_4()
                    .py_3()
                    .child(header)
                    .child(title)
                    .children(description)
                    .children(form.cloned()),
            )
    }
}
