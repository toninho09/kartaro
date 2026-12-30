//! The tab "Options" of the draft of a plan: how Kartaro creates and runs the cards. The footer shows a summary.
//! Doc: docs/gui/agents/plan-draft.md

use gpui::prelude::*;
use gpui::{AnyElement, Context, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::Input;
use gpui_component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::usage::count;
use kartaro_core::{Plan, Status};

use super::super::settings::budget::Limit;
use super::super::{KartaroApp, section_label};
use super::budget::{BUDGET_LABELS, Limits, estimate_text, read_budget};
use super::page::PlanTab;
use crate::theme::px;

/// The options that the summary of the footer shows.
struct Summary {
    status: Status,
    /// `None` in a project with no worktrees.
    target: Option<String>,
    same_agent: bool,
    /// The numbers of the plans that must finish first.
    waits: Vec<i64>,
    /// `true` when the final review has its own reviewers.
    final_review: bool,
    limits: Result<Limits, &'static str>,
}

/// The place and the branch always show. The other options show only when they have a value.
fn summary_text(s: &Summary) -> String {
    let mut parts = vec![format!("Create in {}", s.status.label())];
    parts.extend(s.target.as_ref().map(|t| format!("Target {t}")));
    if s.same_agent {
        parts.push("Same agent".into());
    }
    if !s.waits.is_empty() {
        let plans: Vec<_> = s.waits.iter().map(|id| format!("#{id}")).collect();
        parts.push(format!("After plan {}", plans.join(", ")));
    }
    if s.final_review {
        parts.push("Own final review".into());
    }
    match s.limits {
        Ok((cost, tokens)) => {
            parts.extend(cost.map(|n| format!("Limit ${}", Limit::CardCost.text(n))));
            parts.extend(tokens.map(|n| format!("Limit {} tokens", count(n))));
        }
        Err(_) => parts.push("A limit is not valid".into()),
    }
    parts.join(" · ")
}

impl KartaroApp {
    /// The estimate of the cards that are not left out.
    pub(super) fn plan_estimate(&self) -> Option<String> {
        let page = self.plan_page.as_ref()?;
        estimate_text(page.estimate, page.draft.items.iter().filter(|d| !d.skip).count())
    }

    /// The summary of the options in the footer. A click opens the tab "Options".
    pub(super) fn render_plan_summary(&self, plan: &Plan, cx: &mut Context<Self>) -> AnyElement {
        let Some(page) = &self.plan_page else { return div().into_any_element() };
        let base = &page.workflow.base_branch;
        let target = match (plan.target_branch.as_str(), base.as_str()) {
            ("", "") => "base branch".to_string(),
            ("", base) => base.to_string(),
            (target, _) => target.to_string(),
        };
        let text = summary_text(&Summary {
            status: page.status,
            target: page.worktrees.then_some(target),
            same_agent: page.same_agent,
            waits: plan.waits_on.iter().map(|w| w.id).collect(),
            final_review: plan.reviewers.is_some() && page.worktrees && !page.same_agent,
            limits: read_budget(&page.budget, cx),
        });
        let muted = cx.theme().muted_foreground;
        let (hover, radius, border) = (cx.theme().muted, cx.theme().radius, cx.theme().border);
        h_flex()
            .gap_4()
            .child(
                h_flex()
                    .id("plan-options-summary")
                    .min_w_0()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded(radius)
                    .border_1()
                    .border_color(border)
                    .cursor_pointer()
                    .hover(move |d| d.bg(hover))
                    .text_sm()
                    .child(Icon::new(Lucide::SlidersHorizontal).small().text_color(muted))
                    .child(div().min_w_0().truncate().child(text))
                    .tooltip(crate::app::widgets::tooltip_text("Change the options of the plan"))
                    .on_click(cx.listener(|this, _, window, cx| this.select_plan_tab(PlanTab::Options, window, cx))),
            )
            .child(div().flex_1())
            .children(self.plan_estimate().map(|text| div().flex_none().text_xs().text_color(muted).child(text)))
            .into_any_element()
    }

    /// The tab "Options" of the panel.
    pub(super) fn render_plan_options_tab(&self, plan: &Plan, cx: &mut Context<Self>) -> AnyElement {
        let Some(page) = &self.plan_page else { return div().into_any_element() };
        let muted = cx.theme().muted_foreground;
        let hint = |text: String| div().text_xs().text_color(muted).child(text);
        let targets =
            h_flex().gap_1p5().children([Status::Todo, Status::Backlog].into_iter().enumerate().map(|(i, status)| {
                let picked = page.status == status;
                Button::new(("plan-status", i))
                    .label(status.label())
                    .small()
                    .when(picked, |b| b.primary())
                    .when(!picked, |b| b.outline())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(page) = &mut this.plan_page {
                            page.status = status;
                            cx.notify();
                        }
                    }))
            }));
        let mut same_text = String::from(if page.worktrees {
            "The cards start one at a time and continue one conversation. They share one branch, which merges when all of them are done."
        } else {
            "The cards start one at a time and continue one conversation."
        });
        if page.draft.items.iter().any(|d| !d.skip && self.active_member(d.item.member).is_some()) {
            same_text += " With different members, each member continues its own conversation in its cards.";
        }
        let same_agent = Checkbox::new("plan-same-agent")
            .label("Same agent for all the cards")
            .checked(page.same_agent)
            .on_click(cx.listener(|this, on: &bool, _, cx| {
                if let Some(page) = &mut this.plan_page {
                    page.same_agent = *on;
                    cx.notify();
                }
            }));
        // The plan runs a final review when the cards have different conversations on their own branch.
        let final_review = (!page.same_agent && page.worktrees).then(|| {
            let reviewers =
                self.render_plan_final_reviewers(&plan.project, &page.workflow, plan.reviewers.as_ref(), cx);
            v_flex()
                .gap_1p5()
                .child(section_label("Final review", cx))
                .child(reviewers)
                .child(hint("These reviewers read the code of the whole plan when all the cards are done.".into()))
        });
        let limits =
            h_flex().flex_wrap().gap_2().children(page.budget.iter().zip(BUDGET_LABELS).map(|(field, label)| {
                v_flex()
                    .gap_1()
                    .child(section_label(label, cx))
                    .child(div().w(px(120.)).child(Input::new(field).small()))
            }));
        // The menus are ghost buttons: the margin aligns their icon with the other options.
        let menu = |menu: AnyElement| h_flex().ml(px(-8.)).child(menu);
        v_flex()
            .gap_5()
            .child(
                v_flex().gap_1p5().child(section_label("Create in", cx)).child(targets).children(
                    page.worktrees.then(|| menu(self.plan_target_menu(plan, &page.workflow.base_branch, cx))),
                ),
            )
            .child(
                v_flex()
                    .gap_1p5()
                    .child(section_label("Run", cx))
                    .child(menu(self.plan_waits_menu(plan, cx)))
                    .child(same_agent)
                    .child(hint(same_text)),
            )
            .children(final_review)
            .child(
                v_flex()
                    .gap_1p5()
                    .child(limits)
                    .child(hint("At a limit, no new automatic run starts.".into()))
                    .children(self.plan_estimate().map(hint)),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_summary_shows_only_the_options_with_a_value() {
        let mut s = Summary {
            status: Status::Todo,
            target: None,
            same_agent: false,
            waits: Vec::new(),
            final_review: false,
            limits: Ok((None, None)),
        };
        assert_eq!(summary_text(&s), "Create in Todo");
        s.target = Some("main".into());
        s.same_agent = true;
        s.waits = vec![14, 15];
        s.final_review = true;
        s.limits = Ok((Some(1500), Some(250_000)));
        assert_eq!(
            summary_text(&s),
            "Create in Todo · Target main · Same agent · After plan #14, #15 · Own final review · Limit $15.00 · \
             Limit 250k tokens"
        );
        s.limits = Err("bad");
        assert!(summary_text(&s).ends_with("A limit is not valid"));
    }
}
