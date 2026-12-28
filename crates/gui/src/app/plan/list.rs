//! The tab "Plans" of a project (P-38): the drafts, the plans in progress and the finished plans.

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, Hsla, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::Input;
use gpui_component::{ActiveTheme, Icon, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_app::plans::{NO_MATCH, NOTHING, Sections, goal_line, open_count, progress_parts, state_text};
use kartaro_core::{PlanProgress, PlanState, age, now};

use super::super::dialogs::PendingDiscard;
use super::super::palette::Cmd;
use super::super::{KartaroApp, Scope, count_pill};
use super::page::{PlanTab, badge};
use super::tone_color;
use crate::theme;
use crate::theme::px;

/// The tab "Plans" of one project.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::app) struct PlansView {
    pub project: i64,
    /// The plan whose progress shows. `None`: the list.
    pub open: Option<i64>,
    /// The progress shows the chart "Timeline" in place of the stages.
    pub timeline: bool,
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
        self.plans_view = Some(PlansView { project, open, timeline: false });
        self.load_plan_timelines();
        self.plan_zoom.go_to_end();
        self.plan_zoom.unhover();
        self.roadmap_zoom.unhover();
        // The board and its selection are not on the screen.
        self.selection.clear();
        cx.notify();
    }

    /// Selects "Stages" or "Timeline" on the progress of a plan.
    pub(in crate::app) fn show_timeline(&mut self, timeline: bool, cx: &mut Context<Self>) {
        if let Some(view) = &mut self.plans_view {
            view.timeline = timeline;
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
        open_count(&self.project_plans)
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
                .child(div().text_base().font_weight(FontWeight::SEMIBOLD).child(NOTHING.0))
                .child(div().text_sm().text_color(muted).child(NOTHING.1))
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
        let found = Sections::new(&self.project_plans, &query);
        let sections = [
            ("Drafts", &found.drafts, theme::question_color()),
            ("In progress", &found.working, theme::hex(theme::ACCENT)),
            ("Finished", &found.finished, theme::hex(theme::GREEN)),
        ];
        let search = Input::new(&self.plan_search)
            .small()
            .prefix(Icon::new(Lucide::Search).xsmall().text_color(muted))
            .cleanable(true);
        let options = [("plans-tab-list", "List"), ("plans-tab-timeline", "Timeline")];
        let toolbar = h_flex()
            .flex_none()
            .w_full()
            .max_w(px(860.))
            .gap_2()
            .child(div().flex_1().child(search))
            .child(self.selector(options, self.plans_roadmap, Self::show_roadmap, cx));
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
            list = list.child(h_flex().justify_center().text_sm().text_color(muted).child(NO_MATCH));
        }
        for (name, plans, color) in sections.into_iter().filter(|(_, plans, _)| !plans.is_empty()) {
            let title =
                h_flex().gap_2().px_1().text_sm().font_weight(FontWeight::SEMIBOLD).child(name).child(count_pill(
                    plans.len(),
                    color,
                    cx,
                ));
            let rows: Vec<AnyElement> = plans.iter().map(|p| self.render_plan_row(p, cx)).collect();
            list = list.child(v_flex().flex_none().gap_2().child(title).children(rows));
        }
        let archived = found.archived;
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
        let (muted, accent) = (theme.muted_foreground, theme::hex(theme::ACCENT));
        let (id, state) = (p.plan.id, p.plan.state);
        let approved = state == PlanState::Approved;
        let (mark, text) = state_text(p, &self.runs);
        let mark = mark.map(|(text, tone)| (text, tone_color(tone, cx)));
        let goal = goal_line(&p.plan).to_string();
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
                    .children(p.spent.cost_text().map(|c| div().flex_none().text_xs().text_color(muted).child(c)))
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
}

/// "#14": the number that the agents use for the plan. It does not shrink beside a long goal.
pub(super) fn plan_number(id: i64, cx: &gpui::App) -> gpui::Div {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    div().flex_none().text_xs().text_color(theme.muted_foreground).font_family(mono).child(format!("#{id}"))
}

/// The finished cards in green, then the cards at work in the accent color.
pub(super) fn progress_bar(p: &PlanProgress, cx: &gpui::App) -> AnyElement {
    let (done, work) = progress_parts(p);
    let part = |width: f32, color: Hsla| div().h_full().flex_none().w(gpui::relative(width)).bg(color);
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
