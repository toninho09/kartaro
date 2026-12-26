//! The queue of the alerts that go out of the computer (P-109). The GUI and `kartaro work` collect the
//! events in it. The table is internal: its writes record no event, else each collect would wake another.

use std::collections::{BTreeMap, HashSet};

use super::service_plan::load_plans;
use super::*;
use crate::alert::{Alert, notice};
use crate::config::{AlertKind, AlertWhen, AlertsConfig};
use crate::schedule::{local_date, local_zone};
use crate::{PlanState, RunState, ScheduleState, SessionOwner};

/// The seconds that a finished alert stays.
const RETENTION_SECS: i64 = 7 * 24 * 3600;

const PENDING: &str = "pending";
/// The alert goes to no place: the state was there before, or its event is off.
const SEEN: &str = "seen";
const SENT: &str = "sent";
/// The alert was not valid at its time, or the board was open.
const DROPPED: &str = "dropped";
const FAILED: &str = "failed";

/// The time that a process has to send an alert that it claimed. It is longer than the limit of the
/// command. After it, another process sends the alert: the first one is dead.
const CLAIM_SECS: i64 = 90;
const RETRY_SECS: i64 = 60;
const MAX_ATTEMPTS: u32 = 3;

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
    pub created_at: i64,
}

impl QueuedAlert {
    /// The time of the next step of the alert: its send or its removal.
    fn due_at(&self, config: &AlertsConfig) -> i64 {
        // An event that is off goes away at once, so that it does not go out when it is on again.
        if !config.sends(self.alert.kind) {
            return 0;
        }
        let wait = match config.when {
            AlertWhen::Unanswered => self.created_at + config.delay().as_secs() as i64,
            AlertWhen::Always | AlertWhen::BoardClosed => 0,
        };
        wait.max(self.next_try_at)
    }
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
             a.attempts, a.next_try_at, a.created_at FROM alerts a LEFT JOIN tasks t ON t.id = a.task_id \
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
                created_at: r.get(11)?,
            }))
        })?;
        Ok(rows.filter_map(Result::transpose).collect::<Result<_, _>>()?)
    }

    /// The time of the next send or removal in the queue. `None`: the queue is empty.
    pub fn next_alert_at(&self, config: &AlertsConfig) -> Result<Option<i64>, Error> {
        Ok(self.pending_alerts()?.iter().map(|a| a.due_at(config)).min())
    }

    /// Takes the oldest alert that must go out now, so that no other process sends it. It removes the
    /// alerts that are due and not valid anymore and, with `when = board_closed`, those of an open board.
    pub fn claim_alert(&mut self, config: &AlertsConfig, board_open: bool) -> Result<Option<QueuedAlert>, Error> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let now = now();
        let mut claimed = None;
        for queued in self.pending_alerts()? {
            if queued.due_at(config) > now {
                continue;
            }
            let covered = config.when == AlertWhen::BoardClosed && board_open;
            if covered || !self.alert_is_current(config, &queued)? {
                tx.execute("UPDATE alerts SET state = ?1 WHERE id = ?2", params![DROPPED, queued.id])?;
                continue;
            }
            tx.execute("UPDATE alerts SET next_try_at = ?1 WHERE id = ?2", params![now + CLAIM_SECS, queued.id])?;
            claimed = Some(queued);
            break;
        }
        tx.commit()?;
        Ok(claimed)
    }

    /// Writes the result of the send of a claimed alert. `true`: it failed for the last time.
    pub fn finish_alert(&mut self, id: i64, sent: bool) -> Result<bool, Error> {
        let tx = self.write()?;
        let attempts: Option<u32> = tx
            .query_row("SELECT attempts FROM alerts WHERE id = ?1 AND state = ?2", params![id, PENDING], |r| r.get(0))
            .optional()?;
        // The human turned the alerts off during the send.
        let Some(attempts) = attempts.map(|a| a + 1) else { return Ok(false) };
        let state = match sent {
            true => SENT,
            false if attempts >= MAX_ATTEMPTS => FAILED,
            false => PENDING,
        };
        tx.execute(
            "UPDATE alerts SET state = ?1, attempts = ?2, next_try_at = ?3 WHERE id = ?4",
            params![state, attempts, now() + RETRY_SECS, id],
        )?;
        tx.commit()?;
        Ok(state == FAILED)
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
            AlertKind::AgentWaiting => Ok(self.waiting_talks()?.iter().any(|f| f.key == queued.key)),
            AlertKind::PlanReady | AlertKind::PlanFailed => Ok(self.plan_states()?.iter().any(|f| f.key == queued.key)),
            AlertKind::ScheduleFailed => Ok(self.failed_schedules()?.iter().any(|f| f.key == queued.key)),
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
        states.extend(self.waiting_talks()?);
        states.extend(self.plan_states()?);
        states.extend(self.failed_schedules()?);
        let current: HashSet<String> = states.iter().map(|f| f.key.clone()).collect();

        let mut stmt = self.conn.prepare_cached("SELECT id, key, kind, state, created_at FROM alerts")?;
        let rows = stmt.query_map([], |r| {
            Ok((r.get(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get(4)?))
        })?;
        let mut known = HashSet::new();
        let old = now() - RETENTION_SECS;
        for row in rows {
            let (id, key, kind, state, created_at): (i64, _, _, _, i64) = row?;
            // A card or a plan that goes on and stops again gives a new alert.
            let again = [AlertKind::CardStopped, AlertKind::PlanFailed].iter().any(|k| kind == k.as_str());
            let recovered = again && !current.contains(&key);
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

    /// The ACP conversations that wait for the human: a permission, a question or a message (P-80). A
    /// chat of a project sends none. A question or a review of the card covers its conversation.
    fn waiting_talks(&self) -> Result<Vec<Found>, Error> {
        let mut found = Vec::new();
        for s in self.open_talks()? {
            let task_id = match s.owner {
                SessionOwner::Chat(_) => continue,
                SessionOwner::Task(id) => Some(id),
                SessionOwner::Run(id) => Some(self.run(id)?.task_id),
                SessionOwner::Plan(_) | SessionOwner::Schedule(_) => None,
            };
            let task = match task_id {
                Some(id) => self.task_by_id(id)?,
                None => None,
            };
            if task.as_ref().is_some_and(|t| matches!(t.status, Status::AwaitingHuman | Status::Review)) {
                continue;
            }
            let title = notice::talk_title(
                &s.agent,
                task.as_ref().map(|t| t.reference.as_str()),
                Some(&s.project),
                matches!(s.owner, SessionOwner::Plan(_)),
            );
            let alert = |key: String, body: String| Found {
                key,
                kind: AlertKind::AgentWaiting,
                project: s.project.clone(),
                task_id,
                title: title.clone(),
                body,
                mark: s.id,
            };
            let requests = self.acp_requests(s.id)?;
            let mut asks = false;
            for r in requests.iter().filter(|r| r.waits()) {
                asks = true;
                found.push(alert(format!("request:{}", r.id), request_text(r)));
            }
            // A message that waits starts the next turn, so the agent does not wait.
            let queued = requests.iter().any(|r| r.kind == AcpRequestKind::Message);
            if !asks && !queued && s.turn == "idle" && task.is_some_and(|t| notice::card_waits_for_message(t.status)) {
                // Each turn after the first starts with a message, so the last one names the turn.
                let turn: i64 = self.conn.query_row(
                    "SELECT COALESCE(MAX(id), 0) FROM acp_requests WHERE session_id = ?1 AND kind = 'message'",
                    [s.id],
                    |r| r.get(0),
                )?;
                let key = format!("turn:{}:{}:{turn}", s.id, s.started_at);
                found.push(alert(key, notice::MESSAGE_TEXT.into()));
            }
        }
        Ok(found)
    }

    /// The drafts that wait for the human and the plans that failed. It has the archived projects too, so
    /// that a project that comes back sends nothing old.
    fn plan_states(&self) -> Result<Vec<Found>, Error> {
        let mut found = Vec::new();
        for p in load_plans(&self.conn, "l.id > ?1 AND l.state IN ('ready', 'failed') ORDER BY l.id", 0)? {
            let (key, kind, title, body) = if p.state == PlanState::Ready {
                let (title, body) = notice::plan_ready(&p.project, p.items.len());
                (format!("plan_ready:{}:{}", p.id, p.revision), AlertKind::PlanReady, title, body)
            } else {
                // A plan can start again and fail again: the start of its last agent is in the key.
                let start: i64 = self.conn.query_row(
                    "SELECT COALESCE(MAX(started_at), 0) FROM agent_sessions WHERE plan_id = ?1",
                    [p.id],
                    |r| r.get(0),
                )?;
                let title = notice::plan_failed_title(&p.project);
                (format!("plan_failed:{}:{start}", p.id), AlertKind::PlanFailed, title, p.reason.clone())
            };
            found.push(Found { key, kind, title, body, mark: p.id, task_id: None, project: p.project });
        }
        Ok(found)
    }

    fn failed_schedules(&self) -> Result<Vec<Found>, Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT r.id, s.name, r.reason, p.key FROM schedule_runs r JOIN schedules s ON s.id = r.schedule_id \
             JOIN projects p ON p.id = s.project_id WHERE r.state = ?1",
        )?;
        let rows = stmt.query_map([ScheduleState::Failed.as_str()], |r| {
            let (id, name): (i64, String) = (r.get(0)?, r.get(1)?);
            Ok(Found {
                key: format!("schedule:{id}"),
                kind: AlertKind::ScheduleFailed,
                project: r.get(3)?,
                task_id: None,
                title: notice::schedule_failed_title(&name),
                body: r.get(2)?,
                mark: id,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

/// The question, or what the agent wants to do.
fn request_text(r: &AcpRequest) -> String {
    if let Some(ask) = r.question() {
        return match ask.questions.first() {
            _ if !ask.message.is_empty() => ask.message.clone(),
            Some(q) => q.question.clone(),
            None => notice::PERMISSION_TEXT.into(),
        };
    }
    let body: Option<serde_json::Value> = serde_json::from_str(&r.body).ok();
    let title = body.as_ref().and_then(|b| b["toolCall"]["title"].as_str());
    title.map_or_else(|| notice::PERMISSION_TEXT.into(), |t| format!("{}: {t}", notice::PERMISSION_TEXT))
}

#[cfg(test)]
#[path = "service_alert/tests.rs"]
mod tests;
