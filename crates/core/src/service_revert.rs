//! The business rules of the revert of a merged card (P-77).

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
    if shared {
        let text = format!("the merge of {} also has other cards of its plan; revert it with git", task.reference);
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

impl Service {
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
        let short = reverted.commit.get(..7).unwrap_or(&reverted.commit);
        let text = format!("{} ({short})", reverted.target);
        record_change(&tx, task.id, "revert", &revert.branch, &text, actor, ts)?;
        let comment = comment.filter(|c| !c.trim().is_empty());
        let up = TaskUpdate { status: Some(Status::Backlog), comment, ..Default::default() };
        let task = update_task_tx(&tx, actor, reference, up)?;
        tx.commit()?;
        Ok(task)
    }
}
