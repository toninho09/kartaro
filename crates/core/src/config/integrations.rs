//! The `[integrations]` section: the services that get the external alerts (P-116). Their secrets are
//! not here: see `secrets.rs`.
//! Doc: docs/architecture/config.md

use serde::{Deserialize, Serialize};

use super::{AlertKind, Config};
use crate::secrets::{Secret, Secrets};

/// A place that gets the external alerts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Destination {
    /// The shell command of `[alerts]`.
    Command,
    Telegram,
    Slack,
    Ntfy,
}

impl Destination {
    pub const ALL: [Self; 4] = [Self::Command, Self::Telegram, Self::Slack, Self::Ntfy];

    /// The name in the database and in `config.toml`. It does not change.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Command => "command",
            Self::Telegram => "telegram",
            Self::Slack => "slack",
            Self::Ntfy => "ntfy",
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct IntegrationsConfig {
    pub telegram: TelegramConfig,
    pub slack: SlackConfig,
    pub ntfy: NtfyConfig,
}

impl IntegrationsConfig {
    pub(super) fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TelegramConfig {
    pub enabled: bool,
    /// The events that send nothing to this destination.
    pub muted: Vec<AlertKind>,
    pub chat_id: String,
    /// Only to show the chat to the user.
    pub chat_name: String,
    /// The user name of the bot, without `@`. Only to show it to the user.
    pub bot_name: String,
}

/// How Kartaro sends to Slack.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlackMode {
    /// An incoming webhook, which has its channel.
    #[default]
    Webhook,
    /// A bot token, and the channel of `channel_id`.
    Bot,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SlackConfig {
    pub enabled: bool,
    /// The events that send nothing to this destination.
    pub muted: Vec<AlertKind>,
    pub mode: SlackMode,
    /// Only for `SlackMode::Bot`.
    pub channel_id: String,
    /// Only to show the channel to the user.
    pub channel_name: String,
    /// Only to show the workspace to the user, for `SlackMode::Bot`.
    pub workspace: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NtfyConfig {
    pub enabled: bool,
    /// The events that send nothing to this destination.
    pub muted: Vec<AlertKind>,
    pub server: String,
}

impl Default for NtfyConfig {
    fn default() -> Self {
        Self { enabled: false, muted: Vec::new(), server: "https://ntfy.sh".into() }
    }
}

impl Config {
    /// `true` when the destination has all that a send needs, also when it is off. A chat or channel name
    /// is not necessary, and the ntfy token is optional, because a public topic has none.
    pub fn is_connected(&self, secrets: &Secrets, destination: Destination) -> bool {
        let filled = |text: &str| !text.trim().is_empty();
        let has = |secret| secrets.get(secret).is_some();
        let IntegrationsConfig { telegram, slack, ntfy } = &self.integrations;
        match destination {
            Destination::Command => filled(&self.alerts.command),
            Destination::Telegram => filled(&telegram.chat_id) && has(Secret::TelegramToken),
            Destination::Slack => match slack.mode {
                SlackMode::Webhook => has(Secret::SlackWebhook),
                SlackMode::Bot => filled(&slack.channel_id) && has(Secret::SlackBotToken),
            },
            Destination::Ntfy => filled(&ntfy.server) && has(Secret::NtfyTopic),
        }
    }

    /// The switch of the destination.
    pub fn is_on(&self, destination: Destination) -> bool {
        match destination {
            Destination::Command => !self.alerts.command_off,
            Destination::Telegram => self.integrations.telegram.enabled,
            Destination::Slack => self.integrations.slack.enabled,
            Destination::Ntfy => self.integrations.ntfy.enabled,
        }
    }

    /// The destinations that are ready: on and connected. With a `kind`, only the ones that get this event.
    pub fn ready_destinations(&self, secrets: &Secrets, kind: Option<AlertKind>) -> Vec<Destination> {
        let muted = |destination| match destination {
            Destination::Command => &self.alerts.muted,
            Destination::Telegram => &self.integrations.telegram.muted,
            Destination::Slack => &self.integrations.slack.muted,
            Destination::Ntfy => &self.integrations.ntfy.muted,
        };
        let ready = |destination: &Destination| {
            let destination = *destination;
            self.is_on(destination)
                && self.is_connected(secrets, destination)
                && kind.is_none_or(|kind| !muted(destination).contains(&kind))
        };
        Destination::ALL.into_iter().filter(ready).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_ON: &str = r#"
[alerts]
command = "true"
muted = ["review"]

[integrations.telegram]
enabled = true
chat_id = "-100"
chat_name = "Team"
muted = ["question"]

[integrations.slack]
enabled = true
mode = "bot"
channel_id = "C1"
channel_name = "board"

[integrations.ntfy]
enabled = true
"#;

    fn secrets(all: &[Secret]) -> Secrets {
        let mut secrets = Secrets::default();
        for secret in all {
            secrets.put(*secret, "value");
        }
        secrets
    }

    #[test]
    fn the_defaults_are_off_and_stay_out_of_the_file() {
        let cfg = Config::default();
        let IntegrationsConfig { telegram, slack, ntfy } = &cfg.integrations;
        assert!(!telegram.enabled && !slack.enabled && !ntfy.enabled);
        assert!(telegram.muted.is_empty() && slack.muted.is_empty() && ntfy.muted.is_empty());
        assert_eq!((slack.mode, ntfy.server.as_str()), (SlackMode::Webhook, "https://ntfy.sh"));
        assert!(!toml::to_string(&cfg).unwrap().contains("integrations"));
        assert!(cfg.ready_destinations(&secrets(&Secret::ALL), None).is_empty());
    }

    #[test]
    fn an_old_file_keeps_its_command() {
        let cfg: Config = toml::from_str("[alerts]\ncommand = \"true\"\nmuted = [\"review\"]\n").unwrap();
        assert_eq!(cfg.integrations, IntegrationsConfig::default());
        let none = Secrets::default();
        assert_eq!(cfg.ready_destinations(&none, Some(AlertKind::Question)), [Destination::Command]);
        assert!(cfg.ready_destinations(&none, Some(AlertKind::Review)).is_empty());
    }

    #[test]
    fn the_section_goes_to_the_file_and_back() {
        let cfg: Config = toml::from_str(ALL_ON).unwrap();
        let again: Config = toml::from_str(&toml::to_string(&cfg).unwrap()).unwrap();
        assert_eq!(again.integrations, cfg.integrations);
        assert_eq!(cfg.integrations.slack.mode, SlackMode::Bot);
    }

    #[test]
    fn each_destination_has_its_own_events() {
        use Destination::{Command, Ntfy, Slack, Telegram};
        let cfg: Config = toml::from_str(ALL_ON).unwrap();
        let all = secrets(&Secret::ALL);
        assert_eq!(cfg.ready_destinations(&all, None), Destination::ALL);
        assert_eq!(cfg.ready_destinations(&all, Some(AlertKind::Question)), [Command, Slack, Ntfy]);
        assert_eq!(cfg.ready_destinations(&all, Some(AlertKind::Review)), [Telegram, Slack, Ntfy]);
    }

    #[test]
    fn a_destination_without_a_field_or_a_secret_is_not_ready() {
        use Destination::{Command, Ntfy, Slack, Telegram};
        let mut cfg: Config = toml::from_str(ALL_ON).unwrap();
        assert_eq!(cfg.ready_destinations(&Secrets::default(), None), [Command]);
        let tokens = secrets(&[Secret::TelegramToken, Secret::SlackBotToken, Secret::NtfyTopic]);
        assert_eq!(cfg.ready_destinations(&tokens, None), [Command, Telegram, Slack, Ntfy]);
        cfg.integrations.telegram.chat_id.clear();
        cfg.integrations.slack.channel_id.clear();
        cfg.integrations.ntfy.server.clear();
        assert_eq!(cfg.ready_destinations(&tokens, None), [Command]);
        cfg.integrations.slack.mode = SlackMode::Webhook;
        assert_eq!(cfg.ready_destinations(&tokens, None), [Command]);
        assert_eq!(cfg.ready_destinations(&secrets(&[Secret::SlackWebhook]), None), [Command, Slack]);
    }

    #[test]
    fn a_command_that_is_off_stays_connected() {
        let cfg: Config = toml::from_str("[alerts]\ncommand = \"true\"\ncommand_off = true\n").unwrap();
        let none = Secrets::default();
        assert!(cfg.is_connected(&none, Destination::Command) && !cfg.is_on(Destination::Command));
        assert!(cfg.ready_destinations(&none, None).is_empty());
        assert!(!cfg.alerts.sends(AlertKind::Question));
    }

    #[test]
    fn the_names_are_stable() {
        for destination in Destination::ALL {
            assert_eq!(serde_json::to_value(destination).unwrap(), destination.as_str());
        }
    }
}
