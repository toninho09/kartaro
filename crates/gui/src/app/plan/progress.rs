//! The page of a plan with cards (P-38): the progress, what needs the user and the stages with the real cards.

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::plan::stages;
use kartaro_core::timeline::{milestone, newest_first};
use kartaro_core::{PlanProgress, PlanState, Status, Task, age, now};

use super::super::{KartaroApp, avatar, count_pill, section_label};
use super::list::{plan_number, progress_bar};
use super::page::badge;
use super::stages::STAGE_W;
use super::timeline::{ChartRow, Click, Place, chart, period};
use crate::app::detail::segment;
use crate::theme;
use crate::theme::px;

/// The cards and the plans that hold the card. `None` after its start: they do not stop it any more.
fn waits_text(t: &Task) -> Option<String> {
    if !t.waiting || !matches!(t.status, Status::Backlog | Status::Todo) {
        return None;
    }
    let plans = t.waits_on_plans.iter().map(|id| format!("plan #{id}"));
    let waits: Vec<_> = t.waits_on.iter().cloned().chain(plans).collect();
    (!waits.is_empty()).then(|| format!("Waits for {}", waits.join(", ")))
}

impl KartaroApp {
    pub(super) fn render_plan_progress(&self, p: &PlanProgress, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let (column_bg, radius) = (theme.muted.opacity(0.5), theme.radius_lg);
        let question = theme::question_color();
        let summary = p.plan.summary.trim().to_string();
        let archive = (p.plan.state == PlanState::Approved).then(|| self.archive_button(p, true, cx));
        let waits = (!p.plan.archived && !p.finished()).then(|| self.plan_waits_menu(&p.plan, cx));
        let top = v_flex()
            .id("plan-progress-top")
            .flex_none()
            .max_h(px(260.))
            .overflow_y_scroll()
            .gap_2()
            .px_4()
            .py_3()
            .border_b_1()
            .border_color(border)
            .child(
                h_flex()
                    .items_start()
                    .gap_2()
                    .child(
                        Button::new("plan-progress-back")
                            .icon(Icon::new(Lucide::ArrowLeft))
                            .ghost()
                            .xsmall()
                            .tooltip("All the plans (Esc)")
                            .on_click(cx.listener(|this, _, _, cx| this.show_plans(None, cx))),
                    )
                    .child(plan_number(p.plan.id, cx))
                    .child(div().flex_1().min_w_0().text_sm().child(p.plan.goal.clone()))
                    .when(p.plan.archived, |d| d.child(badge("Archived", muted, cx)))
                    .when(!p.plan.archived && p.finished(), |d| {
                        d.child(badge("Finished", theme::hex(theme::GREEN), cx))
                    })
                    .when(p.plan.same_agent, |d| d.child(badge("Same agent", muted, cx)))
                    .when(p.merge.is_some(), |d| {
                        let id = p.plan.id;
                        d.child(
                            Button::new("plan-merge")
                                .label("Merge plan")
                                .icon(Lucide::GitMerge)
                                .primary()
                                .xsmall()
                                .tooltip("Merge the branch with the code of all the cards")
                                .on_click(cx.listener(move |this, _, window, cx| this.open_plan_merge(id, window, cx))),
                        )
                    })
                    .when(p.revertable, |d| {
                        let id = p.plan.id;
                        d.child(
                            Button::new("plan-revert")
                                .label("Revert plan…")
                                .icon(Lucide::Undo2)
                                .ghost()
                                .xsmall()
                                .tooltip("Remove the code of all the cards from the target branch")
                                .on_click(
                                    cx.listener(move |this, _, window, cx| this.open_plan_revert(id, window, cx)),
                                ),
                        )
                    })
                    .children(waits)
                    .children(archive),
            )
            .when(!p.merge_stopped.is_empty(), |d| {
                d.child(
                    div()
                        .text_xs()
                        .text_color(theme::question_color())
                        .child(format!("The automatic merge stopped: {}", p.merge_stopped)),
                )
            })
            .child(progress_bar(p, cx))
            .child(
                h_flex()
                    .gap_4()
                    .text_xs()
                    .text_color(muted)
                    .child(self.progress_text(p))
                    .child(div().flex_1())
                    .children(p.spent.text()),
            )
            .when(!summary.is_empty(), |d| {
                d.child(section_label("Decisions for all the cards", cx)).child(
                    div().text_sm().child(
                        crate::app::detail::markdown(("plan-summary", p.plan.id as u64), summary).selectable(true),
                    ),
                )
            });
        let needs: Vec<(&Task, &str)> =
            p.cards.iter().flatten().filter_map(|t| self.needs_user(t).map(|why| (t, why))).collect();
        let needs = (!needs.is_empty()).then(|| {
            h_flex()
                .flex_none()
                .flex_wrap()
                .gap_2()
                .px_4()
                .py_2()
                .border_b_1()
                .border_color(border)
                .bg(question.opacity(0.08))
                .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child("Needs you"))
                .children(needs.into_iter().map(|(t, why)| {
                    let reference = t.reference.clone();
                    Button::new(("plan-need", t.id as u64))
                        .label(format!("{} · {why}", t.reference))
                        .outline()
                        .xsmall()
                        .tooltip(t.title.clone())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let _ = this.open_reference(&reference, window, cx);
                        }))
                }))
        });
        let timeline = self.plans_view.is_some_and(|v| v.timeline);
        let options = [("plan-tab-stages", "Stages"), ("plan-tab-timeline", "Timeline")];
        let tabs = h_flex().flex_none().px_3().pt_2().child(self.selector(options, timeline, Self::show_timeline, cx));
        if timeline {
            let chart = self.render_plan_timeline(p, cx);
            return v_flex()
                .size_full()
                .child(top)
                .children(needs)
                .child(tabs)
                .child(div().flex_1().min_h_0().child(chart))
                .into_any_element();
        }
        // The stages of the plan stay, also when the dependencies of the cards change later.
        let numbers = stages(&p.plan.agent_draft().items);
        let count = numbers.iter().copied().max().unwrap_or(0);
        let mut columns = Vec::new();
        for stage in 1..=count {
            let rows: Vec<usize> = (0..numbers.len()).filter(|i| numbers[*i] == stage).collect();
            let done = rows.iter().filter_map(|i| p.cards[*i].as_ref()).filter(|t| t.status.finished()).count();
            let all = rows.iter().filter(|i| p.cards[**i].is_some()).count();
            let list: Vec<AnyElement> = rows
                .iter()
                .map(|i| match &p.cards[*i] {
                    Some(t) => self.render_progress_card(t, cx),
                    None => div()
                        .flex_none()
                        .p_2p5()
                        .rounded(cx.theme().radius)
                        .border_1()
                        .border_dashed()
                        .border_color(border)
                        .text_sm()
                        .text_color(muted)
                        .child(
                            div()
                                .line_through()
                                .line_clamp(2)
                                .child(kartaro_app::text::plain_title(&p.plan.items[*i].title)),
                        )
                        .child(div().text_xs().child("Deleted"))
                        .into_any_element(),
                })
                .collect();
            columns.push(
                v_flex()
                    .flex_none()
                    .w(px(STAGE_W))
                    .h_full()
                    .rounded(radius)
                    .bg(column_bg)
                    .child(
                        h_flex()
                            .flex_none()
                            .gap_2()
                            .px_3()
                            .py_2()
                            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(format!("Stage {stage}")))
                            .child(count_pill(rows.len(), muted, cx))
                            .child(div().flex_1())
                            .child(div().text_xs().text_color(muted).child(format!("{done} of {all} done"))),
                    )
                    .child(
                        v_flex()
                            .id(("plan-progress-stage", stage))
                            .flex_1()
                            .min_h_0()
                            .gap_2()
                            .px_2()
                            .pb_2()
                            .overflow_y_scroll()
                            .children(list),
                    ),
            );
        }
        let stages = h_flex()
            .id("plan-progress-stages")
            .flex_1()
            .min_h_0()
            .w_full()
            .items_start()
            .gap_3()
            .p_3()
            .overflow_x_scroll()
            .children(columns);
        v_flex().size_full().child(top).children(needs).child(tabs).child(stages).into_any_element()
    }

    /// A segmented control with two options. `second`: the second one is selected.
    pub(super) fn selector(
        &self,
        options: [(&'static str, &'static str); 2],
        second: bool,
        select: fn(&mut Self, bool, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let buttons = [false, true].into_iter().zip(options).map(|(value, (id, label))| {
            segment(id, label, second == value, cx).on_click(cx.listener(move |this, _, _, cx| select(this, value, cx)))
        });
        let buttons: Vec<_> = buttons.collect();
        let theme = cx.theme();
        h_flex().flex_none().p(px(2.)).rounded(theme.radius).bg(theme.muted).children(buttons)
    }

    /// The cards of each stage on a time axis, with the milestone of the stage (G-185).
    fn render_plan_timeline(&self, p: &PlanProgress, cx: &mut Context<Self>) -> AnyElement {
        let numbers = stages(&p.plan.agent_draft().items);
        let mut rows = Vec::new();
        for stage in (1..=numbers.iter().copied().max().unwrap_or(0)).rev() {
            // A deleted card has no row.
            let mut cards: Vec<&Task> =
                (0..numbers.len()).filter(|i| numbers[*i] == stage).filter_map(|i| p.cards[i].as_ref()).collect();
            if cards.is_empty() {
                continue;
            }
            let lines: Vec<_> = cards.iter().filter_map(|t| self.plan_timelines.get(&t.id)).collect();
            rows.push(ChartRow {
                header: true,
                label: format!("Stage {stage}"),
                icon: None,
                note: None,
                spans: Vec::new(),
                check: None,
                milestone: (lines.len() == cards.len()).then(|| milestone(lines)).flatten(),
                faint: false,
                on_click: None,
                color: None,
                toggle: None,
            });
            newest_first(&mut cards, &self.plan_timelines, |t| t.id);
            rows.extend(cards.into_iter().map(|t| self.card_row(t, cx)));
        }
        let now = now();
        let period = period(&rows, now);
        chart(Place::Page, rows, period, now, &self.plan_zoom, |app| &mut app.plan_zoom, cx)
    }

    /// The row of a card on a chart.
    pub(super) fn card_row(&self, t: &Task, cx: &mut Context<Self>) -> ChartRow {
        let line = self.plan_timelines.get(&t.id);
        let spans = line.map(|l| l.spans.clone()).unwrap_or_default();
        let delivered = line.is_some_and(|l| l.delivered);
        let reference = t.reference.clone();
        let click: Click = Rc::new(cx.listener(move |this, _, window, cx| {
            let _ = this.open_reference(&reference, window, cx);
        }));
        ChartRow {
            header: false,
            label: format!("{} {}", t.reference, kartaro_app::text::plain_title(&t.title)),
            icon: Some(t.status),
            note: (spans.is_empty() && !delivered).then(|| t.status.label().to_string()),
            check: line.filter(|l| l.delivered).and_then(|l| l.end),
            milestone: None,
            faint: t.status == Status::Archived && !delivered,
            on_click: Some(click),
            color: None,
            toggle: None,
            spans,
        }
    }

    fn render_progress_card(&self, t: &Task, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let accent = theme::hex(theme::ACCENT);
        let finished = t.status.finished();
        let need = self.needs_user(t);
        // Why the card does not move: the workflow says it, else the cards and plans that it waits for.
        let blocked = self.flow.waiting.get(&t.id).cloned().or_else(|| waits_text(t));
        let agent = self.runs.cards.get(&t.id).map(|r| r.choice.agent.clone()).or_else(|| t.owner.clone());
        let reference = t.reference.clone();
        v_flex()
            .id(("plan-progress-card", t.id as u64))
            .flex_none()
            .w_full()
            .gap_1p5()
            .p_2p5()
            .rounded(theme.radius)
            .border_1()
            .border_color(if need.is_some() { theme::question_color().opacity(0.6) } else { theme.border })
            .bg(theme.background)
            .shadow(theme::card_shadow(cx))
            .cursor_pointer()
            .hover(move |d| d.border_color(accent.opacity(0.5)))
            .when(finished, |d| d.opacity(0.7))
            .on_click(cx.listener(move |this, _, window, cx| {
                let _ = this.open_reference(&reference, window, cx);
            }))
            .child(
                h_flex()
                    .gap_1p5()
                    .text_xs()
                    .text_color(muted)
                    .child(theme::status_icon(t.status, cx).xsmall())
                    .child(t.reference.clone())
                    .child(div().flex_1())
                    .children(self.run_mark(t.id, cx)),
            )
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .line_clamp(2)
                    .text_ellipsis()
                    .child(kartaro_app::text::plain_title(&t.title)),
            )
            .child(
                h_flex()
                    .gap_1p5()
                    .text_xs()
                    .text_color(muted)
                    .children(agent.map(|a| h_flex().gap_1().child(avatar(&a, 14., cx)).child(a)))
                    .child(format!("{} for {}", t.status.label(), age(t.status_at, now())))
                    .child(div().flex_1())
                    .children(self.card_cost(t.id, format!("plan-cost-{}", t.id), cx)),
            )
            .children(need.map(|why| h_flex().child(badge(why, theme::question_color(), cx))))
            .children(blocked.map(|text| div().text_xs().text_color(muted).line_clamp(2).text_ellipsis().child(text)))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task() -> Task {
        Task {
            id: 1,
            reference: "api#1".into(),
            project: "api".into(),
            project_id: 1,
            number: 1,
            title: "Old".into(),
            description: "Old description".into(),
            status: Status::Todo,
            position: 1.,
            priority: Some(2),
            human: false,
            owner: None,
            created_by: "human".into(),
            tags: vec!["a".into()],
            waits_on: Vec::new(),
            waits_on_plans: Vec::new(),
            plan: None,
            parent: None,
            children: (0, 0),
            last_log: None,
            waiting: false,
            comments: 0,
            created_at: 0,
            updated_at: 0,
            status_at: 0,
            steps: Vec::new(),
            lease_at: None,
            code_stat: None,
            checked: false,
            agent: None,
            reviewers: None,
        }
    }

    #[test]
    fn only_a_card_that_did_not_start_shows_what_it_waits_for() {
        let mut t = task();
        assert_eq!(waits_text(&t), None);
        (t.waiting, t.waits_on, t.waits_on_plans) = (true, vec!["api#3".into()], vec![2]);
        for status in Status::ALL {
            t.status = status;
            let shown = matches!(status, Status::Backlog | Status::Todo);
            assert_eq!(waits_text(&t), shown.then(|| "Waits for api#3, plan #2".to_string()), "{status:?}");
        }
    }
}
