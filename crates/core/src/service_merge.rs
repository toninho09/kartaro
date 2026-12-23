//! The business rules of the merge of a card (P-34).

use super::*;
use crate::merge::{MergeCheck, MergeKind, MergePrefs, Merged};

/// A check command and its time limit.
pub type CheckCommand = (String, Duration);

/// The branch of a card and its folder.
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
}

pub(super) fn check_merge(conn: &Connection, task: &Task) -> Result<(), Error> {
    if task.status != Status::Review {
        return Err(Error::Invalid(format!("{} is not in review", task.reference)));
    }
    let active: bool = conn.query_row(
        &format!("SELECT EXISTS (SELECT 1 FROM runs WHERE task_id = ?1 AND state IN {ACTIVE_RUNS})"),
        [task.id],
        |r| r.get(0),
    )?;
    if active {
        return Err(Error::Invalid(format!("an agent still works on {}", task.reference)));
    }
    Ok(())
}

pub(super) fn card_branches(conn: &Connection, filter: &str) -> Result<HashMap<i64, CardBranch>, Error> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT t.id, r.branch, r.folder FROM tasks t JOIN runs r ON r.id = \
         (SELECT MAX(id) FROM runs WHERE task_id = t.id AND branch IS NOT NULL) WHERE {filter}"
    ))?;
    let rows = stmt.query_map([], |r| {
        let folder: Option<String> = r.get(2)?;
        Ok((r.get(0)?, CardBranch { branch: r.get(1)?, folder: folder.map(PathBuf::from) }))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

impl Service {
    /// The cards in review that have a branch of the workflow.
    pub fn review_branches(&self) -> Result<HashMap<i64, CardBranch>, Error> {
        card_branches(&self.conn, "t.status = 'review'")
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
        check_merge(&self.conn, &find_task(&self.conn, reference)?)
    }

    /// The check command of the project with its time limit, and the commit of the card that passed
    /// it on the way to review (P-42).
    pub fn check_for_merge(&self, reference: &str) -> Result<(Option<CheckCommand>, Option<String>), Error> {
        let task = find_task(&self.conn, reference)?;
        let project = find_project(&self.conn, &task.project)?;
        let limit = Duration::from_secs(project.check_timeout_s.max(1) as u64);
        let check = Some(project.check_command).filter(|c| !c.is_empty()).map(|c| (c, limit));
        let passed = self.conn.query_row(
            "SELECT c.sha FROM code_commits c JOIN code_rounds r ON r.id = c.round_id \
             WHERE r.id = (SELECT id FROM code_rounds WHERE task_id = ?1 ORDER BY round DESC LIMIT 1) \
             AND r.check_secs IS NOT NULL ORDER BY c.ord DESC LIMIT 1",
            [task.id],
            |r| r.get(0),
        );
        Ok((check, passed.optional()?))
    }

    /// The last choice of the project in the merge dialog.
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
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        check_merge(&tx, &task)?;
        let ts = now();
        // The last choice for the branch replaces the choice of an older merge.
        tx.execute(
            "UPDATE merges SET delete_branch = 0 WHERE task_id = ?1 AND branch = ?2",
            params![task.id, merged.branch],
        )?;
        tx.execute(
            "INSERT INTO merges (task_id, branch, branch_commit, target, merge_commit, kind, delete_branch, created_at, check_result, queued)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9,
               EXISTS (SELECT 1 FROM merge_queue WHERE task_id = ?1 AND working = 1))",
            params![
                task.id,
                merged.branch,
                merged.branch_commit,
                merged.target,
                merged.commit,
                merged.kind.as_str(),
                delete_branch,
                ts,
                merged.check.as_str()
            ],
        )?;
        let prefs = MergePrefs { target: merged.target.clone(), kind: merged.kind };
        let prefs = serde_json::to_string(&prefs).map_err(|e| Error::Invalid(e.to_string()))?;
        tx.execute("UPDATE projects SET merge_prefs = ?1 WHERE id = ?2", params![prefs, task.project_id])?;
        let short = merged.commit.get(..7).unwrap_or(&merged.commit);
        let how = if merged.kind == MergeKind::Squash { "squash, " } else { "" };
        let check = match merged.check {
            MergeCheck::None => "",
            MergeCheck::Passed => ", check passed",
            MergeCheck::Failed => ", check failed",
        };
        let text = format!("{} ({how}{short}{check})", merged.target);
        record_change(&tx, task.id, "merge", &merged.branch, &text, actor, ts)?;
        let up = TaskUpdate { status: Some(Status::Done), ..Default::default() };
        let task = update_task_tx(&tx, actor, reference, up)?;
        tx.execute("DELETE FROM merge_queue WHERE task_id = ?1", [task.id])?;
        tx.commit()?;
        Ok(task)
    }

    /// The last merge of a card.
    pub fn last_merge(&self, key: &str, number: i64) -> Result<Option<CardMerge>, Error> {
        let sql = "SELECT m.branch_commit, m.target, m.merge_commit FROM merges m JOIN tasks t ON t.id = m.task_id \
                   JOIN projects p ON p.id = t.project_id WHERE p.key = ?1 AND t.number = ?2 ORDER BY m.id DESC LIMIT 1";
        let mut stmt = self.conn.prepare_cached(sql)?;
        let row = |r: &Row| Ok(CardMerge { branch_commit: r.get(0)?, target: r.get(1)?, commit: r.get(2)? });
        Ok(stmt.query_row(params![key, number], row).optional()?)
    }

    /// The branches of the finished cards that the user wants to delete.
    pub fn old_branches(&self) -> Result<Vec<OldBranch>, Error> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT m.id, p.key, m.branch, m.branch_commit FROM merges m JOIN tasks t ON t.id = m.task_id \
             JOIN projects p ON p.id = t.project_id WHERE m.delete_branch = 1 AND t.status IN ('done', 'archived') \
             AND NOT EXISTS (SELECT 1 FROM runs r WHERE r.task_id = t.id AND r.state IN {ACTIVE_RUNS})"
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
}
