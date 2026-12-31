//! The merge queue (P-67): the cards that the human approved, which merge one after the other.
//! Doc: docs/business-rules/code/queue-revert.md

use super::*;
use crate::merge::MergeKind;
use crate::{RuleKind, RunState};

/// What the human approved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeOrder {
    pub target: String,
    pub kind: MergeKind,
    pub message: String,
    pub delete_branch: bool,
    /// The commit of the branch that the human saw. The queue merges only this code.
    pub branch_commit: String,
}

/// A card in the merge queue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueuedMerge {
    pub id: i64,
    pub task_id: i64,
    pub reference: String,
    pub project: String,
    pub order: MergeOrder,
    /// The merge of this card works now.
    pub working: bool,
    /// The reviewer agent that approved the card (P-84). Empty = the human.
    pub approved_by: String,
    /// Why the card did not merge. The queue does not try it again. Empty = it waits.
    pub reason: String,
}

/// The status change that brought the card into its column. An approval is for one stay in `review`.
const ENTRY_SQL: &str =
    "COALESCE((SELECT MAX(c.id) FROM task_changes c WHERE c.task_id = t.id AND c.field = 'status'), 0)";

/// The cards in the queue. The approval of a card that left `review` is not valid anymore.
pub(super) fn load_queue(conn: &Connection, tail: &str, id: i64) -> Result<Vec<QueuedMerge>, Error> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT q.id, t.id, p.key || '#' || t.number, p.key, q.target, q.kind, q.message, q.delete_branch, \
         q.branch_commit, q.working, q.reason, q.approved_by FROM merge_queue q JOIN tasks t ON t.id = q.task_id \
         JOIN projects p ON p.id = t.project_id \
         WHERE t.status = 'review' AND q.entry = {ENTRY_SQL} AND {tail} ORDER BY q.id"
    ))?;
    let rows = stmt.query_map([id], |r| {
        let kind: String = r.get(5)?;
        Ok(QueuedMerge {
            id: r.get(0)?,
            task_id: r.get(1)?,
            reference: r.get(2)?,
            project: r.get(3)?,
            order: MergeOrder {
                target: r.get(4)?,
                kind: if kind == MergeKind::Squash.as_str() { MergeKind::Squash } else { MergeKind::Merge },
                message: r.get(6)?,
                delete_branch: r.get(7)?,
                branch_commit: r.get(8)?,
            },
            working: r.get(9)?,
            reason: r.get(10)?,
            approved_by: r.get(11)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn need_human(actor: &Actor) -> Result<(), Error> {
    match actor {
        Actor::Human => Ok(()),
        Actor::Agent(_) => Err(Error::Forbidden("agents cannot merge a card".into())),
    }
}

/// Writes the approval of a card in the queue. It replaces the old one.
pub(super) fn insert_merge_order(
    tx: &Transaction,
    task: &Task,
    order: &MergeOrder,
    approved_by: &str,
) -> Result<(), Error> {
    tx.execute("DELETE FROM merge_queue WHERE task_id = ?1", [task.id])?;
    tx.execute(
        &format!(
            "INSERT INTO merge_queue (task_id, target, kind, message, delete_branch, branch_commit, entry, created_at, \
             approved_by) SELECT t.id, ?2, ?3, ?4, ?5, ?6, {ENTRY_SQL}, ?7, ?8 FROM tasks t WHERE t.id = ?1"
        ),
        params![
            task.id,
            order.target,
            order.kind.as_str(),
            order.message.trim(),
            order.delete_branch,
            order.branch_commit,
            now(),
            approved_by
        ],
    )?;
    record(tx, "merge.queued", task.project_id, Some(task.id))
}

impl QueuedMerge {
    /// Who approved the card.
    pub(crate) fn actor(&self) -> Actor {
        approver(&self.approved_by)
    }
}

/// The actor of an approval. An empty name is the human.
pub(super) fn approver(name: &str) -> Actor {
    if name.is_empty() { Actor::Human } else { Actor::Agent(name.into()) }
}

/// The merge order of a card of a plan that shares one branch (P-152).
fn plan_card_order(task: &Task, branch: &str, commit: &str, delete_branch: bool) -> MergeOrder {
    MergeOrder {
        target: branch.into(),
        kind: MergeKind::Merge,
        message: crate::merge::message(&task.title, &task.reference),
        delete_branch,
        branch_commit: commit.into(),
    }
}

impl Service {
    /// The cards in the queues of all the projects, the next one first.
    pub fn merge_queue(&self) -> Result<Vec<QueuedMerge>, Error> {
        load_queue(&self.conn, "q.id > ?1", 0)
    }

    /// Adds a card to the end of the queue of its project, or replaces its old approval.
    pub fn queue_merge(&mut self, actor: &Actor, reference: &str, order: &MergeOrder) -> Result<(), Error> {
        need_human(actor)?;
        if order.message.trim().is_empty() {
            return Err(Error::Invalid("the commit message is empty".into()));
        }
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        if service_merge::shared_plan_branch(&tx, task.id)?.is_none() {
            service_merge::need_local(&tx, task.project_id)?;
        }
        service_merge::check_shared_order(&tx, &task, &order.target, order.kind)?;
        service_merge::check_merge(&tx, &task)?;
        if load_queue(&tx, "t.id = ?1", task.id)?.iter().any(|q| q.working) {
            return Err(Error::Invalid(format!("a merge of {} works already", task.reference)));
        }
        insert_merge_order(&tx, &task, order, "")?;
        tx.commit()?;
        Ok(())
    }

    /// Adds a card of a plan that shares one branch to the merge queue, into the branch of the plan
    /// (P-152). `commit` is the commit of the card that the human saw.
    pub fn queue_plan_card(&mut self, actor: &Actor, reference: &str, commit: impl AsRef<str>) -> Result<(), Error> {
        need_human(actor)?;
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        let branch = service_merge::shared_plan_branch(&tx, task.id)?
            .ok_or_else(|| Error::Invalid(format!("{} is not a card of a plan with one branch", task.reference)))?;
        service_merge::check_merge(&tx, &task)?;
        if load_queue(&tx, "t.id = ?1", task.id)?.iter().any(|q| q.working) {
            return Err(Error::Invalid(format!("a merge of {} works already", task.reference)));
        }
        let wf = service_workflow::load_workflow(&tx, task.project_id)?;
        let order = plan_card_order(&task, &branch, commit.as_ref(), wf.delete_branch);
        insert_merge_order(&tx, &task, &order, "")?;
        tx.commit()?;
        Ok(())
    }

    /// Removes a card from the queue. This also stops the check of its merge.
    pub fn unqueue_merge(&mut self, actor: &Actor, reference: &str) -> Result<(), Error> {
        need_human(actor)?;
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        tx.execute("DELETE FROM merge_queue WHERE task_id = ?1", [task.id])?;
        record(&tx, "merge.queued", task.project_id, Some(task.id))?;
        tx.commit()?;
        Ok(())
    }

    /// `true` while the approval `id` is valid.
    pub(crate) fn still_queued(&self, id: i64) -> Result<bool, Error> {
        Ok(!load_queue(&self.conn, "q.id = ?1", id)?.is_empty())
    }

    /// The merge of the card starts now. `false` when the approval is not valid anymore.
    pub(crate) fn begin_merge(&mut self, id: i64) -> Result<bool, Error> {
        let tx = self.write()?;
        let Some(q) = load_queue(&tx, "q.id = ?1", id)?.pop() else { return Ok(false) };
        let project = find_project(&tx, &q.project)?.id;
        // After a crash, another card can still have the mark.
        tx.execute(
            "UPDATE merge_queue SET working = (id = ?1) WHERE task_id IN (SELECT id FROM tasks WHERE project_id = ?2)",
            [id, project],
        )?;
        record(&tx, "merge.queued", project, Some(q.task_id))?;
        tx.commit()?;
        Ok(true)
    }

    /// The card did not merge and stays in `review` with the reason. An empty reason: it waits again.
    pub(crate) fn hold_merge(&mut self, id: i64, reason: &str) -> Result<(), Error> {
        let tx = self.write()?;
        let Some(q) = load_queue(&tx, "q.id = ?1", id)?.pop() else { return Ok(()) };
        let project = find_project(&tx, &q.project)?.id;
        tx.execute("UPDATE merge_queue SET working = 0, reason = ?1 WHERE id = ?2", params![reason, id])?;
        record(&tx, if reason.is_empty() { "merge.queued" } else { "merge.failed" }, project, Some(q.task_id))?;
        tx.commit()?;
        Ok(())
    }

    /// Deletes the approval when it is not valid anymore, so that its mark does not stop the project.
    pub(crate) fn forget_merge(&mut self, id: i64) -> Result<(), Error> {
        let tx = self.write()?;
        if load_queue(&tx, "q.id = ?1", id)?.is_empty() {
            tx.execute("DELETE FROM merge_queue WHERE id = ?1", [id])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Sends the card back to `todo`, because its code does not fit the target. `why` is for the history and
    /// `comment` for the agent. Nothing changes when the approval is not valid anymore.
    pub(crate) fn return_merge(&mut self, id: i64, why: &str, comment: &str) -> Result<(), Error> {
        let tx = self.write()?;
        let Some(q) = load_queue(&tx, "q.id = ?1", id)?.pop() else { return Ok(()) };
        let branch = service_merge::card_branches(&tx, &format!("t.id = {}", q.task_id))?;
        let branch = branch.get(&q.task_id).map(|b| b.branch.as_str()).unwrap_or_default();
        let actor = q.actor();
        let task = return_card_tx(&tx, &actor, &q.reference, q.task_id, not_merged(branch, why), comment)?;
        tx.execute("DELETE FROM merge_queue WHERE id = ?1", [id])?;
        record(&tx, "merge.failed", task.project_id, Some(task.id))?;
        tx.commit()?;
        Ok(())
    }

    /// Sends a card in `review` back to `todo` before its first review run, when its branch conflicts
    /// with the target. Returns `true` when the card went back. Nothing changes when the card left `review`.
    pub(crate) fn return_conflict(
        &mut self,
        actor: &Actor,
        reference: &str,
        branch: &str,
        why: &str,
        comment: &str,
    ) -> Result<bool, Error> {
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        if task.status != Status::Review {
            return Ok(false);
        }
        let branches = service_merge::card_branches(&tx, &format!("t.id = {}", task.id))?;
        if branches.get(&task.id).is_none_or(|b| b.branch != branch) {
            return Ok(false);
        }
        let task = return_card_tx(&tx, actor, reference, task.id, not_merged(branch, why), comment)?;
        record(&tx, "review.conflict", task.project_id, Some(task.id))?;
        tx.commit()?;
        Ok(true)
    }
}

/// Sends a card back to `todo` with the history of the return and the comment for the agent. The
/// return is not a move by the human, so the limits of the card do not start again (P-84). `history` is the
/// field, the old value and the new value.
pub(super) fn return_card_tx(
    tx: &Transaction,
    actor: &Actor,
    reference: &str,
    task_id: i64,
    (field, old_value, new_value): (&str, String, String),
    comment: &str,
) -> Result<Task, Error> {
    let runs = service_workflow::load_runs(tx, "WHERE r.task_id = ?1 ORDER BY r.id DESC", task_id)?;
    for run in runs.iter().filter(|r| r.rule == RuleKind::Review && r.state.active()) {
        service_workflow::set_state(tx, run, RunState::Cancelled, "the card left review")?;
        service_workflow::keep_slot(tx, run)?;
    }
    record_change(tx, task_id, field, &old_value, &new_value, actor, now())?;
    // A long list of files must not stop the return.
    let comment = service_forge::start(comment, MAX_TEXT_BYTES).to_string();
    let up = TaskUpdate { comment: Some(comment), ..Default::default() };
    let task = update_task_tx(tx, actor, reference, up)?;
    service_workflow::move_by_workflow(tx, &task, Status::Todo, actor)
}

fn not_merged(branch: &str, why: &str) -> (&'static str, String, String) {
    ("merge", branch.into(), format!("{MERGE_FAILED}{why}"))
}

/// The start of the history value of a card that the queue sent back.
pub(super) const MERGE_FAILED: &str = "not merged: ";
