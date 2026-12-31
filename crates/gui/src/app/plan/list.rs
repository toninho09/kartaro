//! The tab "Plans" of a project: the drafts, the plans in progress and the finished plans.
//! Doc: docs/gui/agents/plan-progress.md

use crate::app::widgets::cost_label;
use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, Hsla, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::Input;
use gpui_component::{ActiveTheme, Icon, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::{PlanProgress, PlanState, RunState, Status, Task, age, now};

use super::super::dialogs::PendingDiscard;
use super::super::palette::Cmd;
use super::super::{KartaroApp, Scope, count_pill};
use super::cards;
use super::page::{PlanTab, badge};
use crate::theme;
use crate::theme::px;

/// The view of the progress page of a plan.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::app) enum PlansMode {
    /// The stages and the cards.
    #[default]
    Stages,
    /// The chart "Timeline".
    Timeline,
    /// The dependency graph.
    Graph,
}

/// The tab "Plans" of one project.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::app) struct PlansView {
    pub project: i64,
    /// The plan whose progress shows. `None`: the list.
    pub open: Option<i64>,
    /// The view of the progress page.
    pub mode: PlansMode,
    /// The progress page shows the full goal and the decisions.
    pub details: bool,
}

impl KartaroApp {
    /// The tab, when it is open for the project of the board.
    fn plans_tab(&self) -> Option<PlansView> {
        self.plans_view.filter(|v| self.scope == Some(Scope::Project(v.project)))
    }

    pub(in crate::app) fn plans_open(&self) -> bool {
        self.plans_tab().is_some()
    }

    /// Shows the list of the plans, or the progress of the plan `open`.
    pub(in crate::app) fn show_plans(&mut self, open: Option<i64>, cx: &mut Context<Self>) {
        let Some(project) = self.project().map(|p| p.id) else { return };
        self.show_own_board(cx);
        self.leave_schedules();
        self.leave_costs();
        self.leave_chats();
        self.leave_team();
        self.plans_view = Some(PlansView { project, open, mode: PlansMode::Stages, details: false });
        self.load_plan_timelines();
        self.plan_zoom.go_to_end();
        self.plan_zoom.unhover();
        self.roadmap_zoom.unhover();
        self.plan_graph.hovered = None;
        // The board and its selection are not on the screen.
        self.selection.clear();
        cx.notify();
    }

    /// Selects the view of the progress page of a plan.
    pub(in crate::app) fn show_plan_mode(&mut self, mode: PlansMode, cx: &mut Context<Self>) {
        if let Some(view) = &mut self.plans_view {
            view.mode = mode;
            self.plan_graph.hovered = None;
            cx.notify();
        }
    }

    /// Opens the progress of the plan `id` from a card of the project `project_id`. It closes the task
    /// dialog and all that has priority over the tab "Plans" in the main area.
    pub(in crate::app) fn open_plan_of_card(
        &mut self,
        id: i64,
        project_id: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_dialog(cx) {
            if self.has_unsaved_changes(cx) {
                return self.open_discard(PendingDiscard::Plan(id, project_id), window, cx);
            }
            window.close_dialog(cx);
        }
        self.clear_dialog_state();
        let again = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            this.open_plan_of_card(id, project_id, window, cx)
        };
        if self.ask_leave_team(again, window, cx) {
            return;
        }
        if self.current != Some(project_id) {
            self.remember_page(cx);
        }
        self.terminal_open = None;
        // A draft that the database refuses keeps its page open.
        if self.close_plan_page(cx) {
            if self.current != Some(project_id) {
                self.set_scope(Scope::Project(project_id));
                self.reload(cx);
            }
            self.show_plans(Some(id), cx);
            self.focus_main(window, cx);
        }
        self.sync_terminal_visible(cx);
    }

    /// Esc: from the progress to the list, and from the list to the board. `false`: no tab is open.
    pub(in crate::app) fn leave_plans(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(view) = self.plans_tab() else { return false };
        self.plans_view = view.open.map(|_| PlansView { open: None, ..view });
        cx.notify();
        true
    }

    /// The number of plans of the project that are not finished.
    pub(in crate::app) fn open_plans(&self) -> usize {
        self.project_plans.iter().filter(|p| !p.plan.archived && !p.finished()).count()
    }

    /// Why the card needs the user. A card in Review whose reviewer still works does not need the user.
    pub(super) fn needs_user(&self, t: &Task) -> Option<&'static str> {
        let run = self.board_runs.get(&t.id);
        match t.status {
            Status::AwaitingHuman => Some("Asks you"),
            _ if run.is_some_and(|r| r.state == RunState::Failed) => Some("The agent failed"),
            Status::Review if !run.is_some_and(|r| r.state.active()) => Some("Review"),
            _ => None,
        }
    }

    /// The tab, in place of the board.
    pub(in crate::app) fn render_plans(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let view = self.plans_tab()?;
        let open = view.open.and_then(|id| self.project_plans.iter().find(|p| p.plan.id == id));
        let body = match open {
            Some(p) => self.render_plan_progress(p, cx),
            None => self.render_plan_list(cx),
        };
        let header = self.render_header(cx);
        Some(
            v_flex()
                .id("plans")
                .key_context("Plans")
                .track_focus(&self.board_focus)
                .flex_1()
                .h_full()
                .min_w_0()
                .child(header)
                .child(div().flex_1().min_h_0().w_full().child(body))
                .into_any_element(),
        )
    }

    fn render_plan_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        if self.project_plans.is_empty() {
            return v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap_3()
                .child(Icon::new(Lucide::ListOrdered).large().text_color(muted))
                .child(div().text_base().font_weight(FontWeight::SEMIBOLD).child("No plans yet"))
                .child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child("Write a goal. An agent makes the cards, and you follow them here."),
                )
                .child(
                    Button::new("plans-first")
                        .label("Plan with agent")
                        .primary()
                        .small()
                        .on_click(cx.listener(|this, _, window, cx| this.run_cmd(Cmd::Plan, window, cx))),
                )
                .into_any_element();
        }
        let query = self.plan_search.read(cx).value().trim().to_string();
        let found: Vec<&PlanProgress> = self.project_plans.iter().filter(|p| p.matches(&query)).collect();
        let group = |approved: bool, finished: bool| {
            found
                .iter()
                .copied()
                .filter(move |p| !p.plan.archived)
                .filter(move |p| (p.plan.state == PlanState::Approved) == approved && p.finished() == finished)
                .collect::<Vec<_>>()
        };
        let sections = [
            ("Drafts", group(false, false), theme::question_color()),
            ("In progress", group(true, false), theme::hex(theme::ACCENT)),
            ("Finished", group(true, true), theme::hex(theme::GREEN)),
        ];
        let search = Input::new(&self.plan_search)
            .small()
            .prefix(Icon::new(Lucide::Search).xsmall().text_color(muted))
            .cleanable(true);
        let options = [(false, ("plans-tab-list", "List")), (true, ("plans-tab-timeline", "Timeline"))];
        let toolbar = h_flex()
            .flex_none()
            .w_full()
            .max_w(px(860.))
            .gap_2()
            .child(div().flex_1().child(search))
            .child(self.selector(&options, self.plans_roadmap, Self::show_roadmap, cx));
        if self.plans_roadmap {
            // The chart has the full width.
            return v_flex()
                .size_full()
                .child(h_flex().flex_none().justify_center().p_4().pb_0().child(toolbar))
                .child(div().flex_1().min_h_0().child(self.render_roadmap(&query, cx)))
                .into_any_element();
        }
        let mut list = v_flex().w_full().max_w(px(860.)).gap_5().child(toolbar);
        if found.is_empty() {
            list = list.child(h_flex().justify_center().text_sm().text_color(muted).child("No plans match"));
        }
        for (name, plans, color) in sections.into_iter().filter(|(_, plans, _)| !plans.is_empty()) {
            let title =
                h_flex().gap_2().px_1().text_sm().font_weight(FontWeight::SEMIBOLD).child(name).child(count_pill(
                    plans.len(),
                    color,
                    cx,
                ));
            let rows: Vec<AnyElement> = plans.into_iter().map(|p| self.render_plan_row(p, cx)).collect();
            list = list.child(v_flex().flex_none().gap_2().child(title).children(rows));
        }
        let archived: Vec<_> = found.iter().copied().filter(|p| p.plan.archived).collect();
        if !archived.is_empty() {
            // A search shows its results. The state of the user comes back with an empty field.
            let searching = !query.is_empty();
            let open = searching || self.archived_plans_open;
            let chevron = if open { Lucide::ChevronDown } else { Lucide::ChevronRight };
            let title = h_flex()
                .id("plans-archived")
                .gap_2()
                .px_1()
                .cursor_pointer()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(Icon::new(chevron).xsmall().text_color(muted))
                .child("Archived")
                .child(count_pill(archived.len(), muted, cx))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !searching {
                        this.archived_plans_open = !this.archived_plans_open;
                        cx.notify();
                    }
                }));
            let shown = archived.into_iter().filter(|_| open);
            let rows: Vec<AnyElement> = shown.map(|p| self.render_plan_row(p, cx)).collect();
            list = list.child(v_flex().flex_none().gap_2().child(title).children(rows));
        }
        div()
            .id("plan-list")
            .size_full()
            .overflow_y_scroll()
            .p_4()
            .child(h_flex().w_full().justify_center().child(list))
            .into_any_element()
    }

    fn render_plan_row(&self, p: &PlanProgress, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, accent, danger) = (theme.muted_foreground, theme::hex(theme::ACCENT), theme.danger);
        let (id, state) = (p.plan.id, p.plan.state);
        let approved = state == PlanState::Approved;
        let need = p.cards.iter().flatten().filter(|t| self.needs_user(t).is_some()).count();
        let (mark, text): (Option<(String, Hsla)>, String) = match state {
            PlanState::Planning => {
                (Some(("Planning".into(), accent)), format!("{} makes the plan", p.plan.choice.text()))
            }
            PlanState::Failed => (Some(("Failed".into(), danger)), p.plan.reason.clone()),
            PlanState::Approved => (
                (need > 0)
                    .then(|| (format!("{need} need{} you", if need == 1 { "s" } else { "" }), theme::question_color())),
                self.progress_text(p),
            ),
            _ if p.plan.asked.is_some() => {
                (Some((format!("Draft {}", p.plan.revision), accent)), "You asked the agent for changes".into())
            }
            _ => (
                Some((format!("Draft {}", p.plan.revision), theme::question_color())),
                format!("{} to approve", cards(p.plan.items.len())),
            ),
        };
        let goal = p.plan.goal.lines().next().unwrap_or_default().to_string();
        let archive = approved.then(|| self.archive_button(p, false, cx));
        let theme = cx.theme();
        v_flex()
            .id(("plan-row", id as u64))
            .w_full()
            .gap_2()
            .px_4()
            .py_3()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .shadow(theme::card_shadow(cx))
            .cursor_pointer()
            .hover(move |d| d.border_color(accent.opacity(0.5)))
            .on_click(cx.listener(move |this, _, window, cx| {
                // The search field leaves the screen: Esc must go to the board.
                this.focus_main(window, cx);
                if approved { this.show_plans(Some(id), cx) } else { this.open_plan(id, PlanTab::Card, window, cx) }
            }))
            .child(
                h_flex()
                    .gap_2()
                    .child(plan_number(id, cx))
                    .child(div().flex_1().min_w_0().truncate().text_sm().font_weight(FontWeight::MEDIUM).child(goal))
                    .children(p.plan.held_by().map(|plans| badge(format!("Waits for {plans}"), muted, cx)))
                    .children(mark.map(|(text, color)| badge(text, color, cx)))
                    .children(
                        cost_label(format!("plan-cost-{}", p.plan.id), p.spent.cost_text())
                            .map(|c| c.flex_none().text_xs().text_color(muted)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(muted)
                            .child(format!("{} ago", age(p.plan.created_at, now()))),
                    )
                    .children(archive),
            )
            .when(approved && !p.finished(), |d| d.child(progress_bar(p, cx)))
            .child(div().text_xs().text_color(muted).truncate().child(text))
            .into_any_element()
    }

    /// For example "4 of 7 done · 2 in progress · 1 in review".
    pub(super) fn progress_text(&self, p: &PlanProgress) -> String {
        let (done, all) = p.done();
        let count = |status| p.cards.iter().flatten().filter(|t| t.status == status).count();
        let mut facts = vec![format!("{done} of {all} done")];
        for (status, text) in
            [(Status::Doing, "in progress"), (Status::Review, "in review"), (Status::AwaitingHuman, "with a question")]
        {
            let n = count(status);
            if n > 0 {
                facts.push(format!("{n} {text}"));
            }
        }
        facts.join(" · ")
    }
}

/// "#14": the number that the agents use for the plan. It does not shrink beside a long goal.
// The agents say "plan 14", so the human must see the same number.
pub(super) fn plan_number(id: i64, cx: &gpui::App) -> gpui::Div {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    div().flex_none().text_xs().text_color(theme.muted_foreground).font_family(mono).child(format!("#{id}"))
}

/// The finished cards in green, then the cards at work in the accent color.
pub(super) fn progress_bar(p: &PlanProgress, cx: &gpui::App) -> AnyElement {
    let (done, all) = p.done();
    let open = [Status::Doing, Status::Review, Status::AwaitingHuman];
    let work = p.cards.iter().flatten().filter(|t| open.contains(&t.status)).count();
    let part =
        |n: usize, color: Hsla| div().h_full().flex_none().w(gpui::relative(n as f32 / all.max(1) as f32)).bg(color);
    h_flex()
        .w_full()
        .h(px(6.))
        .rounded_full()
        .overflow_hidden()
        .bg(cx.theme().muted)
        .child(part(done, theme::hex(theme::GREEN)))
        .child(part(work, theme::hex(theme::ACCENT)))
        .into_any_element()
}
