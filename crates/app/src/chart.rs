//! The chart "Timeline" of a card, of a plan and of all the plans (G-185, G-186, G-190): its rows, its scale and the
//! places on its time axis. Each interface draws it.

use std::collections::{HashMap, HashSet};

use kartaro_core::plan::stages;
use kartaro_core::timeline::{CardTimeline, PlanBar, Span, milestone, newest_first, roadmap, time_label};
use kartaro_core::{PlanProgress, Spent, Status, Task};

use crate::palette;
use crate::plans::goal_line;
use crate::text::plain_title;

/// The phases that a bar can show, in the order of the legend.
pub const PHASES: [Status; 3] = [Status::Doing, Status::AwaitingHuman, Status::Review];

/// How much time one part of the width has (G-187).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scale {
    /// The period fits the width.
    #[default]
    Fit,
    Hour,
    Day,
    Week,
}

impl Scale {
    pub const ALL: [(Scale, &'static str); 4] =
        [(Scale::Fit, "Fit"), (Scale::Hour, "Hour"), (Scale::Day, "Day"), (Scale::Week, "Week")];

    /// The seconds of the unit and its width. `None`: no fixed width.
    fn unit(self) -> Option<(i64, f32)> {
        match self {
            Scale::Fit => None,
            Scale::Hour => Some((3600, 60.)),
            Scale::Day => Some((86_400, 120.)),
            Scale::Week => Some((7 * 86_400, 140.)),
        }
    }

    /// The width of the period, before the zoom of the interface.
    pub fn width(self, (from, to): (i64, i64)) -> Option<f32> {
        self.unit().map(|(secs, width)| ((to - from) as f64 / secs as f64) as f32 * width)
    }
}

/// What a click on a row opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// The reference of a card.
    Card(String),
    Plan(i64),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    /// The title of a group of rows.
    pub header: bool,
    pub label: String,
    pub icon: Option<Status>,
    /// A muted text after the label.
    pub note: Option<String>,
    pub spans: Vec<Span>,
    /// The time of the ✓.
    pub check: Option<i64>,
    /// The time of the diamond.
    pub milestone: Option<i64>,
    pub faint: bool,
    pub target: Option<Target>,
    /// One color for all the bars, in place of the colors of the phases.
    pub color: Option<u32>,
    /// A plan whose cards can show: `true` when they show.
    pub expanded: Option<bool>,
}

impl Row {
    /// `true` when a phase of the row did not end.
    pub fn open(&self) -> bool {
        self.spans.iter().any(|s| s.to.is_none())
    }
}

/// From the first time of the rows to the last one. An open phase goes to `now`. `None`: no times.
pub fn period(rows: &[Row], now: i64) -> Option<(i64, i64)> {
    let times = rows.iter().flat_map(|row| {
        let spans = row.spans.iter().flat_map(move |s| [s.from, s.to.unwrap_or(now)]);
        spans.chain(row.check).chain(row.milestone)
    });
    times.fold(None, |p, at| Some(p.map_or((at, at), |(from, to): (i64, i64)| (from.min(at), to.max(at)))))
}

/// The place of `at` in the period, from 0 to 1.
pub fn place(at: i64, (from, to): (i64, i64)) -> f32 {
    ((at - from) as f64 / (to - from).max(1) as f64).clamp(0., 1.) as f32
}

/// The left side and the width of a bar, as parts of the period.
pub fn bar(from: i64, to: i64, period: (i64, i64)) -> (f32, f32) {
    let left = place(from, period);
    (left, place(to, period) - left)
}

/// The text of a bar. `phase`: the bar has the color of its phase.
pub fn span_text(span: &Span, phase: bool, now: i64) -> String {
    let end = span.to.map_or_else(|| "now".to_string(), time_label);
    let secs = (span.to.unwrap_or(now) - span.from).max(0);
    let length = Spent { secs: Some(secs), ..Default::default() }.time_text().unwrap_or_default();
    let phase = if phase { format!("{} · ", span.status.label()) } else { String::new() };
    format!("{phase}{} – {end} · {length}", time_label(span.from))
}

/// The row of the card, with its milestone, then one row for each phase that the card had. No rows: the card
/// did not start.
pub fn card_rows(reference: &str, status: Status, line: &CardTimeline) -> Vec<Row> {
    if line.spans.is_empty() {
        return Vec::new();
    }
    let row = |label: &str, icon: Status, spans: Vec<Span>| Row {
        label: label.to_string(),
        icon: Some(icon),
        spans,
        ..Default::default()
    };
    let mut card = row(reference, status, line.spans.clone());
    card.header = true;
    card.milestone = line.end.filter(|_| line.delivered);
    let phases = PHASES.into_iter().filter_map(|phase| {
        let spans: Vec<Span> = line.spans.iter().filter(|s| s.status == phase).copied().collect();
        (!spans.is_empty()).then(|| row(phase.label(), phase, spans))
    });
    std::iter::once(card).chain(phases).collect()
}

/// The row of a card between other cards.
fn card_row(t: &Task, lines: &HashMap<i64, CardTimeline>) -> Row {
    let line = lines.get(&t.id);
    let spans = line.map(|l| l.spans.clone()).unwrap_or_default();
    let delivered = line.is_some_and(|l| l.delivered);
    Row {
        label: format!("{} {}", t.reference, plain_title(&t.title)),
        icon: Some(t.status),
        note: (spans.is_empty() && !delivered).then(|| t.status.label().to_string()),
        check: line.filter(|l| l.delivered).and_then(|l| l.end),
        faint: t.status == Status::Archived && !delivered,
        target: Some(Target::Card(t.reference.clone())),
        spans,
        ..Default::default()
    }
}

/// The cards of each stage of a plan, with the milestone of the stage. The last stage is first.
pub fn plan_rows(p: &PlanProgress, lines: &HashMap<i64, CardTimeline>) -> Vec<Row> {
    let numbers = stages(&p.plan.agent_draft().items);
    let mut rows = Vec::new();
    for stage in (1..=numbers.iter().copied().max().unwrap_or(0)).rev() {
        // A deleted card has no row.
        let in_stage = numbers.iter().zip(&p.cards).filter(|(n, _)| **n == stage);
        let mut cards: Vec<&Task> = in_stage.filter_map(|(_, card)| card.as_ref()).collect();
        if cards.is_empty() {
            continue;
        }
        let known: Vec<_> = cards.iter().filter_map(|t| lines.get(&t.id)).collect();
        rows.push(Row {
            header: true,
            label: format!("Stage {stage}"),
            milestone: (known.len() == cards.len()).then(|| milestone(known)).flatten(),
            ..Default::default()
        });
        newest_first(&mut cards, lines, |t| t.id);
        rows.extend(cards.into_iter().map(|t| card_row(t, lines)));
    }
    rows
}

/// One row for each plan that started and matches `query`, with its cards when it is in `expanded`. An error is the
/// text to show in place of the chart.
pub fn roadmap_rows(
    plans: &[PlanProgress],
    lines: &HashMap<i64, CardTimeline>,
    query: &str,
    expanded: &HashSet<i64>,
) -> Result<Vec<Row>, &'static str> {
    let started = roadmap(plans, lines);
    if started.is_empty() {
        return Err("The chart shows when the first card of a plan starts.");
    }
    let mut rows = Vec::new();
    for (p, bar) in started.into_iter().filter(|(p, _)| p.matches(query)) {
        let open = expanded.contains(&p.plan.id);
        rows.push(plan_row(p, &bar, open));
        if open {
            // A deleted card has no row.
            let mut cards: Vec<_> = p.cards.iter().flatten().collect();
            newest_first(&mut cards, lines, |t| t.id);
            rows.extend(cards.into_iter().map(|t| {
                let row = card_row(t, lines);
                Row { faint: row.faint || p.plan.archived, ..row }
            }));
        }
    }
    if rows.is_empty() { Err(crate::plans::NO_MATCH) } else { Ok(rows) }
}

fn plan_row(p: &PlanProgress, bar: &PlanBar, open: bool) -> Row {
    Row {
        header: true,
        label: format!("#{} {}", p.plan.id, goal_line(&p.plan)),
        // The status gives no color and no text here: the row has its own color.
        spans: vec![Span { status: Status::Doing, from: bar.from, to: bar.to }],
        milestone: bar.milestone,
        faint: p.plan.archived,
        target: Some(Target::Plan(p.plan.id)),
        color: Some(palette::VIOLET),
        expanded: Some(open),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use kartaro_core::workflow::AgentChoice;
    use kartaro_core::{Actor, PlanItem, Service, TaskUpdate};

    use super::*;

    fn span(status: Status, from: i64, to: Option<i64>) -> Span {
        Span { status, from, to }
    }

    fn row(spans: &[(i64, Option<i64>)], check: Option<i64>, milestone: Option<i64>) -> Row {
        let spans = spans.iter().map(|&(from, to)| span(Status::Doing, from, to)).collect();
        Row { spans, check, milestone, ..Default::default() }
    }

    fn line(spans: Vec<Span>, end: Option<i64>, delivered: bool) -> CardTimeline {
        CardTimeline { task_id: 1, spans, end, delivered, finished: delivered }
    }

    #[test]
    fn the_period_has_all_the_times_of_the_rows() {
        assert_eq!(period(&[], 100), None);
        assert_eq!(period(&[row(&[], None, None)], 100), None);
        let done = row(&[(20, Some(30))], Some(30), Some(40));
        assert!(!done.open());
        assert_eq!(period(&[done, row(&[(10, Some(15))], None, None)], 100), Some((10, 40)));
        let working = row(&[(20, None)], None, None);
        assert!(working.open());
        assert_eq!(period(&[working], 100), Some((20, 100)));
    }

    #[test]
    fn a_scale_gives_a_fixed_width_to_the_period() {
        let day = (0, 86_400);
        assert_eq!(Scale::Fit.width(day), None);
        assert_eq!(Scale::Hour.width(day), Some(24. * 60.));
        assert_eq!(Scale::Day.width(day), Some(120.));
        assert_eq!(Scale::Week.width(day), Some(20.));
        assert_eq!(Scale::Hour.width((10, 10)), Some(0.));
    }

    #[test]
    fn a_bar_is_a_part_of_the_period() {
        assert_eq!(bar(100, 150, (100, 200)), (0., 0.5));
        assert_eq!(bar(175, 200, (100, 200)), (0.75, 0.25));
        assert_eq!(bar(100, 100, (100, 100)), (0., 0.));
        assert_eq!((place(0, (100, 200)), place(300, (100, 200))), (0., 1.));
    }

    #[test]
    fn the_text_of_a_bar_has_its_phase_and_its_length() {
        let text = span_text(&span(Status::Review, 0, Some(120)), true, 500);
        assert!(text.starts_with("Review · ") && text.ends_with(" · 2m"), "{text}");
        let text = span_text(&span(Status::Doing, 0, None), false, 180);
        assert!(!text.contains("Doing") && text.ends_with(" – now · 3m"), "{text}");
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

    #[test]
    fn the_charts_of_the_plans_have_the_last_stage_first_and_the_cards_of_an_open_plan() {
        let mut s = Service::open_in_memory().unwrap();
        let project = s.create_project("api", "API").unwrap().id;
        let plan = s.start_plan(&Actor::Human, "api", "Login\nmore", AgentChoice::of("claude")).unwrap().id;
        let item = |title: &str, waits_on: Vec<usize>| PlanItem { title: title.into(), waits_on, ..Default::default() };
        let items = [item("first", vec![]), item("second", vec![1])];
        s.propose_plan(&Actor::Agent("claude".into()), plan, None, &items).unwrap();
        s.approve_plan(&Actor::Human, plan, "", &items, Status::Todo, false).unwrap();
        let none = HashSet::new();
        let read = |s: &Service| (s.project_plans(project).unwrap(), s.plan_timelines(project).unwrap());

        let (plans, lines) = read(&s);
        assert!(roadmap_rows(&plans, &lines, "", &none).unwrap_err().contains("first card"));
        for status in [Status::Doing, Status::Done] {
            let up = TaskUpdate { status: Some(status), ..Default::default() };
            s.update_task(&Actor::Human, "api#1", up).unwrap();
        }

        let (plans, lines) = read(&s);
        let rows = plan_rows(&plans[0], &lines);
        let labels: Vec<_> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels, ["Stage 2", "api#2 second", "Stage 1", "api#1 first"]);
        assert_eq!((rows[1].note.as_deref(), rows[3].note.as_deref()), (Some("Todo"), None));
        assert!(rows[3].check.is_some() && rows[2].milestone.is_some() && rows[0].milestone.is_none());
        assert_eq!(rows[3].target, Some(Target::Card("api#1".into())));

        let closed = roadmap_rows(&plans, &lines, "", &none).unwrap();
        assert_eq!(closed.len(), 1);
        assert_eq!((closed[0].label.as_str(), closed[0].expanded), (format!("#{plan} Login").as_str(), Some(false)));
        assert_eq!(roadmap_rows(&plans, &lines, "", &HashSet::from([plan])).unwrap().len(), 3);
        assert_eq!(roadmap_rows(&plans, &lines, "nothing", &none), Err(crate::plans::NO_MATCH));
    }
}
