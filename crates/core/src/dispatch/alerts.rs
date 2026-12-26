//! The process that sends the alerts: `kartaro alert-exec` (P-110). A command can take 30 s, so the sends
//! do not run in a step of the dispatcher.

use super::*;
use crate::config::{AlertWhen, AlertsConfig};
use crate::gui_client::{self, Reply};

/// The name of the lock file of the process.
const STEM: &str = "alerts";

impl Dispatcher {
    /// Puts the new events in the queue and starts the process when an alert is due and none works.
    pub(super) fn start_alerts(&self, svc: &mut Service) -> Result<(), Error> {
        // The user can be in the middle of an edit. An error here comes again in each step of the board.
        let Ok(config) = alerts_config(&self.home) else { return Ok(()) };
        svc.collect_alerts(&config)?;
        let due = svc.next_alert_at(&config)?.is_some_and(|at| at <= crate::now());
        if !due || alive(&runs_dir(&self.home), STEM) {
            return Ok(());
        }
        let args = ["alert-exec".to_string()];
        self.spawn(&args).map_err(|e| Error::Invalid(format!("cannot send the alerts: {e}")))
    }

    /// The time until the next alert is due.
    pub(super) fn alert_pause(&self, svc: &Service) -> Result<Option<Duration>, Error> {
        let Ok(config) = alerts_config(&self.home) else { return Ok(None) };
        let pause = |at: i64| match at - crate::now() {
            // The process works, or it did not start.
            ..=0 => BUSY_PAUSE,
            secs => Duration::from_secs(secs as u64),
        };
        Ok(svc.next_alert_at(&config)?.map(pause))
    }
}

/// The file, not the config of the caller: an old empty command in an open board empties the queue.
fn alerts_config(home: &Path) -> Result<AlertsConfig, Error> {
    let config = crate::config::read(home).map_err(|e| Error::Invalid(format!("cannot read config.toml: {e}")))?;
    Ok(config.alerts)
}

/// Sends the alerts that are due, one after the other. Only one process works; a second one ends at once.
pub fn exec_alerts(svc: &mut Service, home: &Path) -> Result<(), Error> {
    let io = |e: std::io::Error| Error::Invalid(format!("cannot send the alerts: {e}"));
    let runs = runs_dir(home);
    std::fs::create_dir_all(&runs).map_err(io)?;
    let lock = lock_file(&runs, STEM).map_err(io)?;
    if lock.try_lock().is_err() {
        return Ok(());
    }
    loop {
        // The human can change the settings during a send.
        let config = alerts_config(home)?;
        let board_open = config.when == AlertWhen::BoardClosed
            && gui_client::request(&home.join("gui.sock"), "focus") != Reply::NoGui;
        let Some(queued) = svc.claim_alert(&config, board_open)? else { return Ok(()) };
        let result = crate::alert::send(home, &config.command, &queued.alert);
        if svc.finish_alert(queued.id, result.is_ok())? {
            let subject = queued.alert.card.as_deref().unwrap_or(&queued.alert.project);
            let error = result.err().unwrap_or_default();
            journal::error("alert.send", subject, format!("{}: {error}", queued.alert.kind.as_str()));
        }
    }
}
