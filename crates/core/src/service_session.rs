//! The saved conversations of the agents (P-39).

use super::*;
use crate::session::{AgentSession, SessionOwner};

const SESSION_COLUMNS: &str = "s.id, s.run_id, s.plan_id, s.agent, s.session, s.folder, s.created_at, s.started_at \
     FROM agent_sessions s";

fn session_row(r: &Row) -> rusqlite::Result<AgentSession> {
    let owner = match r.get(1)? {
        Some(run) => SessionOwner::Run(run),
        None => SessionOwner::Plan(r.get(2)?),
    };
    Ok(AgentSession {
        id: r.get(0)?,
        owner,
        agent: r.get(3)?,
        session: r.get(4)?,
        folder: PathBuf::from(r.get::<_, String>(5)?),
        created_at: r.get(6)?,
        started_at: r.get(7)?,
    })
}

/// The column of the owner and its ID.
fn owner_key(owner: SessionOwner) -> (&'static str, i64) {
    match owner {
        SessionOwner::Run(id) => ("run_id", id),
        SessionOwner::Plan(id) => ("plan_id", id),
    }
}

fn record_session(tx: &Transaction, id: i64) -> Result<(), Error> {
    let (project, task): (i64, Option<i64>) = tx.query_row(
        "SELECT COALESCE(t.project_id, l.project_id), t.id FROM agent_sessions s \
         LEFT JOIN runs r ON r.id = s.run_id LEFT JOIN tasks t ON t.id = r.task_id \
         LEFT JOIN plans l ON l.id = s.plan_id WHERE s.id = ?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    record(tx, "session.changed", project, task)
}

/// The next start of `owner` makes a new conversation.
pub(super) fn close_sessions(tx: &Transaction, owner: SessionOwner) -> Result<(), Error> {
    let (column, id) = owner_key(owner);
    tx.execute(&format!("UPDATE agent_sessions SET closed = 1 WHERE {column} = ?1"), [id])?;
    Ok(())
}

impl Service {
    /// The conversation that `owner` can continue. `session` can be empty.
    pub fn last_session(&self, owner: SessionOwner) -> Result<Option<AgentSession>, Error> {
        let (column, id) = owner_key(owner);
        let sql = format!("SELECT {SESSION_COLUMNS} WHERE s.{column} = ?1 AND s.closed = 0 ORDER BY s.id DESC LIMIT 1");
        Ok(self.conn.query_row(&sql, [id], session_row).optional()?)
    }

    /// Saves a new conversation. The older ones of `owner` do not continue anymore.
    pub(crate) fn open_session(
        &mut self,
        owner: SessionOwner,
        agent: &str,
        session: &str,
        folder: &Path,
    ) -> Result<(), Error> {
        let tx = self.write()?;
        close_sessions(&tx, owner)?;
        let (column, id) = owner_key(owner);
        tx.execute(
            &format!(
                "INSERT INTO agent_sessions ({column}, agent, session, folder, created_at, started_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?5)"
            ),
            params![id, agent, session, folder.to_string_lossy(), now()],
        )?;
        record_session(&tx, tx.last_insert_rowid())?;
        tx.commit()?;
        Ok(())
    }

    /// The agent starts again in the same conversation.
    pub(crate) fn resume_session(&mut self, id: i64) -> Result<(), Error> {
        let tx = self.write()?;
        tx.execute("UPDATE agent_sessions SET started_at = ?1, ended_at = NULL WHERE id = ?2", [now(), id])?;
        record_session(&tx, id)?;
        tx.commit()?;
        Ok(())
    }

    /// Saves the end of the process and the ID of the conversation.
    pub(crate) fn end_session(&mut self, id: i64, session: &str) -> Result<(), Error> {
        let tx = self.write()?;
        tx.execute(
            "UPDATE agent_sessions SET session = ?1, ended_at = ?2 WHERE id = ?3 AND ended_at IS NULL",
            params![session, now(), id],
        )?;
        record_session(&tx, id)?;
        tx.commit()?;
        Ok(())
    }

    /// The IDs of the conversations of `agent` that have an owner already.
    pub(crate) fn known_sessions(&self, agent: &str) -> Result<Vec<String>, Error> {
        let mut stmt = self.conn.prepare("SELECT session FROM agent_sessions WHERE agent = ?1 AND session <> ''")?;
        Ok(stmt.query_map([agent], |r| r.get(0))?.collect::<Result<_, _>>()?)
    }

    /// The conversations with no saved end. A run that starts or runs is not in the list. The
    /// caller checks that the process ended.
    pub fn unfinished_sessions(&self) -> Result<Vec<AgentSession>, Error> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {SESSION_COLUMNS} LEFT JOIN runs r ON r.id = s.run_id WHERE s.ended_at IS NULL \
             AND COALESCE(r.state, '') NOT IN ('starting', 'running')"
        ))?;
        Ok(stmt.query_map([], session_row)?.collect::<Result<_, _>>()?)
    }
}
