//! The process that sends the alerts: `kartaro alert-exec` (P-110). A command can take 30 s, so the sends
//! do not run in a step of the dispatcher.
//! Doc: docs/business-rules/projects/alerts.md

use std::sync::mpsc;

use super::*;
use crate::alert::Alert;
use crate::config::{AlertWhen, Destination, SlackMode};
use crate::gui_client::{self, Reply};
use crate::integrations::{ntfy, slack, telegram};
use crate::secrets::Secret;
use crate::{AlertSettings, QueuedAlert, SendResult};

/// The name of the lock file of the process.
const STEM: &str = "alerts";

impl Dispatcher {
    /// Puts the new events in the queue and starts the process when an alert is due and none works.
    pub(super) fn start_alerts(&self, svc: &mut Service) -> Result<(), Error> {
        // The user can be in the middle of an edit. An error here comes again in each step of the board.
        let Ok(settings) = AlertSettings::read(&self.home) else { return Ok(()) };
        svc.collect_alerts(&settings)?;
        let due = svc.next_alert_at(&settings)?.is_some_and(|at| at <= crate::now());
        if !due || alive(&runs_dir(&self.home), STEM) {
            return Ok(());
        }
        let args = ["alert-exec".to_string()];
        self.spawn(&args).map_err(|e| Error::Invalid(format!("cannot send the alerts: {e}")))
    }

    /// The time until the next alert is due.
    pub(super) fn alert_pause(&self, svc: &Service) -> Result<Option<Duration>, Error> {
        let Ok(settings) = AlertSettings::read(&self.home) else { return Ok(None) };
        let pause = |at: i64| match at - crate::now() {
            // The process works, or it did not start.
            ..=0 => BUSY_PAUSE,
            secs => Duration::from_secs(secs as u64),
        };
        Ok(svc.next_alert_at(&settings)?.map(pause))
    }
}

/// Sends the deliveries that are due. Only one process works; a second one ends at once. Each destination
/// has one send at a time, apart from the others, so a slow one does not hold them.
pub fn exec_alerts(svc: &mut Service, home: &Path) -> Result<(), Error> {
    let io = |e: std::io::Error| Error::Invalid(format!("cannot send the alerts: {e}"));
    let runs = runs_dir(home);
    std::fs::create_dir_all(&runs).map_err(io)?;
    let lock = lock_file(&runs, STEM).map_err(io)?;
    if lock.try_lock().is_err() {
        return Ok(());
    }
    std::thread::scope(|scope| {
        let (done, results) = mpsc::channel();
        let mut busy = Vec::new();
        let mut failure = None;
        loop {
            // After an error, no new send starts. The sends that work still write their results.
            while failure.is_none() {
                match claim(svc, home, &busy) {
                    Ok(Some((settings, queued))) => {
                        busy.push(queued.destination);
                        let done = done.clone();
                        scope.spawn(move || {
                            let result = send(home, &settings, queued.destination, &queued.alert);
                            // The receiver lives until all the sends end.
                            let _ = done.send((queued, result));
                        });
                    }
                    Ok(None) => break,
                    Err(e) => failure = Some(e),
                }
            }
            if busy.is_empty() {
                break;
            }
            let Ok((queued, result)) = results.recv() else { break };
            busy.retain(|d| *d != queued.destination);
            if let Err(e) = finish(svc, &queued, result) {
                failure = Some(e);
            }
        }
        failure.map_or(Ok(()), Err)
    })
}

/// The next delivery to send, with the settings of this moment: the human can change them during a send.
/// They come from the file, not from the config of the caller: an old empty command in an open board
/// empties the queue.
fn claim(svc: &mut Service, home: &Path, busy: &[Destination]) -> Result<Option<(AlertSettings, QueuedAlert)>, Error> {
    let settings = AlertSettings::read(home).map_err(|e| Error::Invalid(format!("cannot read config.toml: {e}")))?;
    let board_open = settings.config.alerts.when == AlertWhen::BoardClosed
        && gui_client::request(&home.join("gui.sock"), "focus") != Reply::NoGui;
    let queued = svc.claim_alert(&settings, board_open, busy)?;
    Ok(queued.map(|queued| (settings, queued)))
}

fn send(home: &Path, settings: &AlertSettings, destination: Destination, alert: &Alert) -> SendResult {
    match destination {
        Destination::Command => match crate::alert::send(home, &settings.config.alerts.command, alert) {
            Ok(()) => SendResult::Sent,
            Err(error) => SendResult::Retry { error, wait: None },
        },
        Destination::Telegram => send_telegram(settings, alert),
        Destination::Slack => send_slack(settings, alert),
        Destination::Ntfy => send_ntfy(settings, alert),
    }
}

fn send_telegram(settings: &AlertSettings, alert: &Alert) -> SendResult {
    let token = settings.secrets.get(Secret::TelegramToken).unwrap_or_default();
    let chat = &settings.config.integrations.telegram.chat_id;
    let sent = telegram::Bot::new(telegram::API, token).and_then(|bot| bot.send_alert(chat, alert));
    result(sent, |e| (e.can_try_again(), e.wait()))
}

fn send_slack(settings: &AlertSettings, alert: &Alert) -> SendResult {
    let secret = |secret| settings.secrets.get(secret).unwrap_or_default();
    let slack = &settings.config.integrations.slack;
    let sent = match slack.mode {
        SlackMode::Webhook => slack::Webhook::new(slack::WEBHOOKS, secret(Secret::SlackWebhook))
            .and_then(|webhook| webhook.send_alert(alert)),
        SlackMode::Bot => slack::Bot::new(slack::API, secret(Secret::SlackBotToken))
            .and_then(|bot| bot.send_alert(&slack.channel_id, alert)),
    };
    result(sent, |e| (e.can_try_again(), e.wait()))
}

fn send_ntfy(settings: &AlertSettings, alert: &Alert) -> SendResult {
    let server = &settings.config.integrations.ntfy.server;
    let topic = settings.secrets.get(Secret::NtfyTopic).unwrap_or_default();
    let token = settings.secrets.get(Secret::NtfyToken);
    let sent = ntfy::Ntfy::new(server, topic, token).and_then(|ntfy| ntfy.send_alert(alert));
    result(sent, |e| (e.can_try_again(), e.wait()))
}

/// `retry` tells if another attempt can work, and the wait that the service asks for.
fn result<E: std::fmt::Display>(sent: Result<(), E>, retry: fn(&E) -> (bool, Option<Duration>)) -> SendResult {
    let Err(e) = sent else { return SendResult::Sent };
    match retry(&e) {
        (true, wait) => SendResult::Retry { error: e.to_string(), wait },
        (false, _) => SendResult::Failed { error: e.to_string() },
    }
}

fn finish(svc: &mut Service, queued: &QueuedAlert, result: SendResult) -> Result<(), Error> {
    if !svc.finish_alert(queued.id, &result)? {
        return Ok(());
    }
    let subject = queued.alert.card.as_deref().unwrap_or(&queued.alert.project);
    let (SendResult::Retry { error, .. } | SendResult::Failed { error }) = result else { return Ok(()) };
    let (kind, destination) = (queued.alert.kind.as_str(), queued.destination.as_str());
    journal::error("alert.send", subject, format!("{kind} to {destination}: {error}"));
    Ok(())
}
