//! The page "Integrations" (P-108, G-180 to G-183): the texts, and the steps to connect a destination of the alerts.
//! Kartaro saves a connection only after its test works.

use std::path::Path;

use kartaro_core::config::{
    ALERT_DELAY_MINUTES, AlertKind, AlertWhen, Config, Destination, IntegrationsConfig, NtfyConfig, SlackConfig,
    SlackMode, TelegramConfig,
};
use kartaro_core::forge::{CliLogin, ForgeKind};
use kartaro_core::integrations::ntfy::Ntfy;
use kartaro_core::integrations::slack::{self, Channel, Webhook};
use kartaro_core::integrations::telegram::{self, Chat};
use kartaro_core::secrets::{self, Secret, Secrets};
use kartaro_core::{DestinationState, Error, LastDelivery, age};

use crate::plans::Tone;

pub const SERVICE_WARNING: &str = "An alert has the title and the question of the card. They go through the service \
    that you choose. The board, \"kartaro work\" or \"kartaro serve\" must run.";
pub const COMMAND_HELP: &str = "The command gets the title and the text of each alert. The command and its tokens \
    stay as plain text in config.toml.";
pub const EVENTS_NOTE: &str = "These switches are only for the alerts of this destination. The notifications do not \
    change them, and they do not change the notifications.";
pub const DELAY_NOTE: &str = "The time with no action before the alert goes out.";
pub const GIT_NOTE: &str =
    "Kartaro saves no token of these. The repository is in the settings of each project, page Git server.";
pub const TELEGRAM_HELP: &str = "Make a bot with @BotFather in Telegram, then put its token here.";
pub const WEBHOOK_HELP: &str = "In api.slack.com/apps, make an app, turn on \"Incoming Webhooks\", add a webhook for a \
    channel and put its address here.";
pub const BOT_HELP: &str = "In api.slack.com/apps, make an app with these bot scopes, install it and put the \
    \"Bot User OAuth Token\" here. The scope groups:read is only for private channels.";
pub const TOPIC_HELP: &str = "On a public server, each person who knows the topic can read the alerts. Subscribe to \
    the same topic in the ntfy app of the phone.";
pub const TOKEN_HELP: &str = "Optional: only for a server or a topic that asks for one.";
pub const HTTP_WARNING: &str = "With http://, the topic, the token and the alerts go with no encryption.";

/// When the alerts go out.
pub const WHEN: [(AlertWhen, &str); 3] = [
    (AlertWhen::Always, "Always"),
    (AlertWhen::BoardClosed, "Only when the board is closed"),
    (AlertWhen::Unanswered, "When nobody acts"),
];

/// The two ways to connect Slack: the label and its hint.
pub const WAYS: [(SlackMode, &str, &str); 2] = [
    (SlackMode::Webhook, "Webhook (recommended)", "One fixed channel."),
    (SlackMode::Bot, "Bot", "You choose the channel."),
];

pub fn name(destination: Destination) -> &'static str {
    match destination {
        Destination::Command => "Custom command",
        Destination::Telegram => "Telegram",
        Destination::Slack => "Slack",
        Destination::Ntfy => "ntfy",
    }
}

pub fn state_text(state: DestinationState) -> (&'static str, Tone) {
    match state {
        DestinationState::NotConnected => ("Not connected", Tone::Muted),
        DestinationState::Off => ("Off", Tone::Muted),
        DestinationState::On => ("On", Tone::Good),
        DestinationState::Error => ("Error", Tone::Danger),
    }
}

/// The last send of a destination, and `true` when it failed.
pub fn last_text(last: &[LastDelivery], destination: Destination, now: i64) -> Option<(String, bool)> {
    let d = last.iter().find(|d| d.destination == destination)?;
    let age = age(d.at, now);
    Some(match &d.error {
        None => (format!("Last send: {age} ago"), false),
        Some(error) => (format!("Last send failed {age} ago: {error}"), true),
    })
}

pub fn login_text(kind: ForgeKind, login: &CliLogin) -> String {
    match login {
        CliLogin::NotInstalled => format!("{} is not installed", kind.bin()),
        CliLogin::NoLogin => "No login".to_string(),
        CliLogin::Unknown => format!("{} did not answer", kind.bin()),
        CliLogin::LoggedIn(accounts) => {
            let all: Vec<_> = accounts.iter().map(|(user, host)| format!("{user} on {host}")).collect();
            format!("Logged in: {}", all.join(", "))
        }
    }
}

/// What a connected destination shows. It never has a secret: the topic of ntfy is one.
pub fn connected_text(config: &Config, secrets: &Secrets, destination: Destination) -> String {
    let all = &config.integrations;
    let one_of = |name: &str, id: &str| if name.is_empty() { id.to_string() } else { name.to_string() };
    match destination {
        Destination::Command => config.alerts.command.clone(),
        Destination::Telegram => {
            let chat = one_of(&all.telegram.chat_name, &all.telegram.chat_id);
            match all.telegram.bot_name.as_str() {
                "" => format!("Chat: {chat}"),
                bot => format!("Bot @{bot} · Chat: {chat}"),
            }
        }
        Destination::Slack => {
            let channel = one_of(&all.slack.channel_name, &all.slack.channel_id);
            match all.slack.mode {
                SlackMode::Webhook => "Connected with a webhook".to_string(),
                SlackMode::Bot if all.slack.workspace.is_empty() => format!("Connected with a bot · #{channel}"),
                SlackMode::Bot => format!("Connected with a bot · {} · #{channel}", all.slack.workspace),
            }
        }
        Destination::Ntfy => {
            let token = if secrets.get(Secret::NtfyToken).is_some() { " with an access token" } else { "" };
            format!("Connected to {}{token}", all.ntfy.server)
        }
    }
}

/// What "Disconnect" deletes.
pub fn disconnect_text(destination: Destination) -> &'static str {
    match destination {
        Destination::Command => "The command goes away.",
        Destination::Telegram => "This deletes the token of the bot from this computer.",
        Destination::Slack => "This deletes the secret of Slack from this computer.",
        Destination::Ntfy => "This deletes the topic and the token of ntfy from this computer.",
    }
}

pub fn channel_label(channel: &Channel) -> String {
    format!("#{}{}", channel.name, if channel.private { " (private)" } else { "" })
}

/// `true` when the address of the server has no encryption.
pub fn unencrypted(server: &str) -> bool {
    server.trim().starts_with("http://")
}

/// The minutes of "When nobody acts" that the human typed.
pub fn delay(text: &str) -> Result<u32, Error> {
    let minutes = text.trim().parse::<u32>().ok().filter(|m| ALERT_DELAY_MINUTES.contains(m));
    let (min, max) = (ALERT_DELAY_MINUTES.start(), ALERT_DELAY_MINUTES.end());
    minutes.ok_or_else(|| Error::Invalid(format!("the wait must be {min} to {max} minutes")))
}

/// The events that a destination does not get.
pub fn muted(config: &Config, destination: Destination) -> &[AlertKind] {
    match destination {
        Destination::Command => &config.alerts.muted,
        Destination::Telegram => &config.integrations.telegram.muted,
        Destination::Slack => &config.integrations.slack.muted,
        Destination::Ntfy => &config.integrations.ntfy.muted,
    }
}

pub fn set_kind(config: &mut Config, destination: Destination, kind: AlertKind, on: bool) {
    let muted = match destination {
        Destination::Command => &mut config.alerts.muted,
        Destination::Telegram => &mut config.integrations.telegram.muted,
        Destination::Slack => &mut config.integrations.slack.muted,
        Destination::Ntfy => &mut config.integrations.ntfy.muted,
    };
    muted.retain(|k| *k != kind);
    if !on {
        muted.push(kind);
    }
}

pub fn set_on(config: &mut Config, destination: Destination, on: bool) {
    match destination {
        Destination::Command => config.alerts.command_off = !on,
        Destination::Telegram => config.integrations.telegram.enabled = on,
        Destination::Slack => config.integrations.slack.enabled = on,
        Destination::Ntfy => config.integrations.ntfy.enabled = on,
    }
}

/// The addresses of the services. A test gives its own server.
#[derive(Clone)]
pub struct Services {
    pub telegram: String,
    pub slack: String,
    pub webhooks: String,
}

impl Default for Services {
    fn default() -> Self {
        Self { telegram: telegram::API.into(), slack: slack::API.into(), webhooks: slack::WEBHOOKS.into() }
    }
}

fn failed(e: impl std::fmt::Display) -> Error {
    Error::Invalid(e.to_string())
}

/// A bot token that Slack accepted, with its channels. The token is not saved before the test of a channel works.
#[derive(Clone)]
pub struct SlackBot {
    pub token: String,
    pub workspace: String,
    pub channels: Vec<Channel>,
}

impl SlackBot {
    /// Checks the token and reads the channels. It waits for the network.
    pub fn read(services: &Services, token: String) -> Result<Self, Error> {
        let bot = slack::Bot::new(&services.slack, &token).map_err(failed)?;
        Ok(Self { workspace: bot.workspace().map_err(failed)?, channels: bot.channels().map_err(failed)?, token })
    }

    pub fn connection(self, channel: Channel) -> Connection {
        Connection::SlackBot { token: self.token, workspace: self.workspace, channel }
    }
}

/// What a destination needs to send. It has secrets, so it has no `Debug`.
#[derive(Clone)]
pub enum Connection {
    Telegram { token: String, bot: String, chat: Chat },
    SlackWebhook { url: String },
    SlackBot { token: String, workspace: String, channel: Channel },
    Ntfy { server: String, topic: String, token: String },
}

impl Connection {
    /// `server` empty = the public server of ntfy.
    pub fn ntfy(server: &str, topic: &str, token: &str) -> Self {
        let server = server.trim().trim_end_matches('/');
        let server = if server.is_empty() { NtfyConfig::default().server } else { server.to_string() };
        Self::Ntfy { server, topic: topic.trim().into(), token: token.trim().into() }
    }

    /// The saved connection, for "Send a test".
    pub fn saved(config: &Config, secrets: &Secrets, destination: Destination) -> Option<Self> {
        if !config.is_connected(secrets, destination) {
            return None;
        }
        let secret = |secret| secrets.get(secret).unwrap_or_default().to_string();
        let IntegrationsConfig { telegram, slack, ntfy } = &config.integrations;
        Some(match destination {
            Destination::Command => return None,
            Destination::Telegram => Self::Telegram {
                token: secret(Secret::TelegramToken),
                bot: telegram.bot_name.clone(),
                chat: Chat { id: telegram.chat_id.clone(), name: telegram.chat_name.clone() },
            },
            Destination::Slack => match slack.mode {
                SlackMode::Webhook => Self::SlackWebhook { url: secret(Secret::SlackWebhook) },
                SlackMode::Bot => Self::SlackBot {
                    token: secret(Secret::SlackBotToken),
                    workspace: slack.workspace.clone(),
                    channel: Channel { id: slack.channel_id.clone(), name: slack.channel_name.clone(), private: false },
                },
            },
            Destination::Ntfy => Self::Ntfy {
                server: ntfy.server.clone(),
                topic: secret(Secret::NtfyTopic),
                token: secret(Secret::NtfyToken),
            },
        })
    }

    pub fn destination(&self) -> Destination {
        match self {
            Self::Telegram { .. } => Destination::Telegram,
            Self::SlackWebhook { .. } | Self::SlackBot { .. } => Destination::Slack,
            Self::Ntfy { .. } => Destination::Ntfy,
        }
    }

    /// Sends a test alert. It waits for the network.
    pub fn test(&self, services: &Services) -> Result<(), Error> {
        match self {
            Self::Telegram { token, chat, .. } => {
                let bot = telegram::Bot::new(&services.telegram, token).map_err(failed)?;
                bot.send_test(&chat.id).map_err(failed)
            }
            Self::SlackWebhook { url } => {
                Webhook::new(&services.webhooks, url).and_then(|hook| hook.send_test()).map_err(failed)
            }
            Self::SlackBot { token, channel, .. } => {
                let bot = slack::Bot::new(&services.slack, token).map_err(failed)?;
                bot.send_test(&channel.id).map_err(failed)
            }
            Self::Ntfy { server, topic, token } => {
                Ntfy::new(server, topic, Some(token)).and_then(|ntfy| ntfy.send_test()).map_err(failed)
            }
        }
    }

    /// Saves the secrets in the data folder `dir` and the rest in `config`. The destination is on, and its events
    /// stay.
    pub fn save(self, dir: &Path, config: &mut Config) -> Result<(), Error> {
        let all = &mut config.integrations;
        match self {
            Self::Telegram { token, bot, chat } => {
                secrets::set(dir, Secret::TelegramToken, &token)?;
                let muted = std::mem::take(&mut all.telegram.muted);
                all.telegram =
                    TelegramConfig { enabled: true, muted, chat_id: chat.id, chat_name: chat.name, bot_name: bot };
            }
            // The secret of the other way goes away only now.
            Self::SlackWebhook { url } => {
                secrets::set(dir, Secret::SlackWebhook, &url)?;
                secrets::remove(dir, Secret::SlackBotToken)?;
                let muted = std::mem::take(&mut all.slack.muted);
                all.slack = SlackConfig { enabled: true, muted, mode: SlackMode::Webhook, ..Default::default() };
            }
            Self::SlackBot { token, workspace, channel } => {
                secrets::set(dir, Secret::SlackBotToken, &token)?;
                secrets::remove(dir, Secret::SlackWebhook)?;
                let muted = std::mem::take(&mut all.slack.muted);
                all.slack = SlackConfig {
                    enabled: true,
                    muted,
                    mode: SlackMode::Bot,
                    channel_id: channel.id,
                    channel_name: channel.name,
                    workspace,
                };
            }
            Self::Ntfy { server, topic, token } => {
                // An empty token removes the one of an old connection.
                secrets::set(dir, Secret::NtfyToken, &token)?;
                secrets::set(dir, Secret::NtfyTopic, &topic)?;
                let muted = std::mem::take(&mut all.ntfy.muted);
                all.ntfy = NtfyConfig { enabled: true, muted, server };
            }
        }
        Ok(())
    }
}

/// Deletes the secrets of a destination and its settings. The choice of its events stays.
pub fn disconnect(dir: &Path, config: &mut Config, destination: Destination) -> Result<(), Error> {
    let all = &mut config.integrations;
    match destination {
        Destination::Command => config.alerts.command.clear(),
        Destination::Telegram => {
            secrets::remove(dir, Secret::TelegramToken)?;
            all.telegram = TelegramConfig { muted: std::mem::take(&mut all.telegram.muted), ..Default::default() };
        }
        Destination::Slack => {
            secrets::remove(dir, Secret::SlackWebhook)?;
            secrets::remove(dir, Secret::SlackBotToken)?;
            all.slack = SlackConfig { muted: std::mem::take(&mut all.slack.muted), ..Default::default() };
        }
        Destination::Ntfy => {
            secrets::remove(dir, Secret::NtfyTopic)?;
            secrets::remove(dir, Secret::NtfyToken)?;
            all.ntfy = NtfyConfig { muted: std::mem::take(&mut all.ntfy.muted), ..Default::default() };
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("kartaro-integrations-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_new_way_of_slack_removes_the_secret_of_the_other_one_and_keeps_the_events() {
        let dir = folder("slack");
        let mut config = Config::default();
        set_kind(&mut config, Destination::Slack, AlertKind::Review, false);
        let hook = Connection::SlackWebhook { url: "https://hooks.slack.com/services/a/b/c".into() };
        assert_eq!(hook.destination(), Destination::Slack);
        hook.save(&dir, &mut config).unwrap();
        let channel = Channel { id: "C1".into(), name: "alerts".into(), private: true };
        assert_eq!(channel_label(&channel), "#alerts (private)");
        let bot = SlackBot { token: "xoxb-1".into(), workspace: "Acme".into(), channels: vec![channel.clone()] };
        bot.connection(channel).save(&dir, &mut config).unwrap();
        let read = || secrets::read(&dir).unwrap();
        assert!(read().get(Secret::SlackWebhook).is_none());
        assert_eq!(connected_text(&config, &read(), Destination::Slack), "Connected with a bot · Acme · #alerts");
        assert_eq!(muted(&config, Destination::Slack), [AlertKind::Review]);
        assert!(Connection::saved(&config, &read(), Destination::Slack).is_some());

        disconnect(&dir, &mut config, Destination::Slack).unwrap();
        assert!(Connection::saved(&config, &read(), Destination::Slack).is_none());
        assert_eq!(muted(&config, Destination::Slack), [AlertKind::Review]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn ntfy_and_telegram_keep_their_secrets_out_of_the_texts() {
        let dir = folder("ntfy");
        let mut config = Config::default();
        Connection::ntfy(" ", "my-topic", " tk_1 ").save(&dir, &mut config).unwrap();
        let chat = Chat { id: "42".into(), name: "Ana".into() };
        let telegram = Connection::Telegram { token: "1:abc".into(), bot: "kartaro_bot".into(), chat };
        telegram.save(&dir, &mut config).unwrap();
        let read = || secrets::read(&dir).unwrap();
        let text = |destination| connected_text(&config, &read(), destination);
        assert_eq!(text(Destination::Ntfy), "Connected to https://ntfy.sh with an access token");
        assert_eq!(text(Destination::Telegram), "Bot @kartaro_bot · Chat: Ana");
        for destination in [Destination::Ntfy, Destination::Telegram] {
            assert_eq!(Connection::saved(&config, &read(), destination).unwrap().destination(), destination);
            set_on(&mut config, destination, false);
            assert!(!config.is_on(destination));
            disconnect(&dir, &mut config, destination).unwrap();
            assert!(!config.is_connected(&read(), destination));
            assert!(!disconnect_text(destination).is_empty());
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_texts_of_a_destination() {
        let last = [
            LastDelivery { destination: Destination::Ntfy, at: 0, error: None },
            LastDelivery { destination: Destination::Slack, at: 0, error: Some("no answer".into()) },
        ];
        assert_eq!(last_text(&last, Destination::Ntfy, 60), Some(("Last send: 1m ago".into(), false)));
        assert_eq!(last_text(&last, Destination::Slack, 60), Some(("Last send failed 1m ago: no answer".into(), true)));
        assert_eq!(last_text(&last, Destination::Telegram, 60), None);
        assert_eq!(state_text(DestinationState::Error), ("Error", Tone::Danger));
        assert!(unencrypted(" http://ntfy.lan") && !unencrypted("https://ntfy.sh") && !unencrypted(""));
        assert_eq!(delay(" 5 ").unwrap(), 5);
        assert_eq!(delay("0").unwrap_err().to_string(), "the wait must be 1 to 1440 minutes");
        let login = CliLogin::LoggedIn(vec![("ana".into(), "github.com".into())]);
        assert_eq!(login_text(ForgeKind::GitHub, &login), "Logged in: ana on github.com");
        assert_eq!(login_text(ForgeKind::GitLab, &CliLogin::NotInstalled), "glab is not installed");
    }
}
