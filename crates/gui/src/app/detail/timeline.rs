//! The section "Timeline" of the task dialog (G-190).
//! Doc: docs/gui/task-dialog/activity.md

use gpui::prelude::*;
use gpui::{AnyElement, Context};
use gpui_component::v_flex;
use kartaro_core::journal::OrLog;
use kartaro_core::timeline::{CardTimeline, Span};
use kartaro_core::{Status, Task, now};

use crate::app::plan::{ChartRow, Place, chart, period};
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
        let now = now();
        let period = period(&rows, now);
        let chart = chart(Place::Section, rows, period, now, &self.card_zoom, |app| &mut app.card_zoom, cx);
        Some(v_flex().gap_1().child(section_label("Timeline", cx)).child(chart).into_any_element())
    }
}

/// The row of the card, with its milestone, then one row for each phase that the card had. No rows: the card
/// did not start.
fn card_rows(reference: &str, status: Status, line: &CardTimeline) -> Vec<ChartRow> {
    if line.spans.is_empty() {
        return Vec::new();
    }
    let row = |label: &str, icon: Status, spans: Vec<Span>| ChartRow {
        header: false,
        label: label.to_string(),
        icon: Some(icon),
        note: None,
        spans,
        check: None,
        milestone: None,
        faint: false,
        on_click: None,
        color: None,
        toggle: None,
    };
    let mut card = row(reference, status, line.spans.clone());
    card.header = true;
    card.milestone = line.end.filter(|_| line.delivered);
    let phases = [Status::Doing, Status::AwaitingHuman, Status::Review].into_iter().filter_map(|phase| {
        let spans: Vec<Span> = line.spans.iter().filter(|s| s.status == phase).copied().collect();
        (!spans.is_empty()).then(|| row(phase.label(), phase, spans))
    });
    std::iter::once(card).chain(phases).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(status: Status, from: i64, to: Option<i64>) -> Span {
        Span { status, from, to }
    }

    fn line(spans: Vec<Span>, end: Option<i64>, delivered: bool) -> CardTimeline {
        CardTimeline { task_id: 1, spans, end, delivered, finished: delivered }
    }

    #[test]
    fn the_card_is_first_and_each_phase_has_one_row() {
        let spans = vec![
            span(Status::Doing, 1, Some(2)),
            span(Status::Review, 2, Some(3)),
            span(Status::Doing, 3, Some(4)),
            span(Status::AwaitingHuman, 4, Some(5)),
            span(Status::Review, 5, Some(6)),
        ];
        let rows = card_rows("api#1", Status::Done, &line(spans.clone(), Some(6), true));
        let labels: Vec<_> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels, ["api#1", "Doing", "Awaiting human", "Review"]);
        assert_eq!(rows[0].spans, spans);
        assert_eq!(rows[1].spans, [spans[0], spans[2]]);
        assert_eq!(rows[3].spans, [spans[1], spans[4]]);
        let marks: Vec<_> = rows.iter().map(|r| r.milestone).collect();
        assert_eq!(marks, [Some(6), None, None, None]);
    }

    #[test]
    fn a_card_with_no_delivery_has_no_milestone_and_only_its_phases() {
        let rows = card_rows("api#1", Status::Doing, &line(vec![span(Status::Doing, 1, None)], None, false));
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].milestone, None);
        // An archive ends the bar, but it is not a delivery.
        let archived = line(vec![span(Status::Doing, 1, Some(2))], Some(9), false);
        assert_eq!(card_rows("api#1", Status::Archived, &archived)[0].milestone, None);
    }

    #[test]
    fn a_card_that_did_not_start_has_no_rows() {
        assert!(card_rows("api#1", Status::Todo, &line(Vec::new(), None, false)).is_empty());
        assert!(card_rows("api#1", Status::Done, &line(Vec::new(), Some(3), true)).is_empty());
    }
}
