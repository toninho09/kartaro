//! The rules of the schedules (P-47): who changes them, when they start and when they skip a start.
//! Doc: docs/business-rules/projects/general.md

use jiff::tz::TimeZone;

use super::service_session::day_budget;
use super::service_workflow::{load_workflow, used_slots};
use super::*;
use crate::config::{Config, RunMode};
use crate::schedule::*;

/// A start is late after this time.
const LATE_SECS: i64 = 300;
/// The time that a new process has to take its lock.
const START_GRACE_SECS: i64 = 30;
/// The runs that each schedule keeps.
const KEPT_RUNS: i64 = 50;
const MAX_NAME_CHARS: usize = 100;

const COLUMNS: &str = "s.id, p.key, s.enabled, s.next_at, s.name, s.action, s.timing, s.catch_up, s.overlap \
     FROM schedules s JOIN projects p ON p.id = s.project_id";

const RUN_COLUMNS: &str = "r.id, r.schedule_id, s.name, p.key, r.state, r.reason, \
     (SELECT p.key || '#' || t.number FROM tasks t WHERE t.id = r.task_id), \
     r.agent, r.model, r.effort, r.profile, r.prompt, r.folder, r.created_at, r.started_at, r.ended_at, r.mode, r.member_id \
     FROM schedule_runs r JOIN schedules s ON s.id = r.schedule_id JOIN projects p ON p.id = s.project_id";

fn bad_value(e: impl std::error::Error + Send + Sync + 'static) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
}

fn schedule_row(r: &Row) -> rusqlite::Result<Schedule> {
    Ok(Schedule {
        id: r.get(0)?,
        project: r.get(1)?,
        enabled: r.get(2)?,
        next_at: r.get(3)?,
        draft: ScheduleDraft {
            name: r.get(4)?,
            action: serde_json::from_str(&r.get::<_, String>(5)?).map_err(bad_value)?,
            timing: serde_json::from_str(&r.get::<_, String>(6)?).map_err(bad_value)?,
            catch_up: r.get(7)?,
            overlap: r.get(8)?,
        },
    })
}

fn run_row(r: &Row) -> rusqlite::Result<ScheduleRun> {
    Ok(ScheduleRun {
        id: r.get(0)?,
        schedule_id: r.get(1)?,
        name: r.get(2)?,
        project: r.get(3)?,
        state: ScheduleState::parse(&r.get::<_, String>(4)?).map_err(bad_value)?,
        reason: r.get(5)?,
        reference: r.get(6)?,
        choice: AgentChoice {
            agent: r.get(7)?,
            model: r.get(8)?,
            effort: r.get(9)?,
            profile: r.get(10)?,
            member: r.get(17)?,
        },
        prompt: r.get(11)?,
        folder: r.get(12)?,
        created_at: r.get(13)?,
        started_at: r.get(14)?,
        ended_at: r.get(15)?,
        mode: Some(r.get::<_, String>(16)?).filter(|m| !m.is_empty()).map(|m| RunMode::parse(&m)),
    })
}

fn find_schedule(conn: &Connection, id: i64) -> Result<Schedule, Error> {
    conn.query_row(&format!("SELECT {COLUMNS} WHERE s.id = ?1"), [id], schedule_row)
        .optional()?
        .ok_or_else(|| Error::NotFound(format!("no schedule {id}")))
}

fn load_runs(conn: &Connection, tail: &str, value: i64) -> Result<Vec<ScheduleRun>, Error> {
    let mut stmt = conn.prepare_cached(&format!("SELECT {RUN_COLUMNS} {tail}"))?;
    Ok(stmt.query_map([value], run_row)?.collect::<Result<_, _>>()?)
}

fn find_schedule_run(conn: &Connection, id: i64) -> Result<ScheduleRun, Error> {
    let found = load_runs(conn, "WHERE r.id = ?1", id)?.pop();
    found.ok_or_else(|| Error::NotFound(format!("no run {id} of a schedule")))
}

fn human_only(actor: &Actor) -> Result<(), Error> {
    match actor {
        Actor::Human => Ok(()),
        Actor::Agent(_) => Err(Error::Forbidden("agents cannot change the schedules".into())),
    }
}

fn changed(tx: &Transaction, project: &str) -> Result<(), Error> {
    record(tx, "schedule.changed", find_project(tx, project)?.id, None)
}

/// The new task of a card template.
fn new_task(card: &CardTemplate) -> NewTask {
    NewTask {
        title: card.title.clone(),
        description: card.description.clone(),
        tags: card.tags.clone(),
        priority: card.priority,
        status: Some(if card.backlog { Status::Backlog } else { Status::Todo }),
        ..Default::default()
    }
}

/// Cleans the texts and checks the values.
fn checked(mut draft: ScheduleDraft) -> Result<ScheduleDraft, Error> {
    draft.name = draft.name.trim().into();
    if draft.name.is_empty() {
        return Err(Error::Invalid("the name of a schedule cannot be empty".into()));
    }
    if draft.name.chars().count() > MAX_NAME_CHARS {
        return Err(Error::Invalid(format!("the name of a schedule has at most {MAX_NAME_CHARS} characters")));
    }
    match &mut draft.action {
        ScheduleAction::Card(card) => {
            check_new_task(&new_task(card))?;
            card.choice = std::mem::take(&mut card.choice).cleaned()?;
        }
        ScheduleAction::Agent { choice, prompt, .. } => {
            *choice = std::mem::take(choice).cleaned()?;
            *prompt = prompt.trim().into();
            if prompt.is_empty() {
                return Err(Error::Invalid("the prompt cannot be empty".into()));
            }
            if prompt.len() > MAX_TEXT_BYTES {
                return Err(Error::Invalid("the prompt is larger than 16 KiB".into()));
            }
        }
    }
    draft.timing.check()?;
    Ok(draft)
}

fn first_start(timing: &Timing, now: i64, tz: &TimeZone) -> Result<i64, Error> {
    let none = match timing {
        Timing::Once(_) => "the time is in the past",
        _ => "the cron expression has no date in the next 5 years",
    };
    timing.next(now, tz).ok_or_else(|| Error::Invalid(none.into()))
}

/// Why the schedule must skip this start: its last card or agent is not finished.
fn open_work(conn: &Connection, s: &Schedule) -> Result<Option<String>, Error> {
    let text = |sql: &str| conn.query_row(sql, [s.id], |r| r.get::<_, String>(0)).optional();
    // A second start in the queue has no use, so the choice of the human does not change this.
    let queued = "SELECT 'the last run is in the queue' FROM schedule_runs WHERE schedule_id = ?1 AND state = 'queued'";
    if let Some(reason) = text(queued)? {
        return Ok(Some(reason));
    }
    if s.draft.overlap {
        return Ok(None);
    }
    let running = "SELECT 'the last agent still works' FROM schedule_runs \
                   WHERE schedule_id = ?1 AND (state IN ('starting', 'running') OR stopping = 1)";
    if let Some(reason) = text(running)? {
        return Ok(Some(reason));
    }
    Ok(text(
        "SELECT p.key || '#' || t.number || ' is not finished' FROM schedule_runs r JOIN tasks t ON t.id = r.task_id \
         JOIN projects p ON p.id = t.project_id WHERE r.schedule_id = ?1 AND t.status NOT IN ('done', 'archived') \
         ORDER BY r.id DESC LIMIT 1",
    )?)
}

/// Adds a run with its result, and removes the old runs.
fn insert_run(
    tx: &Transaction,
    s: &Schedule,
    due: i64,
    state: ScheduleState,
    reason: &str,
    task: Option<i64>,
) -> Result<(), Error> {
    let (choice, prompt, mode) = match &s.draft.action {
        ScheduleAction::Agent { choice, prompt, mode } => (choice.clone(), prompt.as_str(), *mode),
        // The run keeps the member and the CLI of the card, so the calendar can show them later (G-119).
        ScheduleAction::Card(card) => {
            let AgentChoice { agent, member, .. } = expand(tx, card.choice.clone())?;
            (AgentChoice { agent, member, ..Default::default() }, "", None)
        }
    };
    let ts = now();
    tx.execute(
        "INSERT INTO schedule_runs (schedule_id, due_at, state, reason, task_id, agent, model, effort, profile, \
           prompt, created_at, ended_at, mode, member_id) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            s.id,
            due,
            state.as_str(),
            reason,
            task,
            choice.agent,
            choice.model,
            choice.effort,
            choice.profile,
            prompt,
            ts,
            (!state.active()).then_some(ts),
            mode.map_or("", RunMode::as_str),
            choice.member
        ],
    )?;
    // A run with an open card stays: `open_work` reads it.
    tx.execute(
        "DELETE FROM schedule_runs WHERE schedule_id = ?1 AND state NOT IN ('queued', 'starting', 'running') \
         AND id NOT IN (SELECT id FROM schedule_runs WHERE schedule_id = ?1 ORDER BY id DESC LIMIT ?2) \
         AND NOT EXISTS (SELECT 1 FROM tasks t WHERE t.id = task_id AND t.status NOT IN ('done', 'archived'))",
        [s.id, KEPT_RUNS],
    )?;
    Ok(())
}

/// Creates the card, or puts the agent in the queue.
fn start(tx: &Transaction, s: &Schedule, due: i64) -> Result<(), Error> {
    match &s.draft.action {
        ScheduleAction::Agent { .. } => insert_run(tx, s, due, ScheduleState::Queued, "", None),
        ScheduleAction::Card(card) => {
            let task = create_task_tx(tx, &Actor::Human, &s.project, new_task(card))?;
            if !card.choice.agent.is_empty() || card.choice.member.is_some() {
                set_task_agent(tx, task.id, Some(&card.choice))?;
            }
            insert_run(tx, s, due, ScheduleState::Done, "", Some(task.id))
        }
    }
}

/// Why a run in the queue cannot start now.
fn blocked(conn: &Connection, project: &Project) -> Result<Option<String>, Error> {
    let has_folder: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM project_repos WHERE project_id = ?1 AND path IS NOT NULL)",
        [project.id],
        |r| r.get(0),
    )?;
    let wf = load_workflow(conn, project.id)?;
    let budget = day_budget(conn, project.id, &wf)?;
    let reason = if project.archived {
        "the project is archived"
    } else if project.paused {
        "the project is paused"
    } else if !has_folder {
        "link the repository folder first"
    } else if budget.is_some() {
        return Ok(budget);
    } else if used_slots(conn, project.id)? >= wf.slots() {
        "waits for a free slot"
    } else {
        return Ok(None);
    };
    Ok(Some(reason.into()))
}

fn set_run_state(tx: &Transaction, run: &ScheduleRun, state: ScheduleState, reason: &str) -> Result<(), Error> {
    tx.execute(
        "UPDATE schedule_runs SET state = ?1, reason = ?2, ended_at = ?3 WHERE id = ?4",
        params![state.as_str(), reason, (!state.active()).then(now), run.id],
    )?;
    changed(tx, &run.project)
}

/// The process of a stopped run ended: its slot is free (P-101). `false` when the run did not keep it.
fn free_slot(tx: &Transaction, run: &ScheduleRun) -> Result<bool, Error> {
    if tx.execute("UPDATE schedule_runs SET stopping = 0 WHERE id = ?1 AND stopping = 1", [run.id])? == 0 {
        return Ok(false);
    }
    changed(tx, &run.project)?;
    Ok(true)
}

/// The reserve agent of the member or of the project for a run whose agent has the usage limit `limited` (P-95, P-145). `None`:
/// it cannot start now.
fn reserve_for(
    conn: &Connection,
    config: &Config,
    run: &ScheduleRun,
    limited: &str,
) -> Result<Option<(AgentChoice, RunMode)>, Error> {
    let wf = service_workflow::load_workflow(conn, find_project(conn, &run.project)?.id)?;
    // The reserve agent can have no conversation, so it uses its own default in place of `Acp`.
    let mode_of = |c: &AgentChoice| config.schedule_mode(c, run.mode.filter(|m| *m != RunMode::Acp));
    let found = service_workflow::find_reserve(conn, config, &wf, run.choice.member, limited, mode_of)?;
    Ok(found.map(|(reserve, mode)| (config.resolve(reserve, mode), mode)))
}

impl Service {
    /// The schedules of a project, in the order of their names.
    pub fn schedules(&self, key: &str) -> Result<Vec<Schedule>, Error> {
        let project = find_project(&self.conn, key)?.id;
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {COLUMNS} WHERE s.project_id = ?1 ORDER BY s.name COLLATE NOCASE, s.id"
        ))?;
        Ok(stmt.query_map([project], schedule_row)?.collect::<Result<_, _>>()?)
    }

    /// Creates a schedule, or changes the schedule `id`. A new schedule is on.
    pub fn save_schedule(
        &mut self,
        actor: &Actor,
        key: &str,
        id: Option<i64>,
        draft: ScheduleDraft,
        tz: &TimeZone,
    ) -> Result<Schedule, Error> {
        human_only(actor)?;
        let draft = checked(draft)?;
        let json = |e: serde_json::Error| Error::Invalid(e.to_string());
        let action = serde_json::to_string(&draft.action).map_err(json)?;
        let timing = serde_json::to_string(&draft.timing).map_err(json)?;
        let ts = now();
        let tx = self.write()?;
        let project = find_project(&tx, key)?;
        if project.archived {
            return Err(Error::Invalid(format!("project '{}' is archived", project.key)));
        }
        check_member(&tx, project.id, draft.action.choice())?;
        let id = match id {
            None => {
                let next = first_start(&draft.timing, ts, tz)?;
                tx.execute(
                    "INSERT INTO schedules (project_id, name, action, timing, catch_up, overlap, next_at, created_at, \
                       updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
                    params![project.id, draft.name, action, timing, draft.catch_up, draft.overlap, next, ts],
                )?;
                tx.last_insert_rowid()
            }
            Some(id) => {
                let old = find_schedule(&tx, id)?;
                if old.project != project.key {
                    return Err(Error::NotFound(format!("no schedule {id} in project '{}'", project.key)));
                }
                let (mut enabled, mut next) = (old.enabled, old.next_at);
                if old.draft.timing != draft.timing {
                    // A schedule that started one time went off by itself. A new time turns it on again.
                    enabled |= matches!(old.draft.timing, Timing::Once(at) if at <= ts);
                    let first = first_start(&draft.timing, ts, tz)?;
                    next = enabled.then_some(first);
                }
                tx.execute(
                    "UPDATE schedules SET name = ?1, action = ?2, timing = ?3, catch_up = ?4, overlap = ?5, \
                       next_at = ?6, enabled = ?7, updated_at = ?8 WHERE id = ?9",
                    params![draft.name, action, timing, draft.catch_up, draft.overlap, next, enabled, ts, id],
                )?;
                id
            }
        };
        changed(&tx, &project.key)?;
        let saved = find_schedule(&tx, id)?;
        tx.commit()?;
        Ok(saved)
    }

    /// Turns a schedule on or off. The next start counts from now.
    pub fn set_schedule_enabled(&mut self, actor: &Actor, id: i64, on: bool, tz: &TimeZone) -> Result<(), Error> {
        human_only(actor)?;
        let tx = self.write()?;
        let s = find_schedule(&tx, id)?;
        if s.enabled == on {
            return Ok(());
        }
        let next = if on { Some(first_start(&s.draft.timing, now(), tz)?) } else { None };
        tx.execute(
            "UPDATE schedules SET enabled = ?1, next_at = ?2, updated_at = ?3 WHERE id = ?4",
            params![on, next, now(), id],
        )?;
        changed(&tx, &s.project)?;
        tx.commit()?;
        Ok(())
    }

    /// Deletes a schedule and its runs. Its cards stay.
    pub fn delete_schedule(&mut self, actor: &Actor, id: i64) -> Result<(), Error> {
        human_only(actor)?;
        let tx = self.write()?;
        let s = find_schedule(&tx, id)?;
        let works: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM schedule_runs WHERE schedule_id = ?1 AND state IN ('starting', 'running'))",
            [id],
            |r| r.get(0),
        )?;
        if works {
            return Err(Error::Invalid(format!("an agent of '{}' still works; stop it first", s.draft.name)));
        }
        tx.execute("DELETE FROM schedules WHERE id = ?1", [id])?;
        changed(&tx, &s.project)?;
        tx.commit()?;
        Ok(())
    }

    /// Starts a schedule now, also when it is off. The next start does not change.
    pub fn run_schedule_now(&mut self, actor: &Actor, id: i64) -> Result<(), Error> {
        human_only(actor)?;
        let tx = self.write()?;
        let s = find_schedule(&tx, id)?;
        if find_project(&tx, &s.project)?.archived {
            return Err(Error::Invalid(format!("project '{}' is archived", s.project)));
        }
        if let Some(reason) = open_work(&tx, &s)? {
            return Err(Error::Invalid(format!("'{}' did not start: {reason}", s.draft.name)));
        }
        start(&tx, &s, now())?;
        changed(&tx, &s.project)?;
        tx.commit()?;
        Ok(())
    }

    /// Starts or skips each schedule whose time came. `project` limits it to one project. The check
    /// and the next time are in one transaction, so two dispatchers cannot start the same time.
    pub fn fire_due(&mut self, now: i64, tz: &TimeZone, project: Option<&str>) -> Result<(), Error> {
        // The agents of a paused project wait for the human. The cards do not.
        let due = format!(
            "SELECT {COLUMNS} WHERE s.enabled = 1 AND s.next_at <= ?1 AND p.archived = 0 \
             AND (p.paused = 0 OR json_extract(s.action, '$.card') IS NOT NULL) ORDER BY s.next_at, s.id"
        );
        let list = self.conn.prepare_cached(&due)?.query_map([now], schedule_row)?.collect::<Result<Vec<_>, _>>()?;
        for old in list.into_iter().filter(|s| project.is_none_or(|key| key == s.project)) {
            let tx = self.write()?;
            let current = tx
                .query_row(&format!("SELECT {COLUMNS} WHERE s.id = ?1"), [old.id], schedule_row)
                .optional()?
                .filter(|s| s.enabled && s.next_at == old.next_at);
            let Some(s) = current else { continue };
            let due = s.next_at.unwrap_or(now);
            let missed = now - due > LATE_SECS && !s.draft.catch_up;
            let skip = if missed { Some("Kartaro did not run at this time".into()) } else { open_work(&tx, &s)? };
            match skip {
                Some(reason) => insert_run(&tx, &s, due, ScheduleState::Skipped, &reason, None)?,
                None => start(&tx, &s, due)?,
            }
            let next = s.draft.timing.next(now, tz);
            tx.execute(
                "UPDATE schedules SET next_at = ?1, enabled = ?2 WHERE id = ?3",
                params![next, next.is_some(), s.id],
            )?;
            changed(&tx, &s.project)?;
            tx.commit()?;
        }
        Ok(())
    }

    /// The runs of a schedule, newest first.
    pub fn schedule_runs(&self, id: i64) -> Result<Vec<ScheduleRun>, Error> {
        load_runs(&self.conn, "WHERE r.schedule_id = ?1 ORDER BY r.id DESC", id)
    }

    pub fn schedule_run(&self, id: i64) -> Result<ScheduleRun, Error> {
        find_schedule_run(&self.conn, id)
    }

    /// The agents of the schedules that work or wait, and the last run of a schedule when it failed.
    /// The projects are not archived.
    pub fn open_schedule_runs(&self) -> Result<Vec<ScheduleRun>, Error> {
        let tail = "WHERE r.id > ?1 AND p.archived = 0 AND (r.state IN ('queued', 'starting', 'running') \
             OR (r.state = 'failed' AND r.id = (SELECT MAX(id) FROM schedule_runs WHERE schedule_id = s.id))) \
             ORDER BY r.id";
        load_runs(&self.conn, tail, 0)
    }

    /// Why the agents of the schedules of a project cannot start now.
    pub fn schedule_blocked(&self, key: &str) -> Result<Option<String>, Error> {
        blocked(&self.conn, &find_project(&self.conn, key)?)
    }

    /// Takes the oldest run in the queue of a project. `None`: no run can start.
    pub fn claim_schedule_run(&mut self, key: &str, config: &Config) -> Result<Option<ScheduleRun>, Error> {
        const NEXT: &str = "WHERE s.project_id = ?1 AND r.state = 'queued' ORDER BY r.id";
        // The read is cheap. The write lock is only for a start.
        if load_runs(&self.conn, NEXT, find_project(&self.conn, key)?.id)?.is_empty() {
            return Ok(None);
        }
        let tx = self.write()?;
        let project = find_project(&tx, key)?;
        if blocked(&tx, &project)?.is_some() {
            return Ok(None);
        }
        // An agent at its usage limit waits, and another agent can start (P-56). The reserve agent of
        // the member or of the project does the work now (P-95, P-145).
        let mut next = None;
        for run in load_runs(&tx, NEXT, project.id)? {
            let stored = expand(&tx, run.choice.clone())?;
            let mode = config.schedule_mode(&stored, run.mode);
            let choice = config.resolve(stored, mode);
            let key = choice.limit_key();
            let ready = match service_session::load_limit(&tx, &key)? {
                Some(_) => reserve_for(&tx, config, &run, &key)?,
                None => Some((choice, mode)),
            };
            if let Some((choice, mode)) = ready {
                next = Some((run, choice, mode));
                break;
            }
        }
        let Some((run, choice, mode)) = next else { return Ok(None) };
        tx.execute(
            "UPDATE schedule_runs SET agent = ?1, model = ?2, effort = ?3, profile = ?4, started_at = ?5, mode = ?7, member_id = ?8 \
             WHERE id = ?6",
            params![
                choice.agent,
                choice.model,
                choice.effort,
                choice.profile,
                now(),
                run.id,
                mode.as_str(),
                choice.member
            ],
        )?;
        set_run_state(&tx, &run, ScheduleState::Starting, "")?;
        let run = find_schedule_run(&tx, run.id)?;
        tx.commit()?;
        Ok(Some(run))
    }

    pub(crate) fn set_schedule_run_folder(&mut self, id: i64, folder: &Path) -> Result<(), Error> {
        let tx = self.write()?;
        let run = find_schedule_run(&tx, id)?;
        tx.execute("UPDATE schedule_runs SET folder = ?1 WHERE id = ?2", params![folder.to_string_lossy(), id])?;
        changed(&tx, &run.project)?;
        tx.commit()?;
        Ok(())
    }

    /// The process of the run starts. `false` when the run does not wait for a process.
    pub fn begin_schedule_run(&mut self, id: i64) -> Result<bool, Error> {
        let tx = self.write()?;
        let run = find_schedule_run(&tx, id)?;
        if run.state != ScheduleState::Starting {
            return Ok(false);
        }
        set_run_state(&tx, &run, ScheduleState::Running, "")?;
        tx.commit()?;
        Ok(true)
    }

    /// The process of the run ended, or did not start. No `error`: the run is done.
    pub fn end_schedule_run(&mut self, id: i64, error: Option<&str>) -> Result<(), Error> {
        let tx = self.write()?;
        let run = find_schedule_run(&tx, id)?;
        let mut changed = free_slot(&tx, &run)?;
        if matches!(run.state, ScheduleState::Starting | ScheduleState::Running) {
            let state = if error.is_some() { ScheduleState::Failed } else { ScheduleState::Done };
            set_run_state(&tx, &run, state, error.unwrap_or_default())?;
            changed = true;
        }
        if changed {
            tx.commit()?;
        }
        Ok(())
    }

    /// The agent of the run ended at its usage limit. The run goes back to the queue when the reserve
    /// agent can do it (P-95). Else it fails (rule 23). The other agents of this CLI wait.
    pub(crate) fn limit_schedule_run(&mut self, id: i64, until: i64, config: &Config) -> Result<(), Error> {
        let tx = self.write()?;
        let run = find_schedule_run(&tx, id)?;
        let key = run.choice.limit_key();
        service_session::save_limit(&tx, &key, until)?;
        free_slot(&tx, &run)?;
        if run.state == ScheduleState::Running {
            let free = reserve_for(&tx, config, &run, &key)?.is_some();
            let state = if free { ScheduleState::Queued } else { ScheduleState::Failed };
            set_run_state(&tx, &run, state, &limit_text(&key, until))?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Ends the runs whose process died. `alive` is `true` when the process holds its lock.
    pub fn settle_schedule_runs(&mut self, alive: impl Fn(i64) -> bool) -> Result<(), Error> {
        for run in load_runs(&self.conn, "WHERE r.id > ?1 AND r.state IN ('starting', 'running')", 0)? {
            let grace = run.state == ScheduleState::Starting && now() - run.started_at.unwrap_or(0) < START_GRACE_SECS;
            // The process saves its end before it releases the lock, so `end_schedule_run` reads the state again.
            if !grace && !alive(run.id) {
                self.end_schedule_run(run.id, Some("the agent process stopped"))?;
            }
        }
        // The process can end with no word, for example after a kill.
        for run in load_runs(&self.conn, "WHERE r.stopping = ?1", 1)? {
            if !alive(run.id) {
                self.end_schedule_run(run.id, None)?;
            }
        }
        Ok(())
    }

    /// `true` when a schedule has an agent at work or in the queue, and the time of the next start.
    pub fn schedule_work(&self) -> Result<(bool, Option<i64>), Error> {
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM schedule_runs WHERE state IN ('queued', 'starting', 'running') OR stopping = 1), \
             (SELECT MIN(s.next_at) FROM schedules s JOIN projects p ON p.id = s.project_id \
              WHERE s.enabled = 1 AND p.archived = 0 \
              AND (p.paused = 0 OR json_extract(s.action, '$.card') IS NOT NULL))",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?)
    }

    /// Stops a run. The process of the agent ends itself when it sees the state. The run keeps its slot until
    /// then (P-101).
    pub fn cancel_schedule_run(&mut self, actor: &Actor, id: i64) -> Result<(), Error> {
        human_only(actor)?;
        let tx = self.write()?;
        let run = find_schedule_run(&tx, id)?;
        if !run.state.active() {
            return Err(Error::Invalid("the run ended already".into()));
        }
        set_run_state(&tx, &run, ScheduleState::Cancelled, "stopped by the human")?;
        if run.state == ScheduleState::Running {
            tx.execute("UPDATE schedule_runs SET stopping = 1 WHERE id = ?1", [id])?;
        }
        tx.commit()?;
        Ok(())
    }
}
