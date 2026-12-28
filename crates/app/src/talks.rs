//! A conversation with an ACP agent (P-80): its name, its card, its state and what it waits for.

use kartaro_core::alert::notice;
use kartaro_core::journal::{self, OrLog};
use kartaro_core::{AcpRequest, AgentSession, Service, SessionOwner, Status, acp};

use crate::notices::Notice;

/// The state of a conversation, for its icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TalkState {
    /// The process of the agent ended.
    Ended,
    /// The agent asks for a permission, or asks a question.
    Asks,
    /// The turn ended and the card is not finished.
    Waits,
    Working,
    Idle,
}

impl TalkState {
    pub fn needs_human(self) -> bool {
        matches!(self, Self::Asks | Self::Waits)
    }
}

/// A conversation as the last read found it.
#[derive(Clone, Debug)]
pub struct Talk {
    pub session: AgentSession,
    pub title: String,
    pub reference: Option<String>,
    pub project: Option<String>,
    /// The status of the card.
    pub status: Option<Status>,
    /// The human answered the question of the card after the end of the turn, so the agent did not get
    /// the answer (G-169).
    pub late_answer: bool,
    /// The messages, the permission requests and the questions that are open.
    pub requests: Vec<AcpRequest>,
}

impl Talk {
    /// The conversation before its first `read`.
    pub fn new(session: AgentSession) -> Self {
        Self {
            title: session.agent.clone(),
            session,
            reference: None,
            project: None,
            status: None,
            late_answer: false,
            requests: Vec::new(),
        }
    }

    /// Reads the parts that are not in `session`. Gives the notification of the change (P-112). The human
    /// sees the answer of a `visible` conversation, so that one gives no notification.
    pub fn read(&mut self, svc: &Service, session: AgentSession, visible: bool) -> Option<Notice> {
        let before = self.state();
        let asked = self.status == Some(Status::AwaitingHuman) && self.session.turn == "idle";
        self.requests = svc.acp_requests(session.id).or_log("read.acp_requests").unwrap_or_default();
        (self.reference, self.project, self.status) = card_of(svc, &session);
        self.title = if matches!(session.owner, SessionOwner::Chat(_)) {
            session.title.clone()
        } else {
            let plan = matches!(session.owner, SessionOwner::Plan(_));
            notice::talk_title(&session.agent, self.reference.as_deref(), self.project.as_deref(), plan)
        };
        self.session = session;
        self.late_answer =
            (self.late_answer || asked) && self.status == Some(Status::Doing) && self.session.turn == "idle";
        let state = self.state();
        let body = if state.needs_human() && !before.needs_human() {
            self.state_text()
        } else if self.is_chat() && before == TalkState::Working && !visible && state == TalkState::Idle {
            // The end of a turn in a chat does not wait for the human, so it only sends a notification.
            "The agent answered"
        } else {
            return None;
        };
        Some(Notice { title: self.title.clone(), body: body.into() })
    }

    pub fn state(&self) -> TalkState {
        if !self.session.running {
            TalkState::Ended
        } else if self.requests.iter().any(AcpRequest::waits) {
            TalkState::Asks
        } else if self.session.turn != "idle" {
            TalkState::Working
        } else if self.status.is_some_and(notice::card_waits_for_message) {
            // A question of the card and the draft of a plan have their own items in "Waiting for me".
            TalkState::Waits
        } else {
            TalkState::Idle
        }
    }

    pub fn state_text(&self) -> &'static str {
        match self.state() {
            TalkState::Ended => "The conversation ended",
            TalkState::Asks if acp::questions(&self.requests).next().is_some() => "Asks a question",
            TalkState::Asks => notice::PERMISSION_TEXT,
            TalkState::Waits if self.late_answer => "Your answer came late. Send a message to continue",
            TalkState::Waits => notice::MESSAGE_TEXT,
            TalkState::Working => "Working",
            TalkState::Idle => "Idle",
        }
    }

    pub fn needs_human(&self) -> bool {
        self.state().needs_human()
    }

    /// `true` for a conversation of a project with no card (P-89).
    pub fn is_chat(&self) -> bool {
        matches!(self.session.owner, SessionOwner::Chat(_))
    }

    /// The plan that the agent makes.
    pub fn plan(&self) -> Option<i64> {
        match self.session.owner {
            SessionOwner::Plan(id) => Some(id),
            _ => None,
        }
    }
}

/// The reference, the project and the status of the card of a conversation.
fn card_of(svc: &Service, session: &AgentSession) -> (Option<String>, Option<String>, Option<Status>) {
    let task = match session.owner {
        SessionOwner::Task(id) => Some(id),
        SessionOwner::Run(id) => journal::found("read.run", svc.run(id)).map(|r| r.task_id),
        SessionOwner::Plan(_) | SessionOwner::Schedule(_) | SessionOwner::Chat(_) => {
            return (None, Some(session.project.clone()), None);
        }
    };
    match task.and_then(|id| svc.task_by_id(id).or_log("read.task_by_id").flatten()) {
        Some(t) => (Some(t.reference), Some(t.project), Some(t.status)),
        None => (None, None, None),
    }
}
