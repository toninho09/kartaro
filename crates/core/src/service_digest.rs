//! What happened while the human was away (P-68).
//! Doc: docs/business-rules/projects/services.md

use super::service_queue::MERGE_FAILED;
use super::*;
use crate::usage::Spent;
use crate::{RunState, ScheduleState};

/// One line of the digest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DigestItem {
    /// The card. `None`: an agent of a schedule with no card.
    pub reference: Option<String>,
    pub title: String,
    /// Why it failed, or why the merge queue did not merge it. Can be empty.
    pub detail: String,
}

/// The work of the agents and of the merge queue in a time range.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Digest {
    pub finished: Vec<DigestItem>,
    pub failed: Vec<DigestItem>,
    /// The cards that went to `review` and are still there.
    pub review: Vec<DigestItem>,
    /// The conversations that started in the range.
    pub spent: Spent,
}

impl Digest {
    pub fn is_empty(&self) -> bool {
        self.finished.is_empty() && self.failed.is_empty() && self.review.is_empty() && self.spent.sessions == 0
    }

    /// For example `3 finished · 1 failed · 2 to review · $4.10`.
    pub fn text(&self) -> String {
        let counts = [(&self.finished, "finished"), (&self.failed, "failed"), (&self.review, "to review")];
        let counts = counts.into_iter().filter(|(list, _)| !list.is_empty());
        let mut parts: Vec<String> = counts.map(|(list, name)| format!("{} {name}", list.len())).collect();
        parts.extend(self.spent.cost_text());
        if parts.is_empty() {
            parts.extend(self.spent.time_text().or(Some("agents worked".into())));
        }
        parts.join(" · ")
    }
}

impl Service {
    /// What the agents and the merge queue did from `since` to `until`, in the projects that are not archived.
    /// The moves of the human are not in it. A failure that is solved already is not in it.
    pub fn digest(&self, since: i64, until: i64) -> Result<Digest, Error> {
        let range = params![since, until];
        // `c` is the last status change of the card.
        let cards = |filter: &str| -> Result<Vec<DigestItem>, Error> {
            let mut stmt = self.conn.prepare_cached(&format!(
                "SELECT p.key || '#' || t.number, t.title, \
                 COALESCE((SELECT q.reason FROM merge_queue q WHERE q.task_id = t.id AND q.entry = c.id), '') \
                 FROM tasks t JOIN projects p ON p.id = t.project_id JOIN task_changes c ON c.id = \
                 (SELECT MAX(id) FROM task_changes WHERE task_id = t.id AND field = 'status') \
                 WHERE p.archived = 0 AND c.created_at >= ?1 AND c.created_at < ?2 AND {filter} ORDER BY c.id"
            ))?;
            let row = |r: &Row| Ok(DigestItem { reference: r.get(0)?, title: r.get(1)?, detail: r.get(2)? });
            Ok(stmt.query_map(range, row)?.collect::<Result<_, _>>()?)
        };
        let finished = cards(
            "t.status = 'done' AND (c.actor_kind = 'agent' OR EXISTS (SELECT 1 FROM merges m \
             WHERE m.task_id = t.id AND m.queued = 1 AND m.created_at = c.created_at))",
        )?;
        let review = cards("t.status = 'review' AND c.actor_kind = 'agent'")?;

        let visible: HashSet<String> =
            self.list_projects()?.into_iter().filter(|p| !p.archived).map(|p| p.key).collect();
        let inside = |at: Option<i64>| at.is_some_and(|at| (since..until).contains(&at));
        let mut failed = Vec::new();
        for run in self.board_runs()? {
            if run.state == RunState::Failed && inside(run.ended_at) && visible.contains(&run.project) {
                let title = self.task(&run.reference)?.title;
                failed.push(DigestItem { reference: Some(run.reference), title, detail: run.reason });
            }
        }
        for run in self.open_schedule_runs()? {
            if run.state == ScheduleState::Failed && inside(run.ended_at) {
                failed.push(DigestItem { reference: run.reference, title: run.name, detail: run.reason });
            }
        }
        // The cards that the merge queue sent back and that wait in `todo`.
        let mut stmt = self.conn.prepare_cached(
            "SELECT p.key || '#' || t.number, t.title, c.new_value FROM task_changes c JOIN tasks t ON t.id = c.task_id \
             JOIN projects p ON p.id = t.project_id WHERE p.archived = 0 AND t.status = 'todo' \
             AND c.created_at >= ?1 AND c.created_at < ?2 AND c.id = (SELECT MAX(id) FROM task_changes \
             WHERE task_id = t.id AND field = 'merge') AND c.new_value LIKE ?3 || '%' ORDER BY c.id",
        )?;
        let rows = stmt.query_map(params![since, until, MERGE_FAILED], |r| {
            Ok(DigestItem { reference: r.get(0)?, title: r.get(1)?, detail: r.get(2)? })
        })?;
        for item in rows {
            let item = item?;
            if !failed.iter().any(|f| f.reference == item.reference) {
                failed.push(item);
            }
        }
        Ok(Digest { finished, failed, review, spent: self.spent_between(since, until)? })
    }
}
