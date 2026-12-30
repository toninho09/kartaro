//! The change proposal of an approved plan (G-c150): ask for changes, see the difference, approve or refuse it.
//! Doc: docs/gui/agents/plan-draft.md

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, Window, div, linear_color_stop, linear_gradient};
use gpui_component::WindowExt;
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Textarea, TextareaState};
use gpui_component::scroll::{Scrollbar, ScrollbarMode};
use gpui_component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::{
    Actor, PlanChange, PlanChangeCard, PlanChangeDependency, PlanChangeOp, PlanChangeRequestState, PlanProgress,
};

use super::super::{KartaroApp, section_label};
use super::panel::diff_lines;
use crate::theme;
use crate::theme::px;

/// The text of one dependency of a card in a proposal.
fn dependency_text(dep: &PlanChangeDependency, created: &[&PlanChangeCard]) -> String {
    match dep {
        PlanChangeDependency::Card(reference) => reference.clone(),
        PlanChangeDependency::New(n) => {
            created.get(n.saturating_sub(1)).map(|card| card.title.clone()).unwrap_or_else(|| format!("new card {n}"))
        }
    }
}

/// The lines of a card in a proposal, one fact on each line. The difference shows only the changed lines.
fn card_lines(card: &PlanChangeCard, created: &[&PlanChangeCard]) -> Vec<String> {
    let mut lines = vec![card.title.clone()];
    lines.extend(card.priority.map(|p| format!("Priority P{p}")));
    if !card.tags.is_empty() {
        lines.push(format!("Tags {}", card.tags.join(", ")));
    }
    lines.extend(card.waits_on.iter().map(|dep| format!("Waits for {}", dependency_text(dep, created))));
    lines.extend(card.description.lines().filter(|l| !l.trim().is_empty()).map(str::to_string));
    lines.extend(card.steps.iter().map(|s| format!("Step: {s}")));
    lines.extend(card.member.map(|id| format!("Member #{id}")));
    if let Some(reviewers) = &card.reviewers {
        let text = if reviewers.is_nobody() {
            "Reviewers: nobody".to_string()
        } else if reviewers.members.len() == 1 {
            "Reviewers: 1 member".to_string()
        } else {
            format!("Reviewers: {} members", reviewers.members.len())
        };
        lines.push(text);
    }
    lines
}

/// The operations of a proposal in the three groups of the screen.
struct Groups<'a> {
    created: Vec<&'a PlanChangeCard>,
    removed: Vec<&'a String>,
    changed: Vec<(&'a String, &'a PlanChangeCard)>,
}

fn groups(change: &PlanChange) -> Groups<'_> {
    let mut groups = Groups { created: Vec::new(), removed: Vec::new(), changed: Vec::new() };
    for op in &change.operations {
        match op {
            PlanChangeOp::Create { card } => groups.created.push(card),
            PlanChangeOp::Remove { reference } => groups.removed.push(reference),
            PlanChangeOp::Change { reference, card } => groups.changed.push((reference, card)),
        }
    }
    groups
}

type Submit = Rc<dyn Fn(&mut KartaroApp, String, &mut Context<KartaroApp>) -> bool>;

/// The texts of one change dialog.
struct ChangeDialog {
    title: String,
    hint: Option<String>,
    label: &'static str,
    danger: bool,
    prefill: String,
}

impl KartaroApp {
    /// The section of the change proposal on the page of an approved plan.
    pub(super) fn render_plan_change(&self, p: &PlanProgress, cx: &mut Context<Self>) -> Option<AnyElement> {
        if p.plan.archived {
            return None;
        }
        let id = p.plan.id;
        let theme = cx.theme();
        let danger = theme.danger;
        let mut blocks: Vec<AnyElement> = Vec::new();

        if let Some(change) = self.plan_changes.get(&id) {
            blocks.push(self.render_proposal(change, cx));
        }

        if let Some(error) = self.plan_change_errors.get(&id) {
            blocks.push(
                div()
                    .text_xs()
                    .text_color(danger)
                    .child(format!("The approval did not pass: {error}"))
                    .into_any_element(),
            );
        }

        if !self.plan_changes.contains_key(&id) {
            blocks.push(self.render_change_request(p, cx));
        }

        (!blocks.is_empty())
            .then(|| v_flex().gap_2().child(section_label("Change the plan", cx)).children(blocks).into_any_element())
    }

    /// The pending proposal: the author, the reason, the difference and the two actions.
    fn render_proposal(&self, change: &PlanChange, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let groups = groups(change);
        let id = change.plan;
        let revision = change.revision;

        let heading =
            |text: String| div().text_sm().font_weight(FontWeight::SEMIBOLD).pt_1().child(text).into_any_element();
        let mut diff: Vec<AnyElement> = Vec::new();
        if !groups.created.is_empty() {
            diff.push(heading(format!("New cards ({})", groups.created.len())));
            for card in &groups.created {
                let lines = card_lines(card, &groups.created);
                diff.push(
                    v_flex()
                        .gap_0p5()
                        .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(card.title.clone()))
                        .children(lines.into_iter().skip(1).map(|l| div().text_xs().text_color(muted).child(l)))
                        .into_any_element(),
                );
            }
        }
        if !groups.removed.is_empty() {
            diff.push(heading(format!("Removed cards ({})", groups.removed.len())));
            for reference in &groups.removed {
                let title = change
                    .before
                    .get(reference.as_str())
                    .map(|card| card.title.clone())
                    .unwrap_or_else(|| (*reference).clone());
                diff.push(
                    v_flex()
                        .child(div().text_sm().line_through().child(title))
                        .child(div().text_xs().text_color(muted).child((*reference).clone()))
                        .into_any_element(),
                );
            }
        }
        if !groups.changed.is_empty() {
            diff.push(heading(format!("Changed cards ({})", groups.changed.len())));
            for (reference, card) in &groups.changed {
                let before = change.before.get(reference.as_str());
                let body = match before {
                    Some(before) => {
                        diff_lines(&card_lines(before, &groups.created), &card_lines(card, &groups.created), cx)
                    }
                    None => div().text_sm().child(card.title.clone()).into_any_element(),
                };
                diff.push(
                    v_flex()
                        .gap_0p5()
                        .child(
                            h_flex()
                                .gap_2()
                                .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child((*reference).clone()))
                                .child(div().text_sm().text_color(muted).child(card.title.clone())),
                        )
                        .child(body)
                        .into_any_element(),
                );
            }
        }

        let author = match &change.source {
            Some(source) => format!("Proposed by {} from {source}", theme::agent_display(&change.author)),
            None => format!("Proposed by {}", theme::agent_display(&change.author)),
        };
        let blocked = self.plan_change_blocked.contains(&id);
        v_flex()
            .gap_2()
            .p_3()
            .rounded(px(10.))
            .border_1()
            .border_color(border)
            .child(div().text_xs().text_color(theme::question_color()).child(author))
            .child(self.diff_box(change.reason.clone(), diff, cx))
            .children(blocked.then(|| {
                div()
                    .text_xs()
                    .text_color(theme.danger)
                    .child("A card of this change has work now. Refuse the change and ask for a new one.")
            }))
            .child(
                h_flex()
                    .gap_2()
                    .pt_1()
                    .child(
                        Button::new("approve-plan-change")
                            .label("Approve all changes")
                            .primary()
                            .small()
                            .disabled(blocked)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_plan_change_approve(id, revision, window, cx);
                            })),
                    )
                    .child(Button::new("refuse-plan-change").label("Refuse…").danger().small().on_click(cx.listener(
                        move |this, _, window, cx| {
                            this.open_plan_change_refuse(id, revision, window, cx);
                        },
                    ))),
            )
            .into_any_element()
    }

    /// The difference of a proposal. A scrollbar and a shade at the bottom show that there is more.
    fn diff_box(&self, reason: String, diff: Vec<AnyElement>, cx: &Context<Self>) -> AnyElement {
        let handle = &self.plan_diff_scroll;
        let background = cx.theme().background;
        let more = handle.max_offset().y > px(0.) && -handle.offset().y < handle.max_offset().y;
        v_flex()
            .relative()
            .flex_none()
            .child(
                v_flex()
                    .id("plan-change-diff")
                    .flex_none()
                    .max_h(px(360.))
                    .overflow_y_scroll()
                    .track_scroll(handle)
                    .gap_2()
                    .pr_3()
                    .child(div().text_sm().child(reason))
                    .children(diff),
            )
            .child(Scrollbar::vertical(handle).id("plan-change-bar").mode(ScrollbarMode::Always))
            .children(more.then(|| {
                div().absolute().bottom_0().left_0().right_0().h(px(24.)).bg(linear_gradient(
                    180.,
                    linear_color_stop(background.opacity(0.), 0.),
                    linear_color_stop(background, 1.),
                ))
            }))
            .into_any_element()
    }

    /// The state of the change request: the agent at work, a failure with a retry, or the action to ask.
    fn render_change_request(&self, p: &PlanProgress, cx: &mut Context<Self>) -> AnyElement {
        let id = p.plan.id;
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let accent = theme::hex(theme::ACCENT);
        match self.plan_change_requests.get(&id) {
            Some(request)
                if matches!(
                    request.state,
                    PlanChangeRequestState::Queued | PlanChangeRequestState::Starting | PlanChangeRequestState::Running
                ) =>
            {
                h_flex()
                    .gap_2()
                    .items_start()
                    .child(Icon::new(Lucide::LoaderCircle).small().text_color(accent))
                    .child(
                        v_flex()
                            .gap_0p5()
                            .flex_1()
                            .child(div().text_sm().child("The agent prepares the change to this plan."))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .line_clamp(2)
                                    .text_ellipsis()
                                    .child(request.text.clone()),
                            ),
                    )
                    .into_any_element()
            }
            Some(request) if request.state == PlanChangeRequestState::Failed => {
                let text = request.text.clone();
                let retry_text = text.clone();
                h_flex()
                    .gap_2()
                    .items_start()
                    .child(Icon::new(Lucide::Info).small().text_color(theme.danger))
                    .child(
                        v_flex()
                            .gap_1()
                            .flex_1()
                            .child(
                                div()
                                    .text_sm()
                                    .child(format!("The agent stopped before it sent a proposal: {}", request.error)),
                            )
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(
                                        Button::new("retry-plan-change")
                                            .label("Try again")
                                            .primary()
                                            .xsmall()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.retry_plan_change_request(id, &retry_text, cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("ask-plan-change-failed")
                                            .label("Ask for changes…")
                                            .outline()
                                            .xsmall()
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.open_plan_change_request(id, Some(text.clone()), window, cx);
                                            })),
                                    ),
                            ),
                    )
                    .into_any_element()
            }
            _ => {
                let mut rows: Vec<AnyElement> = Vec::new();
                if let Some(comment) = self.plan_change_refusals.get(&id) {
                    rows.push(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .line_clamp(2)
                            .text_ellipsis()
                            .child(format!("You refused the last proposal: {comment}"))
                            .into_any_element(),
                    );
                }
                rows.push(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .flex_1()
                                .text_xs()
                                .text_color(muted)
                                .child("The agent can change or remove only cards that no agent started. It can also create cards."),
                        )
                        .child(
                            Button::new("ask-plan-change")
                                .label("Ask for changes…")
                                .outline()
                                .xsmall()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_plan_change_request(id, None, window, cx);
                                })),
                        )
                        .into_any_element(),
                );
                v_flex().gap_1().children(rows).into_any_element()
            }
        }
    }

    /// Sends the request text again after a failure.
    fn retry_plan_change_request(&mut self, id: i64, text: &str, cx: &mut Context<Self>) {
        match self.try_write(cx, |svc| svc.request_plan_change(&Actor::Human, id, text)) {
            Ok(_) => self.notice("The agent prepares the change.", cx),
            Err(e) => self.error(e.to_string(), cx),
        }
    }

    /// Approves or refuses the pending proposal. An approval error stays on the page of the plan.
    pub(in crate::app) fn answer_plan_change(
        &mut self,
        id: i64,
        revision: i64,
        comment: &str,
        approve: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let result = self.try_write(cx, |svc| {
            if approve {
                svc.approve_plan_change(&Actor::Human, id, revision, comment)
            } else {
                svc.refuse_plan_change(&Actor::Human, id, revision, comment)
            }
        });
        match result {
            Ok(()) => {
                self.plan_change_errors.remove(&id);
                true
            }
            // The page of the plan shows the approval error, thus the dialog closes.
            Err(e) if approve => {
                self.plan_change_errors.insert(id, e.to_string());
                cx.notify();
                true
            }
            Err(e) => {
                self.error(e.to_string(), cx);
                false
            }
        }
    }

    /// The dialog to ask the agent for changes to an approved plan.
    pub(in crate::app) fn open_plan_change_request(
        &self,
        id: i64,
        prefill: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prefill = prefill.unwrap_or_default();
        let hint = self
            .plan_change_refusals
            .get(&id)
            .map(|comment| format!("The agent gets this text and your last refusal: {comment}"));
        let submit: Submit = Rc::new(move |this, text, cx| {
            if text.trim().is_empty() {
                this.error("Write the request first.", cx);
                return false;
            }
            match this.try_write(cx, |svc| svc.request_plan_change(&Actor::Human, id, &text)) {
                Ok(_) => {
                    this.notice("The agent prepares the change.", cx);
                    true
                }
                Err(e) => {
                    this.error(e.to_string(), cx);
                    false
                }
            }
        });
        self.open_change_dialog(
            ChangeDialog {
                title: format!("Ask for changes to plan #{id}"),
                hint,
                label: "Send request",
                danger: false,
                prefill,
            },
            submit,
            window,
            cx,
        );
    }

    /// The dialog to approve the whole proposal, with a comment for the agent.
    pub(in crate::app) fn open_plan_change_approve(
        &self,
        id: i64,
        revision: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let submit: Submit = Rc::new(move |this, text, cx| {
            let comment = if text.trim().is_empty() { "Approved.".to_string() } else { text.trim().to_string() };
            this.answer_plan_change(id, revision, &comment, true, cx)
        });
        self.open_change_dialog(
            ChangeDialog {
                title: format!("Approve the change to plan #{id}"),
                hint: Some("The agent gets this comment.".to_string()),
                label: "Approve all changes",
                danger: false,
                prefill: "Approved.".to_string(),
            },
            submit,
            window,
            cx,
        );
    }

    /// The dialog to refuse the proposal, with a comment for the author.
    pub(in crate::app) fn open_plan_change_refuse(
        &self,
        id: i64,
        revision: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let submit: Submit = Rc::new(move |this, text, cx| {
            if text.trim().is_empty() {
                this.error("Write a comment first.", cx);
                return false;
            }
            this.answer_plan_change(id, revision, text.trim(), false, cx)
        });
        self.open_change_dialog(
            ChangeDialog {
                title: format!("Refuse the change to plan #{id}"),
                hint: Some("The author gets this comment. You can ask for a new proposal with it.".to_string()),
                label: "Refuse",
                danger: true,
                prefill: String::new(),
            },
            submit,
            window,
            cx,
        );
    }

    /// One dialog with a text area and a confirm button. The submit function returns `true` to close the dialog.
    fn open_change_dialog(&self, args: ChangeDialog, submit: Submit, window: &mut Window, cx: &mut Context<Self>) {
        let ChangeDialog { title, hint, label: confirm_label, danger, prefill } = args;
        let field = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 10).default_value(prefill));
        let app = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let (app, field, submit) = (app.clone(), field.clone(), submit.clone());
            let confirm = Button::new("change-dialog-confirm").label(confirm_label).small();
            let confirm = if danger { confirm.danger() } else { confirm.primary() };
            let field_click = field.clone();
            let confirm = confirm.on_click(move |_, window, cx| {
                let text = field_click.read(cx).value().to_string();
                let submit = submit.clone();
                let closed = app.update(cx, |this, cx| submit(this, text, cx)).unwrap_or(false);
                if closed {
                    window.close_dialog(cx);
                }
            });
            dialog.title(title.clone()).w(px(480.)).on_ok(|_, _, _| false).child(
                v_flex()
                    .gap_3()
                    .text_sm()
                    .children(
                        hint.iter()
                            .map(|hint| div().text_xs().text_color(cx.theme().muted_foreground).child(hint.clone())),
                    )
                    .child(Textarea::new(&field))
                    .child(
                        h_flex()
                            .gap_2()
                            .justify_end()
                            .child(
                                Button::new("change-dialog-cancel")
                                    .label("Cancel")
                                    .ghost()
                                    .small()
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(confirm),
                    ),
            )
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kartaro_core::PlanChangeDependency::{Card, New};
    use kartaro_core::PlanChangeState;

    fn card(title: &str) -> PlanChangeCard {
        PlanChangeCard { title: title.into(), ..Default::default() }
    }

    #[test]
    fn the_groups_split_the_three_operations() {
        let change = PlanChange {
            plan: 1,
            revision: 1,
            author: "agent".into(),
            source: None,
            reason: "reason".into(),
            operations: vec![
                PlanChangeOp::Create { card: card("New") },
                PlanChangeOp::Remove { reference: "api#1".into() },
                PlanChangeOp::Change { reference: "api#2".into(), card: card("Changed") },
            ],
            before: Default::default(),
            state: PlanChangeState::Pending,
            comment: String::new(),
        };
        let groups = groups(&change);
        assert_eq!(groups.created.len(), 1);
        assert_eq!(groups.removed, ["api#1"]);
        assert_eq!(groups.changed.len(), 1);
        assert_eq!(groups.changed[0].0, "api#2");
    }

    #[test]
    fn the_lines_show_a_new_dependency_with_the_title_of_the_created_card() {
        let created = card("Made");
        let mut changed = card("Card");
        changed.waits_on = vec![Card("api#1".into()), New(1), New(2)];
        let created_refs = vec![&created];
        assert_eq!(
            card_lines(&changed, &created_refs),
            ["Card", "Waits for api#1", "Waits for Made", "Waits for new card 2"]
        );
    }

    #[test]
    fn the_lines_omit_the_fields_with_no_value() {
        let changed = card("Card");
        assert_eq!(card_lines(&changed, &[]), ["Card"]);
    }
}
