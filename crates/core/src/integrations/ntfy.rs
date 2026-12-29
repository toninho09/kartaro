//! ntfy: the send of one alert to a topic of a server (P-121). Each call blocks. On a public server the name
//! of the topic is the only protection, so no error has the topic, the token or a text of the service.
//! Doc: docs/business-rules/projects/alerts.md

use std::time::Duration;

use serde_json::{Value, json};

use super::{parts, test_alert};
use crate::alert::Alert;
use crate::config::AlertKind;
use crate::http::{Client, HttpError, Payload, Reply};
use crate::platform;

/// The longest name of a topic.
const MAX_TOPIC_CHARS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NtfyError {
    #[error("the address of the ntfy server must start with https:// or http://")]
    Address,
    #[error("the ntfy topic can have only letters, digits, - and _, 64 at most")]
    Topic,
    #[error("the ntfy access token is not valid")]
    Token,
    #[error("no access to the ntfy topic: it needs a token, or the token cannot write to it")]
    Forbidden,
    #[error("the ntfy limit of messages is reached")]
    TooMany(Option<Duration>),
    #[error("ntfy refuses the request (status {0}): check the address of the server")]
    Refused(u16),
    #[error("ntfy failed (status {0})")]
    Server(u16),
    #[error("cannot find the ntfy server or connect to it")]
    NotFound,
    #[error("ntfy: {0}")]
    Http(HttpError),
    #[error("cannot make a random topic")]
    Random,
}

impl NtfyError {
    /// `false` when the same request fails again.
    pub fn can_try_again(&self) -> bool {
        matches!(self, Self::TooMany(_) | Self::Server(_) | Self::NotFound | Self::Http(_))
    }

    /// The wait that the service asks for.
    pub fn wait(&self) -> Option<Duration> {
        match self {
            Self::TooMany(wait) => *wait,
            _ => None,
        }
    }
}

/// A new topic that nobody can guess: `kartaro-` and 24 random characters.
pub fn random_topic() -> Result<String, NtfyError> {
    let mut bytes = [0; 12];
    platform::random_bytes(&mut bytes).map_err(|_| NtfyError::Random)?;
    Ok(bytes.iter().fold(String::from("kartaro-"), |topic, b| format!("{topic}{b:02x}")))
}

/// Checks the characters and the length of a topic.
pub fn check_topic(topic: &str) -> Result<(), NtfyError> {
    let valid = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    if topic.is_empty() || topic.len() > MAX_TOPIC_CHARS || !topic.chars().all(valid) {
        return Err(NtfyError::Topic);
    }
    Ok(())
}

/// One topic of a server. It has no `Debug`, because the topic and the token are secrets.
pub struct Ntfy {
    client: Client,
    server: String,
    topic: String,
    authorization: Option<String>,
}

impl Ntfy {
    /// `server` is the address of the server, for example `https://ntfy.sh`. `token` is optional.
    pub fn new(server: &str, topic: &str, token: Option<&str>) -> Result<Self, NtfyError> {
        Self::with(Client::new(), server, topic, token)
    }

    fn with(client: Client, server: &str, topic: &str, token: Option<&str>) -> Result<Self, NtfyError> {
        let server = server.trim().trim_end_matches('/');
        let host = server.strip_prefix("https://").or_else(|| server.strip_prefix("http://")).unwrap_or_default();
        if host.is_empty() || !host.chars().all(|c| c.is_ascii_graphic()) {
            return Err(NtfyError::Address);
        }
        let topic = topic.trim();
        check_topic(topic)?;
        let token = token.map(str::trim).filter(|t| !t.is_empty());
        // The token is a value of a header.
        if token.is_some_and(|t| !t.chars().all(|c| c.is_ascii_graphic())) {
            return Err(NtfyError::Token);
        }
        let authorization = token.map(|t| format!("Bearer {t}"));
        Ok(Self { client, server: server.into(), topic: topic.into(), authorization })
    }

    pub fn send_alert(&self, alert: &Alert) -> Result<(), NtfyError> {
        // The JSON goes to the root of the server, so a title can have any character.
        let url = format!("{}/", self.server);
        let headers: Vec<_> = self.authorization.iter().map(|a| ("Authorization", a.as_str())).collect();
        let body = message(&self.topic, alert);
        let reply = self.client.post(&url, &headers, Payload::Json(&body)).map_err(|e| match e {
            HttpError::NoConnection => NtfyError::NotFound,
            other => NtfyError::Http(other),
        })?;
        read(&reply)
    }

    /// Sends the test alert.
    pub fn send_test(&self) -> Result<(), NtfyError> {
        self.send_alert(&test_alert())
    }
}

/// The priority and the tag (an emoji in ntfy) of an event. High is 4, default is 3.
fn level(kind: AlertKind) -> (u8, &'static str) {
    match kind {
        AlertKind::Question | AlertKind::AgentWaiting => (4, "question"),
        AlertKind::AgentFailed
        | AlertKind::CardStopped
        | AlertKind::MergeFailed
        | AlertKind::PlanFailed
        | AlertKind::ScheduleFailed
        | AlertKind::DayBudget
        | AlertKind::PlanBudget
        | AlertKind::UsageLimit => (4, "warning"),
        AlertKind::Review | AlertKind::PlanReady | AlertKind::PlanChange => (3, "bell"),
    }
}

/// The text of the message has the card, or the project, at its end.
fn message(topic: &str, alert: &Alert) -> Value {
    let [title, body, footer] = parts(alert);
    let text = [body, footer].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\n");
    let (priority, tag) = level(alert.kind);
    json!({ "topic": topic, "title": title, "message": text, "priority": priority, "tags": [tag] })
}

fn read(reply: &Reply) -> Result<(), NtfyError> {
    Err(match reply.status {
        200 => return Ok(()),
        401 => NtfyError::Token,
        403 => NtfyError::Forbidden,
        429 => NtfyError::TooMany(reply.retry_after),
        status if status >= 500 => NtfyError::Server(status),
        status => NtfyError::Refused(status),
    })
}

#[cfg(test)]
mod tests;
