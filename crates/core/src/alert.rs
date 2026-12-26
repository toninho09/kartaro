//! One alert and the command of the user that sends it (P-108).

use std::ffi::OsStr;
use std::path::Path;
use std::time::Duration;

use crate::config::AlertKind;
use crate::{check, journal};

/// The time limit of the command.
const TIMEOUT: Duration = Duration::from_secs(30);

/// The maximum number of characters of each value.
pub(crate) const MAX_CHARS: usize = 1000;

/// The commands that Settings offers, for a POSIX shell. The user fills the parts in `<>`. The text
/// goes on stdin, so that curl does not read a file for a text that starts with `@`.
pub const TEMPLATES: [(&str, &str); 3] = [
    ("ntfy", r#"printf '%s' "$KARTARO_ALERT_TEXT" | curl -fsS --data-binary @- https://ntfy.sh/<topic>"#),
    (
        "Telegram",
        r#"printf '%s' "$KARTARO_ALERT_TEXT" | curl -fsS --data-urlencode text@- --data-urlencode 'chat_id=<chat id>' 'https://api.telegram.org/bot<token>/sendMessage'"#,
    ),
    (
        "Slack",
        r#"printf '%s' "$KARTARO_ALERT_SLACK" | curl -fsS -H 'Content-Type: application/json' --data-binary @- '<webhook url>'"#,
    ),
];

/// The part of a template that `command` still has, for example `<topic>`. Such a command cannot send.
pub fn unfilled_placeholder(command: &str) -> Option<&'static str> {
    let parts = TEMPLATES
        .iter()
        .flat_map(|(_, t)| t.match_indices('<').filter_map(|(i, _)| t[i..].split_inclusive('>').next()));
    parts.into_iter().find(|part| command.contains(part))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alert {
    pub kind: AlertKind,
    pub project: String,
    /// The reference of the card, for example `api#12`.
    pub card: Option<String>,
    pub title: String,
    pub body: String,
}

/// The titles and texts that the local notifications and the alerts share.
pub mod notice {
    use crate::{Comment, CommentKind, Status, Task};

    pub const PLAN_NOT_MERGED: (&str, &str) = ("A plan did not merge", "Open its page to see the reason");
    pub const LIMIT_TITLE: &str = "An agent is at its usage limit";

    /// The reason a card waits for the user.
    pub fn waiting_title(t: &Task) -> String {
        match t.status {
            Status::AwaitingHuman => format!("{} asks you", t.reference),
            Status::Review => format!("{} is ready for review", t.reference),
            _ => format!("{} is {}", t.reference, t.status.label()),
        }
    }

    /// The first question of the last questions of a card, or `fallback`.
    pub fn question_text(comments: &[Comment], fallback: &str) -> String {
        let q = comments.iter().rev().find(|c| c.kind == CommentKind::Question);
        match q.and_then(|c| c.questions.first()) {
            Some(q) if q.header.is_empty() => q.question.clone(),
            Some(q) => format!("{}: {}", q.header, q.question),
            None => fallback.to_string(),
        }
    }

    pub fn not_merged_title(reference: &str) -> String {
        format!("{reference} did not merge")
    }

    pub fn failed_title(agent: &str, reference: &str) -> String {
        format!("{agent} failed on {reference}")
    }

    pub fn stopped_title(reference: &str) -> String {
        format!("{reference} stopped")
    }

    pub fn stopped_body(title: &str, reason: &str) -> String {
        format!("{title}: {reason}")
    }

    pub const TEST_TITLE: &str = "Kartaro";
    pub const TEST_TEXT: &str = "This is a test alert.";
    pub const PERMISSION_TEXT: &str = "Waits for your permission";
    pub const MESSAGE_TEXT: &str = "Waits for your message";

    /// The name of a conversation of a card, a plan or a schedule.
    pub fn talk_title(agent: &str, card: Option<&str>, project: Option<&str>, plan: bool) -> String {
        match (card, project) {
            (Some(card), _) => format!("{agent} {card}"),
            (None, Some(project)) if plan => format!("{agent} plan {project}"),
            (None, Some(project)) => format!("{agent} {project}"),
            _ => agent.to_string(),
        }
    }

    /// `true` when the end of a turn on a card with this status waits for a message of the human. A
    /// question and a review of the card have their own notices.
    pub fn card_waits_for_message(status: Status) -> bool {
        !matches!(status, Status::AwaitingHuman | Status::Review | Status::Done | Status::Archived)
    }

    pub fn plan_ready(project: &str, cards: usize) -> (String, String) {
        (format!("The plan for {project} is ready"), format!("{cards} cards to review"))
    }

    pub fn plan_failed_title(project: &str) -> String {
        format!("The planning for {project} failed")
    }

    pub fn schedule_failed_title(name: &str) -> String {
        format!("The schedule {name} failed")
    }

    pub fn budget_title(project: &str) -> String {
        format!("{project} reached its budget of today")
    }
}

/// Runs `command` in the data folder `dir`, with the alert in `KARTARO_ALERT_*` variables. The text
/// of the alert is never a part of the command. The error has no part of the command or of its
/// output, because they can have tokens.
pub fn send(dir: &Path, command: &str, alert: &Alert) -> Result<(), String> {
    send_within(dir, command, alert, TIMEOUT)
}

fn send_within(dir: &Path, command: &str, alert: &Alert, timeout: Duration) -> Result<(), String> {
    let title = clean(&alert.title);
    let body = clean(&alert.body);
    let text = clean(&format!("{title}\n{body}"));
    let escaped = text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let slack = serde_json::json!({ "text": escaped }).to_string();
    let project = clean(&alert.project);
    let card = clean(alert.card.as_deref().unwrap_or_default());
    let env: [(&str, &OsStr); 7] = [
        ("KARTARO_ALERT_KIND", alert.kind.as_str().as_ref()),
        ("KARTARO_ALERT_PROJECT", project.as_ref()),
        ("KARTARO_ALERT_CARD", card.as_ref()),
        ("KARTARO_ALERT_TITLE", title.as_ref()),
        ("KARTARO_ALERT_BODY", body.as_ref()),
        ("KARTARO_ALERT_TEXT", text.as_ref()),
        ("KARTARO_ALERT_SLACK", slack.as_ref()),
    ];
    let error = match check::run_with(dir, command, &env, None, timeout, || false) {
        Some(outcome) if outcome.passed => return Ok(()),
        Some(outcome) if outcome.timed_out => "timed out".to_string(),
        Some(check::CheckOutcome { exit: Some(code), .. }) => format!("exit code {code}"),
        // A signal ended the command, or it did not start.
        _ => "no exit code".to_string(),
    };
    journal::warn("alert", &card, &error);
    Err(error)
}

/// A variable cannot have a NUL.
pub(crate) fn clean(value: &str) -> String {
    value.chars().filter(|c| *c != '\0').take(MAX_CHARS).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alert(title: &str, body: &str) -> Alert {
        Alert {
            kind: AlertKind::Question,
            project: "api".into(),
            card: Some("api#12".into()),
            title: title.into(),
            body: body.into(),
        }
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("kartaro-alert-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn read(dir: &Path, name: &str) -> String {
        std::fs::read_to_string(dir.join(name)).unwrap()
    }

    #[test]
    fn the_command_gets_the_text_as_it_is() {
        let dir = temp_dir("vars");
        let command = r#"for v in KIND PROJECT CARD TITLE BODY TEXT SLACK; do eval "printf '%s' \"\$KARTARO_ALERT_$v\"" > $v; done"#;
        let title = r#"@file "a" 'b' $(touch bad) `touch bad`"#;
        send(&dir, command, &alert(title, "<one> & two\nthree\0")).unwrap();
        let body = "<one> & two\nthree";
        assert_eq!(read(&dir, "KIND"), "question");
        assert_eq!(read(&dir, "PROJECT"), "api");
        assert_eq!(read(&dir, "CARD"), "api#12");
        assert_eq!(read(&dir, "TITLE"), title);
        assert_eq!(read(&dir, "BODY"), body);
        assert_eq!(read(&dir, "TEXT"), format!("{title}\n{body}"));
        let slack: serde_json::Value = serde_json::from_str(&read(&dir, "SLACK")).unwrap();
        assert_eq!(slack["text"], format!("{title}\n&lt;one&gt; &amp; two\nthree"));
        assert!(!&dir.join("bad").exists());
    }

    #[test]
    fn a_long_text_is_cut() {
        let dir = temp_dir("long");
        send(&dir, r#"printf '%s' "$KARTARO_ALERT_TEXT" > TEXT"#, &alert("t", &"é".repeat(2000))).unwrap();
        assert_eq!(read(&dir, "TEXT").chars().count(), MAX_CHARS);
    }

    #[test]
    fn a_failure_does_not_show_the_command_or_its_output() {
        let dir = temp_dir("failure");
        let error = send(&dir, "echo secret-token; exit 7", &alert("t", "b")).unwrap_err();
        assert_eq!(error, "exit code 7");
    }

    #[test]
    fn the_time_limit_ends_the_command() {
        let dir = temp_dir("timeout");
        let limit = Duration::from_millis(200);
        let error = send_within(&dir, "sleep 20", &alert("t", "b"), limit).unwrap_err();
        assert_eq!(error, "timed out");
    }

    #[test]
    fn a_template_with_an_unfilled_part_is_found() {
        assert_eq!(unfilled_placeholder(TEMPLATES[0].1), Some("<topic>"));
        assert_eq!(unfilled_placeholder(TEMPLATES[1].1), Some("<chat id>"));
        assert_eq!(unfilled_placeholder(TEMPLATES[2].1), Some("<webhook url>"));
        assert_eq!(unfilled_placeholder("sort <in >out"), None);
    }
}
