//! The ACP conversations (P-80): what the human sends to the agent, and what the agent asks.

use super::service_session::record_session;
use super::*;
use crate::AgentSession;

/// What a row of `acp_requests` is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AcpRequestKind {
    /// A message of the human.
    Message,
    /// The agent asks for a permission. `answer` is the ID of the option.
    Permission,
    /// The human stops the turn.
    Cancel,
    /// The human closes the conversation.
    Close,
}

impl AcpRequestKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Message => "message",
            Self::Permission => "permission",
            Self::Cancel => "cancel",
            Self::Close => "close",
        }
    }

    fn parse(text: &str) -> Self {
        let all = [Self::Message, Self::Permission, Self::Cancel];
        all.into_iter().find(|k| k.as_str() == text).unwrap_or(Self::Close)
    }
}

/// One request that is not done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AcpRequest {
    pub id: i64,
    pub session: i64,
    pub kind: AcpRequestKind,
    /// The text of a message. JSON with `toolCall` and `options` for a permission.
    pub body: String,
    pub answer: String,
    pub created_at: i64,
}

fn add(tx: &Transaction, session: i64, kind: AcpRequestKind, body: &str) -> Result<i64, Error> {
    tx.execute(
        "INSERT INTO acp_requests (session_id, kind, body, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![session, kind.as_str(), body, now()],
    )?;
    let id = tx.last_insert_rowid();
    record_session(tx, session)?;
    Ok(id)
}

impl Service {
    /// The human sends a message, stops the turn or closes the conversation `session`.
    pub fn send_acp(&mut self, session: i64, kind: AcpRequestKind, text: &str) -> Result<(), Error> {
        let text = text.trim();
        if kind == AcpRequestKind::Permission {
            return Err(Error::Invalid("only the agent asks for a permission".into()));
        }
        if kind == AcpRequestKind::Message && text.is_empty() {
            return Err(Error::Invalid("the message cannot be empty".into()));
        }
        if text.len() > MAX_TEXT_BYTES {
            return Err(Error::Invalid("message is larger than 16 KiB".into()));
        }
        let tx = self.write()?;
        let open: Option<bool> = tx
            .query_row("SELECT acp = 1 AND ended_at IS NULL FROM agent_sessions WHERE id = ?1", [session], |r| r.get(0))
            .optional()?;
        if open != Some(true) {
            return Err(Error::Invalid("the conversation ended".into()));
        }
        add(&tx, session, kind, text)?;
        tx.commit()?;
        Ok(())
    }

    /// The human answers a permission request with one of its options. Only the first answer counts.
    pub fn answer_permission(&mut self, id: i64, option: &str) -> Result<(), Error> {
        let tx = self.write()?;
        let row: Option<(i64, String)> = tx
            .query_row(
                "SELECT session_id, body FROM acp_requests WHERE id = ?1 AND kind = 'permission' AND state = 'open'",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((session, body)) = row else {
            return Err(Error::Invalid("the permission request has an answer, or the turn ended".into()));
        };
        let body: serde_json::Value = serde_json::from_str(&body).map_err(|e| Error::Invalid(e.to_string()))?;
        let known = body["options"].as_array().is_some_and(|list| list.iter().any(|o| o["optionId"] == option));
        if !known {
            return Err(Error::Invalid(format!("the permission request has no option '{option}'")));
        }
        tx.execute("UPDATE acp_requests SET answer = ?1, state = 'answered' WHERE id = ?2", params![option, id])?;
        record_session(&tx, session)?;
        tx.commit()?;
        Ok(())
    }

    /// The requests of a conversation that are not done, the oldest first.
    pub fn acp_requests(&self, session: i64) -> Result<Vec<AcpRequest>, Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, session_id, kind, body, answer, created_at FROM acp_requests \
             WHERE session_id = ?1 AND state <> 'done' ORDER BY id",
        )?;
        let rows = stmt.query_map([session], |r| {
            Ok(AcpRequest {
                id: r.get(0)?,
                session: r.get(1)?,
                kind: AcpRequestKind::parse(&r.get::<_, String>(2)?),
                body: r.get(3)?,
                answer: r.get(4)?,
                created_at: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub(crate) fn ask_permission(&mut self, session: i64, body: &str) -> Result<i64, Error> {
        let tx = self.write()?;
        let id = add(&tx, session, AcpRequestKind::Permission, body)?;
        tx.commit()?;
        Ok(id)
    }

    pub(crate) fn close_acp_request(&mut self, id: i64) -> Result<(), Error> {
        let tx = self.write()?;
        let session = tx.query_row("SELECT session_id FROM acp_requests WHERE id = ?1", [id], |r| r.get(0))?;
        tx.execute("UPDATE acp_requests SET state = 'done' WHERE id = ?1", [id])?;
        record_session(&tx, session)?;
        tx.commit()?;
        Ok(())
    }

    /// Marks the last conversation of a start as ACP.
    pub(crate) fn mark_acp(&mut self, session: i64) -> Result<(), Error> {
        let tx = self.write()?;
        tx.execute("UPDATE agent_sessions SET acp = 1, turn = 'working' WHERE id = ?1", [session])?;
        record_session(&tx, session)?;
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn save_talk_id(&mut self, session: i64, id: &str) -> Result<(), Error> {
        let tx = self.write()?;
        tx.execute("UPDATE agent_sessions SET session = ?1 WHERE id = ?2", params![id, session])?;
        record_session(&tx, session)?;
        tx.commit()?;
        Ok(())
    }

    /// `turn` is `working` or `idle`. The same value again writes nothing.
    pub(crate) fn set_talk_turn(&mut self, session: i64, turn: &str) -> Result<(), Error> {
        let old: String =
            self.conn.query_row("SELECT turn FROM agent_sessions WHERE id = ?1", [session], |r| r.get(0))?;
        if old == turn {
            return Ok(());
        }
        let tx = self.write()?;
        tx.execute("UPDATE agent_sessions SET turn = ?1 WHERE id = ?2", params![turn, session])?;
        record_session(&tx, session)?;
        tx.commit()?;
        Ok(())
    }

    /// The process of the conversation ended: nothing can answer its requests anymore.
    pub(crate) fn end_talk(&mut self, session: i64) -> Result<(), Error> {
        let tx = self.write()?;
        tx.execute("UPDATE acp_requests SET state = 'done' WHERE session_id = ?1", [session])?;
        tx.execute("UPDATE agent_sessions SET turn = '' WHERE id = ?1", [session])?;
        record_session(&tx, session)?;
        tx.commit()?;
        Ok(())
    }

    /// Saves the cost that the agent gave in ACP, when the files of its CLI have no use.
    pub(crate) fn save_talk_cost(&mut self, session: i64, cost: f64) -> Result<(), Error> {
        let tx = self.write()?;
        // The cost counts from the start of the conversation, so the older starts are not a part of it.
        tx.execute(
            "UPDATE agent_sessions SET cost = MAX(0, ?1 - (SELECT COALESCE(SUM(o.cost), 0) FROM agent_sessions o \
             WHERE o.session = agent_sessions.session AND o.agent = agent_sessions.agent AND o.session <> '' \
             AND o.id < agent_sessions.id)) WHERE id = ?2 AND input IS NULL",
            params![cost, session],
        )?;
        record_session(&tx, session)?;
        tx.commit()?;
        Ok(())
    }

    /// The ACP conversations whose process works or waits.
    pub fn open_talks(&self) -> Result<Vec<AgentSession>, Error> {
        self.sessions("WHERE s.acp = 1 AND s.ended_at IS NULL ORDER BY s.id", [])
    }

    /// The conversation with the row `id`.
    pub fn session(&self, id: i64) -> Result<AgentSession, Error> {
        self.sessions("WHERE s.id = ?1", [id])?.pop().ok_or_else(|| Error::NotFound(format!("no conversation {id}")))
    }
}
