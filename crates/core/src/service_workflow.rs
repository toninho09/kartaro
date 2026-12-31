//! The business rules of the workflow: which cards start an agent, and when a run ends.
//! Doc: docs/business-rules.md

use super::service_reviewers::{Round, parse_choice, present_reviewers, round_choice, round_of};
use super::*;
use crate::TaskDetail;
use crate::diff;
use std::collections::HashSet;
use std::collections::hash_map::Entry;

use crate::config::{Config, RunMode};
use crate::schedule::{local_date, local_text, local_zone};
use crate::session::{AgentSession, SessionOwner};
use crate::workflow::*;

/// The time that a new process has to take its lock.
const START_GRACE_SECS: i64 = 30;

const RUN_COLUMNS: &str = "r.id, r.task_id, p.key, t.number, r.rule, r.entry, r.agent, r.mode, r.prompt, r.state, \
     r.reason, r.folder, r.branch, r.verdict, r.created_at, r.started_at, r.ended_at, \
     EXISTS (SELECT 1 FROM agent_sessions s WHERE s.run_id = r.id AND s.closed = 0 AND s.session <> '' \
     AND s.ended_at IS NOT NULL), r.model, r.effort, r.profile, r.resume_at, r.sandbox, \
     r.reviewer, r.round, r.member_id, r.code_round, r.escalation, r.retried \
     FROM runs r JOIN tasks t ON t.id = r.task_id JOIN projects p ON p.id = t.project_id";

/// The reason of a headless run in the queue for its one automatic retry.
const AUTO_RETRY_REASON: &str = "the agent stopped; one automatic retry";

fn run_from_row(r: &Row) -> rusqlite::Result<Run> {
    let bad = |e: Error| rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e));
    let project: String = r.get(2)?;
    Ok(Run {
        id: r.get(0)?,
        task_id: r.get(1)?,
        reference: format!("{project}#{}", r.get::<_, i64>(3)?),
        project,
        rule: RuleKind::parse(&r.get::<_, String>(4)?).map_err(bad)?,
        entry: r.get(5)?,
        reviewer: r.get(23)?,
        round: r.get(24)?,
        code_round: r.get(26)?,
        choice: AgentChoice {
            agent: r.get(6)?,
            model: r.get(18)?,
            effort: r.get(19)?,
            profile: r.get(20)?,
            member: r.get(25)?,
        },
        mode: RunMode::parse(&r.get::<_, String>(7)?),
        prompt: r.get(8)?,
        state: RunState::parse(&r.get::<_, String>(9)?).map_err(bad)?,
        reason: r.get(10)?,
        folder: r.get(11)?,
        branch: r.get(12)?,
        verdict: r.get::<_, Option<String>>(13)?.map(|v| Verdict::parse(&v)).transpose().map_err(bad)?,
        created_at: r.get(14)?,
        started_at: r.get(15)?,
        ended_at: r.get(16)?,
        can_continue: r.get(17)?,
        resume_at: r.get(21)?,
        sandbox: r.get(22)?,
        escalation: r.get(27)?,
        retried: r.get(28)?,
    })
}

pub(super) fn load_runs(conn: &Connection, tail: &str, id: i64) -> Result<Vec<Run>, Error> {
    let mut stmt = conn.prepare_cached(&format!("SELECT {RUN_COLUMNS} {tail}"))?;
    Ok(stmt.query_map([id], run_from_row)?.collect::<Result<_, _>>()?)
}

/// The check commands of a project, in order, as code text for a prompt.
fn check_commands_text(project: &Project) -> String {
    project.checks.iter().map(|c| format!("`{}`", c.command)).collect::<Vec<_>>().join(", ")
}

fn find_run(conn: &Connection, id: i64) -> Result<Run, Error> {
    load_runs(conn, "WHERE r.id = ?1", id)?.pop().ok_or_else(|| Error::NotFound(format!("no run {id}")))
}

pub(super) fn load_workflow(conn: &Connection, project_id: i64) -> Result<Workflow, Error> {
    let text: String = conn.query_row("SELECT workflow FROM projects WHERE id = ?1", [project_id], |r| r.get(0))?;
    serde_json::from_str(&text).map_err(|e| Error::Invalid(format!("the saved workflow is not valid: {e}")))
}

/// The reviewers with clean texts, or an error.
fn clean_reviewers(wf: &mut Workflow) -> Result<(), Error> {
    if wf.extra_reviewers.len() >= MAX_REVIEWERS {
        return Err(Error::Invalid(format!("a project has at most {MAX_REVIEWERS} reviewers")));
    }
    wf.review_name = wf.review_name.trim().into();
    let mut names = HashSet::from([wf.review_name.to_lowercase()]);
    for reviewer in &mut wf.extra_reviewers {
        reviewer.name = reviewer.name.trim().into();
        if reviewer.name.is_empty() {
            return Err(Error::Invalid("give each reviewer a name".into()));
        }
        if !names.insert(reviewer.name.to_lowercase()) {
            return Err(Error::Invalid(format!("two reviewers have the name '{}'", reviewer.name)));
        }
        reviewer.prompt = reviewer.prompt.trim().into();
        reviewer.choice = std::mem::take(&mut reviewer.choice).cleaned()?;
    }
    Ok(())
}

/// Gives an ID and `since` to each new reviewer. The others keep the saved `since`.
fn number_reviewers(old: &Workflow, wf: &mut Workflow) -> Result<(), Error> {
    wf.last_reviewer_id = old.last_reviewer_id;
    let mut ids = HashSet::new();
    for reviewer in &mut wf.extra_reviewers {
        if reviewer.id == 0 {
            wf.last_reviewer_id += 1;
            reviewer.id = wf.last_reviewer_id;
            reviewer.since = now();
        } else {
            let saved = old.extra_reviewers.iter().find(|r| r.id == reviewer.id);
            let id = reviewer.id;
            reviewer.since = saved.ok_or_else(|| Error::Invalid(format!("no reviewer has the ID {id}")))?.since;
        }
        if !ids.insert(reviewer.id) {
            return Err(Error::Invalid(format!("two reviewers have the ID {}", reviewer.id)));
        }
    }
    Ok(())
}

pub(super) fn save_workflow(tx: &Transaction, project_id: i64, mut wf: Workflow) -> Result<(), Error> {
    let old = load_workflow(tx, project_id)?;
    wf.review_since = if wf.review.enabled && !old.review.enabled { now() } else { old.review_since };
    let text = serde_json::to_string(&wf).map_err(|e| Error::Invalid(e.to_string()))?;
    tx.execute("UPDATE projects SET workflow = ?1 WHERE id = ?2", params![text, project_id])?;
    if old.auto_approve && !wf.auto_approve {
        // An approval from before the change waits for the human, also when the option comes back.
        tx.execute(
            "UPDATE runs SET auto_approve = 0 WHERE auto_approve = 1 \
             AND task_id IN (SELECT id FROM tasks WHERE project_id = ?1)",
            [project_id],
        )?;
        tx.execute("UPDATE plans SET auto_merge = '' WHERE project_id = ?1", [project_id])?;
        // An approval of the human stays in the queue. A merge that stopped keeps its reason.
        tx.execute(
            "DELETE FROM merge_queue WHERE approved_by <> '' AND reason = '' \
             AND task_id IN (SELECT id FROM tasks WHERE project_id = ?1)",
            [project_id],
        )?;
        tx.execute(
            "DELETE FROM plan_merges WHERE reason = '' AND plan_id IN (SELECT id FROM plans WHERE project_id = ?1)",
            [project_id],
        )?;
    }
    record(tx, "project.workflow", project_id, None)
}

/// Moves a card for its reviewer. The reviewer is not the owner, so the rules of an agent move do not
/// apply (`check_agent_move`). The limits of the card do not start again, as after a move by the human.
pub(super) fn move_by_workflow(tx: &Transaction, task: &Task, to: Status, actor: &Actor) -> Result<Task, Error> {
    let ts = now();
    let owner = if to == Status::Todo { None } else { task.owner.as_deref() };
    tx.execute(
        "UPDATE tasks SET status = ?1, owner = ?2, lease_at = CASE WHEN ?2 IS NULL THEN NULL ELSE lease_at END, \
         position = ?3, status_at = ?4, updated_at = ?4 WHERE id = ?5",
        params![to.as_str(), owner, next_position(tx, task.project_id, to)?, ts, task.id],
    )?;
    record(tx, "task.moved", task.project_id, Some(task.id))?;
    record_change(tx, task.id, "status", task.status.as_str(), to.as_str(), actor, ts)?;
    if task.owner.as_deref() != owner {
        record_change(tx, task.id, "owner", &owner_text(task.owner.as_deref()), &owner_text(owner), actor, ts)?;
    }
    load_task(tx, task.id)
}

/// Saves the preset of `setup`. With agents that work by themselves, an author must not finish its own
/// card: that skips the review.
pub(super) fn apply_autonomy(tx: &Transaction, project_id: i64, setup: &AutonomySetup, git: bool) -> Result<(), Error> {
    save_workflow(tx, project_id, load_workflow(tx, project_id)?.with_autonomy(setup, git))?;
    if setup.mode != Autonomy::Off {
        tx.execute("UPDATE projects SET agents_can_finish = 0 WHERE id = ?1", [project_id])?;
        record(tx, "project.updated", project_id, None)?;
    }
    Ok(())
}

/// The ID of the last status change of the task and the status before it.
pub(super) fn last_entry(conn: &Connection, task_id: i64) -> Result<(i64, Option<String>), Error> {
    Ok(conn
        .query_row(
            "SELECT id, old_value FROM task_changes WHERE task_id = ?1 AND field = 'status' ORDER BY id DESC LIMIT 1",
            [task_id],
            |r| Ok((r.get(0)?, Some(r.get(1)?))),
        )
        .optional()?
        .unwrap_or((0, None)))
}

/// The ID of the last status change by the human. The limits of a card start again there.
pub(super) fn last_human_entry(conn: &Connection, task_id: i64) -> Result<i64, Error> {
    Ok(conn.query_row(
        "SELECT COALESCE(MAX(id), 0) FROM task_changes WHERE task_id = ?1 AND field = 'status' AND actor_kind = 'human'",
        [task_id],
        |r| r.get(0),
    )?)
}

/// The status change where the runs, the rounds and the checks of a card start to count: the last move by the
/// human, or the last new start by the coordinator. The budget counts from `last_human_entry`.
pub(super) fn limit_entry(conn: &Connection, task_id: i64) -> Result<i64, Error> {
    let steer: i64 = conn.query_row(
        "SELECT COALESCE(MAX(change_id), 0) FROM coordinator_log WHERE task_id = ?1 AND action IN ('retry', 'fresh')",
        [task_id],
        |r| r.get(0),
    )?;
    Ok(steer.max(last_human_entry(conn, task_id)?))
}

/// Starts the agent of a card again after a failure or a limit. Returns the status change where the limits
/// start again. `fresh`: with a new conversation.
pub(super) fn restart_card(tx: &Transaction, actor: &Actor, task: &Task, fresh: Option<&Config>) -> Result<i64, Error> {
    let runs = load_runs(tx, "WHERE r.task_id = ?1 ORDER BY r.id DESC", task.id)?;
    let (entry, from) = last_entry(tx, task.id)?;
    let again = runs.iter().find(|r| {
        let waits = r.state == RunState::Queued && r.resume_at.is_some();
        (waits || matches!(r.state, RunState::Failed | RunState::Cancelled))
            && is_latest(&runs, r.id)
            && (r.rule == RuleKind::Review) == (task.status == Status::Review)
            && (r.entry == entry || task.status == Status::Doing)
    });
    if let Some(run) = again {
        retry_run_tx(tx, actor, run.id, fresh)?;
        return Ok(entry);
    }
    if runs.iter().any(|r| r.state.active()) {
        return Err(Error::Invalid(format!("{} has a run that works; stop it first", task.reference)));
    }
    if fresh.is_some()
        && let Some(s) = service_session::author_session(tx, task.id)?
    {
        service_session::close_sessions(tx, s.owner)?;
    }
    match task.status {
        Status::Review => {
            move_by_workflow(tx, task, Status::Todo, actor)?;
        }
        // The card stays in its column. The same old status keeps the rule of the next run.
        Status::Todo => {
            let from = from.unwrap_or_else(|| Status::Todo.as_str().into());
            record_change(tx, task.id, "status", &from, Status::Todo.as_str(), actor, now())?;
            record(tx, "task.moved", task.project_id, Some(task.id))?;
        }
        status => {
            return Err(Error::Invalid(format!(
                "{} is in {}; it has no run to start again",
                task.reference,
                status.as_str()
            )));
        }
    }
    Ok(last_entry(tx, task.id)?.0)
}

/// Stops the active runs of a card.
pub(super) fn stop_card(tx: &Transaction, task: &Task, why: &str) -> Result<(), Error> {
    let runs = load_runs(tx, "WHERE r.task_id = ?1 ORDER BY r.id DESC", task.id)?;
    let active: Vec<i64> = runs.iter().filter(|r| r.state.active()).map(|r| r.id).collect();
    if active.is_empty() {
        return Err(Error::Invalid(format!("{} has no run that works", task.reference)));
    }
    active.into_iter().try_for_each(|id| cancel_run_tx(tx, id, why))
}

/// The review rounds with the verdict `changes` after the last start of the limits, as `(entry, round)`. The
/// count starts again at a move by the human. `runs` are all the runs of the card.
fn changes_rounds(conn: &Connection, task_id: i64, runs: &[Run]) -> Result<HashSet<(i64, i64)>, Error> {
    let start = limit_entry(conn, task_id)?;
    Ok(runs
        .iter()
        .filter(|r| r.verdict == Some(Verdict::Changes) && r.entry >= start)
        .map(|r| (r.entry, r.round))
        .collect())
}

fn should_escalate(conn: &Connection, task: &Task, wf: &Workflow, kind: RuleKind, runs: &[Run]) -> Result<bool, Error> {
    Ok(kind == RuleKind::Changes
        && !wf.escalation.agent.is_empty()
        && wf.escalates(changes_rounds(conn, task.id, runs)?.len() as i64))
}

/// `true` when the verdict `changes` in the round `present` (the entry and the number) sends the card back
/// to `todo`: the rule is on and the card has review rounds left after the last move by the human. `runs`
/// are all the runs of the card.
// "Send again" and "Start over" also count for the escalation threshold.
pub(super) fn changes_return(
    conn: &Connection,
    wf: &Workflow,
    runs: &[Run],
    task_id: i64,
    present: (i64, i64),
) -> Result<bool, Error> {
    let mut used = changes_rounds(conn, task_id, runs)?;
    used.remove(&present);
    Ok(wf.changes.enabled && (used.len() as i64) < wf.review_rounds)
}

/// The number of the present review round of the stay `entry` and its runs. `runs` are all the runs
/// of the card.
pub(super) fn present_round(runs: &[Run], entry: i64) -> (i64, Vec<&Run>) {
    let stay = || runs.iter().filter(move |r| r.rule == RuleKind::Review && r.entry == entry);
    let round = stay().map(|r| r.round).max().unwrap_or(0);
    (round, stay().filter(|r| r.round == round).collect())
}

/// The reviewers that must approve a round with the runs `runs`. A reviewer that was added after the start
/// of the round is not one of them. A round that the human sent (`round` > 0) starts at its first run, and
/// it always has the first reviewer. The other rounds start when the card goes to `review`.
pub(super) fn required_reviewers(round: &Round, runs: &[&Run], status_at: i64) -> Vec<Reviewer> {
    let sent = runs.iter().filter(|r| r.round > 0).map(|r| r.created_at).min();
    let in_round = |r: &Reviewer| match sent {
        Some(at) => r.id == 0 || r.since <= at,
        None => r.since <= status_at,
    };
    round.reviewers_in(in_round)
}

pub(super) fn approved(runs: &[&Run], reviewer: i64) -> bool {
    runs.iter().any(|r| r.reviewer == reviewer && r.verdict == Some(Verdict::Approve))
}

/// `runs` has the runs of one card. A reviewer without a name is the first one.
fn reviewer_progress(
    conn: &Connection,
    round: &Round,
    runs: &[Run],
    entry: i64,
    status_at: i64,
) -> Result<Vec<ReviewerProgress>, Error> {
    let done = present_round(runs, entry).1;
    let progress = |r: Reviewer| {
        let own = || done.iter().filter(|run| run.reviewer == r.id);
        let last = own().max_by_key(|run| run.id);
        let verdict = |v| own().any(|run| run.verdict == Some(v));
        let state = if verdict(Verdict::Changes) {
            ReviewerState::Changes
        } else if verdict(Verdict::Approve) {
            ReviewerState::Approved
        } else {
            match last.map(|run| run.state) {
                Some(RunState::Starting | RunState::Running | RunState::Waiting) => ReviewerState::Working,
                Some(RunState::Failed) => ReviewerState::Failed,
                _ => ReviewerState::ToDo,
            }
        };
        let name = if r.name.is_empty() { "Reviewer".into() } else { r.name };
        let choice = match last {
            Some(run) => run.choice.clone(),
            None => expand(conn, r.choice)?,
        };
        Ok(ReviewerProgress { name, agent: choice.agent, member: choice.member, state })
    };
    required_reviewers(round, &done, status_at).into_iter().map(progress).collect()
}

/// `true` when the run `id` is the last one of its step, so it can start again. Each reviewer of the
/// present round has its own last run. `runs` are all the runs of the card.
fn is_latest(runs: &[Run], id: i64) -> bool {
    let Some(run) = runs.iter().find(|r| r.id == id) else { return false };
    let newer = runs.iter().filter(|r| r.id > id);
    if run.rule != RuleKind::Review {
        return newer.count() == 0;
    }
    present_round(runs, run.entry).0 == run.round
        && newer.into_iter().all(|r| r.rule == RuleKind::Review && r.entry == run.entry && r.reviewer != run.reviewer)
}

/// The reviewers that can get a new run now. No reviewer starts after a `changes` in the round. In
/// sequence, only the first one without an approval starts, and only when it has no run. In parallel, all the
/// reviewers without a run start.
fn open_reviewers(order: ReviewOrder, round: &Round, runs: &[Run], entry: i64, status_at: i64) -> Vec<Reviewer> {
    let done = present_round(runs, entry).1;
    if done.iter().any(|r| r.verdict == Some(Verdict::Changes)) {
        return Vec::new();
    }
    let new = |r: &Reviewer| done.iter().all(|run| run.reviewer != r.id);
    let mut list = required_reviewers(round, &done, status_at).into_iter();
    match order {
        ReviewOrder::Parallel => list.filter(new).collect(),
        ReviewOrder::Sequence => list.find(|r| !approved(&done, r.id)).filter(new).into_iter().collect(),
    }
}

/// After a `changes` in the present round: the runs of the round in the queue stop. The card goes back to
/// `todo` when no reviewer of the round works and the card has review rounds left. `actor` moves it; else
/// the agent of the run with `changes`.
fn close_round(tx: &Transaction, task_id: i64, actor: Option<&Actor>) -> Result<Option<Task>, Error> {
    let task = load_task(tx, task_id)?;
    if task.status != Status::Review {
        return Ok(None);
    }
    let runs = load_runs(tx, "WHERE r.task_id = ?1 ORDER BY r.id DESC", task_id)?;
    let entry = last_entry(tx, task_id)?.0;
    let (round, done) = present_round(&runs, entry);
    let Some(changes) = done.iter().find(|r| r.verdict == Some(Verdict::Changes)) else { return Ok(None) };
    for run in done.iter().filter(|r| r.state == RunState::Queued) {
        set_state(tx, run, RunState::Cancelled, "a reviewer asked for changes")?;
    }
    let works = |r: &&Run| r.verdict.is_none() && matches!(r.state, RunState::Starting | RunState::Running);
    let wf = load_workflow(tx, task.project_id)?;
    if done.iter().any(works) || !changes_return(tx, &wf, &runs, task_id, (entry, round))? {
        return Ok(None);
    }
    let own = Actor::Agent(changes.choice.agent.clone());
    // The reviewer is not the owner. The move to `todo` clears the owner for all actors.
    move_by_workflow(tx, &task, Status::Todo, actor.unwrap_or(&own)).map(Some)
}

/// The mode and the prompt of a run: of the reviewer for a review, else of the rule.
fn run_setup(wf: &Workflow, rule: RuleKind, reviewer: i64) -> (Option<RunMode>, String) {
    // A member that only the card has: the default mode and prompt of a review.
    if rule == RuleKind::Review && reviewer < 0 {
        return (None, String::new());
    }
    let found = (rule == RuleKind::Review).then(|| wf.reviewers().into_iter().find(|r| r.id == reviewer)).flatten();
    found.map_or_else(|| (wf.rule(rule).mode, wf.rule(rule).prompt.clone()), |r| (r.mode, r.prompt))
}

/// The slots that are not free: `busy_slots`, and the queued runs that hold the shared folder
/// (`Run::holds_folder`). A card for a human cannot start, so its run holds nothing.
pub(super) fn used_slots(conn: &Connection, project_id: i64) -> Result<i64, Error> {
    let holders: i64 = conn.query_row(
        "SELECT count(*) FROM runs r JOIN tasks t ON t.id = r.task_id \
         WHERE t.project_id = ?1 AND t.human_only = 0 AND r.state = 'queued' AND r.stopping = 0 AND r.branch IS NULL \
         AND (r.resume_at IS NOT NULL OR (r.folder IS NOT NULL AND t.status = 'doing'))",
        [project_id],
        |r| r.get(0),
    )?;
    Ok(busy_slots(conn, project_id)? + holders)
}

/// The runs that work or wait for the human. A stopped run has its slot until its process ends.
/// In a worktree, a run that waits for the human does not have a slot.
/// The agents of the schedules use the same slots.
fn busy_slots(conn: &Connection, project_id: i64) -> Result<i64, Error> {
    Ok(conn.query_row(
        "SELECT (SELECT count(*) FROM runs r JOIN tasks t ON t.id = r.task_id \
         WHERE t.project_id = ?1 AND (r.state IN ('starting', 'running', 'waiting') \
         OR r.stopping = 1) AND NOT (r.branch IS NOT NULL \
         AND t.status = 'awaiting_human' AND r.stopping = 0)) \
         + (SELECT count(*) FROM schedule_runs r JOIN schedules s ON s.id = r.schedule_id \
         WHERE s.project_id = ?1 AND (r.state IN ('starting', 'running') OR r.stopping = 1))",
        [project_id],
        |r| r.get(0),
    )?)
}

/// The number of open cards that depend on each card, directly or indirectly (`task_deps`).
fn blocked_counts(conn: &Connection) -> Result<HashMap<i64, usize>, Error> {
    let mut stmt = conn.prepare_cached(
        "SELECT d.waits_on_id, d.task_id FROM task_deps d JOIN tasks c ON c.id = d.task_id \
         WHERE c.status NOT IN ('done', 'archived')",
    )?;
    let edges =
        stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?.collect::<Result<Vec<_>, _>>()?;
    let mut dependents: HashMap<i64, Vec<i64>> = HashMap::new();
    for (waits_on, task) in edges {
        dependents.entry(waits_on).or_default().push(task);
    }
    let mut counts = HashMap::new();
    for &card in dependents.keys() {
        let mut seen = HashSet::new();
        let mut stack = vec![card];
        while let Some(id) = stack.pop() {
            for &next in dependents.get(&id).into_iter().flatten() {
                if next != card && seen.insert(next) {
                    stack.push(next);
                }
            }
        }
        counts.insert(card, seen.len());
    }
    Ok(counts)
}

/// The cards of the project that a rule can start, in start order: priority, then the number of blocked
/// cards (more first), then review, changes and work, then the board order. Only with `config` they
/// have the usage limits of the agents and the reserve agent.
// The escalation agent takes precedence over the card agent, the routes and the plan agent.
// The start order is: priority, blocked cards, stage, board order.
fn candidates(
    conn: &Connection,
    project: &Project,
    wf: &Workflow,
    config: Option<&Config>,
) -> Result<Vec<Candidate>, Error> {
    if project.archived {
        return Ok(Vec::new());
    }
    let day = service_session::day_budget(conn, project.id, wf)?;
    let mut plan_budgets = HashMap::new();
    for hold in service_session::plan_budget_holds(conn, project.id)? {
        plan_budgets.entry(hold.plan).or_insert(hold.reason);
    }
    let blocked_count = blocked_counts(conn)?;
    let (busy, used) = (busy_slots(conn, project.id)?, used_slots(conn, project.id)?);
    // A run that starts takes its card to `doing` in a moment, so it counts for the WIP limit.
    let doing: i64 = conn.query_row(
        "SELECT count(*) FROM tasks t WHERE t.project_id = ?1 AND (t.status = 'doing' OR (t.status = 'todo' AND EXISTS \
         (SELECT 1 FROM runs r WHERE r.task_id = t.id AND r.state IN ('starting', 'running'))))",
        [project.id],
        |r| r.get(0),
    )?;
    let queued = service_queue::load_queue(conn, "t.project_id = ?1 AND q.reason = ''", project.id)?;
    let queued: Vec<i64> = queued.iter().map(|q| q.task_id).collect();
    let has_folder: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM project_repos WHERE project_id = ?1 AND path IS NOT NULL)",
        [project.id],
        |r| r.get(0),
    )?;
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {TASK_COLUMNS}, {WAITING_SQL} FROM tasks t JOIN projects p ON p.id = t.project_id \
         WHERE t.project_id = ?1 AND t.human_only = 0 AND (t.status IN ('todo', 'review') \
         OR EXISTS (SELECT 1 FROM runs r WHERE r.task_id = t.id AND r.state = 'queued'))"
    ))?;
    let tasks = stmt.query_map([project.id], task_row)?.collect::<Result<Vec<_>, _>>()?;
    let mut found = Vec::new();
    for task in tasks {
        let runs = load_runs(conn, "WHERE r.task_id = ?1 ORDER BY r.id DESC", task.id)?;
        let (entry, from) = last_entry(conn, task.id)?;
        let plan = same_agent_plan(conn, task.id)?;
        // One start for a run in the queue, and one for each new run. Only reviewers can work at the same time.
        let mut starts: Vec<(Option<&Run>, Option<Reviewer>)> =
            runs.iter().rev().filter(|r| r.state == RunState::Queued).map(|r| (Some(r), None)).collect();
        let kind = match (task.status, from.as_deref()) {
            (Status::Review, _) => RuleKind::Review,
            (_, Some("review")) => RuleKind::Changes,
            _ => RuleKind::Work,
        };
        let mut active = runs.iter().filter(|r| r.state.active());
        if kind == RuleKind::Review {
            let round = present_reviewers(conn, wf, &task)?;
            let free = match wf.review_order {
                ReviewOrder::Parallel => active.all(|r| r.rule == RuleKind::Review),
                ReviewOrder::Sequence => active.next().is_none(),
            };
            // A card with its own reviewers does not depend on the time when the step was turned on.
            let old = !round.own && present_round(&runs, entry).0 == 0 && task.status_at < wf.review_since;
            if round.on && free && !old {
                let open = open_reviewers(wf.review_order, &round, &runs, entry, task.status_at);
                starts.extend(open.into_iter().map(|r| (None, Some(r))));
            }
        } else if wf.rule(kind).enabled
            && active.next().is_none()
            && task.owner.is_none()
            && !task.plan_review
            && !runs.iter().any(|r| r.entry == entry && r.rule == kind)
        {
            starts.push((None, None));
        }
        for (resume, reviewer) in starts {
            let mut kept = None;
            let escalated;
            let (kind, entry, reviewer, mut mode, mut choice) = if let Some(run) = resume {
                escalated = run.escalation;
                (run.rule, run.entry, run.reviewer, Some(run.mode), run.choice.clone())
            } else {
                let mut mode = wf.rule(kind).mode;
                let mut choice = wf.agent_for(&task, kind);
                let mut id = 0;
                if let Some(reviewer) = reviewer {
                    (id, mode, choice) = (reviewer.id, reviewer.mode, reviewer.choice);
                }
                // The escalation agent wins over the agent of the card, the routes and the author of the
                // conversation.
                escalated = should_escalate(conn, &task, wf, kind, &runs)?;
                let planned = match plan {
                    Some(id) if kind != RuleKind::Review && !escalated => plan_agent(conn, &task, id, wf, kind, None)?,
                    _ => None,
                };
                if escalated {
                    (kept, choice) = match kept_conversation(conn, &task, &runs, wf, true)? {
                        Some((s, author)) => (Some(s), author),
                        None => (None, wf.escalation.clone()),
                    };
                } else if let Some(found) = planned {
                    (kept, choice) = found;
                } else if kind == RuleKind::Changes
                    && wf.keep_conversation
                    && let Some((s, author)) = kept_conversation(conn, &task, &runs, wf, false)?
                {
                    (kept, choice) = (Some(s), author);
                }
                (kind, entry, id, mode, choice)
            };
            // The preset of a member, before all the reads of the agent.
            choice = expand(conn, choice)?;
            // Two runs that hold the folder must not wait for each other: the first one that starts is busy.
            let holds = resume.is_some_and(|r| r.holds_folder(task.status));
            let full = if holds { busy } else { used } >= wf.slots();
            let resume_at = resume.and_then(|r| r.resume_at).filter(|at| *at > now());
            let waits = resume_at.map(|at| (choice.limit_key(), at));
            let mut limit = match config {
                Some(config) if waits.is_none() => usage_limit(conn, config, &choice, mode)?,
                _ => waits,
            };
            let mut replaces = None;
            let own_mode = run_setup(wf, kind, reviewer).0;
            // An open terminal can still change the folder. The reserve agent starts after its end.
            if let (Some(config), Some((agent, until))) = (config, &limit)
                && kept.as_ref().is_none_or(|s| !s.running)
                && let Some((reserve, _)) =
                    find_reserve(conn, config, wf, choice.member, agent, |c| config.run_mode(c, own_mode))?
            {
                replaces = Some(limit_text(agent, *until));
                // The run keeps its member: the new agent gets its guideline and writes in its memory.
                (kept, mode, choice, limit) = (None, own_mode, reserve, None);
            }
            let human = last_human_entry(conn, task.id)?;
            let start = limit_entry(conn, task.id)?;
            let count = runs.iter().filter(|r| r.entry >= start).count() as i64;
            let author = kind != RuleKind::Review;
            let check = service_check::obstacle(conn, &task)?;
            // The limits do not stop a run that the human started again.
            let own_start = resume.is_none_or(|r| r.resume_at.is_some() || automatic_retry(r));
            // The card and plan budgets hold the card in the queue of the next card.
            // The day budget stops all the cards of the project together.
            let card_budget = if own_start { service_session::card_budget(conn, task.id, human, wf)? } else { None };
            let plan_budget = task.plan.and_then(|id| plan_budgets.get(&id)).filter(|_| own_start);
            let budget = if own_start {
                card_budget.clone().or_else(|| plan_budget.cloned()).or_else(|| day.clone())
            } else {
                None
            };
            let plan_busy = match plan {
                Some(id) => plan_busy(conn, id, &task, resume)?,
                None => None,
            };
            let blocked = if task.plan_change_hold.is_some() {
                task.plan_change_hold.clone()
            } else if project.paused {
                Some("the project is paused".to_string())
            } else if !has_folder {
                Some("link the repository folder first".into())
            } else if author && task.waiting && task.status == Status::Todo {
                Some(waiting_text(conn, &task))
            } else if let Some((text, _)) = &check {
                Some(text.clone())
            } else if resume.is_none() && count >= wf.max_runs {
                Some(format!("run limit ({count}/{}); move the card to start again", wf.max_runs))
            } else if kind == RuleKind::Review && queued.contains(&task.id) {
                Some("the card is in the merge queue".into())
            } else if plan_busy.is_some() {
                plan_busy.clone()
            } else if budget.is_some() {
                budget
            } else if let Some((agent, until)) = limit.as_ref().filter(|_| resume_at.is_some()) {
                Some(limit_text(agent, *until))
            } else if full || still_stops(conn, task.id, (kind == RuleKind::Review).then_some(reviewer))? {
                Some("waits for a free slot".into())
            } else if author && task.status == Status::Todo && project.wip_limit > 0 && doing >= project.wip_limit {
                Some(format!("WIP limit ({doing}/{})", project.wip_limit))
            } else if let Some((agent, until)) = limit {
                Some(limit_text(&agent, until))
            } else if author && kept.is_none() {
                // Another agent must not work in the folder of an open terminal. `dispatch::queue` has the
                // rule for a conversation that continues.
                let own = resume.map(|r| SessionOwner::Run(r.id));
                let open =
                    service_session::author_session(conn, task.id)?.filter(|s| s.running && Some(s.owner) != own);
                open.map(|s| open_text(&s.agent))
            } else {
                None
            };
            // An obstacle of the card itself, also when an earlier reason hides it in `blocked`.
            let at_limit = (resume.is_none() && count >= wf.max_runs)
                || card_budget.is_some()
                || check.as_ref().is_some_and(|(_, stopped)| *stopped);
            let held = (author && task.waiting && task.status == Status::Todo)
                || at_limit
                || check.is_some()
                || task.plan_change_hold.is_some()
                || plan_budget.is_some()
                || (kind == RuleKind::Review && queued.contains(&task.id))
                || plan_busy.is_some();
            let order = (
                task.effective_priority(),
                std::cmp::Reverse(*blocked_count.get(&task.id).unwrap_or(&0)),
                2 - RuleKind::ALL.iter().position(|k| *k == kind).unwrap_or(0),
            );
            found.push((
                order,
                task.position,
                Candidate {
                    task_id: task.id,
                    reference: task.reference.clone(),
                    project: project.key.clone(),
                    rule: kind,
                    entry,
                    reviewer,
                    choice,
                    mode,
                    concurrency: wf.concurrency,
                    resume: resume.map(|r| r.id),
                    from: kept,
                    replaces,
                    escalation: escalated,
                    blocked,
                    held,
                    at_limit,
                },
            ));
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    Ok(found.into_iter().map(|(_, _, c)| c).collect())
}

/// For example `claude: usage limit until 17:40`. `agent` comes from `AgentChoice::limit_key`. Another day also shows its date.
pub(crate) fn limit_text(agent: &str, until: i64) -> String {
    let tz = local_zone();
    let mut at = local_text(until, &tz);
    if local_date(until, &tz) == local_date(now(), &tz) {
        at = at.split_off(11);
    }
    format!("{agent}: usage limit until {at}")
}

/// The usage limit of an agent now: its name and the time of the restart.
fn usage_limit(
    conn: &Connection,
    config: &Config,
    choice: &AgentChoice,
    mode: Option<RunMode>,
) -> Result<Option<(String, i64)>, Error> {
    let agent = config.resolve(choice.clone(), config.run_mode(choice, mode)).limit_key();
    Ok(service_session::load_limit(conn, &agent)?.map(|until| (agent, until)))
}

/// The reserve agent that can do the work of `agent`, which is at its usage limit, and its mode: the one of
/// the member, else the one of the project. It is installed, it is not hidden, and it has no
/// limit now. The choice keeps the member.
pub(super) fn find_reserve(
    conn: &Connection,
    config: &Config,
    wf: &Workflow,
    member: Option<i64>,
    agent: &str,
    mode_of: impl Fn(&AgentChoice) -> RunMode,
) -> Result<Option<(AgentChoice, RunMode)>, Error> {
    let own = member.map(|id| service_team::find_member(conn, id)).transpose()?.map(|(m, _)| m.reserve);
    for reserve in own.into_iter().chain([wf.reserve.clone()]) {
        if !config.run_agents().iter().any(|(bin, _)| *bin == reserve.agent) {
            continue;
        }
        let mode = mode_of(&reserve);
        let key = config.resolve(reserve.clone(), mode).limit_key();
        if key != agent && service_session::load_limit(conn, &key)?.is_none() {
            return Ok(Some((AgentChoice { member, ..reserve }, mode)));
        }
    }
    Ok(None)
}

/// The reserve agent takes the run of another agent. The folder, the branch and the log stay.
/// The next start makes a new conversation. The card has no owner, so the new agent can take it.
fn replace_agent(tx: &Transaction, run: &Run, candidate: &Candidate, config: &Config) -> Result<(), Error> {
    let mode = config.run_mode(&candidate.choice, candidate.mode);
    save_choice(tx, run, candidate.choice.clone(), mode, config, &Actor::Human).map(|_| ())
}

/// Saves the agent, the options, the mode and the member of the run, with the defaults of `config`.
/// The next start makes a new conversation. For an author, the card has no owner, so the new agent can take
/// it. The folder, the branch and the log stay. The result is the saved choice.
fn save_choice(
    tx: &Transaction,
    run: &Run,
    choice: AgentChoice,
    mode: RunMode,
    config: &Config,
    actor: &Actor,
) -> Result<AgentChoice, Error> {
    let choice = config.resolve(choice, mode);
    tx.execute(
        "UPDATE runs SET agent = ?1, model = ?2, effort = ?3, profile = ?4, mode = ?5, member_id = ?6 WHERE id = ?7",
        params![choice.agent, choice.model, choice.effort, choice.profile, mode.as_str(), choice.member, run.id],
    )?;
    service_session::close_sessions(tx, SessionOwner::Run(run.id))?;
    if run.rule != RuleKind::Review {
        clear_owner(tx, &load_task(tx, run.task_id)?, actor)?;
    }
    Ok(choice)
}

/// Removes the owner of a card, so another agent can take it.
fn clear_owner(tx: &Transaction, task: &Task, actor: &Actor) -> Result<(), Error> {
    if let Some(owner) = task.owner.as_deref() {
        tx.execute("UPDATE tasks SET owner = NULL, lease_at = NULL WHERE id = ?1", params![task.id])?;
        record_change(tx, task.id, "owner", &owner_text(Some(owner)), &owner_text(None), actor, now())?;
    }
    Ok(())
}

/// The conversation that a new `changes` run continues, and the agent for it. The human can
/// select another CLI or another member on the card: then the run makes a new conversation.
/// With `escalation`, the run continues only a conversation of the escalation agent, and the
/// agent of the card does not apply. The other runs continue no conversation of the escalation agent.
// Only the escalation agent continues an escalation conversation.
fn kept_conversation(
    conn: &Connection,
    task: &Task,
    runs: &[Run],
    wf: &Workflow,
    escalation: bool,
) -> Result<Option<(AgentSession, AgentChoice)>, Error> {
    let Some(s) = service_session::author_session(conn, task.id)? else { return Ok(None) };
    let run = runs.iter().find(|r| s.owner == SessionOwner::Run(r.id));
    if run.is_some_and(|r| r.escalation) != escalation {
        return Ok(None);
    }
    if escalation {
        let human = last_human_entry(conn, task.id)?;
        if !wf.keep_conversation || run.is_none_or(|r| r.entry < human) {
            return Ok(None);
        }
    }
    let worktree = s.branch.is_some() || run.is_some_and(|r| r.branch.is_some());
    // Some CLIs give the ID only after the end of the process.
    if worktree != (wf.concurrency == Concurrency::Worktree) || (s.session.is_empty() && !s.running) {
        return Ok(None);
    }
    let own = if escalation { None } else { task.agent.clone().map(|own| expand(conn, own)).transpose()? };
    let choice = match own {
        Some(own) if own.agent != s.agent || own.member != s.member => return Ok(None),
        Some(own) => own,
        None => match run {
            Some(run) => without_archived(conn, run.choice.clone())?,
            None => AgentChoice { member: s.member, ..AgentChoice::of(&s.agent) },
        },
    };
    Ok(Some((s, choice)))
}

/// `true` when the task `t` is in a plan with one agent that has work: a card that is not finished, or
/// a run.
pub(super) const OPEN_PLAN_SQL: &str = "EXISTS (SELECT 1 FROM plans l JOIN tasks o ON o.plan_id = l.id \
     WHERE l.id = t.plan_id AND l.same_agent = 1 AND (o.status NOT IN ('done', 'archived') OR EXISTS \
     (SELECT 1 FROM runs x WHERE x.task_id = o.id AND x.state IN ('queued', 'starting', 'running', 'waiting'))))";

/// The ID of the run of the task `r.task_id` that stands for the card: an active run, else a failed run of
/// the last review round, else the last run. Parallel reviewers end in any order.
pub(crate) const SHOWN_RUN_SQL: &str = "(SELECT x.id FROM runs x JOIN runs m ON m.id = \
     (SELECT MAX(id) FROM runs WHERE task_id = x.task_id) WHERE x.task_id = r.task_id \
     ORDER BY x.state IN ('queued', 'starting', 'running', 'waiting') DESC, \
     (x.state = 'failed' AND x.rule = 'review' AND m.rule = 'review' AND x.entry = m.entry AND x.round = m.round) DESC, \
     x.id DESC LIMIT 1)";

impl TaskDetail {
    /// `true` when the run `id` of the card is the last one of its step (`Service::retry_run`).
    pub fn is_latest_run(&self, id: i64) -> bool {
        // A run of a reviewer can start again only while the card is in `review`.
        let left = |r: &Run| r.id == id && r.rule == RuleKind::Review && self.task.status != Status::Review;
        !self.runs.iter().any(left) && is_latest(&self.runs, id)
    }

    /// The run of the workflow that a full task shows: the run of `SHOWN_RUN_SQL`, when it is active or
    /// failed.
    pub fn shown_run(&self) -> Option<&Run> {
        // `runs` has the newest first.
        let last = self.runs.first()?;
        let failed = |r: &&Run| {
            r.state == RunState::Failed
                && r.rule == RuleKind::Review
                && last.rule == RuleKind::Review
                && (r.entry, r.round) == (last.entry, last.round)
        };
        let run = self.runs.iter().find(|r| r.state.active()).or_else(|| self.runs.iter().find(failed));
        Some(run.unwrap_or(last)).filter(|r| r.state.active() || r.state == RunState::Failed)
    }
}

/// A finished dependency of a card, with the name of its worktree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dependency {
    pub name: String,
    pub project: String,
    pub number: i64,
    /// The dependency is a card of the plan of the card, and the cards of the plan share one branch
    /// Its code must be in the branch of the plan, not in the base branch.
    pub same_plan: bool,
}

/// The name of the worktree of a card, for example `api-12`, or of its plan, `api-plan3`. The end of the
/// name of a card is a number, so the two never have the same name.
pub(super) fn worktree_name(project: &str, number: i64, plan: Option<i64>) -> String {
    plan.map_or_else(|| format!("{project}-{number}"), |id| format!("{project}-plan{id}"))
}

/// The plan of the card, when one agent does all its cards.
pub(super) fn same_agent_plan(conn: &Connection, task_id: i64) -> Result<Option<i64>, Error> {
    let sql = "SELECT l.id FROM tasks t JOIN plans l ON l.id = t.plan_id WHERE t.id = ?1 AND l.same_agent = 1";
    Ok(conn.prepare_cached(sql)?.query_row([task_id], |r| r.get(0)).optional()?)
}

/// The plan of the card, when its cards share one branch.
pub(super) fn shared_branch_plan(conn: &Connection, task_id: i64) -> Result<Option<i64>, Error> {
    let sql = "SELECT l.id FROM tasks t JOIN plans l ON l.id = t.plan_id WHERE t.id = ?1 AND l.shared_branch = 1";
    Ok(conn.prepare_cached(sql)?.query_row([task_id], |r| r.get(0)).optional()?)
}

/// The name of the plan `id` of the card, the same as the name of its worktree when it has one.
fn plan_name(task: &Task, id: i64) -> String {
    worktree_name(&task.project, task.number, Some(id))
}

/// The agent of the plan and the conversation that the card continues. A card with a member (its
/// own, by its tags or by the rule) uses that member, which continues its own last conversation in the plan
/// The other cards get the agent of the first author with no member. `None`: no such author
/// started, or the human selected another CLI on the card. No conversation: the run makes a new one.
/// `over` is a run that starts over: when it is the first author, it does not give its old values.
fn plan_agent(
    conn: &Connection,
    task: &Task,
    plan_id: i64,
    wf: &Workflow,
    kind: RuleKind,
    over: Option<i64>,
) -> Result<Option<(Option<AgentSession>, AgentChoice)>, Error> {
    let chosen = expand(conn, wf.agent_for(task, kind))?;
    // An archived member does not count.
    let other = if chosen.member.is_some() {
        ""
    } else {
        "AND NOT EXISTS (SELECT 1 FROM team_members m WHERE m.id = r.member_id AND m.archived_at IS NULL)"
    };
    // The runs of the escalation agent do not give the agent of the plan.
    let clause =
        format!("WHERE t.plan_id = ?1 AND r.rule <> 'review' AND r.escalation = 0 {other} ORDER BY r.id LIMIT 1");
    let Some(first) = load_runs(conn, &clause, plan_id)?.pop() else { return Ok(None) };
    let choice = if chosen.member.is_some() {
        chosen
    } else {
        match task.agent.clone() {
            Some(own) if own.agent != first.choice.agent => return Ok(None),
            Some(own) => own,
            None if Some(first.id) == over => return Ok(None),
            None => without_archived(conn, first.choice)?,
        }
    };
    let mut session = service_session::plan_session(conn, plan_id, &choice.agent, choice.member)?;
    if let Some(SessionOwner::Run(id)) = session.as_ref().map(|s| s.owner) {
        let worktree = find_run(conn, id)?.branch.is_some();
        // The same conditions as in `kept_conversation`.
        session = session
            .filter(|s| worktree == (wf.concurrency == Concurrency::Worktree) && (!s.session.is_empty() || s.running));
    }
    Ok(Some((session, choice)))
}

/// The agent of a new run of an author that makes a new conversation: of the plan with one agent,
/// else `Workflow::agent_for`. `over` is the run that starts over (`Service::retry_run`).
fn new_choice(
    conn: &Connection,
    task: &Task,
    wf: &Workflow,
    kind: RuleKind,
    over: Option<i64>,
) -> Result<AgentChoice, Error> {
    let planned = match same_agent_plan(conn, task.id)? {
        Some(id) if kind != RuleKind::Review => plan_agent(conn, task, id, wf, kind, over)?,
        _ => None,
    };
    Ok(planned.map_or_else(|| wf.agent_for(task, kind), |(_, choice)| choice))
}

/// Why a card waits for another card of its plan: the runs of the plan work one at a time in
/// one folder. A run that failed can leave changes with no commit, so a new start waits for the human.
/// From two runs in the queue, the one that holds the folder starts first, then the older one, so
/// they never wait for each other.
fn plan_busy(conn: &Connection, plan_id: i64, own_task: &Task, resume: Option<&Run>) -> Result<Option<String>, Error> {
    let runs = load_runs(
        conn,
        &format!(
            "WHERE t.plan_id = ?1 AND (r.state IN {ACTIVE_RUNS} \
             OR r.id = (SELECT MAX(id) FROM runs WHERE task_id = t.id)) ORDER BY r.id"
        ),
        plan_id,
    )?;
    let order = |r: &Run, status| (!r.holds_folder(status), r.id);
    for r in runs.iter().filter(|r| r.task_id != own_task.id) {
        let waits = match r.state {
            RunState::Starting | RunState::Running | RunState::Waiting => true,
            // A card that waits on other cards cannot start, so it must not hold them.
            RunState::Queued => {
                let task = load_task(conn, r.task_id)?;
                !(task.waiting && task.status == Status::Todo)
                    && resume.is_none_or(|own| order(r, task.status) < order(own, own_task.status))
            }
            RunState::Failed if resume.is_none() => {
                matches!(load_task(conn, r.task_id)?.status, Status::Doing | Status::AwaitingHuman)
            }
            _ => false,
        };
        if waits {
            let why = if r.state == RunState::Failed { "its agent failed" } else { "one agent does the plan" };
            return Ok(Some(format!("waits for {}: {why}", r.reference)));
        }
    }
    Ok(None)
}

/// The card and the place of a new run.
struct NewRun {
    task_id: i64,
    rule: RuleKind,
    entry: i64,
    reviewer: i64,
    round: i64,
    /// The run is of the escalation agent.
    escalation: bool,
}

/// Writes one new run in `starting`. The caller sets the state of the run and commits.
fn queue_run(conn: &Connection, wf: &Workflow, run: NewRun, agent: AgentChoice, config: &Config) -> Result<i64, Error> {
    let ts = now();
    let NewRun { task_id, rule, entry, reviewer, round, escalation } = run;
    let (mode, prompt) = run_setup(wf, rule, reviewer);
    let agent = expand(conn, agent)?;
    let mode = config.run_mode(&agent, mode);
    let choice = config.resolve(agent, mode);
    conn.execute(
        "INSERT INTO runs (task_id, rule, entry, agent, model, mode, prompt, state, created_at, started_at,
           effort, profile, reviewer, round, member_id, escalation)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'starting', ?8, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            task_id,
            rule.as_str(),
            entry,
            choice.agent,
            choice.model,
            mode.as_str(),
            prompt,
            ts,
            choice.effort,
            choice.profile,
            reviewer,
            round,
            choice.member,
            escalation
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

/// `send_rule` with the task and the project already loaded, also inside a transaction.
fn send_rule_in(conn: &Connection, task: &Task, project: &Project) -> Result<Option<RuleKind>, Error> {
    if project.archived || task.human {
        return Ok(None);
    }
    let kind = match task.status {
        Status::Review => RuleKind::Review,
        // The same source as `candidates`: the last change of the status.
        Status::Todo => {
            let from = last_entry(conn, task.id)?.1;
            match from.as_deref() {
                Some("review") => RuleKind::Changes,
                _ => RuleKind::Work,
            }
        }
        // In `doing` the last change is the move to `doing`. The send looks at the last change to
        // `todo` or from `review`: a card can come from a review before the human moved it.
        Status::Doing => {
            let from: Option<String> = conn
                .query_row(
                    "SELECT old_value FROM task_changes
                     WHERE task_id = ?1 AND field = 'status' AND (new_value = 'todo' OR old_value = 'review')
                     ORDER BY id DESC LIMIT 1",
                    [task.id],
                    |r| r.get(0),
                )
                .optional()?;
            match from.as_deref() {
                Some("review") => RuleKind::Changes,
                _ => RuleKind::Work,
            }
        }
        _ => return Ok(None),
    };
    let wf = load_workflow(conn, project.id)?;
    // A send to the reviewers opens a new round, so it uses the present choice of the card.
    let on = match kind {
        RuleKind::Review => round_of(conn, &wf, project.id, task.reviewers.as_ref())?.on,
        _ => wf.rule(kind).enabled,
    };
    Ok(on.then_some(kind))
}

pub(super) fn set_state(tx: &Transaction, run: &Run, state: RunState, reason: &str) -> Result<(), Error> {
    let ended = (!state.active()).then(now);
    tx.execute(
        "UPDATE runs SET state = ?1, reason = ?2, ended_at = ?3 WHERE id = ?4",
        params![state.as_str(), reason, ended, run.id],
    )?;
    let project: i64 = tx.query_row("SELECT project_id FROM tasks WHERE id = ?1", [run.task_id], |r| r.get(0))?;
    record(tx, "run.changed", project, Some(run.task_id))
}

/// Keeps the slot of a run that stops now, until its process ends. A terminal stays open, so its run
/// does not keep the slot.
pub(super) fn keep_slot(tx: &Transaction, run: &Run) -> Result<(), Error> {
    if run.in_background() && run.state == RunState::Running {
        tx.execute("UPDATE runs SET stopping = 1 WHERE id = ?1", [run.id])?;
    }
    Ok(())
}

/// The process of a stopped run ended: its slot is free. `false` when the run did not keep it.
fn free_slot(tx: &Transaction, run: &Run) -> Result<bool, Error> {
    if tx.execute("UPDATE runs SET stopping = 0 WHERE id = ?1 AND stopping = 1", [run.id])? == 0 {
        return Ok(false);
    }
    let project: i64 = tx.query_row("SELECT project_id FROM tasks WHERE id = ?1", [run.task_id], |r| r.get(0))?;
    record(tx, "run.changed", project, Some(run.task_id))?;
    Ok(true)
}

/// `true` while an old agent of the card ends. It can still write in the folder of the card. For the run of
/// `reviewer`, another reviewer does not count: the reviewers can work at the same time.
pub(super) fn still_stops(conn: &Connection, task_id: i64, reviewer: Option<i64>) -> Result<bool, Error> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM runs WHERE task_id = ?1 AND stopping = 1 \
         AND (?2 IS NULL OR rule <> 'review' OR reviewer = ?2))",
        params![task_id, reviewer],
        |r| r.get(0),
    )?)
}

/// The state of an active run from its card and its process. `None` = no change. A headless run keeps
/// its slot until its process ends: the agent can still write in the folder after its last move.
fn next_state(conn: &Connection, run: &Run, alive: bool, exit: &str) -> Result<Option<(RunState, String)>, Error> {
    let task = load_task(conn, run.task_id)?;
    let (entry, _) = last_entry(conn, run.task_id)?;
    let end = |state, reason: &str| Ok(Some((state, reason.to_string())));
    let working = run.headless() && alive && run.state == RunState::Running;
    let done = || if working { Ok(None) } else { end(RunState::Done, "") };
    let same_entry = entry == run.entry;
    // A question of a reviewer: the card comes back to `review`.
    let asked = task.status == Status::AwaitingHuman && service_question::asked_in_review(conn, task.id)?;
    if run.rule == RuleKind::Review {
        if run.verdict.is_some() {
            return done();
        }
        if asked && same_entry {
            let waits = alive || matches!(run.state, RunState::Queued | RunState::Waiting);
            return if waits { Ok(None) } else { end(RunState::Waiting, "") };
        }
        if task.status != Status::Review || !same_entry {
            return end(RunState::Cancelled, "the card left review");
        }
        if run.state == RunState::Waiting {
            return end(RunState::Queued, "");
        }
    } else {
        match task.status {
            Status::Review | Status::Done | Status::Archived => return done(),
            Status::Backlog => return end(RunState::Cancelled, "the card went to backlog"),
            Status::Todo if !same_entry => return end(RunState::Cancelled, "the card went back to todo"),
            Status::AwaitingHuman if asked => return done(),
            Status::AwaitingHuman => {
                return if alive || run.state == RunState::Waiting { Ok(None) } else { end(RunState::Waiting, "") };
            }
            // The human answered after the process ended.
            Status::Doing if run.state == RunState::Waiting => return end(RunState::Queued, ""),
            _ => {}
        }
    }
    if alive || run.state == RunState::Queued {
        return Ok(None);
    }
    end(RunState::Failed, exit)
}

/// `true` when a queued run waits for its one automatic retry.
fn automatic_retry(run: &Run) -> bool {
    run.state == RunState::Queued && run.retried && run.reason == AUTO_RETRY_REASON
}

/// `true` when a failed headless run starts again one time. A timeout, a setup failure,
/// a process that did not start, a run without a saved conversation, or a used retry does not start.
fn one_retry(run: &Run, reason: &str) -> bool {
    if !run.headless() || !matches!(run.state, RunState::Running | RunState::Failed) || run.retried || !run.can_continue
    {
        return false;
    }
    if reason.contains("(time limit)")
        || reason.starts_with("setup ")
        || reason == "the setup was stopped"
        || reason.starts_with("cannot run the agent")
        || reason.starts_with("cannot start the agent")
    {
        return false;
    }
    true
}

/// The state of a failed run: `queued` for the one automatic retry, or `failed`.
fn failed_state(tx: &Transaction, run: &Run, reason: &str) -> Result<(RunState, String), Error> {
    if !one_retry(run, reason) {
        return Ok((RunState::Failed, reason.to_string()));
    }
    tx.execute("UPDATE runs SET retried = 1 WHERE id = ?1", [run.id])?;
    let line = format!("one automatic retry: {reason}");
    service_comment::insert_log(tx, run.task_id, ("agent", "kartaro"), &line, now())?;
    let project: i64 = tx.query_row("SELECT project_id FROM tasks WHERE id = ?1", [run.task_id], |r| r.get(0))?;
    record(tx, "task.log", project, Some(run.task_id))?;
    Ok((RunState::Queued, AUTO_RETRY_REASON.to_string()))
}

fn check_review_points(points: &[ReviewPoint]) -> Result<(), Error> {
    if points.len() > MAX_NOTES {
        return Err(Error::Invalid(format!("too many line notes; the limit is {MAX_NOTES}")));
    }
    for p in points {
        check_comment(&p.text)?;
        if p.file.trim().is_empty() {
            return Err(Error::Invalid("a review point needs a file and a text".into()));
        }
        let end = p.end_line.unwrap_or(p.line);
        if p.line == 0 || end < p.line {
            return Err(Error::Invalid("the last line of a review point must be at or after the first line".into()));
        }
        if end - p.line + 1 > MAX_NOTE_LINES as u32 {
            return Err(Error::Invalid(format!("a line note quotes at most {MAX_NOTE_LINES} lines")));
        }
    }
    Ok(())
}

/// The body of `retry_run`, in the transaction `tx`. Does not commit.
pub(super) fn retry_run_tx(tx: &Transaction, actor: &Actor, id: i64, fresh: Option<&Config>) -> Result<(), Error> {
    let run = find_run(tx, id)?;
    let task = load_task(tx, run.task_id)?;
    let runs = load_runs(tx, "WHERE r.task_id = ?1 ORDER BY r.id DESC", run.task_id)?;
    let latest = is_latest(&runs, id);
    let waits = run.state == RunState::Queued && run.resume_at.is_some();
    if !(waits || matches!(run.state, RunState::Failed | RunState::Cancelled)) || !latest {
        return Err(Error::Invalid("only the latest run can start again, after it failed".into()));
    }
    let fits = match run.rule {
        RuleKind::Review => task.status == Status::Review,
        _ => matches!(task.status, Status::Todo | Status::Doing),
    };
    if !fits || (task.status != Status::Doing && last_entry(tx, task.id)?.0 != run.entry) {
        return Err(Error::Invalid(format!("{} moved after the run; move the card to start it again", task.reference)));
    }
    let mut limit = run.choice.limit_key();
    if let Some(config) = fresh {
        let choice = if run.rule == RuleKind::Review {
            service_session::close_sessions(tx, SessionOwner::Run(id))?;
            None
        } else {
            let wf = load_workflow(tx, task.project_id)?;
            let escalation = should_escalate(tx, &task, &wf, run.rule, &runs)?;
            let choice =
                if escalation { wf.escalation.clone() } else { new_choice(tx, &task, &wf, run.rule, Some(id))? };
            let choice = expand(tx, choice)?;
            tx.execute("UPDATE runs SET escalation = ?1 WHERE id = ?2", params![escalation, id])?;
            let mode = config.run_mode(&choice, wf.rule(run.rule).mode);
            Some(save_choice(tx, &run, choice, mode, config, actor)?)
        };
        limit = choice.map_or_else(|| run.choice.limit_key(), |c| c.limit_key());
    }
    tx.execute("UPDATE runs SET resume_at = NULL WHERE id = ?1", [id])?;
    tx.execute("DELETE FROM agent_limits WHERE agent = ?1", [limit])?;
    set_state(tx, &run, RunState::Queued, "")?;
    Ok(())
}

/// Stops a run with the reason `why`, in the transaction `tx`. Does not commit.
pub(super) fn cancel_run_tx(tx: &Transaction, id: i64, why: &str) -> Result<(), Error> {
    let run = find_run(tx, id)?;
    if !run.state.active() {
        return Err(Error::Invalid("the run ended already".into()));
    }
    // The work of the card can be complete while the process still runs.
    let state = match next_state(tx, &run, false, "")? {
        Some((RunState::Done, _)) => RunState::Done,
        _ => RunState::Cancelled,
    };
    set_state(tx, &run, state, why)?;
    keep_slot(tx, &run)?;
    close_round(tx, run.task_id, None)?;
    Ok(())
}

impl Service {
    pub fn workflow(&self, key: &str) -> Result<Workflow, Error> {
        load_workflow(&self.conn, find_project(&self.conn, key)?.id)
    }

    /// Saves the workflow of a project. Only a human can do it: a rule runs a command.
    pub fn set_workflow(&mut self, actor: &Actor, key: &str, mut wf: Workflow) -> Result<(), Error> {
        actor.check()?;
        if matches!(actor, Actor::Agent(_)) {
            return Err(Error::Forbidden("agents cannot change the workflow".into()));
        }
        for (name, value, range) in [
            ("parallel runs", wf.max_parallel, PARALLEL_RANGE),
            ("runs per card", wf.max_runs, RUNS_RANGE),
            ("review rounds", wf.review_rounds, ROUNDS_RANGE),
            ("escalation rounds", wf.escalation_rounds, ESCALATION_ROUNDS_RANGE),
            ("cents for a card", wf.card_cost_cents, COST_RANGE),
            ("tokens for a card", wf.card_tokens, TOKENS_RANGE),
            ("cents for a day", wf.day_cost_cents, COST_RANGE),
            ("tokens for a day", wf.day_tokens, TOKENS_RANGE),
            ("minutes of an agent", wf.max_minutes, MINUTES_RANGE),
            ("review rounds of a plan", wf.draft_review_rounds, DRAFT_ROUNDS_RANGE),
        ] {
            if !range.contains(&value) {
                return Err(Error::Invalid(format!("{name} must be {} to {}", range.start(), range.end())));
            }
        }
        for kind in RuleKind::ALL {
            let rule = wf.rule_mut(kind);
            rule.prompt = rule.prompt.trim().into();
            rule.choice = std::mem::take(&mut rule.choice).cleaned()?;
        }
        clean_reviewers(&mut wf)?;
        if wf.routes.len() > MAX_ROUTES {
            return Err(Error::Invalid(format!("a project has at most {MAX_ROUTES} rules for the agents")));
        }
        for route in &mut wf.routes {
            route.choice = std::mem::take(&mut route.choice).checked()?;
            route.tag = clean_tags(&[std::mem::take(&mut route.tag)]).pop().unwrap_or_default();
            if let Some(p) = route.priority {
                check_priority(Some(p))?;
            }
            if route.tag.is_empty() && route.priority.is_none() {
                return Err(Error::Invalid("give a tag or a priority".into()));
            }
        }
        if wf.reserve.member.is_some() {
            return Err(Error::Invalid("the reserve agent cannot be a member of the team".into()));
        }
        wf.reserve = std::mem::take(&mut wf.reserve).cleaned()?;
        if wf.reserve.agent.is_empty() {
            wf.reserve = AgentChoice::default();
        }
        if wf.escalation.member.is_some() {
            return Err(Error::Invalid("the escalation agent cannot be a member of the team".into()));
        }
        wf.escalation = std::mem::take(&mut wf.escalation).cleaned()?;
        if wf.escalation.agent.is_empty() {
            wf.escalation = AgentChoice::default();
        }
        wf.base_branch = wf.base_branch.trim().into();
        let tx = self.write()?;
        let p = find_project(&tx, key)?;
        let rules = RuleKind::ALL.into_iter().map(|k| &wf.rule(k).choice);
        let routes = wf.routes.iter().map(|r| &r.choice);
        for choice in rules.chain(routes).chain(wf.extra_reviewers.iter().map(|r| &r.choice)) {
            check_member(&tx, p.id, choice)?;
        }
        number_reviewers(&load_workflow(&tx, p.id)?, &mut wf)?;
        // With the option off, a removed reviewer must not stop the save.
        if wf.draft_review {
            let choice = &wf.draft_reviewer;
            let ids = choice.project.clone().unwrap_or_default();
            let known = ids.iter().all(|id| wf.reviewers().iter().any(|r| r.id == *id));
            let count = ids.len() + choice.members.len();
            if choice.project.is_none() || count != 1 || !known {
                return Err(Error::Invalid("the review of a plan has one reviewer".into()));
            }
            for id in &choice.members {
                check_member(&tx, p.id, &AgentChoice { member: Some(*id), ..Default::default() })?;
            }
        }
        save_workflow(&tx, p.id, wf)?;
        tx.commit()?;
        Ok(())
    }

    /// Applies a preset to a project. Only a human can do it.
    pub fn set_autonomy(&mut self, actor: &Actor, key: &str, setup: &AutonomySetup) -> Result<(), Error> {
        actor.check()?;
        if matches!(actor, Actor::Agent(_)) {
            return Err(Error::Forbidden("agents cannot change the workflow".into()));
        }
        let git = service_project::has_git(self.repo_path(key)?.as_deref());
        let tx = self.write()?;
        let id = find_project(&tx, key)?.id;
        apply_autonomy(&tx, id, setup, git)?;
        tx.commit()?;
        Ok(())
    }

    /// The preset that the project has. `None`: the human changed its values.
    pub fn autonomy(&self, key: &str) -> Result<Option<Autonomy>, Error> {
        let project = find_project(&self.conn, key)?;
        Ok(load_workflow(&self.conn, project.id)?.autonomy(project.agents_can_finish))
    }

    /// The runs of a task, newest first.
    pub fn runs(&self, task_id: i64) -> Result<Vec<Run>, Error> {
        load_runs(&self.conn, "WHERE r.task_id = ?1 ORDER BY r.id DESC", task_id)
    }

    pub fn run(&self, id: i64) -> Result<Run, Error> {
        find_run(&self.conn, id)
    }

    /// The run to show of each task that has an active or a failed one (`SHOWN_RUN_SQL`). The board shows them.
    pub fn board_runs(&self) -> Result<Vec<Run>, Error> {
        let runs = load_runs(
            &self.conn,
            &format!(
                "WHERE r.id > ?1 AND r.id = {SHOWN_RUN_SQL} \
                 AND r.state NOT IN ('done', 'cancelled') AND t.status NOT IN ('done', 'archived')"
            ),
            0,
        )?;
        // A failure is old when the card moved to another column after it.
        let mut shown = Vec::new();
        for run in runs {
            let moved = run.state == RunState::Failed
                && run.ended_at.unwrap_or(0) < self.task_status_at(run.task_id)?
                && last_entry(&self.conn, run.task_id)?.0 != run.entry;
            if !moved {
                shown.push(run);
            }
        }
        Ok(shown)
    }

    /// The reviewers of each card in `review` that has 2 or more of them and a review run in the present
    /// stay. It reads all the cards with a fixed number of queries, one for each project and one for
    /// each card with its own reviewers.
    pub fn review_progress(&self) -> Result<HashMap<i64, Vec<ReviewerProgress>>, Error> {
        let mut runs: HashMap<i64, Vec<Run>> = HashMap::new();
        let tail = "WHERE r.id > ?1 AND r.rule = 'review' AND t.status = 'review' ORDER BY r.id";
        for run in load_runs(&self.conn, tail, 0)? {
            runs.entry(run.task_id).or_default().push(run);
        }
        let mut stmt = self.conn.prepare_cached(
            "SELECT t.id, t.project_id, t.status_at, COALESCE((SELECT MAX(id) FROM task_changes \
                 WHERE task_id = t.id AND field = 'status'), 0), t.round_reviewers \
                 FROM tasks t WHERE t.status = 'review'",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?;
        let mut workflows = HashMap::new();
        let mut found = HashMap::new();
        for row in rows.collect::<Result<Vec<(i64, i64, i64, i64, Option<String>)>, _>>()? {
            let (task_id, project_id, status_at, entry, choice) = row;
            let Some(runs) = runs.get(&task_id).filter(|runs| runs.iter().any(|r| r.entry == entry)) else {
                continue;
            };
            let wf = match workflows.entry(project_id) {
                Entry::Occupied(wf) => wf.into_mut(),
                Entry::Vacant(slot) => slot.insert(load_workflow(&self.conn, project_id)?),
            };
            let round = round_of(&self.conn, wf, project_id, parse_choice(choice)?.as_ref())?;
            let reviewers = reviewer_progress(&self.conn, &round, runs, entry, status_at)?;
            if reviewers.len() > 1 {
                found.insert(task_id, reviewers);
            }
        }
        Ok(found)
    }

    fn task_status_at(&self, task_id: i64) -> Result<i64, Error> {
        Ok(self.conn.query_row("SELECT status_at FROM tasks WHERE id = ?1", [task_id], |r| r.get(0))?)
    }

    /// The cards in `review` that the reviewer agents approved: the task ID and the names of the agents. The
    /// board shows a mark for them. An approval counts only when all the required reviewers approved the
    /// present round, the round belongs to the present stay in `review` (`runs.entry` is the last
    /// status change), and no code round came after the start of a run that approved: that reviewer did not
    /// read it. The state of a run does not matter: a headless run ends late.
    pub fn agent_approvals(&self) -> Result<HashMap<i64, Vec<String>>, Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT DISTINCT t.id, t.project_id, t.status_at FROM tasks t JOIN runs r ON r.task_id = t.id \
             WHERE t.status = 'review' AND r.rule = 'review' AND r.verdict = 'approve' \
             AND r.entry = COALESCE((SELECT MAX(id) FROM task_changes \
                 WHERE task_id = t.id AND field = 'status'), 0)",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        let mut found = HashMap::new();
        for (task_id, project_id, status_at) in rows.collect::<Result<Vec<(i64, i64, i64)>, _>>()? {
            let wf = load_workflow(&self.conn, project_id)?;
            let runs = load_runs(&self.conn, "WHERE r.task_id = ?1 ORDER BY r.id", task_id)?;
            let done = present_round(&runs, last_entry(&self.conn, task_id)?.0).1;
            let changes = done.iter().any(|r| r.verdict == Some(Verdict::Changes));
            let round = round_of(&self.conn, &wf, project_id, round_choice(&self.conn, task_id)?.as_ref())?;
            let required = required_reviewers(&round, &done, status_at);
            // With no required reviewer, nobody approved the card: `all` of an empty list is `true`.
            let all = !required.is_empty() && required.iter().all(|r| approved(&done, r.id));
            if done.is_empty() || changes || !all {
                continue;
            }
            let code: Option<i64> =
                self.conn
                    .query_row("SELECT MAX(created_at) FROM code_rounds WHERE task_id = ?1", [task_id], |r| r.get(0))?;
            let approvals = done.iter().filter(|r| r.verdict == Some(Verdict::Approve));
            if approvals.clone().any(|r| code.is_some_and(|at| at > r.started_at)) {
                continue;
            }
            let mut agents: Vec<String> = Vec::new();
            for run in approvals {
                if !agents.contains(&run.choice.agent) {
                    agents.push(run.choice.agent.clone());
                }
            }
            if !agents.is_empty() {
                found.insert(task_id, agents);
            }
        }
        Ok(found)
    }

    /// All the runs with work.
    pub fn active_runs(&self) -> Result<Vec<Run>, Error> {
        load_runs(&self.conn, &format!("WHERE r.id > ?1 AND r.state IN {ACTIVE_RUNS} ORDER BY r.id"), 0)
    }

    /// The last `limit` ended runs of all projects, newest first.
    /// `project_id = None` means all projects.
    pub fn recent_runs(&self, project_id: Option<i64>, limit: usize) -> Result<Vec<Run>, Error> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {RUN_COLUMNS} WHERE r.state NOT IN {ACTIVE_RUNS} AND r.ended_at IS NOT NULL \
             AND (?2 IS NULL OR t.project_id = ?2) ORDER BY r.ended_at DESC, r.id DESC LIMIT ?1"
        ))?;
        Ok(stmt.query_map(params![limit as i64, project_id], run_from_row)?.collect::<Result<_, _>>()?)
    }

    /// The cards in `doing` with an agent, in the projects that are not archived: the ID and the
    /// reference, newest first.
    pub fn agents_at_work(&self) -> Result<Vec<(i64, String)>, Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT t.id, p.key || '#' || t.number FROM tasks t JOIN projects p ON p.id = t.project_id \
             WHERE t.status = 'doing' AND t.owner IS NOT NULL AND t.owner <> 'human' AND NOT p.archived \
             ORDER BY t.status_at DESC, t.id DESC",
        )?;
        Ok(stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?)
    }

    /// The keys of the projects with an agent of the workflow that works now.
    pub fn working_projects(&self) -> Result<Vec<String>, Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT DISTINCT p.key FROM runs r JOIN tasks t ON t.id = r.task_id JOIN projects p ON p.id = t.project_id \
             WHERE r.state IN ('starting', 'running') AND NOT p.archived",
        )?;
        Ok(stmt.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?)
    }

    /// `true` while an agent of the project works or can start without the human: a run or an agent of a
    /// schedule that works or is in the queue, a card that can start now, or a merge that waits.
    pub fn has_agent_work(&self, key: &str) -> Result<bool, Error> {
        let project = find_project(&self.conn, key)?;
        let open: bool = self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM runs r JOIN tasks t ON t.id = r.task_id \
             WHERE t.project_id = ?1 AND r.state IN ('queued', 'starting', 'running')) \
             OR EXISTS (SELECT 1 FROM schedule_runs r JOIN schedules s ON s.id = r.schedule_id \
             WHERE s.project_id = ?1 AND r.state IN ('queued', 'starting', 'running')) \
             OR EXISTS (SELECT 1 FROM plan_merges q JOIN plans l ON l.id = q.plan_id \
             WHERE l.project_id = ?1 AND q.reason = '')",
            [project.id],
            |r| r.get(0),
        )?;
        Ok(open
            || !service_queue::load_queue(&self.conn, "t.project_id = ?1 AND q.reason = ''", project.id)?.is_empty()
            || self.run_candidates(key)?.iter().any(|c| c.blocked.is_none()))
    }

    /// The projects that are over their budget of today, with the reason.
    pub fn over_day_budget(&self) -> Result<HashMap<String, String>, Error> {
        let mut found = HashMap::new();
        for project in self.list_projects()? {
            let wf = load_workflow(&self.conn, project.id)?;
            if let Some(reason) = service_session::day_budget(&self.conn, project.id, &wf)? {
                found.insert(project.key, reason);
            }
        }
        Ok(found)
    }

    /// The cards that the workflow of the project can start, also the blocked ones.
    pub fn run_candidates(&self, key: &str) -> Result<Vec<Candidate>, Error> {
        let project = find_project(&self.conn, key)?;
        candidates(&self.conn, &project, &load_workflow(&self.conn, project.id)?, None)
    }

    /// `run_candidates` with the usage limits of the agents and the reserve agent.
    pub fn start_candidates(&self, key: &str, config: &Config) -> Result<Vec<Candidate>, Error> {
        let project = find_project(&self.conn, key)?;
        candidates(&self.conn, &project, &load_workflow(&self.conn, project.id)?, Some(config))
    }

    /// The number of cards that `kind` would start, if the human turned it on now.
    pub fn count_rule_cards(&self, key: &str, kind: RuleKind) -> Result<usize, Error> {
        let project = find_project(&self.conn, key)?;
        let mut wf = load_workflow(&self.conn, project.id)?;
        wf.rule_mut(kind).enabled = true;
        // The review rule starts only the cards that go to review later.
        let found = if kind == RuleKind::Review { Vec::new() } else { candidates(&self.conn, &project, &wf, None)? };
        Ok(found.iter().filter(|c| c.rule == kind && c.resume.is_none()).count())
    }

    /// How many cards in `todo` each route selects, in the order of `Workflow::routes`.
    pub fn count_route_cards(&self, key: &str) -> Result<Vec<usize>, Error> {
        let project = find_project(&self.conn, key)?;
        let routes = load_workflow(&self.conn, project.id)?.routes;
        let mut counts = vec![0; routes.len()];
        for task in self.list_tasks(Some(project.id), "status:todo", None)? {
            let found = routes.iter().position(|r| r.matches(&task));
            if let Some(i) = found.filter(|_| task.agent.is_none() && !task.human) {
                counts[i] += 1;
            }
        }
        Ok(counts)
    }

    /// The rule that a new send of the card to an agent starts. `None` when the card has no
    /// such option: another status, a rule that is off, a card for a human, an archived project.
    pub fn send_rule(&self, reference: &str) -> Result<Option<RuleKind>, Error> {
        let task = find_task(&self.conn, reference)?;
        let project = find_project(&self.conn, &task.project)?;
        send_rule_in(&self.conn, &task, &project)
    }

    /// Puts a new run for `rule` in the queue, without a change of the status of the card.
    /// Only a human sends. The rule must still be the rule of `send_rule`: the check is in the
    /// transaction of the write, so a card that another actor changed cannot start the old rule. A
    /// run in `queued` without `resume_at` starts without the limits of a start by a rule,
    /// because the human asked for this run.
    pub fn send_to_agent(
        &mut self,
        actor: &Actor,
        reference: &str,
        rule: RuleKind,
        config: &Config,
    ) -> Result<(), Error> {
        human_only(actor)?;
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        let project = find_project(&tx, &task.project)?;
        if send_rule_in(&tx, &task, &project)? != Some(rule) {
            return Err(Error::Invalid(format!(
                "{reference} has no send for {} anymore; look at the card and try again",
                rule.as_str()
            )));
        }
        let active: i64 = tx.query_row(
            "SELECT COUNT(*) FROM runs WHERE task_id = ?1 AND state IN ('starting', 'running', 'queued', 'waiting')",
            [task.id],
            |r| r.get(0),
        )?;
        if active > 0 {
            return Err(Error::Invalid(format!("{reference} has a run that works; wait for its end")));
        }
        if rule != RuleKind::Review && service_session::author_session(&tx, task.id)?.is_some_and(|s| s.running) {
            return Err(Error::Invalid(format!(
                "{} works in its terminal; close the terminal or wait for its end",
                task.reference
            )));
        }
        let wf = load_workflow(&tx, project.id)?;
        if rule != RuleKind::Review {
            clear_owner(&tx, &task, actor)?;
        }
        let runs = load_runs(&tx, "WHERE r.task_id = ?1 ORDER BY r.id DESC", task.id)?;
        let escalation = should_escalate(&tx, &task, &wf, rule, &runs)?;
        let mut choice = if escalation { wf.escalation.clone() } else { new_choice(&tx, &task, &wf, rule, None)? };
        let mut reviewer = 0;
        let entry = last_entry(&tx, task.id)?.0;
        // A send to the reviewers opens a round, from the first one.
        let round = if rule == RuleKind::Review {
            pin_reviewers(&tx, task.id)?;
            // `send_rule_in` refused a card with no reviewer.
            if let Some(first) = present_reviewers(&tx, &wf, &task)?.reviewers.into_iter().next() {
                (reviewer, choice) = (first.id, first.choice);
            }
            present_round(&runs, entry).0 + 1
        } else {
            0
        };
        let new = NewRun { task_id: task.id, rule, entry, reviewer, round, escalation };
        let id = queue_run(&tx, &wf, new, choice, config)?;
        set_state(&tx, &find_run(&tx, id)?, RunState::Queued, "")?;
        tx.commit()?;
        Ok(())
    }

    /// `true` when the review run of `candidate` is the first run of its round.
    pub(crate) fn first_review_of_round(&self, candidate: &Candidate) -> Result<bool, Error> {
        if candidate.rule != RuleKind::Review {
            return Ok(false);
        }
        let runs = load_runs(&self.conn, "WHERE r.task_id = ?1 ORDER BY r.id DESC", candidate.task_id)?;
        let (_, done) = present_round(&runs, candidate.entry);
        Ok(done.iter().all(|r| r.state == RunState::Queued))
    }

    /// Takes the run of a candidate. The check and the write are in one transaction, so two
    /// dispatchers cannot start the same card. `None` when the card cannot start anymore. A new run
    /// keeps the agent with the defaults of `config`.
    pub fn claim_run(&mut self, candidate: &Candidate, config: &Config) -> Result<Option<Run>, Error> {
        let tx = self.write()?;
        let project = find_project(&tx, &candidate.project)?;
        let wf = load_workflow(&tx, project.id)?;
        if !candidates(&tx, &project, &wf, Some(config))?.iter().any(|c| c == candidate && c.blocked.is_none()) {
            return Ok(None);
        }
        let ts = now();
        let id = match candidate.resume {
            Some(id) => {
                if candidate.replaces.is_some() {
                    replace_agent(&tx, &find_run(&tx, id)?, candidate, config)?;
                }
                tx.execute("UPDATE runs SET started_at = ?1, resume_at = NULL WHERE id = ?2", params![ts, id])?;
                id
            }
            None => {
                let runs = load_runs(&tx, "WHERE r.task_id = ?1 ORDER BY r.id DESC", candidate.task_id)?;
                let round = match candidate.rule {
                    RuleKind::Review => present_round(&runs, candidate.entry).0,
                    _ => 0,
                };
                let new = NewRun {
                    task_id: candidate.task_id,
                    rule: candidate.rule,
                    entry: candidate.entry,
                    reviewer: candidate.reviewer,
                    round,
                    escalation: candidate.escalation,
                };
                queue_run(&tx, &wf, new, candidate.choice.clone(), config)?
            }
        };
        set_state(&tx, &find_run(&tx, id)?, RunState::Starting, "")?;
        let run = find_run(&tx, id)?;
        if let Some(limit) = &candidate.replaces {
            let what = if candidate.resume.is_some() { "continues with a new conversation" } else { "starts" };
            let line = format!("{limit}; {} {what}", run.choice.agent);
            service_comment::insert_log(&tx, run.task_id, (HUMAN, HUMAN), &line, ts)?;
            record(&tx, "task.log", project.id, Some(run.task_id))?;
        }
        tx.commit()?;
        Ok(Some(run))
    }

    /// Saves the folder of the run.
    pub fn set_run_folder(&mut self, id: i64, folder: &Path, branch: Option<&str>) -> Result<(), Error> {
        let tx = self.write()?;
        let run = find_run(&tx, id)?;
        tx.execute(
            "UPDATE runs SET folder = ?1, branch = ?2 WHERE id = ?3",
            params![folder.to_string_lossy(), branch, id],
        )?;
        set_state(&tx, &run, run.state, &run.reason)?;
        tx.commit()?;
        Ok(())
    }

    /// Saves whether the agent of the run starts in the sandbox.
    pub(crate) fn set_run_sandbox(&mut self, id: i64, on: bool) -> Result<(), Error> {
        let tx = self.write()?;
        let run = find_run(&tx, id)?;
        tx.execute("UPDATE runs SET sandbox = ?1 WHERE id = ?2", params![on, id])?;
        set_state(&tx, &run, run.state, &run.reason)?;
        tx.commit()?;
        Ok(())
    }

    /// The process of the run starts. `false` when the run does not wait for a process.
    pub fn begin_run(&mut self, id: i64) -> Result<bool, Error> {
        let tx = self.write()?;
        let run = find_run(&tx, id)?;
        if run.state != RunState::Starting {
            return Ok(false);
        }
        set_state(&tx, &run, RunState::Running, "")?;
        tx.commit()?;
        Ok(true)
    }

    /// The process of the run ended, or did not start. `reason` is for a run that did not finish.
    pub fn end_run(&mut self, id: i64, reason: &str) -> Result<(), Error> {
        self.end_run_from(id, None, reason)
    }

    /// `end_run` for the process that started at `started_at`. A run that started again since then
    /// has a new process, so the end of the old process does not change it.
    pub fn end_run_from(&mut self, id: i64, started_at: Option<i64>, reason: &str) -> Result<(), Error> {
        let tx = self.write()?;
        let run = find_run(&tx, id)?;
        if started_at.is_some_and(|at| at != run.started_at) {
            return Ok(());
        }
        let mut changed = free_slot(&tx, &run)?;
        // A queued run has no process: a new start waits already.
        if run.state.active()
            && run.state != RunState::Queued
            && let Some((state, reason)) = next_state(&tx, &run, false, reason)?
        {
            let (state, reason) =
                if state == RunState::Failed { failed_state(&tx, &run, &reason)? } else { (state, reason) };
            set_state(&tx, &run, state, &reason)?;
            close_round(&tx, run.task_id, None)?;
            changed = true;
        }
        if changed {
            tx.commit()?;
        }
        Ok(())
    }

    /// The CLI of the run ended at its usage limit: the run waits in the queue until `until`,
    /// and no agent of this CLI starts before. `false` when the run did not fail.
    pub(crate) fn wait_for_limit(&mut self, id: i64, started_at: i64, until: i64) -> Result<bool, Error> {
        let tx = self.write()?;
        let run = find_run(&tx, id)?;
        let failed = run.state.active()
            && run.state != RunState::Queued
            && run.started_at == started_at
            && matches!(next_state(&tx, &run, false, "")?, Some((RunState::Failed, _)));
        if failed {
            tx.execute("UPDATE runs SET resume_at = ?1 WHERE id = ?2", [until, id])?;
            set_state(&tx, &run, RunState::Queued, &limit_text(&run.choice.limit_key(), until))?;
            close_round(&tx, run.task_id, None)?;
        }
        service_session::save_limit(&tx, &run.choice.limit_key(), until)?;
        tx.commit()?;
        Ok(failed)
    }

    /// The last write on the card of a run. `None` while the card waits for the human.
    pub(crate) fn card_activity(&self, task_id: i64) -> Result<Option<i64>, Error> {
        Ok(self.conn.query_row(
            "SELECT CASE WHEN t.status <> 'awaiting_human' THEN MAX(t.updated_at, COALESCE( \
               (SELECT created_at FROM events WHERE task_id = t.id ORDER BY seq DESC LIMIT 1), 0)) END \
             FROM tasks t WHERE t.id = ?1",
            [task_id],
            |r| r.get(0),
        )?)
    }

    /// `true` when the card of a run is complete. The state of the run can come later, because a dispatcher writes it.
    pub fn run_finished(&self, id: i64) -> Result<bool, Error> {
        let run = self.run(id)?;
        let done = || Ok(matches!(next_state(&self.conn, &run, true, "")?, Some((RunState::Done, _))));
        if run.state.active() { done() } else { Ok(run.state == RunState::Done) }
    }

    /// Updates the active runs from their cards and their processes. `alive` is `true` when the
    /// process of the run holds its lock.
    pub fn settle_runs(&mut self, alive: impl Fn(i64) -> bool) -> Result<(), Error> {
        for run in self.active_runs()? {
            let process =
                alive(run.id) || (run.state == RunState::Starting && now() - run.started_at < START_GRACE_SECS);
            // The read is cheap. The write lock is only for a change.
            if next_state(&self.conn, &run, process, "")?.is_none() {
                continue;
            }
            let tx = self.write()?;
            let current = find_run(&tx, run.id)?;
            if current.state == run.state
                && current.started_at == run.started_at
                && let Some((state, reason)) = next_state(&tx, &current, process, "the agent process stopped")?
            {
                let (state, reason) =
                    if state == RunState::Failed { failed_state(&tx, &current, &reason)? } else { (state, reason) };
                set_state(&tx, &current, state, &reason)?;
                if process && state == RunState::Cancelled {
                    keep_slot(&tx, &current)?;
                }
                close_round(&tx, current.task_id, None)?;
                tx.commit()?;
            }
        }
        // The process can end with no word, for example after a kill.
        for run in load_runs(&self.conn, "WHERE r.stopping = ?1", 1)? {
            if !alive(run.id) {
                let tx = self.write()?;
                free_slot(&tx, &run)?;
                tx.commit()?;
            }
        }
        Ok(())
    }

    /// Moves a failed headless run in the queue for its one automatic retry after the end of its
    /// conversation. A conversation that is not saved stays failed.
    pub(crate) fn retry_stopped_runs(&mut self) -> Result<(), Error> {
        let stopped = load_runs(
            &self.conn,
            "WHERE r.id > ?1 AND r.state = 'failed' AND r.retried = 0 AND r.mode = 'headless' \
             AND r.reason = 'the agent process stopped'",
            0,
        )?;
        for run in stopped {
            let tx = self.write()?;
            let current = find_run(&tx, run.id)?;
            if current.state != RunState::Failed || current.retried || !current.can_continue {
                continue;
            }
            let Some((state, reason)) = next_state(&tx, &current, false, &current.reason)? else { continue };
            if state != RunState::Failed {
                continue;
            }
            let (state, reason) = failed_state(&tx, &current, &reason)?;
            if state != RunState::Queued {
                continue;
            }
            set_state(&tx, &current, state, &reason)?;
            close_round(&tx, current.task_id, None)?;
            tx.commit()?;
        }
        Ok(())
    }

    /// Starts a failed run again, or a run that waits for a usage limit. The limit of the agent
    /// goes away: the human wants a start now. The agent continues its conversation when it can. With
    /// `fresh`, it starts over with a new one. An author run then calculates its agent, its options, its mode
    /// and its member again, as a new run. A review run keeps its values.
    pub fn retry_run(&mut self, actor: &Actor, id: i64, fresh: Option<&Config>) -> Result<(), Error> {
        human_only(actor)?;
        let tx = self.write()?;
        retry_run_tx(&tx, actor, id, fresh)?;
        tx.commit()?;
        Ok(())
    }

    /// Stops a run. The process of a headless run ends itself when it sees the state.
    pub fn cancel_run(&mut self, actor: &Actor, id: i64) -> Result<(), Error> {
        human_only(actor)?;
        let tx = self.write()?;
        cancel_run_tx(&tx, id, "stopped by the human")?;
        tx.commit()?;
        Ok(())
    }

    /// The text of `{moves}` in the prompt of a run: what the agent can do with the card, with the
    /// settings of the project now.
    pub fn run_moves(&self, run: &Run) -> Result<String, Error> {
        let project = self.project(&run.project)?;
        let wf = load_workflow(&self.conn, project.id)?;
        let mut lines = vec!["The moves of this card, with the settings of the project now:".to_string()];
        if run.rule == RuleKind::Review {
            let runs = load_runs(&self.conn, "WHERE r.task_id = ?1 ORDER BY r.id DESC", run.task_id)?;
            let task = load_task(&self.conn, run.task_id)?;
            let done: Vec<&Run> = runs
                .iter()
                .filter(|r| r.rule == RuleKind::Review && (r.entry, r.round) == (run.entry, run.round))
                .collect();
            if task.plan_review {
                let plan = match task.plan {
                    Some(id) => Some(service_plan::load_plan(&self.conn, id)?),
                    None => None,
                };
                if let Some(plan) = plan {
                    let branch = service_merge::plan_branch(&self.conn, plan.id)?.map(|b| b.branch);
                    let branch = branch.unwrap_or_else(|| "the branch of the plan".into());
                    let base = Some(plan.base_branch(&wf)).filter(|base| !base.is_empty()).unwrap_or("the base branch");
                    lines.push(format!(
                        "- The diff is the whole plan: the branch {branch} against {base}. Read the whole diff of the plan, not one card."
                    ));
                    lines.push(format!("- The goal of the plan: {}", plan.goal));
                    if !plan.summary.trim().is_empty() {
                        lines.push(format!("- The decisions of the plan: {}", plan.summary.trim()));
                    }
                }
                lines.push(run_number_line(run.id));
                lines.push("- Only review_task moves the card. Do not change its status with update_task.".into());
                lines.push(if changes_return(&self.conn, &wf, &runs, run.task_id, (run.entry, run.round))? {
                    "- changes: Kartaro opens a correction card with your comment. This card waits for it, and a new review starts when the correction enters the branch of the plan.".into()
                } else {
                    "- changes: the card stays in review with your comment, and the human decides.".into()
                });
                lines.push(
                    "- approve: when all reviewers approve, the final review ends and Kartaro can merge the plan."
                        .into(),
                );
                return Ok(lines.join("\n"));
            }
            let round = present_reviewers(&self.conn, &wf, &task)?;
            let required = required_reviewers(&round, &done, task.status_at);
            let next = required.iter().any(|r| r.id != run.reviewer && !approved(&done, r.id));
            let parallel = wf.review_order == ReviewOrder::Parallel;
            let count = required.len();
            if count > 1 {
                let after = match () {
                    () if parallel => " The reviewers work at the same time.",
                    () if next => " The next reviewer starts after your approve.",
                    () => "",
                };
                lines.push(format!("- All {count} reviewers must approve. Your approve is 1 of {count}.{after}"));
            }
            lines.push(run_number_line(run.id));
            // The check that passed on the latest code round. The reviewer does not run it again.
            let secs: Option<u32> = self.conn.query_row(
                "SELECT (SELECT check_secs FROM code_rounds WHERE task_id = ?1 ORDER BY round DESC LIMIT 1)",
                [run.task_id],
                |r| r.get(0),
            )?;
            let commands = check_commands_text(&project);
            if !project.checks.is_empty()
                && let Some(secs) = secs
            {
                lines.push(format!(
                    "- The check {commands} passed on the latest code round ({secs} s). Do not run that command again. \
                     Run only a specific test that helps you to confirm a defect."
                ));
            }
            lines.push("- Only review_task moves the card. Do not change its status with update_task.".into());
            lines.push(if changes_return(&self.conn, &wf, &runs, run.task_id, (run.entry, run.round))? {
                let wait = if parallel && count > 1 { " after the other reviewers at work end" } else { "" };
                format!("- changes: the card goes back to todo{wait}, and an agent corrects the code.")
            } else {
                "- changes: the card stays in review with your comment, and the human decides.".into()
            });
            lines.push(if next && !parallel {
                "- approve: the card stays in review, and the next reviewer starts.".into()
            } else if wf.auto_approve {
                let all = if next { "When all reviewers approve, " } else { "" };
                format!("- approve: {all}Kartaro can merge the code and move the card to done with no look of a human.")
            } else {
                "- approve: the card stays in review, and the human decides about the merge.".into()
            });
            return Ok(lines.join("\n"));
        }
        lines.push("- doing: when you start.".into());
        let mut review = "- review: when the work is done.".to_string();
        if !project.checks.is_empty() {
            let commands = check_commands_text(&project);
            let (what, failed) = if project.checks.len() == 1 { ("check", "it") } else { ("checks", "one") };
            review += &if service_check::runs_later(&self.conn, run.task_id)? {
                format!(
                    " End your work after the move. Kartaro then runs the {what} {commands}. If {failed} fails, the card goes back to todo."
                )
            } else {
                format!(" Kartaro first runs the {what} {commands}. If {failed} fails, the card does not move.")
            };
        }
        let task = load_task(&self.conn, run.task_id)?;
        let agent = round_of(&self.conn, &wf, project.id, task.reviewers.as_ref())?.on;
        review += if agent { " Then an agent reviews the code." } else { " Then the human reviews the code." };
        lines.push(review);
        lines.push(if project.agents_can_finish {
            "- done and archived: the project permits them, but this work ends in review.".into()
        } else {
            "- done and archived: Kartaro refuses them.".into()
        });
        lines.push("- todo and backlog: they stop your work. Do not use them.".into());
        lines.push("- awaiting_human: only ask_human sets it.".into());
        // The open steps are only text: the move to `review` does not need them.
        let open = task.steps.iter().filter(|step| !step.done).count();
        if open > 0 {
            lines.push(format!(
                "- This card has {open} open steps. Mark each step as done with `update_task` when you finish \
                 it, and before the move to `review`. `steps` replaces the full list: send all the steps."
            ));
        }
        Ok(lines.join("\n"))
    }

    /// The verdict of the reviewer agent. The card needs an active review run; `run` selects it when the card
    /// has more than one. With `Changes` the card goes back to `todo` while the project has review rounds
    /// left, after the other reviewers at work end; else it stays in review.
    pub fn review_task(
        &mut self,
        actor: &Actor,
        reference: &str,
        verdict: Verdict,
        comment: &str,
        run: Option<i64>,
        points: &[ReviewPoint],
    ) -> Result<Task, Error> {
        actor.check()?;
        let comment = comment.trim();
        if !comment.is_empty() {
            check_comment(comment)?;
        } else if verdict == Verdict::Changes && points.is_empty() {
            return Err(Error::Invalid("`changes` needs a comment".into()));
        }
        check_review_points(points)?;
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        let runs = load_runs(&tx, "WHERE r.task_id = ?1 ORDER BY r.id DESC", task.id)?;
        let run = verdict_run(&task.reference, &runs, run)?;
        // A verdict can come while another reviewer asks the human.
        let asked = task.status == Status::AwaitingHuman && service_question::asked_in_review(&tx, task.id)?;
        if task.status != Status::Review && !asked {
            return Err(Error::Invalid(format!("{} is not in review; end your work", task.reference)));
        }
        let wf = load_workflow(&tx, task.project_id)?;
        let last: Option<(i64, i64, Option<String>)> = tx
            .query_row(
                "SELECT id, round, patch FROM code_rounds WHERE task_id = ?1 ORDER BY round DESC LIMIT 1",
                [task.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let mut notes = Vec::new();
        let mut outside = Vec::new();
        for point in points {
            let file = point.file.trim();
            let end = point.end_line.unwrap_or(point.line);
            let at = last.as_ref().and_then(|(id, round, patch)| {
                patch.as_deref().and_then(|patch| diff::line_ref(patch, *id, *round, file, point.line, end))
            });
            match at {
                Some(at) => {
                    let body = point.text.trim().to_string();
                    notes.push((LineNote { at, body }, point.severity));
                }
                None => {
                    let lines =
                        if end != point.line { format!("{}-{end}", point.line) } else { point.line.to_string() };
                    outside.push(format!("{file}:{lines}: {}", point.text.trim()));
                }
            }
        }
        let mut summary = comment.trim().to_string();
        if !outside.is_empty() {
            if !summary.is_empty() {
                summary.push_str("\n\n");
            }
            summary.push_str(&outside.join("\n"));
        }
        let body = format!("Review: {}\n\n{}", verdict.as_str(), summary).trim_end().to_string();
        check_comment(&body)?;
        let up = TaskUpdate { comment: Some(body), ..Default::default() };
        let mut updated = update_task_tx(&tx, actor, &task.reference, up)?;
        let ts = now();
        for (note, severity) in &notes {
            insert_note(&tx, task.id, actor, note, Some(*severity), ts)?;
        }
        if !notes.is_empty() {
            record(&tx, "comment.added", task.project_id, Some(task.id))?;
        }
        // The reviewer read the last code round: it is the base of the changes of its next review.
        let code_round = last.as_ref().map_or(0, |(id, _, _)| *id);
        tx.execute(
            "UPDATE runs SET verdict = ?1, code_round = ?2 WHERE id = ?3",
            params![verdict.as_str(), code_round, run.id],
        )?;
        // `settle_runs` ends a headless run when its process ends.
        if !run.headless() {
            set_state(&tx, run, RunState::Done, "")?;
        }
        if task.plan_review && !asked {
            service_plan_review::review_verdict(&tx, &task, run, verdict, comment, &wf)?;
            let updated = load_task(&tx, task.id)?;
            tx.commit()?;
            return Ok(updated);
        }
        if task.plan_review {
            // `settle_review` does it after the answer.
            tx.commit()?;
            return Ok(updated);
        }
        // An approval can be the last verdict after the `changes` of another reviewer.
        let own = (verdict == Verdict::Changes).then_some(actor);
        if let Some(moved) = close_round(&tx, task.id, own)? {
            updated = moved;
        }
        let done = present_round(&runs, run.entry).1;
        let required = required_reviewers(&present_reviewers(&tx, &wf, &task)?, &done, task.status_at);
        let completes = !required.is_empty() && required.iter().all(|r| r.id == run.reviewer || approved(&done, r.id));
        if verdict == Verdict::Approve && wf.auto_approve && completes {
            // The dispatcher merges the card. An older approval loses its mark: a second approval of
            // the card moves it to `done` before its merge.
            tx.execute("UPDATE runs SET auto_approve = (id = ?1) WHERE task_id = ?2", [run.id, task.id])?;
        }
        tx.commit()?;
        Ok(updated)
    }

    /// The dependencies of a task that are finished, for the branch check of the worktrees.
    /// A dependency in the same plan with one agent is not in the list: both cards have one branch.
    /// A dependency in the same plan with one branch is in the list with `same_plan`: its code must be
    /// in the branch of the plan. A card out of that plan waits for the branch of the plan in the
    /// base branch, so the name of the plan is the name of the dependency: a squash of the plan counts too.
    /// The cards of the plans that the plan of the task waits for are also dependencies.
    pub fn finished_dependencies(&self, task_id: i64) -> Result<Vec<Dependency>, Error> {
        let plan = same_agent_plan(&self.conn, task_id)?;
        let shared = shared_branch_plan(&self.conn, task_id)?;
        let mut stmt = self.conn.prepare_cached(
            "SELECT t.id, p.key, t.number FROM tasks t JOIN projects p ON p.id = t.project_id \
             WHERE (t.id IN (SELECT waits_on_id FROM task_deps WHERE task_id = ?1) OR t.parent_id = ?1 \
             OR t.plan_id IN (SELECT d.waits_on_id FROM tasks c JOIN plan_deps d ON d.plan_id = c.plan_id WHERE c.id = ?1)) \
             AND t.status IN ('done', 'archived') AND t.project_id = (SELECT project_id FROM tasks WHERE id = ?1)",
        )?;
        let rows = stmt.query_map([task_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        let mut list = Vec::new();
        for (id, project, number) in rows.collect::<Result<Vec<(i64, String, i64)>, _>>()? {
            let other = same_agent_plan(&self.conn, id)?;
            if other.is_some() && other == plan {
                continue;
            }
            let branch = shared_branch_plan(&self.conn, id)?;
            let (name, same_plan) = match branch {
                Some(id) if Some(id) == shared => (worktree_name(&project, number, None), true),
                // A card out of the plan waits for the branch of the plan.
                Some(id) => (worktree_name(&project, number, Some(id)), false),
                None => (worktree_name(&project, number, other), false),
            };
            list.push(Dependency { name, project, number, same_plan });
        }
        Ok(list)
    }

    /// The name of the worktree of a card. All the cards of a plan with one agent have one.
    pub fn card_worktree(&self, reference: &str) -> Result<String, Error> {
        let task = find_task(&self.conn, reference)?;
        Ok(worktree_name(&task.project, task.number, same_agent_plan(&self.conn, task.id)?))
    }

    /// `true` when an agent of the project of `key` used the branch of a worktree before.
    pub(crate) fn knows_branch(&self, key: &str, branch: &str) -> Result<bool, Error> {
        let project = find_project(&self.conn, key)?.id;
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM card_worktrees w JOIN tasks t ON t.id = w.task_id WHERE t.project_id = ?1 AND w.branch = ?2)",
            params![project, branch],
            |r| r.get(0),
        )?)
    }

    /// The branch of the plan of a card. A plan with one agent has one worktree. The cards of a
    /// plan with many agents share one branch. `None`: the card starts at the base branch.
    pub(crate) fn plan_branch(&self, task_id: i64) -> Result<Option<String>, Error> {
        if let Some(name) = self.shared_plan(task_id)? {
            return Ok(Some(crate::worktree::branch(&name)));
        }
        let task = load_task(&self.conn, task_id)?;
        Ok(same_agent_plan(&self.conn, task_id)?.map(|id| crate::worktree::branch(&plan_name(&task, id))))
    }

    /// The name of the branch of the plan of a card, when the cards of the plan share it. The
    /// plan has no worktree. `None`: the card has no such plan.
    pub(crate) fn shared_plan(&self, task_id: i64) -> Result<Option<String>, Error> {
        let task = load_task(&self.conn, task_id)?;
        Ok(shared_branch_plan(&self.conn, task_id)?.map(|id| plan_name(&task, id)))
    }

    /// `true` when a card of the plan of the card started in a worktree before. Then the branch of the
    /// plan is the work of the plan, not old work.
    pub(crate) fn plan_started(&self, task_id: i64) -> Result<bool, Error> {
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM card_worktrees w JOIN tasks t ON t.id = w.task_id JOIN tasks c ON c.plan_id = t.plan_id \
             WHERE c.id = ?1)",
            [task_id],
            |r| r.get(0),
        )?)
    }

    /// The worktree folders of the finished cards: the run (`None`: "Run agent"), the task and the folder.
    /// The folder of a plan is in the list when all the cards of the plan are finished. A folder
    /// where a "Run agent" works is not in the list.
    pub fn finished_worktrees(&self) -> Result<Vec<(Option<i64>, String, PathBuf)>, Error> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT w.run_id, p.key || '#' || t.number, w.folder FROM card_worktrees w JOIN tasks t ON t.id = w.task_id \
             JOIN projects p ON p.id = t.project_id WHERE w.folder IS NOT NULL AND NOT EXISTS (SELECT 1 FROM \
             agent_sessions s WHERE s.task_id IS NOT NULL AND s.folder = w.folder AND s.ended_at IS NULL) \
             AND t.status IN ('done', 'archived') AND NOT EXISTS \
             (SELECT 1 FROM runs a WHERE a.task_id = t.id AND a.state IN {ACTIVE_RUNS}) AND NOT {OPEN_PLAN_SQL}"
        ))?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, PathBuf::from(r.get::<_, String>(2)?))))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

/// The line of `{moves}` that tells a reviewer its run.
pub(crate) fn run_number_line(id: i64) -> String {
    format!(
        "- Call review_task with run = {id}. It is the number of your run. To ask the human a question, call \
         ask_human with the same run."
    )
}

/// The run that gets the verdict: the run `id`, or else the only review run that waits for a verdict.
/// `runs` are all the runs of the card.
fn verdict_run<'a>(reference: &str, runs: &'a [Run], id: Option<i64>) -> Result<&'a Run, Error> {
    let open = |r: &Run| matches!(r.state, RunState::Starting | RunState::Running);
    if let Some(id) = id {
        let wrong = |why: &str| Error::Invalid(format!("the run {id} {why}"));
        let run = runs.iter().find(|r| r.id == id).ok_or_else(|| wrong(&format!("is not a run of {reference}")))?;
        return match () {
            () if run.rule != RuleKind::Review => Err(wrong("is not a review run")),
            () if run.verdict.is_some() => Err(wrong("has a verdict already")),
            () if !open(run) => Err(wrong("is not active")),
            () => Ok(run),
        };
    }
    let mut found = runs.iter().filter(|r| r.rule == RuleKind::Review && r.verdict.is_none() && open(r));
    match (found.next(), found.next()) {
        (Some(run), None) => Ok(run),
        (None, _) => Err(Error::Forbidden(format!("{reference} has no active review run; end your work"))),
        _ => Err(Error::Invalid(format!(
            "{reference} has more than one active review run; give `run`, the number of your run in your prompt"
        ))),
    }
}

/// `Ok` when `run` is a review run of the card that waits for its verdict, and the card is in `review`.
pub(super) fn check_review_run(conn: &Connection, task: &Task, run: i64) -> Result<(), Error> {
    let runs = load_runs(conn, "WHERE r.task_id = ?1 ORDER BY r.id DESC", task.id)?;
    verdict_run(&task.reference, &runs, Some(run))?;
    if task.status != Status::Review {
        return Err(Error::Invalid(format!("{} is not in review; end your work", task.reference)));
    }
    Ok(())
}

/// Applies the verdicts that came while the card waited for an answer.
pub(super) fn settle_review(tx: &Transaction, task_id: i64) -> Result<(), Error> {
    let task = load_task(tx, task_id)?;
    if !task.plan_review {
        close_round(tx, task_id, None)?;
        return Ok(());
    }
    let runs = load_runs(tx, "WHERE r.task_id = ?1 ORDER BY r.id DESC", task_id)?;
    let (_, done) = present_round(&runs, last_entry(tx, task_id)?.0);
    let changes = done.iter().find(|r| r.verdict == Some(Verdict::Changes));
    let Some(run) = changes.or_else(|| done.iter().find(|r| r.verdict.is_some())) else { return Ok(()) };
    let comment: Option<String> = tx
        .query_row(
            "SELECT body FROM comments WHERE task_id = ?1 AND body LIKE 'Review: changes%' ORDER BY id DESC LIMIT 1",
            [task_id],
            |r| r.get(0),
        )
        .optional()?;
    let comment = comment.unwrap_or_default();
    let comment = comment.trim_start_matches("Review: changes").trim_start();
    let wf = load_workflow(tx, task.project_id)?;
    let verdict = run.verdict.unwrap_or(Verdict::Approve);
    service_plan_review::review_verdict(tx, &task, run, verdict, comment, &wf)
}

fn human_only(actor: &Actor) -> Result<(), Error> {
    match actor {
        Actor::Human => Ok(()),
        Actor::Agent(_) => Err(Error::Forbidden("agents cannot start or stop a run".into())),
    }
}
