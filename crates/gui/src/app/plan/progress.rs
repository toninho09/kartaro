//! The page of a plan with cards (P-38): the progress, what needs the user and the stages with the real cards.
//! Doc: docs/gui/agents/plan-progress.md

use std::collections::HashMap;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, div, relative};
use gpui_component::Disableable;
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::plan::stages;
use kartaro_core::plan_graph::PlanGraph;
use kartaro_core::timeline::{milestone, newest_first};
use kartaro_core::{Actor, Concurrency, PlanProgress, PlanReviewState, PlanState, Service, Status, Task, age, db, now};

use super::super::{KartaroApp, avatar, count_pill, section_label};
use super::graph::{Click as GraphClick, GraphLine, GraphNode};
use super::list::{PlansMode, plan_number, progress_bar};
use super::page::badge;
use super::stages::STAGE_W;
use super::timeline::{ChartRow, Click, Place, chart, period};
use crate::app::detail::segment;
use crate::theme;
use crate::theme::px;

/// The text of the final review state of a plan (P-154).
fn review_text(review: PlanReviewState, card_status: Option<Status>) -> &'static str {
    match review {
        PlanReviewState::NoReview => "The final review has not started.",
        PlanReviewState::InProgress => "The final review is in progress.",
        PlanReviewState::Approved => "The final review approved the plan.",
        PlanReviewState::ChangesRequested if card_status == Some(Status::Todo) => {
            "The reviewers asked for changes. A correction card is in progress."
        }
        PlanReviewState::ChangesRequested => {
            "The reviewers asked for changes at the round limit. The plan waits for you."
        }
        PlanReviewState::Failed => "The final review failed. The plan waits for you.",
    }
}

/// The cards and the plans that hold the card. `None` after its start: they do not stop it any more.
fn waits_text(t: &Task) -> Option<String> {
    if !t.waiting || !matches!(t.status, Status::Backlog | Status::Todo) {
        return None;
    }
    if let Some(hold) = &t.plan_change_hold {
        let mut chars = hold.chars();
        let text = match chars.next() {
            Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
            None => String::new(),
        };
        return Some(text);
    }
    let plans = t.waits_on_plans.iter().map(|id| format!("plan #{id}"));
    let waits: Vec<_> = t.waits_on.iter().cloned().chain(plans).collect();
    (!waits.is_empty()).then(|| format!("Waits for {}", waits.join(", ")))
}

/// The state of a card that the progress card and the graph node show.
struct CardDetails {
    need: Option<&'static str>,
    blocked: Option<String>,
    agent: Option<String>,
}

impl KartaroApp {
    fn card_details(&self, t: &Task) -> CardDetails {
        CardDetails {
            need: self.needs_user(t),
            // Why the card does not move: the workflow says it, else the cards and plans that it waits for.
            blocked: self.run_waiting.get(&t.id).cloned().or_else(|| waits_text(t)),
            agent: self.board_runs.get(&t.id).map(|r| r.choice.agent.clone()).or_else(|| t.owner.clone()),
        }
    }
}

/// The status and the age of a card, for example "Doing for 2m".
fn status_age(t: &Task, now: i64) -> String {
    format!("{} for {}", t.status.label(), age(t.status_at, now))
}

/// The text of the short line below the title of a card: what it needs first, else what blocks it,
/// else its status and its age.
fn note_text(details: &CardDetails, t: &Task, now: i64) -> String {
    if let Some(why) = details.need {
        return why.to_string();
    }
    if let Some(blocked) = &details.blocked {
        return blocked.clone();
    }
    status_age(t, now)
}

impl KartaroApp {
    /// Merges the base branch into the branch of a plan with one branch (P-152, P-153).
    /// The git work runs off the UI thread.
    fn update_plan_from_base(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.plan_updating.is_some() {
            return;
        }
        self.plan_updating = Some(id);
        self.git_work += 1;
        cx.notify();
        let work = cx.background_executor().spawn(async move {
            let mut svc = Service::open(&db::default_db_path())?;
            svc.update_plan_branch(&Actor::Human, id)
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.git_work = this.git_work.saturating_sub(1);
                if this.plan_updating == Some(id) {
                    this.plan_updating = None;
                }
                match result {
                    Ok(up) if up.conflicts.is_empty() => {
                        this.notice(format!("Updated {} from {}", up.branch, up.base), cx);
                    }
                    Ok(up) => {
                        let n = up.conflicts.len();
                        let files = up.conflicts.join(", ");
                        let text = if n == 1 {
                            format!("Conflict in 1 file: {files}")
                        } else {
                            format!("Conflict in {n} files: {files}")
                        };
                        this.error(text, cx);
                    }
                    Err(e) => this.error(e.to_string(), cx),
                }
                this.poll(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn render_plan_progress(&self, p: &PlanProgress, cx: &mut Context<Self>) -> AnyElement {
        let budget = self.render_plan_budget(p, cx);
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let (column_bg, radius) = (theme.muted.opacity(0.5), theme.radius_lg);
        let question = theme::question_color();
        let summary = p.plan.summary.trim().to_string();
        let archive = (p.plan.state == PlanState::Approved).then(|| self.archive_button(p, true, cx));
        let waits = (!p.plan.archived && !p.finished()).then(|| self.plan_waits_menu(&p.plan, cx));
        let workflow = self.current_workflow.as_ref().filter(|(key, _)| key == &p.plan.project).map(|(_, wf)| wf);
        let can_edit_reviewers = workflow.is_some_and(|wf| wf.concurrency == Concurrency::Worktree)
            && p.plan.shared_branch
            && !p.plan.same_agent
            && !p.plan.archived
            && !p.finished();
        let review_card = p.review_card.as_ref().filter(|card| card.status != Status::Archived);
        let show_review = !p.plan.same_agent
            && (can_edit_reviewers
                || p.plan.shared_branch
                || review_card.is_some()
                || p.review != PlanReviewState::NoReview);
        let review = show_review.then(|| {
            let waiting = matches!(p.review, PlanReviewState::ChangesRequested | PlanReviewState::Failed);
            let color = if waiting { theme::question_color() } else { muted };
            let mut row = h_flex().flex_wrap().items_center().gap_2().child(section_label("Final review", cx)).child(
                div()
                    .text_xs()
                    .text_color(color)
                    .child(review_text(p.review, p.review_card.as_ref().map(|t| t.status))),
            );
            if let Some(card) = review_card {
                let reference = card.reference.clone();
                let title = card.title.clone();
                row = row.child(
                    Button::new(("plan-review-card", card.id as u64))
                        .label(format!("Review card · {}", card.reference))
                        .outline()
                        .xsmall()
                        .tooltip(title)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let _ = this.open_reference(&reference, window, cx);
                        })),
                );
            }
            let mut section = v_flex().gap_1().child(row);
            if can_edit_reviewers
                && p.review == PlanReviewState::NoReview
                && let Some(wf) = workflow
            {
                section =
                    section.child(self.render_plan_final_reviewers(&p.plan.project, wf, p.plan.reviewers.as_ref(), cx));
            }
            section.into_any_element()
        });
        let details = self.plans_view.is_some_and(|v| v.details);
        let top = v_flex()
            .id("plan-progress-top")
            .flex_none()
            // In a low window, a proposal and the open details can need more than the page.
            .max_h(relative(0.8))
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
                    .child(div().flex_1().min_w_0().text_sm().line_clamp(2).text_ellipsis().child(p.plan.goal.clone())),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .when(p.plan.archived, |d| d.child(badge("Archived", muted, cx)))
                    .when(!p.plan.archived && p.finished(), |d| {
                        d.child(badge("Finished", theme::hex(theme::GREEN), cx))
                    })
                    .when(p.plan.same_agent, |d| d.child(badge("Same agent", muted, cx)))
                    .when_some(p.branch.clone(), |d, branch| {
                        d.child(div().text_xs().text_color(muted).child(format!("Branch: {branch}")))
                    })
                    .when(!p.plan.target_branch.is_empty(), |d| {
                        let target = &p.plan.target_branch;
                        d.child(div().text_xs().text_color(muted).child(format!("Target: {target}")))
                    })
                    .when(p.merge.is_some(), |d| {
                        let id = p.plan.id;
                        d.child(
                            Button::new("plan-merge")
                                .label("Merge")
                                .icon(Lucide::GitMerge)
                                .primary()
                                .xsmall()
                                .tooltip("Merge the branch with the code of all the cards")
                                .on_click(cx.listener(move |this, _, window, cx| this.open_plan_merge(id, window, cx))),
                        )
                    })
                    .when(p.plan.shared_branch && p.branch.is_some(), |d| {
                        let id = p.plan.id;
                        let busy = self.plan_updating.is_some();
                        let own = self.plan_updating == Some(id);
                        d.child(
                            Button::new("plan-update")
                                .label(if own {
                                    "Updating…"
                                } else if p.plan.target_branch.is_empty() {
                                    "Update from base"
                                } else {
                                    "Update from target"
                                })
                                .icon(Lucide::RefreshCw)
                                .outline()
                                .xsmall()
                                .disabled(busy)
                                .tooltip(if busy {
                                    "Wait for the update of the plan branch to end"
                                } else {
                                    "Merge the base or target branch into the plan branch (P-153)"
                                })
                                .on_click(cx.listener(move |this, _, _, cx| this.update_plan_from_base(id, cx))),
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
            .when(!p.merge_blocked.is_empty(), |d| {
                d.child(
                    div()
                        .text_xs()
                        .text_color(theme::question_color())
                        .child(format!("The plan cannot merge now: {}", p.merge_blocked)),
                )
            })
            .children(review)
            .child(div().flex_none().child(progress_bar(p, cx)))
            .child(
                h_flex()
                    .gap_4()
                    .text_xs()
                    .text_color(muted)
                    .child(self.progress_text(p))
                    .child(div().flex_1())
                    .children(p.spent.text()),
            )
            .children(self.render_plan_change(p, cx))
            .child(budget)
            .child(
                h_flex().child(
                    Button::new("plan-details")
                        .label(if details { "Hide details" } else { "Show details" })
                        .icon(if details { IconName::ChevronDown } else { IconName::ChevronRight })
                        .ghost()
                        .xsmall()
                        .tooltip("The full goal and the decisions for all the cards")
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(view) = &mut this.plans_view {
                                view.details = !view.details;
                            }
                            cx.notify();
                        })),
                ),
            )
            .when(details, |d| {
                d.child(
                    v_flex()
                        .id("plan-progress-details")
                        .flex_none()
                        .max_h(px(260.))
                        .overflow_y_scroll()
                        .gap_2()
                        .child(section_label("Goal", cx))
                        .child(div().text_sm().child(p.plan.goal.clone()))
                        .when(!summary.is_empty(), |d| {
                            d.child(section_label("Decisions for all the cards", cx)).child(
                                div().text_sm().child(
                                    crate::app::detail::markdown(("plan-summary", p.plan.id as u64), summary)
                                        .selectable(true),
                                ),
                            )
                        }),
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
        let mode = self.plans_view.map(|v| v.mode).unwrap_or_default();
        let options = [
            (PlansMode::Stages, ("plan-tab-stages", "Stages")),
            (PlansMode::Timeline, ("plan-tab-timeline", "Timeline")),
            (PlansMode::Graph, ("plan-tab-graph", "Graph")),
        ];
        let tabs = h_flex().flex_none().px_3().pt_2().child(self.selector(&options, mode, Self::show_plan_mode, cx));
        match mode {
            PlansMode::Timeline => {
                let chart = self.render_plan_timeline(p, cx);
                return v_flex()
                    .size_full()
                    .child(top)
                    .children(needs)
                    .child(tabs)
                    .child(div().flex_1().min_h_0().child(chart))
                    .into_any_element();
            }
            PlansMode::Graph => {
                let graph = self.render_plan_graph(p, cx);
                return v_flex()
                    .size_full()
                    .child(top)
                    .children(needs)
                    .child(tabs)
                    .child(div().flex_1().min_h_0().child(graph))
                    .into_any_element();
            }
            PlansMode::Stages => {}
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
                                .child(crate::app::widgets::plain_title(&p.plan.items[*i].title)),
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

    /// A segmented control with typed options. Each option has its value, its id and its label.
    pub(super) fn selector<T: Copy + PartialEq + 'static>(
        &self,
        options: &[(T, (&'static str, &'static str))],
        selected: T,
        select: fn(&mut Self, T, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let buttons: Vec<_> = options
            .iter()
            .map(|&(value, (id, label))| {
                segment(id, label, selected == value, cx)
                    .on_click(cx.listener(move |this, _, _, cx| select(this, value, cx)))
            })
            .collect();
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
            label: format!("{} {}", t.reference, crate::app::widgets::plain_title(&t.title)),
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

    /// The graph of the dependencies of the cards (G-198).
    fn render_plan_graph(&self, p: &PlanProgress, cx: &mut Context<Self>) -> AnyElement {
        let graph = PlanGraph::from_progress(p);
        let started = now();
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let green = theme::hex(theme::GREEN);
        let gray = muted.opacity(0.45);
        let mut rows: HashMap<usize, usize> = HashMap::new();
        let mut nodes = Vec::new();
        for (index, card) in p.cards.iter().enumerate() {
            let Some(t) = card else { continue };
            let Some(column) = graph.columns.get(index).copied().flatten() else { continue };
            let row = {
                let next = rows.entry(column).or_insert(0);
                let row = *next;
                *next += 1;
                row
            };
            let (before, after) = graph.chain(index);
            let details = self.card_details(t);
            let note =
                if let Some(why) = details.need {
                    h_flex().child(badge(why, theme::question_color(), cx)).into_any_element()
                } else if details.blocked.is_some() {
                    div()
                        .text_xs()
                        .text_color(muted)
                        .line_clamp(1)
                        .text_ellipsis()
                        .child(note_text(&details, t, started))
                        .into_any_element()
                } else {
                    let status = div().min_w_0().truncate().child(status_age(t, started));
                    h_flex()
                        .gap_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_xs()
                        .text_color(muted)
                        .children(details.agent.as_ref().map(|agent| {
                            h_flex().flex_none().gap_1().child(avatar(agent, 14., cx)).child(agent.clone())
                        }))
                        .child(status)
                        .into_any_element()
                };
            let reference = t.reference.clone();
            let click: GraphClick = Rc::new(cx.listener(move |this, _, window, cx| {
                let _ = this.open_reference(&reference, window, cx);
            }));
            let mut chain = before;
            chain.extend(after);
            chain.push(index);
            nodes.push(GraphNode {
                index,
                column,
                row,
                icon: Some(theme::status_icon(t.status, cx).xsmall().into_any_element()),
                reference: t.reference.clone(),
                mark: self.run_mark(t.id, cx),
                title: crate::app::widgets::plain_title(&t.title),
                note: Some(note),
                chain,
                selected: false,
                skipped: false,
                click,
            });
        }
        let lines = graph
            .lines
            .iter()
            .filter_map(|&(from, to)| {
                let origin = p.cards.get(from)?.as_ref()?;
                let color = if origin.status.finished() { green } else { gray };
                Some(GraphLine { from, to, color })
            })
            .collect();
        self.render_graph(nodes, lines, cx)
    }

    fn render_progress_card(&self, t: &Task, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let accent = theme::hex(theme::ACCENT);
        let finished = t.status.finished();
        let CardDetails { need, blocked, agent } = self.card_details(t);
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
                    .child(crate::app::widgets::plain_title(&t.title)),
            )
            .child(
                h_flex()
                    .gap_1p5()
                    .text_xs()
                    .text_color(muted)
                    .children(agent.map(|a| h_flex().gap_1().child(avatar(&a, 14., cx)).child(a)))
                    .child(status_age(t, now()))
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
    use crate::app::undo::tests::task;

    #[test]
    fn the_final_review_text_tells_when_it_waits_for_the_human() {
        assert_eq!(review_text(PlanReviewState::NoReview, None), "The final review has not started.");
        assert_eq!(review_text(PlanReviewState::InProgress, None), "The final review is in progress.");
        assert_eq!(review_text(PlanReviewState::Approved, None), "The final review approved the plan.");
        assert_eq!(
            review_text(PlanReviewState::ChangesRequested, Some(Status::Todo)),
            "The reviewers asked for changes. A correction card is in progress."
        );
        for status in [Some(Status::Review), None] {
            assert_eq!(
                review_text(PlanReviewState::ChangesRequested, status),
                "The reviewers asked for changes at the round limit. The plan waits for you."
            );
        }
        assert_eq!(
            review_text(PlanReviewState::Failed, Some(Status::Review)),
            "The final review failed. The plan waits for you."
        );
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

    #[test]
    fn the_third_line_shows_the_first_existing_reason() {
        let mut t = task();
        t.status = Status::Doing;
        t.status_at = 100;
        let mut details = CardDetails { need: None, blocked: None, agent: None };
        assert_eq!(note_text(&details, &t, 160), "Doing for 1m");
        details.blocked = Some("Waits for api#3".into());
        assert_eq!(note_text(&details, &t, 160), "Waits for api#3");
        details.need = Some("Asks you");
        assert_eq!(note_text(&details, &t, 160), "Asks you");
    }
}
