//! The queue of the alerts that go out of the computer. The GUI and `kartaro work` collect the
//! events in it. The table is internal: its writes record no event, else each collect would wake another.
//! Doc: docs/business-rules.md

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::time::Duration;

use super::service_plan::load_plans;
use super::*;
use crate::alert::{Alert, notice};
use crate::config::{self, AlertKind, AlertWhen, Config, Destination};
use crate::schedule::{local_date, local_zone};
use crate::secrets::{self, Secrets};
use crate::{PlanState, RunState, ScheduleState, SessionOwner};

/// The seconds that a finished alert stays.
const RETENTION_SECS: i64 = 7 * 24 * 3600;

const PENDING: &str = "pending";
const SENT: &str = "sent";
/// The delivery was not valid at its time, its destination was off, or the board was open.
const DROPPED: &str = "dropped";
const FAILED: &str = "failed";

/// The time that a process has to send an alert that it claimed. It is longer than the limit of the
/// command. After it, another process sends the alert: the first one is dead.
const CLAIM_SECS: i64 = 90;
const RETRY_SECS: i64 = 60;
const MAX_ATTEMPTS: u32 = 3;
/// The most characters of a stored error.
const MAX_ERROR_CHARS: usize = 200;

/// What the queue and the sends read: `config.toml` and `secrets.toml`.
#[derive(Debug, Default, Clone)]
pub struct AlertSettings {
    pub config: Config,
    pub secrets: Secrets,
}

impl AlertSettings {
    /// Reads the files of the data folder. A broken secrets file leaves the services that need a secret
    /// not ready, so that the command continues to work.
    pub fn read(dir: &Path) -> Result<Self, String> {
        let config = config::read(dir)?;
        Ok(Self { config, secrets: secrets::read(dir).unwrap_or_default() })
    }

    /// The destinations that are ready. With a `kind`, only those that get this event.
    fn destinations(&self, kind: Option<AlertKind>) -> Vec<Destination> {
        self.config.ready_destinations(&self.secrets, kind)
    }
}

/// The delivery of an alert to one destination that waits for its send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueuedAlert {
    /// The ID of the delivery.
    pub id: i64,
    pub destination: Destination,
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
    /// The time of the next step of the delivery: its send or its removal.
    fn due_at(&self, settings: &AlertSettings) -> i64 {
        // A destination that is off goes away at once, so that nothing old goes out when it is on again.
        if !settings.destinations(Some(self.alert.kind)).contains(&self.destination) {
            return 0;
        }
        let alerts = &settings.config.alerts;
        let wait = match alerts.when {
            AlertWhen::Unanswered => self.created_at + alerts.delay().as_secs() as i64,
            AlertWhen::Always | AlertWhen::BoardClosed => 0,
        };
        wait.max(self.next_try_at)
    }
}

/// The result of one send. An error has no secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SendResult {
    Sent,
    /// It can work later. `wait` is the time that the service asks for.
    Retry {
        error: String,
        wait: Option<Duration>,
    },
    /// Another attempt cannot work.
    Failed {
        error: String,
    },
}

/// The last send to a destination that ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LastDelivery {
    pub destination: Destination,
    pub at: i64,
    /// `None`: it was sent.
    pub error: Option<String>,
}

/// What Settings shows for a destination.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DestinationState {
    NotConnected,
    Off,
    On,
    /// On, and the last send failed.
    Error,
}

impl Config {
    /// `last` is the result of `Service::last_deliveries`.
    pub fn destination_state(
        &self,
        secrets: &Secrets,
        destination: Destination,
        last: &[LastDelivery],
    ) -> DestinationState {
        let failed = || last.iter().any(|d| d.destination == destination && d.error.is_some());
        if !self.is_connected(secrets, destination) {
            DestinationState::NotConnected
        } else if !self.is_on(destination) {
            DestinationState::Off
        } else if failed() {
            DestinationState::Error
        } else {
            DestinationState::On
        }
    }
}

/// One event or state of the board that can send an alert.
pub(super) struct Found {
    pub key: String,
    pub kind: AlertKind,
    pub project: String,
    pub task_id: Option<i64>,
    pub title: String,
    pub body: String,
    pub mark: i64,
}

/// What one collect writes.
#[derive(Default)]
struct Changes {
    /// Each with its destinations. None: the alert goes to no place.
    add: Vec<(Found, Vec<Destination>)>,
    delete: Vec<i64>,
    cursor: Option<i64>,
    /// No destination is ready: the queue and the cursor go away.
    clear: bool,
}

impl Changes {
    fn is_empty(&self) -> bool {
        self.add.is_empty() && self.delete.is_empty() && self.cursor.is_none() && !self.clear
    }
}

impl Service {
    /// Puts the new events of the board in the queue, with one delivery for each destination that gets the
    /// event. The first collect, also after all destinations were off, only marks the present state as
    /// seen. It reads with no lock and writes only when there is news.
    pub fn collect_alerts(&mut self, settings: &AlertSettings) -> Result<(), Error> {
        if self.alert_changes(settings)?.is_empty() {
            return Ok(());
        }
        // The methods that read the board use `self.conn`, so they are in this transaction too.
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        // Another process can collect between the first read and the lock.
        let changes = self.alert_changes(settings)?;
        if changes.clear {
            tx.execute_batch("DELETE FROM alerts; DELETE FROM alert_cursor;")?;
        }
        for id in changes.delete {
            tx.execute("DELETE FROM alerts WHERE id = ?1", [id])?;
        }
        for (found, destinations) in changes.add {
            let added = tx.execute(
                "INSERT OR IGNORE INTO alerts (key, kind, project, task_id, title, body, mark, created_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    found.key,
                    found.kind.as_str(),
                    found.project,
                    found.task_id,
                    found.title,
                    found.body,
                    found.mark,
                    now(),
                ],
            )?;
            if added == 0 {
                continue;
            }
            let alert = tx.last_insert_rowid();
            for destination in destinations {
                tx.execute(
                    "INSERT INTO alert_deliveries (alert_id, destination, state) VALUES (?1, ?2, ?3)",
                    params![alert, destination.as_str(), PENDING],
                )?;
            }
        }
        if let Some(seq) = changes.cursor {
            tx.execute("INSERT OR REPLACE INTO alert_cursor (id, seq) VALUES (1, ?1)", [seq])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The deliveries that wait for their send, the oldest first.
    pub fn pending_alerts(&self) -> Result<Vec<QueuedAlert>, Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT d.id, a.key, a.kind, a.project, p.key || '#' || t.number, a.title, a.body, a.task_id, a.mark, \
             d.attempts, d.next_try_at, a.created_at, d.destination FROM alert_deliveries d \
             JOIN alerts a ON a.id = d.alert_id LEFT JOIN tasks t ON t.id = a.task_id \
             LEFT JOIN projects p ON p.id = t.project_id WHERE d.state = ?1 ORDER BY d.id",
        )?;
        let rows = stmt.query_map([PENDING], |r| {
            let (name, destination): (String, String) = (r.get(2)?, r.get(12)?);
            // A newer Kartaro can have more kinds and destinations.
            let Some(kind) = AlertKind::ALL.into_iter().find(|k| k.as_str() == name) else { return Ok(None) };
            let Some(destination) = destination_of(&destination) else { return Ok(None) };
            Ok(Some(QueuedAlert {
                id: r.get(0)?,
                destination,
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
    pub fn next_alert_at(&self, settings: &AlertSettings) -> Result<Option<i64>, Error> {
        Ok(self.pending_alerts()?.iter().map(|a| a.due_at(settings)).min())
    }

    /// Takes the oldest delivery that must go out now and whose destination is not in `busy`, so that no
    /// other process sends it. It removes the deliveries that are due and not valid anymore and, with
    /// `when = board_closed`, those of an open board.
    pub fn claim_alert(
        &mut self,
        settings: &AlertSettings,
        board_open: bool,
        busy: &[Destination],
    ) -> Result<Option<QueuedAlert>, Error> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let now = now();
        let mut claimed = None;
        for queued in self.pending_alerts()? {
            if busy.contains(&queued.destination) || queued.due_at(settings) > now {
                continue;
            }
            let covered = settings.config.alerts.when == AlertWhen::BoardClosed && board_open;
            let wanted = settings.destinations(Some(queued.alert.kind)).contains(&queued.destination);
            if covered || !wanted || !self.alert_is_current(&queued)? {
                tx.execute("UPDATE alert_deliveries SET state = ?1 WHERE id = ?2", params![DROPPED, queued.id])?;
                continue;
            }
            tx.execute(
                "UPDATE alert_deliveries SET next_try_at = ?1 WHERE id = ?2",
                params![now + CLAIM_SECS, queued.id],
            )?;
            claimed = Some(queued);
            break;
        }
        tx.commit()?;
        Ok(claimed)
    }

    /// Writes the result of the send of a claimed delivery. `true`: it failed for the last time.
    pub fn finish_alert(&mut self, id: i64, result: &SendResult) -> Result<bool, Error> {
        let tx = self.write()?;
        let attempts: Option<u32> = tx
            .query_row(
                "SELECT attempts FROM alert_deliveries WHERE id = ?1 AND state = ?2",
                params![id, PENDING],
                |r| r.get(0),
            )
            .optional()?;
        // The human turned the alerts off during the send.
        let Some(attempts) = attempts.map(|a| a + 1) else { return Ok(false) };
        let (state, error, wait) = match result {
            SendResult::Sent => (SENT, "", None),
            SendResult::Retry { error, .. } if attempts >= MAX_ATTEMPTS => (FAILED, error.as_str(), None),
            SendResult::Retry { error, wait } => (PENDING, error.as_str(), *wait),
            SendResult::Failed { error } => (FAILED, error.as_str(), None),
        };
        // The service can ask for a longer wait, not for a shorter one.
        let wait = wait.map_or(0, |w| i64::try_from(w.as_secs()).unwrap_or(i64::MAX)).max(RETRY_SECS);
        let now = now();
        tx.execute(
            "UPDATE alert_deliveries SET state = ?1, attempts = ?2, next_try_at = ?3, ended_at = ?4, error = ?5 \
             WHERE id = ?6",
            params![
                state,
                attempts,
                now.saturating_add(wait),
                (state != PENDING).then_some(now),
                error.chars().take(MAX_ERROR_CHARS).collect::<String>(),
                id
            ],
        )?;
        tx.commit()?;
        Ok(state == FAILED)
    }

    /// The last send of each destination that ended, while its alert is in the queue (7 days).
    pub fn last_deliveries(&self) -> Result<Vec<LastDelivery>, Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT destination, ended_at, state, error FROM alert_deliveries WHERE state IN (?1, ?2) \
             ORDER BY ended_at, id",
        )?;
        let rows = stmt.query_map([SENT, FAILED], |r| {
            let (name, state): (String, String) = (r.get(0)?, r.get(2)?);
            let Some(destination) = destination_of(&name) else { return Ok(None) };
            let error = (state == FAILED).then(|| r.get(3)).transpose()?;
            Ok(Some(LastDelivery { destination, at: r.get(1)?, error }))
        })?;
        let mut last = BTreeMap::new();
        for delivery in rows.filter_map(Result::transpose) {
            let delivery = delivery?;
            last.insert(delivery.destination.as_str(), delivery);
        }
        Ok(last.into_values().collect())
    }

    /// `true` while the alert still tells the truth.
    pub fn alert_is_current(&self, queued: &QueuedAlert) -> Result<bool, Error> {
        let kind = queued.alert.kind;
        let exists = |sql: &str, params: &[&dyn rusqlite::ToSql]| -> Result<bool, Error> {
            Ok(self.conn.query_row(&format!("SELECT EXISTS ({sql})"), params, |r| r.get(0))?)
        };
        match kind {
            AlertKind::Question if queued.key.starts_with("plan_question:") => {
                Ok(self.plan_states()?.iter().any(|f| f.key == queued.key))
            }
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
            AlertKind::AgentFailed if queued.key.starts_with("coordinator:") => {
                Ok(self.escalated_events()?.iter().any(|f| f.key == queued.key))
            }
            AlertKind::AgentFailed => Ok(self.failed_runs()?.iter().any(|f| f.key == queued.key)),
            AlertKind::CardStopped => Ok(self.stopped_cards()?.iter().any(|f| f.key == queued.key)),
            AlertKind::DayBudget => Ok(self.spent_budgets()?.iter().any(|f| f.key == queued.key)),
            AlertKind::PlanBudget => Ok(self.spent_plan_budgets()?.iter().any(|f| f.key == queued.key)),
            AlertKind::PlanChange => Ok(self.pending_plan_changes()?.iter().any(|f| f.key == queued.key)),
            AlertKind::UsageLimit => Ok(self.usage_limits()?.iter().any(|f| f.key == queued.key)),
            AlertKind::AgentWaiting => Ok(self.waiting_talks()?.iter().any(|f| f.key == queued.key)),
            AlertKind::PlanReady | AlertKind::PlanFailed => Ok(self.plan_states()?.iter().any(|f| f.key == queued.key)),
            AlertKind::ScheduleFailed => Ok(self.failed_schedules()?.iter().any(|f| f.key == queued.key)),
        }
    }

    fn alert_changes(&self, settings: &AlertSettings) -> Result<Changes, Error> {
        let mut changes = Changes::default();
        let cursor: Option<i64> = self.conn.query_row("SELECT seq FROM alert_cursor", [], |r| r.get(0)).optional()?;
        if settings.destinations(None).is_empty() {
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
        states.extend(self.spent_plan_budgets()?);
        states.extend(self.pending_plan_changes()?);
        states.extend(self.usage_limits()?);
        states.extend(self.waiting_talks()?);
        states.extend(self.plan_states()?);
        states.extend(self.failed_schedules()?);
        states.extend(self.escalated_events()?);
        // The coordinator works on these events. They come back here when it does not solve them.
        let held = self.held_events()?;
        let is_held = |f: &Found| match f.kind {
            AlertKind::Question | AlertKind::MergeFailed | AlertKind::AgentFailed | AlertKind::CardStopped => {
                f.task_id.is_some_and(|id| held.cards.contains(&id))
            }
            _ => held.has(&f.key),
        };
        let current: HashSet<String> = states.iter().map(|f| f.key.clone()).collect();

        let mut stmt = self.conn.prepare_cached(
            "SELECT id, key, kind, EXISTS (SELECT 1 FROM alert_deliveries d WHERE d.alert_id = alerts.id \
             AND d.state = 'pending'), created_at FROM alerts",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((r.get(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, bool>(3)?, r.get(4)?))
        })?;
        let mut known = HashSet::new();
        let old = now() - RETENTION_SECS;
        for row in rows {
            let (id, key, kind, pending, created_at): (i64, _, _, _, i64) = row?;
            // A card or a plan that goes on and stops again gives a new alert.
            let again = [AlertKind::CardStopped, AlertKind::PlanFailed].iter().any(|k| kind == k.as_str());
            let recovered = again && !current.contains(&key);
            let expired = !pending && created_at < old && !current.contains(&key);
            if recovered || expired {
                changes.delete.push(id);
            } else {
                known.insert(key);
            }
        }

        let archived: HashSet<String> = self.list_archived_projects()?.into_iter().map(|p| p.key).collect();
        for found in states.into_iter().chain(self.event_alerts(&events)?) {
            if known.contains(&found.key) || is_held(&found) {
                continue;
            }
            let send = !first && !archived.contains(&found.project);
            let destinations = if send { settings.destinations(Some(found.kind)) } else { Vec::new() };
            changes.add.push((found, destinations));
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
                // The end of the check makes the card ready for the review.
                ("check.passed", Some(t)) if t.status == Status::Review => {
                    moves.insert(t.id, (ev, t));
                }
                ("task.moved", Some(t)) => {
                    moves.insert(t.id, (ev, t));
                }
                _ => {}
            }
        }
        for (ev, t) in moves.into_values() {
            let kind = match t.status {
                Status::AwaitingHuman => AlertKind::Question,
                // The alert waits for the check. `stopped_cards` tells when Kartaro cannot run it.
                Status::Review if matches!(t.check, Some(RoundCheck::Pending | RoundCheck::Error(_))) => continue,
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

    /// The events that the coordinator of a project did not solve, and the coordinators that stopped.
    fn escalated_events(&self) -> Result<Vec<Found>, Error> {
        let mut found = Vec::new();
        for (key, id) in self.escalated_cards()? {
            let Some(t) = self.task_by_id(id)? else { continue };
            let question = key.starts_with("question");
            let (kind, title, body) = if question {
                let body = notice::question_text(&load_comments(&self.conn, id)?, &t.title);
                (AlertKind::Question, notice::waiting_title(&t), body)
            } else {
                (AlertKind::MergeFailed, notice::not_merged_title(&t.reference), t.title.clone())
            };
            let mark = self.status_entry(id)?;
            found.push(Found {
                key: format!("coordinator:{key}"),
                kind,
                title,
                body,
                mark,
                task_id: Some(id),
                project: t.project,
            });
        }
        for (project, chat) in self.stopped_coordinators()? {
            found.push(Found {
                key: format!("coordinator:{project}:{chat}"),
                kind: AlertKind::AgentFailed,
                title: notice::coordinator_stopped_title(&project),
                body: notice::COORDINATOR_STOPPED.into(),
                mark: chat,
                task_id: None,
                project,
            });
        }
        Ok(found)
    }

    /// The ID of the last status change of a card. 0: the card did not move.
    pub(super) fn status_entry(&self, task_id: i64) -> Result<i64, Error> {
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

    /// The active plan budget notices for the local GUI.
    pub fn plan_budget_notices(&self) -> Result<Vec<(String, String, String)>, Error> {
        Ok(self.spent_plan_budgets()?.into_iter().map(|f| (f.key, f.title, f.body)).collect())
    }

    pub(super) fn pending_plan_changes(&self) -> Result<Vec<Found>, Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT c.plan_id, c.revision, p.key, c.reason, t.id FROM plan_changes c JOIN plans l ON l.id = c.plan_id
             JOIN projects p ON p.id = l.project_id LEFT JOIN tasks t ON t.id = c.source_id
             AND t.plan_id = l.id AND c.source = p.key || '#' || t.number
             WHERE c.state = 'pending' AND l.archived_at IS NULL AND p.archived = 0 ORDER BY c.plan_id",
        )?;
        let rows = stmt.query_map([], |r| {
            let (plan, revision, project): (i64, i64, String) = (r.get(0)?, r.get(1)?, r.get(2)?);
            Ok(Found {
                key: format!("plan_change:{plan}:{revision}"),
                kind: AlertKind::PlanChange,
                title: notice::plan_change_title(&project, plan),
                body: r.get(3)?,
                mark: revision,
                task_id: r.get(4)?,
                project,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    fn spent_plan_budgets(&self) -> Result<Vec<Found>, Error> {
        let mut found = Vec::new();
        for project in self.list_projects()? {
            for hold in service_session::plan_budget_holds(&self.conn, project.id)? {
                found.push(Found {
                    key: format!("plan_budget:{}:{}:{}", hold.plan, hold.unit, hold.limit),
                    kind: AlertKind::PlanBudget,
                    title: notice::plan_budget_title(&project.key, hold.plan),
                    body: hold.reason,
                    mark: 0,
                    task_id: None,
                    project: project.key.clone(),
                });
            }
        }
        Ok(found)
    }

    /// The runs that wait for the end of a usage limit. One CLI and one time are one limit.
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

    /// The ACP conversations that wait for the human: a permission, a question or a message. A
    /// chat of a project sends none, but the one of the coordinator does. A question or a review of the card covers its conversation.
    fn waiting_talks(&self) -> Result<Vec<Found>, Error> {
        let mut found = Vec::new();
        for s in self.open_talks()? {
            let task_id = match s.owner {
                SessionOwner::Chat(id) if self.is_coordinator(id)? => None,
                SessionOwner::Chat(_) => continue,
                SessionOwner::Task(id) => Some(id),
                SessionOwner::Run(id) => Some(self.run(id)?.task_id),
                SessionOwner::Plan(_) | SessionOwner::DraftReview(_) | SessionOwner::Schedule(_) => None,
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
                matches!(s.owner, SessionOwner::Plan(_) | SessionOwner::DraftReview(_)),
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
    pub(super) fn plan_states(&self) -> Result<Vec<Found>, Error> {
        let mut found = Vec::new();
        for p in load_plans(&self.conn, "l.id > ?1 AND l.state IN ('planning', 'ready', 'failed') ORDER BY l.id", 0)? {
            if let Some(q) = self.open_plan_question(p.id)? {
                found.push(Found {
                    key: format!("plan_question:{}", q.id),
                    kind: AlertKind::Question,
                    title: notice::talk_title(&p.choice.agent, None, Some(&p.project), true),
                    body: q.questions.first().map_or_else(String::new, |q| q.question.clone()),
                    mark: p.id,
                    task_id: None,
                    project: p.project,
                });
                continue;
            }
            // The draft goes to the human when its review ends.
            if p.state == PlanState::Planning || self.draft_review_running(p.id)? {
                continue;
            }
            let failed = self.draft_reviews(p.id)?.pop().filter(|r| r.state == DraftReviewState::Failed);
            let (key, kind, title, body) = if p.state == PlanState::Ready
                && let Some(r) = failed
            {
                let title = notice::plan_review_failed_title(&p.project);
                (format!("plan_review_failed:{}", r.id), AlertKind::PlanFailed, title, r.error)
            } else if p.state == PlanState::Ready {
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

fn destination_of(name: &str) -> Option<Destination> {
    Destination::ALL.into_iter().find(|d| d.as_str() == name)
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
