//! The saved conversations of the agents (P-39).

use super::*;
use crate::session::{AgentSession, SessionOwner};
use crate::usage::{AgentUsage, Spent, Usage};

const SESSION_COLUMNS: &str = "s.id, s.run_id, s.plan_id, s.agent, s.session, s.folder, s.created_at, s.started_at, s.task_id, s.ended_at IS NULL \
     FROM agent_sessions s";

const SPENT_COLUMNS: &str = "SUM(s.work_secs), COALESCE(SUM(s.input), 0), COALESCE(SUM(s.output), 0), \
     COALESCE(SUM(s.cache_read), 0), COALESCE(SUM(s.cache_write), 0), SUM(s.cost), \
     COUNT(*), COUNT(s.input), COUNT(s.cost)";

fn spent_row(r: &Row) -> rusqlite::Result<Spent> {
    Ok(Spent {
        secs: r.get(0)?,
        input: r.get(1)?,
        output: r.get(2)?,
        cache_read: r.get(3)?,
        cache_write: r.get(4)?,
        cost: r.get(5)?,
        sessions: r.get(6)?,
        with_tokens: r.get(7)?,
        with_cost: r.get(8)?,
    })
}

fn session_row(r: &Row) -> rusqlite::Result<AgentSession> {
    let owner = match (r.get(1)?, r.get(2)?) {
        (Some(run), _) => SessionOwner::Run(run),
        (_, Some(plan)) => SessionOwner::Plan(plan),
        _ => SessionOwner::Task(r.get(8)?),
    };
    Ok(AgentSession {
        id: r.get(0)?,
        owner,
        agent: r.get(3)?,
        session: r.get(4)?,
        folder: PathBuf::from(r.get::<_, String>(5)?),
        created_at: r.get(6)?,
        started_at: r.get(7)?,
        running: r.get(9)?,
    })
}

/// The column of the owner and its ID.
fn owner_key(owner: SessionOwner) -> (&'static str, i64) {
    match owner {
        SessionOwner::Run(id) => ("run_id", id),
        SessionOwner::Plan(id) => ("plan_id", id),
        SessionOwner::Task(id) => ("task_id", id),
    }
}

fn record_session(tx: &Transaction, id: i64) -> Result<(), Error> {
    let (project, task): (i64, Option<i64>) = tx.query_row(
        "SELECT COALESCE(t.project_id, l.project_id), t.id FROM agent_sessions s \
         LEFT JOIN runs r ON r.id = s.run_id LEFT JOIN tasks t ON t.id = COALESCE(r.task_id, s.task_id) \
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

    /// The ended conversation of "Run agent" that the human can continue on the task (P-45).
    pub fn task_conversation(&self, task_id: i64) -> Result<Option<AgentSession>, Error> {
        let sql = format!(
            "SELECT {SESSION_COLUMNS} WHERE s.task_id = ?1 AND s.closed = 0 AND s.session <> '' \
             AND s.ended_at IS NOT NULL ORDER BY s.id DESC LIMIT 1"
        );
        Ok(self.conn.query_row(&sql, [task_id], session_row).optional()?)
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

    /// Saves the ID and the use of a conversation. The use replaces the old one, because it counts
    /// from the start of the conversation. The time from the last start to `end` adds to the work
    /// time. A second save with the same `end` adds nothing.
    pub(crate) fn save_session(
        &mut self,
        id: i64,
        session: &str,
        usage: Option<Usage>,
        end: Option<i64>,
        ended: bool,
    ) -> Result<(), Error> {
        let tx = self.write()?;
        let changed = tx.execute(
            "UPDATE agent_sessions SET session = ?1, ended_at = ?2 WHERE id = ?3 AND ended_at IS NULL",
            params![session, ended.then(now), id],
        )?;
        if changed == 0 {
            return Ok(());
        }
        if let Some(u) = usage {
            tx.execute(
                "UPDATE agent_sessions SET input = ?1, output = ?2, cache_read = ?3, cache_write = ?4, cost = ?5 \
                 WHERE id = ?6",
                params![u.input, u.output, u.cache_read, u.cache_write, u.cost, id],
            )?;
        }
        if let Some(end) = end {
            tx.execute(
                "UPDATE agent_sessions SET work_secs = COALESCE(work_secs, 0) + MAX(0, ?1 - started_at), \
                 started_at = MAX(started_at, ?1) WHERE id = ?2",
                params![end, id],
            )?;
        }
        record_session(&tx, id)?;
        tx.commit()?;
        Ok(())
    }

    /// The use of each run of a card, by the ID of the run.
    pub(super) fn run_spent(&self, task_id: i64) -> Result<HashMap<i64, Spent>, Error> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {SPENT_COLUMNS}, s.run_id FROM agent_sessions s JOIN runs r ON r.id = s.run_id \
             WHERE r.task_id = ?1 GROUP BY s.run_id"
        ))?;
        Ok(stmt.query_map([task_id], |r| Ok((r.get(9)?, spent_row(r)?)))?.collect::<Result<_, _>>()?)
    }

    /// The use of a plan: its planner and the runs of its cards.
    pub(super) fn plan_spent(&self, plan_id: i64) -> Result<Spent, Error> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {SPENT_COLUMNS} FROM agent_sessions s WHERE s.plan_id = ?1 OR s.run_id IN \
             (SELECT r.id FROM runs r JOIN tasks t ON t.id = r.task_id WHERE t.plan_id = ?1)"
        ))?;
        Ok(stmt.query_row([plan_id], spent_row)?)
    }

    /// The use of each agent CLI in the conversations that started at `since` or later (P-40).
    /// "Run agent" does not count.
    pub fn agent_usage(&self, since: i64) -> Result<Vec<AgentUsage>, Error> {
        // A card that comes back belongs to the agent of its last run that is not a review.
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {SPENT_COLUMNS}, s.agent, COUNT(DISTINCT r.task_id), \
               (SELECT COUNT(*) FROM task_changes c WHERE c.field = 'status' AND c.old_value = 'review' \
                AND c.new_value = 'todo' AND c.created_at >= ?1 AND s.agent = \
                  (SELECT w.agent FROM runs w WHERE w.task_id = c.task_id AND w.rule <> 'review' \
                   AND w.created_at <= c.created_at ORDER BY w.id DESC LIMIT 1)) \
             FROM agent_sessions s LEFT JOIN runs r ON r.id = s.run_id WHERE s.created_at >= ?1 AND s.task_id IS NULL \
             GROUP BY s.agent ORDER BY COUNT(*) DESC, s.agent"
        ))?;
        let rows = stmt.query_map([since], |r| {
            Ok(AgentUsage { agent: r.get(9)?, cards: r.get(10)?, returned: r.get(11)?, spent: spent_row(r)? })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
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
