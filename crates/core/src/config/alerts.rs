//! The `[alerts]` section: the alerts that go out of the computer (P-108).
//! Doc: docs/architecture/config.md

use std::ops::RangeInclusive;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// The limits of `delay_minutes`.
pub const ALERT_DELAY_MINUTES: RangeInclusive<u32> = 1..=1440;

/// When an alert goes out.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertWhen {
    #[default]
    Always,
    /// Only when no GUI answers on the socket.
    BoardClosed,
    /// Only when the human does nothing for `delay_minutes`.
    Unanswered,
}

/// An event that sends an alert. It is independent of `NotificationKind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertKind {
    Question,
    Review,
    AgentWaiting,
    AgentFailed,
    CardStopped,
    MergeFailed,
    PlanReady,
    PlanChange,
    PlanFailed,
    ScheduleFailed,
    DayBudget,
    PlanBudget,
    UsageLimit,
}

impl AlertKind {
    /// All the kinds, in the order of Settings.
    pub const ALL: [Self; 13] = [
        Self::Question,
        Self::Review,
        Self::AgentWaiting,
        Self::AgentFailed,
        Self::CardStopped,
        Self::MergeFailed,
        Self::PlanReady,
        Self::PlanChange,
        Self::PlanFailed,
        Self::ScheduleFailed,
        Self::DayBudget,
        Self::PlanBudget,
        Self::UsageLimit,
    ];

    /// The name in `config.toml` and in `KARTARO_ALERT_KIND`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Question => "question",
            Self::Review => "review",
            Self::AgentWaiting => "agent_waiting",
            Self::AgentFailed => "agent_failed",
            Self::CardStopped => "card_stopped",
            Self::MergeFailed => "merge_failed",
            Self::PlanReady => "plan_ready",
            Self::PlanChange => "plan_change",
            Self::PlanFailed => "plan_failed",
            Self::ScheduleFailed => "schedule_failed",
            Self::DayBudget => "day_budget",
            Self::PlanBudget => "plan_budget",
            Self::UsageLimit => "usage_limit",
        }
    }

    /// The label and the hint of the switch in Settings.
    pub fn text(self) -> (&'static str, &'static str) {
        match self {
            Self::Question => ("Question", "An agent asks you a question on a card."),
            Self::Review => ("Card in review", "A card waits for your review."),
            Self::AgentWaiting => {
                ("Conversation waits for you", "An agent needs a permission, an answer or a message.")
            }
            Self::AgentFailed => ("Agent failed", "The run of an agent on a card failed."),
            Self::CardStopped => ("Card stopped", "A card of an automatic project cannot continue without you."),
            Self::MergeFailed => ("Merge failed", "The merge queue did not merge a card or a plan."),
            Self::PlanReady => ("Plan ready", "The draft of a plan waits for your review."),
            Self::PlanChange => ("Plan change", "A change to an approved plan waits for your decision."),
            Self::PlanFailed => ("Planning failed", "The agent stopped before it sent a plan."),
            Self::ScheduleFailed => ("Schedule failed", "The agent of a schedule failed."),
            Self::DayBudget => ("Daily budget reached", "No agent of the project starts again today."),
            Self::PlanBudget => ("Plan budget reached", "No new automatic run starts in the plan."),
            Self::UsageLimit => ("Usage limit", "An agent CLI is at its usage limit."),
        }
    }
}

fn default_delay_minutes() -> u32 {
    5
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AlertsConfig {
    /// The shell command of the user that sends an alert. Empty: the alerts are off.
    pub command: String,
    /// The user turned the command off and kept its text.
    pub command_off: bool,
    pub when: AlertWhen,
    /// Only for `AlertWhen::Unanswered`. `delay()` clamps it.
    pub delay_minutes: u32,
    /// The events that do not go to the command. Each integration has its own list.
    pub muted: Vec<AlertKind>,
}

impl Default for AlertsConfig {
    fn default() -> Self {
        Self {
            command: String::new(),
            command_off: false,
            when: AlertWhen::default(),
            delay_minutes: default_delay_minutes(),
            muted: Vec::new(),
        }
    }
}

impl AlertsConfig {
    pub(super) fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// `true` when an event of this kind goes out.
    pub fn sends(&self, kind: AlertKind) -> bool {
        !self.command_off && !self.command.trim().is_empty() && !self.muted.contains(&kind)
    }

    /// The time of `AlertWhen::Unanswered`, in `ALERT_DELAY_MINUTES`.
    pub fn delay(&self) -> Duration {
        let minutes = self.delay_minutes.clamp(*ALERT_DELAY_MINUTES.start(), *ALERT_DELAY_MINUTES.end());
        Duration::from_secs(u64::from(minutes) * 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    #[test]
    fn an_old_file_has_the_alerts_off() {
        let cfg: Config = toml::from_str("[gui]\ntheme = \"dark\"\n").unwrap();
        assert_eq!(cfg.alerts, AlertsConfig::default());
        assert_eq!((cfg.alerts.when, cfg.alerts.delay_minutes), (AlertWhen::Always, 5));
        assert!(AlertKind::ALL.iter().all(|k| !cfg.alerts.sends(*k)));
        // The default section does not go to the file.
        assert!(!toml::to_string(&cfg).unwrap().contains("[alerts]"));
    }

    #[test]
    fn a_muted_event_does_not_go_out() {
        let text = "[alerts]\ncommand = \"true\"\nwhen = \"board_closed\"\nmuted = [\"review\"]\n";
        let cfg: Config = toml::from_str(text).unwrap();
        assert_eq!(cfg.alerts.when, AlertWhen::BoardClosed);
        assert!(!cfg.alerts.sends(AlertKind::Review));
        assert!(cfg.alerts.sends(AlertKind::Question));
        let again: Config = toml::from_str(&toml::to_string(&cfg).unwrap()).unwrap();
        assert_eq!(again.alerts, cfg.alerts);
    }

    #[test]
    fn a_delay_out_of_the_limits_is_clamped() {
        let delay = |delay_minutes| AlertsConfig { delay_minutes, ..Default::default() }.delay().as_secs();
        assert_eq!((delay(0), delay(5), delay(9999)), (60, 300, 1440 * 60));
    }

    #[test]
    fn the_names_are_the_names_of_the_file() {
        for kind in AlertKind::ALL {
            assert_eq!(serde_json::to_value(kind).unwrap(), kind.as_str());
            let (label, hint) = kind.text();
            assert!(!label.is_empty() && !hint.is_empty());
        }
    }
}
