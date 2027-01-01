//! What the coordinator of a project does in place of the human (M-43). `Actor` has no value for it: the
//! gates of the human refuse all agents, and only the methods of this file accept the coordinator.
//! Doc: docs/gui/agents/coordinator.md

use super::service_memory::{check_note, insert_note};
use super::service_plan::{approve_plan_tx, load_plan};
use super::service_plan_change::{answer_change_tx, load_change};
use super::service_team::{MemberDraft, archive_member_tx, create_member_tx, find_member, update_member_tx};
use super::service_workflow::{apply_autonomy, last_human_entry, load_workflow, save_workflow};
use super::*;
use crate::config::{Config, RunMode};
use crate::coordinator::{ChangeApproval, CoordinatorSettings, PlanApproval, QuestionPolicy, TeamPolicy};
use crate::plan::PlanState;
use crate::workflow::{
    Autonomy, AutonomySetup, COST_RANGE, CardReviewers, Concurrency, RuleKind, TOKENS_RANGE, Verdict, Workflow,
};

/// The review rounds of a draft that the autonomous mode sets.
const DRAFT_ROUNDS: i64 = 3;
/// The answer of the human that permits a change of the team.
const CONFIRM: &str = "Confirm";
const REFUSE: &str = "Do not change";

/// What the human confirms when the mode goes on.
#[derive(Clone, Debug)]
pub struct CoordinatorSetup {
    pub settings: CoordinatorSettings,
    /// The agents for the preset "Automatic".
    pub autonomy: AutonomySetup,
    /// The reviewer of the drafts. `None` keeps the one of the project.
    pub draft_reviewer: Option<CardReviewers>,
    /// 0 = no limit.
    pub day_cost_cents: i64,
    pub day_tokens: i64,
}

/// One note of the memory of the coordinator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoordinatorNote {
    pub id: i64,
    pub body: String,
    /// `human`, or the name of the agent.
    pub author: String,
    pub created_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CoordinatorNoteChange {
    Add(String),
    Edit(i64, String),
    Delete(i64),
}

/// One line of the list "Decisions".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoordinatorDecision {
    pub id: i64,
    pub action: String,
    /// The plan, the card or the member, for example `api#3` or `plan 4`.
    pub reference: String,
    pub reason: String,
    pub created_at: i64,
}

/// What the coordinator does with a card that does not go on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Steer {
    /// The agent continues its conversation.
    Retry,
    /// The agent starts with a new conversation.
    Fresh,
    Stop,
}

impl Steer {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Retry => "retry",
            Self::Fresh => "fresh",
            Self::Stop => "stop",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MemberChange {
    Create(MemberDraft),
    Edit(i64, MemberDraft),
    Archive(i64),
}

/// The result of a change of the team.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemberOutcome {
    /// The ID of the member.
    Done(i64),
    /// The human must answer this question of the conversation first.
    Asked(i64),
}

/// The proof that a conversation can decide now. Get it in the transaction of the write, so that the switch
/// of the human stops the next decision.
struct Authority {
    project: Project,
    chat: i64,
}

fn authority(conn: &Connection, actor: &Actor, chat: i64) -> Result<Authority, Error> {
    actor.check()?;
    let sql = "SELECT p.key FROM coordinator_state c JOIN projects p ON p.id = c.project_id \
               WHERE c.session_id = ?1 AND p.archived = 0";
    let key: Option<String> = conn.query_row(sql, [chat], |r| r.get(0)).optional()?;
    let Some(key) = key else {
        return Err(not_coordinator());
    };
    let project = find_project(conn, &key)?;
    if !project.coordinator.on {
        return Err(Error::Forbidden("the autonomous mode is off; the human decides".into()));
    }
    Ok(Authority { project, chat })
}

fn not_coordinator() -> Error {
    Error::Forbidden("this conversation is not the coordinator of a project".into())
}

fn human_decides(what: &str) -> Error {
    Error::Forbidden(format!("the human decides {what} in this project; ask in the conversation"))
}

fn need_human(actor: &Actor) -> Result<(), Error> {
    match actor {
        Actor::Human => Ok(()),
        Actor::Agent(_) => Err(Error::Forbidden("only the human can change the autonomous mode".into())),
    }
}

/// `subject` is the action, the reference and the reason.
fn log(
    tx: &Transaction,
    by: &Authority,
    task: Option<i64>,
    (action, reference, reason): (&str, &str, &str),
    change: Option<i64>,
) -> Result<(), Error> {
    tx.execute(
        "INSERT INTO coordinator_log (project_id, session_id, task_id, action, reference, reason, change_id, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![by.project.id, by.chat, task, action, reference, reason, change, now()],
    )?;
    record(tx, "coordinator.changed", by.project.id, None)
}

/// The reason of a decision. The human reads it in the list "Decisions".
fn check_reason(reason: &str) -> Result<&str, Error> {
    let reason = reason.trim();
    check_comment(reason)?;
    Ok(reason)
}

/// `true` when the merge of the card into the base branch waits for the human.
pub(super) fn card_held(conn: &Connection, task: i64) -> Result<bool, Error> {
    Ok(conn.query_row("SELECT hold_merge FROM tasks WHERE id = ?1", [task], |r| r.get(0))?)
}

/// `true` when new work of the project must not merge into the base branch with no human. The card or the
/// plan keeps the value, so the end of the mode does not start a merge.
pub(super) fn holds_merge(project: &Project) -> bool {
    project.coordinator.on && !project.coordinator.auto_merge
}

/// The options of the coordinator that is the planner of `plan`. `None`: the mode is off, or it has another planner.
fn planner_settings(conn: &Connection, plan: &crate::plan::Plan) -> Result<Option<CoordinatorSettings>, Error> {
    let coordinator = find_project(conn, &plan.project)?.coordinator;
    let Some(chat) = plan.chat.filter(|_| coordinator.on) else { return Ok(None) };
    let sql = "SELECT EXISTS (SELECT 1 FROM coordinator_state WHERE session_id = ?1)";
    let own: bool = conn.query_row(sql, [chat], |r| r.get(0))?;
    Ok(own.then_some(coordinator))
}

/// `true` when a reviewer decides a proposal of the planner of `plan`: the coordinator is the planner.
pub(super) fn own_change_needs_review(conn: &Connection, plan: &crate::plan::Plan) -> Result<bool, Error> {
    Ok(planner_settings(conn, plan)?.is_some_and(|s| s.changes == ChangeApproval::Others))
}

/// `true` when a new draft of `plan` goes to the reviewer again: the coordinator changes a draft that the reviewer
/// approved. After a last verdict `changes`, the human decides.
pub(super) fn own_draft_needs_review(conn: &Connection, plan: &crate::plan::Plan) -> Result<bool, Error> {
    Ok(planner_settings(conn, plan)?.is_some_and(|s| s.plans == PlanApproval::Reviewed)
        && service_draft_review::draft_verdict(conn, plan.id, plan.revision)? == Some(Verdict::Approve))
}

/// What the workflow does not have for the autonomous mode.
fn missing(wf: &Workflow, settings: &CoordinatorSettings) -> Vec<&'static str> {
    let review = settings.plans == PlanApproval::Reviewed;
    let rules = RuleKind::ALL.into_iter().all(|kind| wf.rule(kind).enabled);
    [
        (wf.concurrency != Concurrency::Worktree, "worktrees"),
        (!rules, "the agents for Todo, Review and Changes"),
        (!wf.auto_approve, "the automatic approval"),
        (review && !wf.draft_review, "the review of the plan drafts"),
    ]
    .into_iter()
    .filter_map(|(missing, name)| missing.then_some(name))
    .collect()
}

/// Refuses a choice that the permitted list does not have, with the defaults of the settings.
fn check_choice(config: &Config, settings: &CoordinatorSettings, choice: AgentChoice) -> Result<(), Error> {
    settings.check_allowed(&config.resolve(choice, RunMode::Kartaro))
}

/// Checks the agent and the reserve agent of a member. An archived member is not used, thus it can stay.
fn check_member_choice(
    conn: &Connection,
    config: &Config,
    settings: &CoordinatorSettings,
    id: i64,
) -> Result<(), Error> {
    let member = find_member(conn, id)?.0;
    if member.archived_at.is_some() {
        return Ok(());
    }
    let named = |e: Error| match e {
        Error::Forbidden(why) => Error::Forbidden(format!("member {}: {why}", member.name)),
        e => e,
    };
    check_choice(config, settings, member.choice).map_err(named)?;
    if !member.reserve.agent.is_empty() {
        check_choice(config, settings, member.reserve).map_err(named)?;
    }
    Ok(())
}

fn check_members<'a>(
    conn: &Connection,
    config: &Config,
    settings: &CoordinatorSettings,
    cards: impl Iterator<Item = (Option<i64>, Option<&'a CardReviewers>)>,
) -> Result<(), Error> {
    for (member, reviewers) in cards {
        for id in member.into_iter().chain(reviewers.iter().flat_map(|r| r.members.iter().copied())) {
            check_member_choice(conn, config, settings, id)?;
        }
    }
    Ok(())
}

/// The text that the human confirms. It has all the fields, so that the agent cannot change them later.
fn member_question(conn: &Connection, change: &MemberChange) -> Result<TalkQuestion, Error> {
    let fields = |d: &MemberDraft| {
        let reserve = if d.reserve.agent.is_empty() { "none".to_string() } else { d.reserve.text() };
        format!(
            "Name: {}\nWhen to use: {}\nAgent: {}\nReserve: {reserve}\nGuideline: {}",
            d.name,
            d.use_for,
            d.choice.text(),
            d.guideline
        )
    };
    let (title, message) = match change {
        MemberChange::Create(draft) => (format!("Add the member {} to the team?", draft.name), fields(draft)),
        MemberChange::Edit(id, draft) => {
            (format!("Change the member {}?", find_member(conn, *id)?.0.name), fields(draft))
        }
        MemberChange::Archive(id) => (format!("Archive the member {}?", find_member(conn, *id)?.0.name), String::new()),
    };
    let option = |label: &str| QuestionOption { label: label.into(), ..Default::default() };
    let question = Question { question: title, options: vec![option(CONFIRM), option(REFUSE)], ..Default::default() };
    Ok(TalkQuestion { message, questions: vec![question], other: vec![false] })
}

/// `true` when the human confirmed exactly this change, and the coordinator did not use the answer yet.
fn confirmed(conn: &Connection, by: &Authority, id: i64, ask: &TalkQuestion) -> Result<bool, Error> {
    let row: Option<(String, String)> = conn
        .query_row(
            "SELECT body, answer FROM acp_requests WHERE id = ?1 AND session_id = ?2 AND kind = 'question' \
             AND NOT EXISTS (SELECT 1 FROM coordinator_log WHERE action = 'member' AND change_id = ?1)",
            [id, by.chat],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((body, answer)) = row else { return Ok(false) };
    let same = serde_json::from_str::<TalkQuestion>(&body).is_ok_and(|asked| asked == *ask);
    let answers: Vec<Answer> = serde_json::from_str(&answer).unwrap_or_default();
    Ok(same && answers.first().is_some_and(|a| a.selected.iter().any(|s| s == CONFIRM)))
}

pub(super) fn load_notes(conn: &Connection, project: i64) -> Result<Vec<CoordinatorNote>, Error> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, body, author, created_at FROM coordinator_notes WHERE project_id = ?1 ORDER BY id",
    )?;
    let rows = stmt.query_map([project], |r| {
        Ok(CoordinatorNote { id: r.get(0)?, body: r.get(1)?, author: r.get(2)?, created_at: r.get(3)? })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

impl Service {
    /// Turns the autonomous mode on, with all that it needs, in one step.
    pub fn enable_coordinator(&mut self, actor: &Actor, key: &str, setup: CoordinatorSetup) -> Result<(), Error> {
        need_human(actor)?;
        let settings = CoordinatorSettings { on: true, ..setup.settings }.checked()?;
        for (name, value, range) in
            [("cents", setup.day_cost_cents, COST_RANGE), ("tokens", setup.day_tokens, TOKENS_RANGE)]
        {
            if !range.contains(&value) {
                return Err(Error::Invalid(format!("{name} for a day must be {} to {}", range.start(), range.end())));
            }
        }
        self.check_coordinator_start(key, &settings)?;
        let tx = self.write()?;
        let Project { id: project, paused, .. } = find_project(&tx, key)?;
        // Nothing wakes the coordinator of a paused project.
        if paused {
            service_project::write_paused(&tx, project, false)?;
        }
        apply_autonomy(&tx, project, &AutonomySetup { mode: Autonomy::Automatic, ..setup.autonomy }, true)?;
        let mut wf = load_workflow(&tx, project)?;
        wf.day_cost_cents = setup.day_cost_cents;
        wf.day_tokens = setup.day_tokens;
        if let Some(reviewer) = setup.draft_reviewer {
            wf.draft_reviewer = reviewer;
        }
        if settings.plans == PlanApproval::Reviewed || settings.changes == ChangeApproval::Others {
            service_draft_review::check_one_reviewer(&tx, project, &wf.draft_reviewer)?;
            wf.draft_review = true;
            wf.draft_review_rounds = DRAFT_ROUNDS;
        }
        save_workflow(&tx, project, wf)?;
        write_settings(&tx, project, &settings)?;
        service_coordinator_wake::reset(&tx, project)?;
        tx.commit()?;
        Ok(())
    }

    /// Changes the options, or turns the mode off. `enable_coordinator` turns it on.
    pub fn set_coordinator(&mut self, actor: &Actor, key: &str, settings: CoordinatorSettings) -> Result<(), Error> {
        need_human(actor)?;
        let settings = settings.checked()?;
        if settings.on {
            self.check_coordinator_start(key, &settings)?;
        }
        let tx = self.write()?;
        let project = find_project(&tx, key)?;
        if settings.on && !project.coordinator.on {
            return Err(Error::Invalid("confirm the changes of the project to start the autonomous mode".into()));
        }
        write_settings(&tx, project.id, &settings)?;
        tx.commit()?;
        Ok(())
    }

    /// Returns an error when the project cannot have a coordinator, with the reason.
    pub fn check_coordinator_start(&self, key: &str, settings: &CoordinatorSettings) -> Result<(), Error> {
        let repo = self.repo_path(key)?;
        if repo.is_none() || !service_project::has_git(repo.as_deref()) {
            return Err(Error::Invalid("the autonomous mode needs a linked folder with git".into()));
        }
        let config = crate::config::load(self.home())?;
        for agent in [&settings.agent.agent, &settings.reserve.agent] {
            if !agent.is_empty() && config.command_for(agent, RunMode::Acp).is_empty() {
                return Err(Error::Invalid(format!("{agent} has no ACP command; write one in Settings → Agents")));
            }
        }
        Ok(())
    }

    /// What the workflow of the project does not have for the autonomous mode. Empty when the mode is off.
    pub fn coordinator_missing(&self, key: &str) -> Result<Vec<&'static str>, Error> {
        let project = find_project(&self.conn, key)?;
        if !project.coordinator.on {
            return Ok(Vec::new());
        }
        Ok(missing(&load_workflow(&self.conn, project.id)?, &project.coordinator))
    }

    /// The conversation of the coordinator of a project. The mode can be off.
    pub fn coordinator_chat(&self, key: &str) -> Result<Option<i64>, Error> {
        let project = find_project(&self.conn, key)?.id;
        let sql = "SELECT session_id FROM coordinator_state WHERE project_id = ?1";
        Ok(self.conn.query_row(sql, [project], |r| r.get(0)).optional()?.flatten())
    }

    /// `true` for the conversation of the coordinator of a project, also when the mode is off.
    pub fn is_coordinator_chat(&self, chat: i64) -> Result<bool, Error> {
        let sql = "SELECT EXISTS (SELECT 1 FROM coordinator_state WHERE session_id = ?1)";
        Ok(self.conn.query_row(sql, [chat], |r| r.get(0))?)
    }

    /// `true` when the conversation has the authority now.
    pub fn is_coordinator(&self, chat: i64) -> Result<bool, Error> {
        let sql =
            "SELECT p.key FROM coordinator_state c JOIN projects p ON p.id = c.project_id WHERE c.session_id = ?1";
        let key: Option<String> = self.conn.query_row(sql, [chat], |r| r.get(0)).optional()?;
        key.map_or(Ok(false), |key| Ok(find_project(&self.conn, &key)?.coordinator.on))
    }

    /// The key of the project that the conversation coordinates.
    pub fn coordinator_project(&self, chat: i64) -> Result<String, Error> {
        let sql =
            "SELECT p.key FROM coordinator_state c JOIN projects p ON p.id = c.project_id WHERE c.session_id = ?1";
        self.conn.query_row(sql, [chat], |r| r.get(0)).optional()?.ok_or_else(not_coordinator)
    }

    /// The decisions of the coordinator, newest first.
    pub fn coordinator_decisions(&self, key: &str, limit: i64) -> Result<Vec<CoordinatorDecision>, Error> {
        let project = find_project(&self.conn, key)?.id;
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, action, reference, reason, created_at FROM coordinator_log \
             WHERE project_id = ?1 AND action <> 'message' ORDER BY id DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map([project, limit], |r| {
            Ok(CoordinatorDecision {
                id: r.get(0)?,
                action: r.get(1)?,
                reference: r.get(2)?,
                reason: r.get(3)?,
                created_at: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Creates the cards of the draft `revision` of a plan of the coordinator.
    pub fn coordinator_approve_plan(
        &mut self,
        actor: &Actor,
        chat: i64,
        id: i64,
        revision: i64,
        reason: &str,
    ) -> Result<Vec<Task>, Error> {
        let reason = check_reason(reason)?;
        let config = crate::config::load(self.home())?;
        let repo = self.repo_path(&self.plan(id)?.project)?;
        let tx = self.write()?;
        let by = authority(&tx, actor, chat)?;
        let settings = &by.project.coordinator;
        if settings.plans == PlanApproval::Human {
            return Err(human_decides("the plans"));
        }
        let plan = load_plan(&tx, id)?;
        // A plan that the human started in another place stays with the human.
        if plan.chat != Some(chat) {
            return Err(Error::Forbidden(format!("plan {id} is not a plan of this conversation")));
        }
        if plan.revision != revision {
            return Err(Error::Invalid(format!(
                "plan {id} is at revision {}, not {revision}; read it again with get_plan",
                plan.revision
            )));
        }
        if plan.edits.is_some() {
            return Err(Error::Forbidden(format!("the human changed the draft of plan {id}; the human approves it")));
        }
        let wf = load_workflow(&tx, by.project.id)?;
        let missing = missing(&wf, settings);
        if !missing.is_empty() {
            return Err(Error::Invalid(format!(
                "the workflow of the project changed; the autonomous mode needs {}; tell the human",
                missing.join(", ")
            )));
        }
        if plan.state == PlanState::Ready && settings.plans == PlanApproval::Reviewed {
            service_draft_review::check_idle(&tx, id)?;
            if service_draft_review::draft_verdict(&tx, id, revision)? != Some(Verdict::Approve) {
                return Err(Error::Forbidden(format!(
                    "the reviewer did not approve revision {revision} of plan {id}; the human decides"
                )));
            }
        }
        if service_draft_review::open_question(&tx, id)?.is_some() {
            return Err(Error::Invalid(format!("plan {id} has an open question")));
        }
        check_members(&tx, &config, settings, plan.items.iter().map(|i| (i.member, i.reviewers.as_ref())))?;
        let draft = (plan.summary.as_str(), plan.items.as_slice());
        let tasks = approve_plan_tx(&tx, actor, id, draft, (Status::Todo, wf.plan_same_agent), None, repo)?;
        // The coordinator knows its own decision.
        tx.execute("UPDATE plans SET chat_news = 0 WHERE id = ?1", [id])?;
        log(&tx, &by, None, ("approve_plan", &format!("plan {id}"), reason), None)?;
        tx.commit()?;
        Ok(tasks)
    }

    /// Approves or refuses the proposal `revision` for an approved plan.
    pub fn coordinator_decide_change(
        &mut self,
        actor: &Actor,
        chat: i64,
        (id, revision): (i64, i64),
        approve: bool,
        reason: &str,
    ) -> Result<(), Error> {
        let reason = check_reason(reason)?;
        let config = crate::config::load(self.home())?;
        let tx = self.write()?;
        let by = authority(&tx, actor, chat)?;
        let settings = &by.project.coordinator;
        let plan = load_plan(&tx, id)?;
        if plan.project != by.project.key {
            return Err(Error::Forbidden(format!("plan {id} is of another project")));
        }
        let change = load_change(&tx, id)?.ok_or_else(|| Error::Invalid(format!("plan {id} has no proposal")))?;
        match settings.changes {
            ChangeApproval::Human => return Err(human_decides("the changes of a plan")),
            // Only the planner sends a proposal with no card. The coordinator is the planner of its plans.
            ChangeApproval::Others if change.source.is_none() => {
                return Err(Error::Forbidden("a reviewer decides your own proposal; wait for the verdict".into()));
            }
            _ => {}
        }
        if approve {
            let cards = change.operations.iter().filter_map(|op| op.card());
            check_members(&tx, &config, settings, cards.map(|c| (c.member, c.reviewers.as_ref())))?;
        }
        answer_change_tx(&tx, id, revision, reason, approve)?;
        let action = if approve { "approve_change" } else { "refuse_change" };
        log(&tx, &by, None, (action, &format!("plan {id}"), reason), None)?;
        tx.commit()?;
        Ok(())
    }

    /// Answers the open question of a card.
    pub fn coordinator_answer(
        &mut self,
        actor: &Actor,
        chat: i64,
        reference: &str,
        answers: &[Answer],
        reason: &str,
    ) -> Result<Task, Error> {
        let reason = check_reason(reason)?;
        let tx = self.write()?;
        let by = authority(&tx, actor, chat)?;
        if by.project.coordinator.questions == QuestionPolicy::Human {
            return Err(human_decides("the questions of the cards"));
        }
        let task = own_card(&tx, &by, reference)?;
        let task = service_question::answer_tx(&tx, actor, &task.reference, answers)?;
        log(&tx, &by, Some(task.id), ("answer", &task.reference, reason), None)?;
        tx.commit()?;
        Ok(task)
    }

    /// Starts or stops the agent of a card. `guidance` goes to the thread of the card, and `member` replaces
    /// the agent of the card.
    pub fn coordinator_steer(
        &mut self,
        actor: &Actor,
        chat: i64,
        reference: &str,
        steer: Steer,
        (guidance, member): (&str, Option<i64>),
    ) -> Result<Task, Error> {
        let guidance = check_reason(guidance)?;
        let config = crate::config::load(self.home())?;
        let tx = self.write()?;
        let by = authority(&tx, actor, chat)?;
        let task = own_card(&tx, &by, reference)?;
        insert_comment(&tx, task.id, actor, CommentKind::Note, guidance, None, now())?;
        record(&tx, "comment.added", task.project_id, Some(task.id))?;
        if let Some(id) = member {
            let choice = AgentChoice { member: Some(id), ..Default::default() };
            check_member(&tx, by.project.id, &choice)?;
            check_member_choice(&tx, &config, &by.project.coordinator, id)?;
            let old = choice_text(&tx, task.agent.as_ref())?;
            set_task_agent(&tx, task.id, Some(&choice))?;
            record_change(&tx, task.id, "agent", &old, &choice_text(&tx, Some(&choice))?, actor, now())?;
        }
        let entry = if steer == Steer::Stop {
            service_workflow::stop_card(&tx, &task, "stopped by the coordinator")?;
            None
        } else {
            let max = by.project.coordinator.max_steers;
            if card_steers(&tx, task.id)? >= max {
                return Err(Error::Forbidden(format!(
                    "you started {} again {max} times; the human decides now",
                    task.reference
                )));
            }
            // A new member cannot continue the conversation of the old one.
            let fresh = steer == Steer::Fresh || member.is_some();
            let task = load_task(&tx, task.id)?;
            Some(service_workflow::restart_card(&tx, actor, &task, fresh.then_some(&config))?)
        };
        log(&tx, &by, Some(task.id), (steer.as_str(), &task.reference, guidance), entry)?;
        let task = load_task(&tx, task.id)?;
        tx.commit()?;
        Ok(task)
    }

    /// Changes the team. With the option "suggest", the first call asks the human, and the second call with
    /// the number of the question makes the change.
    pub fn coordinator_member(
        &mut self,
        actor: &Actor,
        chat: i64,
        change: &MemberChange,
        reason: &str,
        question: Option<i64>,
    ) -> Result<MemberOutcome, Error> {
        let reason = check_reason(reason)?;
        let config = crate::config::load(self.home())?;
        let tx = self.write()?;
        let by = authority(&tx, actor, chat)?;
        let settings = &by.project.coordinator;
        if let MemberChange::Edit(id, _) | MemberChange::Archive(id) = change {
            let (member, project) = find_member(&tx, *id)?;
            if project != by.project.id {
                return Err(Error::Forbidden(format!("{} is a member of another project", member.name)));
            }
            if matches!(change, MemberChange::Archive(_))
                && settings.team == TeamPolicy::Edit
                && member.created_by.is_empty()
            {
                return Err(Error::Forbidden(format!("the human made {}; only the human archives it", member.name)));
            }
        }
        if let MemberChange::Create(draft) | MemberChange::Edit(_, draft) = change {
            check_choice(&config, settings, draft.choice.clone())?;
            if !draft.reserve.agent.is_empty() {
                check_choice(&config, settings, draft.reserve.clone())?;
            }
        }
        let mut used = None;
        if settings.team == TeamPolicy::Suggest {
            let ask = member_question(&tx, change)?;
            match question {
                None => {
                    drop(tx);
                    return Ok(MemberOutcome::Asked(self.ask_question(chat, &ask)?));
                }
                Some(id) if confirmed(&tx, &by, id, &ask)? => used = Some(id),
                Some(_) => return Err(Error::Forbidden("the human did not confirm this change".into())),
            }
        }
        let id = match change {
            MemberChange::Create(draft) => create_member_tx(&tx, &by.project.key, draft.clone(), actor.name())?,
            MemberChange::Edit(id, draft) => {
                update_member_tx(&tx, *id, draft.clone())?;
                *id
            }
            MemberChange::Archive(id) => {
                archive_member_tx(&tx, actor, *id)?;
                *id
            }
        };
        let name = find_member(&tx, id)?.0.name;
        log(&tx, &by, None, ("member", &name, reason), used)?;
        tx.commit()?;
        Ok(MemberOutcome::Done(id))
    }

    /// The memory of the coordinator, oldest first.
    pub fn coordinator_notes(&self, key: &str) -> Result<Vec<CoordinatorNote>, Error> {
        load_notes(&self.conn, find_project(&self.conn, key)?.id)
    }

    /// Changes the memory of the coordinator. The human gives no conversation.
    pub fn change_coordinator_notes(
        &mut self,
        actor: &Actor,
        key: &str,
        chat: Option<i64>,
        change: &CoordinatorNoteChange,
    ) -> Result<(), Error> {
        let tx = self.write()?;
        let project = match (actor, chat) {
            (Actor::Human, _) => find_project(&tx, key)?,
            (_, Some(chat)) => authority(&tx, actor, chat)?.project,
            _ => return Err(Error::Forbidden("only the coordinator writes in this memory".into())),
        };
        let notes = load_notes(&tx, project.id)?;
        let texts: Vec<(i64, &str, bool)> = notes.iter().map(|n| (n.id, n.body.as_str(), false)).collect();
        if let CoordinatorNoteChange::Edit(id, _) | CoordinatorNoteChange::Delete(id) = change
            && notes.iter().all(|n| n.id != *id)
        {
            return Err(Error::NotFound(format!("no note {id}")));
        }
        match change {
            CoordinatorNoteChange::Add(body) => {
                let body = body.trim();
                check_note(&texts, None, body, false)?;
                tx.execute(
                    "INSERT INTO coordinator_notes (project_id, body, author, created_at) VALUES (?1, ?2, ?3, ?4)",
                    params![project.id, body, actor.name(), now()],
                )?;
            }
            CoordinatorNoteChange::Edit(id, body) => {
                let body = body.trim();
                check_note(&texts, Some(*id), body, false)?;
                tx.execute(
                    "UPDATE coordinator_notes SET body = ?1, author = ?2 WHERE id = ?3",
                    params![body, actor.name(), id],
                )?;
            }
            CoordinatorNoteChange::Delete(id) => {
                tx.execute("DELETE FROM coordinator_notes WHERE id = ?1", [id])?;
            }
        }
        record(&tx, "coordinator.changed", project.id, None)?;
        tx.commit()?;
        Ok(())
    }

    /// Writes a note in the memory of the project. Returns `false` when the note waits for the human.
    pub fn coordinator_project_note(&mut self, actor: &Actor, chat: i64, body: &str) -> Result<bool, Error> {
        let tx = self.write()?;
        let by = authority(&tx, actor, chat)?;
        let accepted = by.project.coordinator.write_memory;
        insert_note(&tx, &by.project, body, actor.name(), !accepted)?;
        if accepted {
            log(&tx, &by, None, ("memory", &by.project.key, body.trim()), None)?;
        }
        tx.commit()?;
        Ok(accepted)
    }
}

fn write_settings(tx: &Transaction, project: i64, settings: &CoordinatorSettings) -> Result<(), Error> {
    let text = serde_json::to_string(settings).map_err(|e| Error::Invalid(e.to_string()))?;
    tx.execute("UPDATE projects SET coordinator = ?1 WHERE id = ?2", params![text, project])?;
    record(tx, "project.updated", project, None)
}

/// A card that the coordinator can control: a card of its project that is not only for humans.
fn own_card(conn: &Connection, by: &Authority, reference: &str) -> Result<Task, Error> {
    let task = find_task(conn, reference)?;
    if task.project_id != by.project.id {
        return Err(Error::Forbidden(format!("{} is a card of another project", task.reference)));
    }
    if task.human {
        return Err(Error::Forbidden(format!("{} is for humans only", task.reference)));
    }
    Ok(task)
}

/// How many times the coordinator started the card again after the last move by the human.
pub(super) fn card_steers(conn: &Connection, task: i64) -> Result<i64, Error> {
    let human = last_human_entry(conn, task)?;
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM coordinator_log WHERE task_id = ?1 AND action IN ('retry', 'fresh') AND change_id >= ?2",
        [task, human],
        |r| r.get(0),
    )?)
}
