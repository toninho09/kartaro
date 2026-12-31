//! What an agent reads of a card with a long thread.
//! Doc: docs/mcp/flows.md

use super::*;
use std::collections::HashMap;

/// The characters of an old comment that an agent sees.
const PREVIEW_CHARS: usize = 120;

/// The part of a card that an agent asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum CardRead {
    /// The card. The comments before the last two code rounds are short. `reviewed` is the code round that the
    /// reviewer read last: the comments from that round stay complete too.
    Recent { reviewed: Option<i64> },
    /// Only what is new after this comment ID.
    Since(i64),
    /// Only the comments with these IDs, complete.
    Comments(Vec<i64>),
}

/// How a comment appears.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shown {
    Full,
    Short,
    Hidden,
}

/// A card as an agent reads it.
pub struct CardView {
    /// The card without the parts that the agent does not read. It keeps all the comments, because an answer
    /// needs its question: read them with `comments`.
    pub detail: TaskDetail,
    /// The log lines that are not in `detail`.
    pub old_logs: i64,
    /// How to read the parts that are not here. `None` when the card is complete.
    pub message: Option<String>,
    shown: HashMap<i64, Shown>,
}

impl CardView {
    pub fn new(mut d: TaskDetail, read: &CardRead) -> Result<Self, Error> {
        let id = d.task.reference.clone();
        // The parts from this time on are new. `None`: all the parts are new.
        let from = match read {
            CardRead::Recent { reviewed } => recent_from(&d.rounds, *reviewed),
            CardRead::Since(last) => d.comment_list.iter().rev().find(|c| c.id <= *last).map(|c| c.created_at),
            CardRead::Comments(ids) => {
                if let Some(wrong) = ids.iter().find(|id| !d.comment_list.iter().any(|c| c.id == **id)) {
                    return Err(Error::Invalid(format!("{id} has no comment #{wrong}")));
                }
                None
            }
        };
        let is_new = |time: i64| from.is_none_or(|from| time >= from);
        let show = |c: &Comment| match read {
            CardRead::Recent { .. } => {
                let old = !is_new(c.edited_at.unwrap_or(c.created_at));
                if old && can_be_short(c) { Shown::Short } else { Shown::Full }
            }
            CardRead::Since(last) => {
                let new = c.id > *last || c.edited_at.is_some_and(is_new) || c.open_note();
                if new { Shown::Full } else { Shown::Hidden }
            }
            CardRead::Comments(ids) => {
                if ids.contains(&c.id) {
                    Shown::Full
                } else {
                    Shown::Hidden
                }
            }
        };
        let shown: HashMap<i64, Shown> = d.comment_list.iter().map(|c| (c.id, show(c))).collect();
        let logs = d.logs.len();
        d.logs.retain(|l| is_new(l.created_at));
        let mut old_logs = (logs - d.logs.len()) as i64;
        let message = match read {
            CardRead::Recent { .. } => d.comment_list.iter().find(|c| shown[&c.id] == Shown::Short).map(|c| {
                format!(
                    "The old comments with (cut) show only their start. To read them, call get_task {{\"id\": \"{id}\", \"comments\": [{}]}} with their IDs.",
                    c.id
                )
            }),
            CardRead::Since(last) => {
                d.plan = None;
                Some(format!(
                    "This is what is new after comment #{last}, and the open line notes. To read the full card, call get_task without `since`."
                ))
            }
            CardRead::Comments(_) => {
                old_logs = 0;
                d.task.description.clear();
                d.task.steps.clear();
                (d.logs, d.changes, d.blocks, d.subtasks) = Default::default();
                (d.attachments, d.rounds, d.runs) = Default::default();
                (d.plan, d.issue, d.request) = (None, None, None);
                None
            }
        };
        Ok(Self { detail: d, old_logs, message, shown })
    }

    /// The comments that the agent reads, oldest first. `true`: show only the preview of the comment.
    pub fn comments(&self) -> impl Iterator<Item = (&Comment, bool)> {
        self.detail.comment_list.iter().filter_map(|c| match self.shown[&c.id] {
            Shown::Full => Some((c, false)),
            Shown::Short => Some((c, true)),
            Shown::Hidden => None,
        })
    }
}

/// The start of the round before the last one: the reviewer checks its points of that round, and the author
/// solves the points of the last one. `None` with fewer than two rounds.
fn recent_from(rounds: &[CodeRound], reviewed: Option<i64>) -> Option<i64> {
    let before_last = rounds.len().checked_sub(2).map(|i| &rounds[i])?;
    let round = reviewed.map_or(before_last.round, |r| r.min(before_last.round));
    rounds.iter().find(|r| r.round >= round).map(|r| r.created_at)
}

/// `true` for a resolved line note and for a note of an agent on the card, when the preview is shorter.
/// The words of the human, the questions and the answers stay complete.
fn can_be_short(c: &Comment) -> bool {
    let spent = if c.note.is_some() { c.resolved.is_some() } else { c.author_kind != HUMAN };
    let code = c.note.as_ref().is_some_and(|at| !at.code.is_empty());
    c.kind == CommentKind::Note && spent && (code || preview(&c.body) != c.body.trim())
}

/// The start of a comment in one line.
pub fn preview(body: &str) -> String {
    short_line(body, PREVIEW_CHARS)
}

/// The text in one line of at most `max` characters.
pub(crate) fn short_line(text: &str, max: usize) -> String {
    clip(&text.split_whitespace().collect::<Vec<_>>().join(" "), max)
}

/// Keeps the first `max` characters. A longer text ends with `…`.
pub(crate) fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.into();
    }
    text.chars().take(max.saturating_sub(1)).chain(['…']).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Service;

    const LONG: &str = "Summary of the work\n\nwith a second paragraph.";

    fn comment(id: i64, author_kind: &str, created_at: i64) -> Comment {
        Comment {
            id,
            author: "pi".into(),
            author_kind: author_kind.into(),
            kind: CommentKind::Note,
            body: LONG.into(),
            questions: Vec::new(),
            answers: Vec::new(),
            created_at,
            edited_at: None,
            note: None,
            resolved: None,
            severity: None,
        }
    }

    fn line_note(id: i64, author_kind: &str, created_at: i64, resolved: bool) -> Comment {
        let at = LineRef {
            round_id: 1,
            round: 1,
            path: "a.rs".into(),
            start: 1,
            start_side: Side::New,
            line: 1,
            side: Side::New,
            code: "fn a() {}".into(),
        };
        let resolved = resolved.then(|| ("pi".to_string(), created_at + 1));
        Comment { note: Some(at), resolved, body: "Fix".into(), ..comment(id, author_kind, created_at) }
    }

    fn log(created_at: i64) -> WorkLogEntry {
        WorkLogEntry { id: created_at, author_kind: "agent".into(), author: "pi".into(), body: "x".into(), created_at }
    }

    /// A card whose code round `n` is at the time `n * 100`.
    fn card(rounds: i64, comments: Vec<Comment>) -> TaskDetail {
        let mut s = Service::open_in_memory().unwrap();
        s.create_project("api", "API").unwrap();
        let new = NewTask { title: "a".into(), description: "What to do".into(), ..Default::default() };
        s.create_task(&Actor::Human, "api", new).unwrap();
        let mut d = s.task_detail("api#1").unwrap();
        d.rounds = (1..=rounds)
            .map(|round| CodeRound {
                id: round,
                round,
                author: "pi".into(),
                author_kind: "agent".into(),
                branch: None,
                base: None,
                commits: Vec::new(),
                files: Vec::new(),
                added: 0,
                removed: 0,
                combined: false,
                since: false,
                created_at: round * 100,
                check_secs: None,
                check: None,
            })
            .collect();
        d.comment_list = comments;
        d.logs = vec![log(50), log(150), log(350)];
        d
    }

    /// The IDs of the visible comments, and the IDs of the short ones.
    fn ids(view: &CardView) -> (Vec<i64>, Vec<i64>) {
        let all = view.comments().map(|(c, _)| c.id).collect();
        (all, view.comments().filter(|(_, cut)| *cut).map(|(c, _)| c.id).collect())
    }

    #[test]
    fn the_comments_before_the_last_two_rounds_are_short() {
        // One comment of the agent after each round.
        let comments = || (1..=4).map(|n| comment(n, "agent", n * 100)).collect::<Vec<_>>();
        for (rounds, reviewed, short, old_logs) in [
            (0, None, vec![], 0),
            (1, None, vec![], 0),
            (2, None, vec![], 1),
            (4, None, vec![1, 2], 2),
            // The reviewer read round 2 last: its points of that round stay complete.
            (4, Some(2), vec![1], 2),
            (4, Some(4), vec![1, 2], 2),
        ] {
            let view = CardView::new(card(rounds, comments()), &CardRead::Recent { reviewed }).unwrap();
            assert_eq!(ids(&view), (vec![1, 2, 3, 4], short.clone()), "{rounds} {reviewed:?}");
            assert_eq!(view.old_logs, old_logs, "{rounds} {reviewed:?}");
            assert_eq!(view.message.is_some(), !short.is_empty());
        }
    }

    #[test]
    fn only_spent_comments_of_an_old_round_are_short() {
        let question = Comment { kind: CommentKind::Question, ..comment(5, "agent", 10) };
        let one_line = Comment { body: "ok".into(), ..comment(6, "agent", 10) };
        let edited = Comment { edited_at: Some(350), ..comment(7, "agent", 10) };
        let comments = vec![
            comment(1, HUMAN, 10),
            line_note(2, "agent", 10, false),
            line_note(3, "agent", 10, true),
            line_note(4, HUMAN, 10, true),
            question,
            one_line,
            edited,
            comment(8, "agent", 10),
        ];
        let view = CardView::new(card(4, comments), &CardRead::Recent { reviewed: None }).unwrap();
        assert_eq!(ids(&view), ((1..=8).collect(), vec![3, 4, 8]));
        assert!(view.message.unwrap().contains(r#"{"id": "api#1", "comments": [3]}"#));
        assert_eq!(preview(LONG), "Summary of the work with a second paragraph.");
        assert_eq!(preview(&"é".repeat(200)).chars().count(), PREVIEW_CHARS);
    }

    #[test]
    fn since_gives_the_new_comments_and_the_open_notes() {
        let edited = Comment { edited_at: Some(200), ..comment(3, HUMAN, 10) };
        let comments = vec![
            comment(1, "agent", 10),
            line_note(2, "agent", 10, false),
            edited,
            comment(4, HUMAN, 120),
            // The comment 5 does not exist now.
            comment(6, "agent", 130),
        ];
        let view = CardView::new(card(1, comments), &CardRead::Since(5)).unwrap();
        assert_eq!(ids(&view), (vec![2, 3, 6], vec![]));
        assert_eq!((view.detail.logs.len(), view.old_logs), (2, 1));
        // Kartaro does not record a change of the description, so the agent always gets it.
        assert_eq!(view.detail.task.description, "What to do");
        assert!(view.message.unwrap().contains("after comment #5"));

        // With no comment before, all the comments are new.
        let view = CardView::new(card(1, vec![comment(1, "agent", 10)]), &CardRead::Since(0)).unwrap();
        assert_eq!((ids(&view), view.old_logs), ((vec![1], vec![]), 0));
    }

    #[test]
    fn the_comments_by_id_are_complete() {
        let comments = || vec![comment(1, "agent", 10), line_note(2, "agent", 10, true), comment(3, "agent", 10)];
        let view = CardView::new(card(4, comments()), &CardRead::Comments(vec![1, 2])).unwrap();
        assert_eq!(ids(&view), (vec![1, 2], vec![]));
        let d = &view.detail;
        assert!(d.logs.is_empty() && d.rounds.is_empty() && d.task.description.is_empty() && view.old_logs == 0);
        let wrong = CardView::new(card(4, comments()), &CardRead::Comments(vec![1, 9])).err().unwrap();
        assert!(wrong.to_string().contains("api#1 has no comment #9"), "{wrong}");
    }
}
