//! The limits and estimate of a plan (G-c147).
//! Doc: docs/gui/agents/plan-draft.md

use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputState};
use gpui_component::{ActiveTheme, Sizable, WindowExt, h_flex, v_flex};
use kartaro_core::usage::{DraftEstimate, EstimateRange, count};
use kartaro_core::{Actor, Plan, PlanProgress};

use super::KartaroApp;
use crate::app::settings::budget::Limit;
use crate::theme::{self, px};

pub(super) type Limits = (Option<i64>, Option<i64>);

/// The fields of the cost limit and of the token limit.
pub(super) type BudgetFields = [Entity<InputState>; 2];

const LIMITS: [Limit; 2] = [Limit::CardCost, Limit::CardTokens];
pub(super) const BUDGET_LABELS: [&str; 2] = ["Cost limit ($)", "Token limit"];

/// Makes the fields with the saved limits of the plan.
pub(super) fn budget_fields(plan: &Plan, window: &mut Window, cx: &mut Context<KartaroApp>) -> BudgetFields {
    let values = [plan.cost_limit_cents, plan.token_limit];
    [0, 1].map(|i| {
        let value = LIMITS[i].text(values[i].unwrap_or_default());
        cx.new(|cx| InputState::new(window, cx).placeholder("No limit").default_value(value))
    })
}

/// The limits in the fields. An empty field or zero is no limit.
pub(super) fn read_budget(fields: &BudgetFields, cx: &App) -> Result<Limits, &'static str> {
    let parse = |i: usize| LIMITS[i].parse(&fields[i].read(cx).value()).map(|n| (n != 0).then_some(n));
    Ok((parse(0)?, parse(1)?))
}

pub(super) fn estimate_text(estimate: DraftEstimate, cards: usize) -> Option<String> {
    if cards == 0 {
        return None;
    }
    let scale = |value| value * cards as f64;
    let cost = estimate.cost.map(|EstimateRange { low, high, .. }| format!("${:.2}–${:.2}", scale(low), scale(high)));
    let tokens = estimate.tokens.map(|EstimateRange { low, high, .. }| {
        format!("{}–{} tokens", count(scale(low).round() as i64), count(scale(high).round() as i64))
    });
    (cost.is_some() || tokens.is_some())
        .then(|| format!("Estimate: {}", [cost, tokens].into_iter().flatten().collect::<Vec<_>>().join(" · ")))
}

impl KartaroApp {
    pub(super) fn render_plan_budget(&self, p: &PlanProgress, cx: &mut Context<Self>) -> AnyElement {
        let cost = p.plan.cost_limit_cents.map(|limit| {
            let used = p.spent.cost.unwrap_or_default();
            format!("Cost: ${used:.2} / ${}", Limit::CardCost.text(limit))
        });
        let tokens = p.plan.token_limit.map(|limit| format!("Tokens: {} / {limit}", p.spent.input + p.spent.output));
        let no_limits = cost.is_none() && tokens.is_none();
        let id = p.plan.id;
        let hold = p.budget_hold().map(|_| {
            div().text_color(theme::question_color()).child("Plan budget reached. No new automatic run starts.")
        });
        h_flex()
            .flex_wrap()
            .gap_2()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .when(no_limits, |row| row.child("No plan budget"))
            .children(cost)
            .children(tokens)
            .children(hold)
            .when(!p.plan.archived, |row| {
                row.child(
                    Button::new("edit-plan-budget")
                        .label(if no_limits { "Set budget" } else { "Change budget" })
                        .outline()
                        .xsmall()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if let Some(p) = this.project_plans.iter().find(|p| p.plan.id == id && !p.plan.archived) {
                                this.open_plan_budget(&p.plan, window, cx);
                            }
                        })),
                )
            })
            .into_any_element()
    }

    pub(super) fn open_plan_budget(&self, plan: &Plan, window: &mut Window, cx: &mut Context<Self>) {
        let fields = budget_fields(plan, window, cx);
        let id = plan.id;
        let app = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let inputs = h_flex().gap_4().children(fields.iter().zip(BUDGET_LABELS).map(|(field, label)| {
                v_flex().gap_1p5().child(label).child(div().w(px(110.)).child(Input::new(field).small()))
            }));
            let (app, fields) = (app.clone(), fields.clone());
            let save =
                Button::new("save-plan-budget").label("Save").primary().small().on_click(move |_, window, cx| {
                    let _ = app.update(cx, |this, cx| match read_budget(&fields, cx) {
                        Ok((cost, tokens)) => {
                            if this.write(cx, |svc| svc.set_plan_budget(&Actor::Human, id, cost, tokens)) {
                                window.close_dialog(cx);
                            }
                        }
                        Err(hint) => this.error(hint, cx),
                    });
                });
            dialog.title(format!("Budget of plan #{id}")).w(px(420.)).on_ok(|_, _, _| false).child(
                v_flex()
                    .gap_4()
                    .text_sm()
                    .child(div().text_color(cx.theme().muted_foreground).child("Leave a field empty for no limit."))
                    .child(inputs)
                    .child(
                        h_flex()
                            .gap_2()
                            .justify_end()
                            .child(
                                Button::new("cancel-plan-budget")
                                    .label("Cancel")
                                    .ghost()
                                    .small()
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(save),
                    ),
            )
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimate_uses_only_selected_cards_and_known_units() {
        let estimate = DraftEstimate { cost: Some(EstimateRange { low: 1., median: 1.5, high: 2. }), tokens: None };
        assert_eq!(estimate_text(estimate, 3).as_deref(), Some("Estimate: $3.00–$6.00"));
        assert_eq!(estimate_text(estimate, 2).as_deref(), Some("Estimate: $2.00–$4.00"));
        assert_eq!(estimate_text(estimate, 0), None);
        assert_eq!(estimate_text(DraftEstimate::default(), 3), None);
        let estimate =
            DraftEstimate { cost: None, tokens: Some(EstimateRange { low: 100., median: 150., high: 200. }) };
        assert_eq!(estimate_text(estimate, 3).as_deref(), Some("Estimate: 300–600 tokens"));
    }
}
