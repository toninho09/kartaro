//! Slack: the send through an incoming webhook or a bot token, and the channels of a bot (P-120). Each
//! call blocks. The webhook URL and the token are secrets, so no error has them or a text of the service.
//! Doc: docs/business-rules/projects/alerts.md

use std::path::Path;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use super::{escape, parts, test_alert};
use crate::Error;
use crate::alert::Alert;
use crate::http::{Client, HttpError, Payload, Reply};
use crate::secrets::{self, Secret};

/// The base URL of the Web API. The tests give another one.
pub const API: &str = "https://slack.com/api";
/// The start of each incoming webhook. The tests give another one.
pub const WEBHOOKS: &str = "https://hooks.slack.com";

/// The scopes that the app of a bot needs. `groups:read` is only for the private channels.
pub const SCOPES: [&str; 3] = ["chat:write", "channels:read", "groups:read"];
/// The largest number of pages of `conversations.list`.
const MAX_PAGES: usize = 50;
/// The largest text of a block.
const MAX_BLOCK_CHARS: usize = 3000;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SlackError {
    #[error("the address is not a Slack webhook (https://hooks.slack.com/...)")]
    Address,
    #[error("the Slack token is not valid or was revoked")]
    Token,
    #[error("the Slack token does not have the scope {0}")]
    Scope(String),
    #[error("the bot is not in the Slack channel")]
    NotInChannel,
    #[error("the Slack channel is archived or does not exist")]
    NoChannel,
    #[error("the Slack webhook was removed or turned off")]
    Removed,
    #[error("Slack refuses the request")]
    Refused,
    #[error("Slack has too many requests")]
    TooMany(Option<Duration>),
    #[error("Slack failed (status {0})")]
    Server(u16),
    #[error("Slack: {0}")]
    Http(#[from] HttpError),
    #[error("the reply of Slack is not correct")]
    Reply,
}

impl SlackError {
    /// `false` when the same request fails again.
    pub fn can_try_again(&self) -> bool {
        matches!(self, Self::TooMany(_) | Self::Server(_) | Self::Http(_) | Self::Reply)
    }

    /// The wait that the service asks for.
    pub fn wait(&self) -> Option<Duration> {
        match self {
            Self::TooMany(wait) => *wait,
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Channel {
    pub id: String,
    pub name: String,
    pub private: bool,
}

#[derive(Deserialize)]
struct Answer {
    ok: bool,
    error: Option<String>,
    needed: Option<String>,
    team: Option<String>,
    #[serde(default)]
    channels: Vec<ChannelInfo>,
    response_metadata: Option<Metadata>,
}

#[derive(Deserialize)]
struct ChannelInfo {
    id: String,
    name: String,
    #[serde(default)]
    is_private: bool,
}

#[derive(Deserialize)]
struct Metadata {
    #[serde(default)]
    next_cursor: String,
}

/// Checks the address of a webhook and saves it in the secrets of the data folder `dir`.
pub fn save_webhook(dir: &Path, url: &str) -> Result<(), Error> {
    Webhook::new(WEBHOOKS, url).map_err(|e| Error::Invalid(e.to_string()))?;
    secrets::set(dir, Secret::SlackWebhook, url)
}

/// One incoming webhook, which has its channel. It has no `Debug`, because the URL is a secret.
pub struct Webhook {
    client: Client,
    url: String,
}

impl Webhook {
    /// `base` is `WEBHOOKS`, or the URL of a test server. `url` must start with it.
    pub fn new(base: &str, url: &str) -> Result<Self, SlackError> {
        Self::with(Client::new(), base, url)
    }

    fn with(client: Client, base: &str, url: &str) -> Result<Self, SlackError> {
        let url = url.trim();
        let path = url.strip_prefix(base).and_then(|rest| rest.strip_prefix('/')).unwrap_or_default();
        if path.is_empty() || !path.chars().all(|c| c.is_ascii_graphic()) {
            return Err(SlackError::Address);
        }
        Ok(Self { client, url: url.into() })
    }

    pub fn send_alert(&self, alert: &Alert) -> Result<(), SlackError> {
        let reply = self.client.post(&self.url, &[], Payload::Json(&message(alert)))?;
        read_webhook(&reply)
    }

    /// Sends the test alert.
    pub fn send_test(&self) -> Result<(), SlackError> {
        self.send_alert(&test_alert())
    }
}

/// One bot, with its token. It has no `Debug`, because of the token.
pub struct Bot {
    client: Client,
    base: String,
    authorization: String,
}

impl Bot {
    /// `base` is `API`, or the URL of a test server.
    pub fn new(base: &str, token: &str) -> Result<Self, SlackError> {
        Self::with(Client::new(), base, token)
    }

    fn with(client: Client, base: &str, token: &str) -> Result<Self, SlackError> {
        let token = token.trim();
        // The token is a value of a header.
        if token.is_empty() || !token.chars().all(|c| c.is_ascii_graphic()) {
            return Err(SlackError::Token);
        }
        Ok(Self { client, base: base.into(), authorization: format!("Bearer {token}") })
    }

    fn headers(&self) -> [(&str, &str); 1] {
        [("Authorization", &self.authorization)]
    }

    /// `scope` is the one to show when Slack does not say which one is missing.
    fn post(&self, method: &str, body: &Value, scope: &str) -> Result<Answer, SlackError> {
        let url = format!("{}/{method}", self.base);
        read(&self.client.post(&url, &self.headers(), Payload::Json(body))?, scope)
    }

    /// Checks the token and gives the name of the workspace.
    pub fn workspace(&self) -> Result<String, SlackError> {
        self.post("auth.test", &json!({}), "")?.team.ok_or(SlackError::Reply)
    }

    /// The channels that are not archived, by name. The private ones only when the token has the scope
    /// `groups:read`. It reads 50 pages at most.
    pub fn channels(&self) -> Result<Vec<Channel>, SlackError> {
        let mut channels = match self.pages("public_channel,private_channel") {
            Err(SlackError::Scope(_)) => self.pages("public_channel")?,
            other => other?,
        };
        channels.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(channels)
    }

    fn pages(&self, types: &str) -> Result<Vec<Channel>, SlackError> {
        let mut channels = Vec::new();
        let mut cursor = String::new();
        for _ in 0..MAX_PAGES {
            let mut url = format!("{}/conversations.list?exclude_archived=true&limit=200&types={types}", self.base);
            if !cursor.is_empty() {
                url.push_str("&cursor=");
                url.push_str(&encode(&cursor));
            }
            let answer = read(&self.client.get(&url, &self.headers())?, "channels:read")?;
            channels.extend(answer.channels.into_iter().map(|c| Channel {
                id: c.id,
                name: c.name,
                private: c.is_private,
            }));
            // A short page is not the end: only an empty cursor is.
            cursor = answer.response_metadata.map(|m| m.next_cursor).unwrap_or_default();
            if cursor.is_empty() {
                break;
            }
        }
        Ok(channels)
    }

    pub fn send_alert(&self, channel_id: &str, alert: &Alert) -> Result<(), SlackError> {
        let mut body = message(alert);
        body["channel"] = channel_id.into();
        self.post("chat.postMessage", &body, "chat:write").map(drop)
    }

    /// Sends the test alert.
    pub fn send_test(&self, channel_id: &str) -> Result<(), SlackError> {
        self.send_alert(channel_id, &test_alert())
    }
}

/// The blocks of the message, and the plain text of the system notification. `verbatim` stops the
/// automatic mentions of `@channel` and the like.
fn message(alert: &Alert) -> Value {
    let [title, body, footer] = parts(alert);
    let mrkdwn = |text: String| json!({ "type": "mrkdwn", "text": text, "verbatim": true });
    let title = cut(&title, MAX_BLOCK_CHARS - 2);
    let body = cut(&body, MAX_BLOCK_CHARS);
    let footer = cut(&footer, MAX_BLOCK_CHARS);
    let mut text = title.clone();
    let mut blocks = vec![json!({ "type": "section", "text": mrkdwn(format!("*{title}*")) })];
    if !body.is_empty() {
        text = format!("{text}\n{body}");
        blocks.push(json!({ "type": "section", "text": mrkdwn(body) }));
    }
    if !footer.is_empty() {
        text = format!("{text}\n{footer}");
        blocks.push(json!({ "type": "context", "elements": [mrkdwn(footer)] }));
    }
    json!({ "text": text, "blocks": blocks })
}

/// The escaped text, with `max` characters at most and no part of an entity.
fn cut(text: &str, max: usize) -> String {
    let mut out = String::new();
    let mut length = 0;
    for c in text.chars() {
        let next = escape(c.encode_utf8(&mut [0; 4]));
        length += next.chars().count();
        if length > max {
            break;
        }
        out.push_str(&next);
    }
    out
}

/// A value of a query string.
fn encode(value: &str) -> String {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"-_.~".contains(&b);
    value.bytes().map(|b| if plain(b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

/// The reply of a method of the Web API. Slack can give status 200 with `ok: false`.
fn read(reply: &Reply, scope: &str) -> Result<Answer, SlackError> {
    if reply.status == 429 {
        return Err(SlackError::TooMany(reply.retry_after));
    }
    let answer: Option<Answer> = serde_json::from_str(&reply.body).ok();
    match answer {
        Some(answer) if answer.ok && reply.status == 200 => Ok(answer),
        Some(Answer { ok: false, error: Some(code), needed, .. }) => {
            Err(match error(&code, reply) {
                // The name of the scope goes out only when it has the form of a scope.
                SlackError::Scope(_) => {
                    let valid = |c: char| c.is_ascii_lowercase() || ":._,".contains(c);
                    let needed = needed.filter(|n| !n.is_empty() && n.chars().all(valid));
                    SlackError::Scope(needed.unwrap_or_else(|| scope.into()))
                }
                other => other,
            })
        }
        _ if reply.status == 200 => Err(SlackError::Reply),
        _ => Err(SlackError::Server(reply.status)),
    }
}

/// A webhook gives `ok` as plain text, or the code of the error.
fn read_webhook(reply: &Reply) -> Result<(), SlackError> {
    let body = reply.body.trim();
    match reply.status {
        200 if body == "ok" => Ok(()),
        200 => read(reply, "").map(drop),
        429 => Err(SlackError::TooMany(reply.retry_after)),
        status if status >= 500 => Err(SlackError::Server(status)),
        _ => Err(error(body, reply)),
    }
}

fn error(code: &str, reply: &Reply) -> SlackError {
    match code {
        "not_authed"
        | "invalid_auth"
        | "token_expired"
        | "token_revoked"
        | "account_inactive"
        | "not_allowed_token_type"
        | "invalid_token" => SlackError::Token,
        "missing_scope" => SlackError::Scope(String::new()),
        "not_in_channel" => SlackError::NotInChannel,
        "channel_not_found" | "is_archived" | "channel_is_archived" => SlackError::NoChannel,
        "no_service" | "no_active_hooks" | "no_service_id" | "no_team" | "team_disabled" => SlackError::Removed,
        "ratelimited" | "rate_limited" => SlackError::TooMany(reply.retry_after),
        "internal_error" | "fatal_error" | "service_unavailable" | "request_timeout" => {
            SlackError::Server(reply.status)
        }
        _ if matches!(reply.status, 404 | 410) => SlackError::Removed,
        _ => SlackError::Refused,
    }
}

#[cfg(test)]
mod tests;
