//! The notifications that compare the board with the last read (G-154). The first read sends none.
//! Doc: docs/gui/system/windows-notifications.md

use kartaro_core::alert::notice;
use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use kartaro_core::config::NotificationKind;
use kartaro_core::conflicts::Conflicts;
use kartaro_core::journal::{self, OrLog};
use kartaro_core::{Run, RunState, now};

use super::KartaroApp;
use super::merge::count;
use crate::notify;

/// The seconds with no work before the notification. The dispatcher needs some time between two cards.
const IDLE_SECS: i64 = 30;

/// What the last reads found. The sets change also when their notification is off, so that an old
/// event sends nothing when the user turns it on.
#[derive(Default)]
pub(super) struct Alerts {
    plans: Seen<i64>,
    pub(super) failed_plans: Seen<i64>,
    pub(super) plan_changes: Seen<String>,
    budgets: Seen<String>,
    plan_budgets: Seen<String>,
    limits: Seen<String>,
    conflicts: Seen<(String, String)>,
    /// The ID of a pull request and its problems (P-93).
    pub(super) requests: Seen<(i64, String)>,
    idle: Idle,
}

/// The items of the last read. `None` before the first read.
pub(super) struct Seen<T>(Option<HashSet<T>>);

impl<T> Default for Seen<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T: Eq + Hash + Clone> Seen<T> {
    /// Saves the items and gives the ones that the last read did not have.
    pub(super) fn update(&mut self, items: impl IntoIterator<Item = T>) -> HashSet<T> {
        let items: HashSet<T> = items.into_iter().collect();
        let new = self.0.as_ref().map(|old| items.difference(old).cloned().collect()).unwrap_or_default();
        self.0 = Some(items);
        new
    }

    /// As `update`, but an item that goes away and comes back is not new.
    fn extend(&mut self, items: impl IntoIterator<Item = T>) -> HashSet<T> {
        let old = self.0.clone().unwrap_or_default();
        self.update(items.into_iter().chain(old))
    }
}

/// The projects whose agents worked, and since when they have no work.
#[derive(Default)]
struct Idle(HashMap<String, Option<i64>>);

impl Idle {
    /// Follows the projects in `working`. `busy` tells if a project still has work, or `None` to forget
    /// it. Gives the projects that have no work for `IDLE_SECS`, one time.
    fn update(&mut self, working: Vec<String>, at: i64, mut busy: impl FnMut(&str) -> Option<bool>) -> Vec<String> {
        for key in working {
            self.0.insert(key, None);
        }
        let mut stopped = Vec::new();
        self.0.retain(|key, since| match busy(key) {
            None => false,
            Some(true) => {
                *since = None;
                true
            }
            Some(false) if at - *since.get_or_insert(at) >= IDLE_SECS => {
                stopped.push(key.clone());
                false
            }
            Some(false) => true,
        });
        stopped
    }

    /// `true` when a project waits for the end of `IDLE_SECS`.
    fn due(&self, at: i64) -> bool {
        self.0.values().flatten().any(|since| at - since >= IDLE_SECS)
    }
}

/// The pairs of cards in conflict. Each pair is one time in the list, with the text of its first card.
fn pairs(conflicts: &Conflicts, name: impl Fn(i64) -> Option<String>) -> HashMap<(String, String), String> {
    let mut found = HashMap::new();
    for (id, list) in conflicts {
        let Some(card) = name(*id) else { continue };
        for c in list.iter().filter(|c| card < c.reference) {
            found.insert((card.clone(), c.reference.clone()), c.text());
        }
    }
    found
}

impl KartaroApp {
    pub(super) fn notify_if(&self, kind: NotificationKind, title: String, body: String) {
        // The main window sends the notifications of the process (G-158).
        if !self.is_extra() && self.config.gui.notifies(kind) {
            notify::send(title, body);
        }
    }

    /// Tells about the plans that are complete, the budgets of the day and the projects with no work.
    /// Each reload calls it, also after a write of the user.
    pub(super) fn check_alerts(&mut self) {
        if self.is_extra() {
            return;
        }
        if let Some(plans) = self.svc.finished_plans().or_log("read.finished_plans") {
            let new = self.alerts.plans.update(plans.iter().map(|p| p.id));
            for p in plans.into_iter().filter(|p| new.contains(&p.id) && !p.archived) {
                let title = format!("Plan #{} of {} is complete", p.id, p.project);
                let cards = count(usize::try_from(p.cards).unwrap_or_default(), "card");
                self.notify_if(NotificationKind::PlanComplete, title, format!("{cards}: {}", p.goal));
            }
        }
        if let Some(mut over) = self.svc.over_day_budget().or_log("read.over_day_budget") {
            for key in self.alerts.budgets.update(over.keys().cloned()) {
                let reason = over.remove(&key).unwrap_or_default();
                self.notify_if(NotificationKind::DayBudget, notice::budget_title(&key), reason);
            }
        }
        if let Some(notices) = self.svc.plan_budget_notices().or_log("read.plan_budget_notices") {
            let new = self.alerts.plan_budgets.update(notices.iter().map(|(key, _, _)| key.clone()));
            for (key, title, reason) in notices {
                if new.contains(&key) {
                    self.notify_if(NotificationKind::PlanBudget, title, reason);
                }
            }
        }
        self.check_idle();
    }

    /// Looks at the projects with no work when `IDLE_SECS` end between two changes of the database.
    pub(super) fn poll_idle(&mut self) {
        if !self.is_extra() && self.alerts.idle.due(now()) {
            self.check_idle();
        }
    }

    fn check_idle(&mut self) {
        let Some(working) = self.svc.working_projects().or_log("read.working_projects") else { return };
        let (svc, projects) = (&self.svc, &self.projects);
        // The human paused the project or archived it: that is no news.
        let busy = |key: &str| {
            projects.iter().find(|p| p.key == key && !p.paused)?;
            journal::found("read.agent_work", svc.has_agent_work(key))
        };
        for key in self.alerts.idle.update(working, now(), busy) {
            let id = self.projects.iter().find(|p| p.key == key).map(|p| p.id);
            let waiting = self.svc.count_tasks(id, "status:awaiting_human,review").or_log("read.count_tasks");
            let body = match waiting.unwrap_or_default() {
                0 => "No card waits for you".to_string(),
                1 => "1 card waits for you".to_string(),
                n => format!("{n} cards wait for you"),
            };
            self.notify_if(NotificationKind::AgentsIdle, format!("The agents of {key} have no work"), body);
        }
    }

    /// Tells about the usage limits of the agent CLIs (P-56). The runs with the same text are one limit.
    pub(super) fn warn_limits(&mut self, runs: &[Run]) {
        let limited = runs.iter().filter(|r| r.state == RunState::Queued && r.resume_at.is_some_and(|at| at > now()));
        for text in self.alerts.limits.update(limited.map(|r| r.reason.clone())) {
            self.notify_if(NotificationKind::UsageLimit, notice::LIMIT_TITLE.into(), text);
        }
    }

    /// Tells about each new pair of cards that change the same files (P-59).
    pub(super) fn warn_conflicts(&mut self, conflicts: &Conflicts) {
        let svc = &self.svc;
        let mut found = pairs(conflicts, |id| Some(svc.task_by_id(id).or_log("read.task")??.reference));
        for pair in self.alerts.conflicts.extend(found.keys().cloned()) {
            if let Some(text) = found.remove(&pair) {
                self.notify_if(NotificationKind::CardConflict, format!("{} and {}", pair.0, pair.1), text);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kartaro_core::conflicts::Conflict;

    #[test]
    fn the_first_read_and_an_old_item_are_not_new() {
        let mut seen = Seen::default();
        assert!(seen.update([1]).is_empty());
        assert_eq!(seen.update([1, 2]), HashSet::from([2]));
        assert!(seen.update([1, 2]).is_empty());
        assert!(seen.update([1]).is_empty());
        assert_eq!(seen.update([1, 2]), HashSet::from([2]), "it came back");

        let mut seen = Seen::default();
        assert!(seen.extend([1]).is_empty());
        assert!(seen.extend([]).is_empty());
        assert_eq!(seen.extend([1, 2]), HashSet::from([2]));
    }

    #[test]
    fn a_project_with_no_work_gives_one_notification_after_a_time() {
        let mut idle = Idle::default();
        let api = || vec!["api".to_string()];
        assert!(idle.update(vec![], 0, |_| Some(false)).is_empty(), "its agents did not work");
        assert!(idle.update(api(), 0, |_| Some(true)).is_empty());
        assert!(idle.update(vec![], 10, |_| Some(false)).is_empty());
        // Another card starts in time: the wait starts again.
        assert!(idle.update(vec![], 20, |_| Some(true)).is_empty());
        assert!(idle.update(vec![], 40, |_| Some(false)).is_empty());
        assert!(!idle.due(69) && idle.due(70));
        assert_eq!(idle.update(vec![], 70, |_| Some(false)), api());
        assert!(idle.update(vec![], 200, |_| Some(false)).is_empty());
        // The human paused the project.
        idle.update(api(), 300, |_| Some(false));
        assert!(idle.update(vec![], 400, |_| None).is_empty() && !idle.due(500));
    }

    #[test]
    fn two_cards_in_conflict_are_one_pair() {
        let conflict = |r: &str| vec![Conflict { reference: r.into(), files: vec!["a.rs".into()], real: false }];
        let found =
            pairs(&HashMap::from([(1, conflict("api#2")), (2, conflict("api#1"))]), |id| Some(format!("api#{id}")));
        let pair = ("api#1".to_string(), "api#2".to_string());
        assert_eq!(found, HashMap::from([(pair, "Changes the same files as api#2: a.rs".to_string())]));
    }
}
