//! The business rules of the revert of a merged card (P-77) and of a merged plan (P-94).
//! Doc: docs/business-rules/code/queue-revert.md

use super::*;
use crate::merge::Merged;
use crate::revert::Reverted;

const REVERT_TITLE_CHARS: usize = 60;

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

/// What a revert card reverts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RevertSource {
    /// The last merge of the card with this reference.
    Card(String),
    /// All the merges of the plan with this ID.
    Plan(i64),
}

/// An error while an open revert card reverts the plan or the card `id`. `column` is `plan_id` or `card_id`.
fn check_no_revert_card(conn: &Connection, column: &str, id: i64) -> Result<(), Error> {
    let sql = format!(
        "SELECT p.key || '#' || t.number FROM revert_cards r JOIN tasks t ON t.id = r.task_id \
         JOIN projects p ON p.id = t.project_id WHERE r.{column} = ?1 AND t.status NOT IN ('done', 'archived')"
    );
    match conn.query_row(&sql, [id], |r| r.get::<_, String>(0)).optional()? {
        Some(card) => Err(Error::Invalid(format!("{card} already reverts it"))),
        None => Ok(()),
    }
}

/// The branch that a revert card starts at and merges into. `None`: not a revert card.
pub(super) fn revert_card_target(conn: &Connection, task_id: i64) -> Result<Option<String>, Error> {
    let sql = "SELECT target FROM revert_cards WHERE task_id = ?1";
    Ok(conn.prepare_cached(sql)?.query_row([task_id], |r| r.get(0)).optional()?)
}

/// The old branches of a revert that get a new name after the merge of its card.
pub(super) struct SetAside {
    branches: Vec<String>,
    newest: String,
}

/// The card `task` merged: when it is a revert card, saves the revert of its plan or card. A revert
/// that is not valid anymore gives a comment on the card, and the merge stays. The human approved the
/// revert when they made the card, so the actor of the revert is the human.
pub(super) fn apply_revert_card(tx: &Transaction, task: &Task, merged: &Merged) -> Result<Option<SetAside>, Error> {
    let row = tx
        .query_row(
            "SELECT plan_id, card_id, merge_ids, target, reason FROM revert_cards WHERE task_id = ?1",
            [task.id],
            |r| {
                Ok((
                    r.get::<_, Option<i64>>(0)?,
                    r.get::<_, Option<i64>>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            },
        )
        .optional()?;
    let Some((plan_id, card_id, merge_ids, target, reason)) = row else { return Ok(None) };
    // The row goes first: it blocks the checks of the revert.
    tx.execute("DELETE FROM revert_cards WHERE task_id = ?1", [task.id])?;
    let merge_ids: Vec<i64> = serde_json::from_str(&merge_ids).map_err(|e| Error::Invalid(e.to_string()))?;
    let reverted = Reverted { target: merged.target.clone(), commit: merged.commit.clone() };
    let comment = Some(format!("Reverted by {}\n\n{reason}", task.reference).trim().to_string());
    let changed = || Error::Invalid("its merges changed".into());
    let done = (|| {
        if merged.target != target {
            return Err(Error::Invalid(format!("the card merged into {}, not into {target}", merged.target)));
        }
        if let Some(id) = plan_id {
            let plan = service_plan::load_plan(tx, id)?;
            let revert = check_plan_revert(tx, &plan)?;
            if revert.merge_ids != merge_ids {
                return Err(changed());
            }
            revert_plan_tx(tx, &Actor::Human, &plan, &revert, &reverted, comment)?;
            let newest = revert.commits.first().cloned().unwrap_or_default();
            Ok(SetAside { branches: revert.branches, newest })
        } else {
            let reference = load_task(tx, card_id.ok_or_else(changed)?)?.reference;
            let (card, revert) = check_revert(tx, &reference)?;
            if merge_ids != [revert.merge_id] {
                return Err(changed());
            }
            revert_card_tx(tx, &Actor::Human, &card, &revert, &reverted, comment)?;
            Ok(SetAside { branches: vec![revert.branch], newest: revert.commit })
        }
    })();
    match done {
        Ok(aside) => Ok(Some(aside)),
        Err(Error::Invalid(why) | Error::NotFound(why)) => {
            let text = format!("Kartaro did not save the revert: {why}.");
            let actor = Actor::Agent("kartaro".into());
            service_comment::insert_comment(tx, task.id, &actor, CommentKind::Note, &text, None, now())?;
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

/// The description of a revert card: what the agent must do.
fn revert_description(target: &str, commits: &[String], conflicts: &[String], reason: &str) -> String {
    let list = |items: &[String]| items.iter().map(|i| format!("- {i}")).collect::<Vec<_>>().join("\n");
    let lines: Vec<String> = commits.iter().map(|c| format!("This reverts commit {c}.")).collect();
    let mut text = format!(
        "Revert these commits on `{target}`. A plain revert has a conflict.\n\n\
         Commits, newest first:\n{}\n\nFiles with a conflict:\n{}\n\n\
         1. Run `git revert --no-commit <sha>` for each commit, newest first. Add `-m 1` when the commit has two parents.\n\
         2. Resolve the conflicts. Keep the later changes that do not depend on the reverted code.\n\
         3. Make one commit. Put these lines in its message:\n\n{}",
        list(commits),
        list(conflicts),
        lines.join("\n"),
    );
    if !reason.is_empty() {
        text = format!("{text}\n\nReason of the revert: {reason}");
    }
    text
}

/// Moves a card to `backlog` after the revert of its last merge.
fn revert_card_tx(
    tx: &Transaction,
    actor: &Actor,
    task: &Task,
    revert: &CardRevert,
    reverted: &Reverted,
    comment: Option<String>,
) -> Result<Task, Error> {
    let ts = now();
    tx.execute("UPDATE merges SET revert_commit = ?1 WHERE id = ?2", params![reverted.commit, revert.merge_id])?;
    tx.execute("UPDATE merges SET delete_branch = 0 WHERE task_id = ?1", [task.id])?;
    // A plan merge that waited for this card cannot run now (P-84).
    tx.execute("DELETE FROM plan_merges WHERE plan_id = (SELECT plan_id FROM tasks WHERE id = ?1)", [task.id])?;
    record_change(tx, task.id, "revert", &revert.branch, &revert_text(reverted), actor, ts)?;
    let comment = comment.filter(|c| !c.trim().is_empty());
    let up = TaskUpdate { status: Some(Status::Backlog), comment, ..Default::default() };
    update_task_tx(tx, actor, &task.reference, up)
}

/// Moves all the cards of a plan to `backlog` after the revert of its merges.
fn revert_plan_tx(
    tx: &Transaction,
    actor: &Actor,
    plan: &crate::Plan,
    revert: &PlanRevert,
    reverted: &Reverted,
    comment: Option<String>,
) -> Result<(), Error> {
    let plan_id = plan.id;
    let ts = now();
    let text = revert_text(reverted);
    let merged: Vec<i64> = column(
        tx,
        "SELECT DISTINCT t.id FROM tasks t JOIN merges m ON m.task_id = t.id \
         WHERE t.plan_id = ?1 AND m.revert_commit = '' ORDER BY t.id",
        plan_id,
    )?;
    for task_id in merged {
        record_change(tx, task_id, "revert", &revert.branch, &text, actor, ts)?;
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
        column(tx, "SELECT id FROM tasks WHERE plan_id = ?1 AND plan_review = 0 ORDER BY plan_item, id", plan_id)?;
    for card in cards {
        let reference = load_task(tx, card)?.reference;
        let up = TaskUpdate { status: Some(Status::Backlog), comment: comment.clone(), ..Default::default() };
        update_task_tx(tx, actor, &reference, up)?;
    }
    // An approval before the revert does not merge the next code (P-84).
    tx.execute("DELETE FROM plan_merges WHERE plan_id = ?1", [plan_id])?;
    tx.execute("UPDATE plans SET auto_merge = '', auto_fixes = 0 WHERE id = ?1", [plan_id])?;
    service_plan_review::finish_plan_revert(tx, plan)?;
    if plan.archived {
        service_plan::set_archived(tx, plan, None)?;
    }
    Ok(())
}

fn check_revert(conn: &Connection, reference: &str) -> Result<(Task, CardRevert), Error> {
    let task = find_task(conn, reference)?;
    check_no_revert_card(conn, "card_id", task.id)?;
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
    check_no_revert_card(conn, "plan_id", id)?;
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
        revert_plan_tx(&tx, actor, &plan, &revert, reverted, comment)?;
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
        let task = revert_card_tx(&tx, actor, &task, &revert, reverted, comment)?;
        tx.commit()?;
        Ok(task)
    }

    /// Makes a card in `todo`, out of any plan, whose agent reverts and resolves the `conflicts`. The
    /// merge of that card saves the revert. Only a human can do it.
    pub fn create_revert_card(
        &mut self,
        actor: &Actor,
        of: &RevertSource,
        conflicts: &[String],
        reason: &str,
    ) -> Result<Task, Error> {
        if matches!(actor, Actor::Agent(_)) {
            return Err(Error::Forbidden("agents cannot revert".into()));
        }
        let reason = reason.trim();
        let tx = self.write()?;
        let (project, name, title, target, commits, merge_ids, plan_id, card_id) = match of {
            RevertSource::Card(reference) => {
                let (task, revert) = check_revert(&tx, reference)?;
                let commits = vec![revert.commit];
                let ids = vec![revert.merge_id];
                (task.project, task.reference, task.title, revert.target, commits, ids, None, Some(task.id))
            }
            RevertSource::Plan(id) => {
                let plan = service_plan::load_plan(&tx, *id)?;
                let revert = check_plan_revert(&tx, &plan)?;
                let title = plan.goal.lines().next().unwrap_or_default().to_string();
                let name = format!("plan #{id}");
                (plan.project, name, title, revert.target, revert.commits, revert.merge_ids, Some(*id), None)
            }
        };
        let new = NewTask {
            title: format!("Revert {name}: {}", title.chars().take(REVERT_TITLE_CHARS).collect::<String>()),
            description: revert_description(&target, &commits, conflicts, reason),
            ..Default::default()
        };
        check_new_task(&new)?;
        let task = create_task_tx(&tx, actor, &project, new)?;
        let ids = service_plan::json(&merge_ids)?;
        tx.execute(
            "INSERT INTO revert_cards (task_id, plan_id, card_id, merge_ids, target, reason) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![task.id, plan_id, card_id, ids, target, reason],
        )?;
        tx.commit()?;
        Ok(task)
    }

    /// The branch that a revert card must merge into. `None`: not a revert card.
    pub fn revert_target(&self, reference: &str) -> Result<Option<String>, Error> {
        revert_card_target(&self.conn, find_task(&self.conn, reference)?.id)
    }

    /// Renames the old branches after the merge of a revert card. The merge is saved, so an error is
    /// only a comment on the card.
    pub(super) fn set_aside_reverted(&mut self, task: &Task, aside: Option<SetAside>) -> Result<(), Error> {
        let Some(aside) = aside else { return Ok(()) };
        let Some(repo) = self.repo_path(&task.project)? else { return Ok(()) };
        for branch in &aside.branches {
            if let Err(e) = crate::revert::set_aside(&repo, branch, &aside.newest) {
                let tx = self.write()?;
                let text = format!("Kartaro did not rename the old branch: {e}");
                let actor = Actor::Agent("kartaro".into());
                service_comment::insert_comment(&tx, task.id, &actor, CommentKind::Note, &text, None, now())?;
                record(&tx, "task.updated", find_project(&tx, &task.project)?.id, Some(task.id))?;
                tx.commit()?;
            }
        }
        Ok(())
    }
}
