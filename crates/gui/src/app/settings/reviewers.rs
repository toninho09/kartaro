//! The reviewers of the step "Reviewer" on the Workflow page.
//! Doc: docs/gui/settings/project.md

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, FontWeight, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputEvent, InputState, TextareaState};
use gpui_component::{ActiveTheme, Disableable, IconName, Sizable, h_flex, v_flex};
use kartaro_core::config::RunMode;
use kartaro_core::{AgentChoice, ReviewOrder, Reviewer, RuleKind, Workflow};

use super::workflow::field_prompt;
use super::{choice, setting_block};
use crate::app::KartaroApp;
use crate::app::members::warning_line;
use crate::theme;

/// The fields of the reviewers. The key is the ID of the reviewer; 0 is the first one.
#[derive(Default)]
pub(super) struct ReviewerForm {
    /// The reviewer that the stage shows.
    pub selected: i64,
    names: HashMap<i64, Entity<InputState>>,
    /// The prompts of the other reviewers. The first one has the prompt of the rule.
    pub prompts: HashMap<i64, Entity<TextareaState>>,
}

impl ReviewerForm {
    /// `true` when a name or a prompt of a reviewer is not saved.
    pub fn has_changes(&self, saved: &Workflow, default: &str, cx: &gpui::App) -> bool {
        saved.reviewers().iter().any(|r| {
            self.names.get(&r.id).is_some_and(|name| name.read(cx).value().trim() != r.name)
                || self
                    .prompts
                    .get(&r.id)
                    .is_some_and(|p| p.read(cx).value().trim() != field_prompt(&r.prompt, default).trim())
        })
    }
}

/// The agent, the mode and the prompt that the stage shows: of the rule, or of another reviewer.
pub(super) fn stage_fields(
    wf: &mut Workflow,
    kind: RuleKind,
    reviewer: i64,
) -> (&mut AgentChoice, &mut Option<RunMode>, &mut String) {
    let other = (kind == RuleKind::Review).then(|| wf.extra_reviewers.iter().position(|r| r.id == reviewer)).flatten();
    match other {
        Some(i) => {
            let r = &mut wf.extra_reviewers[i];
            (&mut r.choice, &mut r.mode, &mut r.prompt)
        }
        None => {
            let rule = wf.rule_mut(kind);
            (&mut rule.choice, &mut rule.mode, &mut rule.prompt)
        }
    }
}

fn shown_name(reviewer: &Reviewer) -> String {
    if reviewer.name.is_empty() { "Reviewer".into() } else { reviewer.name.clone() }
}

impl KartaroApp {
    /// The reviewer of the selected stage. The other stages have 0.
    pub(super) fn shown_reviewer(&self) -> i64 {
        let form = &self.workflow_form;
        let id = form.reviewers.selected;
        let exists = form.saved.extra_reviewers.iter().any(|r| r.id == id);
        if form.selected == RuleKind::Review && exists { id } else { 0 }
    }

    /// Makes the missing fields of the reviewers and drops the fields of the removed ones.
    pub(super) fn reviewer_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let reviewers = self.workflow_form.saved.reviewers();
        let ids: HashSet<i64> = reviewers.iter().map(|r| r.id).collect();
        self.workflow_form.reviewers.names.retain(|id, _| ids.contains(id));
        self.workflow_form.reviewers.prompts.retain(|id, _| ids.contains(id));
        for r in reviewers {
            let id = r.id;
            if let Entry::Vacant(slot) = self.workflow_form.reviewers.names.entry(id) {
                let name = r.name.clone();
                let input = cx.new(|cx| InputState::new(window, cx).placeholder("Reviewer").default_value(name));
                cx.subscribe_in(&input, window, move |this, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        this.save_reviewer_name(id, cx);
                    }
                })
                .detach();
                slot.insert(input);
            }
            if id != 0
                && let Entry::Vacant(slot) = self.workflow_form.reviewers.prompts.entry(id)
            {
                let default = self.config.prompt(RuleKind::Review.prompt_kind()).to_string();
                let text = field_prompt(&r.prompt, &default).to_string();
                let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(4, 12).default_value(text));
                slot.insert(input);
            }
        }
    }

    fn save_reviewer_name(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(input) = self.workflow_form.reviewers.names.get(&id) else { return };
        let name = input.read(cx).value().trim().to_string();
        if self.workflow_form.saved.reviewers().iter().any(|r| r.id == id && r.name == name) {
            return;
        }
        self.change_workflow(
            |wf| match wf.extra_reviewers.iter_mut().find(|r| r.id == id) {
                Some(r) => r.name = name,
                None if id == 0 => wf.review_name = name,
                None => {}
            },
            cx,
        );
    }

    fn add_reviewer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let names: HashSet<String> =
            self.workflow_form.saved.reviewers().iter().map(|r| r.name.to_lowercase()).collect();
        let name = (2..).map(|n| format!("Reviewer {n}")).find(|n| !names.contains(&n.to_lowercase()));
        let reviewer = Reviewer { name: name.unwrap_or_default(), ..Default::default() };
        if self.change_workflow(|wf| wf.extra_reviewers.push(reviewer), cx) {
            self.reviewer_fields(window, cx);
            let last = self.workflow_form.saved.extra_reviewers.last().map_or(0, |r| r.id);
            self.select_reviewer(last, cx);
        }
    }

    /// Moves the reviewer at `place` of the list. The first one does not move.
    fn move_reviewer(&mut self, place: usize, by: isize, cx: &mut Context<Self>) {
        cx.stop_propagation();
        // The places in `extra_reviewers`.
        let (from, to) = (place - 1, (place - 1).saturating_add_signed(by));
        self.change_workflow(
            |wf| {
                if from.max(to) < wf.extra_reviewers.len() {
                    wf.extra_reviewers.swap(from, to);
                }
            },
            cx,
        );
    }

    fn select_reviewer(&mut self, id: i64, cx: &mut Context<Self>) {
        let prompt = stage_fields(&mut self.workflow_form.saved.clone(), RuleKind::Review, id).2.clone();
        self.workflow_form.reviewers.selected = id;
        self.workflow_form.prompt_open = !prompt.is_empty();
        cx.notify();
    }

    /// The list of the reviewers, their order, and the name of the selected one. With one reviewer, only
    /// the button that adds one.
    // The plan is where the human chooses who reviews each card.
    pub(super) fn reviewers_block(&self, cx: &mut Context<Self>) -> AnyElement {
        let wf = &self.workflow_form.saved;
        let reviewers = wf.reviewers();
        let many = reviewers.len() > 1;
        let add = Button::new("reviewer-add")
            .label("Add reviewer")
            .icon(IconName::Plus)
            .outline()
            .small()
            .on_click(cx.listener(|this, _, window, cx| this.add_reviewer(window, cx)));
        let own_work = self.self_review_text(&wf.self_reviewers()).map(warning_line);
        if !many {
            return v_flex().py_2().gap_1p5().child(h_flex().child(add)).children(own_work).into_any_element();
        }
        let selected = self.shown_reviewer();
        let (border, muted_fg) = (cx.theme().border, cx.theme().muted_foreground);
        let accent = theme::hex(theme::ACCENT);
        let last = reviewers.len() - 1;
        let list = v_flex().gap_1().children(reviewers.iter().enumerate().map(|(i, r)| {
            let id = r.id;
            let mut row = h_flex()
                .id(("reviewer", i))
                .gap_2()
                .px_2()
                .py_1()
                .rounded(cx.theme().radius)
                .border_1()
                .cursor_pointer()
                .border_color(if id == selected { accent } else { border })
                .when(id == selected, |d| d.bg(accent.opacity(0.1)))
                .child(div().text_xs().text_color(muted_fg).child(format!("{}.", i + 1)))
                .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(shown_name(r)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(muted_fg)
                        .child(self.choice_label(&r.choice)),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.select_reviewer(id, cx)));
            // The first reviewer does not move and cannot be removed: the switch of the stage turns off the review.
            if i > 0 {
                let button = |name: &'static str, icon: IconName, tooltip: &'static str| {
                    Button::new((name, i)).icon(icon).ghost().xsmall().tooltip(tooltip)
                };
                row = row
                    .child(
                        button("reviewer-up", IconName::ArrowUp, "Move up")
                            .disabled(i == 1)
                            .on_click(cx.listener(move |this, _, _, cx| this.move_reviewer(i, -1, cx))),
                    )
                    .child(
                        button("reviewer-down", IconName::ArrowDown, "Move down")
                            .disabled(i == last)
                            .on_click(cx.listener(move |this, _, _, cx| this.move_reviewer(i, 1, cx))),
                    )
                    .child(button("reviewer-remove", IconName::Close, "Remove").on_click(cx.listener(
                        move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.change_workflow(|wf| wf.extra_reviewers.retain(|r| r.id != id), cx);
                        },
                    )));
            }
            row
        }));

        let orders = [("One after the other", ReviewOrder::Sequence), ("At the same time", ReviewOrder::Parallel)];
        let order = h_flex().gap_1p5().children(orders.into_iter().enumerate().map(|(n, (label, order))| {
            choice(("review-order", n), label, wf.review_order == order).on_click(cx.listener(move |this, _, _, cx| {
                this.change_workflow(|wf| wf.review_order = order, cx);
            }))
        }));
        let order_text = match wf.review_order {
            ReviewOrder::Sequence => "After a request for changes, the next reviewers do not start.",
            ReviewOrder::Parallel => "Each reviewer uses one slot of \"Maximum agents\".",
        };

        let needed = 1 + reviewers.len();
        let warning = (wf.max_runs < needed as i64).then(|| {
            let text =
                format!("A round cannot end: \"Runs of a card\" is {}. Set it to {needed} or more.", wf.max_runs);
            warning_line(text)
        });
        let block = v_flex()
            .child(setting_block(
                "Reviewers",
                Some("All of them must approve. The fields below are for the selected one."),
                v_flex().gap_1p5().child(list).child(h_flex().child(add)).children(warning).children(own_work),
                cx,
            ))
            .child(setting_block("Order", Some(order_text), order, cx));
        let name = self.workflow_form.reviewers.names.get(&selected);
        block.children(name.map(|name| setting_block("Name", None, Input::new(name).small(), cx))).into_any_element()
    }
}
