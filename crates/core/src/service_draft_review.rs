//! The review of the draft of a plan by an agent, and the questions of the planner.
//! Doc: docs/business-rules.md

use serde::{Deserialize, Serialize};

use super::service_acp;
use super::service_plan::{check_proposal, load_plan, need_human, save_proposal};
use super::service_reviewers::check_card_reviewers;
use super::service_session::close_sessions;
use super::service_workflow::load_workflow;
use super::*;
use crate::AcpRequestKind;
use crate::plan::{Plan, PlanItem, PlanState};
use crate::session::{AgentSession, SessionOwner};
use crate::workflow::{CardReviewers, DRAFT_ROUNDS_RANGE, Reviewer, Verdict};
use std::collections::{HashMap, HashSet};

/// The review of the draft that a plan asks for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftReviewSettings {
    /// One reviewer of the project or one member.
    pub reviewer: CardReviewers,
    pub rounds: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DraftReviewState {
    /// Waits for the start of the reviewer.
    Queued,
    Starting,
    Reviewing,
    /// Waits for the start of the planner.
    Revise,
    Revising,
    Done,
    Failed,
    Cancelled,
}

impl DraftReviewState {
    fn parse(text: &str) -> Self {
        match text {
            "queued" => Self::Queued,
            "starting" => Self::Starting,
            "reviewing" => Self::Reviewing,
            "revise" => Self::Revise,
            "revising" => Self::Revising,
            "done" => Self::Done,
            "cancelled" => Self::Cancelled,
            _ => Self::Failed,
        }
    }

    pub fn active(self) -> bool {
        matches!(self, Self::Queued | Self::Starting | Self::Reviewing | Self::Revise | Self::Revising)
    }
}

const ACTIVE: &str = "state IN ('queued', 'starting', 'reviewing', 'revise', 'revising')";

/// A text about one card of the draft: a comment of the reviewer, or a reply of the planner.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardPoint {
    pub card: i64,
    pub comment: String,
}

/// One round of the review of a draft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftReview {
    pub id: i64,
    pub plan: i64,
    pub revision: i64,
    pub round: i64,
    pub reviewer: CardReviewers,
    pub state: DraftReviewState,
    pub verdict: Option<Verdict>,
    pub comment: String,
    pub points: Vec<CardPoint>,
    pub replies: Vec<CardPoint>,
    pub error: String,
    /// The last conversation of the round: of the reviewer, then of the planner.
    pub session: Option<i64>,
    /// The start of the agent that works now.
    pub started_at: i64,
    /// A round that waits, for example for a usage limit, starts after this time.
    pub resume_at: i64,
    /// The review is of this revision of a proposal for an approved plan. `None`: of the draft.
    pub change: Option<i64>,
}

/// A task that another task of the same call waits for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanDep {
    /// The number of a card of the plan.
    Card(i64),
    /// The key of a new card of the call.
    New(String),
}

impl std::fmt::Display for PlanDep {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Card(card) => write!(f, "{card}"),
            Self::New(key) => f.write_str(key),
        }
    }
}

/// One card that an agent sends: a change of a plan, or a task of a whole draft. `None` keeps the value.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlanOp {
    /// The number of the card. `None`: a new card.
    pub card: Option<i64>,
    /// The name of a new card for `waits_on`.
    pub key: Option<String>,
    pub remove: bool,
    pub title: Option<String>,
    pub description: Option<String>,
    pub tags: Option<Vec<String>>,
    /// `Some(None)` removes the priority.
    pub priority: Option<Option<u8>>,
    pub steps: Option<Vec<String>>,
    pub waits_on: Option<Vec<PlanDep>>,
    /// `Some(None)` removes the member.
    pub member: Option<Option<i64>>,
    pub reviewers: Option<CardReviewers>,
}

/// Checks the keys and the removals of one call.
pub(super) fn check_ops(ops: &[PlanOp]) -> Result<(), Error> {
    let mut keys = HashSet::new();
    let mut cards = HashSet::new();
    for op in ops {
        if op.remove && op.card.is_none() {
            return Err(Error::Invalid("`remove` needs a card".into()));
        }
        if op.remove && *op != (PlanOp { card: op.card, remove: true, ..Default::default() }) {
            return Err(Error::Invalid("`remove` takes only the card".into()));
        }
        if let Some(card) = op.card.filter(|card| !cards.insert(*card)) {
            return Err(Error::Invalid(format!("more than one operation on card {card}")));
        }
        if let Some(key) = &op.key {
            if op.card.is_some() {
                return Err(Error::Invalid(format!("key '{key}': only a new card has a key")));
            }
            if !key.starts_with("new:") {
                return Err(Error::Invalid(format!("key '{key}' must start with new:, for example new:1")));
            }
            if !keys.insert(key) {
                return Err(Error::Invalid(format!("two cards have the key {key}")));
            }
        }
    }
    Ok(())
}

/// A question of the planner to the human.
#[derive(Clone, Debug, PartialEq)]
pub struct PlanQuestion {
    pub id: i64,
    pub plan: i64,
    pub questions: Vec<Question>,
    pub answers: Option<Vec<Answer>>,
}

const COLUMNS: &str = "r.id, r.plan_id, r.revision, r.round, r.reviewer, r.state, r.verdict, \
    r.comment, r.points, r.replies, r.error, r.session_id, r.claimed_at, r.resume_at, r.change_revision";

fn json_of<T: serde::de::DeserializeOwned>(r: &rusqlite::Row, i: usize) -> rusqlite::Result<T> {
    serde_json::from_str(&r.get::<_, String>(i)?)
        .map_err(|e| rusqlite::Error::FromSqlConversionFailure(i, rusqlite::types::Type::Text, Box::new(e)))
}

fn row(r: &rusqlite::Row) -> rusqlite::Result<DraftReview> {
    Ok(DraftReview {
        id: r.get(0)?,
        plan: r.get(1)?,
        revision: r.get(2)?,
        round: r.get(3)?,
        reviewer: json_of(r, 4)?,
        state: DraftReviewState::parse(&r.get::<_, String>(5)?),
        verdict: r.get::<_, Option<String>>(6)?.and_then(|v| Verdict::parse(&v).ok()),
        comment: r.get(7)?,
        points: json_of(r, 8)?,
        replies: json_of(r, 9)?,
        error: r.get(10)?,
        session: r.get(11)?,
        started_at: r.get(12)?,
        resume_at: r.get(13)?,
        change: r.get(14)?,
    })
}

fn text<T: Serialize>(value: &T) -> Result<String, Error> {
    serde_json::to_string(value).map_err(|e| Error::Invalid(e.to_string()))
}

fn record_plan(tx: &Transaction, plan: i64) -> Result<(), Error> {
    let project = tx.query_row("SELECT project_id FROM plans WHERE id = ?1", [plan], |r| r.get(0))?;
    record(tx, "plan.changed", project, None)
}

fn settings(conn: &Connection, plan: i64) -> Result<Option<DraftReviewSettings>, Error> {
    let stored: String = conn.query_row("SELECT draft_review FROM plans WHERE id = ?1", [plan], |r| r.get(0))?;
    Ok(serde_json::from_str(&stored).ok())
}

/// The rounds of the loop. A plan with no automatic review uses the value of the project.
fn rounds(conn: &Connection, plan: &Plan) -> Result<i64, Error> {
    Ok(match settings(conn, plan.id)? {
        Some(s) => s.rounds,
        None => load_workflow(conn, find_project(conn, &plan.project)?.id)?.draft_review_rounds,
    })
}

fn check_settings(conn: &Connection, project: i64, s: &DraftReviewSettings) -> Result<(), Error> {
    if !DRAFT_ROUNDS_RANGE.contains(&s.rounds) {
        let (from, to) = (DRAFT_ROUNDS_RANGE.start(), DRAFT_ROUNDS_RANGE.end());
        return Err(Error::Invalid(format!("the review rounds of a plan are {from} to {to}")));
    }
    check_one_reviewer(conn, project, &s.reviewer)
}

pub(super) fn check_one_reviewer(conn: &Connection, project: i64, choice: &CardReviewers) -> Result<(), Error> {
    let count = choice.project.as_ref().map_or(2, Vec::len) + choice.members.len();
    if count != 1 {
        return Err(Error::Invalid("the review of a plan has one reviewer".into()));
    }
    check_card_reviewers(conn, project, choice)
}

fn store(tx: &Transaction, plan: i64, s: Option<&DraftReviewSettings>) -> Result<(), Error> {
    let stored = s.map(text).transpose()?.unwrap_or_default();
    tx.execute("UPDATE plans SET draft_review = ?2 WHERE id = ?1", params![plan, stored])?;
    Ok(())
}

/// A new plan follows the project.
pub(super) fn set_default(tx: &Transaction, plan: &Plan) -> Result<(), Error> {
    let project = find_project(tx, &plan.project)?.id;
    let wf = load_workflow(tx, project)?;
    if wf.draft_review {
        let s = DraftReviewSettings { reviewer: wf.draft_reviewer, rounds: wf.draft_review_rounds };
        store(tx, plan.id, Some(&s))?;
    }
    Ok(())
}

/// Saves the numbers that `Plan::number_cards` gave when the plan was read.
pub(super) fn store_numbers(tx: &Transaction, plan: &Plan) -> Result<(), Error> {
    let draft = |d: &Option<crate::Draft>| d.as_ref().map(text).transpose().map(Option::unwrap_or_default);
    tx.execute(
        "UPDATE plans SET items = ?2, edits = ?3, asked = ?4, last_card = ?5 WHERE id = ?1",
        params![plan.id, text(&plan.items)?, draft(&plan.edits)?, draft(&plan.asked)?, plan.last_card],
    )?;
    Ok(())
}

fn insert(tx: &Transaction, plan: i64, revision: i64, round: i64, reviewer: &CardReviewers) -> Result<i64, Error> {
    tx.execute(
        "INSERT INTO draft_reviews (plan_id, revision, round, reviewer) VALUES (?1, ?2, ?3, ?4)",
        params![plan, revision, round, text(reviewer)?],
    )?;
    let id = tx.last_insert_rowid();
    record_plan(tx, plan)?;
    Ok(id)
}

/// Starts the loop after the first draft or the answer to "Ask for changes", when the plan asks for it.
pub(super) fn open_loop(tx: &Transaction, plan: &Plan) -> Result<(), Error> {
    if let Some(s) = settings(tx, plan.id)? {
        insert(tx, plan.id, plan.revision + 1, 1, &s.reviewer)?;
    }
    Ok(())
}

fn active(conn: &Connection, plan: i64) -> Result<Option<DraftReview>, Error> {
    let sql = format!("SELECT {COLUMNS} FROM draft_reviews r WHERE r.plan_id = ?1 AND {ACTIVE} ORDER BY r.id DESC");
    Ok(conn.query_row(&sql, [plan], row).optional()?)
}

/// Sends the proposal `revision` of the coordinator to the reviewer of the drafts. After too many refused
/// proposals it waits for the human.
pub(super) fn review_change(tx: &Transaction, plan: &Plan, revision: i64) -> Result<(), Error> {
    cancel(tx, plan.id)?;
    let refused: i64 = tx.query_row(
        "SELECT COUNT(*) FROM draft_reviews WHERE plan_id = ?1 AND change_revision IS NOT NULL AND verdict = 'changes' \
         AND id > (SELECT COALESCE(MAX(id), 0) FROM draft_reviews WHERE plan_id = ?1 AND verdict = 'approve')",
        [plan.id],
        |r| r.get(0),
    )?;
    if refused >= rounds(tx, plan)? {
        return Ok(());
    }
    let reviewer = match settings(tx, plan.id)? {
        Some(s) => s.reviewer,
        None => load_workflow(tx, find_project(tx, &plan.project)?.id)?.draft_reviewer,
    };
    let id = insert(tx, plan.id, plan.revision, refused + 1, &reviewer)?;
    tx.execute("UPDATE draft_reviews SET change_revision = ?2 WHERE id = ?1", params![id, revision])?;
    Ok(())
}

/// The verdict of the last review of the draft `revision`.
pub(super) fn draft_verdict(conn: &Connection, plan: i64, revision: i64) -> Result<Option<Verdict>, Error> {
    let sql = "SELECT verdict FROM draft_reviews WHERE plan_id = ?1 AND revision = ?2 AND change_revision IS NULL \
               AND state = 'done' ORDER BY id DESC LIMIT 1";
    let verdict: Option<Option<String>> = conn.query_row(sql, [plan, revision], |r| r.get(0)).optional()?;
    Ok(verdict.flatten().and_then(|v| Verdict::parse(&v).ok()))
}

/// Refuses a write on the draft while a review runs.
pub(super) fn check_idle(conn: &Connection, plan: i64) -> Result<(), Error> {
    match active(conn, plan)? {
        Some(_) => Err(Error::Invalid(format!(
            "plan {plan} is in review; the planner uses revise_draft, the human stops the review first"
        ))),
        None => Ok(()),
    }
}

/// Stops the review of a plan: the reviewer conversation does not continue.
pub(super) fn cancel(tx: &Transaction, plan: i64) -> Result<(), Error> {
    let sql = format!("UPDATE draft_reviews SET state = 'cancelled' WHERE plan_id = ?1 AND {ACTIVE}");
    if tx.execute(&sql, [plan])? != 0 {
        close_sessions(tx, SessionOwner::DraftReview(plan))?;
        record_plan(tx, plan)?;
    }
    Ok(())
}

fn need_review(tx: &Transaction, plan: i64, state: DraftReviewState) -> Result<DraftReview, Error> {
    active(tx, plan)?.filter(|r| r.state == state).ok_or_else(|| {
        let what = if state == DraftReviewState::Reviewing { "a review" } else { "a revision" };
        Error::Invalid(format!("plan {plan} does not wait for {what}"))
    })
}

fn check_points(plan: &Plan, points: &[CardPoint]) -> Result<(), Error> {
    for p in points {
        check_comment(&p.comment)?;
        if plan.draft().items.iter().all(|d| d.item.id != p.card) {
            return Err(Error::Invalid(format!("plan {} has no card {}", plan.id, p.card)));
        }
    }
    Ok(())
}

impl Service {
    /// The choice of the review of the plan. `None`: no automatic review.
    pub fn draft_review_settings(&self, plan: i64) -> Result<Option<DraftReviewSettings>, Error> {
        load_plan(&self.conn, plan)?;
        settings(&self.conn, plan)
    }

    /// Sets the automatic review of a plan with no draft.
    pub fn set_draft_review(
        &mut self,
        actor: &Actor,
        plan: i64,
        choice: Option<&DraftReviewSettings>,
    ) -> Result<(), Error> {
        need_human(actor)?;
        let tx = self.write()?;
        let plan = load_plan(&tx, plan)?;
        if plan.revision != 0 {
            return Err(Error::Invalid(format!("plan {} has a draft", plan.id)));
        }
        if let Some(s) = choice {
            check_settings(&tx, find_project(&tx, &plan.project)?.id, s)?;
        }
        store(&tx, plan.id, choice)?;
        record_plan(&tx, plan.id)?;
        tx.commit()?;
        Ok(())
    }

    /// All the rounds of the review of a plan, oldest first.
    pub fn draft_reviews(&self, plan: i64) -> Result<Vec<DraftReview>, Error> {
        load_plan(&self.conn, plan)?;
        let sql = format!("SELECT {COLUMNS} FROM draft_reviews r WHERE r.plan_id = ?1 ORDER BY r.id");
        let mut stmt = self.conn.prepare_cached(&sql)?;
        Ok(stmt.query_map([plan], row)?.collect::<Result<_, _>>()?)
    }

    pub fn draft_review_rounds(&self, plan: i64) -> Result<i64, Error> {
        rounds(&self.conn, &load_plan(&self.conn, plan)?)
    }

    /// `true` when the plan has a review, automatic or on request. Its planner works with no terminal, thus
    /// the dispatcher can start it again.
    pub fn plan_reviewed(&self, plan: i64) -> Result<bool, Error> {
        let sql = "SELECT EXISTS (SELECT 1 FROM plans WHERE id = ?1 AND draft_review <> '')
                   OR EXISTS (SELECT 1 FROM draft_reviews WHERE plan_id = ?1)";
        Ok(self.conn.query_row(sql, [plan], |r| r.get(0))?)
    }

    pub fn draft_review_running(&self, plan: i64) -> Result<bool, Error> {
        Ok(active(&self.conn, plan)?.is_some())
    }

    /// The reviewer of a round, as the project has it now.
    pub fn draft_reviewer(&self, review: &DraftReview) -> Result<Reviewer, Error> {
        let project = self.plan(review.plan)?.project;
        let team = self.team(&project)?;
        let list = self.workflow(&project)?.chosen_reviewers(&review.reviewer, &team);
        list.into_iter().next().ok_or_else(|| Error::Invalid("the reviewer of the plan does not exist".into()))
    }

    /// The human starts the loop on this draft. `reviewer` replaces the reviewer of the plan.
    pub fn request_draft_review(
        &mut self,
        actor: &Actor,
        plan: i64,
        reviewer: Option<&CardReviewers>,
    ) -> Result<(), Error> {
        need_human(actor)?;
        let tx = self.write()?;
        let plan = load_plan(&tx, plan)?;
        if plan.state != PlanState::Ready {
            return Err(Error::Invalid(format!("plan {} is {}", plan.id, plan.state.as_str())));
        }
        check_idle(&tx, plan.id)?;
        let project = find_project(&tx, &plan.project)?.id;
        let reviewer = match reviewer.cloned() {
            Some(r) => r,
            None => settings(&tx, plan.id)?.map_or(load_workflow(&tx, project)?.draft_reviewer, |s| s.reviewer),
        };
        check_one_reviewer(&tx, project, &reviewer)?;
        store_numbers(&tx, &plan)?;
        insert(&tx, plan.id, plan.revision, 1, &reviewer)?;
        tx.commit()?;
        Ok(())
    }

    /// The human stops the review. The draft goes back to the human.
    pub fn stop_draft_review(&mut self, actor: &Actor, plan: i64) -> Result<(), Error> {
        need_human(actor)?;
        let tx = self.write()?;
        load_plan(&tx, plan)?;
        cancel(&tx, plan)?;
        tx.commit()?;
        Ok(())
    }

    /// The verdict of the reviewer.
    pub fn review_plan(
        &mut self,
        actor: &Actor,
        plan: i64,
        verdict: Verdict,
        comment: &str,
        points: &[CardPoint],
    ) -> Result<(), Error> {
        actor.check()?;
        let comment = comment.trim();
        if !comment.is_empty() {
            check_comment(comment)?;
        }
        let tx = self.write()?;
        // The load comes first: it refuses a plan of a different project (M-42).
        let plan = load_plan(&tx, plan)?;
        let review = need_review(&tx, plan.id, DraftReviewState::Reviewing)?;
        check_points(&plan, points)?;
        if verdict == Verdict::Changes && comment.is_empty() && points.is_empty() {
            return Err(Error::Invalid("`changes` needs a comment".into()));
        }
        if let Some(revision) = review.change {
            tx.execute(
                "UPDATE draft_reviews SET state = 'done', verdict = ?2, comment = ?3, points = ?4 WHERE id = ?1",
                params![review.id, verdict.as_str(), comment, text(&points)?],
            )?;
            // The planner reads one text: the comment and the points of the cards.
            let points = points.iter().map(|p| format!("card {}: {}", p.card, p.comment));
            let all = Some(comment.to_string()).filter(|c| !c.is_empty()).into_iter().chain(points);
            let all = Some(all.collect::<Vec<_>>().join("\n")).filter(|t| !t.is_empty());
            let all = all.unwrap_or_else(|| "The reviewer approved the proposal.".into());
            service_plan_change::answer_change_tx(&tx, plan.id, revision, &all, verdict == Verdict::Approve)?;
            tx.commit()?;
            return Ok(());
        }
        let revise = verdict == Verdict::Changes && review.round < rounds(&tx, &plan)?;
        let next = if revise { "revise" } else { "done" };
        tx.execute(
            "UPDATE draft_reviews SET state = ?2, verdict = ?3, comment = ?4, points = ?5 WHERE id = ?1",
            params![review.id, next, verdict.as_str(), comment, text(&points)?],
        )?;
        // The planner answers the draft that the reviewer read, with the changes of the human.
        if let Some(sent) = Some(plan.with_news_sent()).filter(|sent| revise && sent.asked != plan.asked) {
            tx.execute(
                "UPDATE plans SET asked = ?2, edits = ?3 WHERE id = ?1",
                params![plan.id, text(&sent.asked)?, text(&sent.edits)?],
            )?;
        }
        record_plan(&tx, plan.id)?;
        tx.commit()?;
        Ok(())
    }

    /// The planner changes its draft after a review, and answers the comments.
    pub fn revise_draft(
        &mut self,
        actor: &Actor,
        plan: i64,
        ops: &[PlanOp],
        replies: &[CardPoint],
        summary: Option<&str>,
    ) -> Result<Plan, Error> {
        actor.check()?;
        let tx = self.write()?;
        // The load comes first: it refuses a plan of a different project (M-42).
        let plan = load_plan(&tx, plan)?;
        let review = need_review(&tx, plan.id, DraftReviewState::Revising)?;
        check_points(&plan, replies)?;
        let items = apply(&plan, ops)?;
        check_proposal(summary, &items)?;
        save_proposal(&tx, &plan, summary, &items)?;
        tx.execute(
            "UPDATE draft_reviews SET state = 'done', replies = ?2 WHERE id = ?1",
            params![review.id, text(&replies)?],
        )?;
        insert(&tx, plan.id, plan.revision + 1, review.round + 1, &review.reviewer)?;
        let plan = load_plan(&tx, plan.id)?;
        tx.commit()?;
        Ok(plan)
    }

    pub(crate) fn draft_review_work(&self) -> Result<bool, Error> {
        let sql = format!(
            "SELECT EXISTS (SELECT 1 FROM draft_reviews WHERE {ACTIVE})
             OR EXISTS (SELECT 1 FROM plans WHERE state = 'planning' AND draft_review <> '')
             OR EXISTS (SELECT 1 FROM plan_questions q JOIN plans l ON l.id = q.plan_id
                        WHERE q.answers IS NOT NULL AND q.read = 0 AND l.state IN ('planning', 'ready'))"
        );
        Ok(self.conn.query_row(&sql, [], |r| r.get(0))?)
    }

    /// The next round that needs an agent. A round with an open question waits.
    pub(crate) fn claim_draft_review(&mut self, project: &str) -> Result<Option<DraftReview>, Error> {
        let tx = self.write()?;
        let project = find_project(&tx, project)?.id;
        let in_project = "plan_id IN (SELECT id FROM plans WHERE project_id = ?1)";
        let expired = tx.execute(
            &format!(
                "UPDATE draft_reviews SET state = 'failed', error = 'the dispatcher stopped before the agent started'
                 WHERE state = 'starting' AND claimed_at < ?2 AND {in_project}"
            ),
            params![project, now() - 60],
        )?;
        if expired != 0 {
            record(&tx, "plan.changed", project, None)?;
        }
        let sql = format!(
            "SELECT {COLUMNS} FROM draft_reviews r JOIN plans l ON l.id = r.plan_id
             WHERE l.project_id = ?1 AND r.state IN ('queued', 'revise') AND r.resume_at <= ?2
             AND NOT EXISTS (SELECT 1 FROM plan_questions q WHERE q.plan_id = r.plan_id AND q.answers IS NULL)
             ORDER BY r.id LIMIT 1"
        );
        let review = tx.query_row(&sql, params![project, now()], row).optional()?;
        if let Some(r) = &review {
            tx.execute(
                "UPDATE draft_reviews SET state = 'starting', claimed_at = ?2 WHERE id = ?1",
                params![r.id, now()],
            )?;
            record_plan(&tx, r.plan)?;
        }
        tx.commit()?;
        Ok(review)
    }

    /// The agent of a claimed round starts in `session`.
    pub(crate) fn start_draft_review(&mut self, review: &DraftReview, session: &AgentSession) -> Result<(), Error> {
        let tx = self.write()?;
        let state = if review.verdict.is_none() { "reviewing" } else { "revising" };
        if tx.execute(
            "UPDATE draft_reviews SET state = ?2, session_id = ?3, claimed_at = ?4 WHERE id = ?1 AND state = 'starting'",
            params![review.id, state, session.id, now()],
        )? == 0
        {
            return Err(Error::Invalid("the review is not starting".into()));
        }
        record_plan(&tx, review.plan)?;
        tx.commit()?;
        Ok(())
    }

    /// The review stops with a reason. The draft goes back to the human.
    pub(crate) fn fail_draft_review(&mut self, id: i64, error: &str) -> Result<(), Error> {
        let tx = self.write()?;
        let sql = format!(
            "UPDATE draft_reviews SET state = 'failed', error = ?2 WHERE id = ?1 AND {ACTIVE} RETURNING plan_id"
        );
        let plan: Option<i64> = tx.query_row(&sql, params![id, error], |r| r.get(0)).optional()?;
        if let Some(plan) = plan {
            record_plan(&tx, plan)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The agent of the session `session` ended. Its round fails when it did not send its result. With a
    /// usage limit, the round waits for `resume_at`. A planner with an open question waits for the answer.
    pub(crate) fn end_draft_review_agent(
        &mut self,
        session: i64,
        reason: &str,
        resume_at: Option<i64>,
    ) -> Result<(), Error> {
        let sql = format!(
            "SELECT {COLUMNS} FROM draft_reviews r WHERE r.session_id = ?1 AND r.state IN ('reviewing', 'revising')"
        );
        let Some(review) = self.conn.query_row(&sql, [session], row).optional()? else { return Ok(()) };
        let waits = self.plan_waits_for_answer(review.plan)?;
        if resume_at.is_none() && !waits {
            return self.fail_draft_review(review.id, reason);
        }
        let back = if review.state == DraftReviewState::Reviewing { "queued" } else { "revise" };
        let tx = self.write()?;
        tx.execute(
            "UPDATE draft_reviews SET state = ?2, resume_at = ?3 WHERE id = ?1",
            params![review.id, back, resume_at.unwrap_or(0)],
        )?;
        record_plan(&tx, review.plan)?;
        tx.commit()?;
        Ok(())
    }

    /// `true` while the planner did not read the answer to its last question.
    pub(crate) fn plan_waits_for_answer(&self, plan: i64) -> Result<bool, Error> {
        let sql = "SELECT EXISTS (SELECT 1 FROM plan_questions WHERE plan_id = ?1 AND read = 0)";
        Ok(self.conn.query_row(sql, [plan], |r| r.get(0))?)
    }

    /// The open plans with an answer that the planner did not read, and no review that starts it.
    pub(crate) fn pending_plan_answers(&self, project: &str) -> Result<Vec<i64>, Error> {
        let project = find_project(&self.conn, project)?.id;
        let sql = format!(
            "SELECT DISTINCT l.id FROM plans l JOIN plan_questions q ON q.plan_id = l.id
             WHERE l.project_id = ?1 AND l.state IN ('planning', 'ready') AND q.answers IS NOT NULL AND q.read = 0
             AND NOT EXISTS (SELECT 1 FROM draft_reviews r WHERE r.plan_id = l.id AND {ACTIVE})"
        );
        let mut stmt = self.conn.prepare_cached(&sql)?;
        Ok(stmt.query_map([project], |r| r.get(0))?.collect::<Result<_, _>>()?)
    }

    /// The text of the answers that the planner did not read, and marks them as read.
    pub(crate) fn read_plan_answers(&mut self, plan: i64) -> Result<String, Error> {
        let sql = "SELECT id, plan_id, questions, answers FROM plan_questions \
                   WHERE plan_id = ?1 AND read = 0 AND answers IS NOT NULL ORDER BY id";
        let new: Vec<PlanQuestion> =
            self.conn.prepare_cached(sql)?.query_map([plan], question_row)?.collect::<Result<_, _>>()?;
        self.conn.execute("UPDATE plan_questions SET read = 1 WHERE plan_id = ?1 AND answers IS NOT NULL", [plan])?;
        let text: Vec<String> =
            new.iter().filter_map(|q| Some(answer_text(&q.questions, q.answers.as_deref()?))).collect();
        Ok(if text.is_empty() {
            String::new()
        } else {
            format!("The human answered your questions about plan {plan}:\n{}", text.join("\n"))
        })
    }

    /// Puts a claimed round back for a later step.
    pub(crate) fn delay_draft_review(&mut self, id: i64) -> Result<(), Error> {
        self.conn.execute(
            "UPDATE draft_reviews SET state = CASE WHEN verdict IS NULL THEN 'queued' ELSE 'revise' END,
             resume_at = ?2 WHERE id = ?1 AND state = 'starting'",
            params![id, now() + 5],
        )?;
        Ok(())
    }

    /// Sends the feedback to a chat that runs.
    pub(crate) fn send_draft_review(
        &mut self,
        review: &DraftReview,
        session: &AgentSession,
        prompt: &str,
    ) -> Result<(), Error> {
        let tx = self.write()?;
        service_acp::check_open(&tx, session.id)?;
        service_acp::add(&tx, session.id, AcpRequestKind::Message, prompt)?;
        tx.commit()?;
        self.start_draft_review(review, session)
    }

    /// The rounds that run now, with the start of their agent.
    pub(crate) fn running_draft_reviews(&self, project: &str) -> Result<Vec<(DraftReview, i64, i64)>, Error> {
        let project = find_project(&self.conn, project)?.id;
        let sql = format!(
            "SELECT {COLUMNS} FROM draft_reviews r JOIN plans l ON l.id = r.plan_id
             WHERE l.project_id = ?1 AND r.state IN ('reviewing', 'revising')"
        );
        let mut stmt = self.conn.prepare_cached(&sql)?;
        Ok(stmt.query_map([project], |r| Ok((row(r)?, r.get(11)?, r.get(12)?)))?.collect::<Result<_, _>>()?)
    }

    /// The planner asks the human about the plan.
    pub fn ask_plan_question(&mut self, agent: &str, plan: i64, questions: &[Question]) -> Result<PlanQuestion, Error> {
        Actor::agent(agent)?;
        check_questions(questions)?;
        let tx = self.write()?;
        let loaded = load_plan(&tx, plan)?;
        if !loaded.state.open() {
            return Err(Error::Invalid(format!("plan {plan} is {}", loaded.state.as_str())));
        }
        if active(&tx, plan)?.is_some_and(|r| r.state == DraftReviewState::Reviewing) {
            return Err(Error::Forbidden("only the planner asks about a plan".into()));
        }
        if open_question(&tx, plan)?.is_some() {
            return Err(Error::Invalid(format!("plan {plan} already waits for an answer; call wait_for_decision")));
        }
        tx.execute(
            "INSERT INTO plan_questions (plan_id, questions, created_at) VALUES (?1, ?2, ?3)",
            params![plan, text(&questions)?, now()],
        )?;
        let id = tx.last_insert_rowid();
        record_plan(&tx, plan)?;
        tx.commit()?;
        Ok(PlanQuestion { id, plan, questions: questions.to_vec(), answers: None })
    }

    pub fn answer_plan(&mut self, plan: i64, answers: &[Answer]) -> Result<(), Error> {
        let tx = self.write()?;
        load_plan(&tx, plan)?;
        let question =
            open_question(&tx, plan)?.ok_or_else(|| Error::Invalid(format!("plan {plan} has no question")))?;
        let answers = check_answers(&question.questions, answers)?;
        tx.execute("UPDATE plan_questions SET answers = ?2 WHERE id = ?1", params![question.id, text(&answers)?])?;
        record_plan(&tx, plan)?;
        tx.commit()?;
        Ok(())
    }

    pub fn plan_questions(&self, plan: i64) -> Result<Vec<PlanQuestion>, Error> {
        load_plan(&self.conn, plan)?;
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, plan_id, questions, answers FROM plan_questions WHERE plan_id = ?1 ORDER BY id",
        )?;
        Ok(stmt.query_map([plan], question_row)?.collect::<Result<_, _>>()?)
    }

    pub fn open_plan_question(&self, plan: i64) -> Result<Option<PlanQuestion>, Error> {
        open_question(&self.conn, plan)
    }

    /// The open questions in the conversations of the planner and of the reviewer, oldest first. A chat of the
    /// project that started the plan keeps its own questions.
    pub fn plan_talk_questions(&self, plan: i64) -> Result<Vec<(SessionOwner, AcpRequest)>, Error> {
        let mut found = Vec::new();
        for s in self.open_talks()? {
            if matches!(s.owner, SessionOwner::Plan(id) | SessionOwner::DraftReview(id) if id == plan) {
                let requests = self.acp_requests(s.id)?.into_iter();
                found
                    .extend(requests.filter(|r| r.kind == AcpRequestKind::Question && r.waits()).map(|r| (s.owner, r)));
            }
        }
        Ok(found)
    }

    /// Blocks until the human answers the last question of the plan. `None`: the time ended.
    pub fn wait_for_plan_answer(
        &mut self,
        plan: i64,
        timeout: Option<std::time::Duration>,
    ) -> Result<Option<PlanQuestion>, Error> {
        let end = timeout.map(|timeout| std::time::Instant::now() + timeout);
        let mut watch = self.watch();
        let mut version = -1;
        loop {
            let left = end.map(|end| end.saturating_duration_since(std::time::Instant::now()));
            version = self.wait_change(&mut watch, version, left)?;
            let last = self.plan_questions(plan)?.pop();
            let Some(question) = last else {
                return Err(Error::Invalid(format!("plan {plan} has no question")));
            };
            if question.answers.is_some() {
                self.conn.execute("UPDATE plan_questions SET read = 1 WHERE id = ?1", [question.id])?;
                return Ok(Some(question));
            }
            if end.is_some_and(|end| std::time::Instant::now() >= end) {
                return Ok(None);
            }
        }
    }
}

fn question_row(r: &rusqlite::Row) -> rusqlite::Result<PlanQuestion> {
    Ok(PlanQuestion {
        id: r.get(0)?,
        plan: r.get(1)?,
        questions: json_of(r, 2)?,
        answers: r.get::<_, Option<String>>(3)?.map(|_| json_of(r, 3)).transpose()?,
    })
}

pub(super) fn open_question(conn: &Connection, plan: i64) -> Result<Option<PlanQuestion>, Error> {
    let sql = "SELECT id, plan_id, questions, answers FROM plan_questions WHERE plan_id = ?1 AND answers IS NULL";
    Ok(conn.query_row(sql, [plan], question_row).optional()?)
}

/// The cards of the draft after the changes of `ops`. The dependencies go by card number, then by position.
fn apply(plan: &Plan, ops: &[PlanOp]) -> Result<Vec<PlanItem>, Error> {
    check_ops(ops)?;
    // The human can have sent changes, with cards that the agent does not have.
    let base = plan.base();
    let mut items: Vec<(PlanItem, Vec<i64>)> = base
        .iter()
        .map(|i| (i.clone(), i.waits_on.iter().filter_map(|n| base.get(n - 1)).map(|w| w.id).collect()))
        .collect();
    let mut next = plan.last_card;
    let news: Vec<i64> = ops
        .iter()
        .filter(|o| o.card.is_none())
        .map(|_| {
            next += 1;
            next
        })
        .collect();
    let keys: HashMap<&str, i64> = ops
        .iter()
        .filter(|o| o.card.is_none())
        .zip(&news)
        .filter_map(|(o, id)| Some((o.key.as_deref()?, *id)))
        .collect();
    let mut added = news.iter();
    for op in ops {
        let at = match op.card {
            Some(card) => items
                .iter()
                .position(|(i, _)| i.id == card)
                .ok_or_else(|| Error::Invalid(format!("plan {} has no card {card}", plan.id)))?,
            None => {
                let id = *added.next().expect("one number for each new card");
                items.push((PlanItem { id, ..Default::default() }, Vec::new()));
                items.len() - 1
            }
        };
        if op.remove {
            let gone = items.remove(at).0.id;
            items.iter_mut().for_each(|(_, waits)| waits.retain(|w| *w != gone));
            continue;
        }
        let (item, waits) = &mut items[at];
        if let Some(v) = &op.title {
            item.title.clone_from(v);
        }
        if let Some(v) = &op.description {
            item.description.clone_from(v);
        }
        if let Some(v) = &op.tags {
            item.tags.clone_from(v);
        }
        if let Some(v) = &op.steps {
            item.steps.clone_from(v);
        }
        item.priority = op.priority.unwrap_or(item.priority);
        item.member = op.member.unwrap_or(item.member);
        item.reviewers = op.reviewers.clone().or(item.reviewers.take());
        if let Some(deps) = &op.waits_on {
            *waits = deps
                .iter()
                .map(|dep| match dep {
                    PlanDep::Card(card) => Ok(*card),
                    PlanDep::New(key) => {
                        keys.get(key.as_str()).copied().ok_or_else(|| Error::Invalid(format!("no new card {key}")))
                    }
                })
                .collect::<Result<_, _>>()?;
        }
    }
    let ids: Vec<i64> = items.iter().map(|(i, _)| i.id).collect();
    items
        .into_iter()
        .map(|(mut item, waits)| {
            item.was = base.iter().position(|b| b.id == item.id).map(|n| n + 1);
            item.waits_on = waits
                .iter()
                .map(|w| ids.iter().position(|id| id == w).map(|n| n + 1))
                .collect::<Option<_>>()
                .ok_or_else(|| Error::Invalid(format!("task '{}' waits for a card that is not there", item.title)))?;
            Ok(item)
        })
        .collect()
}

/// The items of a whole draft. `card` keeps a card of the last draft; a field that is absent is empty.
pub(super) fn draft_items(plan: &Plan, tasks: &[PlanOp]) -> Result<Vec<PlanItem>, Error> {
    check_ops(tasks)?;
    let base = plan.base();
    tasks
        .iter()
        .enumerate()
        .map(|(i, task)| {
            let n = i + 1;
            let was = task
                .card
                .map(|card| {
                    base.iter()
                        .position(|b| b.id == card)
                        .map(|at| at + 1)
                        .ok_or_else(|| Error::Invalid(format!("task {n}: plan {} has no card {card}", plan.id)))
                })
                .transpose()?;
            let waits_on = task
                .waits_on
                .iter()
                .flatten()
                .map(|dep| {
                    let found = tasks.iter().position(|t| match dep {
                        PlanDep::Card(card) => t.card == Some(*card),
                        PlanDep::New(key) => t.key.as_ref() == Some(key),
                    });
                    found
                        .map(|at| at + 1)
                        .ok_or_else(|| Error::Invalid(format!("task {n}: waits_on {dep} is not a task of the call")))
                })
                .collect::<Result<_, _>>()?;
            Ok(PlanItem {
                id: 0,
                title: task.title.clone().unwrap_or_default(),
                description: task.description.clone().unwrap_or_default(),
                tags: task.tags.clone().unwrap_or_default(),
                priority: task.priority.flatten(),
                steps: task.steps.clone().unwrap_or_default(),
                waits_on,
                was,
                member: task.member.flatten(),
                reviewers: task.reviewers.clone(),
            })
        })
        .collect()
}

#[cfg(test)]
#[path = "service_draft_review/tests.rs"]
mod tests;
