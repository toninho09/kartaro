//! The service layer. All reads and writes go through `Service`.
//!
//! Rules:
//! - Each write is one transaction.
//! - Each write records an event in the same transaction.
//! - The business rules live here, not in the GUI, MCP or CLI.
//!
//! Doc: docs/business-rules.md

use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params, params_from_iter};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::filter::{Filter, Order, SortKey, WAITING_SQL};
use crate::model::*;
use crate::watch::Watch;
use crate::workflow::AgentChoice;
use crate::{Error, db, repo};

#[path = "service_query.rs"]
mod service_query;
#[path = "service_rows.rs"]
mod service_rows;
#[path = "service_scope.rs"]
mod service_scope;
#[path = "service_update.rs"]
mod service_update;

use service_rows::{
    BOARD_ORDER, TASK_COLUMNS, column, order_sql, owner_text, priority_text, select_tasks, sort_tasks, state_row,
    tags_text, task_row,
};
use service_update::{NeededCheck, needed_check, update_task_tx};

/// The time without a signal from the owner agent before the lease expires (2 hours).
pub const LEASE_SECS: i64 = 7_200;

#[path = "service_acp.rs"]
mod service_acp;
#[path = "service_alert.rs"]
mod service_alert;
#[path = "service_approval.rs"]
mod service_approval;
#[path = "service_attachment.rs"]
mod service_attachment;
#[path = "service_chat.rs"]
mod service_chat;
#[path = "service_check.rs"]
mod service_check;
#[path = "service_code.rs"]
mod service_code;
#[path = "service_comment.rs"]
mod service_comment;
#[path = "service_coordinator.rs"]
mod service_coordinator;
#[path = "service_coordinator_wake.rs"]
mod service_coordinator_wake;
#[path = "service_draft_review.rs"]
mod service_draft_review;
pub use service_draft_review::{
    CardPoint, DraftReview, DraftReviewSettings, DraftReviewState, PlanDep, PlanOp, PlanQuestion,
};
#[path = "service_digest.rs"]
mod service_digest;
#[path = "service_event.rs"]
mod service_event;
#[path = "service_forge.rs"]
mod service_forge;
#[path = "service_memory.rs"]
mod service_memory;
#[path = "service_merge.rs"]
mod service_merge;
#[path = "service_merge_card.rs"]
mod service_merge_card;
#[path = "service_plan.rs"]
mod service_plan;
#[path = "service_plan_change.rs"]
mod service_plan_change;
#[path = "service_plan_change_request.rs"]
mod service_plan_change_request;
pub use service_plan_change::{
    PlanChange, PlanChangeCard, PlanChangeDependency, PlanChangeOp, PlanChangeState, PlanChangeTarget,
};
pub use service_plan_change_request::{PlanChangeRequest, PlanChangeRequestState};
#[path = "service_plan_review.rs"]
mod service_plan_review;
#[path = "service_project.rs"]
mod service_project;
#[path = "service_question.rs"]
mod service_question;
#[path = "service_queue.rs"]
mod service_queue;
#[path = "service_request.rs"]
mod service_request;
#[path = "service_revert.rs"]
mod service_revert;
#[path = "service_reviewers.rs"]
mod service_reviewers;
#[path = "service_schedule.rs"]
mod service_schedule;
#[path = "service_session.rs"]
mod service_session;
#[path = "service_storage.rs"]
mod service_storage;
#[path = "service_team.rs"]
mod service_team;
#[path = "service_team_memory.rs"]
mod service_team_memory;
#[path = "service_team_work.rs"]
mod service_team_work;
#[path = "service_timeline.rs"]
mod service_timeline;
#[path = "service_workflow.rs"]
mod service_workflow;
pub(crate) use service_acp::check_message;
pub use service_acp::{AcpRequest, AcpRequestKind, TalkAnswer, TalkQuestion};
pub use service_alert::{AlertSettings, DestinationState, LastDelivery, QueuedAlert, SendResult};
pub(crate) use service_approval::PlanMerge;
pub(crate) use service_attachment::guess_mime;
use service_attachment::*;
pub(crate) use service_check::PendingCheck;
use service_code::*;
use service_comment::*;
pub use service_coordinator::{
    CoordinatorDecision, CoordinatorNote, CoordinatorNoteChange, CoordinatorSetup, MemberChange, MemberOutcome, Steer,
};
pub use service_coordinator_wake::{CoordinatorStatus, HeldEvents, WAKE_PREFIX};
pub(crate) use service_coordinator_wake::{CoordinatorWork, TurnEnd};
pub use service_digest::{Digest, DigestItem};
use service_event::*;
pub use service_forge::{ImportedIssue, IssueLink};
pub use service_memory::{
    MAX_MEMORY_BYTES, MAX_NOTE_CHARS, MAX_PENDING_NOTES, MEMORY_RULE, Note, ReviewHistory, ReviewNote, answer_note,
    memory_text, review_note,
};
pub use service_merge::{CardBranch, CardMerge, CheckCommand, OldBranch, PlanUpdate};
pub use service_merge_card::CardTarget;
pub use service_project::ProjectSandbox;
pub(crate) use service_project::full_path;
use service_project::*;
pub use service_queue::{MergeOrder, QueuedMerge};
pub use service_request::{CardRequest, RequestOf, RequestStart};
pub use service_revert::{CardRevert, PlanRevert, RevertSource};
pub use service_reviewers::{EffectiveReviewers, ReviewerWarning};
use service_reviewers::{check_card_reviewers, pin_reviewers, reviewers_text, set_task_reviewers};
use service_scope::*;
pub use service_storage::{Cleanup, StorageUse};
pub(crate) use service_team::expand;
pub use service_team::{
    MAX_GUIDELINE_BYTES, MAX_MEMBER_NAME_CHARS, MAX_USE_FOR_CHARS, Member, MemberDraft, MemberUses,
};
use service_team::{check_member, choice_text, without_archived};
pub use service_team_memory::{MemberNote, NoteAction, NoteChange};
pub use service_team_work::{MemberWork, MemberWorks, WorkOwner};
pub(crate) use service_workflow::limit_text;
pub(crate) use service_workflow::{SHOWN_RUN_SQL, run_number_line};

// All business rules live in `Service`. Each write is one `IMMEDIATE` transaction and records an event (A-03).
pub struct Service {
    conn: Connection,
    /// The `files/` directory of the attachments.
    files: PathBuf,
    /// `true` when `files` is temporary and goes away with the service (`open_in_memory`).
    own_files: bool,
}

impl Drop for Service {
    fn drop(&mut self) {
        if self.own_files {
            let _ = std::fs::remove_dir_all(&self.files);
        }
    }
}

/// The states of a run that still has work.
const ACTIVE_RUNS: &str = "('queued', 'starting', 'running', 'waiting')";

// Tag text is normalized here: no `#` and no case (A-18).
fn clean_tags(tags: &[String]) -> Vec<String> {
    let mut out: Vec<String> = tags
        .iter()
        .flat_map(|t| t.split([',', ' ']))
        .map(|t| t.trim().replace('#', "").to_lowercase())
        .filter(|t| !t.is_empty())
        .collect();
    out.sort();
    out.dedup();
    out
}

static FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

fn check_priority(priority: Option<u8>) -> Result<(), Error> {
    if let Some(p) = priority
        && p > 3
    {
        return Err(Error::Invalid(format!("unknown priority 'P{p}'; use P0, P1, P2 or P3")));
    }
    Ok(())
}

/// The limits of the title, the description, the tags and the steps of a task.
fn check_task_text(title: &str, description: &str, tags: &[String], steps: &[Step]) -> Result<(), Error> {
    for (field, text) in [("title", title), ("description", description)] {
        if text.len() > MAX_TEXT_BYTES {
            return Err(Error::Invalid(format!("{field} is larger than 16 KiB")));
        }
    }
    if let Some(tag) = tags.iter().find(|tag| tag.len() > MAX_TAG_BYTES) {
        return Err(Error::Invalid(format!("tag '{tag}' is longer than 64 bytes")));
    }
    if steps.len() > MAX_STEPS {
        return Err(Error::Invalid("a task has at most 500 steps".into()));
    }
    Ok(())
}

/// The checks of a new task that need no database.
fn check_new_task(new: &NewTask) -> Result<(), Error> {
    if new.title.trim().is_empty() {
        return Err(Error::Invalid("title cannot be empty".into()));
    }
    check_priority(new.priority)?;
    check_task_text(new.title.trim(), &new.description, &clean_tags(&new.tags), &new.steps)
}

/// Saves the agent of a card. `None`: the workflow selects it.
fn set_task_agent(tx: &Transaction, id: i64, choice: Option<&AgentChoice>) -> Result<(), Error> {
    let c = choice.cloned().unwrap_or_default();
    tx.execute(
        "UPDATE tasks SET agent = ?1, model = ?2, effort = ?3, profile = ?4, member_id = ?5 WHERE id = ?6",
        params![choice.map(|c| &c.agent), c.model, c.effort, c.profile, c.member, id],
    )?;
    Ok(())
}

/// Refuses a choice of reviewers by an agent: it selects the commands that run on the computer of the
/// human.
fn check_reviewers_actor(actor: &Actor) -> Result<(), Error> {
    match actor {
        Actor::Human => Ok(()),
        Actor::Agent(_) => Err(Error::Forbidden("agents cannot change the reviewers of a card".into())),
    }
}

/// Creates a task in the transaction of the caller. Call `check_new_task` first.
fn create_task_tx(tx: &Transaction, actor: &Actor, project_key: &str, new: NewTask) -> Result<Task, Error> {
    let title = new.title.trim();
    let status = new.status.unwrap_or(Status::Todo);
    if matches!(actor, Actor::Agent(_)) && !matches!(status, Status::Backlog | Status::Todo) {
        return Err(Error::Forbidden("agents create tasks only in backlog or todo".into()));
    }
    let tags = clean_tags(&new.tags);
    let ts = now();
    let project = find_project(tx, project_key)?;
    if project.archived {
        return Err(Error::Invalid(format!("project '{}' is archived", project.key)));
    }
    let dep_ids = new.waits_on.iter().map(|r| find_task_id(tx, r)).collect::<Result<Vec<_>, _>>()?;
    let parent_id = match new.parent.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
        Some(r) => Some(check_parent(tx, None, project.id, r)?),
        None => None,
    };
    if let Some(id) = parent_id {
        check_subtask_actor(tx, actor, id)?;
    }
    if let Some(choice) = &new.reviewers {
        check_reviewers_actor(actor)?;
        check_card_reviewers(tx, project.id, choice)?;
    }
    let number: i64 = tx.query_row(
        "UPDATE projects SET next_number = next_number + 1 WHERE id = ?1 RETURNING next_number - 1",
        [project.id],
        |r| r.get(0),
    )?;
    let position = next_position(tx, project.id, status)?;
    let steps = serde_json::to_string(&new.steps).map_err(|e| Error::Invalid(e.to_string()))?;
    tx.execute(
        "INSERT INTO tasks (project_id, number, title, description, status, position, priority, human_only,
                                created_by, created_at, updated_at, status_at, steps, parent_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10, ?10, ?11, ?12)",
        params![
            project.id,
            number,
            title,
            new.description,
            status.as_str(),
            position,
            new.priority,
            new.human,
            actor.name(),
            ts,
            steps,
            parent_id
        ],
    )?;
    let id = tx.last_insert_rowid();
    if matches!(actor, Actor::Agent(_)) && service_coordinator::holds_merge(&project) {
        tx.execute("UPDATE tasks SET hold_merge = 1 WHERE id = ?1", [id])?;
    }
    for tag in &tags {
        tx.execute("INSERT INTO task_tags (task_id, tag) VALUES (?1, ?2)", params![id, tag])?;
    }
    if new.reviewers.is_some() {
        set_task_reviewers(tx, id, new.reviewers.as_ref())?;
        if status == Status::Review {
            pin_reviewers(tx, id)?;
        }
    }
    // Only a new subtask can close a cycle: its parent waits on it. The error drops the transaction.
    if parent_id.is_some()
        && let Some(message) = cycle(tx, &format!("{}#{number}", project.key), id, parent_id, &dep_ids, false, None)?
    {
        return Err(Error::Invalid(message));
    }
    for dep in dep_ids {
        tx.execute("INSERT OR IGNORE INTO task_deps (task_id, waits_on_id) VALUES (?1, ?2)", params![id, dep])?;
    }
    record(tx, "task.created", project.id, Some(id))?;
    load_task(tx, id)
}

fn find_task_id(conn: &Connection, reference: &str) -> Result<i64, Error> {
    let (key, number) = parse_reference(reference)?;
    let key = key.trim().to_lowercase();
    check_scope(conn, Some(&key))?;
    conn.query_row(
        "SELECT t.id FROM tasks t JOIN projects p ON p.id = t.project_id WHERE p.key = ?1 AND t.number = ?2",
        params![key, number],
        |r| r.get(0),
    )
    .optional()?
    .ok_or_else(|| Error::NotFound(format!("no task {reference}")))
}

/// One edge of the graph of dependencies. `shared` is the shared-branch plan that expanded a
/// dependency on one of its cards into the dependency on all its non-archived cards.
#[derive(Clone, Copy)]
struct WaitEdge {
    node: i64,
    shared: Option<i64>,
}

/// A path in the graph of dependencies. `cards` has the task IDs on the path. `plans` has the plans on
/// the path. `shared` is `true` when the path uses a shared-branch plan.
struct Route {
    node: i64,
    cards: Vec<i64>,
    plans: Vec<i64>,
    shared: bool,
}

/// The graph of dependencies. It also finds the shared-branch plans that are already in the base branch
/// with no new work.
struct Waits<'a> {
    conn: &'a Connection,
    in_base: HashMap<i64, bool>,
    forced_open_plan: Option<i64>,
    open_card: Option<i64>,
    closed_card: Option<i64>,
}

impl<'a> Waits<'a> {
    fn new(
        conn: &'a Connection,
        forced_open_plan: Option<i64>,
        open_card: Option<i64>,
        closed_card: Option<i64>,
    ) -> Self {
        Waits { conn, in_base: HashMap::new(), forced_open_plan, open_card, closed_card }
    }

    /// The non-archived cards of a shared-branch plan. When a write reopens a card, the card counts
    /// before the write too. When a write archives a card, the card does not count.
    fn shared_plan_cards(&self, plan_id: i64) -> Result<Vec<i64>, Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id FROM tasks WHERE plan_id = ?1 AND plan_review = 0 AND (status <> 'archived' OR id = ?2) AND id <> ?3",
        )?;
        let rows =
            stmt.query_map([plan_id, self.open_card.unwrap_or(0), self.closed_card.unwrap_or(0)], |r| r.get(0))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// `true` when `plan_id` is a shared-branch plan that is in the base branch and has no new work.
    fn plan_in_base(&mut self, plan_id: i64) -> Result<bool, Error> {
        if let Some(&value) = self.in_base.get(&plan_id) {
            return Ok(value);
        }
        let info: Option<(String, bool)> = self
            .conn
            .query_row(
                "SELECT p.key, l.shared_branch FROM plans l JOIN projects p ON p.id = l.project_id WHERE l.id = ?1",
                [plan_id],
                |r| Ok((r.get(0)?, r.get::<_, bool>(1)?)),
            )
            .optional()?;
        let mut value = false;
        if let Some((key, true)) = info
            && self.forced_open_plan != Some(plan_id)
        {
            let branch = crate::worktree::branch(&format!("{key}-plan{plan_id}"));
            value = self.conn.query_row(
                "SELECT EXISTS (SELECT 1 FROM merges m JOIN tasks t ON t.id = m.task_id \
                 WHERE t.plan_id = ?1 AND m.branch = ?2 AND m.revert_commit = '' \
                 AND NOT EXISTS (SELECT 1 FROM tasks x WHERE x.plan_id = ?1 AND x.plan_review = 0 AND x.status NOT IN ('done', 'archived')) \
                 AND m.created_at >= (SELECT COALESCE(MAX(status_at), 0) FROM tasks x WHERE x.plan_id = ?1 AND x.plan_review = 0 AND x.status = 'done'))",
                params![plan_id, branch],
                |r| r.get(0),
            )?;
        }
        self.in_base.insert(plan_id, value);
        Ok(value)
    }

    fn plan_is_shared(&mut self, plan_id: i64) -> Result<bool, Error> {
        let shared: Option<bool> = self
            .conn
            .query_row("SELECT shared_branch FROM plans WHERE id = ?1", [plan_id], |r| r.get::<_, bool>(0))
            .optional()?;
        Ok(shared.unwrap_or(false))
    }

    fn task_plan(&self, task_id: i64) -> Result<Option<i64>, Error> {
        Ok(self
            .conn
            .query_row("SELECT plan_id FROM tasks WHERE id = ?1", [task_id], |r| r.get::<_, Option<i64>>(0))
            .optional()?
            .flatten())
    }

    /// The edges of a dependency on one task. A dependency from outside a shared-branch plan on a card
    /// of the plan is a dependency on all non-archived cards of the plan.
    fn expand_dep(&mut self, task_id: i64, dep_id: i64) -> Result<Vec<WaitEdge>, Error> {
        if let Some(plan) = self.task_plan(dep_id)?
            && self.task_plan(task_id)? != Some(plan)
            && self.plan_is_shared(plan)?
        {
            if self.plan_in_base(plan)? {
                return Ok(Vec::new());
            }
            return Ok(self
                .shared_plan_cards(plan)?
                .into_iter()
                .map(|id| WaitEdge { node: id, shared: Some(plan) })
                .collect());
        }
        Ok(vec![WaitEdge { node: dep_id, shared: None }])
    }

    fn plan_wait_edges(&mut self, plan_id: i64) -> Result<Vec<WaitEdge>, Error> {
        let waits: Vec<i64> =
            column(self.conn, "SELECT waits_on_id FROM plan_deps WHERE plan_id = ?1 ORDER BY waits_on_id", plan_id)?;
        let mut out = Vec::new();
        for id in waits {
            if !self.plan_in_base(id)? {
                out.push(WaitEdge { node: -id, shared: None });
            }
        }
        Ok(out)
    }

    /// What the node `node` waits on. A node is the ID of a task, or the negative ID of a plan: a
    /// task waits on its dependencies, its subtasks and the plans that its plan waits for. A plan waits on
    /// its cards and on those plans. `skip` is a subtask that does not count.
    fn waits_of(&mut self, node: i64, skip: i64) -> Result<Vec<WaitEdge>, Error> {
        if node < 0 {
            let plan_id = -node;
            if self.plan_in_base(plan_id)? {
                return Ok(Vec::new());
            }
            let cards: Vec<i64> = if self.plan_is_shared(plan_id)? {
                self.shared_plan_cards(plan_id)?
            } else {
                column(self.conn, "SELECT id FROM tasks WHERE plan_id = ?1 AND plan_review = 0", plan_id)?
            };
            let mut out: Vec<WaitEdge> = cards.into_iter().map(|id| WaitEdge { node: id, shared: None }).collect();
            out.extend(self.plan_wait_edges(plan_id)?);
            return Ok(out);
        }
        let deps: Vec<i64> = column(self.conn, "SELECT waits_on_id FROM task_deps WHERE task_id = ?1", node)?;
        let mut out = Vec::new();
        for dep in deps {
            out.extend(self.expand_dep(node, dep)?);
        }
        let subs: Vec<i64> = self
            .conn
            .prepare_cached("SELECT id FROM tasks WHERE parent_id = ?1 AND id <> ?2")?
            .query_map([node, skip], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        out.extend(subs.into_iter().map(|id| WaitEdge { node: id, shared: None }));
        if let Some(plan) = self.task_plan(node)? {
            out.extend(self.plan_wait_edges(plan)?);
        }
        Ok(out)
    }
}

/// The text of a node of the dependency graph in an error.
pub(super) fn node_name(conn: &Connection, node: i64) -> Result<String, Error> {
    if node < 0 { Ok(format!("plan {}", -node)) } else { Ok(load_task(conn, node)?.reference) }
}

/// The error of a cycle that uses a shared-branch plan. It names the cards and the plans.
pub(super) fn shared_cycle_text(
    conn: &Connection,
    node: &str,
    reference: &str,
    plans: &[i64],
    cards: &[i64],
) -> Result<String, Error> {
    let mut plans = plans.to_vec();
    plans.sort_unstable();
    plans.dedup();
    let plan_text = if plans.len() == 1 {
        format!("through plan {}", plans[0])
    } else {
        let list = plans.iter().map(|id| format!("plan {id}")).collect::<Vec<_>>().join(", ");
        format!("through {list}")
    };
    let mut refs = Vec::new();
    for id in cards {
        let reference = load_task(conn, *id)?.reference;
        if !refs.contains(&reference) {
            refs.push(reference);
        }
    }
    let suffix = if refs.is_empty() { String::new() } else { format!(": {}", refs.join(", ")) };
    Ok(format!("{node} already waits on {reference} {plan_text}{suffix}"))
}

/// The error of a dependency cycle: a task that the task `reference` waits on (`waits_on`) reaches a
/// task that waits on the task again. A parent waits on its subtasks, so `parent` waits on
/// the task. `None` when there is no cycle. `open_plan` is `true` when a write keeps the task open:
/// then its shared-branch plan is not in the base branch after the write. `closed_card` is the task
/// when the write archives it.
fn cycle(
    conn: &Connection,
    reference: &str,
    task_id: i64,
    parent: Option<i64>,
    waits_on: &[i64],
    open_plan: bool,
    closed_card: Option<i64>,
) -> Result<Option<String>, Error> {
    if let Some(id) = parent
        && waits_on.contains(&id)
    {
        return Ok(Some(format!("{} already waits on {reference}", load_task(conn, id)?.reference)));
    }
    let (forced_open_plan, open_card) = if open_plan {
        let plan = conn
            .query_row("SELECT plan_id FROM tasks WHERE id = ?1", [task_id], |r| r.get::<_, Option<i64>>(0))
            .optional()?
            .flatten();
        (plan, Some(task_id))
    } else {
        (None, None)
    };
    let mut waits = Waits::new(conn, forced_open_plan, open_card, closed_card);
    let mut initial = Vec::new();
    for dep in waits_on {
        initial.extend(waits.expand_dep(task_id, *dep)?);
    }
    if let Some(plan) = waits.task_plan(task_id)? {
        initial.extend(waits.plan_wait_edges(plan)?);
    }
    let subs: Vec<i64> = column(conn, "SELECT id FROM tasks WHERE parent_id = ?1", task_id)?;
    initial.extend(subs.into_iter().map(|id| WaitEdge { node: id, shared: None }));
    let mut queue: VecDeque<Route> = VecDeque::new();
    let mut seen: HashSet<i64> = HashSet::new();
    for edge in initial {
        if edge.node == task_id {
            continue;
        }
        if let Some(parent) = parent
            && edge.node == parent
        {
            if let Some(plan) = edge.shared {
                let parent_name = node_name(conn, parent)?;
                let text = shared_cycle_text(conn, &parent_name, reference, &[plan], &[task_id, parent])?;
                return Ok(Some(text));
            }
            return Ok(Some(format!("{} already waits on {reference}", load_task(conn, parent)?.reference)));
        }
        if !seen.insert(edge.node) {
            continue;
        }
        let mut cards = vec![task_id];
        if edge.node > 0 {
            cards.push(edge.node);
        }
        let mut plans = Vec::new();
        if let Some(plan) = edge.shared {
            plans.push(plan);
        }
        if edge.node < 0 {
            plans.push(-edge.node);
        }
        queue.push_back(Route { node: edge.node, cards, plans, shared: edge.shared.is_some() });
    }
    while let Some(route) = queue.pop_front() {
        // The parent of the task in the database does not count: a write can change it.
        let next = waits.waits_of(route.node, task_id)?;
        if let Some(parent) = parent
            && let Some(edge) = next.iter().find(|edge| edge.node == parent)
        {
            let closing = format!("{} already waits on {reference}", load_task(conn, parent)?.reference);
            if !route.shared && edge.shared.is_none() {
                return Ok(Some(closing));
            }
            let mut plans = route.plans.clone();
            if let Some(plan) = edge.shared {
                plans.push(plan);
            }
            let mut cards = route.cards;
            cards.push(parent);
            let text = shared_cycle_text(conn, &node_name(conn, parent)?, reference, &plans, &cards)?;
            return Ok(Some(text));
        }
        for edge in next {
            if edge.node == task_id {
                let mut plans = route.plans.clone();
                if let Some(plan) = edge.shared {
                    plans.push(plan);
                }
                if !route.shared && edge.shared.is_none() {
                    return Ok(Some(format!("{} already waits on {reference}", node_name(conn, route.node)?)));
                }
                let node = node_name(conn, route.node)?;
                return Ok(Some(shared_cycle_text(conn, &node, reference, &plans, &route.cards)?));
            }
            if seen.insert(edge.node) {
                let mut cards = route.cards.clone();
                if edge.node > 0 && cards.last() != Some(&edge.node) {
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

/// The references of the tasks in `ids` that are not finished.
fn open_refs(conn: &Connection, ids: &[i64]) -> Result<Vec<String>, Error> {
    let mut stmt = conn.prepare_cached(
        "SELECT p.key || '#' || t.number FROM tasks t JOIN projects p ON p.id = t.project_id \
         WHERE t.id = ?1 AND t.status NOT IN ('done', 'archived')",
    )?;
    let mut refs = Vec::new();
    for id in ids {
        let reference: Option<String> = stmt.query_row([id], |r| r.get(0)).optional()?;
        if let Some(reference) = reference {
            refs.push(reference);
        }
    }
    Ok(refs)
}

/// The tasks that wait on `task_id`, in board order.
fn load_blocks(conn: &Connection, task_id: i64) -> Result<Vec<Blocked>, Error> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT p.key || '#' || t.number, t.status FROM task_deps d JOIN tasks t ON t.id = d.task_id \
         JOIN projects p ON p.id = t.project_id WHERE d.waits_on_id = ?1 {BOARD_ORDER}"
    ))?;
    let rows = stmt.query_map([task_id], |r| {
        let status: String = r.get(1)?;
        Ok(Blocked { reference: r.get(0)?, status: Status::parse(&status).unwrap_or(Status::Todo) })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn load_task(conn: &Connection, id: i64) -> Result<Task, Error> {
    let mut stmt = conn.prepare_cached(&select_tasks("t.id = ?1", ""))?;
    Ok(stmt.query_row([id], task_row)?)
}

fn find_task(conn: &Connection, reference: &str) -> Result<Task, Error> {
    load_task(conn, find_task_id(conn, reference)?)
}

/// The changes of `task_id` from `update_task`, newest first.
fn load_changes(conn: &Connection, task_id: i64) -> Result<Vec<TaskChange>, Error> {
    let mut stmt = conn.prepare_cached(
        "SELECT field, old_value, new_value, actor_kind, actor_name, created_at FROM task_changes
         WHERE task_id = ?1 ORDER BY id DESC",
    )?;
    let rows = stmt.query_map([task_id], |r| {
        Ok(TaskChange {
            field: r.get(0)?,
            old_value: r.get(1)?,
            new_value: r.get(2)?,
            actor_kind: r.get(3)?,
            actor_name: r.get(4)?,
            created_at: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn next_position(conn: &Connection, project_id: i64, status: Status) -> Result<f64, Error> {
    Ok(conn.query_row(
        "SELECT COALESCE(MAX(position), 0) + 1 FROM tasks WHERE project_id = ?1 AND status = ?2",
        params![project_id, status.as_str()],
        |r| r.get(0),
    )?)
}

// With `agents_can_finish = false`, only a human moves a task to `done` or `closed`.
fn check_agent_move(conn: &Connection, task: &Task, me: &str, to: Status) -> Result<(), Error> {
    if let Some(owner) = &task.owner
        && owner != me
    {
        return Err(Error::Forbidden(format!("{} belongs to {owner}", task.reference)));
    }
    match to {
        Status::AwaitingHuman => Err(Error::Invalid("use ask_human to wait for a human decision".into())),
        Status::Done | Status::Archived => {
            let p = find_project(conn, &task.project)?;
            if p.agents_can_finish {
                Ok(())
            } else {
                Err(Error::Forbidden(format!("agents cannot finish tasks in project '{}'; use status review", p.key)))
            }
        }
        Status::Doing if task.human => Err(Error::Forbidden(format!("{} is for humans only", task.reference))),
        Status::Doing if task.waiting => Err(Error::Forbidden(waiting_text(conn, task))),
        _ => Ok(()),
    }
}

/// The error text of a waiting task: the open `waits_on` tasks, the open plans and the open
/// subtasks (rule 6).
fn waiting_text(conn: &Connection, task: &Task) -> String {
    let mut reasons = Vec::new();
    if let Some(reason) = &task.plan_change_hold {
        reasons.push(reason.clone());
    }
    let is_open = |r: &&String| !find_task(conn, r).is_ok_and(|t| t.status.is_finished());
    let open: Vec<&str> = task.waits_on.iter().filter(is_open).map(String::as_str).collect();
    if !open.is_empty() {
        reasons.push(format!("waits on {}", open.join(", ")));
    }
    if !task.waits_on_plans.is_empty() {
        reasons.push(format!("waits on {}", task.plans_text()));
    }
    let (done, total) = task.children;
    if done < total {
        reasons.push(format!("has open subtasks ({done}/{total} done)"));
    }
    format!("{} {}", task.reference, reasons.join(" and "))
}

/// Checks the new parent `parent_ref` of the task `task_id` in project `project_id` and
/// returns the ID of the parent. `task_id` is `None` for a new task.
fn check_parent(conn: &Connection, task_id: Option<i64>, project_id: i64, parent_ref: &str) -> Result<i64, Error> {
    let parent = find_task(conn, parent_ref)?;
    if parent.project_id != project_id {
        let key: String = conn.query_row("SELECT key FROM projects WHERE id = ?1", [project_id], |r| r.get(0))?;
        return Err(Error::Invalid(format!("the parent must be in project '{key}'")));
    }
    if Some(parent.id) == task_id {
        return Err(Error::Invalid("a task cannot be its own parent".into()));
    }
    if parent.parent.is_some() {
        return Err(Error::Invalid(format!("{} is a subtask; a subtask cannot have subtasks", parent.reference)));
    }
    if let Some(id) = task_id {
        let children: i64 = conn.query_row("SELECT count(*) FROM tasks WHERE parent_id = ?1", [id], |r| r.get(0))?;
        if children > 0 {
            let task = load_task(conn, id)?;
            return Err(Error::Invalid(format!(
                "{} has subtasks; a task with subtasks cannot have a parent",
                task.reference
            )));
        }
    }
    Ok(parent.id)
}

/// An agent adds a subtask to a card of another owner only while a review run works on the card. The
/// parent then waits for the subtask. As for the verdict, the review run is the permission: the name of an MCP
/// client is not the name of the agent of the run.
fn check_subtask_actor(conn: &Connection, actor: &Actor, parent: i64) -> Result<(), Error> {
    let Actor::Agent(me) = actor else { return Ok(()) };
    let task = load_task(conn, parent)?;
    let Some(owner) = task.owner.as_ref().filter(|o| *o != me) else { return Ok(()) };
    let reviews: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM runs WHERE task_id = ?1 AND rule = 'review' AND verdict IS NULL \
         AND state IN ('starting', 'running'))",
        [parent],
        |r| r.get(0),
    )?;
    if reviews && task.status == Status::Review {
        return Ok(());
    }
    Err(Error::Forbidden(format!(
        "{} belongs to {owner}; only its owner or its reviewer can add a subtask",
        task.reference
    )))
}

/// The text of a parent for the task history: the reference or `none`.
fn parent_text(parent: Option<&str>) -> String {
    parent.unwrap_or("none").to_string()
}

impl Service {
    /// Starts a write transaction. `IMMEDIATE` takes the write lock first, so
    /// the checks inside the transaction see the same data as the writes.
    fn write(&mut self) -> Result<Write<'_>, Error> {
        Write::new(self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?)
    }

    /// Opens the default database (`~/.kartaro/kartaro.db`).
    pub fn open_default() -> Result<Service, Error> {
        Service::open(&db::default_db_path())
    }

    pub fn open(path: &Path) -> Result<Service, Error> {
        let files = db::files_dir(path);
        let conn = db::open(path)?;
        conn.execute_batch(service_scope::SCOPE_TABLE)?;
        Ok(Service { conn, files, own_files: false })
    }

    /// A service with a database in memory. The `files/` directory is temporary and goes away
    /// with the service.
    pub fn open_in_memory() -> Result<Service, Error> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let files = std::env::temp_dir().join(format!(
            "kartaro-memory-files-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let conn = db::open_in_memory()?;
        conn.execute_batch(service_scope::SCOPE_TABLE)?;
        Ok(Service { conn, files, own_files: true })
    }

    // Agents create tasks only in `backlog` or `todo`.
    pub fn create_task(&mut self, actor: &Actor, project_key: &str, new: NewTask) -> Result<Task, Error> {
        actor.check()?;
        check_new_task(&new)?;
        let tx = self.write()?;
        let task = create_task_tx(&tx, actor, project_key, new)?;
        tx.commit()?;
        Ok(task)
    }
}

impl Service {
    /// Claims the next task for an agent and moves it to `doing`.
    ///
    /// Order: priority (none = P2), then board position. Human-only and waiting
    /// tasks are skipped. A `query` limits the selection with the search syntax.
    /// The claim is atomic: two agents never get the same task.
    // The claim is atomic in one transaction and does not expire.
    // The query filter runs before the claim rules.
    pub fn next_task(&mut self, agent: &str, project_id: i64, query: &str) -> Result<Option<Task>, Error> {
        let actor = Actor::agent(agent)?;
        let agent = actor.name();
        let mut filter = self.task_filter(Some(project_id), query)?;
        filter.sql = format!(
            "{} AND p.archived = 0 AND t.status = 'todo' AND t.owner IS NULL AND t.human_only = 0 AND NOT {WAITING_SQL} \
             AND t.returned_by <> ? \
             AND NOT EXISTS (SELECT 1 FROM runs r WHERE r.task_id = t.id AND (r.state IN {ACTIVE_RUNS} OR r.stopping = 1))",
            filter.sql
        );
        filter.params.push(agent.to_string().into());
        let sql = format!(
            "SELECT t.id FROM tasks t JOIN projects p ON p.id = t.project_id WHERE {} \
             ORDER BY COALESCE(t.priority, 2), t.position LIMIT 1",
            filter.sql
        );
        let tx = self.write()?;
        // The reads are in the claim transaction, so a pause or a new limit stops the claims
        // that start after them.
        let (key, paused, wip_limit, archived): (String, bool, i64, bool) = tx
            .query_row(
                "SELECT key, paused, wip_limit, archived FROM projects WHERE id = ?1",
                params![project_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?
            .ok_or_else(|| Error::NotFound(format!("no project with id {project_id}")))?;
        if archived {
            return Err(Error::Invalid(format!("project '{key}' is archived")));
        }
        if paused {
            return Err(Error::Paused(key));
        }
        if wip_limit > 0 {
            let doing: i64 = tx.query_row(
                "SELECT count(*) FROM tasks WHERE project_id = ?1 AND status = 'doing'",
                params![project_id],
                |r| r.get(0),
            )?;
            if doing >= wip_limit {
                return Err(Error::WipLimit { key, doing, limit: wip_limit });
            }
        }
        let id: Option<i64> = tx.query_row(&sql, params_from_iter(filter.params.iter()), |r| r.get(0)).optional()?;
        let Some(id) = id else {
            return Ok(None);
        };
        let pos = next_position(&tx, project_id, Status::Doing)?;
        let ts = now();
        let changed = tx.execute(
            "UPDATE tasks SET status = 'doing', owner = ?1, position = ?2, status_at = ?3, updated_at = ?3,
                              lease_at = ?3
             WHERE id = ?4 AND owner IS NULL AND status = 'todo'",
            params![agent, pos, ts, id],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        record(&tx, "task.moved", project_id, Some(id))?;
        // The claim is a change of status and owner (rule 10).
        record_change(&tx, id, "status", Status::Todo.as_str(), Status::Doing.as_str(), &actor, ts)?;
        record_change(&tx, id, "owner", &owner_text(None), &owner_text(Some(agent)), &actor, ts)?;
        let task = load_task(&tx, id)?;
        tx.commit()?;
        Ok(Some(task))
    }

    /// Renews the lease of the task. Only the owner agent can send a heartbeat.
    pub fn heartbeat(&mut self, actor: &Actor, reference: &str) -> Result<Task, Error> {
        actor.check()?;
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        if matches!(actor, Actor::Human) || task.owner.as_deref() != Some(actor.name()) {
            return Err(Error::Forbidden(format!("only the owner can send a heartbeat for {}", task.reference)));
        }
        let ts = now();
        tx.execute("UPDATE tasks SET lease_at = ?1 WHERE id = ?2", params![ts, task.id])?;
        record(&tx, "task.heartbeat", task.project_id, Some(task.id))?;
        let task = load_task(&tx, task.id)?;
        tx.commit()?;
        Ok(task)
    }

    // Only humans delete a task. The delete also stops the agent of the card.
    pub fn delete_task(&mut self, actor: &Actor, reference: &str) -> Result<(), Error> {
        actor.check()?;
        if matches!(actor, Actor::Agent(_)) {
            return Err(Error::Forbidden("agents cannot delete tasks; use status archived or review".into()));
        }
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        // The cascade removes the rows and the subtasks. The files go after the commit.
        let files = task_files(&tx, "SELECT id FROM tasks WHERE id = ?1 OR parent_id = ?1", task.id)?;
        let children: Vec<i64> = column(&tx, "SELECT id FROM tasks WHERE parent_id = ?1", task.id)?;
        tx.execute("DELETE FROM tasks WHERE id = ?1", [task.id])?;
        for child in children {
            record(&tx, "task.deleted", task.project_id, Some(child))?;
        }
        record(&tx, "task.deleted", task.project_id, Some(task.id))?;
        service_plan_change::cancel_for_deleted(&tx)?;
        tx.commit()?;
        remove_files(&self.files, files);
        Ok(())
    }

    /// Deletes all archived tasks of a project and their subtasks. Returns the count of
    /// archived tasks. Only the human can delete.
    pub fn delete_archived(&mut self, actor: &Actor, project_id: i64) -> Result<usize, Error> {
        actor.check()?;
        if matches!(actor, Actor::Agent(_)) {
            return Err(Error::Forbidden("agents cannot delete tasks; use status archived or review".into()));
        }
        const GONE: &str = "SELECT id FROM tasks WHERE project_id = ?1 AND (status = 'archived' \
             OR parent_id IN (SELECT id FROM tasks WHERE project_id = ?1 AND status = 'archived'))";
        let tx = self.write()?;
        let files = task_files(&tx, GONE, project_id)?;
        let gone: Vec<i64> = column(&tx, GONE, project_id)?;
        let count = tx.execute("DELETE FROM tasks WHERE project_id = ?1 AND status = 'archived'", [project_id])?;
        for id in gone {
            record(&tx, "task.deleted", project_id, Some(id))?;
        }
        service_plan_change::cancel_for_deleted(&tx)?;
        tx.commit()?;
        remove_files(&self.files, files);
        Ok(count)
    }
}
