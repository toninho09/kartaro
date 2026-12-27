//! Undo for the changes of the human (G-24).

use std::collections::VecDeque;

use kartaro_core::{Actor, Service, Task, TaskUpdate};

/// One human change of a task that Undo can revert: a move or a field edit.
#[derive(Clone)]
struct Entry {
    reference: String,
    /// Undoes the change: status and position for a move; the changed fields for an edit.
    revert: TaskUpdate,
    /// The values the change set. Undo runs only when the task still has these values.
    after: TaskUpdate,
    /// `"moved"` for a move; `"changed"` for a field edit. It shows in the text of a conflict.
    verb: &'static str,
    /// The status label to show in the text of a move.
    status: Option<&'static str>,
    /// The entries of one batch operation (move, tag, priority of many cards) have the same number.
    /// Undo reverts them together.
    batch: Option<u64>,
}

/// The changes of the human in one interface, oldest first.
#[derive(Default)]
pub struct UndoStack(VecDeque<Entry>);

/// The result of an Undo.
#[derive(Debug, PartialEq, Eq)]
pub struct Undone {
    /// The first card that came back.
    pub reference: String,
    /// The text for the human.
    pub text: String,
}

impl UndoStack {
    /// Adds a field change (`up`) from `before` to `after`. A change of no field adds nothing.
    pub fn edited(&mut self, before: &Task, after: &Task, up: &TaskUpdate, batch: Option<u64>) {
        self.0.extend(edit_undo(before, after, up).map(|entry| Entry { batch, ..entry }));
    }

    /// Adds a move from `before` to `after`. The same status and position add nothing.
    pub fn moved(&mut self, before: &Task, after: &Task, batch: Option<u64>) {
        if before.status == after.status && before.position == after.position {
            return;
        }
        let place = |t: &Task| TaskUpdate { status: Some(t.status), position: Some(t.position), ..Default::default() };
        self.0.push_back(Entry {
            reference: before.reference.clone(),
            revert: place(before),
            after: place(after),
            verb: "moved",
            status: Some(before.status.label()),
            batch,
        });
    }

    /// Reverts the last human change when the task did not change since. The changes of one batch
    /// operation revert together; an entry of a task that changed since does not run.
    pub fn undo(&mut self, svc: &mut Service) -> Result<Undone, String> {
        let last = self.0.pop_back().ok_or("Nothing to undo")?;
        let (first_ref, verb, batch) = (last.reference.clone(), last.verb, last.batch);
        let mut entries = vec![last];
        if batch.is_some() {
            while let Some(entry) = self.0.pop_back_if(|e| e.batch == batch) {
                entries.push(entry);
            }
        }
        let total = entries.len();
        entries.retain(|e| matches!(svc.task(&e.reference), Ok(t) if matches_update(&t, &e.after)));
        let Some(first) = entries.first() else {
            return Err(match svc.task(&first_ref) {
                Err(_) => format!("{first_ref} does not exist; nothing to undo"),
                Ok(_) => format!("{first_ref} {verb} since; nothing to undo"),
            });
        };
        // An error of one card does not stop the other cards of the batch.
        let revert = |e: &Entry| svc.update_task(&Actor::Human, &e.reference, e.revert.clone()).err();
        let errors: Vec<_> = entries.iter().filter_map(revert).collect();
        match errors.as_slice() {
            [] => {}
            [e] if entries.len() == 1 => return Err(e.to_string()),
            [e, ..] => return Err(format!("Undo failed for {} of {} cards: {e}", errors.len(), entries.len())),
        }
        // One card keeps the old messages. Many cards show a count; a card that changed since does not run.
        let skipped = match total - entries.len() {
            0 => String::new(),
            1 => " (1 card changed since)".to_string(),
            n => format!(" ({n} cards changed since)"),
        };
        let reference = first.reference.clone();
        let text = match (entries.len(), first.status) {
            (1, Some(label)) => format!("Moved back {reference} to {label}"),
            (1, None) => format!("Restored {reference}"),
            (n, Some(label)) => format!("Moved back {n} cards to {label}{skipped}"),
            (n, None) => format!("Restored {n} cards{skipped}"),
        };
        Ok(Undone { reference, text })
    }
}

/// `true` when the task has every field value that `up` gives.
fn matches_update(task: &Task, up: &TaskUpdate) -> bool {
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
fn edit_undo(before: &Task, after: &Task, up: &TaskUpdate) -> Option<Entry> {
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
    Some(Entry {
        reference: before.reference.clone(),
        revert,
        after: after_update,
        verb: "changed",
        status: None,
        batch: None,
    })
}

#[cfg(test)]
mod tests {
    use kartaro_core::Status;

    use super::*;

    fn task() -> Task {
        Task {
            title: "Old".into(),
            description: "Old description".into(),
            ..crate::tests::task(1, Some(2), None, &["a"])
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
