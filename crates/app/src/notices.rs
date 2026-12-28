//! What the board tells the human: the notifications of the system (G-154) and the sounds (G-42).

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use kartaro_core::alert::notice;
use kartaro_core::config::{GuiConfig, NotificationKind};
use kartaro_core::conflicts::Conflicts;
use kartaro_core::forge::RequestState;
use kartaro_core::journal::{self, OrLog};
use kartaro_core::plan::{Plan, PlanState};
use kartaro_core::schedule::{ScheduleRun, ScheduleState};
use kartaro_core::{
    CardRequest, Error, HUMAN, Project, Run, RunState, Service, Status, Task, TaskState, age, lease_expired,
};

use crate::runs::Runs;
use crate::text::count;

/// The seconds with no work before the notification. The dispatcher needs some time between two cards.
const IDLE_SECS: i64 = 30;

/// One notification for the human.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    pub body: String,
}

/// What the last reads found. Each function compares it with a new read and gives the notifications that
/// the user wants. The first read gives none. The state changes also when a notification is off, so that
/// an old event sends nothing when the user turns it on.
#[derive(Default)]
pub struct Notices {
    /// The sequence number of the last event.
    cursor: i64,
    /// The cards whose last moves do not sound: a human moved them, or they need no human.
    silent: Vec<String>,
    /// The open cards at the last look for sounds, and its time.
    sounds: Option<(Vec<TaskState>, i64)>,
    stalled: Seen<i64>,
    failed_runs: Seen<i64>,
    /// The runs with no sign of work at the last step of the dispatcher.
    quiet: HashSet<i64>,
    limits: Seen<String>,
    conflicts: Seen<(String, String)>,
    plans: Seen<i64>,
    /// The revision of each open plan. `None` before the first read.
    revisions: Option<HashMap<i64, i64>>,
    failed_plans: Seen<i64>,
    failed_schedules: Seen<i64>,
    active_schedules: HashSet<i64>,
    budgets: Seen<String>,
    /// The ID of a pull request and its problems (P-93).
    requests: Seen<(i64, String)>,
    idle: Idle,
}

/// The notifications of one look, without the kinds that the user turned off.
struct Found<'a> {
    gui: &'a GuiConfig,
    list: Vec<Notice>,
}

impl<'a> Found<'a> {
    fn new(gui: &'a GuiConfig) -> Self {
        Self { gui, list: Vec::new() }
    }

    fn add(&mut self, kind: NotificationKind, title: impl Into<String>, body: impl Into<String>) {
        if self.gui.notifies(kind) {
            self.list.push(Notice { title: title.into(), body: body.into() });
        }
    }
}

impl Notices {
    /// The events that exist now give no notification.
    pub fn new(svc: &Service) -> Self {
        Self { cursor: svc.last_seq().or_log("read.last_seq").unwrap_or(0), ..Default::default() }
    }

    /// The events since the last call: the cards that wait for the human and the merges that failed.
    pub fn events(&mut self, svc: &Service, gui: &GuiConfig) -> Result<Vec<Notice>, Error> {
        self.silent.clear();
        let mut found = Found::new(gui);
        let Some(events) = svc.events_since(self.cursor)? else {
            self.cursor = svc.last_seq().or_log("read.last_seq").unwrap_or(self.cursor);
            return Ok(found.list);
        };
        for event in events {
            self.cursor = self.cursor.max(event.seq);
            let card = || svc.task_by_id(event.task_id?).ok().flatten();
            match event.kind.as_str() {
                "merge.failed" => {
                    if let Some(t) = card() {
                        found.add(NotificationKind::MergeFailed, notice::not_merged_title(&t.reference), t.title);
                    }
                }
                "plan.merge_failed" => {
                    let (title, body) = notice::PLAN_NOT_MERGED;
                    found.add(NotificationKind::MergeFailed, title, body);
                }
                "task.moved" => {
                    let Some(t) = card() else { continue };
                    // The reviewer approves some cards. `stalled` tells when such a card needs the human (P-84).
                    if event.human_move || svc.reviews_itself(&t).or_log("read.workflow").unwrap_or_default() {
                        self.silent.push(t.reference);
                    } else if gui.notifies_status(t.status) {
                        found.list.push(Notice { title: notice::waiting_title(&t), body: waiting_body(svc, t) });
                    }
                }
                _ => {}
            }
        }
        Ok(found.list)
    }

    /// The cards of the automatic projects that stopped (P-84).
    pub fn stalled(&mut self, svc: &Service, gui: &GuiConfig) -> Vec<Notice> {
        let mut found = Found::new(gui);
        let Some(cards) = svc.stalled_cards().or_log("read.stalled_cards") else { return found.list };
        for id in sorted(self.stalled.update(cards.keys().copied())) {
            if let Some(Some(t)) = svc.task_by_id(id).or_log("read.task") {
                let body = notice::stopped_body(&t.title, &cards[&id]);
                found.add(NotificationKind::CardStopped, notice::stopped_title(&t.reference), body);
            }
        }
        found.list
    }

    /// The plans that are complete, the budgets of the day and the projects with no work.
    pub fn progress(&mut self, svc: &Service, gui: &GuiConfig, projects: &[Project], now: i64) -> Vec<Notice> {
        let mut found = Found::new(gui);
        if let Some(plans) = svc.finished_plans().or_log("read.finished_plans") {
            let new = self.plans.update(plans.iter().map(|p| p.id));
            for p in plans.into_iter().filter(|p| new.contains(&p.id) && !p.archived) {
                let title = format!("Plan #{} of {} is complete", p.id, p.project);
                let cards = count(usize::try_from(p.cards).unwrap_or_default(), "card");
                found.add(NotificationKind::PlanComplete, title, format!("{cards}: {}", p.goal));
            }
        }
        if let Some(mut over) = svc.over_day_budget().or_log("read.over_day_budget") {
            for key in sorted(self.budgets.update(over.keys().cloned())) {
                let reason = over.remove(&key).unwrap_or_default();
                found.add(NotificationKind::DayBudget, notice::budget_title(&key), reason);
            }
        }
        self.look_idle(svc, projects, now, &mut found);
        found.list
    }

    /// The projects whose `IDLE_SECS` end between two changes of the database.
    pub fn idle(&mut self, svc: &Service, gui: &GuiConfig, projects: &[Project], now: i64) -> Vec<Notice> {
        let mut found = Found::new(gui);
        if self.idle.due(now) {
            self.look_idle(svc, projects, now, &mut found);
        }
        found.list
    }

    fn look_idle(&mut self, svc: &Service, projects: &[Project], now: i64, found: &mut Found) {
        let Some(working) = svc.working_projects().or_log("read.working_projects") else { return };
        // The human paused the project or archived it: that is no news.
        let busy = |key: &str| {
            projects.iter().find(|p| p.key == key && !p.paused)?;
            journal::found("read.agent_work", svc.has_agent_work(key))
        };
        for key in self.idle.update(working, now, busy) {
            let id = projects.iter().find(|p| p.key == key).map(|p| p.id);
            let waiting = svc.count_tasks(id, "status:awaiting_human,review").or_log("read.count_tasks");
            let body = match waiting.unwrap_or_default() {
                0 => "No card waits for you".to_string(),
                1 => "1 card waits for you".to_string(),
                n => format!("{n} cards wait for you"),
            };
            found.add(NotificationKind::AgentsIdle, format!("The agents of {key} have no work"), body);
        }
    }

    /// The agents that failed and the usage limits of the agent CLIs (P-56). The runs with the same text
    /// are one limit.
    pub fn runs(&mut self, gui: &GuiConfig, runs: &Runs, now: i64) -> Vec<Notice> {
        let mut found = Found::new(gui);
        let failed = || runs.cards.values().filter(|r| r.state == RunState::Failed);
        let new = self.failed_runs.update(failed().map(|r| r.id));
        let mut new: Vec<&Run> = failed().filter(|r| new.contains(&r.id)).collect();
        new.sort_by_key(|r| r.id);
        for run in new {
            let title = notice::failed_title(&run.choice.agent, &run.reference);
            found.add(NotificationKind::AgentFailed, title, run.reason.as_str());
        }
        let limited =
            runs.cards.values().filter(|r| r.state == RunState::Queued && r.resume_at.is_some_and(|at| at > now));
        for text in sorted(self.limits.update(limited.map(|r| r.reason.clone()))) {
            found.add(NotificationKind::UsageLimit, notice::LIMIT_TITLE, text);
        }
        found.list
    }

    /// The runs that became quiet (P-57). `quiet` has the time of the last sign of each quiet run.
    pub fn quiet(&mut self, gui: &GuiConfig, runs: &Runs, quiet: &HashMap<i64, i64>, now: i64) -> Vec<Notice> {
        let mut found = Found::new(gui);
        for run in runs.all().filter(|r| !self.quiet.contains(&r.id)) {
            if let Some(since) = quiet.get(&run.id) {
                let title = format!("{} is quiet on {}", run.choice.agent, run.reference);
                found.add(NotificationKind::AgentQuiet, title, format!("No activity for {}", age(*since, now)));
            }
        }
        self.quiet = quiet.keys().copied().collect();
        found.list
    }

    /// Each new pair of cards that change the same files (P-59).
    pub fn conflicts(&mut self, svc: &Service, gui: &GuiConfig, conflicts: &Conflicts) -> Vec<Notice> {
        let mut found = Found::new(gui);
        let mut texts = pairs(conflicts, |id| Some(svc.task_by_id(id).or_log("read.task")??.reference));
        for pair in sorted(self.conflicts.extend(texts.keys().cloned())) {
            if let Some(text) = texts.remove(&pair) {
                found.add(NotificationKind::CardConflict, format!("{} and {}", pair.0, pair.1), text);
            }
        }
        found.list
    }

    /// The new drafts of the open plans and the plans that failed.
    pub fn plans(&mut self, gui: &GuiConfig, plans: &[Plan]) -> Vec<Notice> {
        let mut found = Found::new(gui);
        let revisions = plans.iter().map(|p| (p.id, p.revision)).collect();
        if let Some(old) = self.revisions.replace(revisions) {
            for p in plans.iter().filter(|p| p.revision > old.get(&p.id).copied().unwrap_or(0)) {
                let (title, body) = notice::plan_ready(&p.project, p.items.len());
                found.add(NotificationKind::PlanReady, title, body);
            }
        }
        let failed = || plans.iter().filter(|p| p.state == PlanState::Failed);
        let new = self.failed_plans.update(failed().map(|p| p.id));
        for p in failed().filter(|p| new.contains(&p.id)) {
            found.add(NotificationKind::PlanFailed, notice::plan_failed_title(&p.project), p.reason.as_str());
        }
        found.list
    }

    /// The agents of the schedules that failed or ended. `runs` has the ones of `Service::open_schedule_runs`,
    /// `agent` gives the name of an agent.
    pub fn schedules(
        &mut self,
        svc: &Service,
        gui: &GuiConfig,
        runs: &[ScheduleRun],
        agent: impl Fn(&ScheduleRun) -> String,
    ) -> Vec<Notice> {
        let mut found = Found::new(gui);
        let failed = || runs.iter().filter(|r| r.state == ScheduleState::Failed);
        let new = self.failed_schedules.update(failed().map(|r| r.id));
        for run in failed().filter(|r| new.contains(&r.id)) {
            found.add(NotificationKind::ScheduleFailed, notice::schedule_failed_title(&run.name), run.reason.as_str());
        }
        // An agent that ended with no error is not in the list anymore.
        let active = runs.iter().filter(|r| r.state.active()).map(|r| r.id).collect();
        let old = std::mem::replace(&mut self.active_schedules, active);
        for id in sorted(old).into_iter().filter(|id| !runs.iter().any(|r| r.id == *id)) {
            let run = journal::found("read.schedule_run", svc.schedule_run(id));
            if let Some(run) = run.filter(|r| r.state == ScheduleState::Done) {
                let title = format!("The schedule {} finished", run.name);
                found.add(NotificationKind::ScheduleDone, title, format!("{} in {}", agent(&run), run.project));
            }
        }
        found.list
    }

    /// The pull requests with a new problem (P-93).
    pub fn requests<'a>(
        &mut self,
        gui: &GuiConfig,
        requests: impl IntoIterator<Item = &'a CardRequest>,
    ) -> Vec<Notice> {
        let mut found = Found::new(gui);
        let bad: Vec<&CardRequest> =
            requests.into_iter().filter(|q| q.new_problem() || q.state == RequestState::Closed).collect();
        let keys = bad.iter().map(|q| (q.id, format!("{}{}", q.state.as_str(), q.problems)));
        for (id, _) in sorted(self.requests.update(keys)) {
            if let Some(q) = bad.iter().find(|q| q.id == id) {
                found.add(NotificationKind::RequestProblem, q.reference.as_str(), format!("{}: {}", q.url, q.text()));
            }
        }
        found.list
    }

    /// Makes the current cards the start of the next comparison. A write of the human calls it, so it
    /// never sounds. A read error keeps the old cards: with no cards, each expired lease sounds again.
    pub fn reset_sounds(&mut self, svc: &Service, now: i64) {
        if let Some(cards) = svc.open_task_states().or_log("read.open_task_states") {
            self.sounds = Some((cards, now));
        }
    }

    /// The sounds of a change of the database. Call it after `events`: the moves of the human do not sound.
    pub fn sounds(&mut self, svc: &Service, now: i64) -> Vec<SoundEvent> {
        let Some(new) = svc.open_task_states().or_log("read.open_task_states") else { return Vec::new() };
        let events = match &self.sounds {
            Some((old, old_now)) => sound_events(old, &new, *old_now, now, &self.silent),
            None => Vec::new(),
        };
        self.sounds = Some((new, now));
        events
    }

    /// The leases that expired with no change of the database.
    pub fn lease_sounds(&mut self, now: i64) -> Vec<SoundEvent> {
        let Some((cards, at)) = self.sounds.as_mut().filter(|(_, at)| *at != now) else { return Vec::new() };
        let events = sound_events(cards, cards, *at, now, &[]);
        *at = now;
        events
    }
}

/// The question of the agent, or the title of the card.
fn waiting_body(svc: &Service, task: Task) -> String {
    let detail = (task.status == Status::AwaitingHuman)
        .then(|| journal::found("read.task_detail", svc.task_detail(&task.reference)))
        .flatten();
    match detail {
        Some(d) => notice::question_text(&d.comment_list, &task.title),
        None => task.title,
    }
}

/// The items in one order, so that the notifications do not change their order.
fn sorted<T: Ord>(items: HashSet<T>) -> Vec<T> {
    let mut items: Vec<T> = items.into_iter().collect();
    items.sort();
    items
}

/// The items of the last read. `None` before the first read.
struct Seen<T>(Option<HashSet<T>>);

impl<T> Default for Seen<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T: Eq + Hash + Clone> Seen<T> {
    /// Saves the items and gives the ones that the last read did not have.
    fn update(&mut self, items: impl IntoIterator<Item = T>) -> HashSet<T> {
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

/// A sound that the board plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoundEvent {
    /// An agent asked a question: the task moved to `awaiting_human`.
    Question,
    /// An agent finished a task: the task moved to `review`.
    Review,
    /// The lease of a task expired (2 h without a signal from the owner agent).
    Lease,
}

fn is_agent(owner: &str) -> bool {
    owner != HUMAN
}

/// The sounds for the change from the state `old` at `old_now` to the state `new` at `now`.
/// It does not sound for a move to `awaiting_human` or `review` that an agent did not do:
/// a task with a human owner, or a task in `human_moved`.
pub fn sound_events(
    old: &[TaskState],
    new: &[TaskState],
    old_now: i64,
    now: i64,
    human_moved: &[String],
) -> Vec<SoundEvent> {
    let old_by: HashMap<&str, &TaskState> = old.iter().map(|t| (t.reference.as_str(), t)).collect();
    let mut events = Vec::new();
    for t in new {
        let old_task = old_by.get(t.reference.as_str()).copied();
        if let Some(o) = old_task
            && o.status != t.status
            && t.owner.as_deref().is_some_and(is_agent)
            && !human_moved.contains(&t.reference)
        {
            match t.status {
                Status::AwaitingHuman => events.push(SoundEvent::Question),
                Status::Review => events.push(SoundEvent::Review),
                _ => {}
            }
        }
        // The lease sound is only for a task in doing, as the warning on the card (P-15).
        if let (Some(owner), Some(lease)) = (t.owner.as_deref(), t.lease_at)
            && t.status == Status::Doing
            && is_agent(owner)
            && lease_expired(lease, now)
            && !old_task.is_some_and(|o| o.lease_at == Some(lease) && lease_expired(lease, old_now))
        {
            events.push(SoundEvent::Lease);
        }
    }
    events
}

#[cfg(test)]
mod tests {
    use super::*;
    use kartaro_core::LEASE_SECS;
    use kartaro_core::conflicts::Conflict;

    fn state(reference: &str, status: Status, owner: Option<&str>, lease_at: Option<i64>) -> TaskState {
        TaskState { reference: reference.into(), status, owner: owner.map(String::from), lease_at }
    }

    #[test]
    fn question_and_review_from_an_agent() {
        let old = vec![state("api#1", Status::Doing, Some("claude"), None)];
        let new = vec![state("api#1", Status::AwaitingHuman, Some("claude"), None)];
        assert_eq!(sound_events(&old, &new, 0, 0, &[]), vec![SoundEvent::Question]);
        let new = vec![state("api#1", Status::Review, Some("claude"), None)];
        assert_eq!(sound_events(&old, &new, 0, 0, &[]), vec![SoundEvent::Review]);
        // A human moved the agent task with the CLI: no sound.
        assert!(sound_events(&old, &new, 0, 0, &["api#1".to_string()]).is_empty());
    }

    #[test]
    fn no_sound_for_a_human_or_without_a_change() {
        let old = vec![state("api#1", Status::Doing, None, None)];
        let new = vec![state("api#1", Status::Review, None, None)];
        assert!(sound_events(&old, &new, 0, 0, &[]).is_empty());
        let old = vec![state("api#1", Status::Doing, Some("human"), None)];
        let new = vec![state("api#1", Status::AwaitingHuman, Some("human"), None)];
        assert!(sound_events(&old, &new, 0, 0, &[]).is_empty());
        let same = vec![state("api#1", Status::Review, Some("claude"), None)];
        assert!(sound_events(&same, &same, 0, 0, &[]).is_empty());
        let gone = vec![state("api#1", Status::Review, Some("claude"), None)];
        assert!(sound_events(&gone, &[], 0, 0, &[]).is_empty());
    }

    #[test]
    fn lease_sounds_when_it_expires_only_once() {
        let lease = 1000;
        let old = vec![state("api#1", Status::Doing, Some("claude"), Some(lease))];
        assert!(sound_events(&old, &old, lease + 100, lease + LEASE_SECS + 1, &[]).contains(&SoundEvent::Lease));
        assert!(sound_events(&old, &old, lease + LEASE_SECS + 1, lease + LEASE_SECS + 2, &[]).is_empty());
        let renewed = vec![state("api#1", Status::Doing, Some("claude"), Some(lease + 500))];
        assert!(sound_events(&old, &renewed, lease + LEASE_SECS + 1, lease + LEASE_SECS + 2, &[]).is_empty());
        let human = vec![state("api#1", Status::Doing, Some("human"), Some(lease))];
        assert!(sound_events(&human, &human, lease + 100, lease + LEASE_SECS + 1, &[]).is_empty());
        // A task in review does not sound when its lease expires.
        let review = vec![state("api#1", Status::Review, Some("claude"), Some(lease))];
        assert!(sound_events(&review, &review, lease + 100, lease + LEASE_SECS + 1, &[]).is_empty());
    }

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
