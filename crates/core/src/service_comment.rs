//! The comments and the work log of the tasks.
//! Doc: docs/business-rules.md

use super::*;

pub(super) fn check_comment(body: &str) -> Result<(), Error> {
    if body.trim().is_empty() {
        return Err(Error::Invalid("comment cannot be empty".into()));
    }
    if body.len() > MAX_TEXT_BYTES {
        return Err(Error::Invalid("comment is longer than 16 KiB".into()));
    }
    Ok(())
}

pub(super) fn load_logs(conn: &Connection, task_id: i64) -> Result<Vec<WorkLogEntry>, Error> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, author_kind, author, body, created_at FROM work_log WHERE task_id = ?1 ORDER BY id",
    )?;
    let rows = stmt.query_map([task_id], |r| {
        Ok(WorkLogEntry {
            id: r.get(0)?,
            author_kind: r.get(1)?,
            author: r.get(2)?,
            body: r.get(3)?,
            created_at: r.get(4)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

impl Service {
    /// The ID of the last comment of the card before `time`. 0 when there is none.
    pub fn last_comment_before(&self, task_id: i64, time: i64) -> Result<i64, Error> {
        let sql = "SELECT COALESCE(MAX(id), 0) FROM comments WHERE task_id = ?1 AND created_at < ?2";
        Ok(self.conn.query_row(sql, params![task_id, time], |r| r.get(0))?)
    }
}

/// The columns and the tables that `comment_row` reads. The task ID is the column 14.
pub(super) const COMMENT_COLUMNS: &str = "c.id, c.author, c.author_kind, c.kind, c.body, c.data, c.created_at, c.edited_at, \
     c.round_id, c.path, c.line, c.side, c.code, r.round, c.task_id, c.start_line, c.start_side, c.resolved_by, c.resolved_at \
     FROM comments c LEFT JOIN code_rounds r ON r.id = c.round_id";

pub(super) fn comment_row(r: &Row) -> rusqlite::Result<Comment> {
    let kind = CommentKind::parse(&r.get::<_, String>(3)?);
    let data: Option<String> = r.get(5)?;
    let data = data.as_deref().unwrap_or("[]");
    let (questions, answers, severity) = match kind {
        CommentKind::Question => (serde_json::from_str(data).unwrap_or_default(), Vec::new(), None),
        CommentKind::Answer => (Vec::new(), serde_json::from_str(data).unwrap_or_default(), None),
        CommentKind::Note => {
            let severity = serde_json::from_str::<serde_json::Value>(data)
                .ok()
                .and_then(|v| v.get("severity").and_then(|s| s.as_str()).and_then(Severity::parse));
            (Vec::new(), Vec::new(), severity)
        }
    };
    Ok(Comment {
        id: r.get(0)?,
        author: r.get(1)?,
        author_kind: r.get(2)?,
        kind,
        body: r.get(4)?,
        questions,
        answers,
        created_at: r.get(6)?,
        edited_at: r.get(7)?,
        note: match (r.get::<_, Option<i64>>(8)?, r.get::<_, Option<String>>(9)?) {
            (Some(round_id), Some(path)) => {
                let line: u32 = r.get(10)?;
                let side = Side::parse(&r.get::<_, String>(11)?);
                Some(LineRef {
                    round_id,
                    round: r.get::<_, Option<i64>>(13)?.unwrap_or(0),
                    path,
                    start: r.get::<_, Option<u32>>(15)?.unwrap_or(line),
                    start_side: r.get::<_, Option<String>>(16)?.map_or(side, |s| Side::parse(&s)),
                    line,
                    side,
                    code: r.get::<_, Option<String>>(12)?.unwrap_or_default(),
                })
            }
            _ => None,
        },
        resolved: r.get::<_, Option<String>>(17)?.zip(r.get(18)?),
        severity,
    })
}

pub(super) fn load_comments(conn: &Connection, task_id: i64) -> Result<Vec<Comment>, Error> {
    let mut stmt = conn.prepare_cached(&format!("SELECT {COMMENT_COLUMNS} WHERE c.task_id = ?1 ORDER BY c.id"))?;
    let rows = stmt.query_map([task_id], comment_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub(super) fn find_comment(conn: &Connection, task_id: i64, comment_id: i64) -> Result<Comment, Error> {
    load_comments(conn, task_id)?
        .into_iter()
        .find(|c| c.id == comment_id)
        .ok_or_else(|| Error::NotFound(format!("no comment {comment_id}")))
}

/// A human changes any `note` comment. An agent changes only its own `note` comments.
pub(super) fn check_comment_change(actor: &Actor, c: &Comment) -> Result<(), Error> {
    if c.kind != CommentKind::Note {
        return Err(Error::Invalid("question and answer comments cannot be changed".into()));
    }
    match actor {
        Actor::Human => Ok(()),
        Actor::Agent(name) if c.author_kind == "agent" && c.author == *name => Ok(()),
        Actor::Agent(_) => Err(Error::Forbidden(format!("comment {} belongs to {}", c.id, c.author))),
    }
}

pub(super) fn insert_comment(
    tx: &Transaction,
    task_id: i64,
    actor: &Actor,
    kind: CommentKind,
    body: &str,
    data: Option<String>,
    ts: i64,
) -> Result<(), Error> {
    tx.execute(
        "INSERT INTO comments (task_id, author_kind, author, kind, body, data, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![task_id, actor.kind(), actor.name(), kind.as_str(), body, data, ts],
    )?;
    Ok(())
}

/// Writes one line of the work log and gives its ID. The caller records the event.
pub(super) fn insert_log(
    tx: &Transaction,
    task_id: i64,
    (kind, author): (&str, &str),
    body: &str,
    ts: i64,
) -> Result<i64, Error> {
    tx.execute(
        "INSERT INTO work_log (task_id, author_kind, author, body, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![task_id, kind, author, body, ts],
    )?;
    Ok(tx.last_insert_rowid())
}

impl Service {
    /// The work log of the task `task_id`, oldest first.
    pub fn logs(&self, task_id: i64) -> Result<Vec<WorkLogEntry>, Error> {
        load_logs(&self.conn, task_id)
    }

    /// Changes the text of a `note` comment and sets `edited_at`.
    /// A human changes any note comment. An agent changes only its own note comments.
    // `question` and `answer` comments do not change (A-13).
    pub fn update_comment(
        &mut self,
        actor: &Actor,
        reference: &str,
        comment_id: i64,
        body: &str,
    ) -> Result<Comment, Error> {
        actor.check()?;
        check_comment(body)?;
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        let comment = find_comment(&tx, task.id, comment_id)?;
        check_comment_change(actor, &comment)?;
        tx.execute("UPDATE comments SET body = ?1, edited_at = ?2 WHERE id = ?3", params![body, now(), comment.id])?;
        record(&tx, "comment.updated", task.project_id, Some(task.id))?;
        let updated = find_comment(&tx, task.id, comment.id)?;
        tx.commit()?;
        Ok(updated)
    }

    /// Deletes a `note` comment.
    /// A human deletes any note comment. An agent deletes only its own note comments.
    pub fn delete_comment(&mut self, actor: &Actor, reference: &str, comment_id: i64) -> Result<(), Error> {
        actor.check()?;
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        let comment = find_comment(&tx, task.id, comment_id)?;
        check_comment_change(actor, &comment)?;
        tx.execute("DELETE FROM comments WHERE id = ?1", [comment.id])?;
        record(&tx, "comment.deleted", task.project_id, Some(task.id))?;
        tx.commit()?;
        Ok(())
    }

    /// Adds a line to the work log of a task. The log is append-only.
    /// A line of the owner agent renews the lease.
    pub fn add_log(&mut self, actor: &Actor, reference: &str, body: &str) -> Result<WorkLogEntry, Error> {
        actor.check()?;
        check_comment(body)?;
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        let ts = now();
        let (author_kind, author) = match actor {
            Actor::Human => (HUMAN, HUMAN),
            Actor::Agent(name) => ("agent", name.as_str()),
        };
        let id = insert_log(&tx, task.id, (author_kind, author), body, ts)?;
        if let Actor::Agent(me) = actor
            && task.owner.as_deref() == Some(me.as_str())
        {
            tx.execute("UPDATE tasks SET lease_at = ?1 WHERE id = ?2", params![ts, task.id])?;
        }
        record(&tx, "task.log", task.project_id, Some(task.id))?;
        tx.commit()?;
        Ok(WorkLogEntry {
            id,
            author_kind: author_kind.into(),
            author: author.into(),
            body: body.into(),
            created_at: ts,
        })
    }
}
