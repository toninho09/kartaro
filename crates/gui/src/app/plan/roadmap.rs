//! The chart "Timeline" of all the plans of a project (G-186).
//! Doc: docs/gui/agents/plan-progress.md

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{AnyElement, Context, div};
use gpui_component::ActiveTheme;
use kartaro_core::timeline::{Span, newest_first, roadmap};
use kartaro_core::{PlanProgress, Status, now};

use super::super::KartaroApp;
use super::timeline::{ChartRow, Click, Place, chart, period};
use crate::theme;

impl KartaroApp {
    /// Selects "List" or "Timeline" on the tab "Plans".
    pub(super) fn show_roadmap(&mut self, show: bool, cx: &mut Context<Self>) {
        self.plans_roadmap = show;
        cx.notify();
    }

    /// Shows or hides the cards of the plan `id` on the chart.
    pub(in crate::app) fn toggle_roadmap_plan(&mut self, id: i64, cx: &mut Context<Self>) {
        if !self.expanded_plans.remove(&id) {
            self.expanded_plans.insert(id);
        }
        cx.notify();
    }

    /// One row for each plan that started and matches `query`, with its cards when it is open.
    pub(super) fn render_roadmap(&self, query: &str, cx: &mut Context<Self>) -> AnyElement {
        let started = roadmap(&self.project_plans, &self.plan_timelines);
        let none = started.is_empty();
        let found: Vec<_> = started.into_iter().filter(|(p, _)| p.matches(query)).collect();
        if found.is_empty() {
            let text = if none { "The chart shows when the first card of a plan starts." } else { "No plans match" };
            let muted = cx.theme().muted_foreground;
            return div().flex().justify_center().p_4().text_sm().text_color(muted).child(text).into_any_element();
        }
        let mut rows = Vec::new();
        for (p, bar) in found {
            let open = self.expanded_plans.contains(&p.plan.id);
            rows.push(self.plan_row(p, bar, open, cx));
            if open {
                // A deleted card has no row.
                let mut cards: Vec<_> = p.cards.iter().flatten().collect();
                newest_first(&mut cards, &self.plan_timelines, |t| t.id);
                for t in cards {
                    let mut row = self.card_row(t, cx);
                    row.faint |= p.plan.archived;
                    rows.push(row);
                }
            }
        }
        let now = now();
        let period = period(&rows, now);
        chart(Place::Page, rows, period, now, &self.roadmap_zoom, |app| &mut app.roadmap_zoom, cx)
    }

    fn plan_row(
        &self,
        p: &PlanProgress,
        bar: kartaro_core::timeline::PlanBar,
        open: bool,
        cx: &mut Context<Self>,
    ) -> ChartRow {
        let id = p.plan.id;
        let click: Click = Rc::new(cx.listener(move |this, _, window, cx| {
            // The search field leaves the screen: Esc must go to the board.
            this.focus_main(window, cx);
            this.show_plans(Some(id), cx);
        }));
        let toggle: Click = Rc::new(cx.listener(move |this, _, _, cx| this.toggle_roadmap_plan(id, cx)));
        ChartRow {
            header: true,
            label: format!("#{id} {}", p.plan.goal.lines().next().unwrap_or_default()),
            icon: None,
            note: None,
            // The status gives no color and no text here: the row has its own color.
            spans: vec![Span { status: Status::Doing, from: bar.from, to: bar.to }],
            check: None,
            milestone: bar.milestone,
            faint: p.plan.archived,
            on_click: Some(click),
            color: Some(theme::hex(theme::VIOLET)),
            toggle: Some((open, toggle)),
        }
    }
}
