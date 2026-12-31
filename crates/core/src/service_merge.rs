//! The business rules of the merge of a card (P-34).
//! Doc: docs/business-rules/code/merge.md

use super::service_workflow::OPEN_PLAN_SQL;
use super::*;
use crate::forge::Delivery;
use crate::merge::{MergeCheck, MergeKind, MergePrefs, Merged};

/// A check command and its time limit.
pub type CheckCommand = (String, Duration);

/// The branch of a card or a plan and its folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardBranch {
    pub branch: String,
    pub folder: Option<PathBuf>,
}

/// A merged branch that the user wants to delete.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OldBranch {
    pub merge_id: i64,
    pub project: String,
    pub branch: String,
    pub commit: String,
}

/// The last merge of a finished card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardMerge {
    pub branch_commit: String,
    pub target: String,
    pub commit: String,
    /// The server made the merge (P-93).
    pub on_server: bool,
}

/// The result of an update of the branch of a plan from its base branch (P-152).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanUpdate {
    pub branch: String,
    pub base: String,
    /// The commit of the branch of the plan after the update. It does not change with a conflict.
    pub commit: String,
    pub new_commit: bool,
    /// The files with a conflict. Empty: the update succeeded.
    pub conflicts: Vec<String>,
}

/// An error when the code of the project goes to a git server: then the server merges (P-92).
pub(super) fn need_local(conn: &Connection, project_id: i64) -> Result<(), Error> {
    let forge = service_forge::load_forge(conn, project_id)?;
    if forge.delivery == Delivery::Request {
        let text = format!("this project merges with {}s on the git server", forge.short_name());
        return Err(Error::Invalid(text));
    }
    Ok(())
}

pub(super) fn check_merge(conn: &Connection, task: &Task) -> Result<(), Error> {
    if task.status != Status::Review {
        return Err(Error::Invalid(format!("{} is not in review", task.reference)));
    }
    check_free(conn, task)
}

/// An error when an agent works on the card, or when its code merges with its plan.
pub(super) fn check_free(conn: &Connection, task: &Task) -> Result<(), Error> {
    let active: bool = conn.query_row(
        &format!("SELECT EXISTS (SELECT 1 FROM runs WHERE task_id = ?1 AND state IN {ACTIVE_RUNS})"),
        [task.id],
        |r| r.get(0),
    )?;
    if active {
        return Err(Error::Invalid(format!("an agent still works on {}", task.reference)));
    }
    if let Some(id) = service_workflow::same_agent_plan(conn, task.id)?
        && plan_branch(conn, id)?.is_some()
    {
        return Err(Error::Invalid(format!("the code of {} merges with its plan", task.reference)));
    }
    Ok(())
}

/// The branch of a plan with one agent (P-73), or of a plan that shares one branch (P-152).
/// `None`: no card started in a worktree.
pub(super) fn plan_branch(conn: &Connection, plan_id: i64) -> Result<Option<CardBranch>, Error> {
    let shared: Option<String> = conn
        .prepare_cached(
            "SELECT p.key FROM plans l JOIN projects p ON p.id = l.project_id WHERE l.id = ?1 AND l.shared_branch = 1",
        )?
        .query_row([plan_id], |r| r.get(0))
        .optional()?;
    if let Some(key) = shared {
        let started: bool = conn
            .prepare_cached(
                "SELECT EXISTS (SELECT 1 FROM card_worktrees w JOIN tasks t ON t.id = w.task_id WHERE t.plan_id = ?1)",
            )?
            .query_row([plan_id], |r| r.get(0))?;
        if !started {
            return Ok(None);
        }
        return Ok(Some(CardBranch { branch: crate::worktree::branch(&format!("{key}-plan{plan_id}")), folder: None }));
    }
    let sql = "SELECT w.branch, w.folder FROM card_worktrees w JOIN tasks t ON t.id = w.task_id JOIN plans l ON l.id = t.plan_id \
               WHERE l.id = ?1 AND l.same_agent = 1 ORDER BY w.created_at DESC, w.run_id DESC LIMIT 1";
    let row = |r: &Row| Ok(CardBranch { branch: r.get(0)?, folder: r.get::<_, Option<String>>(1)?.map(PathBuf::from) });
    Ok(conn.prepare_cached(sql)?.query_row([plan_id], row).optional()?)
}

/// The branch of the plan of a card whose plan shares one branch (P-152). `None`: not such a plan.
pub(super) fn shared_plan_branch(conn: &Connection, task_id: i64) -> Result<Option<String>, Error> {
    let sql = "SELECT p.key || '-plan' || l.id FROM tasks t JOIN plans l ON l.id = t.plan_id \
               JOIN projects p ON p.id = l.project_id WHERE t.id = ?1 AND l.shared_branch = 1 AND t.plan_review = 0";
    let name: Option<String> = conn.prepare_cached(sql)?.query_row([task_id], |r| r.get(0)).optional()?;
    Ok(name.map(|name| crate::worktree::branch(&name)))
}

/// An error when a card with a fixed target (a revert card, a merge card or a card of a plan with one branch,
/// P-152) has another target, or a squash that it cannot have.
pub(super) fn check_shared_order(conn: &Connection, task: &Task, target: &str, kind: MergeKind) -> Result<(), Error> {
    if let Some(fixed) = service_merge_card::card_target(conn, task.id)? {
        let (reference, branch) = (&task.reference, &fixed.branch);
        if target != branch {
            let what = if fixed.merge_commit { "merges only" } else { "reverts code and merges" };
            return Err(Error::Invalid(format!("{reference} {what} into {branch}")));
        }
        if fixed.merge_commit && kind != MergeKind::Merge {
            return Err(Error::Invalid(format!("{reference} merges into {branch} with a merge commit")));
        }
    }
    let Some(branch) = shared_plan_branch(conn, task.id)? else { return Ok(()) };
    if target != branch {
        return Err(Error::Invalid(format!("{} merges into the branch of its plan: {branch}", task.reference)));
    }
    if kind != MergeKind::Merge {
        return Err(Error::Invalid(format!(
            "{} merges into the branch of its plan with a merge commit",
            task.reference
        )));
    }
    Ok(())
}

/// An error when a card of the plan is not finished or has an agent at work.
pub(super) fn check_plan_finished(conn: &Connection, plan_id: i64) -> Result<(), Error> {
    if service_plan_change::pending(conn, plan_id)? {
        return Err(Error::Invalid(format!("plan {plan_id} has a pending change proposal")));
    }
    let open: i64 = conn.query_row(
        "SELECT count(*) FROM tasks WHERE plan_id = ?1 AND plan_review = 0 AND status NOT IN ('done', 'archived')",
        [plan_id],
        |r| r.get(0),
    )?;
    if open > 0 {
        return Err(Error::Invalid(format!("plan {plan_id} has {open} cards that are not finished")));
    }
    let active: bool = conn.query_row(
        &format!(
            "SELECT EXISTS (SELECT 1 FROM runs r JOIN tasks t ON t.id = r.task_id \
             WHERE t.plan_id = ?1 AND t.plan_review = 0 AND r.state IN {ACTIVE_RUNS})"
        ),
        [plan_id],
        |r| r.get(0),
    )?;
    if active {
        return Err(Error::Invalid(format!("an agent still works on plan {plan_id}")));
    }
    Ok(())
}

/// Gives the branch of a plan that can merge: all its cards are finished and no agent works (P-73).
/// For a plan that shares one branch, all its cards with code in the last round must be in that branch.
pub(super) fn check_plan_merge(conn: &Connection, plan_id: i64) -> Result<CardBranch, Error> {
    check_plan_finished(conn, plan_id)?;
    let branch = plan_branch(conn, plan_id)?.ok_or_else(|| Error::Invalid(format!("plan {plan_id} has no branch")))?;
    let shared: bool = conn.query_row("SELECT shared_branch = 1 FROM plans WHERE id = ?1", [plan_id], |r| r.get(0))?;
    if shared {
        let sql = "SELECT p.key || '#' || t.number FROM tasks t JOIN projects p ON p.id = t.project_id \
                   WHERE t.plan_id = ?1 AND t.plan_review = 0 AND t.status = 'done' AND EXISTS (SELECT 1 FROM code_rounds r \
                   WHERE r.id = (SELECT MAX(x.id) FROM code_rounds x WHERE x.task_id = t.id) \
                   AND (r.branch IS NOT NULL OR EXISTS (SELECT 1 FROM card_worktrees w WHERE w.task_id = t.id)) \
                   AND EXISTS (SELECT 1 FROM code_commits c WHERE c.round_id = r.id) \
                   AND NOT EXISTS (SELECT 1 FROM merges m WHERE m.task_id = t.id AND m.target = ?2 \
                   AND m.revert_commit = '' AND m.created_at >= r.created_at)) ORDER BY t.id";
        let refs: Vec<String> = conn
            .prepare_cached(sql)?
            .query_map(params![plan_id, branch.branch], |r| r.get(0))?
            .collect::<Result<Vec<String>, _>>()?;
        if !refs.is_empty() {
            return Err(Error::Invalid(format!("the code of {} is not in the branch of the plan", refs.join(", "))));
        }
    }
    Ok(branch)
}

/// The branch of a plan that can merge and has no merge of the plan branch after the last change of its cards.
pub(super) fn open_plan_merge(conn: &Connection, plan: &crate::Plan) -> Result<Option<CardBranch>, Error> {
    if !plan.same_agent && !plan.shared_branch {
        return Ok(None);
    }
    let Some(branch) = plan_branch(conn, plan.id)? else { return Ok(None) };
    let merged: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM merges m JOIN tasks t ON t.id = m.task_id WHERE t.plan_id = ?1 \
         AND m.branch = ?2 AND m.revert_commit = '' \
         AND m.created_at >= (SELECT COALESCE(MAX(status_at), 0) FROM tasks WHERE plan_id = ?1 AND plan_review = 0 AND status = 'done'))",
        params![plan.id, branch.branch],
        |r| r.get(0),
    )?;
    if merged { Ok(None) } else { Ok(check_plan_merge(conn, plan.id).ok()) }
}

/// The cards that have code in the branch of a plan: a merge into the plan branch, or the card
/// worktree of a plan with one agent (P-73, P-152). Includes archived cards.
pub(super) fn plan_cards(conn: &Connection, plan_id: i64, branch: &str) -> Result<Vec<(i64, i64)>, Error> {
    let sql = "SELECT t.id, t.project_id FROM tasks t WHERE t.plan_id = ?1 AND t.plan_review = 0 \
               AND (EXISTS (SELECT 1 FROM merges m WHERE m.task_id = t.id AND m.target = ?2 AND m.revert_commit = '') \
               OR EXISTS (SELECT 1 FROM card_worktrees w WHERE w.task_id = t.id AND w.branch = ?2)) ORDER BY t.id";
    let mut stmt = conn.prepare_cached(sql)?;
    let rows = stmt.query_map(params![plan_id, branch], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<Result<Vec<(i64, i64)>, _>>()?)
}

/// Saves the merge of the branch of a card, in its history too. The caller commits.
pub(super) fn insert_merge(
    tx: &Transaction,
    task_id: i64,
    actor: &Actor,
    merged: &Merged,
    delete_branch: bool,
    ts: i64,
) -> Result<(), Error> {
    // The last choice for the branch replaces the choice of an older merge.
    tx.execute(
        "UPDATE merges SET delete_branch = 0 WHERE task_id = ?1 AND branch = ?2",
        params![task_id, merged.branch],
    )?;
    tx.execute(
        "INSERT INTO merges (task_id, branch, branch_commit, target, merge_commit, kind, delete_branch, created_at, check_result, queued, new_commit)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9,
           EXISTS (SELECT 1 FROM merge_queue WHERE task_id = ?1 AND working = 1), ?10)",
        params![
            task_id,
            merged.branch,
            merged.branch_commit,
            merged.target,
            merged.commit,
            merged.kind.as_str(),
            delete_branch,
            ts,
            merged.check.as_str(),
            merged.new_commit
        ],
    )?;
    let short = merged.commit.get(..7).unwrap_or(&merged.commit);
    let how = if merged.kind == MergeKind::Squash { "squash, " } else { "" };
    let check = match merged.check {
        MergeCheck::None => "",
        MergeCheck::Passed => ", check passed",
        MergeCheck::Failed => ", check failed",
    };
    let text = format!("{} ({how}{short}{check})", merged.target);
    record_change(tx, task_id, "merge", &merged.branch, &text, actor, ts)?;
    Ok(())
}

pub(super) fn save_prefs(tx: &Transaction, project_id: i64, merged: &Merged) -> Result<(), Error> {
    let prefs = MergePrefs { target: merged.target.clone() };
    let prefs = serde_json::to_string(&prefs).map_err(|e| Error::Invalid(e.to_string()))?;
    tx.execute("UPDATE projects SET merge_prefs = ?1 WHERE id = ?2", params![prefs, project_id])?;
    Ok(())
}

pub(super) fn card_branches(conn: &Connection, filter: &str) -> Result<HashMap<i64, CardBranch>, Error> {
    // The last worktree of a card replaces the older ones in the map.
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT t.id, w.branch, w.folder FROM tasks t JOIN card_worktrees w ON w.task_id = t.id \
         WHERE {filter} ORDER BY w.created_at, w.run_id"
    ))?;
    let rows = stmt.query_map([], |r| {
        let folder: Option<String> = r.get(2)?;
        Ok((r.get(0)?, CardBranch { branch: r.get(1)?, folder: folder.map(PathBuf::from) }))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

impl Service {
    /// The cards in review that have a branch of the workflow. The branch of a plan is not in the list:
    /// it merges when all its cards are finished (P-73).
    pub fn review_branches(&self) -> Result<HashMap<i64, CardBranch>, Error> {
        card_branches(
            &self.conn,
            "t.status = 'review' AND NOT EXISTS (SELECT 1 FROM plans l WHERE l.id = t.plan_id AND l.same_agent = 1)",
        )
    }

    /// The target of an automatic merge (P-84): `base`, or the current branch when it is empty. `base` comes
    /// from `card_base` or `plan_base`.
    pub(crate) fn automatic_target(&self, key: &str, base: String) -> Result<String, Error> {
        let repo = self.repo_path(key)?.ok_or_else(|| Error::Invalid("the repository folder does not exist".into()))?;
        Ok(if base.is_empty() { crate::merge::current_branch(&repo).unwrap_or_default() } else { base })
    }

    /// The branch of a plan with one agent, or why it cannot merge now (P-73).
    pub fn can_merge_plan(&self, plan_id: i64) -> Result<CardBranch, Error> {
        need_local(&self.conn, find_project(&self.conn, &self.plan(plan_id)?.project)?.id)?;
        check_plan_merge(&self.conn, plan_id)
    }

    /// `check_for_merge` of a plan: the commit comes from the last code round of all its cards.
    pub fn check_for_plan_merge(&self, plan_id: i64) -> Result<(Option<CheckList>, Option<String>), Error> {
        let project = find_project(&self.conn, &self.plan(plan_id)?.project)?;
        self.merge_checks(&project, "t.plan_id = ?1", plan_id)
    }

    /// The cards of a project that are not finished and have a branch, for the conflicts between them (P-59).
    pub(crate) fn open_branches(&self, key: &str) -> Result<Vec<(Task, CardBranch)>, Error> {
        let project = find_project(&self.conn, key)?.id;
        let filter = format!("t.status IN ('doing', 'awaiting_human', 'review') AND t.project_id = {project}");
        let mut list = Vec::new();
        for (id, branch) in card_branches(&self.conn, &filter)? {
            list.push((load_task(&self.conn, id)?, branch));
        }
        list.sort_by_key(|(t, _)| t.number);
        Ok(list)
    }

    /// An error when the card cannot merge now.
    pub fn can_merge(&self, reference: &str) -> Result<(), Error> {
        let task = find_task(&self.conn, reference)?;
        if shared_plan_branch(&self.conn, task.id)?.is_none() {
            need_local(&self.conn, task.project_id)?;
        }
        check_merge(&self.conn, &task)
    }

    /// The branch of the plan of a card when its plan shares one branch (P-152).
    pub fn shared_plan_branch_of(&self, reference: &str) -> Result<Option<String>, Error> {
        let task = find_task(&self.conn, reference)?;
        shared_plan_branch(&self.conn, task.id)
    }

    /// The check command of the project with its time limit, and the commit of the card that passed
    /// it on the way to review (P-42).
    pub fn check_for_merge(&self, reference: &str) -> Result<(Option<CheckList>, Option<String>), Error> {
        let task = find_task(&self.conn, reference)?;
        let project = find_project(&self.conn, &task.project)?;
        self.merge_checks(&project, "t.id = ?1", task.id)
    }

    fn merge_checks(
        &self,
        project: &Project,
        filter: &str,
        id: i64,
    ) -> Result<(Option<CheckList>, Option<String>), Error> {
        let check = (!project.checks.is_empty()).then(|| project.checks.clone());
        let passed = self.conn.query_row(
            &format!(
                "SELECT c.sha FROM code_commits c JOIN code_rounds r ON r.id = c.round_id \
                 WHERE r.id = (SELECT MAX(x.id) FROM code_rounds x JOIN tasks t ON t.id = x.task_id WHERE {filter}) \
                 AND r.check_secs IS NOT NULL ORDER BY c.ord DESC LIMIT 1"
            ),
            [id],
            |r| r.get(0),
        );
        Ok((check, passed.optional()?))
    }

    /// The last commit of the last code round: the code that the reviewer read. `None`: no such round.
    pub(super) fn round_commit(&self, filter: &str, id: i64) -> Result<Option<String>, Error> {
        let sql = format!(
            "SELECT c.sha FROM code_commits c WHERE c.round_id = (SELECT MAX(x.id) FROM code_rounds x \
             JOIN tasks t ON t.id = x.task_id WHERE {filter}) ORDER BY c.ord DESC LIMIT 1"
        );
        Ok(self.conn.query_row(&sql, [id], |r| r.get(0)).optional()?)
    }

    /// The last target of the project in the merge dialog.
    pub fn merge_prefs(&self, key: &str) -> Result<MergePrefs, Error> {
        let id = find_project(&self.conn, key)?.id;
        let text: String = self.conn.query_row("SELECT merge_prefs FROM projects WHERE id = ?1", [id], |r| r.get(0))?;
        Ok(serde_json::from_str(&text).unwrap_or_default())
    }

    /// Saves a merge and moves the card to `done`. Only a human can do it.
    pub fn finish_merge(
        &mut self,
        actor: &Actor,
        reference: &str,
        merged: &Merged,
        delete_branch: bool,
    ) -> Result<Task, Error> {
        if matches!(actor, Actor::Agent(_)) {
            return Err(Error::Forbidden("agents cannot merge a card".into()));
        }
        self.finish_approved_merge(actor, reference, merged, delete_branch)
    }

    /// `finish_merge` for the merge queue: `actor` approved the card, and can be the reviewer (P-84).
    pub(crate) fn finish_approved_merge(
        &mut self,
        actor: &Actor,
        reference: &str,
        merged: &Merged,
        delete_branch: bool,
    ) -> Result<Task, Error> {
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        check_merge(&tx, &task)?;
        check_shared_order(&tx, &task, &merged.target, merged.kind)?;
        let ts = now();
        insert_merge(&tx, task.id, actor, merged, delete_branch, ts)?;
        // A fixed target is not the last target of the project.
        if shared_plan_branch(&tx, task.id)?.is_none() && service_merge_card::card_target(&tx, task.id)?.is_none() {
            save_prefs(&tx, task.project_id, merged)?;
        }
        if let Actor::Agent(agent) = actor
            && let Some(plan) = service_workflow::shared_branch_plan(&tx, task.id)?
        {
            tx.execute("UPDATE plans SET auto_merge = ?1 WHERE id = ?2", params![agent, plan])?;
            tx.execute("DELETE FROM plan_merges WHERE plan_id = ?1", [plan])?;
        }
        let task = service_workflow::move_by_workflow(&tx, &task, Status::Done, actor)?;
        tx.execute("DELETE FROM merge_queue WHERE task_id = ?1", [task.id])?;
        if !task.plan_review && shared_plan_branch(&tx, task.id)?.is_some() {
            service_plan_review::card_merged(&tx, &task)?;
        }
        let aside = service_revert::apply_revert_card(&tx, &task, merged)?;
        tx.commit()?;
        self.set_aside_reverted(&task, aside)?;
        self.delete_merged_source(task.id)?;
        Ok(task)
    }

    /// Saves the merge of the branch of a plan, for each card that has code in it (P-73). Only a human can do it.
    pub fn finish_plan_merge(
        &mut self,
        actor: &Actor,
        plan_id: i64,
        merged: &Merged,
        delete_branch: bool,
    ) -> Result<(), Error> {
        if matches!(actor, Actor::Agent(_)) {
            return Err(Error::Forbidden("agents cannot merge a plan".into()));
        }
        self.finish_approved_plan_merge(actor, plan_id, merged, delete_branch)
    }

    /// Adds the work log entry of one check run of a merge to its card, or to each card of the plan
    /// (P-c162). All cards of the plan are in one transaction.
    pub fn record_merge_check(&mut self, of: RequestOf, outcome: &crate::check::CheckOutcome) -> Result<(), Error> {
        let tx = self.write()?;
        let cards = match of {
            RequestOf::Card(id) => {
                let task = load_task(&tx, id)?;
                vec![(task.id, task.project_id)]
            }
            RequestOf::Plan(id) => {
                let Some(branch) = plan_branch(&tx, id)? else { return Ok(()) };
                plan_cards(&tx, id, &branch.branch)?
            }
        };
        let text = service_check::failure_log(outcome);
        let ts = now();
        for (task_id, project_id) in cards {
            service_comment::insert_log(&tx, task_id, ("agent", "kartaro"), &text, ts)?;
            record(&tx, "task.log", project_id, Some(task_id))?;
        }
        tx.commit()?;
        Ok(())
    }

    /// `finish_plan_merge` for the merge queue (P-84).
    pub(crate) fn finish_approved_plan_merge(
        &mut self,
        actor: &Actor,
        plan_id: i64,
        merged: &Merged,
        delete_branch: bool,
    ) -> Result<(), Error> {
        let tx = self.write()?;
        check_plan_merge(&tx, plan_id)?;
        let ts = now();
        let cards = plan_cards(&tx, plan_id, &merged.branch)?;
        for (task_id, project_id) in &cards {
            insert_merge(&tx, *task_id, actor, merged, delete_branch, ts)?;
            record(&tx, "task.updated", *project_id, Some(*task_id))?;
        }
        // The target of one plan is not the last target of the project (P-d20261230).
        if let Some((_, project_id)) = cards.first()
            && service_plan::load_plan(&tx, plan_id)?.target_branch.is_empty()
        {
            save_prefs(&tx, *project_id, merged)?;
        }
        tx.execute("DELETE FROM plan_merges WHERE plan_id = ?1", [plan_id])?;
        tx.execute("UPDATE plans SET auto_merge = '', auto_fixes = 0 WHERE id = ?1", [plan_id])?;
        service_plan_review::finish_plan_merge(&tx, plan_id)?;
        tx.commit()?;
        Ok(())
    }

    /// The plan branch commit and id of the last plan merge of the plan of a card.
    pub(crate) fn last_plan_merge(&self, task_id: i64, branch: &str) -> Result<Option<(String, i64)>, Error> {
        let sql = "SELECT m.branch_commit, m.id FROM merges m JOIN tasks t ON t.id = m.task_id \
                   WHERE t.plan_id = (SELECT plan_id FROM tasks WHERE id = ?1) AND m.branch = ?2 \
                   AND m.revert_commit = '' ORDER BY m.id DESC LIMIT 1";
        Ok(self.conn.query_row(sql, params![task_id, branch], |r| Ok((r.get(0)?, r.get(1)?))).optional()?)
    }

    /// The branch commit and id of the last card merge into the branch of its plan.
    pub(crate) fn last_card_merge_into_plan(&self, task_id: i64, target: &str) -> Result<Option<(String, i64)>, Error> {
        let sql = "SELECT m.merge_commit, m.id FROM merges m JOIN tasks t ON t.id = m.task_id \
                   WHERE t.plan_id = (SELECT plan_id FROM tasks WHERE id = ?1) AND m.target = ?2 \
                   AND m.revert_commit = '' ORDER BY m.id DESC LIMIT 1";
        Ok(self.conn.query_row(sql, params![task_id, target], |r| Ok((r.get(0)?, r.get(1)?))).optional()?)
    }

    /// The branch commit of the last merge of a card into the branch of its plan.
    pub(crate) fn card_merge_commit(&self, task_id: i64, branch: &str, target: &str) -> Result<Option<String>, Error> {
        let sql = "SELECT m.branch_commit FROM merges m WHERE m.task_id = ?1 AND m.branch = ?2 \
                   AND m.target = ?3 AND m.revert_commit = '' ORDER BY m.id DESC LIMIT 1";
        Ok(self.conn.query_row(sql, params![task_id, branch, target], |r| r.get(0)).optional()?)
    }

    /// The last merge of a card that is not reverted.
    pub fn last_merge(&self, key: &str, number: i64) -> Result<Option<CardMerge>, Error> {
        let sql = "SELECT m.branch_commit, m.target, m.merge_commit, m.on_server FROM merges m JOIN tasks t ON t.id = m.task_id \
                   JOIN projects p ON p.id = t.project_id WHERE p.key = ?1 AND t.number = ?2 AND m.revert_commit = '' \
                   ORDER BY m.id DESC LIMIT 1";
        let mut stmt = self.conn.prepare_cached(sql)?;
        let row = |r: &Row| {
            Ok(CardMerge { branch_commit: r.get(0)?, target: r.get(1)?, commit: r.get(2)?, on_server: r.get(3)? })
        };
        Ok(stmt.query_row(params![key, number], row).optional()?)
    }

    /// The branches of the finished cards that the user wants to delete.
    pub fn old_branches(&self) -> Result<Vec<OldBranch>, Error> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT m.id, p.key, m.branch, m.branch_commit FROM merges m JOIN tasks t ON t.id = m.task_id \
             JOIN projects p ON p.id = t.project_id WHERE m.delete_branch = 1 AND t.status IN ('done', 'archived') \
             AND NOT EXISTS (SELECT 1 FROM runs r WHERE r.task_id = t.id AND r.state IN {ACTIVE_RUNS}) \
             AND NOT {OPEN_PLAN_SQL} AND NOT EXISTS (SELECT 1 FROM plans l JOIN projects pp ON pp.id = l.project_id \
             WHERE l.id = t.plan_id AND l.shared_branch = 1 AND m.branch = 'kartaro/' || pp.key || '-plan' || l.id \
             AND (EXISTS (SELECT 1 FROM tasks o WHERE o.plan_id = l.id AND o.status NOT IN ('done', 'archived')) \
             OR EXISTS (SELECT 1 FROM runs x JOIN tasks o ON o.id = x.task_id WHERE o.plan_id = l.id \
             AND x.state IN {ACTIVE_RUNS}) OR EXISTS (SELECT 1 FROM merges c JOIN tasks o ON o.id = c.task_id \
             WHERE o.plan_id = l.id AND c.target = m.branch AND c.revert_commit = '' AND c.created_at > m.created_at)))"
        ))?;
        let rows = stmt.query_map([], |r| {
            Ok(OldBranch { merge_id: r.get(0)?, project: r.get(1)?, branch: r.get(2)?, commit: r.get(3)? })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The dispatcher looked at the branch one time: it is deleted, or it has new commits and stays.
    pub fn close_old_branch(&mut self, merge_id: i64) -> Result<(), Error> {
        let tx = self.write()?;
        let (task_id, project_id): (i64, i64) = tx.query_row(
            "SELECT t.id, t.project_id FROM merges m JOIN tasks t ON t.id = m.task_id WHERE m.id = ?1",
            [merge_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        tx.execute("UPDATE merges SET delete_branch = 0 WHERE id = ?1", [merge_id])?;
        record(&tx, "task.updated", project_id, Some(task_id))?;
        tx.commit()?;
        Ok(())
    }
    /// Updates the branch of a plan with many agents from its base branch (P-152, P-149). Only a human
    /// can call it. A conflict keeps the branch as it was and returns the files.
    pub fn update_plan_branch(&mut self, actor: &Actor, plan_id: i64) -> Result<PlanUpdate, Error> {
        if matches!(actor, Actor::Agent(_)) {
            return Err(Error::Forbidden("agents cannot update the plan branch".into()));
        }
        self.update_plan_branch_inner(plan_id, true)?
            .ok_or_else(|| Error::Invalid(format!("plan {plan_id} has no branch")))
    }

    /// Updates the branch of the plan of a card when the dispatcher found `merge <base> into <plan> first`.
    /// A busy merge queue makes the card wait: the function returns `None` (P-152).
    pub(crate) fn update_plan_branch_auto_for_task(&mut self, task_id: i64) -> Result<Option<PlanUpdate>, Error> {
        let Some(plan_id) = service_workflow::shared_branch_plan(&self.conn, task_id)? else { return Ok(None) };
        self.update_plan_branch_inner(plan_id, false)
    }

    /// The files of the conflict saved in the plan, when the base and plan branch commits are the same.
    pub(crate) fn plan_conflict_files(
        &self,
        task_id: i64,
        repo: &Path,
        base: &str,
        branch: &str,
    ) -> Result<Option<Vec<String>>, Error> {
        let Some(plan_id) = service_workflow::shared_branch_plan(&self.conn, task_id)? else { return Ok(None) };
        let saved = load_plan_conflict(&self.conn, plan_id)?;
        if saved.files.is_empty() || saved.base.is_empty() || saved.branch.is_empty() {
            return Ok(None);
        }
        let Some(base_commit) = crate::worktree::base_commit(repo, base) else { return Ok(None) };
        let Some(branch_commit) = crate::merge::branch_commit(repo, branch) else { return Ok(None) };
        if saved.base == base_commit && saved.branch == branch_commit { Ok(Some(saved.files)) } else { Ok(None) }
    }

    #[allow(clippy::too_many_lines)]
    fn update_plan_branch_inner(&mut self, plan_id: i64, human: bool) -> Result<Option<PlanUpdate>, Error> {
        let plan = self.plan(plan_id)?;
        let project = find_project(&self.conn, &plan.project)?;
        let branch = if plan.shared_branch { plan_branch(&self.conn, plan_id)?.map(|b| b.branch) } else { None };
        let Some(branch) = branch else {
            return if human { Err(Error::Invalid(format!("plan {plan_id} has no branch"))) } else { Ok(None) };
        };
        let Some(repo) = self.repo_path(&project.key)? else {
            return if human { Err(Error::Invalid("the repository folder does not exist".into())) } else { Ok(None) };
        };
        let configured = self.plan_base(plan_id)?;
        let empty = configured.is_empty();
        let base = if empty { crate::merge::current_branch(&repo).unwrap_or_default() } else { configured };
        let missing_base = || {
            if base.is_empty() {
                "the base branch does not exist".to_string()
            } else {
                format!("the base branch {base} does not exist")
            }
        };
        if crate::merge::branch_commit(&repo, &branch).is_none() {
            return if human { Err(Error::Invalid(format!("plan {plan_id} has no branch"))) } else { Ok(None) };
        }
        if human && crate::worktree::base_commit(&repo, &base).is_none() {
            return Err(Error::Invalid(missing_base()));
        }
        let io = |e: std::io::Error| Error::Invalid(format!("cannot update the plan branch: {e}"));
        let runs = crate::dispatch::runs_dir(self.home());
        std::fs::create_dir_all(&runs).map_err(io)?;
        let lock = crate::dispatch::lock_file(&runs, &crate::dispatch::merge_stem(&project.key)).map_err(io)?;
        if lock.try_lock().is_err() {
            return if human {
                Err(Error::Invalid(format!("a merge of {} works already", project.key)))
            } else {
                Ok(None)
            };
        }
        let Some(base_commit) = crate::worktree::base_commit(&repo, &base) else {
            return if human { Err(Error::Invalid(missing_base())) } else { Ok(None) };
        };
        let Some(tip) = crate::merge::branch_commit(&repo, &branch) else {
            return if human { Err(Error::Invalid(format!("plan {plan_id} has no branch"))) } else { Ok(None) };
        };
        let base_name = if empty { "the base branch" } else { base.as_str() };
        if human && crate::merge::is_ancestor(&repo, &tip, &base_commit) {
            let text = format!("the branch {branch} is already in {base_name}");
            return Err(Error::Invalid(text));
        }
        let saved = load_plan_conflict(&self.conn, plan_id)?;
        if !saved.files.is_empty() && saved.base == base_commit && saved.branch == tip {
            return Ok(Some(PlanUpdate { branch, base, commit: tip, new_commit: false, conflicts: saved.files }));
        }
        let preview = crate::merge::preview(&repo, &base, &branch)?;
        if preview.merged {
            if human {
                let text = format!("the branch {branch} already has the code of {base_name}");
                return Err(Error::Invalid(text));
            }
            if crate::merge::is_ancestor(&repo, &base_commit, &tip) {
                if !saved.files.is_empty() || !saved.base.is_empty() || !saved.branch.is_empty() {
                    self.save_plan_conflict(plan_id, project.id, "", "", &[])?;
                }
                return Ok(None);
            }
            let message = format!("merge {base} into {branch}");
            let merged = crate::merge::merge_with_commit(&repo, &base, &branch, &message)?;
            self.save_plan_conflict(plan_id, project.id, "", "", &[])?;
            return Ok(Some(PlanUpdate {
                branch,
                base,
                commit: merged.commit,
                new_commit: merged.new_commit,
                conflicts: Vec::new(),
            }));
        }
        if !preview.conflicts.is_empty() {
            let mut conflicts = preview.conflicts;
            conflicts.sort();
            conflicts.dedup();
            self.save_plan_conflict(plan_id, project.id, &base_commit, &tip, &conflicts)?;
            return Ok(Some(PlanUpdate { branch, base, commit: tip, new_commit: false, conflicts }));
        }
        let message = format!("merge {base} into {branch}");
        let merged = crate::merge::merge(&repo, &base, &branch, MergeKind::Merge, &message)?;
        self.save_plan_conflict(plan_id, project.id, "", "", &[])?;
        Ok(Some(PlanUpdate {
            branch,
            base,
            commit: merged.commit,
            new_commit: merged.new_commit,
            conflicts: Vec::new(),
        }))
    }

    fn save_plan_conflict(
        &mut self,
        plan_id: i64,
        project_id: i64,
        base: &str,
        branch: &str,
        files: &[String],
    ) -> Result<(), Error> {
        let text = if files.is_empty() {
            String::new()
        } else {
            serde_json::to_string(files).map_err(|e| Error::Invalid(e.to_string()))?
        };
        let tx = self.write()?;
        tx.execute(
            "UPDATE plans SET conflict_base = ?1, conflict_branch = ?2, conflict_files = ?3 WHERE id = ?4",
            params![base, branch, text, plan_id],
        )?;
        record(&tx, "plan.changed", project_id, None)?;
        tx.commit()?;
        Ok(())
    }
}

struct PlanConflict {
    base: String,
    branch: String,
    files: Vec<String>,
}

fn load_plan_conflict(conn: &Connection, plan_id: i64) -> Result<PlanConflict, Error> {
    let (base, branch, text): (String, String, String) = conn.query_row(
        "SELECT conflict_base, conflict_branch, conflict_files FROM plans WHERE id = ?1",
        [plan_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let files = if text.is_empty() { Vec::new() } else { serde_json::from_str(&text).unwrap_or_default() };
    Ok(PlanConflict { base, branch, files })
}
