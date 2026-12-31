//! Changes to an approved plan.
//! Doc: docs/business-rules.md

use super::service_draft_review::{self, PlanDep, PlanOp};
use super::service_plan::{add_card_without_change, json, load_plan, need_human, new_tasks};
use super::*;
use crate::plan::{Plan, PlanItem, PlanState};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanChangeDependency {
    Card(String),
    /// Position among the create operations, from 1.
    New(usize),
}

/// The full set of fields that a proposal can set on a card.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanChangeCard {
    pub title: String,
    pub description: String,
    pub steps: Vec<String>,
    pub tags: Vec<String>,
    pub priority: Option<u8>,
    pub waits_on: Vec<PlanChangeDependency>,
    pub member: Option<i64>,
    pub reviewers: Option<crate::CardReviewers>,
}

impl From<&Task> for PlanChangeCard {
    fn from(card: &Task) -> Self {
        Self {
            title: card.title.clone(),
            description: card.description.clone(),
            steps: card.steps.iter().map(|s| s.text.clone()).collect(),
            tags: card.tags.clone(),
            priority: card.priority,
            waits_on: card.waits_on.iter().cloned().map(PlanChangeDependency::Card).collect(),
            member: card.agent.as_ref().and_then(|a| a.member),
            reviewers: card.reviewers.clone(),
        }
    }
}

impl PlanChangeCard {
    fn item(&self, waits_on: Vec<usize>) -> PlanItem {
        PlanItem {
            title: self.title.clone(),
            description: self.description.clone(),
            steps: self.steps.clone(),
            tags: self.tags.clone(),
            priority: self.priority,
            waits_on,
            member: self.member,
            reviewers: self.reviewers.clone(),
            was: None,
            id: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum PlanChangeOp {
    Change { reference: String, card: PlanChangeCard },
    Remove { reference: String },
    Create { card: PlanChangeCard },
}

impl PlanChangeOp {
    fn target(&self) -> Option<&str> {
        match self {
            Self::Change { reference, .. } | Self::Remove { reference } => Some(reference),
            Self::Create { .. } => None,
        }
    }

    /// The new fields of the card. A removed card has none.
    pub(super) fn card(&self) -> Option<&PlanChangeCard> {
        match self {
            Self::Change { card, .. } | Self::Create { card } => Some(card),
            Self::Remove { .. } => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanChangeState {
    Pending,
    Approved,
    Refused,
    Cancelled,
}

impl PlanChangeState {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Approved => "approved",
            Self::Refused => "refused",
            Self::Cancelled => "cancelled",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PlanChange {
    pub plan: i64,
    pub revision: i64,
    pub author: String,
    pub source: Option<String>,
    pub reason: String,
    pub operations: Vec<PlanChangeOp>,
    /// Fields of each changed or removed card at submission, keyed by card reference.
    pub before: std::collections::BTreeMap<String, PlanChangeCard>,
    pub state: PlanChangeState,
    pub comment: String,
}

pub(super) fn load_change(conn: &Connection, plan: i64) -> Result<Option<PlanChange>, Error> {
    let mut stmt = conn.prepare_cached(
        "SELECT revision, author, source, reason, operations, before, state, comment FROM plan_changes WHERE plan_id = ?1",
    )?;
    let mut rows = stmt.query([plan])?;
    let Some(row) = rows.next()? else { return Ok(None) };
    let state: String = row.get(6)?;
    let state = match state.as_str() {
        "pending" => PlanChangeState::Pending,
        "approved" => PlanChangeState::Approved,
        "refused" => PlanChangeState::Refused,
        "cancelled" => PlanChangeState::Cancelled,
        state => return Err(Error::Invalid(format!("invalid plan change state: {state}"))),
    };
    let invalid = |e: serde_json::Error| Error::Invalid(e.to_string());
    Ok(Some(PlanChange {
        plan,
        revision: row.get(0)?,
        author: row.get(1)?,
        source: row.get(2)?,
        reason: row.get(3)?,
        operations: serde_json::from_str(&row.get::<_, String>(4)?).map_err(invalid)?,
        before: serde_json::from_str(&row.get::<_, String>(5)?).map_err(invalid)?,
        state,
        comment: row.get(7)?,
    }))
}

pub(super) fn pending(conn: &Connection, plan: i64) -> Result<bool, Error> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM plan_changes WHERE plan_id = ?1 AND state = 'pending')",
        [plan],
        |r| r.get(0),
    )?)
}

pub(super) fn approved_plan(conn: &Connection, id: i64) -> Result<Plan, Error> {
    let plan = load_plan(conn, id)?;
    if plan.archived {
        return Err(Error::Invalid(format!("plan {id} is archived")));
    }
    if plan.state != PlanState::Approved {
        return Err(Error::Invalid(format!("plan {id} is not approved")));
    }
    Ok(plan)
}

fn source_card(conn: &Connection, actor: &Actor, plan: &Plan, source: Option<&str>) -> Result<Option<Task>, Error> {
    actor.check()?;
    if !matches!(actor, Actor::Agent(_)) {
        return Err(Error::Forbidden("only an agent of the plan can send a proposal".into()));
    }
    let Some(reference) = source else {
        return if plan.choice.agent == actor.name() {
            Ok(None)
        } else {
            Err(Error::Forbidden("only the planner can send a proposal without the id of a card".into()))
        };
    };
    let task = find_task(conn, reference)?;
    if task.plan != Some(plan.id)
        || task.plan_review
        || task.owner.as_deref() != Some(actor.name())
        || task.status != Status::Doing
    {
        return Err(Error::Forbidden(format!("{} is not a card of plan {} that you work on", task.reference, plan.id)));
    }
    let refusal: Option<String> = conn
        .query_row(
            "SELECT comment FROM plan_change_refusals WHERE plan_id = ?1 AND task_id = ?2",
            params![plan.id, task.id],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(comment) = refusal {
        return Err(Error::Forbidden(format!("the human refused a proposal from {}: {comment}", task.reference)));
    }
    Ok(Some(task))
}

fn card_can_change(conn: &Connection, task: &Task) -> Result<bool, Error> {
    if task.owner.is_some() || !matches!(task.status, Status::Backlog | Status::Todo) {
        return Ok(false);
    }
    let started: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM runs WHERE task_id = ?1 AND started_at IS NOT NULL)
         OR EXISTS (SELECT 1 FROM agent_sessions WHERE task_id = ?1)
         OR EXISTS (SELECT 1 FROM task_changes WHERE task_id = ?1 AND (
              (field = 'status' AND (old_value = 'review' OR new_value = 'review'))
              OR (field = 'owner' AND new_value <> 'none')))",
        [task.id],
        |r| r.get(0),
    )?;
    Ok(!started)
}

#[derive(Clone, Debug)]
pub struct PlanChangeTarget {
    pub position: usize,
    pub reference: String,
    pub status: Status,
    pub can_change: bool,
}

fn affected_cards(conn: &Connection, plan: i64, ops: &[PlanChangeOp]) -> Result<Vec<Option<Task>>, Error> {
    let mut ids = HashSet::new();
    ops.iter()
        .map(|op| {
            let Some(reference) = op.target() else { return Ok(None) };
            let task = find_task(conn, reference)?;
            if task.plan != Some(plan) || task.plan_review {
                return Err(Error::Invalid(format!("{} is not a card of plan {plan}", task.reference)));
            }
            if !ids.insert(task.id) {
                return Err(Error::Invalid(format!("more than one operation on {}", task.reference)));
            }
            if !card_can_change(conn, &task)? {
                return Err(Error::Invalid(format!(
                    "{} is {}. An agent or a person started it, so this change cannot apply.",
                    task.reference,
                    task.status.label()
                )));
            }
            Ok(Some(task))
        })
        .collect()
}

/// The full cards of a proposal: each change starts from the card as it is now.
fn change_ops(conn: &Connection, plan: &Plan, ops: &[PlanOp]) -> Result<Vec<PlanChangeOp>, Error> {
    service_draft_review::check_ops(ops)?;
    let reference = |card: i64| -> Result<String, Error> {
        let position = plan.items.iter().position(|item| item.id == card).map(|at| at + 1);
        let id: Option<i64> = conn
            .query_row(
                "SELECT id FROM tasks WHERE plan_id = ?1 AND plan_item = ?2",
                params![plan.id, position.map(|p| p as i64)],
                |r| r.get(0),
            )
            .optional()?;
        let id = id.ok_or_else(|| Error::Invalid(format!("plan {} has no card {card}", plan.id)))?;
        Ok(load_task(conn, id)?.reference)
    };
    let new_keys: Vec<Option<&str>> = ops.iter().filter(|o| o.card.is_none()).map(|o| o.key.as_deref()).collect();
    ops.iter()
        .map(|op| {
            let target = op.card.map(reference).transpose()?;
            if op.remove {
                let reference = target.ok_or_else(|| Error::Invalid("`remove` needs a card".into()))?;
                return Ok(PlanChangeOp::Remove { reference });
            }
            let mut card = match &target {
                Some(reference) => PlanChangeCard::from(&find_task(conn, reference)?),
                None => PlanChangeCard::default(),
            };
            if let Some(v) = &op.title {
                card.title.clone_from(v);
            }
            if let Some(v) = &op.description {
                card.description.clone_from(v);
            }
            if let Some(v) = &op.tags {
                card.tags.clone_from(v);
            }
            if let Some(v) = &op.steps {
                card.steps.clone_from(v);
            }
            card.priority = op.priority.unwrap_or(card.priority);
            card.member = op.member.unwrap_or(card.member);
            card.reviewers = op.reviewers.clone().or(card.reviewers.take());
            if let Some(deps) = &op.waits_on {
                card.waits_on = deps
                    .iter()
                    .map(|dep| match dep {
                        PlanDep::Card(n) => reference(*n).map(PlanChangeDependency::Card),
                        PlanDep::New(key) => new_keys
                            .iter()
                            .position(|k| *k == Some(key.as_str()))
                            .map(|at| PlanChangeDependency::New(at + 1))
                            .ok_or_else(|| Error::Invalid(format!("no new card {key}"))),
                    })
                    .collect::<Result<_, _>>()?;
            }
            Ok(match target {
                Some(reference) => PlanChangeOp::Change { reference, card },
                None => PlanChangeOp::Create { card },
            })
        })
        .collect()
}

fn reindex(tx: &Transaction, plan: i64, removed: &[usize], written: &HashSet<i64>) -> Result<(), Error> {
    let Plan { items: old_items, last_card, .. } = load_plan(tx, plan)?;
    let mut positions = HashMap::new();
    let mut items = Vec::new();
    for (i, item) in old_items.into_iter().enumerate() {
        let old = i + 1;
        if !removed.contains(&old) {
            items.push(item);
            positions.insert(old, items.len());
        }
    }
    for item in &mut items {
        item.waits_on = item.waits_on.iter().filter_map(|old| positions.get(old).copied()).collect();
    }
    let mut stmt = tx.prepare(
        "SELECT t.id, t.plan_item, p.key || '#' || t.number FROM tasks t JOIN projects p ON p.id = t.project_id
         WHERE t.plan_id = ?1 AND t.plan_item IS NOT NULL",
    )?;
    let rows =
        stmt.query_map([plan], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)? as usize, r.get::<_, String>(2)?)))?;
    let cards = rows.collect::<Result<Vec<_>, _>>()?;
    let refs: HashMap<&str, usize> =
        cards.iter().filter_map(|(_, old, r)| Some((r.as_str(), *positions.get(old)?))).collect();
    for (id, old, reference) in &cards {
        let n = *refs.get(reference.as_str()).ok_or_else(|| Error::Invalid(format!("{reference} has no plan item")))?;
        if n != *old {
            tx.execute("UPDATE tasks SET plan_item = ?1 WHERE id = ?2", params![n as i64, id])?;
        }
        if written.contains(id) {
            let task = load_task(tx, *id)?;
            let waits = task.waits_on.iter().filter_map(|r| refs.get(r.as_str()).copied()).collect();
            items[n - 1] = PlanItem { id: items[n - 1].id, ..PlanChangeCard::from(&task).item(waits) };
        }
    }
    // `load_plan` gave a number to each card. Save the highest one too: it can be the number of a removed card.
    tx.execute(
        "UPDATE plans SET items = ?1, updated_at = ?2, last_card = ?4 WHERE id = ?3",
        params![json(&items)?, now(), plan, last_card],
    )?;
    Ok(())
}

fn apply(tx: &Transaction, plan: &Plan, ops: &[PlanChangeOp], affected: &[Option<Task>]) -> Result<(), Error> {
    let actor = &Actor::Human;
    let mut removed = Vec::new();
    let mut created = Vec::new();
    let mut writes = Vec::new();
    // Remove the old edges first. An intermediate graph must not reject a valid final graph.
    for (op, task) in ops.iter().zip(affected) {
        let card = match (op, task) {
            (PlanChangeOp::Change { card, .. }, Some(task)) => {
                tx.execute("DELETE FROM task_deps WHERE task_id = ?1", [task.id])?;
                writes.push((task.clone(), card));
                card
            }
            (PlanChangeOp::Remove { .. }, Some(task)) => {
                removed.push(task);
                continue;
            }
            (PlanChangeOp::Create { card }, None) => card,
            _ => return Err(Error::Invalid("an operation does not have the correct target".into())),
        };
        for dep in &card.waits_on {
            if let PlanChangeDependency::Card(reference) = dep {
                find_task_id(tx, reference)?;
            }
        }
    }
    let mut removed_slots = Vec::new();
    for task in &removed {
        let slot: i64 = tx.query_row("SELECT plan_item FROM tasks WHERE id = ?1", [task.id], |r| r.get(0))?;
        removed_slots.push(slot as usize);
        tx.execute("UPDATE tasks SET plan_id = NULL, plan_item = NULL WHERE id = ?1", [task.id])?;
        update_task_tx(
            tx,
            actor,
            &task.reference,
            TaskUpdate { status: Some(Status::Archived), ..Default::default() },
        )?;
    }
    for op in ops {
        if let PlanChangeOp::Create { card } = op {
            let task = add_card_without_change(tx, actor, plan.id, &card.title, &card.description)?;
            created.push(task.reference.clone());
            writes.push((task, card));
        }
    }
    let written = writes.iter().map(|(task, _)| task.id).collect();
    for (task, card) in writes {
        let new = new_tasks(&[card.item(Vec::new())], task.status)?.remove(0);
        let waits_on = card
            .waits_on
            .iter()
            .map(|dep| match dep {
                PlanChangeDependency::Card(reference) => Ok(reference.clone()),
                PlanChangeDependency::New(n) => {
                    n.checked_sub(1).and_then(|i| created.get(i)).cloned().ok_or_else(|| {
                        Error::Invalid(format!("{} waits on new card {n}, which does not exist", task.reference))
                    })
                }
            })
            .collect::<Result<Vec<_>, _>>()?;
        let was_member = task.agent.as_ref().and_then(|a| a.member);
        update_task_tx(
            tx,
            actor,
            &task.reference,
            TaskUpdate {
                title: Some(new.title),
                description: Some(new.description),
                tags: Some(new.tags),
                steps: (!new.steps.iter().map(|s| &s.text).eq(task.steps.iter().map(|s| &s.text))).then_some(new.steps),
                priority: Some(new.priority),
                waits_on: Some(waits_on),
                agent: (card.member.is_some() || was_member.is_some())
                    .then(|| card.member.map(|member| AgentChoice { member: Some(member), ..Default::default() })),
                reviewers: Some(card.reviewers.clone()),
                ..Default::default()
            },
        )?;
    }
    for task in removed {
        let dependent: Option<String> = tx
            .query_row(
                "SELECT p.key || '#' || t.number FROM task_deps d JOIN tasks t ON t.id = d.task_id
             JOIN projects p ON p.id = t.project_id WHERE d.waits_on_id = ?1
             AND t.status NOT IN ('done', 'archived') ORDER BY t.id LIMIT 1",
                [task.id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(reference) = dependent {
            return Err(Error::Invalid(format!("{reference} still waits on removed card {}", task.reference)));
        }
    }
    reindex(tx, plan.id, &removed_slots, &written)?;
    Ok(())
}

fn resolve(tx: &Transaction, plan: i64, state: PlanChangeState, comment: &str) -> Result<(), Error> {
    tx.execute("DELETE FROM plan_change_cards WHERE plan_id = ?1", [plan])?;
    tx.execute(
        "UPDATE plan_changes SET state = ?1, comment = ?2 WHERE plan_id = ?3",
        params![state.as_str(), comment, plan],
    )?;
    Ok(())
}

pub(super) fn cancel(tx: &Transaction, plan: i64) -> Result<(), Error> {
    service_plan_change_request::cancel(tx, plan)?;
    if pending(tx, plan)? {
        resolve(tx, plan, PlanChangeState::Cancelled, "the plan is archived")?;
    }
    Ok(())
}

/// Cancels each proposal that names a card that does not exist. Call it after the delete of cards: such a
/// proposal can never get an approval.
pub(super) fn cancel_for_deleted(tx: &Transaction) -> Result<(), Error> {
    let gone = tx
        .prepare_cached(
            "SELECT plan_id, min(reference) FROM plan_change_cards
             WHERE task_id NOT IN (SELECT id FROM tasks) GROUP BY plan_id",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<Vec<(i64, String)>, _>>()?;
    for (id, reference) in gone {
        let plan = load_plan(tx, id)?;
        resolve(tx, id, PlanChangeState::Cancelled, &format!("{reference} was deleted"))?;
        record(tx, "plan.changed", find_project(tx, &plan.project)?.id, None)?;
        service_plan_review::maybe_start_review(tx, &plan)?;
    }
    Ok(())
}

/// Applies or refuses the pending proposal of a plan, in the transaction `tx`. Does not commit.
pub(super) fn answer_change_tx(
    tx: &Transaction,
    id: i64,
    revision: i64,
    comment: &str,
    approve: bool,
) -> Result<(), Error> {
    check_comment(comment)?;
    let plan = approved_plan(tx, id)?;
    let change = load_change(tx, id)?
        .filter(|p| p.state == PlanChangeState::Pending && p.revision == revision)
        .ok_or_else(|| Error::Invalid(format!("plan {id} has no pending proposal at revision {revision}")))?;
    let comment = comment.trim();
    if approve {
        let stale: Option<String> = tx
            .query_row(
                "SELECT reference FROM plan_change_cards WHERE plan_id = ?1 AND stale = 1 ORDER BY task_id LIMIT 1",
                [id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(reference) = stale {
            return Err(Error::Invalid(format!("{reference} changed since the proposal was sent")));
        }
        let affected = affected_cards(tx, id, &change.operations)?;
        resolve(tx, id, PlanChangeState::Approved, comment)?;
        apply(tx, &plan, &change.operations, &affected)?;
        tx.execute("DELETE FROM plan_merges WHERE plan_id = ?1", [id])?;
        service_plan_review::plan_changed(tx, id)?;
    } else {
        tx.execute(
            "INSERT INTO plan_change_refusals (plan_id, task_id, comment)
                 SELECT c.plan_id, t.id, ?2 FROM plan_changes c JOIN tasks t ON t.id = c.source_id
                 JOIN projects p ON p.id = t.project_id WHERE c.plan_id = ?1 AND t.plan_id = c.plan_id
                 AND c.source = p.key || '#' || t.number
                 ON CONFLICT(plan_id, task_id) DO UPDATE SET comment = excluded.comment",
            params![id, comment],
        )?;
        resolve(tx, id, PlanChangeState::Refused, comment)?;
        service_plan_review::maybe_start_review(tx, &plan)?;
    }
    record(tx, "plan.changed", find_project(tx, &plan.project)?.id, None)?;
    Ok(())
}

impl Service {
    /// Reads the cards of an approved plan and whether a proposal can change them.
    pub fn plan_change_targets(&self, id: i64) -> Result<Vec<PlanChangeTarget>, Error> {
        let plan = load_plan(&self.conn, id)?;
        if plan.state != PlanState::Approved {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, plan_item FROM tasks WHERE plan_id = ?1 AND plan_item IS NOT NULL ORDER BY plan_item",
        )?;
        let rows = stmt.query_map([id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, u32>(1)?)))?;
        rows.map(|row| {
            let (id, position) = row?;
            let task = load_task(&self.conn, id)?;
            Ok(PlanChangeTarget {
                position: position as usize,
                can_change: !plan.archived && card_can_change(&self.conn, &task)?,
                reference: task.reference,
                status: task.status,
            })
        })
        .collect()
    }

    /// Reads the last proposal and its difference, without writing to the board.
    pub fn plan_change(&self, plan: i64) -> Result<Option<PlanChange>, Error> {
        load_plan(&self.conn, plan)?;
        load_change(&self.conn, plan)
    }

    /// Sends a proposal or replaces the pending proposal from the same author and source card.
    pub fn propose_plan_change(
        &mut self,
        actor: &Actor,
        id: i64,
        source: Option<&str>,
        reason: &str,
        ops: &[PlanChangeOp],
    ) -> Result<PlanChange, Error> {
        self.save_plan_change(actor, id, source, reason, |_, _| Ok(ops.to_vec()))
    }

    /// `propose_plan_change` with the operations as an agent sends them: card numbers, and only the fields
    /// that change.
    pub fn propose_plan_ops(
        &mut self,
        actor: &Actor,
        id: i64,
        source: Option<&str>,
        reason: &str,
        ops: &[PlanOp],
    ) -> Result<PlanChange, Error> {
        self.save_plan_change(actor, id, source, reason, |tx, plan| change_ops(tx, plan, ops))
    }

    fn save_plan_change(
        &mut self,
        actor: &Actor,
        id: i64,
        source: Option<&str>,
        reason: &str,
        ops: impl FnOnce(&Connection, &Plan) -> Result<Vec<PlanChangeOp>, Error>,
    ) -> Result<PlanChange, Error> {
        check_comment(reason)?;
        let tx = self.write()?;
        let plan = approved_plan(&tx, id)?;
        let ops = &ops(&tx, &plan)?;
        if ops.is_empty() {
            return Err(Error::Invalid("a proposal needs an operation".into()));
        }
        let source = source_card(&tx, actor, &plan, source)?;
        let source_id = source.as_ref().map(|card| card.id);
        let old = load_change(&tx, id)?;
        if let Some(prior) = old.as_ref().filter(|p| p.state == PlanChangeState::Pending) {
            let prior_id: Option<i64> =
                tx.query_row("SELECT source_id FROM plan_changes WHERE plan_id = ?1", [id], |r| r.get(0))?;
            if prior.author != actor.name() || prior_id != source_id {
                return Err(Error::Forbidden(format!(
                    "plan {id} already has a pending proposal from another author; continue your card; do not wait"
                )));
            }
        }
        let revision = old.map_or(1, |p| p.revision + 1);
        let affected = affected_cards(&tx, id, ops)?;
        let before = affected.iter().flatten().map(|c| (c.reference.clone(), PlanChangeCard::from(c))).collect();
        // Use the same checks on the same final graph at submission and approval.
        tx.execute_batch("SAVEPOINT validate_plan_change")?;
        apply(&tx, &plan, ops, &affected)?;
        tx.execute_batch("ROLLBACK TO validate_plan_change; RELEASE validate_plan_change")?;
        let change = PlanChange {
            plan: id,
            revision,
            author: actor.name().into(),
            source: source.map(|c| c.reference),
            reason: reason.trim().into(),
            operations: ops.to_vec(),
            before,
            state: PlanChangeState::Pending,
            comment: String::new(),
        };
        tx.execute(
            "INSERT INTO plan_changes (plan_id, revision, author, source_id, source, reason, operations, before, state)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'pending') ON CONFLICT(plan_id) DO UPDATE SET
             revision = excluded.revision, author = excluded.author, source_id = excluded.source_id, source = excluded.source,
             reason = excluded.reason, operations = excluded.operations, before = excluded.before, state = 'pending', comment = ''",
            params![id, revision, change.author, source_id, change.source, change.reason, json(&change.operations)?, json(&change.before)?],
        )?;
        tx.execute("DELETE FROM plan_change_cards WHERE plan_id = ?1", [id])?;
        for task in affected.into_iter().flatten() {
            tx.execute(
                "INSERT INTO plan_change_cards (plan_id, task_id, reference) VALUES (?1, ?2, ?3)",
                params![id, task.id, task.reference],
            )?;
        }
        if source_id.is_none() {
            tx.execute("UPDATE plan_change_requests SET submitted = 1 WHERE plan_id = ?1 AND state = 'running'", [id])?;
            if service_coordinator::own_change_needs_review(&tx, &plan)? {
                service_draft_review::review_change(&tx, &plan, revision)?;
            }
        }
        record(&tx, "plan.changed", find_project(&tx, &plan.project)?.id, None)?;
        tx.commit()?;
        Ok(change)
    }

    /// Approves the exact revision that the human read.
    pub fn approve_plan_change(&mut self, actor: &Actor, id: i64, revision: i64, comment: &str) -> Result<(), Error> {
        self.answer_plan_change(actor, id, revision, comment, true)
    }

    /// Refuses the revision and holds new proposals from its source card until a new request.
    pub fn refuse_plan_change(&mut self, actor: &Actor, id: i64, revision: i64, comment: &str) -> Result<(), Error> {
        self.answer_plan_change(actor, id, revision, comment, false)
    }

    fn answer_plan_change(
        &mut self,
        actor: &Actor,
        id: i64,
        revision: i64,
        comment: &str,
        approve: bool,
    ) -> Result<(), Error> {
        need_human(actor)?;
        let tx = self.write()?;
        // The human is faster than the reviewer.
        service_draft_review::cancel(&tx, id)?;
        answer_change_tx(&tx, id, revision, comment, approve)?;
        tx.commit()?;
        Ok(())
    }
}
