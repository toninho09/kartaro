//! Requests for changes to an approved plan (P-c149).
//! Doc: docs/business-rules/code/plan.md

use super::service_plan::{load_plan, need_human};
use super::service_plan_change::{approved_plan, load_change};
use super::*;
use crate::session::{AgentSession, SessionOwner};
use crate::usage::Usage;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanChangeRequestState {
    Queued,
    Starting,
    Running,
    Complete,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanChangeRequest {
    pub id: i64,
    pub plan: i64,
    pub text: String,
    pub refusal: String,
    pub state: PlanChangeRequestState,
    pub error: String,
}

impl PlanChangeRequest {
    pub(crate) fn prompt(&self) -> String {
        let mut text = format!(
            "The human requests changes to approved plan {}. Read it with get_plan. Send the changes with \
             propose_plan_change without id. Do not use propose_plan or edit the cards directly.\n\nRequest: {}",
            self.plan, self.text,
        );
        if !self.refusal.is_empty() {
            text += &format!("\n\nThe human refused the last proposal: {}", self.refusal);
        }
        text
    }
}

fn request_row(r: &rusqlite::Row) -> rusqlite::Result<PlanChangeRequest> {
    let state = match r.get::<_, String>(4)?.as_str() {
        "queued" => PlanChangeRequestState::Queued,
        "starting" => PlanChangeRequestState::Starting,
        "running" => PlanChangeRequestState::Running,
        "complete" => PlanChangeRequestState::Complete,
        "failed" => PlanChangeRequestState::Failed,
        _ => return Err(rusqlite::Error::InvalidQuery),
    };
    Ok(PlanChangeRequest {
        id: r.get(0)?,
        plan: r.get(1)?,
        text: r.get(2)?,
        refusal: r.get(3)?,
        state,
        error: r.get(5)?,
    })
}

const COLUMNS: &str = "r.id, r.plan_id, r.text, r.refusal, r.state, r.error";
const ACTIVE: &str = "state IN ('queued', 'starting', 'running')";
const NO_PROPOSAL: &str = "the agent ended without a proposal";

fn record_request(tx: &Transaction, id: i64) -> Result<(), Error> {
    let project = tx.query_row(
        "SELECT l.project_id FROM plans l JOIN plan_change_requests r ON r.plan_id = l.id WHERE r.id = ?1",
        [id],
        |r| r.get(0),
    )?;
    record(tx, "plan.changed", project, None)
}

pub(super) fn cancel(tx: &Transaction, plan: i64) -> Result<(), Error> {
    tx.execute(
        "UPDATE acp_requests SET state = 'done' WHERE state <> 'done' AND id IN
         (SELECT message_id FROM plan_change_requests WHERE plan_id = ?1 AND state = 'running')",
        [plan],
    )?;
    tx.execute(&format!(
        "UPDATE plan_change_requests SET state = 'failed', error = 'the plan is archived' WHERE plan_id = ?1 AND {ACTIVE}"
    ), [plan])?;
    Ok(())
}

pub(super) fn end_session(tx: &Transaction, session: i64, acp: bool) -> Result<(), Error> {
    let ids = tx
        .prepare(
            "UPDATE plan_change_requests SET state = CASE submitted WHEN 1 THEN 'complete' ELSE 'failed' END,
         error = CASE submitted WHEN 1 THEN '' ELSE ?3 END
         WHERE session_id = ?1 AND state = 'running' AND (?2 OR message_id IS NULL) RETURNING id",
        )?
        .query_map(params![session, acp, NO_PROPOSAL], |r| r.get(0))?
        .collect::<Result<Vec<i64>, _>>()?;
    for id in ids {
        record_request(tx, id)?;
    }
    Ok(())
}

impl Service {
    /// Queues a request for the planner. A request does not change the approved plan.
    pub fn request_plan_change(&mut self, actor: &Actor, id: i64, text: &str) -> Result<PlanChangeRequest, Error> {
        need_human(actor)?;
        check_comment(text)?;
        let tx = self.write()?;
        approved_plan(&tx, id)?;
        if tx.query_row(
            &format!("SELECT EXISTS (SELECT 1 FROM plan_change_requests WHERE plan_id = ?1 AND {ACTIVE})"),
            [id],
            |r| r.get::<_, bool>(0),
        )? {
            return Err(Error::Invalid(format!("plan {id} already has an active change request")));
        }
        let mut refusal = String::new();
        if let Some(change) = load_change(&tx, id)?.filter(|c| c.state == PlanChangeState::Refused) {
            refusal = change.comment;
            tx.execute(
                "DELETE FROM plan_change_refusals WHERE plan_id = ?1
                 AND task_id = (SELECT source_id FROM plan_changes WHERE plan_id = ?1)",
                [id],
            )?;
        }
        let text = text.trim();
        tx.execute(
            "INSERT INTO plan_change_requests (plan_id, text, refusal) VALUES (?1, ?2, ?3)",
            params![id, text, refusal],
        )?;
        let request = tx.last_insert_rowid();
        record_request(&tx, request)?;
        tx.commit()?;
        Ok(PlanChangeRequest {
            id: request,
            plan: id,
            text: text.into(),
            refusal,
            state: PlanChangeRequestState::Queued,
            error: String::new(),
        })
    }

    /// Reads the latest request, including a failure that the human can retry.
    pub fn plan_change_request(&self, id: i64) -> Result<Option<PlanChangeRequest>, Error> {
        load_plan(&self.conn, id)?;
        Ok(self
            .conn
            .query_row(
                &format!(
                    "SELECT {COLUMNS} FROM plan_change_requests r WHERE r.plan_id = ?1 ORDER BY r.id DESC LIMIT 1"
                ),
                [id],
                request_row,
            )
            .optional()?)
    }

    pub(crate) fn plan_change_in_progress(&self, id: i64) -> Result<bool, Error> {
        Ok(self.plan_change_request(id)?.is_some_and(|r| {
            matches!(
                r.state,
                PlanChangeRequestState::Queued | PlanChangeRequestState::Starting | PlanChangeRequestState::Running
            )
        }))
    }

    pub(crate) fn plan_change_work(&self) -> Result<bool, Error> {
        Ok(self.conn.query_row(
            &format!("SELECT EXISTS (SELECT 1 FROM plan_change_requests WHERE {ACTIVE})"),
            [],
            |r| r.get(0),
        )?)
    }

    pub(crate) fn plan_change_session(&self, session: i64) -> Result<bool, Error> {
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM plan_change_requests WHERE session_id = ?1 AND message_id IS NULL AND state = 'running')",
            [session], |r| r.get(0),
        )?)
    }

    pub(crate) fn claim_plan_change_request(&mut self, project: &str) -> Result<Option<PlanChangeRequest>, Error> {
        let tx = self.write()?;
        let project = find_project(&tx, project)?.id;
        let expired = tx.execute(
            "UPDATE plan_change_requests SET state = 'failed', error = 'the dispatcher stopped before the agent started'
             WHERE state = 'starting' AND claimed_at < ?2 AND plan_id IN (SELECT id FROM plans WHERE project_id = ?1)",
            params![project, now() - 60],
        )?;
        if expired != 0 {
            record(&tx, "plan.changed", project, None)?;
        }
        let request = tx
            .query_row(
                &format!(
                    "SELECT {COLUMNS} FROM plan_change_requests r JOIN plans l ON l.id = r.plan_id
             WHERE l.project_id = ?1 AND r.state = 'queued' ORDER BY r.id LIMIT 1"
                ),
                [project],
                request_row,
            )
            .optional()?;
        if let Some(r) = &request {
            tx.execute(
                "UPDATE plan_change_requests SET state = 'starting', claimed_at = ?2 WHERE id = ?1",
                params![r.id, now()],
            )?;
            record_request(&tx, r.id)?;
        }
        tx.commit()?;
        Ok(request)
    }

    pub(crate) fn start_plan_change_request(
        &mut self,
        request: &PlanChangeRequest,
        session: &AgentSession,
    ) -> Result<(), Error> {
        let tx = self.write()?;
        let plan = approved_plan(&tx, request.plan)?;
        if session.owner != SessionOwner::Plan(plan.id)
            && !matches!(session.owner, SessionOwner::Chat(id) if plan.chat == Some(id))
        {
            return Err(Error::Invalid("the conversation does not belong to the planner".into()));
        }
        let message = if session.acp {
            service_acp::check_open(&tx, session.id)?;
            if tx.query_row("SELECT turn = '' FROM agent_sessions WHERE id = ?1", [session.id], |r| {
                r.get::<_, bool>(0)
            })? {
                return Err(Error::Invalid("the planner conversation is closing".into()));
            }
            Some(service_acp::add(&tx, session.id, AcpRequestKind::Message, &request.prompt())?)
        } else {
            None
        };
        if tx.execute(
            "UPDATE plan_change_requests SET state = 'running', session_id = ?2, message_id = ?3
             WHERE id = ?1 AND state = 'starting'",
            params![request.id, session.id, message],
        )? == 0
        {
            return Err(Error::Invalid("the plan change request is not starting".into()));
        }
        record_request(&tx, request.id)?;
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn fail_plan_change_request(&mut self, id: i64, error: &str) -> Result<(), Error> {
        let tx = self.write()?;
        if tx.execute(
            &format!("UPDATE plan_change_requests SET state = 'failed', error = ?2 WHERE id = ?1 AND {ACTIVE}"),
            params![id, error],
        )? != 0
        {
            record_request(&tx, id)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn is_plan_change_message(&self, message: i64) -> Result<bool, Error> {
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM plan_change_requests WHERE message_id = ?1 AND state = 'running')",
            [message],
            |r| r.get(0),
        )?)
    }

    pub(crate) fn finish_plan_change_message(
        &mut self,
        message: i64,
        usage: Option<(i64, Usage)>,
    ) -> Result<(), Error> {
        let tx = self.write()?;
        let (secs, use_) = usage.unzip();
        let tokens = use_.filter(|u| u.input + u.output + u.cache_read + u.cache_write > 0);
        let id = tx
            .query_row(
                "UPDATE plan_change_requests SET state = CASE submitted WHEN 1 THEN 'complete' ELSE 'failed' END,
             error = CASE submitted WHEN 1 THEN '' ELSE ?2 END, work_secs = ?3,
             input = ?4, output = ?5, cache_read = ?6, cache_write = ?7, cost = ?8
             WHERE message_id = ?1 AND state = 'running' RETURNING id",
                params![
                    message,
                    NO_PROPOSAL,
                    secs,
                    tokens.map(|u| u.input),
                    tokens.map(|u| u.output),
                    tokens.map(|u| u.cache_read),
                    tokens.map(|u| u.cache_write),
                    use_.and_then(|u| u.cost)
                ],
                |r| r.get::<_, i64>(0),
            )
            .optional()?;
        if let Some(id) = id {
            record_request(&tx, id)?;
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "service_plan_change_request/tests.rs"]
mod tests;
