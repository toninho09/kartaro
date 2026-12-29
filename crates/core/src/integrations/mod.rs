//! The services that get the external alerts, and what their messages share.
//! Doc: docs/business-rules/projects/alerts.md

pub mod ntfy;
pub mod slack;
pub mod telegram;

use crate::alert::{Alert, MAX_CHARS, clean, notice};
use crate::config::AlertKind;

/// The title, the text and the card (or the project) of a message. The title and the text have 1000
/// characters together.
fn parts(alert: &Alert) -> [String; 3] {
    let title = clean(&alert.title);
    let body = clean(&alert.body).chars().take(MAX_CHARS - title.chars().count()).collect();
    [title, body, clean(alert.card.as_deref().unwrap_or(&alert.project))]
}

/// Telegram (HTML) and Slack have the same 3 characters of control.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn test_alert() -> Alert {
    Alert {
        kind: AlertKind::Question,
        project: String::new(),
        card: None,
        title: notice::TEST_TITLE.into(),
        body: notice::TEST_TEXT.into(),
    }
}

#[cfg(test)]
mod server;
