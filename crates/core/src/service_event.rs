//! The events, the task history and the wait for a change.
//! Doc: docs/business-rules/tasks/lifecycle.md

use super::*;
use crate::journal::{self, Level};

/// Number of events to keep.
const EVENT_RETENTION: i64 = 5_000;

// Each write records an event with a cursor, so a later HTTP transport can serve the same feed.
pub(super) fn record(tx: &Transaction, kind: &str, project_id: i64, task_id: Option<i64>) -> Result<(), Error> {
    tx.execute(
        "INSERT INTO events (kind, project_id, task_id, created_at, project_key)
         VALUES (?1, ?2, ?3, ?4, (SELECT key FROM projects WHERE id = ?2))",
        params![kind, project_id, task_id, now()],
    )?;
    Ok(())
}

pub(super) fn record_human_move(tx: &Transaction, task: &Task) -> Result<(), Error> {
    tx.execute(
        "INSERT INTO events (kind, project_id, task_id, created_at, human_move, project_key)
         VALUES ('task.moved', ?1, ?2, ?3, 1, (SELECT key FROM projects WHERE id = ?1))",
        params![task.project_id, task.id, now()],
    )?;
    // The human moved the card: each agent can get it again with `next_task`.
    tx.execute("UPDATE tasks SET returned_by = '' WHERE id = ?1", [task.id])?;
    Ok(())
}

/// Writes one line of the task history (rule 10).
pub(super) fn record_change(
    tx: &Transaction,
    task_id: i64,
    field: &str,
    old_value: &str,
    new_value: &str,
    actor: &Actor,
    ts: i64,
) -> Result<(), Error> {
    let (actor_kind, actor_name) = match actor {
        Actor::Human => (HUMAN, HUMAN),
        Actor::Agent(name) => ("agent", name.as_str()),
    };
    tx.execute(
        "INSERT INTO task_changes (task_id, field, old_value, new_value, actor_kind, actor_name, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![task_id, field, old_value, new_value, actor_kind, actor_name, ts],
    )?;
    Ok(())
}

/// A write transaction. Its commit also writes the new events in the service log (A-29).
pub(super) struct Write<'a> {
    tx: Transaction<'a>,
    /// The last event before the transaction. `None`: the log does not have the writes.
    seq: Option<i64>,
}

impl<'a> Write<'a> {
    pub(super) fn new(tx: Transaction<'a>) -> Result<Self, Error> {
        let seq = if journal::writes(Level::Info) { Some(last_seq(&tx)?) } else { None };
        Ok(Self { tx, seq })
    }

    pub(super) fn commit(self) -> Result<(), Error> {
        let events = match self.seq {
            Some(seq) => new_events(&self.tx, seq)?,
            None => Vec::new(),
        };
        self.tx.commit()?;
        for (kind, reference, status) in events {
            journal::info(&kind, &reference, status);
        }
        Ok(())
    }
}

impl<'a> std::ops::Deref for Write<'a> {
    type Target = Transaction<'a>;

    fn deref(&self) -> &Transaction<'a> {
        &self.tx
    }
}

fn last_seq(conn: &Connection) -> Result<i64, Error> {
    Ok(conn.query_row("SELECT COALESCE(MAX(seq), 0) FROM events", [], |r| r.get(0))?)
}

/// The kind of each event after `seq`, its card or project, and the new status of a moved card.
fn new_events(conn: &Connection, seq: i64) -> Result<Vec<(String, String, String)>, Error> {
    let mut stmt = conn.prepare_cached(
        "SELECT e.kind, COALESCE(e.project_key, '') || COALESCE('#' || t.number, ''),
                CASE e.kind WHEN 'task.moved' THEN COALESCE(t.status, '') ELSE '' END
         FROM events e LEFT JOIN tasks t ON t.id = e.task_id WHERE e.seq > ?1 ORDER BY e.seq",
    )?;
    let rows = stmt.query_map([seq], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

impl Service {
    /// SQLite changes this value when another connection commits.
    // Readers compare this value to detect changes (A-24).
    pub fn data_version(&self) -> Result<i64, Error> {
        Ok(self.conn.query_row("PRAGMA data_version", [], |r| r.get(0))?)
    }

    /// The signal for `wait_change`. Make it before the first read of the data.
    pub fn watch(&self) -> Watch {
        Watch::new(self.conn.path().filter(|p| !p.is_empty()).map(Path::new))
    }

    /// Sleeps until `data_version` is not `seen`, or until the end of `limit`. Returns `data_version`.
    /// `None` has no limit. A process that waits here does almost no work (A-24).
    pub fn wait_change(&self, watch: &mut Watch, seen: i64, limit: Option<Duration>) -> Result<i64, Error> {
        let end = limit.map(|limit| std::time::Instant::now() + limit);
        loop {
            let version = self.data_version()?;
            let left = end.map_or(Duration::MAX, |end| end.saturating_duration_since(std::time::Instant::now()));
            if version != seen || left.is_zero() {
                return Ok(version);
            }
            watch.sleep(left);
        }
    }

    pub fn last_seq(&self) -> Result<i64, Error> {
        last_seq(&self.conn)
    }

    /// Returns events after `seq`. `None` means the cursor is too old: read everything again.
    pub fn events_since(&self, seq: i64) -> Result<Option<Vec<Event>>, Error> {
        let oldest: i64 = self.conn.query_row("SELECT COALESCE(MIN(seq), 0) FROM events", [], |r| r.get(0))?;
        if oldest > seq + 1 {
            return Ok(None);
        }
        let mut stmt = self.conn.prepare_cached(
            "SELECT seq, kind, project_id, task_id, created_at, human_move, project_key
             FROM events WHERE seq > ?1 ORDER BY seq",
        )?;
        let rows = stmt.query_map([seq], |r| {
            Ok(Event {
                seq: r.get(0)?,
                kind: r.get(1)?,
                project_id: r.get(2)?,
                task_id: r.get(3)?,
                created_at: r.get(4)?,
                human_move: r.get(5)?,
                project_key: r.get(6)?,
            })
        })?;
        Ok(Some(rows.collect::<Result<_, _>>()?))
    }

    /// Deletes old events. The GUI calls this at start.
    pub fn prune_events(&mut self) -> Result<(), Error> {
        self.conn.execute("DELETE FROM events WHERE seq <= (SELECT MAX(seq) FROM events) - ?1", [EVENT_RETENTION])?;
        Ok(())
    }
}
