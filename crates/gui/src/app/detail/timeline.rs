//! The section "Timeline" of the task dialog (G-190).

use gpui::prelude::*;
use gpui::{AnyElement, Context};
use gpui_component::v_flex;
use kartaro_app::chart::card_rows;
use kartaro_core::Task;
use kartaro_core::journal::OrLog;

use crate::app::plan::{Place, chart};
use crate::app::{KartaroApp, section_label};

impl KartaroApp {
    /// Reads the timeline of the card of the task dialog. The render runs no SQL (G-67).
    pub(in crate::app) fn read_card_line(&mut self) {
        let id = self.detail.as_ref().map(|d| d.task.id);
        self.card_line = id.and_then(|id| self.svc.card_timeline(id).or_log("read.card_timeline"));
    }

    /// The chart of the card. `None`: the card did not start.
    pub(super) fn timeline_section(&self, t: &Task, cx: &mut Context<Self>) -> Option<AnyElement> {
        let line = self.card_line.as_ref().filter(|line| line.task_id == t.id)?;
        let rows = card_rows(&t.reference, t.status, line);
        if rows.is_empty() {
            return None;
        }
        let chart = chart(Place::Section, rows, &self.card_zoom, |app| &mut app.card_zoom, cx);
        Some(v_flex().gap_1().child(section_label("Timeline", cx)).child(chart).into_any_element())
    }
}
