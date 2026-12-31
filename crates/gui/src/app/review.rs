//! "To review": the cards in Review of all projects, in one list.
//! A reload puts them in the Review column, so the cursor and the filter are the same as on the board.
//! Doc: docs/gui/layout/views.md

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, SharedString, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex};
use kartaro_core::{Status, Task, age, now};

use super::KartaroApp;
use super::agents::{Row, agent_row};
use crate::app::workflow::approved_count;
use crate::theme;
use crate::theme::px;

/// The size of the code of a card and the result of its check, for example `+24 −6 · check passed`.
fn code_text(t: &Task) -> String {
    let Some((added, removed)) = t.code_stat else { return "No code".into() };
    let check = match &t.check {
        Some(check) => format!(" · {}", check.text()),
        None if t.checked => " · check passed".into(),
        None => String::new(),
    };
    format!("+{added} −{removed}{check}")
}

impl KartaroApp {
    /// The reference of the selected card, when it is in Review.
    pub(super) fn selected_in_review(&self) -> Option<String> {
        self.selected().filter(|t| t.status == Status::Review).map(|t| t.reference.clone())
    }

    pub(super) fn render_review(&self, cx: &mut Context<Self>) -> AnyElement {
        let tasks = &self.columns[Status::Review.index()];
        let muted = cx.theme().muted_foreground;
        if tasks.is_empty() {
            return v_flex()
                .flex_1()
                .h_full()
                .items_center()
                .justify_center()
                .gap_2()
                .child(Icon::new(IconName::Eye).large().text_color(muted))
                .child(div().text_base().font_weight(FontWeight::SEMIBOLD).child("Nothing to review"))
                .child(div().text_sm().text_color(muted).child("The cards that agents finish show here."))
                .into_any_element();
        }
        let accent = theme::hex(theme::ACCENT);
        let last = tasks.len() - 1;
        let radius = cx.theme().radius_lg;
        let rows: Vec<AnyElement> = tasks
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let selected = self.cursor.1 == i;
                let marked = selected || self.selection.contains(&t.id);
                div()
                    .relative()
                    .flex_none()
                    .when(marked, |d| d.bg(accent.opacity(0.08)))
                    // The scroll area does not cut the corners of its rows.
                    .when(i == 0, |d| d.rounded_t(radius))
                    .when(i == last, |d| d.rounded_b(radius))
                    .child(agent_row(self.review_row(t, cx), i < last, cx))
                    // The bar of the selected row, as in the palette.
                    .when(selected, |d| {
                        d.child(
                            div().absolute().left_0().top(px(10.)).bottom(px(10.)).w(px(2.)).rounded_full().bg(accent),
                        )
                    })
                    .into_any_element()
            })
            .collect();
        // The rows are the direct children of the scroll area, so `select` can scroll to one.
        let list = v_flex()
            .id("review-list")
            .w_full()
            .max_h_full()
            .overflow_y_scroll()
            .track_scroll(&self.review_scroll)
            .rounded(cx.theme().radius_lg)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().popover)
            .shadow(theme::card_shadow(cx))
            .children(rows);
        h_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .min_h_0()
            .items_start()
            .justify_center()
            .child(div().w_full().max_w(px(860.)).h_full().min_h_0().p_1().child(list))
            .into_any_element()
    }

    /// The seal and "Approved by <agent>" of a card that the reviewer agent approved. With 2 or
    /// more reviewers, their names; before all of them approve, the count.
    fn approval_line(&self, task_id: i64, cx: &gpui::App) -> Option<AnyElement> {
        let progress = self.review_progress.get(&task_id);
        let agents = self.agent_approvals.get(&task_id);
        let (text, color) = match (agents, progress) {
            (Some(agents), progress) => {
                let names = progress.map(|list| list.iter().map(|r| r.name.clone()).collect::<Vec<_>>());
                let names = names.unwrap_or_else(|| agents.clone()).join(", ");
                let held = if self.held_merges.contains(&task_id) { ". Waits for your merge" } else { "" };
                (format!("Approved by {names}{held}"), theme::text_color(theme::hex(theme::GREEN), cx))
            }
            (None, Some(list)) => {
                (format!("{} of {} approved", approved_count(list), list.len()), cx.theme().muted_foreground)
            }
            (None, None) => return None,
        };
        let line = h_flex()
            .gap_1()
            .min_w_0()
            .children(agents.and_then(|_| self.approval_mark(task_id, cx)))
            .child(div().min_w_0().truncate().text_color(color).child(text))
            .child(div().flex_none().text_color(cx.theme().muted_foreground).child("·"));
        Some(line.into_any_element())
    }

    pub(super) fn review_row(&self, t: &Task, cx: &mut Context<Self>) -> Row {
        let (approve, request) = (t.reference.clone(), t.reference.clone());
        let label = self.approve_label(&t.project, t.id, t.plan_review);
        let request = Button::new(("review-request", t.id as u64))
            .label("Request changes")
            .ghost()
            .xsmall()
            .tooltip("Request changes (Shift+R)")
            .on_click(cx.listener(move |this, _, window, cx| this.request_changes_from_card(&request, window, cx)));
        let approve = Button::new(("review-approve", t.id as u64))
            .icon(IconName::Check)
            .label("Approve")
            .outline()
            .xsmall()
            .tooltip(format!("{label} (Shift+A)"))
            .on_click(cx.listener(move |this, _, window, cx| this.approve(&approve, window, cx)));
        Row {
            id: SharedString::from(format!("review-{}", t.id)),
            icon: theme::status_icon(Status::Review, cx).xsmall().into_any_element(),
            agent: t.owner.clone().unwrap_or_default(),
            member: None,
            reference: Some(t.reference.clone()),
            title: t.title.clone(),
            project: t.project.clone(),
            label: self.projects.iter().find(|p| p.key == t.project).map_or(&t.project, |p| &p.name).clone(),
            time: age(t.status_at, now()),
            mark: self.approval_line(t.id, cx),
            detail: Some(code_text(t)),
            danger: false,
            actions: vec![request.into_any_element(), approve.into_any_element()],
        }
    }
}
