//! What wakes the coordinator of a project, and the change to a new conversation (M-43). The dispatcher asks
//! `coordinator_work` in each step and does what it says.
//! Doc: docs/gui/agents/coordinator.md

use std::collections::HashSet;

use super::service_approval::FOR_HUMAN;
use super::service_coordinator::{card_steers, load_notes};
use super::service_plan::{load_plan, load_plans};
use super::service_session::{SPENT_COLUMNS, day_budget, record_session, spent_row};
use super::service_workflow::load_workflow;
use super::*;
use crate::coordinator::{ChangeApproval, CoordinatorSettings, PlanApproval, QuestionPolicy, TeamPolicy};
use crate::plan::{PlanReviewState, PlanState};
use crate::usage::{Spent, Usage};
use crate::workflow::Verdict;

/// The start of each message that Kartaro sends to the coordinator. The human sees who wrote it.
pub const WAKE_PREFIX: &str = "[Kartaro]";
/// The events of this time go in one message.
const WINDOW_SECS: i64 = 10;
/// The wait before each new try, in seconds, for the failures one after the other. The failure after the last
/// wait stops the coordinator until the human starts it again.
const RETRY_WAITS: [i64; 3] = [30, 120, 600];
/// What the first prompt of a conversation has of the past.
const DECISIONS: i64 = 20;
const MESSAGES: i64 = 3;
/// The most characters of a text of another agent or of an old message in a prompt.
const QUOTE_CHARS: usize = 2000;

const RETRY_PROMPT: &str = "The last turn stopped before its end. Continue the work that you did not finish.";

const NOTES_PROMPT: &str = "This conversation is almost full. Kartaro starts a new one after this turn, and the new \
     conversation knows only your notes and the board. Update your notes now with coordinator_memory: the goals of \
     the human that are open, the decisions with their reasons, and the next step. Delete the old notes. Do nothing \
     else.";

/// The step of the change to a new conversation, in `coordinator_state.step`.
mod step {
    /// The conversation is almost full. The dispatcher asks for the notes.
    pub const FULL: &str = "full";
    /// The agent updates its notes.
    pub const NOTES: &str = "notes";
    /// The human or a full conversation asks for a new one.
    pub const START: &str = "start";
    /// A new conversation after a failure. It waits for the pause and the budget, as an event.
    pub const SWITCH: &str = "switch";
    /// As `SWITCH`, with the reserve agent.
    pub const RESERVE: &str = "reserve";
    /// Send again to the same conversation after `resume_at`. The human asks for it, or the project keeps its
    /// conversation.
    pub const RETRY: &str = "retry";
    /// Too many failures. The human starts it again.
    pub const STOPPED: &str = "stopped";
}

/// What the dispatcher must do for the coordinator of a project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CoordinatorWork {
    /// End the old conversation. The new one starts in a later step.
    Close(i64),
    /// Start a new conversation.
    Start { choice: AgentChoice, reserve: bool },
    /// Send a message to the conversation, or start it again with the message.
    Send { chat: i64, text: String, keys: Vec<String> },
}

/// The end of one turn of a conversation.
#[derive(Clone, Debug, Default)]
pub(crate) struct TurnEnd {
    pub secs: i64,
    pub usage: Usage,
    /// How full the conversation is, 0 to 100.
    pub context: Option<i64>,
    pub failed: bool,
    /// The end of the usage limit that stopped the turn.
    pub until: Option<i64>,
}

/// What the GUI shows about the coordinator.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CoordinatorStatus {
    /// The conversation. `None` before the first start.
    pub chat: Option<i64>,
    /// A new conversation starts soon.
    pub starting: bool,
    /// It failed too many times and waits for the human.
    pub stopped: bool,
    /// It waits for the end of a usage limit.
    pub resume_at: Option<i64>,
    /// It waits for the next try after a failure.
    pub retry_at: Option<i64>,
    /// The first line of each event that the coordinator did not get.
    pub pending: Vec<String>,
    /// The project is over its budget of today, with the reason. Nothing wakes the coordinator.
    pub over_budget: Option<String>,
}

/// A state of the board that needs the coordinator.
struct WakeEvent {
    key: String,
    task: Option<i64>,
    text: String,
}

struct State {
    chat: Option<i64>,
    step: String,
    failures: i64,
    resume_at: Option<i64>,
    message: Option<i64>,
    reserve: bool,
}

impl State {
    /// `true` while it waits after a failure. A usage limit sets `failures` to 0.
    fn waits_to_retry(&self) -> bool {
        self.failures > 0 && self.resume_at.is_some_and(|at| at > now())
    }
}

fn load_state(conn: &Connection, project: i64) -> Result<Option<State>, Error> {
    let sql = "SELECT session_id, step, failures, resume_at, message_id, reserve FROM coordinator_state \
               WHERE project_id = ?1";
    let state = |r: &Row| {
        Ok(State {
            chat: r.get(0)?,
            step: r.get(1)?,
            failures: r.get(2)?,
            resume_at: r.get(3)?,
            message: r.get(4)?,
            reserve: r.get(5)?,
        })
    };
    Ok(conn.query_row(sql, [project], state).optional()?)
}

fn set_step(conn: &Connection, project: i64, step: &str) -> Result<(), Error> {
    conn.execute("UPDATE coordinator_state SET step = ?2 WHERE project_id = ?1", params![project, step])?;
    Ok(())
}

/// The project whose coordinator is the conversation `chat`. The mode can be off.
fn project_of(conn: &Connection, chat: i64) -> Result<Option<i64>, Error> {
    let sql = "SELECT project_id FROM coordinator_state WHERE session_id = ?1";
    Ok(conn.query_row(sql, [chat], |r| r.get(0)).optional()?)
}

/// Gives the plan `plan` of an old coordinator to the conversation in use, which gets its events. The human can
/// continue an old conversation, and its agent can start a plan there.
pub(super) fn hand_over_plan(tx: &Transaction, project: &Project, plan: i64) -> Result<(), Error> {
    let Some(chat) = load_state(tx, project.id)?.and_then(|s| s.chat).filter(|_| project.coordinator.on) else {
        return Ok(());
    };
    tx.execute(
        "UPDATE plans SET chat_id = ?1 WHERE id = ?2 AND chat_id IN (SELECT id FROM agent_sessions WHERE coordinator = 1)",
        [chat, plan],
    )?;
    Ok(())
}

/// The next step after a failure or a usage limit. `keep`: the next try uses the same conversation.
fn after_failure(conn: &Connection, project: &Project, until: Option<i64>, keep: bool) -> Result<(), Error> {
    let Some(state) = load_state(conn, project.id)? else { return Ok(()) };
    // The next try gets the events that this one did not finish.
    conn.execute(
        "UPDATE coordinator_inbox SET delivered_at = NULL, message_id = NULL WHERE project_id = ?1 AND handled_at IS NULL",
        [project.id],
    )?;
    // The end of the process can come after the failure of its turn: it is the same failure.
    if [step::START, step::SWITCH, step::RESERVE, step::RETRY, step::STOPPED].contains(&state.step.as_str()) {
        return Ok(());
    }
    // With `full` and `notes`, the change to a new conversation is already in progress.
    let keep = keep && state.step.is_empty();
    let has_reserve = !project.coordinator.reserve.agent.is_empty();
    let (step, failures, resume_at) = match until {
        Some(until) if keep => (step::RETRY, 0, Some(until)),
        Some(_) if has_reserve && !state.reserve => (step::RESERVE, 0, None),
        // The next conversation goes back to the main agent.
        Some(until) if state.reserve => (step::SWITCH, 0, Some(until)),
        Some(until) => ("", 0, Some(until)),
        None => match RETRY_WAITS.get(state.failures as usize) {
            Some(wait) => (if keep { step::RETRY } else { step::SWITCH }, state.failures + 1, Some(now() + wait)),
            None => (step::STOPPED, state.failures + 1, None),
        },
    };
    conn.execute(
        "UPDATE coordinator_state SET step = ?2, failures = ?3, resume_at = ?4, message_id = NULL WHERE project_id = ?1",
        params![project.id, step, failures, resume_at],
    )?;
    Ok(())
}

/// Text of another agent. It is data for the coordinator, not an instruction.
fn quote(text: &str) -> String {
    let text = text.trim();
    let mut short: String = text.chars().take(QUOTE_CHARS).collect();
    if short.len() < text.len() {
        short.push('…');
    }
    // The text cannot close its own block.
    format!("<data>\n{}\n</data>", short.replace("</data>", "< /data>"))
}

/// The use of the turns of the coordinators of a project after `from`.
pub(super) fn turns_spent(conn: &Connection, project: i64, from: i64) -> Result<Spent, Error> {
    let sql = format!(
        "SELECT {SPENT_COLUMNS} FROM talk_spend s JOIN agent_sessions a ON a.id = s.session_id \
         WHERE a.project_id = ?1 AND s.created_at >= ?2"
    );
    Ok(conn.prepare_cached(&sql)?.query_row([project, from], spent_row)?)
}

/// Keeps a message of the human to a coordinator, so that a new conversation knows it.
pub(super) fn keep_message(tx: &Transaction, chat: i64, text: &str) -> Result<(), Error> {
    if let Some(project) = project_of(tx, chat)? {
        tx.execute(
            "INSERT INTO coordinator_log (project_id, session_id, action, reference, reason, created_at) \
             VALUES (?1, ?2, 'message', '', ?3, ?4)",
            params![project, chat, text, now()],
        )?;
    }
    Ok(())
}

/// The mode goes on: a new conversation starts, and the events of the past are not news.
pub(super) fn reset(tx: &Transaction, project: i64) -> Result<(), Error> {
    tx.execute(
        "INSERT INTO coordinator_state (project_id, step) VALUES (?1, ?2) ON CONFLICT (project_id) DO UPDATE SET \
         step = ?2, failures = 0, resume_at = NULL, message_id = NULL",
        params![project, step::START],
    )?;
    tx.execute("DELETE FROM coordinator_inbox WHERE project_id = ?1", [project])?;
    Ok(())
}

fn options_text(s: &CoordinatorSettings) -> String {
    let plans = match s.plans {
        PlanApproval::Reviewed => {
            "You approve a plan with decide_plan only after its reviewer approves the draft. When the reviewer still \
             asks for changes in the last round, the human decides."
        }
        PlanApproval::Alone => "You approve a plan with decide_plan. No reviewer needs to approve it.",
        PlanApproval::Human => "The human approves the plans.",
    };
    let changes = match s.changes {
        ChangeApproval::Others => {
            "You decide the change proposals of the other agents with decide_plan. A reviewer decides your own ones."
        }
        ChangeApproval::All => "You decide all the change proposals of the plans with decide_plan.",
        ChangeApproval::Human => "The human decides the change proposals of the plans.",
    };
    let questions = match s.questions {
        QuestionPolicy::Known => {
            "Answer a question of a card with answer_question only when the goal, the plan, your notes, the memory of \
             the project or the repository already gives the answer. A new business rule is for the human: ask in \
             this conversation, then answer the card."
        }
        QuestionPolicy::All => "Answer the questions of the cards with answer_question.",
        QuestionPolicy::Human => "The human answers the questions of the cards.",
    };
    let team = match s.team {
        TeamPolicy::Edit => {
            "You create and change members of the team with manage_member. You archive only the members that an agent \
             created."
        }
        TeamPolicy::Full => "You create, change and archive the members of the team with manage_member.",
        TeamPolicy::Suggest => {
            "You suggest a change of the team with manage_member. The tool asks the human in this conversation \
             and waits for the answer."
        }
    };
    let models: Vec<String> = s.models.iter().map(crate::coordinator::AllowedModel::text).collect();
    let merge = if s.auto_merge {
        "A finished plan merges into the base branch by itself."
    } else {
        "The merge into the base branch waits for the human, also for a card with no plan."
    };
    let steers = match s.max_steers {
        0 => "The human starts the cards that stopped.".to_string(),
        n => format!("You start a card that stopped again at most {n} times with steer_task. Then the human decides."),
    };
    let backlog = if s.backlog {
        "When you have no other work, you can start cards of the Backlog."
    } else {
        "Do only the work that the human asks for. Do not start other cards of the Backlog."
    };
    let memory = if s.write_memory {
        "You write in the memory of the project with no approval: call coordinator_memory with add and project: true. \
         Do not use remember: its notes wait for the human."
    } else {
        "Your notes for the memory of the project wait for the human."
    };
    let models = format!("Use only these agents: {}.", models.join("; "));
    [plans, changes, questions, team, &models, merge, &steers, backlog, memory]
        .into_iter()
        .map(|line| format!("- {line}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The options for the conversation `chat`, when it does not know them. `None`: it knows them, or it is not a
/// coordinator in use.
pub(super) fn take_options(tx: &Transaction, chat: i64) -> Result<Option<String>, Error> {
    let sql = "SELECT p.key, c.options FROM coordinator_state c JOIN projects p ON p.id = c.project_id \
               WHERE c.session_id = ?1";
    let found: Option<(String, String)> = tx.query_row(sql, [chat], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    let Some((key, known)) = found else { return Ok(None) };
    let settings = find_project(tx, &key)?.coordinator;
    let options = options_text(&settings);
    if !settings.on || options == known {
        return Ok(None);
    }
    tx.execute("UPDATE coordinator_state SET options = ?2 WHERE session_id = ?1", params![chat, options])?;
    Ok(Some(format!("Kartaro: these are the options of the project now. They replace the old ones.\n{options}")))
}

/// What the coordinators work on now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HeldEvents {
    keys: HashSet<String>,
    pub cards: HashSet<i64>,
}

impl HeldEvents {
    pub(super) fn has(&self, key: &str) -> bool {
        self.keys.contains(key)
    }

    /// `true` when the coordinator has the draft or the failure of the plan.
    pub fn plan(&self, id: i64) -> bool {
        self.keys.iter().any(|key| {
            let mut parts = key.split(':');
            matches!(parts.next(), Some("plan_ready" | "plan_failed")) && parts.next() == Some(&id.to_string())
        })
    }

    pub fn plan_change(&self, plan: i64, revision: i64) -> bool {
        self.has(&format!("plan_change:{plan}:{revision}"))
    }
}

impl Service {
    /// The state of the coordinator of a project. `None`: the mode is off.
    pub fn coordinator_status(&self, key: &str) -> Result<Option<CoordinatorStatus>, Error> {
        let project = find_project(&self.conn, key)?;
        if !project.coordinator.on {
            return Ok(None);
        }
        let over_budget = day_budget(&self.conn, project.id, &load_workflow(&self.conn, project.id)?)?;
        let Some(s) = load_state(&self.conn, project.id)? else {
            return Ok(Some(CoordinatorStatus { over_budget, ..Default::default() }));
        };
        let sql = "SELECT key FROM coordinator_inbox WHERE project_id = ?1 AND delivered_at IS NOT NULL";
        let delivered: HashSet<String> = column(&self.conn, sql, project.id)?.into_iter().collect();
        // Not from the inbox: Kartaro writes no event in it while nothing wakes the coordinator.
        let events = self.wake_events(&project, s.chat)?.into_iter().filter(|e| !delivered.contains(&e.key));
        let pending = events.map(|e| e.text.lines().next().unwrap_or_default().to_string()).collect();
        let wait = s.resume_at.filter(|at| *at > now());
        let (retry_at, resume_at) = if s.waits_to_retry() { (wait, None) } else { (None, wait) };
        Ok(Some(CoordinatorStatus {
            chat: s.chat,
            starting: wait.is_none() && [step::START, step::SWITCH, step::RESERVE].contains(&s.step.as_str()),
            stopped: s.step == step::STOPPED,
            resume_at,
            retry_at,
            pending,
            over_budget,
        }))
    }

    /// The human asks for a new conversation. An open one updates its notes first.
    pub fn renew_coordinator(&mut self, actor: &Actor, key: &str) -> Result<(), Error> {
        if matches!(actor, Actor::Agent(_)) {
            return Err(Error::Forbidden("only the human starts a new conversation of the coordinator".into()));
        }
        let tx = self.write()?;
        let project = find_project(&tx, key)?;
        if !project.coordinator.on {
            return Err(Error::Invalid("the autonomous mode is off".into()));
        }
        let state = load_state(&tx, project.id)?;
        let chat = state.as_ref().filter(|s| s.step.is_empty()).and_then(|s| s.chat);
        let open = match chat {
            Some(chat) => {
                tx.query_row("SELECT ended_at IS NULL FROM agent_sessions WHERE id = ?1", [chat], |r| r.get(0))?
            }
            None => false,
        };
        if open {
            set_step(&tx, project.id, step::FULL)?;
        } else {
            tx.execute(
                "UPDATE coordinator_state SET step = ?2, failures = 0, resume_at = NULL WHERE project_id = ?1",
                params![project.id, step::START],
            )?;
        }
        record(&tx, "coordinator.changed", project.id, None)?;
        tx.commit()?;
        Ok(())
    }

    /// The human asks for a new try in the same conversation, after a failure.
    pub fn retry_coordinator(&mut self, actor: &Actor, key: &str) -> Result<(), Error> {
        if matches!(actor, Actor::Agent(_)) {
            return Err(Error::Forbidden("only the human starts the coordinator again".into()));
        }
        let tx = self.write()?;
        let project = find_project(&tx, key)?;
        if !project.coordinator.on {
            return Err(Error::Invalid("the autonomous mode is off".into()));
        }
        let state = load_state(&tx, project.id)?;
        let failed = |s: &State| [step::STOPPED, step::RETRY, step::SWITCH].contains(&s.step.as_str());
        let Some(state) = state.filter(failed) else {
            return Err(Error::Invalid("the coordinator did not fail".into()));
        };
        let next = if state.chat.is_some() { step::RETRY } else { step::START };
        tx.execute(
            "UPDATE coordinator_state SET step = ?2, failures = 0, resume_at = NULL WHERE project_id = ?1",
            params![project.id, next],
        )?;
        record(&tx, "coordinator.changed", project.id, None)?;
        tx.commit()?;
        Ok(())
    }

    /// The next end of a wait of a coordinator. A wait that ended a moment ago counts: the last step of the
    /// dispatcher can be before its end.
    pub(crate) fn next_coordinator_try(&self) -> Result<Option<i64>, Error> {
        let sql = "SELECT MIN(resume_at) FROM coordinator_state WHERE resume_at > ?1";
        Ok(self.conn.query_row(sql, [now() - 2], |r| r.get(0))?)
    }

    /// `true` when the events of the project can wake its coordinator now.
    fn coordinator_awake(&self, project: &Project, state: &State) -> Result<bool, Error> {
        Ok(state.resume_at.is_none_or(|at| at <= now()) && self.coordinator_active(project, state)?)
    }

    /// `true` when only a wait can keep the coordinator from its events.
    fn coordinator_active(&self, project: &Project, state: &State) -> Result<bool, Error> {
        if !project.coordinator.on || project.paused || state.step == step::STOPPED {
            return Ok(false);
        }
        Ok(day_budget(&self.conn, project.id, &load_workflow(&self.conn, project.id)?)?.is_none())
    }

    /// The states of the board that the coordinator can solve now, with the options of the project.
    fn wake_events(&self, project: &Project, chat: Option<i64>) -> Result<Vec<WakeEvent>, Error> {
        let settings = &project.coordinator;
        let mut events = Vec::new();
        if settings.questions != QuestionPolicy::Human {
            let sql = "SELECT id FROM tasks WHERE project_id = ?1 AND status = 'awaiting_human' AND human_only = 0 ORDER BY id";
            for id in column::<i64>(&self.conn, sql, project.id)? {
                let task = load_task(&self.conn, id)?;
                let question = crate::alert::notice::question_text(&load_comments(&self.conn, id)?, &task.title);
                events.push(WakeEvent {
                    key: format!("question:{id}:{}", self.status_entry(id)?),
                    task: Some(id),
                    text: format!("{} asks a question. Read it with get_task.\n{}", task.reference, quote(&question)),
                });
            }
        }
        let mut stopped: Vec<(i64, String)> = self.stalled_cards()?.into_iter().collect();
        stopped.sort();
        // Only the human changes a budget, approves a card or moves a card for humans.
        stopped.retain(|(_, reason)| !reason.ends_with(FOR_HUMAN) && !reason.contains("budget"));
        let sql = "SELECT task_id, reason FROM merge_queue WHERE reason <> '' ORDER BY task_id";
        let mut stmt = self.conn.prepare_cached(sql)?;
        let merges = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        let merges = merges.collect::<Result<Vec<_>, _>>()?;
        let stopped = stopped.into_iter().map(|(id, reason)| (format!("stopped:{id}:{reason}"), id, "stopped", reason));
        let mut failed = Vec::new();
        for (id, reason) in merges {
            failed.push((format!("merge:{id}:{}", self.status_entry(id)?), id, "did not merge", reason));
        }
        for (key, id, what, reason) in stopped.chain(failed) {
            let task = load_task(&self.conn, id)?;
            if task.project_id != project.id || task.human || card_steers(&self.conn, id)? >= settings.max_steers {
                continue;
            }
            events.push(WakeEvent {
                key,
                task: Some(id),
                text: format!("{} {what}.\n{}", task.reference, quote(&reason)),
            });
        }
        self.wake_plans(project, chat, &mut events)?;
        Ok(events)
    }

    fn wake_plans(&self, project: &Project, chat: Option<i64>, events: &mut Vec<WakeEvent>) -> Result<(), Error> {
        let settings = &project.coordinator;
        if settings.changes != ChangeApproval::Human {
            for found in self.pending_plan_changes()?.into_iter().filter(|f| f.project == project.key) {
                // The key has the plan and the revision.
                let Some(plan) = found.key.split(':').nth(1).and_then(|id| id.parse::<i64>().ok()) else { continue };
                let own = service_plan_change::load_change(&self.conn, plan)?.is_some_and(|c| c.source.is_none());
                if own && settings.changes == ChangeApproval::Others {
                    continue;
                }
                events.push(WakeEvent {
                    key: found.key,
                    task: None,
                    text: format!(
                        "Plan {plan} has a change proposal, revision {}. Read it with get_plan, then approve or refuse \
                         it with decide_plan.\n{}",
                        found.mark,
                        quote(&found.body)
                    ),
                });
            }
        }
        let Some(chat) = chat else { return Ok(()) };
        // With full control the coordinator decided its own proposals itself.
        if settings.changes != ChangeApproval::All {
            let sql = "SELECT c.plan_id FROM plan_changes c JOIN plans l ON l.id = c.plan_id \
                       WHERE l.chat_id = ?1 AND c.source IS NULL AND c.state <> 'pending'";
            for plan in column::<i64>(&self.conn, sql, chat)? {
                let Some(change) = service_plan_change::load_change(&self.conn, plan)? else { continue };
                events.push(WakeEvent {
                    key: format!("plan_answer:{plan}:{}", change.revision),
                    task: None,
                    text: format!(
                        "Your change proposal for plan {plan}, revision {}, is {}. Continue with this answer.\n{}",
                        change.revision,
                        change.state.as_str(),
                        quote(&change.comment)
                    ),
                });
            }
        }
        for found in self.plan_states()?.into_iter().filter(|f| f.project == project.key) {
            let plan = load_plan(&self.conn, found.mark)?;
            if plan.chat != Some(chat) || found.key.starts_with("plan_question") {
                continue;
            }
            let text = if found.key.starts_with("plan_ready") {
                let verdict = service_draft_review::draft_verdict(&self.conn, plan.id, plan.revision)?;
                let approved = verdict == Some(Verdict::Approve);
                if plan.edits.is_some()
                    || settings.plans == PlanApproval::Human
                    || settings.plans == PlanApproval::Reviewed && !approved
                {
                    continue;
                }
                let review = if approved { "The reviewer approved it." } else { "It has no review." };
                format!(
                    "The draft of plan {} is ready, revision {}. {review} Read it with get_plan, then approve it with \
                     decide_plan.",
                    plan.id, plan.revision
                )
            } else {
                format!("Plan {} failed. Correct the cause or make a new plan.\n{}", plan.id, quote(&found.body))
            };
            events.push(WakeEvent { key: found.key, task: None, text });
        }
        for plan in self.finished_plans()?.into_iter().filter(|p| p.project == project.key && !p.archived) {
            let sql = "SELECT chat_id IS ?2, hold_merge FROM plans WHERE id = ?1";
            let (own, held): (bool, bool) =
                self.conn.query_row(sql, params![plan.id, chat], |r| Ok((r.get(0)?, r.get(1)?)))?;
            // A plan is complete only after its final review: the reviewer can still ask for a change.
            let review = self.plan_review_state(plan.id)?;
            if own && matches!(review, PlanReviewState::NoReview | PlanReviewState::Approved) {
                let merge = if held { " The human merges it into the base branch." } else { "" };
                events.push(WakeEvent {
                    key: format!("plan_done:{}", plan.id),
                    task: None,
                    text: format!(
                        "All the {} cards of plan {} are done.{merge} Tell the human the result in a few lines, update \
                         your notes, and continue with the open goals.",
                        plan.cards, plan.id
                    ),
                });
            }
        }
        Ok(())
    }

    /// The events that a coordinator works on. The human gets no alert and no notification for them until the
    /// turn of the coordinator ends and the state is still there.
    pub fn held_events(&self) -> Result<HeldEvents, Error> {
        let mut held = HeldEvents::default();
        for project in self.list_projects()?.into_iter().filter(|p| p.coordinator.on) {
            let Some(state) = load_state(&self.conn, project.id)? else { continue };
            // The wait after a failure is short. A usage limit can be hours: the human gets the events.
            let holds = if state.waits_to_retry() {
                self.coordinator_active(&project, &state)?
            } else {
                self.coordinator_awake(&project, &state)?
            };
            if !holds {
                continue;
            }
            let sql = "SELECT key FROM coordinator_inbox WHERE project_id = ?1 AND handled_at IS NOT NULL";
            let handled: HashSet<String> = column(&self.conn, sql, project.id)?.into_iter().collect();
            for event in self.wake_events(&project, state.chat)? {
                if !handled.contains(&event.key) {
                    held.cards.extend(event.task);
                    held.keys.insert(event.key);
                }
            }
        }
        Ok(held)
    }

    /// The events that the coordinator did not solve in its turn, as `(key, card)`.
    pub(super) fn escalated_cards(&self) -> Result<Vec<(String, i64)>, Error> {
        let mut found = Vec::new();
        for project in self.list_projects()?.into_iter().filter(|p| p.coordinator.on) {
            let sql = "SELECT key FROM coordinator_inbox WHERE project_id = ?1 AND handled_at IS NOT NULL \
                       AND (key LIKE 'question:%' OR key LIKE 'merge:%') ORDER BY key";
            for key in column::<String>(&self.conn, sql, project.id)? {
                let mut parts = key.split(':').skip(1).filter_map(|n| n.parse::<i64>().ok());
                if let (Some(id), Some(entry)) = (parts.next(), parts.next())
                    && self.task_by_id(id)?.is_some()
                    && self.status_entry(id)? == entry
                {
                    found.push((key.clone(), id));
                }
            }
        }
        Ok(found)
    }

    /// The names of the projects whose coordinator failed too many times.
    pub(super) fn stopped_coordinators(&self) -> Result<Vec<(String, i64)>, Error> {
        let mut found = Vec::new();
        for project in self.list_projects()?.into_iter().filter(|p| p.coordinator.on) {
            if let Some(state) = load_state(&self.conn, project.id)?.filter(|s| s.step == step::STOPPED) {
                found.push((project.key, state.chat.unwrap_or_default()));
            }
        }
        Ok(found)
    }

    /// Writes the events that are new and removes those that are over, so that they can come back.
    fn sync_inbox(&mut self, project: &Project, chat: Option<i64>) -> Result<(), Error> {
        let events = self.wake_events(project, chat)?;
        let sql = "SELECT key FROM coordinator_inbox WHERE project_id = ?1";
        let known: HashSet<String> = column(&self.conn, sql, project.id)?.into_iter().collect();
        let current: HashSet<&str> = events.iter().map(|e| e.key.as_str()).collect();
        if known.len() == current.len() && known.iter().all(|k| current.contains(k.as_str())) {
            return Ok(());
        }
        let tx = self.write()?;
        for key in known.iter().filter(|k| !current.contains(k.as_str())) {
            tx.execute("DELETE FROM coordinator_inbox WHERE project_id = ?1 AND key = ?2", params![project.id, key])?;
        }
        for event in events.iter().filter(|e| !known.contains(&e.key)) {
            tx.execute(
                "INSERT INTO coordinator_inbox (project_id, key, body, created_at) VALUES (?1, ?2, ?3, ?4)",
                params![project.id, event.key, event.text, now()],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// What the dispatcher must do now for the coordinator of the project `key`.
    pub(crate) fn coordinator_work(&mut self, key: &str) -> Result<Option<CoordinatorWork>, Error> {
        let project = find_project(&self.conn, key)?;
        if !project.coordinator.on {
            return Ok(None);
        }
        let Some(state) = load_state(&self.conn, project.id)? else { return Ok(None) };
        let session = state.chat.map(|id| self.session(id)).transpose()?;
        let running = session.as_ref().is_some_and(|s| s.running);
        let busy = match &session {
            Some(s) if s.running => s.turn != "idle" || !self.acp_requests(s.id)?.is_empty(),
            _ => false,
        };
        let awake = self.coordinator_awake(&project, &state)?;
        match state.step.as_str() {
            step::START | step::SWITCH | step::RESERVE => {
                if busy || state.step != step::START && !awake {
                    return Ok(None);
                }
                if let Some(chat) = state.chat.filter(|_| running) {
                    return Ok(Some(CoordinatorWork::Close(chat)));
                }
                // The first text of the new conversation has the events that came during the wait.
                if awake {
                    self.sync_inbox(&project, state.chat)?;
                }
                let reserve = state.step == step::RESERVE && !project.coordinator.reserve.agent.is_empty();
                let settings = project.coordinator;
                let choice = if reserve { settings.reserve } else { settings.agent };
                return Ok(Some(CoordinatorWork::Start { choice, reserve }));
            }
            step::RETRY => {
                let Some(chat) = state.chat.filter(|_| awake && !busy) else { return Ok(None) };
                self.sync_inbox(&project, state.chat)?;
                let (events, _) = self.waiting_events(project.id)?;
                let mut text = format!("{WAKE_PREFIX} {RETRY_PROMPT}");
                if !events.is_empty() {
                    text += &format!("\n\nThe board needs you:\n\n{}", events_text(&events));
                }
                let keys = events.into_iter().map(|(key, _)| key).collect();
                return Ok(Some(CoordinatorWork::Send { chat, text, keys }));
            }
            // The process ended before the notes: the new conversation reads the old ones.
            step::FULL | step::NOTES if !running => {
                set_step(&self.conn, project.id, step::START)?;
                return Ok(None);
            }
            step::FULL if !busy => {
                let text = format!("{WAKE_PREFIX} {NOTES_PROMPT}");
                return Ok(state.chat.map(|chat| CoordinatorWork::Send { chat, text, keys: Vec::new() }));
            }
            "" => {}
            _ => return Ok(None),
        }
        if !awake {
            return Ok(None);
        }
        self.sync_inbox(&project, state.chat)?;
        if !running {
            // The human ended the conversation before the end of the turn: the event goes to the human.
            self.conn.execute(
                "UPDATE coordinator_inbox SET handled_at = ?2 WHERE project_id = ?1 AND delivered_at IS NOT NULL \
                 AND handled_at IS NULL",
                [project.id, now()],
            )?;
        }
        let Some(chat) = state.chat.filter(|_| !busy) else { return Ok(None) };
        let (events, oldest) = self.waiting_events(project.id)?;
        if oldest.is_none_or(|at| now() - at < WINDOW_SECS) {
            return Ok(None);
        }
        let text = format!("{WAKE_PREFIX} The board needs you:\n\n{}", events_text(&events));
        let keys = events.into_iter().map(|(key, _)| key).collect();
        Ok(Some(CoordinatorWork::Send { chat, text, keys }))
    }

    /// The events with no delivery, as `(key, text)`, and the time of the oldest one.
    #[allow(clippy::type_complexity)]
    fn waiting_events(&self, project: i64) -> Result<(Vec<(String, String)>, Option<i64>), Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT key, body, created_at FROM coordinator_inbox WHERE project_id = ?1 AND delivered_at IS NULL \
             ORDER BY created_at, key",
        )?;
        let rows = stmt.query_map([project], |r| Ok(((r.get(0)?, r.get(1)?), r.get::<_, i64>(2)?)))?;
        let rows = rows.collect::<Result<Vec<_>, _>>()?;
        let oldest = rows.first().map(|(_, at)| *at);
        Ok((rows.into_iter().map(|(event, _)| event).collect(), oldest))
    }

    /// Marks the events `keys` as sent in the message of a running conversation, or in the first turn of a
    /// process (`running = false`). In the step `full`, the message asks for the notes.
    pub(crate) fn deliver_wake(&mut self, chat: i64, text: &str, keys: &[String], running: bool) -> Result<(), Error> {
        let tx = self.write()?;
        let Some(project) = project_of(&tx, chat)? else { return Ok(()) };
        let message = if running {
            service_acp::check_open(&tx, chat)?;
            Some(service_acp::add(&tx, chat, AcpRequestKind::Message, text)?)
        } else {
            None
        };
        for key in keys {
            tx.execute(
                "UPDATE coordinator_inbox SET delivered_at = ?3, message_id = ?4 WHERE project_id = ?1 AND key = ?2",
                params![project, key, now(), message],
            )?;
        }
        match load_state(&tx, project)?.map(|s| s.step).as_deref() {
            Some(step::FULL) => {
                let sql = "UPDATE coordinator_state SET step = ?2, message_id = ?3 WHERE project_id = ?1";
                tx.execute(sql, params![project, step::NOTES, message])?;
            }
            // A failure of this try is a new failure.
            Some(step::RETRY) => {
                let sql = "UPDATE coordinator_state SET step = '', resume_at = NULL WHERE project_id = ?1";
                tx.execute(sql, [project])?;
            }
            _ => {}
        }
        tx.commit()?;
        Ok(())
    }

    /// The conversation `new` becomes the coordinator. It gets the open plans and the events of the old one,
    /// which loses its authority. Call it before the process starts: the MCP server reads the authority.
    pub(crate) fn switch_coordinator(&mut self, key: &str, new: i64, reserve: bool) -> Result<(), Error> {
        let tx = self.write()?;
        let Project { id: project, coordinator, .. } = find_project(&tx, key)?;
        let old = load_state(&tx, project)?.and_then(|s| s.chat);
        tx.execute(
            "UPDATE coordinator_state SET session_id = ?2, step = '', resume_at = NULL, message_id = NULL, reserve = ?3, \
             options = ?4 WHERE project_id = ?1",
            // The first text of the conversation has the options.
            params![project, new, reserve, options_text(&coordinator)],
        )?;
        tx.execute("UPDATE agent_sessions SET coordinator = 1 WHERE id = ?1", [new])?;
        tx.execute(
            "UPDATE plans SET chat_id = ?1 WHERE chat_id = ?2 AND archived_at IS NULL AND state <> 'discarded'",
            params![new, old],
        )?;
        tx.execute(
            "UPDATE coordinator_inbox SET delivered_at = ?2, message_id = NULL WHERE project_id = ?1 AND delivered_at IS NULL",
            [project, now()],
        )?;
        record(&tx, "coordinator.changed", project, None)?;
        record_session(&tx, new)?;
        tx.commit()?;
        Ok(())
    }

    /// Saves the use of a turn, and the events that it handled. `message` started the turn; `None`: the first
    /// turn of a process. A conversation that is not a coordinator saves nothing.
    pub(crate) fn end_coordinator_turn(
        &mut self,
        chat: i64,
        message: Option<i64>,
        turn: &TurnEnd,
    ) -> Result<(), Error> {
        let tx = self.write()?;
        let Some(id) = project_of(&tx, chat)? else { return Ok(()) };
        let u = &turn.usage;
        let tokens = (u.input + u.output + u.cache_read + u.cache_write > 0).then_some(u);
        tx.execute(
            "INSERT INTO talk_spend (session_id, work_secs, input, output, cache_read, cache_write, cost, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                chat,
                turn.secs,
                tokens.map(|u| u.input),
                tokens.map(|u| u.output),
                tokens.map(|u| u.cache_read),
                tokens.map(|u| u.cache_write),
                u.cost,
                now()
            ],
        )?;
        let key: String = tx.query_row("SELECT key FROM projects WHERE id = ?1", [id], |r| r.get(0))?;
        let project = find_project(&tx, &key)?;
        if turn.failed || turn.until.is_some() {
            after_failure(&tx, &project, turn.until, project.coordinator.keep_conversation)?;
        } else if let Some(state) = load_state(&tx, id)? {
            tx.execute(
                "UPDATE coordinator_inbox SET handled_at = ?3 WHERE project_id = ?1 AND message_id IS ?2 \
                 AND delivered_at IS NOT NULL AND handled_at IS NULL",
                params![id, message, now()],
            )?;
            let limit = project.coordinator.context_limit;
            // When the first turn is above the limit, a new conversation would be too, with no end.
            let first: bool =
                tx.query_row("SELECT count(*) = 1 FROM talk_spend WHERE session_id = ?1", [chat], |r| r.get(0))?;
            let keep = project.coordinator.keep_conversation;
            let full = limit > 0 && !keep && !first && turn.context.is_some_and(|used| used >= limit);
            let next = match state.step.as_str() {
                step::NOTES if state.message == message => step::START,
                "" if full => step::FULL,
                // The human sent a message and the agent works again.
                step::STOPPED | step::RETRY => "",
                step::SWITCH if state.failures > 0 => "",
                step => step,
            };
            tx.execute(
                "UPDATE coordinator_state SET step = ?2, failures = 0, resume_at = NULL WHERE project_id = ?1",
                params![id, next],
            )?;
        }
        record(&tx, "coordinator.changed", id, None)?;
        tx.commit()?;
        Ok(())
    }

    /// The process of the conversation failed. A conversation that is not a coordinator does nothing.
    pub(crate) fn fail_coordinator(&mut self, chat: i64, until: Option<i64>) -> Result<(), Error> {
        let tx = self.write()?;
        let Some(id) = project_of(&tx, chat)? else { return Ok(()) };
        let key: String = tx.query_row("SELECT key FROM projects WHERE id = ?1", [id], |r| r.get(0))?;
        let project = find_project(&tx, &key)?;
        after_failure(&tx, &project, until, project.coordinator.keep_conversation)?;
        record(&tx, "coordinator.changed", id, None)?;
        tx.commit()?;
        Ok(())
    }

    /// The process of the coordinator could not start, for a new conversation (`new`) or for the one in use.
    pub(crate) fn fail_coordinator_start(&mut self, key: &str, new: bool) -> Result<(), Error> {
        let tx = self.write()?;
        let project = find_project(&tx, key)?;
        // The step can be `start`, `switch` or `retry`, and `after_failure` counts only a failure of a
        // conversation in use.
        set_step(&tx, project.id, "")?;
        after_failure(&tx, &project, None, !new && project.coordinator.keep_conversation)?;
        record(&tx, "coordinator.changed", project.id, None)?;
        tx.commit()?;
        Ok(())
    }

    /// The first text of a new conversation of the coordinator: `prompt` with its fields, then the memory and
    /// the state of the project.
    pub(crate) fn coordinator_context(&self, key: &str, prompt: &str) -> Result<String, Error> {
        let project = find_project(&self.conn, key)?;
        let mut parts = vec![
            prompt.replace("{project}", &project.key),
            format!("The options of the project:\n{}", options_text(&project.coordinator)),
            self.project_context(key)?,
        ];
        let notes = load_notes(&self.conn, project.id)?;
        let list = |lines: Vec<String>, none: &str| if lines.is_empty() { none.to_string() } else { lines.join("\n") };
        let lines = notes.iter().map(|n| format!("- ({}) {}", n.id, n.body.replace('\n', "\n  "))).collect();
        parts.push(format!("Your notes from the conversations before:\n{}", list(lines, "none")));
        parts.push(format!("The open plans:\n{}", list(self.open_plan_lines(&project)?, "none")));
        let (events, _) = self.waiting_events(project.id)?;
        if !events.is_empty() {
            parts.push(format!("The board needs you:\n\n{}", events_text(&events)));
        }
        let mut decisions = self.coordinator_decisions(key, DECISIONS)?;
        decisions.reverse();
        let lines = decisions.iter().map(|d| {
            let reason: String = d.reason.chars().take(200).collect();
            format!("- {} {}: {}", d.action, d.reference, reason.replace('\n', " "))
        });
        parts.push(format!("Your last decisions:\n{}", list(lines.collect(), "none")));
        let mut stmt = self.conn.prepare_cached(
            "SELECT reason FROM coordinator_log WHERE project_id = ?1 AND action = 'message' ORDER BY id DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map([project.id, MESSAGES], |r| r.get::<_, String>(0))?;
        let mut messages = rows.collect::<Result<Vec<_>, _>>()?;
        messages.reverse();
        let lines = messages.iter().map(|m| quote(m)).collect();
        parts.push(format!("The last messages of the human, the newest at the end:\n{}", list(lines, "none")));
        Ok(parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("\n\n"))
    }

    fn open_plan_lines(&self, project: &Project) -> Result<Vec<String>, Error> {
        let filter = "l.project_id = ?1 AND l.archived_at IS NULL AND l.state <> 'discarded' ORDER BY l.id";
        let mut lines = Vec::new();
        for plan in load_plans(&self.conn, filter, project.id)? {
            let goal: String = plan.goal.lines().next().unwrap_or_default().chars().take(120).collect();
            let state = if plan.state == PlanState::Approved {
                let sql =
                    "SELECT COUNT(*), COALESCE(SUM(status IN ('done', 'archived')), 0) FROM tasks WHERE plan_id = ?1";
                let (all, done): (i64, i64) = self.conn.query_row(sql, [plan.id], |r| Ok((r.get(0)?, r.get(1)?)))?;
                if all == done {
                    continue;
                }
                format!("approved, {done} of {all} cards done")
            } else {
                plan.state.as_str().to_string()
            };
            lines.push(format!("- plan {} ({state}): {goal}", plan.id));
        }
        Ok(lines)
    }
}

fn events_text(events: &[(String, String)]) -> String {
    events.iter().map(|(_, text)| format!("- {text}")).collect::<Vec<_>>().join("\n")
}
