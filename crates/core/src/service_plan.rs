//! The business rules of the plans.
//! Doc: docs/business-rules.md

use super::service_draft_review;
use super::service_reviewers::{check_card_reviewers, check_reviewer_count, set_task_reviewers};
use super::*;
use crate::SessionOwner;
use crate::config::{Config, RunMode};
use crate::filter::open_plan_sql;
use crate::plan::{
    Draft, FinishedPlan, Plan, PlanContext, PlanItem, PlanProgress, PlanState, PlanWait, check_draft, check_items,
    check_summary, match_items,
};
use crate::prompts::PromptKind;
use crate::usage::{DraftEstimate, estimate_range};
use crate::workflow::Concurrency;

/// The number of cards in the history of a draft estimate.
const ESTIMATE_CARDS: usize = 20;

/// The plans that the plan `l` waits for: `14:1 15:0`. 1 = the plan is not finished.
const WAITS: &str = concat!(
    "(SELECT group_concat(d.waits_on_id || ':' || (SELECT ",
    open_plan_sql!(),
    " FROM plans l WHERE l.id = d.waits_on_id), ' ') \
     FROM (SELECT waits_on_id FROM plan_deps WHERE plan_id = l.id ORDER BY waits_on_id) d)"
);

pub(super) fn load_plans(conn: &Connection, tail: &str, id: i64) -> Result<Vec<Plan>, Error> {
    let mut stmt = conn.prepare(&format!(
        "SELECT l.id, p.key, l.goal, l.agent, l.state, l.items, l.revision, l.reason, l.created_at, \
                l.edits, l.asked, l.previous, l.summary, l.model, l.effort, l.profile, \
                EXISTS (SELECT 1 FROM agent_sessions s WHERE (s.plan_id = l.id OR s.id = l.chat_id) AND s.closed = 0 AND s.session <> '' \
                AND s.ended_at IS NOT NULL), l.same_agent, l.archived_at IS NOT NULL, {WAITS}, \
                (SELECT s.id FROM agent_sessions s WHERE s.id = l.chat_id AND s.closed = 0), l.member_id, \
                l.shared_branch, l.reviewers, l.cost_limit_cents, l.token_limit, l.target_branch, l.last_card, l.hold_merge \
         FROM plans l JOIN projects p ON p.id = l.project_id WHERE {tail}"
    ))?;
    let rows = stmt.query_map([id], |r| {
        Ok(Plan {
            id: r.get(0)?,
            project: r.get(1)?,
            goal: r.get(2)?,
            choice: AgentChoice {
                agent: r.get(3)?,
                model: r.get(13)?,
                effort: r.get(14)?,
                profile: r.get(15)?,
                member: r.get(21)?,
            },
            state: PlanState::parse(&r.get::<_, String>(4)?),
            items: serde_json::from_str(&r.get::<_, String>(5)?).unwrap_or_default(),
            last_card: r.get(27)?,
            revision: r.get(6)?,
            reason: r.get(7)?,
            created_at: r.get(8)?,
            // An empty text is no draft.
            edits: serde_json::from_str(&r.get::<_, String>(9)?).ok(),
            asked: serde_json::from_str(&r.get::<_, String>(10)?).ok(),
            previous: serde_json::from_str(&r.get::<_, String>(11)?).unwrap_or_default(),
            summary: r.get(12)?,
            can_continue: r.get(16)?,
            same_agent: r.get(17)?,
            archived: r.get(18)?,
            waits_on: r
                .get::<_, Option<String>>(19)?
                .unwrap_or_default()
                .split(' ')
                .filter_map(|wait| {
                    let (id, open) = wait.split_once(':')?;
                    Some(PlanWait { id: id.parse().ok()?, open: open == "1" })
                })
                .collect(),
            chat: r.get(20)?,
            shared_branch: r.get(22)?,
            cost_limit_cents: r.get(24)?,
            token_limit: r.get(25)?,
            target_branch: r.get(26)?,
            hold_merge: r.get(28)?,
            reviewers: match r.get::<_, Option<String>>(23)? {
                Some(text) => Some(serde_json::from_str(&text).map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(23, rusqlite::types::Type::Text, Box::new(e))
                })?),
                None => None,
            },
        })
    })?;
    let mut plans = rows.collect::<Result<Vec<_>, _>>()?;
    plans.iter_mut().for_each(Plan::number_cards);
    Ok(plans)
}

pub(super) fn load_plan(conn: &Connection, id: i64) -> Result<Plan, Error> {
    let plan = load_plans(conn, "l.id = ?1", id)?.pop().ok_or_else(|| Error::NotFound(format!("no plan {id}")))?;
    check_scope(conn, Some(&plan.project))?;
    Ok(plan)
}

/// What the card `task_id` shows of its plan. `None`: no plan made the card.
pub(super) fn load_plan_context(conn: &Connection, task_id: i64) -> Result<Option<PlanContext>, Error> {
    let link: Option<(i64, u32, bool)> = conn
        .query_row(
            "SELECT plan_id, COALESCE(plan_item, 0), plan_review FROM tasks WHERE id = ?1 AND plan_id IS NOT NULL",
            [task_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((id, position, plan_review)) = link else { return Ok(None) };
    let Plan { project, goal, summary, items, shared_branch, .. } = load_plan(conn, id)?;
    let branch = if shared_branch {
        Some(crate::worktree::branch(&format!("{project}-plan{id}")))
    } else {
        service_merge::plan_branch(conn, id)?.map(|b| b.branch)
    };
    Ok(Some(PlanContext {
        id,
        goal,
        summary,
        position: position as usize,
        total: items.len(),
        branch,
        shared_branch,
        plan_review,
    }))
}

/// The result of `plan_reaches`.
struct ReachInfo {
    cards: Vec<i64>,
    plans: Vec<i64>,
    shared: bool,
}

/// The path when the plan `from` waits on the plan `to` or on one of its cards, also through other
/// plans and cards.
fn plan_reaches(conn: &Connection, from: i64, to: i64) -> Result<Option<ReachInfo>, Error> {
    let mut goals: HashSet<i64> =
        column(conn, "SELECT id FROM tasks WHERE plan_id = ?1 AND plan_review = 0", to)?.into_iter().collect();
    goals.insert(-to);
    let mut waits = Waits::new(conn, None, None, None);
    let mut seen = HashSet::from([-from]);
    let mut queue = VecDeque::from([Route { node: -from, cards: Vec::new(), plans: vec![from], shared: false }]);
    while let Some(route) = queue.pop_front() {
        if goals.contains(&route.node) {
            return Ok(Some(ReachInfo { cards: route.cards, plans: route.plans, shared: route.shared }));
        }
        for edge in waits.waits_of(route.node, 0)? {
            if seen.insert(edge.node) {
                let mut cards = route.cards.clone();
                if edge.node > 0 {
                    cards.push(edge.node);
                }
                let mut plans = route.plans.clone();
                if let Some(plan) = edge.shared {
                    plans.push(plan);
                }
                if edge.node < 0 {
                    plans.push(-edge.node);
                }
                queue.push_back(Route { node: edge.node, cards, plans, shared: route.shared || edge.shared.is_some() });
            }
        }
    }
    Ok(None)
}

/// The checks of a draft that need no database.
pub(super) fn check_proposal(summary: Option<&str>, items: &[PlanItem]) -> Result<(), Error> {
    check_summary(summary.unwrap_or_default())?;
    new_tasks(items, Status::Todo)?;
    Ok(())
}

/// Checks and saves a draft of the agent in the plan.
pub(super) fn save_proposal(
    tx: &Transaction,
    plan: &Plan,
    summary: Option<&str>,
    items: &[PlanItem],
) -> Result<(), Error> {
    let id = plan.id;
    if !matches!(plan.state, PlanState::Planning | PlanState::Ready) {
        return Err(Error::Invalid(format!("plan {id} is {}", plan.state.as_str())));
    }
    let base = plan.base();
    let mut items = items.to_vec();
    let matched = match_items(&base, &items);
    let last_card = crate::plan::assign_ids(&mut items, &base, &matched, plan.last_card);
    let project = find_project(tx, &plan.project)?.id;
    for (i, item) in items.iter().enumerate() {
        check_member(tx, project, &AgentChoice { member: item.member, ..Default::default() })?;
        if let Some(choice) = &item.reviewers {
            check_card_reviewers(tx, project, choice).map_err(|e| Error::Invalid(format!("task {}: {e}", i + 1)))?;
        }
        if let Some(n) = item.was.filter(|n| *n == 0 || *n > base.len()) {
            return Err(Error::Invalid(format!("task {}: position {n} is not in the last draft", i + 1)));
        }
    }
    let last = plan.asked.as_ref().map_or(&plan.summary, |asked| &asked.summary);
    let summary = summary.map_or(last.as_str(), str::trim).to_string();
    let mut edits = plan.edits.clone();
    if let Some(asked) = plan.asked.as_ref().filter(|_| !plan.has_news(&plan.draft())) {
        // The cards that the human left out stay out.
        let next = Plan { items: items.clone(), revision: plan.revision + 1, summary: summary.clone(), ..plan.clone() };
        let mut draft = next.agent_draft();
        for (item, was) in draft.items.iter_mut().zip(match_items(&base, &items)) {
            item.skip = was.is_some_and(|n| asked.items[n].skip);
        }
        edits = draft.items.iter().any(|d| d.skip).then_some(draft);
    }
    let edits = edits.map(|d| json(&d)).transpose()?.unwrap_or_default();
    tx.execute(
        "UPDATE plans SET items = ?1, revision = revision + 1, previous = ?2, edits = ?3, asked = '', \
                          summary = ?4, last_card = ?6 WHERE id = ?5",
        params![json(&items)?, json(&base)?, edits, summary, id, last_card],
    )?;
    set_state(tx, plan, PlanState::Ready, "")?;
    Ok(())
}

pub(super) fn need_human(actor: &Actor) -> Result<(), Error> {
    match actor {
        Actor::Human => Ok(()),
        Actor::Agent(_) => {
            Err(Error::Forbidden("only the human can start, change, approve, discard or archive a plan".into()))
        }
    }
}

/// The goal without the spaces around it.
fn check_goal(goal: &str) -> Result<&str, Error> {
    let goal = goal.trim();
    if goal.is_empty() {
        return Err(Error::Invalid("the goal cannot be empty".into()));
    }
    if goal.len() > MAX_TEXT_BYTES {
        return Err(Error::Invalid("goal is larger than 16 KiB".into()));
    }
    Ok(goal)
}

/// Adds a plan in `planning` and records the event.
fn insert_plan(
    tx: &Transaction,
    project_key: &str,
    goal: &str,
    choice: &AgentChoice,
    chat: Option<i64>,
) -> Result<Plan, Error> {
    let project = find_project(tx, project_key)?;
    // The memory of a member never goes into another project.
    check_member(tx, project.id, choice)?;
    if project.archived {
        return Err(Error::Invalid(format!("project '{}' is archived", project.key)));
    }
    tx.execute(
        "INSERT INTO plans (project_id, goal, agent, state, created_at, updated_at, model, effort, profile, chat_id, member_id) \
         VALUES (?1, ?2, ?3, 'planning', ?4, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![project.id, goal, choice.agent, now(), choice.model, choice.effort, choice.profile, chat, choice.member],
    )?;
    let plan = load_plan(tx, tx.last_insert_rowid())?;
    record(tx, "plan.changed", project.id, None)?;
    Ok(plan)
}

/// The conversation `chat` ended: its plan with no draft fails.
pub(super) fn fail_chat_plan(tx: &Transaction, chat: i64) -> Result<(), Error> {
    for plan in load_plans(tx, "l.chat_id = ?1 AND l.state = 'planning'", chat)? {
        set_state(tx, &plan, PlanState::Failed, "the conversation ended before the agent sent a plan")?;
    }
    Ok(())
}

/// Changes the state of a plan and records the event.
fn set_state(tx: &Transaction, plan: &Plan, state: PlanState, reason: &str) -> Result<(), Error> {
    // Only the human approves or discards, so the agent of the conversation learns it with the next message.
    let news = plan.chat.is_some() && matches!(state, PlanState::Approved | PlanState::Discarded);
    tx.execute(
        "UPDATE plans SET state = ?1, reason = ?2, updated_at = ?3, chat_news = ?5 WHERE id = ?4",
        params![state.as_str(), reason, now(), plan.id, news],
    )?;
    let project = find_project(tx, &plan.project)?;
    // While the agent plans, the plan stays in its conversation: its end makes the plan fail.
    if state != PlanState::Planning {
        service_coordinator_wake::hand_over_plan(tx, &project, plan.id)?;
    }
    record(tx, "plan.changed", project.id, None)
}

/// Sets or clears the archive time of a plan and records the event.
pub(super) fn set_archived(tx: &Transaction, plan: &Plan, at: Option<i64>) -> Result<(), Error> {
    tx.execute("UPDATE plans SET archived_at = ?1, updated_at = ?2 WHERE id = ?3", params![at, now(), plan.id])?;
    record(tx, "plan.changed", find_project(tx, &plan.project)?.id, None)
}

pub(super) fn json(value: &impl serde::Serialize) -> Result<String, Error> {
    serde_json::to_string(value).map_err(|e| Error::Invalid(e.to_string()))
}

/// The new cards of a draft, without their dependencies.
pub(super) fn new_tasks(items: &[PlanItem], status: Status) -> Result<Vec<NewTask>, Error> {
    check_items(items)?;
    items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let steps = item.steps.iter().map(|s| s.trim()).filter(|s| !s.is_empty());
            let new = NewTask {
                title: item.title.clone(),
                description: item.description.clone(),
                tags: item.tags.clone(),
                priority: item.priority,
                status: Some(status),
                steps: steps.map(|s| Step { text: s.to_string(), done: false }).collect(),
                ..Default::default()
            };
            check_new_task(&new).map_err(|e| Error::Invalid(format!("task {}: {e}", i + 1)))?;
            Ok(new)
        })
        .collect()
}

fn write_plan_budget(conn: &Connection, id: i64, cents: Option<i64>, tokens: Option<i64>) -> Result<(), Error> {
    if [cents, tokens].into_iter().flatten().any(|limit| limit <= 0) {
        return Err(Error::Invalid("plan budget limits must be positive".into()));
    }
    conn.execute(
        "UPDATE plans SET cost_limit_cents = ?1, token_limit = ?2, updated_at = ?3 WHERE id = ?4",
        params![cents, tokens, now(), id],
    )?;
    Ok(())
}

/// Adds a card to an approved plan. The approval of its last merge is not valid anymore.
pub(super) fn add_card(
    tx: &Transaction,
    actor: &Actor,
    id: i64,
    title: &str,
    description: &str,
) -> Result<Task, Error> {
    let task = add_card_without_change(tx, actor, id, title, description)?;
    service_plan_review::plan_changed(tx, id)?;
    Ok(task)
}

/// Adds a card to an approved plan without the hook of a plan change. The caller resets the review.
pub(super) fn add_card_without_change(
    tx: &Transaction,
    actor: &Actor,
    id: i64,
    title: &str,
    description: &str,
) -> Result<Task, Error> {
    // The list of files or the output of a check can be larger than a card can have.
    let description = service_forge::start(description, MAX_TEXT_BYTES).to_string();
    let item = PlanItem { title: title.into(), description, ..Default::default() };
    let new = new_tasks(std::slice::from_ref(&item), Status::Todo)?.remove(0);
    let plan = load_plan(tx, id)?;
    if plan.state != PlanState::Approved {
        let next = if plan.state == PlanState::Approved { "; use propose_plan_change" } else { "" };
        return Err(Error::Invalid(format!("plan {id} is {}{next}", plan.state.as_str())));
    }
    if plan.archived {
        return Err(Error::Invalid(format!("plan {id} is archived")));
    }
    let task = create_task_tx(tx, actor, &plan.project, new)?;
    let mut items = plan.items.clone();
    items.push(item);
    tx.execute(
        "UPDATE tasks SET plan_id = ?1, plan_item = ?2 WHERE id = ?3",
        params![id, items.len() as i64, task.id],
    )?;
    if let Some(message) = cycle(tx, &task.reference, task.id, None, &[], false, None)? {
        return Err(Error::Invalid(message));
    }
    tx.execute(
        "UPDATE plans SET items = ?1, last_card = ?3 WHERE id = ?2",
        params![json(&items)?, id, plan.last_card],
    )?;
    tx.execute("DELETE FROM plan_merges WHERE plan_id = ?1", [id])?;
    set_state(tx, &plan, PlanState::Approved, "")?;
    load_task(tx, task.id)
}

/// The body of `approve_plan_with_budget`, in the transaction `tx`. Does not commit. `repo` is the folder of
/// the project.
pub(super) fn approve_plan_tx(
    tx: &Transaction,
    actor: &Actor,
    id: i64,
    (summary, items): (&str, &[PlanItem]),
    (status, same_agent): (Status, bool),
    budget: Option<(Option<i64>, Option<i64>)>,
    repo: Option<PathBuf>,
) -> Result<Vec<Task>, Error> {
    if !matches!(status, Status::Backlog | Status::Todo) {
        return Err(Error::Invalid("a plan creates cards in backlog or todo".into()));
    }
    check_summary(summary)?;
    let new = new_tasks(items, status)?;
    let plan = load_plan(tx, id)?;
    if plan.state != PlanState::Ready {
        return Err(Error::Invalid(format!("plan {id} is {}", plan.state.as_str())));
    }
    service_draft_review::check_idle(tx, id)?;
    if let Some((cents, tokens)) = budget {
        write_plan_budget(tx, id, cents, tokens)?;
    }
    let project = find_project(tx, &plan.project)?;
    let hold = service_coordinator::holds_merge(&project);
    let project = project.id;
    let workflow = service_workflow::load_workflow(tx, project)?;
    let shared_branch = !same_agent && workflow.concurrency == Concurrency::Worktree;
    tx.execute("UPDATE plans SET shared_branch = ?1, hold_merge = ?2 WHERE id = ?3", params![shared_branch, hold, id])?;
    let tasks =
        new.into_iter().map(|new| create_task_tx(tx, actor, &plan.project, new)).collect::<Result<Vec<_>, _>>()?;
    for (i, (task, item)) in tasks.iter().zip(items).enumerate() {
        // A member that the human archived after the draft does not stop the approval.
        let choice = AgentChoice { member: item.member, ..Default::default() };
        let choice = without_archived(tx, choice)?;
        if choice.member.is_some() {
            check_member(tx, project, &choice)?;
            set_task_agent(tx, task.id, Some(&choice))?;
        }
        // An archived member and a removed reviewer stay in the choice and are ignored, as on a card.
        if let Some(reviewers) = &item.reviewers {
            for member in &reviewers.members {
                let choice = AgentChoice { member: Some(*member), ..Default::default() };
                let choice = without_archived(tx, choice)?;
                if choice.member.is_some() {
                    check_member(tx, project, &choice)?;
                }
            }
            check_reviewer_count(tx, project, reviewers).map_err(|e| Error::Invalid(format!("task {}: {e}", i + 1)))?;
            set_task_reviewers(tx, task.id, Some(reviewers))?;
        }
    }
    // A card can wait for a later card, so the dependencies come after all the cards.
    let mut checks = Vec::new();
    for (i, (task, item)) in tasks.iter().zip(items).enumerate() {
        tx.execute("UPDATE tasks SET plan_id = ?1, plan_item = ?2 WHERE id = ?3", params![id, i as i64 + 1, task.id])?;
        let mut dep_ids = Vec::new();
        for n in &item.waits_on {
            let dep = tasks[n - 1].id;
            tx.execute(
                "INSERT OR IGNORE INTO task_deps (task_id, waits_on_id) VALUES (?1, ?2)",
                params![task.id, dep],
            )?;
            dep_ids.push(dep);
        }
        checks.push((task.reference.clone(), task.id, dep_ids));
    }
    for (reference, task_id, dep_ids) in &checks {
        if let Some(message) = cycle(tx, reference, *task_id, None, dep_ids, false, None)? {
            return Err(Error::Invalid(message));
        }
    }
    let tasks = tasks.iter().map(|t| load_task(tx, t.id)).collect::<Result<Vec<_>, _>>()?;
    tx.execute(
        "UPDATE plans SET items = ?1, summary = ?2, edits = '', asked = '', previous = '[]', \
             same_agent = ?4, last_card = ?5 WHERE id = ?3",
        params![json(&items)?, summary.trim(), id, same_agent, plan.last_card],
    )?;
    set_state(tx, &plan, PlanState::Approved, "")?;
    if workflow.concurrency != Concurrency::Worktree {
        tx.execute("UPDATE plans SET target_branch = '' WHERE id = ?1", [id])?;
    } else if !plan.target_branch.is_empty() {
        // The last step: an error of git leaves the plan a draft.
        let repo = repo.ok_or_else(|| Error::Invalid("the repository folder does not exist".into()))?;
        crate::worktree::ensure_target(&repo, &plan.target_branch, &workflow.base_branch)?;
    }
    Ok(tasks)
}

impl Service {
    /// Starts a plan. The caller starts the agent. `choice` has the defaults already (`Config::resolve`).
    pub fn start_plan(
        &mut self,
        actor: &Actor,
        project_key: &str,
        goal: &str,
        choice: AgentChoice,
    ) -> Result<Plan, Error> {
        need_human(actor)?;
        let mut choice = choice.checked()?;
        // A member brings its preset: there is no other model or effort.
        if choice.member.is_some() {
            let preset = expand(&self.conn, choice)?;
            choice = crate::config::load(self.home())?.resolve(preset, RunMode::Kartaro);
        }
        let goal = check_goal(goal)?;
        let tx = self.write()?;
        let plan = insert_plan(&tx, project_key, goal, &choice, None)?;
        service_draft_review::set_default(&tx, &plan)?;
        tx.commit()?;
        Ok(plan)
    }

    /// Starts a plan for the agent of the open conversation `chat` of a project. A conversation has
    /// one open plan: a second call before the first draft gives the same plan with the new goal.
    pub fn start_chat_plan(&mut self, actor: &Actor, chat: i64, goal: &str) -> Result<Plan, Error> {
        actor.check()?;
        let goal = check_goal(goal)?;
        let s = self.session(chat)?;
        if !matches!(s.owner, SessionOwner::Chat(_)) {
            return Err(Error::Forbidden("only the agent of a conversation of a project can start a plan".into()));
        }
        // The planner after the delete of the conversation uses the same model and effort.
        let choice = crate::dispatch::chat_choice(self.home(), chat).unwrap_or_else(|| AgentChoice::of(&s.agent));
        // The plan has the member of the conversation. An archived member stays out.
        let choice = AgentChoice { member: s.member, ..choice };
        let tx = self.write()?;
        super::service_acp::check_open(&tx, chat)?;
        let open = load_plans(&tx, "l.chat_id = ?1 AND l.state IN ('planning', 'ready', 'failed')", chat)?.pop();
        let plan = match open {
            None => {
                let plan = insert_plan(&tx, &s.project, goal, &choice, Some(chat))?;
                service_draft_review::set_default(&tx, &plan)?;
                plan
            }
            Some(plan) if plan.state == PlanState::Ready => {
                let id = plan.id;
                return Err(Error::Invalid(format!(
                    "plan {id} of this conversation has a draft: call propose_plan with plan {id} to change it"
                )));
            }
            Some(plan) => {
                tx.execute("UPDATE plans SET goal = ?1 WHERE id = ?2", params![goal, plan.id])?;
                set_state(&tx, &plan, PlanState::Planning, "")?;
                load_plan(&tx, plan.id)?
            }
        };
        tx.commit()?;
        Ok(plan)
    }

    /// What the human decided about the plans of the conversation `chat`, and the options of the coordinator that
    /// changed, one time, for its next message.
    /// Empty when the agent knows all.
    pub(crate) fn take_chat_news(&mut self, chat: i64) -> Result<String, Error> {
        let tx = self.write()?;
        let mut lines = Vec::new();
        for plan in load_plans(&tx, "l.chat_id = ?1 AND l.chat_news = 1 ORDER BY l.id", chat)? {
            let id = plan.id;
            if plan.state == PlanState::Approved {
                let mut stmt =
                    tx.prepare("SELECT id FROM tasks WHERE plan_id = ?1 AND plan_review = 0 ORDER BY plan_item")?;
                let ids = stmt.query_map([id], |r| r.get(0))?.collect::<Result<Vec<i64>, _>>()?;
                let cards =
                    ids.into_iter().map(|t| Ok(load_task(&tx, t)?.reference)).collect::<Result<Vec<_>, Error>>()?;
                lines.push(format!(
                    "Kartaro: the human approved plan {id} and created {}. The plan does not take a new draft.",
                    cards.join(", ")
                ));
            } else {
                lines.push(format!("Kartaro: the human discarded plan {id}. Do not send a draft for it."));
            }
        }
        lines.extend(service_coordinator_wake::take_options(&tx, chat)?);
        if !lines.is_empty() {
            tx.execute("UPDATE plans SET chat_news = 0 WHERE chat_id = ?1", [chat])?;
            tx.commit()?;
        }
        Ok(lines.join("\n"))
    }

    /// The text of the prompt "Plan" for `plan`, with the changes of the user. The agent of a conversation
    /// gets the same instructions as an agent that Kartaro starts to plan.
    pub fn plan_instructions(&self, plan: &Plan) -> Result<String, Error> {
        self.plan_prompt(&crate::config::load(self.home())?, PromptKind::Plan, plan)
    }

    /// The prompt `kind` for the agent of `plan`. The prompt "Plan" has the team of the project at its end,
    /// also when the user changed the text. The other prompts go to a conversation that has the list.
    pub fn plan_prompt(&self, config: &Config, kind: PromptKind, plan: &Plan) -> Result<String, Error> {
        let project = self.project(&plan.project)?;
        let mut text = crate::plan::prompt(config.prompt(kind), plan, &project.instructions);
        let mut team = if kind == PromptKind::Plan { self.team(&plan.project)? } else { Vec::new() };
        if let Some(chat) = plan.chat
            && self.is_coordinator(chat)?
        {
            // The approval of the coordinator refuses the other members.
            team.retain(|m| {
                project.coordinator.check_allowed(&config.resolve(m.choice.clone(), RunMode::Kartaro)).is_ok()
            });
        }
        if kind == PromptKind::Plan {
            let wf = self.workflow(&plan.project)?;
            // With the step off, one reviewer and no team, there is nothing to choose.
            if wf.review.enabled || !wf.extra_reviewers.is_empty() || !team.is_empty() {
                let names = wf.reviewers().iter().map(|r| r.label().to_string()).collect::<Vec<_>>().join(", ");
                let (step, default) = if wf.review.enabled {
                    ("on", "they review each task")
                } else {
                    ("off", "no agent reviews a task")
                };
                text += &format!(
                    "\n\nThe reviewers of this project (the step \"Reviewer\" is {step}): {names}. With no \
                     `reviewers` on a task, {default}. In propose_plan, set `reviewers` on a task only when the task \
                     needs something else. It is the exact list of names, of these reviewers and of members of the \
                     team. An empty list means that no agent reviews the task."
                );
            }
        }
        if !team.is_empty() {
            text += "\n\nThe team of this project. In propose_plan, set `member` to the name of a member on a task \
                     only when the member fits the task. Else do not set it.";
            for member in team {
                let choice = config.resolve(member.choice, RunMode::Kartaro);
                text += &format!("\n- {}", member.name);
                if !member.use_for.is_empty() {
                    text += &format!(": {}", member.use_for.replace('\n', " "));
                }
                text += &format!(" (CLI: {}", choice.agent);
                if !choice.model.is_empty() {
                    text += &format!(", model: {}", choice.model);
                }
                text.push(')');
            }
        }
        Ok(text)
    }

    /// The ID of the active member `name` of the project of the plan `plan`. The case does not count.
    pub fn plan_member(&self, plan: i64, name: &str) -> Result<i64, Error> {
        self.member_named(&self.plan(plan)?.project, name)
    }

    /// The ID of the active member `name` of the project `key`. The case does not count.
    pub fn member_named(&self, key: &str, name: &str) -> Result<i64, Error> {
        let team = self.team(key)?;
        let wanted = name.trim().to_lowercase();
        if let Some(member) = team.iter().find(|m| m.name.to_lowercase() == wanted) {
            return Ok(member.id);
        }
        let names = team.iter().map(|m| m.name.as_str()).collect::<Vec<_>>().join(", ");
        Err(Error::Invalid(if names.is_empty() {
            format!("no member '{name}': this project has no team, so do not set `member`")
        } else {
            format!("no member '{name}'. The members are: {names}")
        }))
    }

    /// Saves the draft of the agent. A new draft replaces the draft before it. It also replaces the
    /// changes of the human, when the agent got all of them with the request.
    /// `summary` has the decisions for all the cards. `None` keeps the last text.
    pub fn propose_plan(
        &mut self,
        actor: &Actor,
        id: i64,
        summary: Option<&str>,
        items: &[PlanItem],
    ) -> Result<Plan, Error> {
        self.save_new_draft(actor, id, summary, |_| Ok(items.to_vec()))
    }

    /// `propose_plan` with the tasks as an agent sends them: card numbers and keys, not positions.
    pub fn propose_plan_tasks(
        &mut self,
        actor: &Actor,
        id: i64,
        summary: Option<&str>,
        tasks: &[PlanOp],
    ) -> Result<Plan, Error> {
        self.save_new_draft(actor, id, summary, |plan| service_draft_review::draft_items(plan, tasks))
    }

    fn save_new_draft(
        &mut self,
        actor: &Actor,
        id: i64,
        summary: Option<&str>,
        items: impl FnOnce(&Plan) -> Result<Vec<PlanItem>, Error>,
    ) -> Result<Plan, Error> {
        actor.check()?;
        let tx = self.write()?;
        let plan = load_plan(&tx, id)?;
        let items = items(&plan)?;
        check_proposal(summary, &items)?;
        service_draft_review::check_idle(&tx, id)?;
        save_proposal(&tx, &plan, summary, &items)?;
        let first = plan.state == PlanState::Planning && plan.revision == 0;
        let next = load_plan(&tx, id)?;
        // When the human changed the draft after the request, they first select one of the two drafts.
        let one_draft = next.edits.as_ref().is_none_or(|d| d.revision == next.revision);
        let again = plan.asked.is_some() || service_coordinator::own_draft_needs_review(&tx, &plan)?;
        if first || again && one_draft {
            service_draft_review::open_loop(&tx, &plan)?;
        }
        let plan = load_plan(&tx, id)?;
        tx.commit()?;
        Ok(plan)
    }

    /// Saves the changes of the human. `None` goes back to the draft of the agent.
    pub fn save_draft(&mut self, actor: &Actor, id: i64, draft: Option<&Draft>) -> Result<Plan, Error> {
        self.write_draft(actor, id, draft, false)
    }

    /// Saves the draft and marks it as sent to the agent. The caller tells the agent.
    /// The comments go to the request and leave the draft. The comments of a request with no answer
    /// go again.
    pub fn ask_plan_changes(&mut self, actor: &Actor, id: i64, draft: &Draft) -> Result<Plan, Error> {
        self.write_draft(actor, id, Some(draft), true)
    }

    fn write_draft(&mut self, actor: &Actor, id: i64, draft: Option<&Draft>, ask: bool) -> Result<Plan, Error> {
        need_human(actor)?;
        if let Some(draft) = draft {
            check_draft(draft)?;
            for (i, d) in draft.items.iter().enumerate() {
                check_task_text(&d.item.title, &d.item.description, &d.item.tags, &[])
                    .map_err(|e| Error::Invalid(format!("task {}: {e}", i + 1)))?;
            }
            if draft.items.iter().map(|d| &d.comment).chain([&draft.notes]).any(|t| t.len() > MAX_TEXT_BYTES) {
                return Err(Error::Invalid("comment is larger than 16 KiB".into()));
            }
        }
        let tx = self.write()?;
        let plan = load_plan(&tx, id)?;
        if plan.state != PlanState::Ready {
            return Err(Error::Invalid(format!("plan {id} is {}", plan.state.as_str())));
        }
        service_draft_review::check_idle(&tx, id)?;
        if let Some(draft) = draft {
            let project = find_project(&tx, &plan.project)?.id;
            for (i, d) in draft.items.iter().enumerate() {
                if let Some(reviewers) = &d.item.reviewers {
                    check_reviewer_count(&tx, project, reviewers)
                        .map_err(|e| Error::Invalid(format!("task {}: {e}", i + 1)))?;
                }
            }
        }
        service_draft_review::store_numbers(&tx, &plan)?;
        // A card that the human added gets its number here.
        let mut last_card = plan.last_card;
        let numbered = draft.map(|d| {
            let mut d = d.clone();
            let mut items: Vec<PlanItem> = d.items.iter().map(|d| d.item.clone()).collect();
            last_card = crate::plan::assign_ids(&mut items, &plan.items, &[], last_card);
            d.items.iter_mut().zip(items).for_each(|(d, item)| d.item.id = item.id);
            d
        });
        let draft = numbered.as_ref();
        let edits = draft.map(|d| if ask { json(&d.without_comments()) } else { json(d) }).transpose()?;
        tx.execute(
            "UPDATE plans SET edits = ?1, last_card = ?3 WHERE id = ?2",
            params![edits.unwrap_or_default(), id, last_card],
        )?;
        if let Some(mut request) = draft.filter(|_| ask).cloned() {
            if let Some(sent) = &plan.asked {
                request.add_comments(sent);
            }
            tx.execute("UPDATE plans SET asked = ?1 WHERE id = ?2", params![json(&request)?, id])?;
        }
        set_state(&tx, &plan, PlanState::Ready, "")?;
        let plan = load_plan(&tx, id)?;
        tx.commit()?;
        Ok(plan)
    }

    pub fn plan(&self, id: i64) -> Result<Plan, Error> {
        load_plan(&self.conn, id)
    }

    /// The plans that are not approved or discarded, newest first.
    pub fn open_plans(&self) -> Result<Vec<Plan>, Error> {
        load_plans(
            &self.conn,
            "l.id > ?1 AND l.state IN ('planning','ready','failed') AND p.archived = 0 ORDER BY l.id DESC",
            0,
        )
    }

    /// The approved plans that are not archived, newest first. The GUI reads the change proposals of these plans.
    pub fn approved_plans(&self) -> Result<Vec<Plan>, Error> {
        load_plans(
            &self.conn,
            "l.id > ?1 AND l.state = 'approved' AND l.archived_at IS NULL AND p.archived = 0 ORDER BY l.id DESC",
            0,
        )
    }

    /// The approved plans with all their cards finished, oldest first. A plan needs a card in
    /// `done`: a plan with only archived cards is not complete.
    pub fn finished_plans(&self) -> Result<Vec<FinishedPlan>, Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT l.id, p.key, l.goal, count(*), l.archived_at IS NOT NULL OR p.archived \
             FROM plans l JOIN projects p ON p.id = l.project_id JOIN tasks t ON t.plan_id = l.id AND t.plan_review = 0 \
             WHERE l.state = 'approved' GROUP BY l.id \
             HAVING sum(t.status NOT IN ('done', 'archived')) = 0 AND sum(t.status = 'done') > 0 ORDER BY l.id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(FinishedPlan {
                id: r.get(0)?,
                project: r.get(1)?,
                goal: r.get(2)?,
                cards: r.get(3)?,
                archived: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The plans of a project with their cards, newest first. A discarded plan is not in the
    /// list. An approved plan is in the list while it has a card.
    pub fn project_plans(&self, project_id: i64) -> Result<Vec<PlanProgress>, Error> {
        let plans = load_plans(
            &self.conn,
            "l.project_id = ?1 AND l.state != 'discarded' AND (l.state != 'approved' \
             OR EXISTS (SELECT 1 FROM tasks WHERE plan_id = l.id)) ORDER BY l.id DESC",
            project_id,
        )?;
        let mut links = self.conn.prepare_cached("SELECT id, COALESCE(plan_item, 0) FROM tasks WHERE plan_id = ?1")?;
        plans
            .into_iter()
            .map(|plan| {
                let mut cards = vec![None; plan.items.len()];
                let rows = links.query_map([plan.id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, u32>(1)?)))?;
                for row in rows {
                    let (id, position) = row?;
                    if let Some(card) = (position as usize).checked_sub(1).and_then(|n| cards.get_mut(n)) {
                        *card = Some(load_task(&self.conn, id)?);
                    }
                }
                let spent = self.plan_spent(plan.id)?;
                let branch = if plan.shared_branch {
                    service_merge::plan_branch(&self.conn, plan.id)?.map(|b| b.branch)
                } else {
                    None
                };
                let merge = service_merge::open_plan_merge(&self.conn, &plan)?;
                let all_done = plan.state == PlanState::Approved && cards.iter().flatten().all(|t| t.status.finished());
                let merge_blocked = if all_done && plan.shared_branch && merge.is_none() {
                    service_merge::check_plan_merge(&self.conn, plan.id)
                        .err()
                        .map(|e| e.to_string())
                        .unwrap_or_default()
                } else {
                    String::new()
                };
                let merge_stopped = service_approval::plan_stop(&self.conn, plan.id)?;
                let revertable = (plan.same_agent || plan.shared_branch)
                    && service_revert::check_plan_revert(&self.conn, &plan).is_ok();
                let review = service_plan_review::review_state(&self.conn, &plan)?;
                let review_card = service_plan_review::review_card(&self.conn, plan.id)?;
                Ok(PlanProgress {
                    plan,
                    cards,
                    spent,
                    branch,
                    merge,
                    merge_blocked,
                    merge_stopped,
                    revertable,
                    review,
                    review_card,
                })
            })
            .collect()
    }

    /// The estimate of the cost and tokens of a draft with `cards` cards. It uses the last
    /// 20 cards in `done` of the project that have usage data. It writes nothing.
    pub fn draft_estimate(&self, project: &str, cards: usize) -> Result<DraftEstimate, Error> {
        let project = find_project(&self.conn, project)?;
        let spent = self.card_costs()?;
        let mut stmt = self.conn.prepare_cached(
            "SELECT id FROM tasks WHERE project_id = ?1 AND status = 'done' \
             ORDER BY status_at DESC, id DESC",
        )?;
        let ids = stmt.query_map([project.id], |r| r.get::<_, i64>(0))?;
        let mut costs = Vec::new();
        let mut tokens = Vec::new();
        let mut used = 0;
        for id in ids {
            let Some(spent) = spent.get(&id?) else { continue };
            if spent.with_cost == 0 && spent.with_tokens == 0 {
                continue;
            }
            used += 1;
            if let Some(cost) = spent.cost {
                costs.push(cost);
            }
            if spent.with_tokens > 0 {
                tokens.push((spent.input + spent.output) as f64);
            }
            if used == ESTIMATE_CARDS {
                break;
            }
        }
        Ok(DraftEstimate { cost: estimate_range(&mut costs, cards), tokens: estimate_range(&mut tokens, cards) })
    }

    /// Creates the cards of the draft in one transaction: no agent sees a card before its
    /// dependencies exist. `summary` and `items` are the draft with the changes of the human. The plan
    /// keeps them, and each card keeps its position in the plan. With `same_agent`, one
    /// conversation does the cards.
    pub fn approve_plan(
        &mut self,
        actor: &Actor,
        id: i64,
        summary: &str,
        items: &[PlanItem],
        status: Status,
        same_agent: bool,
    ) -> Result<Vec<Task>, Error> {
        self.approve_plan_with_budget(actor, id, summary, items, (status, same_agent), None)
    }

    /// Creates the cards and sets the optional budget in the same transaction.
    /// No budget argument keeps the saved limits.
    pub fn approve_plan_with_budget(
        &mut self,
        actor: &Actor,
        id: i64,
        summary: &str,
        items: &[PlanItem],
        (status, same_agent): (Status, bool),
        budget: Option<(Option<i64>, Option<i64>)>,
    ) -> Result<Vec<Task>, Error> {
        need_human(actor)?;
        let repo = self.repo_path(&self.plan(id)?.project)?;
        let tx = self.write()?;
        let tasks = approve_plan_tx(&tx, actor, id, (summary, items), (status, same_agent), budget, repo)?;
        tx.commit()?;
        Ok(tasks)
    }

    /// Adds a card to an approved plan, for example to fix its merge. The agent of the plan does it.
    pub fn add_plan_card(&mut self, actor: &Actor, id: i64, title: &str, description: &str) -> Result<Task, Error> {
        need_human(actor)?;
        let tx = self.write()?;
        let task = add_card(&tx, actor, id, title, description)?;
        // The human looked at the plan, so its automatic merge can try again.
        tx.execute("UPDATE plans SET auto_fixes = 0 WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(task)
    }

    /// Selects the plans that must finish before a card of the plan `id` starts. It replaces the
    /// last selection. A card that works already continues.
    pub fn set_plan_waits(&mut self, actor: &Actor, id: i64, waits_on: &[i64]) -> Result<Plan, Error> {
        need_human(actor)?;
        let tx = self.write()?;
        let plan = load_plan(&tx, id)?;
        if plan.archived {
            return Err(Error::Invalid(format!("plan {id} is archived")));
        }
        if plan.state == PlanState::Discarded {
            return Err(Error::Invalid(format!("plan {id} is discarded")));
        }
        for wait in waits_on {
            if *wait == id {
                return Err(Error::Invalid("a plan cannot wait on itself".into()));
            }
            let other = load_plan(&tx, *wait)?;
            if other.project != plan.project {
                return Err(Error::Invalid(format!("plan {wait} is in another project")));
            }
            if other.state == PlanState::Discarded {
                return Err(Error::Invalid(format!("plan {wait} is discarded")));
            }
            if let Some(info) = plan_reaches(&tx, *wait, id)? {
                if info.shared {
                    let mut plans = info.plans;
                    plans.push(*wait);
                    plans.push(id);
                    let node = format!("plan {wait}");
                    let reference = format!("plan {id}");
                    let text = shared_cycle_text(&tx, &node, &reference, &plans, &info.cards)?;
                    return Err(Error::Invalid(text));
                }
                return Err(Error::Invalid(format!("plan {wait} already waits on plan {id}")));
            }
        }
        tx.execute("DELETE FROM plan_deps WHERE plan_id = ?1", [id])?;
        for wait in waits_on {
            tx.execute("INSERT OR IGNORE INTO plan_deps (plan_id, waits_on_id) VALUES (?1, ?2)", [id, *wait])?;
        }
        tx.execute("UPDATE plans SET updated_at = ?1 WHERE id = ?2", [now(), id])?;
        record(&tx, "plan.changed", find_project(&tx, &plan.project)?.id, None)?;
        let plan = load_plan(&tx, id)?;
        tx.commit()?;
        Ok(plan)
    }

    /// Replaces the limits of a draft or approved plan. Only the human can change them.
    pub fn set_plan_budget(
        &mut self,
        actor: &Actor,
        id: i64,
        cost_limit_cents: Option<i64>,
        token_limit: Option<i64>,
    ) -> Result<Plan, Error> {
        need_human(actor)?;
        let tx = self.write()?;
        let plan = load_plan(&tx, id)?;
        if plan.archived || !(plan.state.open() || plan.state == PlanState::Approved) {
            return Err(Error::Invalid(format!("plan {id} is not a draft or an active approved plan")));
        }
        write_plan_budget(&tx, id, cost_limit_cents, token_limit)?;
        record(&tx, "plan.changed", find_project(&tx, &plan.project)?.id, None)?;
        let plan = load_plan(&tx, id)?;
        tx.commit()?;
        Ok(plan)
    }

    /// Selects the branch where the plan starts and merges. Empty: the base branch of the
    /// project. The approval makes a branch that does not exist.
    pub fn set_plan_target(&mut self, actor: &Actor, id: i64, branch: &str) -> Result<Plan, Error> {
        need_human(actor)?;
        let branch = branch.trim();
        if !branch.is_empty() {
            let repo = self
                .repo_path(&self.plan(id)?.project)?
                .ok_or_else(|| Error::Invalid("the repository folder does not exist".into()))?;
            crate::worktree::check_target(&repo, branch)?;
        }
        let tx = self.write()?;
        let plan = load_plan(&tx, id)?;
        if !plan.state.open() {
            return Err(Error::Invalid(format!("plan {id} is {}", plan.state.as_str())));
        }
        let project = find_project(&tx, &plan.project)?.id;
        if !branch.is_empty() && service_workflow::load_workflow(&tx, project)?.concurrency != Concurrency::Worktree {
            return Err(Error::Invalid("a plan has a target branch only in a project with worktrees".into()));
        }
        tx.execute("UPDATE plans SET target_branch = ?1, updated_at = ?2 WHERE id = ?3", params![branch, now(), id])?;
        record(&tx, "plan.changed", project, None)?;
        let plan = load_plan(&tx, id)?;
        tx.commit()?;
        Ok(plan)
    }

    /// The branch where the plan starts and merges. Empty: the `HEAD` of the repository.
    pub(crate) fn plan_base(&self, id: i64) -> Result<String, Error> {
        let plan = self.plan(id)?;
        Ok(plan.base_branch(&self.workflow(&plan.project)?).to_string())
    }

    /// The base branch of a card: the target of its revert or its merge of branches, else the target of its plan, else the base
    /// branch of the project.
    pub(crate) fn card_base(&self, task_id: i64) -> Result<String, Error> {
        if let Some(target) = service_merge_card::card_target(&self.conn, task_id)? {
            return Ok(target.branch);
        }
        let sql = "SELECT l.target_branch FROM tasks t JOIN plans l ON l.id = t.plan_id \
                   WHERE t.id = ?1 AND l.target_branch <> ''";
        match self.conn.prepare_cached(sql)?.query_row([task_id], |r| r.get(0)).optional()? {
            Some(target) => Ok(target),
            None => Ok(self.workflow(&load_task(&self.conn, task_id)?.project)?.base_branch),
        }
    }

    pub fn discard_plan(&mut self, actor: &Actor, id: i64) -> Result<(), Error> {
        need_human(actor)?;
        self.move_plan(id, &[PlanState::Planning, PlanState::Ready, PlanState::Failed], PlanState::Discarded, "")
    }

    /// Archives an approved plan and moves all its cards to `archived`, in one transaction.
    pub fn archive_plan(&mut self, actor: &Actor, id: i64) -> Result<(), Error> {
        need_human(actor)?;
        let tx = self.write()?;
        let plan = load_plan(&tx, id)?;
        if plan.archived {
            return Err(Error::Invalid(format!("plan {id} is already archived")));
        }
        if plan.state != PlanState::Approved {
            let state = plan.state.as_str();
            return Err(Error::Invalid(format!("plan {id} is {state}; only an approved plan can be archived")));
        }
        let cards = tx
            .prepare("SELECT id FROM tasks WHERE plan_id = ?1 AND status <> 'archived' ORDER BY plan_item, id")?
            .query_map([id], |r| r.get::<_, i64>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        service_plan_review::cancel_review_runs(&tx, &plan, "the plan is archived")?;
        set_archived(&tx, &plan, Some(now()))?;
        service_plan_change::cancel(&tx, id)?;
        for card in cards {
            let reference = load_task(&tx, card)?.reference;
            let up = TaskUpdate { status: Some(Status::Archived), ..Default::default() };
            update_task_tx(&tx, actor, &reference, up)?;
        }
        // The archive finishes the cards with no approval, so only the human merges the branch now.
        tx.execute("DELETE FROM plan_merges WHERE plan_id = ?1", [id])?;
        tx.execute("UPDATE plans SET auto_merge = '' WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(())
    }

    /// Brings back an archived plan. Its cards stay in `archived`.
    pub fn unarchive_plan(&mut self, actor: &Actor, id: i64) -> Result<(), Error> {
        need_human(actor)?;
        let tx = self.write()?;
        let plan = load_plan(&tx, id)?;
        if !plan.archived {
            return Err(Error::Invalid(format!("plan {id} is not archived")));
        }
        set_archived(&tx, &plan, None)?;
        tx.commit()?;
        Ok(())
    }

    /// Puts a failed plan back in progress. The caller starts the agent again.
    pub fn retry_plan(&mut self, actor: &Actor, id: i64) -> Result<Plan, Error> {
        need_human(actor)?;
        self.move_plan(id, &[PlanState::Failed], PlanState::Planning, "")?;
        self.plan(id)
    }

    /// The agent stopped. A plan with a draft does not change.
    pub fn fail_plan(&mut self, id: i64, reason: &str) -> Result<(), Error> {
        if self.plan(id)?.state != PlanState::Planning {
            return Ok(());
        }
        self.move_plan(id, &[PlanState::Planning], PlanState::Failed, reason)
    }

    fn move_plan(&mut self, id: i64, from: &[PlanState], to: PlanState, reason: &str) -> Result<(), Error> {
        let tx = self.write()?;
        let plan = load_plan(&tx, id)?;
        if !from.contains(&plan.state) {
            return Err(Error::Invalid(format!("plan {id} is {}", plan.state.as_str())));
        }
        // A discarded plan holds no plan and waits for none.
        if to == PlanState::Discarded {
            service_draft_review::cancel(&tx, id)?;
            tx.execute("DELETE FROM plan_deps WHERE plan_id = ?1 OR waits_on_id = ?1", [id])?;
        }
        set_state(&tx, &plan, to, reason)?;
        tx.commit()?;
        Ok(())
    }
}
