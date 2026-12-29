//! When each card of a plan was in each phase (P-129).
//! Doc: docs/business-rules/workflow/review.md

use std::cmp::Reverse;
use std::collections::HashMap;

use jiff::civil::{DateTime, Time};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};

use crate::model::Status;
use crate::plan::{PlanProgress, PlanState};

/// One phase of a card: `doing`, `awaiting_human` or `review`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub status: Status,
    pub from: i64,
    /// `None`: the phase is still open.
    pub to: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardTimeline {
    pub task_id: i64,
    /// In time order, from the first `doing`. The time in other statuses is a gap.
    pub spans: Vec<Span>,
    /// Where the bar ends: the last `done`, the archive or the end of the last phase. `None`: a phase is
    /// open, or there is no bar and no `done`.
    pub end: Option<i64>,
    /// `end` is a `done`.
    pub delivered: bool,
    /// The card is in `done` or `archived`.
    pub finished: bool,
}

/// One status change of a card. `None`: a value that this version does not know.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatusChange {
    pub from: Option<Status>,
    pub to: Option<Status>,
    pub at: i64,
}

/// The timeline of one card. `changes` are in the order of their IDs. `current` is the status of the card
/// now: with no changes, the card is in it since `created_at`.
pub fn card_timeline(task_id: i64, created_at: i64, current: Option<Status>, changes: &[StatusChange]) -> CardTimeline {
    // The first status of a card is not a change.
    let initial = changes.first().map_or(current, |c| c.from);
    let mut spans: Vec<Span> = Vec::new();
    let mut done = None;
    let mut archived = None;
    for (status, at) in std::iter::once((initial, created_at)).chain(changes.iter().map(|c| (c.to, c.at))) {
        if let Some(open) = spans.last_mut().filter(|s| s.to.is_none()) {
            open.to = Some(at);
        }
        archived = (status == Some(Status::Archived)).then_some(at);
        // An archive keeps a `done`. Each other status removes it.
        match status {
            Some(Status::Done) => done = Some(at),
            Some(Status::Archived) => {}
            _ => done = None,
        }
        if let Some(status @ (Status::Doing | Status::AwaitingHuman | Status::Review)) = status
            && (status == Status::Doing || !spans.is_empty())
        {
            spans.push(Span { status, from: at, to: None });
        }
    }
    let end = done.or_else(|| {
        let last = spans.last()?.to?;
        Some(archived.unwrap_or(last))
    });
    let finished = current.is_some_and(Status::finished);
    CardTimeline { task_id, spans, end, delivered: done.is_some(), finished }
}

/// The milestone of a group of cards, for example a plan or a stage: the last end of its cards. All cards
/// must be finished and one must be delivered.
pub fn milestone<'a>(cards: impl IntoIterator<Item = &'a CardTimeline>) -> Option<i64> {
    let (mut end, mut delivered) = (None, false);
    for card in cards {
        if !card.finished {
            return None;
        }
        delivered |= card.delivered;
        end = end.max(card.end);
    }
    end.filter(|_| delivered)
}

/// The bar of a plan on the chart of all the plans (G-186).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlanBar {
    /// The first start of its cards.
    pub from: i64,
    /// `None`: a phase of a card is open.
    pub to: Option<i64>,
    pub milestone: Option<i64>,
}

/// The bar of the plan with these cards. It ends at the milestone, else at the end of the last phase.
/// `None`: no card started.
pub fn plan_bar(cards: &[&CardTimeline]) -> Option<PlanBar> {
    let spans = || cards.iter().flat_map(|c| &c.spans);
    let from = spans().map(|s| s.from).min()?;
    let milestone = milestone(cards.iter().copied());
    let open = spans().any(|s| s.to.is_none());
    let to = if open { None } else { milestone.or_else(|| spans().filter_map(|s| s.to).max()) };
    Some(PlanBar { from, to, milestone })
}

/// The plans of the chart of all the plans: the approved plans with a card that started, also the
/// archived ones. The latest start is first. `lines` has the timelines by card ID.
pub fn roadmap<'a>(plans: &'a [PlanProgress], lines: &HashMap<i64, CardTimeline>) -> Vec<(&'a PlanProgress, PlanBar)> {
    let approved = plans.iter().filter(|p| p.plan.state == PlanState::Approved);
    let mut rows: Vec<_> = approved
        .filter_map(|p| {
            let cards: Vec<_> = p.cards.iter().flatten().filter_map(|t| lines.get(&t.id)).collect();
            Some((p, plan_bar(&cards)?))
        })
        .collect();
    rows.sort_by_key(|(p, bar)| Reverse((bar.from, p.plan.id)));
    rows
}

/// The order of the card rows of a chart (G-188): the latest first start is first. `cards` come in the
/// order of the draft. The cards with no start are before the other cards. Cards with no start, and cards
/// with the same start, have the reverse order of the draft. `id` gives the card ID in `lines`.
pub fn newest_first<T>(cards: &mut [T], lines: &HashMap<i64, CardTimeline>, id: impl Fn(&T) -> i64) {
    cards.reverse();
    // The sort is stable and `None` is before each `Some`.
    cards.sort_by_key(|card| lines.get(&id(card)).and_then(|line| line.spans.first()).map(|s| Reverse(s.from)));
}

/// One mark of a time axis.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tick {
    pub at: i64,
    pub label: String,
}

/// The steps of an axis that are shorter than one day, in minutes.
const MINUTE_STEPS: [i64; 11] = [1, 2, 5, 10, 15, 30, 60, 120, 180, 360, 720];
/// The other steps, in days.
const DAY_STEPS: [i64; 9] = [1, 2, 4, 7, 14, 28, 91, 182, 364];

/// The marks of the axis from `from` to `to`, at most `max` (2 or more), in the local time.
pub fn ticks(from: i64, to: i64, max: usize) -> Vec<Tick> {
    ticks_in(from, to, max, &TimeZone::system())
}

/// The local date and time of `at`, for example `Dec 26 14:05`.
pub fn time_label(at: i64) -> String {
    local(at, &TimeZone::system()).map(|t| t.strftime("%b %-d %H:%M").to_string()).unwrap_or_default()
}

fn local(at: i64, tz: &TimeZone) -> Option<DateTime> {
    Some(Timestamp::from_second(at).ok()?.to_zoned_datetime(tz.clone()).datetime())
}

/// The marks are on round local times: from midnight, and from Monday for the steps of weeks.
fn ticks_in(from: i64, to: i64, max: usize, tz: &TimeZone) -> Vec<Tick> {
    let room = (to - from).max(0);
    let count = max.max(2) as i64 - 1;
    let fits = |secs: i64| room <= secs * count;
    let minutes = MINUTE_STEPS.into_iter().find(|m| fits(m * 60));
    let days = DAY_STEPS.into_iter().find(|d| fits(d * 86_400));
    // A period of many years has steps of many years.
    let days = days.unwrap_or_else(|| 364 * (room / (364 * 86_400 * count) + 1));
    let Some(start) = local(from, tz) else { return Vec::new() };
    let mut date = start.date();
    if minutes.is_none() && days % 7 == 0 {
        date = date.saturating_sub(i64::from(date.weekday().to_monday_zero_offset()).days());
    }
    let mut next = date.to_datetime(Time::midnight());
    let mut ticks: Vec<Tick> = Vec::new();
    while let Ok(zoned) = next.to_zoned_datetime(tz.clone()) {
        let at = zoned.timestamp().as_second();
        if at > to {
            break;
        }
        // A change of the clock can give the same time two times.
        if at >= from && ticks.last().is_none_or(|last| at > last.at) {
            let format = match minutes {
                Some(_) if next.time() != Time::midnight() => "%H:%M",
                None if days >= 91 => "%b %Y",
                _ => "%b %-d",
            };
            ticks.push(Tick { at, label: next.strftime(format).to_string() });
        }
        let step = match minutes {
            Some(m) => m.minutes(),
            None => days.days(),
        };
        let Ok(later) = next.checked_add(step) else { break };
        next = later;
    }
    ticks
}

#[cfg(test)]
mod tests {
    use super::*;
    use Status::{Archived, AwaitingHuman, Backlog, Doing, Done, Review, Todo};

    /// A card that starts in the first status at time 0 and then has one change at each time.
    fn card(first: Status, moves: &[(Status, i64)]) -> CardTimeline {
        let mut from = first;
        let changes: Vec<_> = moves
            .iter()
            .map(|&(to, at)| StatusChange { from: Some(std::mem::replace(&mut from, to)), to: Some(to), at })
            .collect();
        card_timeline(1, 0, Some(from), &changes)
    }

    fn span(status: Status, from: i64, to: i64) -> Span {
        Span { status, from, to: Some(to) }
    }

    fn check(card: &CardTimeline, spans: &[Span], end: Option<i64>, delivered: bool) {
        assert_eq!((card.spans.as_slice(), card.end, card.delivered), (spans, end, delivered));
    }

    #[test]
    fn a_card_goes_from_doing_to_done() {
        let c = card(Todo, &[(Doing, 10), (Review, 20), (Done, 30)]);
        check(&c, &[span(Doing, 10, 20), span(Review, 20, 30)], Some(30), true);
        assert!(c.finished);
    }

    #[test]
    fn the_wait_for_the_human_and_a_return_to_doing_are_phases() {
        let c = card(Todo, &[(Doing, 1), (AwaitingHuman, 2), (Doing, 3), (Review, 4), (Doing, 5), (Done, 6)]);
        let spans =
            [span(Doing, 1, 2), span(AwaitingHuman, 2, 3), span(Doing, 3, 4), span(Review, 4, 5), span(Doing, 5, 6)];
        check(&c, &spans, Some(6), true);
    }

    #[test]
    fn the_time_in_todo_is_a_gap() {
        let c = card(Todo, &[(Doing, 1), (Todo, 2), (Doing, 5), (Backlog, 6)]);
        check(&c, &[span(Doing, 1, 2), span(Doing, 5, 6)], Some(6), false);
    }

    #[test]
    fn a_reopened_card_has_no_done_until_the_next_one() {
        let moves = [(Doing, 1), (Done, 2), (Doing, 5), (Done, 7)];
        let open = card(Todo, &moves[..3]);
        check(&open, &[span(Doing, 1, 2), Span { status: Doing, from: 5, to: None }], None, false);
        check(&card(Todo, &moves), &[span(Doing, 1, 2), span(Doing, 5, 7)], Some(7), true);
        check(&card(Todo, &[(Doing, 1), (Done, 2), (Todo, 3)]), &[span(Doing, 1, 2)], Some(2), false);
    }

    #[test]
    fn an_archive_after_done_changes_nothing() {
        let c = card(Todo, &[(Doing, 1), (Done, 2), (Archived, 9)]);
        check(&c, &[span(Doing, 1, 2)], Some(2), true);
        assert!(c.finished);
    }

    #[test]
    fn an_archive_with_no_done_ends_the_bar() {
        check(&card(Todo, &[(Doing, 1), (Archived, 4)]), &[span(Doing, 1, 4)], Some(4), false);
        check(&card(Todo, &[(Doing, 1), (Todo, 2), (Archived, 4)]), &[span(Doing, 1, 2)], Some(4), false);
        // Reopened after `done`: only the last cycle counts.
        let c = card(Todo, &[(Doing, 1), (Done, 2), (Doing, 3), (Archived, 4)]);
        check(&c, &[span(Doing, 1, 2), span(Doing, 3, 4)], Some(4), false);
    }

    #[test]
    fn a_card_that_did_not_start_has_no_bar() {
        check(&card(Todo, &[]), &[], None, false);
        check(&card(Backlog, &[(Todo, 1), (Review, 2), (Archived, 3)]), &[], None, false);
        check(&card(Todo, &[(Done, 3)]), &[], Some(3), true);
    }

    #[test]
    fn a_card_that_was_created_in_doing_starts_at_its_creation() {
        check(&card(Doing, &[]), &[Span { status: Doing, from: 0, to: None }], None, false);
        check(&card(Doing, &[(Done, 8)]), &[span(Doing, 0, 8)], Some(8), true);
    }

    #[test]
    fn an_unknown_status_is_a_gap() {
        let changes = [
            StatusChange { from: Some(Todo), to: Some(Doing), at: 1 },
            StatusChange { from: Some(Doing), to: None, at: 2 },
        ];
        check(&card_timeline(1, 0, None, &changes), &[span(Doing, 1, 2)], Some(2), false);
    }

    #[test]
    fn a_group_has_a_milestone_when_all_its_cards_are_finished() {
        let done = card(Todo, &[(Doing, 1), (Done, 2)]);
        let dropped = card(Todo, &[(Doing, 1), (Archived, 5)]);
        let not_started = card(Todo, &[(Archived, 9)]);
        let open = card(Todo, &[(Doing, 1)]);
        assert_eq!(milestone([&done, &dropped, &not_started]), Some(5));
        assert_eq!(milestone([&done, &open]), None);
        // Only archived cards: no card was delivered.
        assert_eq!(milestone([&dropped, &not_started]), None);
        // A deleted card is not in the group.
        assert_eq!(milestone([&done]), Some(2));
        assert_eq!(milestone([]), None);
    }

    #[test]
    fn the_bar_of_a_plan_goes_from_the_first_start_to_its_milestone_or_last_phase() {
        let bar = |from, to, milestone| Some(PlanBar { from, to, milestone });
        let done = card(Todo, &[(Doing, 3), (Done, 8)]);
        let dropped = card(Todo, &[(Doing, 1), (Todo, 2), (Archived, 20)]);
        let open = card(Todo, &[(Doing, 4)]);
        let waits = card(Todo, &[]);
        assert_eq!(plan_bar(&[&done, &dropped]), bar(1, Some(20), Some(20)));
        assert_eq!(plan_bar(&[&done, &open]), bar(3, None, None));
        assert_eq!(plan_bar(&[&done, &waits]), bar(3, Some(8), None));
        assert_eq!(plan_bar(&[&waits]), None);
        assert_eq!(plan_bar(&[]), None);
    }

    /// The IDs after the sort of the cards 1, 2, 3, ... that have these first starts.
    fn sorted(starts: &[Option<i64>]) -> Vec<i64> {
        let mut ids: Vec<i64> = (1..=starts.len() as i64).collect();
        let lines = ids
            .iter()
            .zip(starts)
            .map(|(&id, start)| {
                let changes = start.map(|at| StatusChange { from: Some(Todo), to: Some(Doing), at });
                (id, card_timeline(id, 0, Some(Todo), changes.as_slice()))
            })
            .collect();
        newest_first(&mut ids, &lines, |id| *id);
        ids
    }

    #[test]
    fn the_latest_start_is_first() {
        assert_eq!(sorted(&[Some(3), Some(9), Some(5)]), [2, 3, 1]);
    }

    #[test]
    fn a_tie_has_the_reverse_order_of_the_draft() {
        assert_eq!(sorted(&[Some(4), Some(7), Some(4)]), [2, 3, 1]);
    }

    #[test]
    fn a_card_with_no_start_is_before_the_started_cards() {
        assert_eq!(sorted(&[Some(3), None, Some(9), None]), [4, 2, 3, 1]);
        // A card with no timeline has no start.
        let mut ids = [1, 2];
        newest_first(&mut ids, &HashMap::new(), |id| *id);
        assert_eq!(ids, [2, 1]);
    }

    #[test]
    fn only_the_first_start_counts() {
        let lines =
            HashMap::from([(1, card(Todo, &[(Doing, 2), (Todo, 3), (Doing, 20)])), (2, card(Todo, &[(Doing, 5)]))]);
        let mut ids = [1, 2];
        newest_first(&mut ids, &lines, |id| *id);
        assert_eq!(ids, [2, 1]);
    }

    #[test]
    fn no_cards_stay_no_cards() {
        assert!(sorted(&[]).is_empty());
    }

    /// 2026-12-21 00:00 UTC, a Monday.
    const MONDAY: i64 = 1_797_811_200;

    fn labels(from: i64, to: i64) -> Vec<String> {
        ticks_in(from, to, 6, &TimeZone::UTC).into_iter().map(|t| t.label).collect()
    }

    #[test]
    fn the_step_of_the_axis_comes_from_the_period() {
        let at = |h: i64, m: i64| MONDAY + h * 3600 + m * 60;
        assert_eq!(labels(at(14, 1), at(14, 12)), ["14:05", "14:10"]);
        assert_eq!(labels(at(9, 30), at(14, 0)), ["10:00", "11:00", "12:00", "13:00", "14:00"]);
        assert_eq!(labels(at(18, 0), at(30, 0)), ["18:00", "21:00", "Dec 22", "03:00", "06:00"]);
        assert_eq!(labels(at(12, 0), at(24 * 4, 0)), ["Dec 22", "Dec 23", "Dec 24", "Dec 25"]);
        assert_eq!(labels(at(72, 0), at(24 * 30, 0)), ["Dec 28", "Jan 4", "Jan 11", "Jan 18"]);
        assert_eq!(labels(MONDAY, MONDAY + 300 * 86_400), ["Dec 2026", "Mar 2027", "Jun 2027", "Sep 2027"]);
        assert!(labels(MONDAY, MONDAY + 20 * 365 * 86_400).len() <= 6);
        assert_eq!(labels(at(0, 0), at(0, 0)), ["Dec 21"]);
        assert!(labels(i64::MAX, i64::MAX).is_empty());
    }

    #[test]
    fn the_axis_uses_the_local_time() {
        let tz = TimeZone::fixed(jiff::tz::offset(-3));
        let marks = ticks_in(MONDAY, MONDAY + 6 * 3600, 4, &tz);
        assert_eq!(marks.iter().map(|t| t.label.as_str()).collect::<Vec<_>>(), ["22:00", "Dec 21", "02:00"]);
        assert_eq!(marks[1].at, MONDAY + 3 * 3600);
        assert_eq!(time_label(i64::MAX), "");
        assert!(!time_label(MONDAY).is_empty() && ticks(MONDAY, MONDAY + 3600, 6).len() > 1);
    }
}
