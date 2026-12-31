//! The automatic approval: the approval of the reviewer agent finishes a card. The merge queue does
//! the merges. No tool of an agent merges: the dispatcher reads the verdicts.
//! Doc: docs/business-rules.md

use std::collections::HashSet;

use super::service_queue::{approver, insert_merge_order};
use super::service_workflow::{move_by_workflow, same_agent_plan, worktree_name};
use super::*;
use crate::merge::MergeKind;
use crate::workflow::RunState;

/// How many cards Kartaro adds by itself to fix the merge of a plan. Each card has its own limits, so the
/// plan needs one too.
const MAX_PLAN_FIXES: i64 = 3;

/// An approval of the reviewer agent that Kartaro did not finish yet.
#[derive(Clone, Debug)]
pub(crate) struct AutoApproval {
    run_id: i64,
    pub reference: String,
    pub title: String,
    agent: String,
    /// `None`: the code is in the folder of the repository, or merges with its plan.
    pub branch: Option<CardBranch>,
    /// The code that the reviewer read. `None`: the card has no code round.
    pub commit: Option<String>,
}

/// A plan that can merge by itself.
#[derive(Clone, Debug)]
pub(crate) struct AutoPlan {
    pub plan_id: i64,
    pub goal: String,
    pub branch: String,
    /// The last commit that a reviewer read.
    pub commit: Option<String>,
}

/// The branch of a plan that waits for its automatic merge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PlanMerge {
    pub plan_id: i64,
    pub project: String,
    pub order: MergeOrder,
    approved_by: String,
    /// Why the merge stopped. Empty = it waits.
    pub reason: String,
    created_at: i64,
}

impl PlanMerge {
    pub fn actor(&self) -> Actor {
        approver(&self.approved_by)
    }

    /// The name of the worktree of the plan. It is also the name of the lock of its merge.
    pub fn name(&self) -> String {
        worktree_name(&self.project, 0, Some(self.plan_id))
    }
}

fn load_plan_merges(conn: &Connection) -> Result<Vec<PlanMerge>, Error> {
    let mut stmt = conn.prepare_cached(
        "SELECT q.plan_id, p.key, q.target, q.kind, q.message, q.branch_commit, q.approved_by, q.reason, q.created_at \
         FROM plan_merges q JOIN plans l ON l.id = q.plan_id JOIN projects p ON p.id = l.project_id \
         ORDER BY q.created_at, q.plan_id",
    )?;
    let rows = stmt.query_map([], |r| {
        let kind: String = r.get(3)?;
        Ok(PlanMerge {
            plan_id: r.get(0)?,
            project: r.get(1)?,
            order: MergeOrder {
                target: r.get(2)?,
                kind: if kind == MergeKind::Squash.as_str() { MergeKind::Squash } else { MergeKind::Merge },
                message: r.get(4)?,
                // `merge_plan` reads the option of the project at the end of the merge.
                delete_branch: true,
                branch_commit: r.get(5)?,
            },
            approved_by: r.get(6)?,
            reason: r.get(7)?,
            created_at: r.get(8)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Why the automatic merge of the plan stopped, or an empty text.
pub(super) fn plan_stop(conn: &Connection, plan_id: i64) -> Result<String, Error> {
    let sql = "SELECT reason FROM plan_merges WHERE plan_id = ?1";
    Ok(conn.query_row(sql, [plan_id], |r| r.get(0)).optional()?.unwrap_or_default())
}

/// Uses the approval one time: a card that the human takes out of the queue does not come back. `None`: the
/// card changed, or another process used the approval.
fn take_approval(tx: &Transaction, a: &AutoApproval) -> Result<Option<Task>, Error> {
    let valid: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM runs r WHERE r.id = ?1 AND r.auto_approve = 1 AND r.entry = \
         COALESCE((SELECT MAX(id) FROM task_changes WHERE task_id = r.task_id AND field = 'status'), 0))",
        [a.run_id],
        |r| r.get(0),
    )?;
    tx.execute("UPDATE runs SET auto_approve = 0 WHERE id = ?1", [a.run_id])?;
    let task = find_task(tx, &a.reference)?;
    Ok(Some(task).filter(|t| valid && t.status == Status::Review))
}

/// The end of the reason of a card that only the human can approve.
pub(super) const FOR_HUMAN: &str = "the card waits for your approval";

impl Service {
    /// The approvals of the reviewer agent that Kartaro finishes now. A card with an agent at work waits.
    pub(crate) fn auto_approvals(&self, key: &str) -> Result<Vec<AutoApproval>, Error> {
        if !self.workflow(key)?.auto_approve {
            return Ok(Vec::new());
        }
        let project = find_project(&self.conn, key)?.id;
        let valid = self.agent_approvals()?;
        let mut branches = self.review_branches()?;
        let on_server = service_merge::need_local(&self.conn, project).is_err();
        let mut stmt = self.conn.prepare_cached(
            "SELECT r.id, r.task_id, r.agent FROM runs r JOIN tasks t ON t.id = r.task_id \
             WHERE t.project_id = ?1 AND r.auto_approve = 1 AND NOT EXISTS (SELECT 1 FROM runs x \
             WHERE x.task_id = t.id AND x.state IN ('queued', 'starting', 'running', 'waiting')) ORDER BY r.id",
        )?;
        let rows = stmt.query_map([project], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        let mut found = Vec::new();
        for (run_id, task_id, agent) in rows.collect::<Result<Vec<(i64, i64, String)>, _>>()? {
            if !valid.contains_key(&task_id) {
                continue;
            }
            let task = load_task(&self.conn, task_id)?;
            let commit = self.round_commit("t.id = ?1", task_id)?;
            let shared = service_merge::shared_plan_branch(&self.conn, task_id)?.is_some();
            let (reference, title, branch) = (task.reference, task.title, branches.remove(&task_id));
            // Only the human pushes: the card waits in review. A card of a plan with one branch
            // merges into the branch of the plan, in the local repository.
            let hold = on_server || service_coordinator::card_held(&self.conn, task_id)?;
            if hold && branch.is_some() && !shared {
                continue;
            }
            found.push(AutoApproval { run_id, reference, title, agent, branch, commit });
        }
        Ok(found)
    }

    /// The approved cards whose merge waits for the human, because the coordinator of the project cannot merge.
    pub fn held_merges(&self) -> Result<HashSet<i64>, Error> {
        let sql = "SELECT id FROM tasks WHERE hold_merge = ?1 AND status = 'review'";
        let mut held: HashSet<i64> = column(&self.conn, sql, 1)?.into_iter().collect();
        if !held.is_empty() {
            let (approved, branches) = (self.agent_approvals()?, self.review_branches()?);
            held.retain(|id| approved.contains_key(id) && branches.contains_key(id));
        }
        for id in held.clone() {
            // A card of a plan with one branch merges into that branch.
            if service_merge::shared_plan_branch(&self.conn, id)?.is_some() {
                held.remove(&id);
            }
        }
        Ok(held)
    }

    /// Moves an approved card to `done`. Its plan merges when all its cards are finished.
    pub(crate) fn finish_approval(&mut self, a: &AutoApproval) -> Result<(), Error> {
        let tx = self.write()?;
        if let Some(task) = take_approval(&tx, a)? {
            move_by_workflow(&tx, &task, Status::Done, &Actor::Agent(a.agent.clone()))?;
            if let Some(plan) = same_agent_plan(&tx, task.id)? {
                tx.execute("UPDATE plans SET auto_merge = ?1 WHERE id = ?2", params![a.agent, plan])?;
                // An older approval does not have the code of this card.
                tx.execute("DELETE FROM plan_merges WHERE plan_id = ?1", [plan])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Puts an approved card in the merge queue. An approval of the human stays.
    pub(crate) fn queue_approval(&mut self, a: &AutoApproval, order: &MergeOrder) -> Result<(), Error> {
        let tx = self.write()?;
        if let Some(task) = take_approval(&tx, a)?
            && service_queue::load_queue(&tx, "t.id = ?1", task.id)?.is_empty()
        {
            insert_merge_order(&tx, &task, order, &a.agent)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn auto_plans(&self, key: &str) -> Result<Vec<AutoPlan>, Error> {
        if !self.workflow(key)?.auto_approve {
            return Ok(Vec::new());
        }
        let project = find_project(&self.conn, key)?.id;
        if service_merge::need_local(&self.conn, project).is_err() {
            return Ok(Vec::new());
        }
        let ids: Vec<i64> = column(
            &self.conn,
            "SELECT l.id FROM plans l WHERE l.project_id = ?1 AND l.auto_merge <> '' AND l.hold_merge = 0 \
             AND l.archived_at IS NULL \
             AND NOT EXISTS (SELECT 1 FROM plan_merges q WHERE q.plan_id = l.id) ORDER BY l.id",
            project,
        )?;
        let mut found = Vec::new();
        for id in ids {
            let plan = service_plan::load_plan(&self.conn, id)?;
            let review = service_plan_review::review_state(&self.conn, &plan)?;
            if !matches!(review, crate::plan::PlanReviewState::NoReview | crate::plan::PlanReviewState::Approved) {
                continue;
            }
            if let Some(branch) = service_merge::open_plan_merge(&self.conn, &plan)? {
                let commit = if plan.shared_branch {
                    self.repo_path(key)?.and_then(|repo| crate::merge::branch_commit(&repo, &branch.branch))
                } else {
                    self.round_commit("t.plan_id = ?1", id)?
                };
                found.push(AutoPlan { plan_id: id, goal: plan.goal, branch: branch.branch, commit });
            }
        }
        Ok(found)
    }

    pub(crate) fn queue_plan_merge(&mut self, plan_id: i64, order: &MergeOrder) -> Result<(), Error> {
        let tx = self.write()?;
        tx.execute(
            "INSERT OR IGNORE INTO plan_merges (plan_id, target, kind, message, branch_commit, approved_by, created_at) \
             SELECT id, ?2, ?3, ?4, ?5, auto_merge, ?6 FROM plans WHERE id = ?1 AND auto_merge <> ''",
            params![plan_id, order.target, order.kind.as_str(), order.message, order.branch_commit, now()],
        )?;
        let project = tx.query_row("SELECT project_id FROM plans WHERE id = ?1", [plan_id], |r| r.get(0))?;
        record(&tx, "plan.changed", project, None)?;
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn plan_merges(&self) -> Result<Vec<PlanMerge>, Error> {
        load_plan_merges(&self.conn)
    }

    pub(crate) fn plan_still_queued(&self, q: &PlanMerge) -> Result<bool, Error> {
        Ok(!service_plan_change::pending(&self.conn, q.plan_id)? && load_plan_merges(&self.conn)?.contains(q))
    }

    /// The branch of the plan does not fit the target: a new card fixes it. After `MAX_PLAN_FIXES` cards, the
    /// plan waits for the human.
    pub(crate) fn return_plan_merge(&mut self, q: &PlanMerge, why: &str, text: &str) -> Result<(), Error> {
        let tx = self.write()?;
        if !load_plan_merges(&tx)?.contains(q) {
            return Ok(());
        }
        let fixes: i64 = tx.query_row("SELECT auto_fixes FROM plans WHERE id = ?1", [q.plan_id], |r| r.get(0))?;
        if fixes >= MAX_PLAN_FIXES {
            stop_plan(&tx, q, &format!("{why}; {fixes} cards did not fix it"))?;
        } else {
            let shared: bool =
                tx.query_row("SELECT shared_branch = 1 FROM plans WHERE id = ?1", [q.plan_id], |r| r.get(0))?;
            let text = if shared {
                let (key, next): (String, i64) = tx.query_row(
                    "SELECT p.key, p.next_number FROM plans l JOIN projects p ON p.id = l.project_id WHERE l.id = ?1",
                    [q.plan_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?;
                let branch = crate::worktree::branch(&format!("{key}-{next}"));
                text.replacen(" into the branch,", &format!(" into the branch `{branch}`,"), 1)
            } else {
                text.to_string()
            };
            let title = format!("Fix the merge into {}", q.order.target);
            service_plan::add_card(&tx, &q.actor(), q.plan_id, &title, &text)?;
            tx.execute("UPDATE plans SET auto_fixes = auto_fixes + 1 WHERE id = ?1", [q.plan_id])?;
        }
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn stop_plan_merge(&mut self, q: &PlanMerge, reason: &str) -> Result<(), Error> {
        let tx = self.write()?;
        stop_plan(&tx, q, reason)?;
        tx.commit()?;
        Ok(())
    }

    /// The cards of the automatic projects that wait for the human, and the cards of all the projects with a
    /// stopped check, with the reason. The other cards in
    /// `review` go on without the human. The merge queue tells its own failures.
    pub fn stalled_cards(&self) -> Result<HashMap<i64, String>, Error> {
        let mut found = HashMap::new();
        for project in self.list_projects()? {
            // A stopped check needs the human in each project.
            found.extend(service_check::stopped_checks(&self.conn, project.id)?);
            if !self.workflow(&project.key)?.auto_approve {
                continue;
            }
            for c in self.run_candidates(&project.key)? {
                if let Some(reason) = c.blocked.filter(|_| c.at_limit) {
                    found.insert(c.task_id, reason);
                }
            }
            // The last run of the card, or each run of its last review round, in the present stay in the column.
            let mut stmt = self.conn.prepare_cached(
                "SELECT t.id, r.state, r.reason FROM tasks t JOIN runs m ON m.id = \
                 (SELECT MAX(id) FROM runs WHERE task_id = t.id) JOIN runs r ON r.task_id = t.id AND \
                 (r.id = m.id OR (m.rule = 'review' AND r.rule = 'review' AND r.entry = m.entry AND r.round = m.round)) \
                 WHERE t.project_id = ?1 AND NOT EXISTS (SELECT 1 FROM runs x WHERE x.task_id = t.id \
                 AND x.verdict IS NULL AND x.state IN ('queued', 'starting', 'running', 'waiting')) AND \
                 ((r.state = 'failed' AND (t.status = 'review' OR (r.rule <> 'review' AND t.status IN ('todo', 'doing')))) OR \
                 (t.status = 'review' AND r.verdict = 'changes' AND r.entry = (SELECT MAX(id) FROM task_changes \
                 WHERE task_id = t.id AND field = 'status'))) ORDER BY r.id",
            )?;
            let rows = stmt.query_map([project.id], |r| {
                let failed = r.get::<_, String>(1)? == RunState::Failed.as_str();
                let reason = if failed { r.get(2)? } else { "the reviewer still asks for changes".to_string() };
                Ok((r.get(0)?, reason))
            })?;
            for row in rows {
                let (id, reason) = row?;
                found.insert(id, reason);
            }
            // A card with no reviewer by the choice of the human: no agent approves it.
            let sql = "SELECT id FROM tasks WHERE project_id = ?1 AND status = 'review' AND human_only = 0 \
                       AND round_reviewers IS NOT NULL \
                       AND NOT EXISTS (SELECT 1 FROM merge_queue q WHERE q.task_id = tasks.id)";
            for id in column::<i64>(&self.conn, sql, project.id)? {
                let task = load_task(&self.conn, id)?;
                if !self.card_reviews(&task)? {
                    found.entry(id).or_insert_with(|| format!("no reviewer; {FOR_HUMAN}"));
                }
            }
            // An approved card that the dispatcher does not finish.
            let next: HashSet<String> = self.auto_approvals(&project.key)?.into_iter().map(|a| a.reference).collect();
            let queued = service_queue::load_queue(&self.conn, "t.project_id = ?1", project.id)?;
            let active = self.active_runs()?;
            for id in self.agent_approvals()?.into_keys() {
                let task = load_task(&self.conn, id)?;
                let goes_on = next.contains(&task.reference)
                    || queued.iter().any(|q| q.task_id == id)
                    || active.iter().any(|r| r.task_id == id);
                if task.project_id == project.id && !task.human && !goes_on {
                    found.entry(id).or_insert_with(|| format!("approved; {FOR_HUMAN}"));
                }
            }
        }
        Ok(found)
    }

    /// `true` for a card in `review` that the reviewer agent approves: the human has no news of it.
    pub fn reviews_itself(&self, task: &Task) -> Result<bool, Error> {
        Ok(task.status == Status::Review && !task.human && self.auto_approves(&task.project)?)
    }

    /// `true` when Kartaro approves the cards of the project by itself.
    pub fn auto_approves(&self, key: &str) -> Result<bool, Error> {
        Ok(self.workflow(key)?.auto_approve)
    }
}

/// Stops the automatic merge of a plan. The human merges it, or adds a card.
fn stop_plan(tx: &Transaction, q: &PlanMerge, reason: &str) -> Result<(), Error> {
    tx.execute("UPDATE plan_merges SET reason = ?1 WHERE plan_id = ?2", params![reason, q.plan_id])?;
    record(tx, "plan.merge_failed", find_project(tx, &q.project)?.id, None)
}
