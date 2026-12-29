//! The read of the timelines of the cards of the plans (P-129) and of one card (P-141).
//! Doc: docs/business-rules/workflow/review.md

use super::*;
use crate::timeline::{CardTimeline, StatusChange, card_timeline};

impl Service {
    /// The timelines of the cards of the plans of a project, by task ID. It reads `task_changes`, which
    /// is never pruned.
    pub fn plan_timelines(&self, project_id: i64) -> Result<HashMap<i64, CardTimeline>, Error> {
        self.timelines("t.project_id = ?1 AND t.plan_id IS NOT NULL", project_id)
    }

    /// The timeline of one card, also of a card with no plan (P-141).
    pub fn card_timeline(&self, task_id: i64) -> Result<CardTimeline, Error> {
        let missing = || Error::NotFound(format!("no task with id {task_id}"));
        // This read refuses a card of a project that the connection cannot read.
        self.task_by_id(task_id)?.ok_or_else(missing)?;
        self.timelines("t.id = ?1", task_id)?.remove(&task_id).ok_or_else(missing)
    }

    /// The timelines of the tasks `t` of `condition`, which has the parameter `id`.
    fn timelines(&self, condition: &str, id: i64) -> Result<HashMap<i64, CardTimeline>, Error> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT t.id, t.created_at, t.status, c.old_value, c.new_value, c.created_at FROM tasks t \
             LEFT JOIN task_changes c ON c.task_id = t.id AND c.field = 'status' \
             WHERE {condition} ORDER BY t.id, c.id"
        ))?;
        let status = |value: String| Status::parse(&value).ok();
        let mut rows = stmt.query([id])?;
        let mut cards: Vec<(i64, i64, Option<Status>, Vec<StatusChange>)> = Vec::new();
        while let Some(r) = rows.next()? {
            let id = r.get(0)?;
            if cards.last().is_none_or(|card| card.0 != id) {
                cards.push((id, r.get(1)?, status(r.get(2)?), Vec::new()));
            }
            // A card with no change has one row with no values.
            if let (Some(card), Some(at)) = (cards.last_mut(), r.get(5)?) {
                card.3.push(StatusChange { from: status(r.get(3)?), to: status(r.get(4)?), at });
            }
        }
        Ok(cards
            .into_iter()
            .map(|(id, created_at, now, changes)| (id, card_timeline(id, created_at, now, &changes)))
            .collect())
    }
}
