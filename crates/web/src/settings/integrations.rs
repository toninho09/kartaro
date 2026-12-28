//! The page "Integrations" of the settings (P-108, G-180 to G-183): the alerts that go out of Kartaro, and the
//! logins of the git servers.
//!
//! A secret comes from the browser one time and never goes back to it. Kartaro saves a connection only after its test
//! works. The custom command only shows, because it runs on the computer.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::extract::{Form, Query, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Extension, Router};
use kartaro_app::integrations::{self as texts, Connection, SlackBot, WAYS, WHEN};
use kartaro_core::config::{AlertKind, AlertWhen, Config, Destination, SlackMode};
use kartaro_core::forge::{CliLogin, ForgeKind};
use kartaro_core::integrations::slack::SCOPES;
use kartaro_core::integrations::telegram::{Bot, Link, TelegramError};
use kartaro_core::secrets::{self, Secret, Secrets};
use kartaro_core::{DestinationState, Error, LastDelivery};
use maud::{Html, html};
use serde::Deserialize;
use serde_json::json;

use super::{Setting, Who, choices, group, is_on, pick, row, switch, word};
use crate::actions::{Reply, answer, change};
use crate::layer::confirm;
use crate::plans::tone_class;
use crate::pool::lock;
use crate::shell::Page;
use crate::ui::icon;
use crate::{App, Browser, Shared, address, jobs, page};

/// The job that waits for the message of the human to the bot of Telegram.
const TELEGRAM: &str = "telegram";

/// The connections that are not ready. They stay only in the memory of the server.
#[derive(Default)]
pub(crate) struct Connecting {
    /// The link that the human opens in Telegram.
    telegram: Mutex<Option<Link>>,
    /// A token of Slack that works. The human selects its channel.
    slack: Mutex<Option<SlackBot>>,
    /// The logins of `gh` and `glab`, after the human asked for them.
    logins: Mutex<HashMap<ForgeKind, CliLogin>>,
}

pub(super) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/do/alert-test", post(test))
        .route("/do/telegram", post(connect_telegram))
        .route("/do/slack-webhook", post(connect_webhook))
        .route("/do/slack-token", post(read_channels))
        .route("/do/slack-channel", post(connect_bot))
        .route("/do/slack-cancel", post(cancel_slack))
        .route("/do/ntfy", post(connect_ntfy))
        .route("/do/disconnect", post(disconnect))
        .route("/do/git-logins", post(read_logins))
        .route("/layer/disconnect", get(ask_disconnect))
}

pub(super) fn content(page: &Page, app: &App) -> Result<Html, Error> {
    let config = page.config;
    let secrets = secrets::read(&app.home)?;
    let last = page.svc.last_deliveries()?;
    let when = WHEN.map(|(value, label)| (word(value), label.to_string(), config.alerts.when == value));
    let one = |destination, form: Html| destination_row(page, &secrets, &last, destination, &form);
    Ok(html! {
        (group("bell", "External alerts", &html! {
            p.muted.small { (texts::SERVICE_WARNING) }
            (row("Send", "", &choices("Send", "alert-when", when)))
            @if config.alerts.when == AlertWhen::Unanswered {
                form.setting id="set-alert-delay" data-post="/do/setting" {
                    div.about { label for="alert-delay" { strong { "Wait" } } p.muted.small { (texts::DELAY_NOTE) } }
                    div.control {
                        input type="hidden" name="field" value="alert-delay";
                        input.number #alert-delay type="number" name="text" min="1" max="1440" value=(config.alerts.delay().as_secs() / 60) data-draft="setting-alert-delay";
                        span.muted { "min" }
                        button.button { "Save" }
                    }
                }
            }
        }))
        (group("send", "Destinations", &html! {
            (one(Destination::Telegram, telegram(app)))
            (one(Destination::Slack, slack(app, config, &secrets)))
            (one(Destination::Ntfy, ntfy(config)))
            (one(Destination::Command, command(config)))
        }))
        (group("server", "Git servers", &logins(app)))
    })
}

/// A field for a secret. It has no draft, so the browser does not keep its text.
fn secret(id: &str, name: &str, label: &str, hint: &str) -> Html {
    html! {
        input id=(id) type="password" name=(name) aria-label=(label) placeholder=(hint) autocomplete="off" spellcheck="false" required;
    }
}

fn destination_row(
    page: &Page,
    secrets: &Secrets,
    last: &[LastDelivery],
    destination: Destination,
    form: &Html,
) -> Html {
    let (config, name, key) = (page.config, texts::name(destination), destination.as_str());
    let state = config.destination_state(secrets, destination, last);
    let connected = state != DestinationState::NotConnected;
    let (label, tone) = texts::state_text(state);
    let muted = texts::muted(config, destination);
    let is_command = destination == Destination::Command;
    html! {
        div.setting.wide.destination id={ "destination-" (key) } {
            div.line {
                strong { (name) }
                span class={ "tone small " (tone_class(tone)) } { (label) }
                span.space {}
                @if connected && !is_command {
                    (switch(&format!("Alerts of {name}"), "alert-on", key, config.is_on(destination)))
                }
            }
            @if let Some((text, failed)) = texts::last_text(last, destination, page.now) {
                p.small.(if failed { "error" } else { "muted" }) { (text) }
            }
            @if connected && !is_command {
                p { (texts::connected_text(config, secrets, destination)) }
                div.line {
                    button.button type="button" data-post="/do/alert-test" data-values=(json!({ "destination": key }).to_string()) { "Send a test" }
                    button.button.quiet type="button" data-layer=(address::with("/layer/disconnect", &[("destination", key)])) { "Disconnect" }
                }
            }
            (form)
            @if connected && !is_command {
                details id={ "events-" (key) } {
                    summary { "Events" span.muted.small { " · " (AlertKind::ALL.len() - muted.len()) " of " (AlertKind::ALL.len()) } }
                    p.muted.small { (texts::EVENTS_NOTE) }
                    @for kind in AlertKind::ALL {
                        @let (label, hint) = kind.text();
                        (row(label, hint, &switch(&format!("{label} in {name}"), "alert-kind", &format!("{key}.{}", kind.as_str()), !muted.contains(&kind))))
                    }
                }
            }
        }
    }
}

fn telegram(app: &App) -> Html {
    let link = lock(&app.connecting.telegram).clone();
    let waits = app.jobs.busy(TELEGRAM);
    html! {
        @if let (Some(link), Some(job)) = (link, waits) {
            div.waits {
                p { "Open the link on a device with Telegram, then press \"Start\". Kartaro waits up to 5 minutes." }
                div.line {
                    a.button.primary href=(link.url) target="_blank" rel="noreferrer" { "Open Telegram" }
                    span.muted { span data-seconds { (job.secs()) } " s" }
                    span.space {}
                    button.button type="button" data-post="/do/stop" data-values=(json!({ "job": TELEGRAM }).to_string()) { "Cancel" }
                }
                p.muted.small { "For a group: add @" (link.bot) " to it, then send this message there:" }
                div.line {
                    code.name { "/start " (link.code) }
                    button.button type="button" data-run="copy" data-value={ "/start " (link.code) } { "Copy" }
                }
            }
        } @else {
            details.connect id="connect-telegram" {
                summary { "Connect a bot" }
                p.muted.small { (texts::TELEGRAM_HELP) }
                form.line id="set-telegram" data-post="/do/telegram" data-clear {
                    (secret("telegram-token", "token", "Token of the bot", "123456:ABC…"))
                    button.button { "Connect" }
                }
            }
        }
    }
}

fn slack(app: &App, config: &Config, secrets: &Secrets) -> Html {
    let picker = lock(&app.connecting.slack).clone();
    if let Some(bot) = picker {
        return html! {
            form.waits id="set-slack-channel" data-post="/do/slack-channel" {
                p { "The bot works in " strong { (bot.workspace) } ". Select its channel. Invite the bot to a private channel first." }
                div.line {
                    select name="channel" aria-label="Channel" required {
                        option value="" { "Select a channel" }
                        @for c in &bot.channels { option value=(c.id) { (texts::channel_label(c)) } }
                    }
                    button.button.primary { "Send a test and connect" }
                    button.button type="button" data-post="/do/slack-cancel" { "Cancel" }
                }
                @if bot.channels.is_empty() { p.error.small { "The bot sees no channel." } }
            }
        };
    }
    let is_bot = config.integrations.slack.mode == SlackMode::Bot && config.is_connected(secrets, Destination::Slack);
    html! {
        @if is_bot {
            div.line { button.button type="button" data-post="/do/slack-token" { "Change the channel…" } }
        }
        @for (way, label, hint) in WAYS {
            @let is_webhook = way == SlackMode::Webhook;
            details.connect id={ "connect-slack-" (word(way)) } {
                summary { "Connect: " (label) span.muted.small { " · " (hint) } }
                @if is_webhook {
                    p.muted.small { (texts::WEBHOOK_HELP) }
                    form.line id="set-slack-webhook" data-post="/do/slack-webhook" data-clear {
                        (secret("slack-webhook", "url", "Address of the webhook", "https://hooks.slack.com/services/…"))
                        button.button { "Send a test and connect" }
                    }
                } @else {
                    p.muted.small { (texts::BOT_HELP) " " @for scope in SCOPES { code { (scope) } " " } }
                    form.line id="set-slack-token" data-post="/do/slack-token" data-clear {
                        (secret("slack-token", "token", "Token of the bot", "xoxb-…"))
                        button.button { "Read the channels" }
                    }
                }
            }
        }
    }
}

fn ntfy(config: &Config) -> Html {
    let server = &config.integrations.ntfy.server;
    html! {
        details.connect id="connect-ntfy" {
            summary { "Connect a topic" }
            p.muted.small { (texts::TOPIC_HELP) }
            form.fields id="set-ntfy" data-post="/do/ntfy" {
                label for="ntfy-server" { "Server" }
                input #ntfy-server type="url" name="server" value=(server) autocomplete="off" spellcheck="false";
                label for="ntfy-topic" { "Topic" }
                div.line {
                    input.name #ntfy-topic type="text" name="topic" autocomplete="off" spellcheck="false" required;
                    button.button type="button" data-run="random-topic" data-value="#ntfy-topic" { "New random topic" }
                }
                label for="ntfy-token" { "Access token" }
                input #ntfy-token type="password" name="token" placeholder="Optional" autocomplete="off";
                p.muted.small { (texts::TOKEN_HELP) " This page does not show the topic again, so subscribe on the phone before you connect." }
                @if texts::unencrypted(server) { p.error.small { (texts::HTTP_WARNING) } }
                div.line { button.button { "Send a test and connect" } }
            }
        }
    }
}

fn command(config: &Config) -> Html {
    let command = config.alerts.command.trim();
    html! {
        @if command.is_empty() { p.muted.small { "No command." } } @else { code.path { (command) } }
        p.muted.small { (texts::COMMAND_HELP) " " (super::agents::ONLY_APP_NOTE) }
    }
}

fn logins(app: &App) -> Html {
    let known = lock(&app.connecting.logins).clone();
    html! {
        p.muted.small { (texts::GIT_NOTE) }
        @for kind in [ForgeKind::GitHub, ForgeKind::GitLab] {
            @let login = known.get(&kind);
            (row(kind.name(), &login.map_or("Not checked".to_string(), |login| texts::login_text(kind, login)), &html! {
                @if login.is_some_and(|login| !matches!(login, CliLogin::LoggedIn(_))) {
                    button.button type="button" data-run="copy-command" data-value=(kind.login_command()) { "Copy login command" }
                }
            }))
        }
        div.line { button.button type="button" data-post="/do/git-logins" { (icon("refresh-cw")) "Check the logins" } }
    }
}

// ---- The writes

fn destination(name: &str) -> Result<Destination, Error> {
    let found = Destination::ALL.into_iter().find(|d| d.as_str() == name && *d != Destination::Command);
    found.ok_or_else(|| super::refused("alert-command"))
}

/// Changes a setting of this page. `false`: the field is of another page.
pub(super) fn apply(config: &mut Config, s: &Setting) -> Result<bool, Error> {
    match s.field.as_str() {
        "alert-when" => config.alerts.when = pick(&WHEN.map(|(value, _)| value), &s.text, word)?,
        "alert-delay" => config.alerts.delay_minutes = texts::delay(&s.text)?,
        "alert-on" => texts::set_on(config, destination(&s.item)?, is_on(&s.text)?),
        "alert-kind" => {
            let (name, kind) = s.item.split_once('.').unwrap_or_default();
            let kind = pick(&AlertKind::ALL, kind, |k| k.as_str().into())?;
            texts::set_kind(config, destination(name)?, kind, is_on(&s.text)?);
        }
        _ => return Ok(false),
    }
    Ok(true)
}

/// Sends a test, and saves the connection only when it works. The test runs with no lock of the database.
fn connect(app: &App, who: &Browser, new: Connection) -> Result<Reply, Error> {
    let name = texts::name(new.destination());
    new.test(&app.computer.services)?;
    save(app, who, new)?;
    Ok(Reply::toast(format!("Test alert sent. {name} is connected.")))
}

fn save(app: &App, who: &Browser, new: Connection) -> Result<Reply, Error> {
    change(app, who, |h| {
        h.change_config(|config| new.save(&app.home, config))?;
        Ok(Reply::default())
    })
}

#[derive(Deserialize)]
struct Of {
    destination: String,
}

async fn test(State(app): Shared, Form(form): Form<Of>) -> Response {
    answer(move || {
        let of = destination(&form.destination)?;
        let config = kartaro_core::config::read(&app.home).map_err(Error::Invalid)?;
        let saved = Connection::saved(&config, &secrets::read(&app.home)?, of);
        saved
            .ok_or_else(|| Error::Invalid("this destination is not connected".into()))?
            .test(&app.computer.services)?;
        Ok(Reply::toast("Test alert sent".into()))
    })
    .await
}

#[derive(Deserialize)]
struct Token {
    #[serde(default)]
    token: String,
}

/// Checks the token. Then a job waits for the message of the human to the bot, which gives the chat.
async fn connect_telegram(State(app): Shared, Extension(who): Who, Form(form): Form<Token>) -> Response {
    answer(move || {
        if app.jobs.busy(TELEGRAM).is_some() {
            return Err(Error::Invalid("Kartaro waits for a message to a bot already.".into()));
        }
        let token = form.token.trim().to_string();
        let failed = |e: TelegramError| Error::Invalid(e.to_string());
        let bot = Bot::new(&app.computer.services.telegram, &token).map_err(failed)?;
        let link = bot.link().map_err(failed)?;
        *lock(&app.connecting.telegram) = Some(link.clone());
        let browser = who.clone();
        jobs::start(&app, &who, TELEGRAM.into(), "", move |app, stop| {
            let chat = bot.wait_chat(&link, stop);
            *lock(&app.connecting.telegram) = None;
            let chat = match chat {
                Ok(chat) => chat,
                Err(TelegramError::Canceled) => return Ok(Reply::default()),
                Err(e) => return Err(failed(e)),
            };
            connect(app, &browser, Connection::Telegram { token, bot: link.bot, chat })
        })?;
        Ok(Reply::default())
    })
    .await
}

#[derive(Deserialize)]
struct Address {
    url: String,
}

async fn connect_webhook(State(app): Shared, Extension(who): Who, Form(form): Form<Address>) -> Response {
    answer(move || connect(&app, &who, Connection::SlackWebhook { url: form.url.trim().into() })).await
}

/// Reads the channels of the bot. With no token, the saved one: the human selects another channel.
async fn read_channels(State(app): Shared, Form(form): Form<Token>) -> Response {
    answer(move || {
        let token = match form.token.trim() {
            "" => secrets::read(&app.home)?.get(Secret::SlackBotToken).map(String::from),
            token => Some(token.to_string()),
        };
        let token = token.ok_or_else(|| Error::Invalid("Enter the token of the bot.".into()))?;
        let bot = SlackBot::read(&app.computer.services, token)?;
        *lock(&app.connecting.slack) = Some(bot);
        Ok(Reply::default())
    })
    .await
}

#[derive(Deserialize)]
struct ChannelOf {
    channel: String,
}

async fn connect_bot(State(app): Shared, Extension(who): Who, Form(form): Form<ChannelOf>) -> Response {
    answer(move || {
        let bot = lock(&app.connecting.slack).clone();
        let bot = bot.ok_or_else(|| Error::Invalid("Enter the token of the bot again.".into()))?;
        let channel = bot.channels.iter().find(|c| c.id == form.channel).cloned();
        let channel = channel.ok_or_else(|| Error::Invalid("Select a channel.".into()))?;
        let reply = connect(&app, &who, bot.connection(channel))?;
        *lock(&app.connecting.slack) = None;
        Ok(reply)
    })
    .await
}

async fn cancel_slack(State(app): Shared) -> Response {
    answer(move || {
        *lock(&app.connecting.slack) = None;
        Ok(Reply::default())
    })
    .await
}

#[derive(Deserialize)]
struct Topic {
    server: String,
    topic: String,
    token: String,
}

async fn connect_ntfy(State(app): Shared, Extension(who): Who, Form(form): Form<Topic>) -> Response {
    answer(move || connect(&app, &who, Connection::ntfy(&form.server, &form.topic, &form.token))).await
}

async fn ask_disconnect(State(app): Shared, Extension(who): Who, Query(q): Query<Of>) -> Response {
    page(app, who, move |_, _| {
        let of = destination(&q.destination)?;
        let heading = format!("Disconnect {}?", texts::name(of));
        let values = json!({ "destination": of.as_str() });
        Ok(confirm(&heading, texts::disconnect_text(of), "Disconnect", true, ("/do/disconnect", &values)))
    })
    .await
}

async fn disconnect(State(app): Shared, Extension(who): Who, Form(form): Form<Of>) -> Response {
    answer(move || {
        let of = destination(&form.destination)?;
        change(&app, &who, |h| {
            h.change_config(|config| texts::disconnect(&app.home, config, of))?;
            Ok(Reply::toast(format!("Disconnected {}", texts::name(of))))
        })
    })
    .await
}

/// The CLIs ask their servers, so only a click reads the logins.
async fn read_logins(State(app): Shared) -> Response {
    answer(move || {
        for kind in [ForgeKind::GitHub, ForgeKind::GitLab] {
            let login = (app.computer.login)(kind);
            lock(&app.connecting.logins).insert(kind, login);
        }
        Ok(Reply::default())
    })
    .await
}
