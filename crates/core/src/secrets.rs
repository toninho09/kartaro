//! The secrets of the integrations and of the web interface in `secrets.toml` of the data folder (P-116). Only the user can read
//! the file. No error and no `Debug` text has a value of the file.

use std::collections::BTreeMap;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use crate::{Error, platform};

const FILE: &str = "secrets.toml";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Secret {
    TelegramToken,
    SlackWebhook,
    SlackBotToken,
    NtfyTopic,
    NtfyToken,
    /// The login of the web interface (P-147).
    WebToken,
}

impl Secret {
    pub const ALL: [Self; 6] = [
        Self::TelegramToken,
        Self::SlackWebhook,
        Self::SlackBotToken,
        Self::NtfyTopic,
        Self::NtfyToken,
        Self::WebToken,
    ];

    /// The key in the file.
    fn key(self) -> &'static str {
        match self {
            Self::TelegramToken => "telegram_token",
            Self::SlackWebhook => "slack_webhook_url",
            Self::SlackBotToken => "slack_bot_token",
            Self::NtfyTopic => "ntfy_topic",
            Self::NtfyToken => "ntfy_token",
            Self::WebToken => "web_token",
        }
    }
}

/// The content of the file. A key that this version does not know stays in the file.
#[derive(Default, Clone, PartialEq, Eq)]
pub struct Secrets(BTreeMap<String, String>);

impl std::fmt::Debug for Secrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map().entries(self.0.keys().map(|key| (key, "***"))).finish()
    }
}

impl Secrets {
    /// `None` when the secret is not set or is empty.
    pub fn get(&self, secret: Secret) -> Option<&str> {
        self.0.get(secret.key()).map(|value| value.trim()).filter(|value| !value.is_empty())
    }

    pub(crate) fn put(&mut self, secret: Secret, value: &str) {
        match value.trim() {
            "" => self.0.remove(secret.key()),
            value => self.0.insert(secret.key().into(), value.into()),
        };
    }
}

/// Returns the path of `secrets.toml` in `dir`.
pub fn path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

/// Reads the secrets of the data folder `dir`. No file gives no secrets. A file with a wider mode gets
/// the mode of a new file. A broken file gives an error and does not change.
pub fn read(dir: &Path) -> Result<Secrets, Error> {
    let file = path(dir);
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Secrets::default()),
        Err(e) => return Err(failed(&file, e)),
    };
    platform::restrict_to_user(&file).map_err(|e| failed(&file, e))?;
    // The message of the parser can have a part of the file, so the error has only the line.
    toml::from_str(&text).map(Secrets).map_err(|e: toml::de::Error| {
        let start = e.span().map_or(0, |span| span.start);
        let line = 1 + text.bytes().take(start).filter(|b| *b == b'\n').count();
        failed(&file, format!("line {line} is not correct; repair or delete the file"))
    })
}

/// Saves one secret. An empty `value` removes it.
pub fn set(dir: &Path, secret: Secret, value: &str) -> Result<(), Error> {
    let mut secrets = read(dir)?;
    secrets.put(secret, value);
    write(dir, &secrets)
}

pub fn remove(dir: &Path, secret: Secret) -> Result<(), Error> {
    set(dir, secret, "")
}

/// The text goes to a new private file, which then replaces `secrets.toml`.
fn write(dir: &Path, secrets: &Secrets) -> Result<(), Error> {
    let file = path(dir);
    let tmp = file.with_extension(format!("toml.{}.tmp", std::process::id()));
    let text = toml::to_string(&secrets.0).map_err(|e| failed(&file, e))?;
    let result = std::fs::create_dir_all(dir).and_then(|()| {
        // A stopped process can leave the file.
        let _ = std::fs::remove_file(&tmp);
        let mut new = platform::create_private(&tmp)?;
        new.write_all(text.as_bytes())?;
        new.sync_all()?;
        std::fs::rename(&tmp, &file)
    });
    result.map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        failed(&file, e)
    })
}

fn failed(file: &Path, error: impl std::fmt::Display) -> Error {
    Error::Invalid(format!("{}: {error}", file.display()))
}

#[cfg(test)]
mod tests;
