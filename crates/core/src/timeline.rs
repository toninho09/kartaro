//! When each card of a plan was in each phase (P-129).

use crate::model::Status;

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
}
