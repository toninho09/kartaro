//! The ACP conversations: what the human sends to the agent, and what the agent asks.
//! Doc: docs/business-rules.md

use super::service_session::record_session;
use super::*;
use crate::{AgentSession, check_answers};

/// What a row of `acp_requests` is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AcpRequestKind {
    /// A message of the human.
    Message,
    /// The agent asks for a permission. `answer` is the ID of the option.
    Permission,
    /// The agent asks a question. `answer` is a JSON list with one answer for each question. An empty
    /// list: the human did not want to answer.
    Question,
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
            Self::Question => "question",
            Self::Cancel => "cancel",
            Self::Close => "close",
        }
    }

    fn parse(text: &str) -> Self {
        let all = [Self::Message, Self::Permission, Self::Question, Self::Cancel];
        all.into_iter().find(|k| k.as_str() == text).unwrap_or(Self::Close)
    }
}

/// One request that is not done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AcpRequest {
    pub id: i64,
    pub session: i64,
    pub kind: AcpRequestKind,
    /// The text of a message. JSON with `toolCall` and `options` for a permission, and a `TalkQuestion` for
    /// a question.
    pub body: String,
    pub answer: String,
    pub created_at: i64,
}

impl AcpRequest {
    /// `true` when the agent waits for the human.
    pub fn waits(&self) -> bool {
        matches!(self.kind, AcpRequestKind::Permission | AcpRequestKind::Question) && self.answer.is_empty()
    }

    pub fn question(&self) -> Option<TalkQuestion> {
        serde_json::from_str(&self.body).ok().filter(|_| self.kind == AcpRequestKind::Question)
    }
}

/// The questions of an agent in a conversation.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TalkQuestion {
    /// A text above the questions. Can be empty.
    #[serde(default)]
    pub message: String,
    pub questions: Vec<Question>,
    /// For each question: the human can type an answer that is not an option.
    pub other: Vec<bool>,
}

impl TalkQuestion {
    /// Questions that always accept another answer.
    pub fn new(questions: Vec<Question>) -> Self {
        Self { message: String::new(), other: vec![true; questions.len()], questions }
    }
}

/// The end of a wait for the answer of a question in a conversation.
#[derive(Clone, Debug, PartialEq)]
pub enum TalkAnswer {
    Answered(Vec<Question>, Vec<Answer>),
    /// The human did not want to answer.
    Declined,
    /// The turn or the conversation ended before the answer.
    Cancelled,
    Timeout,
}

/// Returns an error when the human cannot send `text`.
pub(crate) fn check_message(text: &str) -> Result<(), Error> {
    if text.trim().is_empty() {
        return Err(Error::Invalid("the message cannot be empty".into()));
    }
    if text.len() > MAX_TEXT_BYTES {
        return Err(Error::Invalid("message is larger than 16 KiB".into()));
    }
    Ok(())
}

pub(super) fn check_open(tx: &Transaction, session: i64) -> Result<(), Error> {
    let open: Option<bool> = tx
        .query_row("SELECT acp = 1 AND ended_at IS NULL FROM agent_sessions WHERE id = ?1", [session], |r| r.get(0))
        .optional()?;
    if open == Some(true) { Ok(()) } else { Err(Error::Invalid("the conversation ended".into())) }
}

pub(super) fn add(tx: &Transaction, session: i64, kind: AcpRequestKind, body: &str) -> Result<i64, Error> {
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
        if matches!(kind, AcpRequestKind::Permission | AcpRequestKind::Question) {
            return Err(Error::Invalid("only the agent asks for a permission or an answer".into()));
        }
        if kind == AcpRequestKind::Message {
            check_message(text)?;
        }
        let tx = self.write()?;
        check_open(&tx, session)?;
        // `close_idle_chat` started: the process does not read the message anymore.
        let closing = "SELECT turn = '' FROM agent_sessions WHERE id = ?1";
        if kind == AcpRequestKind::Message && tx.query_row(closing, [session], |r| r.get(0))? {
            return Err(Error::Invalid("the agent closes because it was idle; send the message again".into()));
        }
        add(&tx, session, kind, text)?;
        if kind == AcpRequestKind::Message {
            service_coordinator_wake::keep_message(&tx, session, text)?;
        }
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

    /// The agent asks the human in the conversation. The card does not change: `ask_human` is for a decision
    /// about the task.
    pub fn ask_question(&mut self, session: i64, ask: &TalkQuestion) -> Result<i64, Error> {
        // A form can have more options than `ask_human` permits.
        if ask.questions.is_empty() || ask.other.len() != ask.questions.len() {
            return Err(Error::Invalid("ask one or more questions".into()));
        }
        for q in &ask.questions {
            let labels: std::collections::HashSet<&str> = q.options.iter().map(|o| o.label.trim()).collect();
            if q.question.trim().is_empty() || labels.contains("") || labels.len() != q.options.len() {
                return Err(Error::Invalid("a question needs a text and options with different labels".into()));
            }
        }
        let body = serde_json::to_string(ask).map_err(|e| Error::Invalid(e.to_string()))?;
        if body.len() > MAX_TEXT_BYTES {
            return Err(Error::Invalid("the question is larger than 16 KiB".into()));
        }
        let tx = self.write()?;
        check_open(&tx, session)?;
        let id = add(&tx, session, AcpRequestKind::Question, &body)?;
        tx.commit()?;
        Ok(id)
    }

    /// The last question of a conversation. A client that ended its call does not know the number.
    pub fn last_question(&self, session: i64) -> Result<i64, Error> {
        let sql = "SELECT MAX(id) FROM acp_requests WHERE session_id = ?1 AND kind = 'question'";
        let id: Option<i64> = self.conn.query_row(sql, [session], |r| r.get(0))?;
        id.ok_or_else(|| Error::NotFound("a question in this conversation".into()))
    }

    /// The human answers a question of a conversation. Only the first answer counts.
    pub fn answer_question(&mut self, id: i64, answers: &[Answer]) -> Result<(), Error> {
        self.save_question_answer(id, |ask| {
            let answers = check_answers(&ask.questions, answers)?;
            if answers.iter().zip(&ask.other).any(|(a, other)| a.other.is_some() && !other) {
                return Err(Error::Invalid("this question accepts only its options".into()));
            }
            Ok(answers)
        })
    }

    /// The human does not want to answer.
    pub fn decline_question(&mut self, id: i64) -> Result<(), Error> {
        self.save_question_answer(id, |_| Ok(Vec::new()))
    }

    fn save_question_answer(
        &mut self,
        id: i64,
        answers: impl FnOnce(&TalkQuestion) -> Result<Vec<Answer>, Error>,
    ) -> Result<(), Error> {
        let invalid = |e: serde_json::Error| Error::Invalid(e.to_string());
        let tx = self.write()?;
        let row: Option<(i64, String)> = tx
            .query_row(
                "SELECT session_id, body FROM acp_requests WHERE id = ?1 AND kind = 'question' AND state = 'open'",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((session, body)) = row else {
            return Err(Error::Invalid("the question has an answer, or the turn ended".into()));
        };
        let answers = answers(&serde_json::from_str(&body).map_err(invalid)?)?;
        let answer = serde_json::to_string(&answers).map_err(invalid)?;
        tx.execute("UPDATE acp_requests SET answer = ?1, state = 'answered' WHERE id = ?2", params![answer, id])?;
        record_session(&tx, session)?;
        tx.commit()?;
        Ok(())
    }

    /// Waits for the answer to the question `id` of the conversation `session`. `None` has no limit.
    pub fn wait_for_answer(
        &self,
        session: i64,
        id: i64,
        limit: Option<std::time::Duration>,
    ) -> Result<TalkAnswer, Error> {
        let end = limit.map(|limit| std::time::Instant::now() + limit);
        let (mut watch, mut version) = (self.watch(), -1);
        loop {
            let left = end.map(|end| end.saturating_duration_since(std::time::Instant::now()));
            let v = self.wait_change(&mut watch, version, left)?;
            if v != version {
                version = v;
                let row: Option<(String, String, String)> = self
                    .conn
                    .query_row(
                        "SELECT body, answer, state FROM acp_requests \
                         WHERE id = ?1 AND session_id = ?2 AND kind = 'question'",
                        [id, session],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                    )
                    .optional()?;
                let (body, answer, state) = row.ok_or_else(|| Error::NotFound(format!("no question {id}")))?;
                if !answer.is_empty() {
                    let invalid = |e: serde_json::Error| Error::Invalid(e.to_string());
                    let ask: TalkQuestion = serde_json::from_str(&body).map_err(invalid)?;
                    let answers: Vec<Answer> = serde_json::from_str(&answer).map_err(invalid)?;
                    return Ok(match answers.is_empty() {
                        true => TalkAnswer::Declined,
                        false => TalkAnswer::Answered(ask.questions, answers),
                    });
                }
                if state != "open" {
                    return Ok(TalkAnswer::Cancelled);
                }
            }
            if end.is_some_and(|end| std::time::Instant::now() >= end) {
                return Ok(TalkAnswer::Timeout);
            }
        }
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
        // The end of an answer of a conversation of a project is new for the human.
        tx.execute(
            "UPDATE agent_sessions SET turn = ?1, unread = unread OR (?1 = 'idle' AND kind = 'chat') WHERE id = ?2",
            params![turn, session],
        )?;
        record_session(&tx, session)?;
        tx.commit()?;
        Ok(())
    }

    /// The process of the conversation ended: nothing can answer its requests anymore.
    pub(crate) fn end_talk(&mut self, session: i64) -> Result<(), Error> {
        let tx = self.write()?;
        tx.execute("UPDATE acp_requests SET state = 'done' WHERE session_id = ?1", [session])?;
        // A process that ends during an answer also leaves something new. The right side reads the old turn.
        tx.execute(
            "UPDATE agent_sessions SET turn = '', unread = unread OR (turn = 'working' AND kind = 'chat') WHERE id = ?1",
            [session],
        )?;
        super::service_plan::fail_chat_plan(&tx, session)?;
        super::service_plan_change_request::end_session(&tx, session, true)?;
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
