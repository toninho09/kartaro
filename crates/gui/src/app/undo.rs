//! Undo for the changes of the human (G-24).
//! Doc: docs/gui/input.md

use gpui::{Context, Window};
use kartaro_core::{Actor, Task, TaskUpdate};

use super::KartaroApp;

/// One human change of a task that Undo can revert: a move or a field edit.
#[derive(Clone)]
pub(super) struct UndoEntry {
    pub(super) reference: String,
    /// Undoes the change: status and position for a move; the changed fields for an edit.
    pub(super) revert: TaskUpdate,
    /// The values the change set. Undo runs only when the task still has these values.
    pub(super) after: TaskUpdate,
    /// `"moved"` for a move; `"changed"` for a field edit. It shows in the conflict toast.
    pub(super) verb: &'static str,
    /// The status label to show in the toast of a move.
    pub(super) status: Option<&'static str>,
    /// The entries of one batch operation (move, tag, priority of many cards) have the same number.
    /// Undo reverts them together.
    pub(super) batch: Option<u64>,
}

impl KartaroApp {
    /// Shows the error of a failed write. A successful write adds an entry to the Undo stack
    /// for the fields that changed (`up`).
    pub(super) fn record_human(
        &mut self,
        before: Option<Task>,
        result: Result<Task, kartaro_core::Error>,
        up: TaskUpdate,
        cx: &mut Context<Self>,
    ) -> bool {
        match result {
            Ok(after) => {
                if let Some(before) = before
                    && let Some(mut undo) = edit_undo(&before, &after, &up)
                {
                    undo.batch = self.batch;
                    self.undo_stack.push_back(undo);
                }
                true
            }
            Err(e) => {
                self.error(e.to_string(), cx);
                false
            }
        }
    }

    /// The column and row of the task `reference` on the board, when it is visible.
    pub(super) fn find_card(&self, reference: &str) -> Option<(usize, usize)> {
        self.columns
            .iter()
            .enumerate()
            .find_map(|(c, col)| col.iter().position(|t| t.reference == reference).map(|r| (c, r)))
    }

    /// Reverts the last human change when the task did not change since. The changes of one batch
    /// operation revert together; an entry of a task that changed since does not run.
    // decisions (G-d20261219)
    pub(super) fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(last) = self.undo_stack.pop_back() else {
            return self.error("Nothing to undo", cx);
        };
        let mut entries = vec![last];
        let (first_ref, verb) = (entries[0].reference.clone(), entries[0].verb);
        if let Some(id) = entries[0].batch {
            while let Some(entry) = self.undo_stack.pop_back_if(|e| e.batch == Some(id)) {
                entries.push(entry);
            }
        }
        let total = entries.len();
        entries.retain(|e| matches!(self.svc.task(&e.reference), Ok(t) if matches_update(&t, &e.after)));
        let Some(entry) = entries.first().cloned() else {
            return match self.svc.task(&first_ref) {
                Err(_) => self.error(format!("{first_ref} does not exist; nothing to undo"), cx),
                Ok(_) => self.error(format!("{first_ref} {verb} since; nothing to undo"), cx),
            };
        };
        // An error of one card does not stop the other cards of the batch.
        let result = self.try_write(cx, |svc| {
            let revert = |e: &UndoEntry| svc.update_task(&Actor::Human, &e.reference, e.revert.clone()).err();
            Ok(entries.iter().filter_map(revert).collect::<Vec<_>>())
        });
        match result.as_deref() {
            Ok([]) => {}
            Ok([e]) if entries.len() == 1 => return self.error(e.to_string(), cx),
            Ok([e, ..]) => {
                let failed = result.as_ref().map_or(0, Vec::len);
                return self.error(format!("Undo failed for {failed} of {} cards: {e}", entries.len()), cx);
            }
            Err(e) => return self.error(e.to_string(), cx),
        }
        // One card keeps the old messages. Many cards show a count; a card that changed since does not run.
        let skipped = total - entries.len();
        let skipped = match skipped {
            0 => String::new(),
            1 => " (1 card changed since)".to_string(),
            n => format!(" ({n} cards changed since)"),
        };
        if entries.len() == 1 {
            match entry.status {
                Some(label) => self.notice(format!("Moved back {} to {label}", entry.reference), cx),
                None => self.notice(format!("Restored {}", entry.reference), cx),
            }
        } else {
            match entry.status {
                Some(label) => self.notice(format!("Moved back {} cards to {label}{skipped}", entries.len()), cx),
                None => self.notice(format!("Restored {} cards{skipped}", entries.len()), cx),
            }
        }
        if let Some((col, row)) = self.find_card(&entry.reference) {
            self.select(col, row, window, cx);
        }
    }
}

/// `true` when the task has every field value that `up` gives.
pub(super) fn matches_update(task: &Task, up: &TaskUpdate) -> bool {
    up.status.is_none_or(|v| task.status == v)
        && up.position.is_none_or(|v| task.position == v)
        && up.title.as_ref().is_none_or(|v| &task.title == v)
        && up.description.as_ref().is_none_or(|v| &task.description == v)
        && up.tags.as_ref().is_none_or(|v| &task.tags == v)
        && up.priority.is_none_or(|v| task.priority == v)
        && up.waits_on.as_ref().is_none_or(|v| &task.waits_on == v)
        && up.human.is_none_or(|v| task.human == v)
        && up.agent.as_ref().is_none_or(|v| &task.agent == v)
        && up.reviewers.as_ref().is_none_or(|v| &task.reviewers == v)
}

/// The Undo entry for a field change from `before` to `after`. `None` when no field changes.
pub(super) fn edit_undo(before: &Task, after: &Task, up: &TaskUpdate) -> Option<UndoEntry> {
    let mut revert = TaskUpdate::default();
    let mut after_update = TaskUpdate::default();
    if up.title.is_some() && after.title != before.title {
        revert.title = Some(before.title.clone());
        after_update.title = Some(after.title.clone());
    }
    if up.description.is_some() && after.description != before.description {
        revert.description = Some(before.description.clone());
        after_update.description = Some(after.description.clone());
    }
    if up.tags.is_some() && after.tags != before.tags {
        revert.tags = Some(before.tags.clone());
        after_update.tags = Some(after.tags.clone());
    }
    if up.priority.is_some() && after.priority != before.priority {
        revert.priority = Some(before.priority);
        after_update.priority = Some(after.priority);
    }
    if up.waits_on.is_some() && after.waits_on != before.waits_on {
        revert.waits_on = Some(before.waits_on.clone());
        after_update.waits_on = Some(after.waits_on.clone());
    }
    if up.human.is_some() && after.human != before.human {
        revert.human = Some(before.human);
        after_update.human = Some(after.human);
    }
    if up.agent.is_some() && after.agent != before.agent {
        revert.agent = Some(before.agent.clone());
        after_update.agent = Some(after.agent.clone());
    }
    if up.reviewers.is_some() && after.reviewers != before.reviewers {
        revert.reviewers = Some(before.reviewers.clone());
        after_update.reviewers = Some(after.reviewers.clone());
    }
    if after_update.is_empty() {
        return None;
    }
    Some(UndoEntry {
        reference: before.reference.clone(),
        revert,
        after: after_update,
        verb: "changed",
        status: None,
        batch: None,
    })
}

#[cfg(test)]
pub(super) mod tests {
    use kartaro_core::Status;

    use super::*;

    pub(crate) fn task() -> Task {
        Task {
            id: 1,
            reference: "api#1".into(),
            project: "api".into(),
            project_id: 1,
            number: 1,
            title: "Old".into(),
            description: "Old description".into(),
            status: Status::Todo,
            position: 1.,
            priority: Some(2),
            human: false,
            owner: None,
            created_by: "human".into(),
            tags: vec!["a".into()],
            waits_on: Vec::new(),
            waits_on_plans: Vec::new(),
            plan: None,
            plan_review: false,
            parent: None,
            children: (0, 0),
            last_log: None,
            plan_change_hold: None,
            waiting: false,
            comments: 0,
            created_at: 0,
            updated_at: 0,
            status_at: 0,
            steps: Vec::new(),
            lease_at: None,
            code_stat: None,
            checked: false,
            check: None,
            agent: None,
            reviewers: None,
        }
    }

    #[test]
    fn edit_undo_reverts_only_changed_fields() {
        let before = task();
        let up = TaskUpdate {
            title: Some("New".into()),
            tags: Some(vec!["b".into()]),
            priority: Some(Some(2)),
            ..Default::default()
        };
        let mut after = before.clone();
        after.title = "New".into();
        after.tags = vec!["b".into()];
        let undo = edit_undo(&before, &after, &up).unwrap();
        assert_eq!(undo.revert.title.as_deref(), Some("Old"));
        assert_eq!(undo.revert.tags, Some(vec!["a".into()]));
        assert_eq!(undo.revert.priority, None);
        assert_eq!(undo.revert.description, None);
        assert_eq!(undo.after.title.as_deref(), Some("New"));
        assert_eq!(undo.after.tags, Some(vec!["b".into()]));
        assert!(matches_update(&before, &undo.revert));
        let mut changed = before.clone();
        changed.title = "Other".into();
        assert!(!matches_update(&changed, &undo.after));
        assert!(edit_undo(&before, &before, &TaskUpdate { title: Some("Old".into()), ..Default::default() }).is_none());
    }

    #[test]
    fn edit_undo_uses_normalized_after_values() {
        let mut before = task();
        before.tags = vec!["api".into()];
        let mut after = before.clone();
        after.tags = vec!["api".into(), "ui".into()];
        let up = TaskUpdate { tags: Some(vec!["UI".into(), "api".into()]), ..Default::default() };
        let undo = edit_undo(&before, &after, &up).unwrap();
        assert_eq!(undo.revert.tags, Some(vec!["api".into()]));
        assert_eq!(undo.after.tags, Some(vec!["api".into(), "ui".into()]));
        assert!(matches_update(&before, &undo.revert));
        assert!(matches_update(&after, &undo.after));
    }

    #[test]
    fn undo_move_conflict_checks_status_and_position() {
        let before = task();
        let after = TaskUpdate { status: Some(Status::Doing), position: Some(2.), ..Default::default() };
        let revert = TaskUpdate { status: Some(Status::Todo), position: Some(1.), ..Default::default() };
        assert!(matches_update(&before, &revert));
        assert!(!matches_update(&before, &after));
        let mut moved = before;
        moved.status = Status::Doing;
        moved.position = 2.;
        assert!(matches_update(&moved, &after));
    }
}
