//! The Telegram Bot API: the connection to a chat and the send of one alert (P-119). Each call blocks.
//! The token is in the URL, so no error has a URL or a text of the service.

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::alert::{Alert, MAX_CHARS, clean, notice};
use crate::config::AlertKind;
use crate::http::{Client, HttpError, Payload, Reply};
use crate::platform;

/// The base URL of the service. The tests give another one.
pub const API: &str = "https://api.telegram.org";

/// The longest wait for the message of the user.
const CONNECT_LIMIT: Duration = Duration::from_secs(5 * 60);
/// The time that the service holds one `getUpdates`, in seconds. A cancel waits for the end of it.
const POLL_SECS: u64 = 2;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TelegramError {
    #[error("the Telegram token is not valid")]
    Token,
    #[error("Telegram refuses the bot: it is blocked, or it is not in the chat")]
    Blocked,
    #[error("the Telegram chat does not exist")]
    NoChat,
    #[error("Telegram refuses the request")]
    Refused,
    #[error("another program or a webhook reads the updates of this bot")]
    Conflict,
    #[error("Telegram has too many requests from this bot")]
    TooMany(Option<Duration>),
    #[error("Telegram failed (status {0})")]
    Server(u16),
    #[error("Telegram: {0}")]
    Http(#[from] HttpError),
    #[error("the reply of Telegram is not correct")]
    Reply,
    #[error("no message with the code came in time")]
    NoMessage,
    #[error("the connection was canceled")]
    Canceled,
    #[error("cannot make a random code")]
    Code,
}

impl TelegramError {
    /// `false` when the same request fails again.
    pub fn can_try_again(&self) -> bool {
        !matches!(self, Self::Token | Self::Blocked | Self::NoChat | Self::Refused)
    }

    /// The wait that the service asks for.
    pub fn wait(&self) -> Option<Duration> {
        match self {
            Self::TooMany(wait) => *wait,
            _ => None,
        }
    }
}

/// What the user needs to connect a chat: the link to open, or the message `/start <code>` for a group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// The user name of the bot, without `@`.
    pub bot: String,
    pub code: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chat {
    pub id: String,
    pub name: String,
}

#[derive(Deserialize)]
struct Envelope<T> {
    ok: bool,
    result: Option<T>,
    description: Option<String>,
    parameters: Option<Parameters>,
}

#[derive(Deserialize)]
struct Parameters {
    retry_after: Option<u64>,
    migrate_to_chat_id: Option<i64>,
}

#[derive(Deserialize)]
struct Me {
    username: String,
}

#[derive(Deserialize)]
struct Update {
    update_id: i64,
    message: Option<Message>,
}

#[derive(Deserialize)]
struct Message {
    text: Option<String>,
    chat: ChatInfo,
}

#[derive(Deserialize)]
struct ChatInfo {
    id: i64,
    title: Option<String>,
    first_name: Option<String>,
    last_name: Option<String>,
    username: Option<String>,
}

impl ChatInfo {
    fn chat(self) -> Chat {
        let person = [self.first_name, self.last_name].into_iter().flatten().collect::<Vec<_>>().join(" ");
        let name = self.title.or(Some(person).filter(|n| !n.is_empty())).or(self.username);
        let id = self.id.to_string();
        Chat { name: name.unwrap_or_else(|| id.clone()), id }
    }
}

/// One bot, with its token. It has no `Debug`, because of the token.
pub struct Bot {
    client: Client,
    base: String,
    token: String,
}

impl Bot {
    /// `base` is `API`, or the URL of a test server.
    pub fn new(base: &str, token: &str) -> Result<Self, TelegramError> {
        Self::with(Client::new(), base, token)
    }

    fn with(client: Client, base: &str, token: &str) -> Result<Self, TelegramError> {
        let token = token.trim();
        // The token is a part of the path: another character can change the request.
        let valid = |c: char| c.is_ascii_alphanumeric() || matches!(c, ':' | '_' | '-');
        if token.is_empty() || !token.chars().all(valid) {
            return Err(TelegramError::Token);
        }
        Ok(Self { client, base: base.into(), token: token.into() })
    }

    fn call<T: DeserializeOwned>(&self, method: &str, body: &impl Serialize) -> Result<T, TelegramError> {
        let url = format!("{}/bot{}/{method}", self.base, self.token);
        let body = serde_json::to_value(body).map_err(|_| TelegramError::Reply)?;
        read(self.client.post(&url, &[], Payload::Json(&body))?)
    }

    /// Checks the token and makes the link with a new random code.
    pub fn link(&self) -> Result<Link, TelegramError> {
        let me: Me = self.call("getMe", &json!({}))?;
        let mut bytes = [0; 16];
        platform::random_bytes(&mut bytes).map_err(|_| TelegramError::Code)?;
        let code: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let url = format!("https://t.me/{}?start={code}", me.username);
        Ok(Link { bot: me.username, code, url })
    }

    /// Waits for the message with the code of `link` and returns its chat. Only this code counts, so that
    /// another person cannot become the destination. It waits 5 minutes at most, and ends when `cancel`
    /// is `true`.
    pub fn wait_chat(&self, link: &Link, cancel: &AtomicBool) -> Result<Chat, TelegramError> {
        self.wait_chat_within(link, cancel, CONNECT_LIMIT)
    }

    fn wait_chat_within(&self, link: &Link, cancel: &AtomicBool, limit: Duration) -> Result<Chat, TelegramError> {
        let end = Instant::now() + limit;
        let mut offset = 0;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(TelegramError::Canceled);
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(TelegramError::NoMessage);
            }
            let query = json!({
                "offset": offset,
                "timeout": left.as_secs().min(POLL_SECS),
                "allowed_updates": ["message"],
            });
            let updates: Vec<Update> = self.call("getUpdates", &query)?;
            // A reply with no news can come at once.
            if updates.is_empty() {
                thread::sleep(Duration::from_millis(100));
            }
            for update in updates {
                offset = offset.max(update.update_id + 1);
                let Some(message) = update.message else { continue };
                if message.text.as_deref().is_some_and(|text| is_start(text, link)) {
                    // Confirms the message, so that it does not come again. An error changes nothing here.
                    let _ = self.call::<Vec<Update>>("getUpdates", &json!({ "offset": offset, "timeout": 0 }));
                    return Ok(message.chat.chat());
                }
            }
        }
    }

    fn send(&self, chat_id: &str, title: &str, body: &str, footer: &str) -> Result<(), TelegramError> {
        let query = json!({ "chat_id": chat_id, "text": message(title, body, footer), "parse_mode": "HTML" });
        self.call::<serde_json::Value>("sendMessage", &query).map(drop)
    }

    /// Sends the alert, with its card or its project at the end.
    pub fn send_alert(&self, chat_id: &str, alert: &Alert) -> Result<(), TelegramError> {
        let footer = alert.card.as_deref().unwrap_or(&alert.project);
        self.send(chat_id, &alert.title, &alert.body, footer)
    }

    /// Sends the test alert.
    pub fn send_test(&self, chat_id: &str) -> Result<(), TelegramError> {
        self.send_alert(
            chat_id,
            &Alert {
                kind: AlertKind::Question,
                project: String::new(),
                card: None,
                title: notice::TEST_TITLE.into(),
                body: notice::TEST_TEXT.into(),
            },
        )
    }
}

/// `true` for `/start <code>`, and for `/start@<bot> <code>` of a group.
fn is_start(text: &str, link: &Link) -> bool {
    let mut words = text.split_whitespace();
    let (Some(command), Some(code), None) = (words.next(), words.next(), words.next()) else { return false };
    let to_bot = match command.strip_prefix("/start") {
        Some("") => true,
        Some(rest) => rest.strip_prefix('@').is_some_and(|bot| bot.eq_ignore_ascii_case(&link.bot)),
        None => false,
    };
    to_bot && code == link.code
}

/// The text for the parse mode HTML. The title and the body have 1000 characters together, which is below
/// the 4096 of the service.
fn message(title: &str, body: &str, footer: &str) -> String {
    let title = clean(title);
    let body: String = clean(body).chars().take(MAX_CHARS - title.chars().count()).collect();
    let mut text = format!("<b>{}</b>", escape(&title));
    for part in [body, clean(footer)] {
        if !part.is_empty() {
            text.push('\n');
            text.push_str(&escape(&part));
        }
    }
    text
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The result of a method, or the error of its reply. The description of the service only selects the
/// error: it does not go out.
fn read<T: DeserializeOwned>(reply: Reply) -> Result<T, TelegramError> {
    let envelope: Option<Envelope<T>> = serde_json::from_str(&reply.body).ok();
    if reply.status == 200 {
        return envelope.filter(|e| e.ok).and_then(|e| e.result).ok_or(TelegramError::Reply);
    }
    // The body of an error has no `result`, and can be a page of a proxy.
    let error: Option<Envelope<serde_json::Value>> = serde_json::from_str(&reply.body).ok();
    let parameters = error.as_ref().and_then(|e| e.parameters.as_ref());
    let description = error.as_ref().and_then(|e| e.description.as_deref()).unwrap_or_default();
    Err(match reply.status {
        // A token with a wrong form gives 404.
        401 | 404 => TelegramError::Token,
        403 => TelegramError::Blocked,
        400 if description.contains("chat not found") => TelegramError::NoChat,
        // A group that became a supergroup has another ID.
        400 if parameters.is_some_and(|p| p.migrate_to_chat_id.is_some()) => TelegramError::NoChat,
        400 => TelegramError::Refused,
        409 => TelegramError::Conflict,
        429 => {
            let seconds = parameters.and_then(|p| p.retry_after);
            TelegramError::TooMany(seconds.map(Duration::from_secs).or(reply.retry_after))
        }
        status => TelegramError::Server(status),
    })
}

#[cfg(test)]
mod tests;
