//! The business rules of the revert of a merged card (P-77) and of a merged plan (P-94).
//! Doc: docs/business-rules/code/queue-revert.md

use super::*;
use crate::revert::Reverted;

/// The last merge of a card and what a revert changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardRevert {
    pub merge_id: i64,
    pub branch: String,
    pub target: String,
    pub commit: String,
    /// The older merges with a commit that are not reverted.
    pub older: i64,
    /// The cards that wait on this card.
    pub dependents: Vec<String>,
}

fn check_revert(conn: &Connection, reference: &str) -> Result<(Task, CardRevert), Error> {
    let task = find_task(conn, reference)?;
    if task.status != Status::Done {
        return Err(Error::Invalid(format!("{} is not in done", task.reference)));
    }
    let active: bool = conn.query_row(
        &format!("SELECT EXISTS (SELECT 1 FROM runs WHERE task_id = ?1 AND state IN {ACTIVE_RUNS})"),
        [task.id],
        |r| r.get(0),
    )?;
    if active {
        return Err(Error::Invalid(format!("an agent still works on {}", task.reference)));
    }
    let row = conn
        .prepare_cached(
            "SELECT id, branch, target, merge_commit, new_commit, revert_commit FROM merges \
             WHERE task_id = ?1 ORDER BY id DESC LIMIT 1",
        )?
        .query_row([task.id], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, bool>(4)?,
                r.get::<_, String>(5)?,
            ))
        })
        .optional()?;
    let Some((merge_id, branch, target, commit, new_commit, revert_commit)) = row else {
        return Err(Error::Invalid(format!("Kartaro did not merge {}", task.reference)));
    };
    if let Some(url) = service_request::server_merge(conn, merge_id)? {
        let text = format!("the server merged {}; revert it there: {url}", task.reference);
        return Err(Error::Invalid(text));
    }
    if !new_commit {
        return Err(Error::Invalid(format!("the merge of {} has no commit to revert", task.reference)));
    }
    if !revert_commit.is_empty() {
        return Err(Error::Invalid(format!("{} is already reverted", task.reference)));
    }
    // The cards of a plan with one agent have one merge (P-73). A merge with no new commit adds no code.
    let shared: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM merges WHERE merge_commit = ?1 AND task_id <> ?2 AND new_commit = 1)",
        params![commit, task.id],
        |r| r.get(0),
    )?;
    // The merge of a shared plan into the base is a merge of the plan, also when the plan has one
    // card (P-152).
    let plan_branch: Option<String> = conn
        .prepare_cached(
            "SELECT 'kartaro/' || p.key || '-plan' || l.id FROM tasks t JOIN plans l ON l.id = t.plan_id \
             JOIN projects p ON p.id = l.project_id WHERE t.id = ?1 AND l.shared_branch = 1",
        )?
        .query_row([task.id], |r| r.get(0))
        .optional()?;
    if shared || plan_branch.as_deref() == Some(branch.as_str()) {
        let text = format!("the merge of {} also has other cards of its plan; revert the plan", task.reference);
        return Err(Error::Invalid(text));
    }
    let older: i64 = conn.query_row(
        "SELECT count(*) FROM merges WHERE task_id = ?1 AND id < ?2 AND new_commit = 1 AND revert_commit = ''",
        params![task.id, merge_id],
        |r| r.get(0),
    )?;
    let mut stmt = conn.prepare_cached(
        "SELECT p.key || '#' || t.number FROM task_deps d JOIN tasks t ON t.id = d.task_id \
         JOIN projects p ON p.id = t.project_id WHERE d.waits_on_id = ?1 ORDER BY p.key, t.number",
    )?;
    let rows = stmt.query_map([task.id], |r| r.get(0))?;
    let dependents = rows.collect::<Result<Vec<String>, _>>()?;
    Ok((task, CardRevert { merge_id, branch, target, commit, older, dependents }))
}

/// The merges of a plan with one agent or of a shared plan and what a revert changes (P-94).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanRevert {
    /// The merges of the plan that are not reverted, newest first.
    pub merge_ids: Vec<i64>,
    /// The branch of the plan.
    pub branch: String,
    /// The branches to rename: the branch of the plan, then the branches of its cards that exist
    /// (P-152).
    pub branches: Vec<String>,
    pub target: String,
    /// The merge commits to revert, newest first.
    pub commits: Vec<String>,
    /// The count of the cards of the plan. All of them go to `backlog`.
    pub cards: usize,
    /// The count of the cards in `archived`.
    pub archived_cards: usize,
    /// The plan is archived. The revert brings it back.
    pub archived: bool,
    /// The cards out of the plan and the plans that wait on this plan.
    pub dependents: Vec<String>,
}

pub(super) fn check_plan_revert(conn: &Connection, plan: &crate::Plan) -> Result<PlanRevert, Error> {
    let id = plan.id;
    if !plan.same_agent && !plan.shared_branch {
        return Err(Error::Invalid(format!("plan {id} has no single branch; revert its cards")));
    }
    let shared_branch = plan.shared_branch;
    let plan_branch = crate::worktree::branch(&format!("{}-plan{}", plan.project, id));
    service_merge::check_plan_finished(conn, id)?;
    // A row with a reason is a merge that stopped: it does not start again.
    let queued: bool =
        conn.query_row("SELECT EXISTS (SELECT 1 FROM plan_merges WHERE plan_id = ?1 AND reason = '')", [id], |r| {
            r.get(0)
        })?;
    if queued {
        return Err(Error::Invalid(format!("plan {id} waits for its automatic merge")));
    }
    let rows = conn
        .prepare_cached(
            "SELECT m.id, m.branch, m.target, m.merge_commit, m.new_commit FROM merges m \
             JOIN tasks t ON t.id = m.task_id WHERE t.plan_id = ?1 AND t.plan_review = 0 AND m.revert_commit = '' ORDER BY m.id DESC",
        )?
        .query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
        .collect::<Result<Vec<(i64, String, String, String, bool)>, _>>()?;
    let mut merge_ids = Vec::new();
    let mut commits: Vec<String> = Vec::new();
    let mut last: Option<(String, String)> = None;
    for (merge_id, branch, target, commit, new_commit) in rows {
        // For a shared plan, only the merges of the branch of the plan into the base count.
        // The merges of the cards into the branch of the plan are not part of this list (P-152).
        if shared_branch && branch != plan_branch {
            continue;
        }
        if let Some(url) = service_request::server_merge(conn, merge_id)? {
            return Err(Error::Invalid(format!("the server merged plan {id}; revert it there: {url}")));
        }
        merge_ids.push(merge_id);
        // Each merge has one row for each card. A merge with no new commit adds no code.
        if !new_commit || commits.contains(&commit) {
            continue;
        }
        commits.push(commit);
        match &last {
            Some((_, first)) if *first != target => {
                let text = format!("the merges of plan {id} have different targets; revert them with git");
                return Err(Error::Invalid(text));
            }
            Some(_) => {}
            None => last = Some((branch, target)),
        }
    }
    let Some((branch, target)) = last else {
        return Err(Error::Invalid(format!("plan {id} has no merge to revert")));
    };
    let mut branches = vec![branch.clone()];
    if shared_branch {
        let mut stmt = conn.prepare(
            "SELECT DISTINCT branch FROM (\
               SELECT m.branch AS branch FROM merges m JOIN tasks t ON t.id = m.task_id \
               WHERE t.plan_id = ?1 AND t.plan_review = 0 \
               UNION SELECT w.branch FROM card_worktrees w JOIN tasks t ON t.id = w.task_id \
               WHERE t.plan_id = ?1 AND t.plan_review = 0) WHERE branch <> ?2 ORDER BY branch",
        )?;
        let rows = stmt.query_map(params![id, branch], |r| r.get::<_, String>(0))?;
        for name in rows {
            branches.push(name?);
        }
    }
    let (cards, archived_cards) = conn.query_row(
        "SELECT count(*), COALESCE(sum(status = 'archived'), 0) FROM tasks WHERE plan_id = ?1 AND plan_review = 0",
        [id],
        |r| Ok((r.get::<_, i64>(0)? as usize, r.get::<_, i64>(1)? as usize)),
    )?;
    let mut dependents: Vec<String> = column(
        conn,
        "SELECT DISTINCT p.key || '#' || t.number FROM task_deps d JOIN tasks w ON w.id = d.waits_on_id \
         JOIN tasks t ON t.id = d.task_id JOIN projects p ON p.id = t.project_id \
         WHERE w.plan_id = ?1 AND t.plan_id IS NOT ?1 AND t.plan_review = 0 ORDER BY p.key, t.number",
        id,
    )?;
    let plans: Vec<i64> = column(conn, "SELECT plan_id FROM plan_deps WHERE waits_on_id = ?1 ORDER BY plan_id", id)?;
    dependents.extend(plans.iter().map(|p| format!("plan #{p}")));
    let archived = plan.archived;
    Ok(PlanRevert { merge_ids, branch, branches, target, commits, cards, archived_cards, archived, dependents })
}

/// The new value of the history line of a revert.
fn revert_text(reverted: &Reverted) -> String {
    format!("{} ({})", reverted.target, reverted.commit.get(..7).unwrap_or(&reverted.commit))
}

impl Service {
    /// The merges of a plan and its revert details, or why the plan cannot revert now.
    // decisions (P-87)
    pub fn can_revert_plan(&self, plan_id: i64) -> Result<PlanRevert, Error> {
        check_plan_revert(&self.conn, &self.plan(plan_id)?)
    }

    /// Saves the revert of all the merges of a plan and moves all its cards to `backlog`. An archived
    /// plan comes back. Only a human can do it.
    pub fn finish_plan_revert(
        &mut self,
        actor: &Actor,
        plan_id: i64,
        merge_ids: &[i64],
        reverted: &Reverted,
        comment: Option<String>,
    ) -> Result<(), Error> {
        if matches!(actor, Actor::Agent(_)) {
            return Err(Error::Forbidden("agents cannot revert a plan".into()));
        }
        let tx = self.write()?;
        let plan = service_plan::load_plan(&tx, plan_id)?;
        let revert = check_plan_revert(&tx, &plan)?;
        if revert.merge_ids != merge_ids {
            return Err(Error::Invalid(format!("the merges of plan {plan_id} changed; try again")));
        }
        let ts = now();
        let text = revert_text(reverted);
        let merged: Vec<i64> = column(
            &tx,
            "SELECT DISTINCT t.id FROM tasks t JOIN merges m ON m.task_id = t.id \
             WHERE t.plan_id = ?1 AND m.revert_commit = '' ORDER BY t.id",
            plan_id,
        )?;
        for task_id in merged {
            record_change(&tx, task_id, "revert", &revert.branch, &text, actor, ts)?;
        }
        tx.execute(
            "UPDATE merges SET revert_commit = ?1 WHERE revert_commit = '' \
             AND task_id IN (SELECT id FROM tasks WHERE plan_id = ?2)",
            params![reverted.commit, plan_id],
        )?;
        tx.execute(
            "UPDATE merges SET delete_branch = 0 WHERE task_id IN (SELECT id FROM tasks WHERE plan_id = ?1)",
            [plan_id],
        )?;
        let comment = comment.filter(|c| !c.trim().is_empty());
        let cards: Vec<i64> =
            column(&tx, "SELECT id FROM tasks WHERE plan_id = ?1 AND plan_review = 0 ORDER BY plan_item, id", plan_id)?;
        for card in cards {
            let reference = load_task(&tx, card)?.reference;
            let up = TaskUpdate { status: Some(Status::Backlog), comment: comment.clone(), ..Default::default() };
            update_task_tx(&tx, actor, &reference, up)?;
        }
        // An approval before the revert does not merge the next code (P-84).
        tx.execute("DELETE FROM plan_merges WHERE plan_id = ?1", [plan_id])?;
        tx.execute("UPDATE plans SET auto_merge = '', auto_fixes = 0 WHERE id = ?1", [plan_id])?;
        service_plan_review::finish_plan_revert(&tx, &plan)?;
        if plan.archived {
            service_plan::set_archived(&tx, &plan, None)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The last merge of a card and its revert details, or why the card cannot revert now.
    pub fn can_revert(&self, reference: &str) -> Result<CardRevert, Error> {
        Ok(check_revert(&self.conn, reference)?.1)
    }

    /// Saves a revert and moves the card to `backlog`. Only a human can do it.
    pub fn finish_revert(
        &mut self,
        actor: &Actor,
        reference: &str,
        merge_id: i64,
        reverted: &Reverted,
        comment: Option<String>,
    ) -> Result<Task, Error> {
        if matches!(actor, Actor::Agent(_)) {
            return Err(Error::Forbidden("agents cannot revert a card".into()));
        }
        let tx = self.write()?;
        let (task, revert) = check_revert(&tx, reference)?;
        if revert.merge_id != merge_id {
            return Err(Error::Invalid(format!("the last merge of {} changed; try again", task.reference)));
        }
        let ts = now();
        tx.execute("UPDATE merges SET revert_commit = ?1 WHERE id = ?2", params![reverted.commit, merge_id])?;
        tx.execute("UPDATE merges SET delete_branch = 0 WHERE task_id = ?1", [task.id])?;
        // A plan merge that waited for this card cannot run now (P-84).
        tx.execute("DELETE FROM plan_merges WHERE plan_id = (SELECT plan_id FROM tasks WHERE id = ?1)", [task.id])?;
        let text = revert_text(reverted);
        record_change(&tx, task.id, "revert", &revert.branch, &text, actor, ts)?;
        let comment = comment.filter(|c| !c.trim().is_empty());
        let up = TaskUpdate { status: Some(Status::Backlog), comment, ..Default::default() };
        let task = update_task_tx(&tx, actor, reference, up)?;
        tx.commit()?;
        Ok(task)
    }
}
