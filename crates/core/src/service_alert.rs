//! The queue of the alerts that go out of the computer (P-109). The GUI and `kartaro work` collect the
//! events in it. The table is internal: its writes record no event, else each collect would wake another.

use std::collections::{BTreeMap, HashSet};

use super::*;
use crate::RunState;
use crate::alert::{Alert, notice};
use crate::config::{AlertKind, AlertsConfig};
use crate::schedule::{local_date, local_zone};

/// The seconds that a finished alert stays.
const RETENTION_SECS: i64 = 7 * 24 * 3600;

const PENDING: &str = "pending";
/// The alert goes to no place: the state was there before, or its event is off.
const SEEN: &str = "seen";

/// An alert that waits for its send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueuedAlert {
    pub id: i64,
    /// The identity of the event. One event has one alert.
    pub key: String,
    pub alert: Alert,
    pub task_id: Option<i64>,
    pub mark: i64,
    pub attempts: u32,
    pub next_try_at: i64,
}

/// One event or state of the board that can send an alert.
struct Found {
    key: String,
    kind: AlertKind,
    project: String,
    task_id: Option<i64>,
    title: String,
    body: String,
    mark: i64,
}

/// What one collect writes.
#[derive(Default)]
struct Changes {
    /// Each with `true` when it goes out.
    add: Vec<(Found, bool)>,
    delete: Vec<i64>,
    cursor: Option<i64>,
    /// The alerts are off: the queue and the cursor go away.
    clear: bool,
}

impl Changes {
    fn is_empty(&self) -> bool {
        self.add.is_empty() && self.delete.is_empty() && self.cursor.is_none() && !self.clear
    }
}

impl Service {
    /// Puts the new events of the board in the queue. The first collect, also after the alerts were off,
    /// only marks the present state as seen. It reads with no lock and writes only when there is news.
    pub fn collect_alerts(&mut self, config: &AlertsConfig) -> Result<(), Error> {
        if self.alert_changes(config)?.is_empty() {
            return Ok(());
        }
        // The methods that read the board use `self.conn`, so they are in this transaction too.
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        // Another process can collect between the first read and the lock.
        let changes = self.alert_changes(config)?;
        if changes.clear {
            tx.execute_batch("DELETE FROM alerts; DELETE FROM alert_cursor;")?;
        }
        for id in changes.delete {
            tx.execute("DELETE FROM alerts WHERE id = ?1", [id])?;
        }
        for (found, send) in changes.add {
            tx.execute(
                "INSERT OR IGNORE INTO alerts (key, kind, project, task_id, title, body, mark, created_at, state) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    found.key,
                    found.kind.as_str(),
                    found.project,
                    found.task_id,
                    found.title,
                    found.body,
                    found.mark,
                    now(),
                    if send { PENDING } else { SEEN },
                ],
            )?;
        }
        if let Some(seq) = changes.cursor {
            tx.execute("INSERT OR REPLACE INTO alert_cursor (id, seq) VALUES (1, ?1)", [seq])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The alerts that wait for their send, the oldest first.
    pub fn pending_alerts(&self) -> Result<Vec<QueuedAlert>, Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT a.id, a.key, a.kind, a.project, p.key || '#' || t.number, a.title, a.body, a.task_id, a.mark, \
             a.attempts, a.next_try_at FROM alerts a LEFT JOIN tasks t ON t.id = a.task_id \
             LEFT JOIN projects p ON p.id = t.project_id WHERE a.state = ?1 ORDER BY a.id",
        )?;
        let rows = stmt.query_map([PENDING], |r| {
            let name: String = r.get(2)?;
            // A newer Kartaro can have more kinds.
            let Some(kind) = AlertKind::ALL.into_iter().find(|k| k.as_str() == name) else { return Ok(None) };
            Ok(Some(QueuedAlert {
                id: r.get(0)?,
                key: r.get(1)?,
                alert: Alert { kind, project: r.get(3)?, card: r.get(4)?, title: r.get(5)?, body: r.get(6)? },
                task_id: r.get(7)?,
                mark: r.get(8)?,
                attempts: r.get(9)?,
                next_try_at: r.get(10)?,
            }))
        })?;
        Ok(rows.filter_map(Result::transpose).collect::<Result<_, _>>()?)
    }

    /// `true` while the alert still tells the truth and its event is on.
    pub fn alert_is_current(&self, config: &AlertsConfig, queued: &QueuedAlert) -> Result<bool, Error> {
        let kind = queued.alert.kind;
        if !config.sends(kind) {
            return Ok(false);
        }
        let exists = |sql: &str, params: &[&dyn rusqlite::ToSql]| -> Result<bool, Error> {
            Ok(self.conn.query_row(&format!("SELECT EXISTS ({sql})"), params, |r| r.get(0))?)
        };
        match kind {
            AlertKind::Question | AlertKind::Review => {
                let status = if kind == AlertKind::Question { Status::AwaitingHuman } else { Status::Review };
                let Some(id) = queued.task_id else { return Ok(false) };
                let task = self.task_by_id(id)?;
                Ok(task.is_some_and(|t| t.status == status) && self.status_entry(id)? == queued.mark)
            }
            AlertKind::MergeFailed => match queued.task_id {
                // The card did not move, and it does not wait in the queue again.
                Some(id) => Ok(self.status_entry(id)? == queued.mark
                    && !exists("SELECT 1 FROM merge_queue WHERE task_id = ?1 AND reason = ''", &[&id])?),
                None => exists(
                    "SELECT 1 FROM plan_merges q JOIN plans l ON l.id = q.plan_id JOIN projects p \
                     ON p.id = l.project_id WHERE p.key = ?1 AND q.reason <> ''",
                    &[&queued.alert.project],
                ),
            },
            AlertKind::AgentFailed => Ok(self.failed_runs()?.iter().any(|f| f.key == queued.key)),
            AlertKind::CardStopped => Ok(self.stopped_cards()?.iter().any(|f| f.key == queued.key)),
            AlertKind::DayBudget => Ok(self.spent_budgets()?.iter().any(|f| f.key == queued.key)),
            AlertKind::UsageLimit => Ok(self.usage_limits()?.iter().any(|f| f.key == queued.key)),
            // No source puts these in the queue yet (kartaro#63).
            AlertKind::AgentWaiting | AlertKind::PlanReady | AlertKind::PlanFailed | AlertKind::ScheduleFailed => {
                Ok(false)
            }
        }
    }

    fn alert_changes(&self, config: &AlertsConfig) -> Result<Changes, Error> {
        let mut changes = Changes::default();
        let cursor: Option<i64> = self.conn.query_row("SELECT seq FROM alert_cursor", [], |r| r.get(0)).optional()?;
        if config.command.trim().is_empty() {
            changes.clear = cursor.is_some();
            return Ok(changes);
        }
        let first = cursor.is_none();
        let last = self.last_seq()?;
        changes.cursor = (cursor != Some(last)).then_some(last);
        let events = match cursor {
            Some(seq) if last > seq => self.events_since(seq)?.unwrap_or_default(),
            _ => Vec::new(),
        };
        // The present state of the board. A state has one alert while it stays.
        let mut states = self.failed_runs()?;
        states.extend(self.stopped_cards()?);
        states.extend(self.spent_budgets()?);
        states.extend(self.usage_limits()?);
        let current: HashSet<String> = states.iter().map(|f| f.key.clone()).collect();

        let mut stmt = self.conn.prepare_cached("SELECT id, key, kind, state, created_at FROM alerts")?;
        let rows = stmt.query_map([], |r| {
            Ok((r.get(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get(4)?))
        })?;
        let mut known = HashSet::new();
        let old = now() - RETENTION_SECS;
        for row in rows {
            let (id, key, kind, state, created_at): (i64, _, _, _, i64) = row?;
            // A card that goes on and stops again gives a new alert.
            let recovered = kind == AlertKind::CardStopped.as_str() && !current.contains(&key);
            let expired = state != PENDING && created_at < old && !current.contains(&key);
            if recovered || expired {
                changes.delete.push(id);
            } else {
                known.insert(key);
            }
        }

        let archived: HashSet<String> = self.list_archived_projects()?.into_iter().map(|p| p.key).collect();
        for found in states.into_iter().chain(self.event_alerts(&events)?) {
            if known.contains(&found.key) {
                continue;
            }
            let send = !first && !config.muted.contains(&found.kind) && !archived.contains(&found.project);
            changes.add.push((found, send));
        }
        Ok(changes)
    }

    /// The alerts of the new events. Only the last move of a card counts, and a move of the human sends none.
    fn event_alerts(&self, events: &[Event]) -> Result<Vec<Found>, Error> {
        let mut found = Vec::new();
        let mut moves = BTreeMap::new();
        for ev in events {
            let task = match ev.task_id {
                Some(id) => self.task_by_id(id)?,
                None => None,
            };
            match (ev.kind.as_str(), task) {
                ("merge.failed", Some(t)) => found.push(Found {
                    key: format!("event:{}", ev.seq),
                    kind: AlertKind::MergeFailed,
                    title: notice::not_merged_title(&t.reference),
                    body: t.title,
                    mark: self.status_entry(t.id)?,
                    task_id: Some(t.id),
                    project: t.project,
                }),
                ("plan.merge_failed", _) => found.push(Found {
                    key: format!("event:{}", ev.seq),
                    kind: AlertKind::MergeFailed,
                    project: ev.project_key.clone().unwrap_or_default(),
                    task_id: None,
                    title: notice::PLAN_NOT_MERGED.0.into(),
                    body: notice::PLAN_NOT_MERGED.1.into(),
                    mark: 0,
                }),
                ("task.moved", Some(t)) => {
                    moves.insert(t.id, (ev, t));
                }
                _ => {}
            }
        }
        for (ev, t) in moves.into_values() {
            let kind = match t.status {
                Status::AwaitingHuman => AlertKind::Question,
                Status::Review if !self.reviews_itself(&t)? => AlertKind::Review,
                _ => continue,
            };
            if ev.human_move {
                continue;
            }
            let body = if kind == AlertKind::Question {
                notice::question_text(&load_comments(&self.conn, t.id)?, &t.title)
            } else {
                t.title.clone()
            };
            found.push(Found {
                key: format!("event:{}", ev.seq),
                kind,
                title: notice::waiting_title(&t),
                body,
                mark: self.status_entry(t.id)?,
                task_id: Some(t.id),
                project: t.project,
            });
        }
        Ok(found)
    }

    /// The ID of the last status change of a card. 0: the card did not move.
    fn status_entry(&self, task_id: i64) -> Result<i64, Error> {
        Ok(self.conn.query_row(
            "SELECT COALESCE(MAX(id), 0) FROM task_changes WHERE task_id = ?1 AND field = 'status'",
            [task_id],
            |r| r.get(0),
        )?)
    }

    fn failed_runs(&self) -> Result<Vec<Found>, Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT r.id, COALESCE(r.ended_at, 0), r.agent, r.reason, t.id, p.key, p.key || '#' || t.number \
             FROM runs r JOIN tasks t ON t.id = r.task_id JOIN projects p ON p.id = t.project_id \
             WHERE r.state = ?1",
        )?;
        let rows = stmt.query_map([RunState::Failed.as_str()], |r| {
            let (run, ended_at): (i64, i64) = (r.get(0)?, r.get(1)?);
            let agent: String = r.get(2)?;
            let reference: String = r.get(6)?;
            Ok(Found {
                // A run can start again, so the time of its end is in the key.
                key: format!("run:{run}:{ended_at}"),
                kind: AlertKind::AgentFailed,
                project: r.get(5)?,
                task_id: Some(r.get(4)?),
                title: notice::failed_title(&agent, &reference),
                body: r.get(3)?,
                mark: run,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    fn stopped_cards(&self) -> Result<Vec<Found>, Error> {
        let mut found = Vec::new();
        for (id, reason) in self.stalled_cards()? {
            let Some(t) = self.task_by_id(id)? else { continue };
            found.push(Found {
                key: format!("stopped:{id}:{reason}"),
                kind: AlertKind::CardStopped,
                title: notice::stopped_title(&t.reference),
                body: notice::stopped_body(&t.title, &reason),
                mark: 0,
                task_id: Some(id),
                project: t.project,
            });
        }
        Ok(found)
    }

    fn spent_budgets(&self) -> Result<Vec<Found>, Error> {
        let day = local_date(now(), &local_zone());
        let found = self.over_day_budget()?.into_iter().map(|(project, reason)| Found {
            key: format!("budget:{project}:{day}"),
            kind: AlertKind::DayBudget,
            title: notice::budget_title(&project),
            body: reason,
            mark: 0,
            task_id: None,
            project,
        });
        Ok(found.collect())
    }

    /// The runs that wait for the end of a usage limit (P-56). One CLI and one time are one limit.
    fn usage_limits(&self) -> Result<Vec<Found>, Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT r.agent, r.resume_at, r.reason, p.key FROM runs r JOIN tasks t ON t.id = r.task_id \
             JOIN projects p ON p.id = t.project_id WHERE r.state = ?1 AND r.resume_at > ?2 \
             GROUP BY r.agent, r.resume_at",
        )?;
        let rows = stmt.query_map(params![RunState::Queued.as_str(), now()], |r| {
            let (agent, until): (String, i64) = (r.get(0)?, r.get(1)?);
            Ok(Found {
                key: format!("limit:{agent}:{until}"),
                kind: AlertKind::UsageLimit,
                project: r.get(3)?,
                task_id: None,
                title: notice::LIMIT_TITLE.into(),
                body: r.get(2)?,
                mark: until,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

#[cfg(test)]
#[path = "service_alert/tests.rs"]
mod tests;
