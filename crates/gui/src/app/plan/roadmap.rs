//! The chart "Timeline" of all the plans of a project (G-186).

use gpui::prelude::*;
use gpui::{AnyElement, Context, div};
use gpui_component::ActiveTheme;
use kartaro_app::chart::roadmap_rows;

use super::super::KartaroApp;
use super::timeline::{Place, chart};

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
        match roadmap_rows(&self.project_plans, &self.plan_timelines, query, &self.expanded_plans) {
            Ok(rows) => chart(Place::Page, rows, &self.roadmap_zoom, |app| &mut app.roadmap_zoom, cx),
            Err(text) => {
                let muted = cx.theme().muted_foreground;
                div().flex().justify_center().p_4().text_sm().text_color(muted).child(text).into_any_element()
            }
        }
    }
}
