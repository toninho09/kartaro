//! The workflow in the board: the dispatcher, the mark of a card and the runs in
//! the task dialog.
//! Doc: docs/gui/agents/workflow.md

use kartaro_core::alert::notice;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{AnyElement, Context, SharedString, div, px};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::config::{Config, NotificationKind, RunMode};
use kartaro_core::conflicts::{Conflicts, Detector};
use kartaro_core::dispatch::{self, Dispatcher, TerminalStart, Tick};
use kartaro_core::journal::{self, OrLog};
use kartaro_core::{
    Actor, AgentSession, Error, ReviewerProgress, ReviewerState, RuleKind, Run, RunState, Service, SessionOwner, Spent,
    TaskDetail, age, connect, db, now, platform,
};

use super::windows::update_main;
use super::{KartaroApp, section_label, tooltip_text};
use crate::theme;

/// The shortest time between two steps. It collects the writes that come together.
const LOOK: Duration = Duration::from_secs(1);

/// The dispatcher and its own database connection. It works on a background thread, because it
/// runs git and waits for the write lock.
struct Worker {
    svc: Service,
    dispatcher: Dispatcher,
    version: i64,
    /// The time of the next step when the database does not change (`Dispatcher::pause`).
    next: Option<Instant>,
    detector: Detector,
}

/// The result of a step.
struct StepResult {
    /// The runs that need a terminal.
    started: Vec<TerminalStart>,
    /// Why the other cards wait.
    waiting: HashMap<i64, String>,
    /// The IDs of these cards, in the start order, project after project.
    queue_order: Vec<i64>,
    /// The cards that the workflow starts next, by task ID.
    next_cards: HashSet<i64>,
    /// The open conversations that a new run continues.
    close: Vec<AgentSession>,
    /// The runs with no sign of work, and the time of the last sign.
    /// `None` when the look failed.
    quiet: Option<HashMap<i64, i64>>,
    /// `None` when the look failed.
    conflicts: Option<Conflicts>,
    /// What failed. The other parts of the result are correct.
    errors: Vec<String>,
}

impl Worker {
    fn new() -> Result<Self, Error> {
        let exe = connect::kartaro_exe()?;
        let svc = Service::open(&db::default_db_path())?;
        Ok(Self {
            svc,
            dispatcher: Dispatcher::new(db::home_dir(), exe, true, None),
            version: -1,
            next: None,
            detector: Detector::default(),
        })
    }

    /// `None` when there is nothing to do.
    fn step(&mut self, config: &Config) -> Result<Option<StepResult>, Error> {
        let version = self.svc.data_version()?;
        if version == self.version && self.next.is_some_and(|at| Instant::now() < at) {
            return Ok(None);
        }
        // After an error, the next call tries again.
        (self.version, self.next) = (version, None);
        // The default agent must be an installed one. The first read of the PATH can take some seconds.
        let mut config = config.clone();
        config.find_agents(platform::login_shell_path());
        let config = &config;
        let Tick { started, mut errors } = self.dispatcher.tick(&mut self.svc, config);
        let mut check = |op: &str, e: Error| {
            journal::error("dispatcher", op, &e);
            errors.push(format!("{op}: {e}"));
        };
        let (mut waiting, mut next_cards, mut close) = (HashMap::new(), HashSet::new(), Vec::new());
        let mut queue_order = Vec::new();
        // An error here must not drop `started`: these runs wait for their terminals.
        for p in self.svc.list_projects().map_err(|e| check("projects", e)).unwrap_or_default() {
            match dispatch::queue(&self.svc, &p.key, config) {
                Ok(queue) => {
                    match dispatch::next_card(&self.svc, &p.key, &queue) {
                        Ok(Some(id)) => {
                            next_cards.insert(id);
                        }
                        Ok(None) => {}
                        Err(e) => check(&p.key, e),
                    }
                    for c in queue {
                        close.extend(c.open_conversation().cloned());
                        if let Some(reason) = c.blocked {
                            queue_order.push(c.task_id);
                            waiting.insert(c.task_id, reason);
                        }
                    }
                }
                Err(e) => check(&p.key, e),
            }
        }
        let quiet = dispatch::quiet_runs(&self.svc, &db::home_dir(), config.quiet_minutes);
        let quiet = quiet.map_err(|e| check("quiet runs", e)).ok();
        let conflicts = self.detector.look(&self.svc).cloned().map_err(|e| check("conflicts", e)).ok();
        let pause = self.dispatcher.pause(&self.svc).map_err(|e| check("pause", e)).ok();
        if errors.is_empty() {
            self.next = pause.map(|pause| Instant::now() + pause);
        }
        Ok(Some(StepResult { started, waiting, queue_order, next_cards, close, quiet, conflicts, errors }))
    }
}

/// The reviewers that approved the present round.
pub(super) fn approved_count(reviewers: &[ReviewerProgress]) -> usize {
    reviewers.iter().filter(|r| r.state == ReviewerState::Approved).count()
}

fn reviewer_icon(state: ReviewerState, cx: &gpui::App) -> Icon {
    let run = match state {
        ReviewerState::ToDo => RunState::Queued,
        ReviewerState::Working => RunState::Running,
        ReviewerState::Approved => RunState::Done,
        ReviewerState::Changes => {
            return Icon::new(Lucide::MessageSquare).xsmall().text_color(theme::question_color());
        }
        ReviewerState::Failed => RunState::Failed,
    };
    run_icon(run, cx)
}

pub(super) fn run_icon(state: RunState, cx: &gpui::App) -> Icon {
    let (icon, color) = match state {
        RunState::Queued => (Lucide::Clock, cx.theme().muted_foreground),
        RunState::Starting | RunState::Running => {
            (Lucide::LoaderCircle, theme::status_color(kartaro_core::Status::Doing, cx))
        }
        RunState::Waiting => (Lucide::Clock, theme::question_color()),
        RunState::Done => (Lucide::CircleCheck, theme::hex(theme::GREEN)),
        RunState::Failed => (Lucide::TriangleAlert, cx.theme().danger),
        RunState::Cancelled => (Lucide::CircleX, cx.theme().muted_foreground),
    };
    Icon::new(icon).xsmall().text_color(color)
}

impl KartaroApp {
    /// The label of a run, for example `review by claude: running`. A member shows with its CLI.
    pub(super) fn run_text(&self, run: &Run) -> String {
        let agent = match run.choice.member {
            Some(_) => self.agent_name(&run.choice.agent, run.choice.member),
            None => run.choice.text(),
        };
        let mut text = format!("{} by {}: {}", run.rule.as_str(), agent, run.state.as_str());
        if let Some(verdict) = run.verdict {
            text += &format!(" ({})", verdict.as_str());
        }
        if !run.reason.is_empty() {
            text += &format!(" ({})", run.reason);
        }
        text
    }

    /// For example `Reviewer (Ana · Claude Code): approved`.
    fn reviewer_text(&self, r: &ReviewerProgress) -> String {
        let agent = match r.member {
            Some(_) => self.agent_name(&r.agent, r.member),
            None => r.agent.clone(),
        };
        format!("{} ({agent}): {}", r.name, r.state.text())
    }

    /// Starts the loop of the dispatcher. `changes` has a message for each change of the database and
    /// each few seconds (`watch_database`).
    pub(super) fn start_dispatcher(&self, changes: async_channel::Receiver<()>, cx: &mut Context<Self>) {
        // The main window can change, so each step looks for it.
        cx.spawn(async move |_, cx| {
            let mut worker: Option<Worker> = None;
            let mut last_error = String::new();
            loop {
                cx.background_executor().timer(LOOK).await;
                let Some(config) = update_main(cx, |this, _| this.config.clone()) else { break };
                let mut current = worker.take();
                let (back, result) = cx
                    .background_executor()
                    .spawn(async move {
                        if current.is_none() {
                            match Worker::new() {
                                Ok(new) => current = Some(new),
                                Err(e) => return (None, Err(e)),
                            }
                        }
                        let result = current.as_mut().map_or(Ok(None), |w| w.step(&config));
                        (current, result)
                    })
                    .await;
                worker = back;
                let updated = update_main(cx, |this, cx| {
                    match result {
                        Ok(Some(StepResult {
                            started,
                            waiting,
                            queue_order,
                            next_cards,
                            close,
                            quiet,
                            conflicts,
                            errors,
                        })) => {
                            let quiet = quiet.unwrap_or_else(|| this.quiet_runs.clone());
                            if let Some(conflicts) = &conflicts {
                                this.warn_conflicts(conflicts);
                            }
                            let conflicts = conflicts.unwrap_or_else(|| this.conflicts.clone());
                            for conversation in &close {
                                this.close_conversation(conversation, cx);
                            }
                            for start in started.into_iter().filter(|(run, _)| !run.in_background()) {
                                this.open_run_terminal(start, cx);
                            }
                            this.warn_quiet(&quiet);
                            let mut changed = false;
                            if this.quiet_runs != quiet || this.conflicts != conflicts {
                                this.quiet_runs = quiet;
                                this.conflicts = conflicts;
                                changed = true;
                                cx.notify();
                            }
                            if this.run_waiting != waiting
                                || this.queue_order != queue_order
                                || this.next_cards != next_cards
                            {
                                this.run_waiting = waiting;
                                this.queue_order = queue_order;
                                this.next_cards = next_cards;
                                changed = true;
                                this.reload_agents();
                                cx.notify();
                            }
                            if changed {
                                this.share_flow(cx);
                            }
                            // The same errors show one time.
                            let text = errors.join("; ");
                            if !text.is_empty() && text != last_error {
                                this.error(format!("workflow: {text}"), cx);
                            }
                            last_error = text;
                        }
                        Ok(None) => {}
                        // The loop tries again. The same error shows one time.
                        Err(e) => {
                            let text = format!("workflow: {e}");
                            if text != last_error {
                                this.error(text.clone(), cx);
                                last_error = text;
                            }
                        }
                    }
                    // Also with no step: a terminal becomes idle with no change of the database.
                    this.close_finished_terminals(cx);
                });
                if updated.is_none() || changes.recv().await.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Opens the terminal of a run. It does not open a dialog and does not take the focus.
    fn open_run_terminal(&mut self, (run, program): TerminalStart, cx: &mut Context<Self>) {
        let title = format!("{} {}", run.choice.agent, run.reference);
        let folder = run.folder.clone().map_or_else(kartaro_core::platform::root_dir, Into::into);
        let agent = (run.project.clone(), Some(run.reference.clone()));
        match self.start_terminal(title, &folder, Some(program), Some(agent), cx) {
            Some(id) => {
                if let Some(t) = self.terminal(id, cx) {
                    t.update(cx, |t, _| t.run = Some(run.id));
                }
            }
            None => {
                if let Err(e) = self.svc.end_run(run.id, "cannot start the terminal") {
                    self.error(e.to_string(), cx);
                }
            }
        }
        cx.notify();
    }

    /// Reads the runs that the board shows. A new failure sends a notification.
    pub(super) fn reload_runs(&mut self) {
        self.review_branches = self.svc.review_branches().or_log("read.review_branches").unwrap_or_default();
        self.agent_approvals = self.svc.agent_approvals().or_log("read.agent_approvals").unwrap_or_default();
        self.review_progress = self.svc.review_progress().or_log("read.review_progress").unwrap_or_default();
        self.merge_queue = self.svc.merge_queue().or_log("read.merge_queue").unwrap_or_default();
        self.held_merges = self.svc.held_merges().or_log("read.held_merges").unwrap_or_default();
        self.reload_requests();
        let Some(runs) = self.svc.board_runs().or_log("read.board_runs") else { return };
        // A run that the coordinator works on is news when the coordinator does not solve it.
        let is_failed = |r: &&Run| r.state == RunState::Failed && !self.held.cards.contains(&r.task_id);
        let failed: HashSet<i64> = runs.iter().filter(is_failed).map(|r| r.id).collect();
        if let Some(old) = self.failed_runs.replace(failed) {
            for run in runs.iter().filter(is_failed).filter(|r| !old.contains(&r.id)) {
                let title = notice::failed_title(&run.choice.agent, &run.reference);
                self.notify_if(NotificationKind::AgentFailed, title, run.reason.clone());
            }
        }
        self.warn_limits(&runs);
        self.board_runs = runs.into_iter().map(|r| (r.task_id, r)).collect();
        let mut others = self.svc.active_runs().or_log("read.active_runs").unwrap_or_default();
        others.retain(|r| self.board_runs.get(&r.task_id).is_some_and(|shown| shown.id != r.id));
        self.other_runs = others;
    }

    /// The run that each card shows, and the other active runs.
    pub(super) fn all_runs(&self) -> impl Iterator<Item = &Run> {
        self.board_runs.values().chain(&self.other_runs)
    }

    /// Sends a notification for each run that is quiet now and was not at the last step.
    fn warn_quiet(&self, quiet: &HashMap<i64, i64>) {
        for run in self.all_runs().filter(|r| !self.quiet_runs.contains_key(&r.id)) {
            if let Some(since) = quiet.get(&run.id) {
                let title = format!("{} is quiet on {}", run.choice.agent, run.reference);
                let body = format!("No activity for {}", age(*since, now()));
                self.notify_if(NotificationKind::AgentQuiet, title, body);
            }
        }
    }

    /// For example `no activity for 20m`, for a run with no sign of work.
    pub(super) fn quiet_text(&self, run: &Run) -> Option<String> {
        self.quiet_runs.get(&run.id).map(|since| format!("no activity for {}", age(*since, now())))
    }

    /// The mark of a card whose branch changes the same files as another card.
    pub(super) fn conflict_mark(&self, task_id: i64, cx: &gpui::App) -> Option<AnyElement> {
        let list = self.conflicts.get(&task_id)?;
        let color = if list.iter().any(|c| c.real) { cx.theme().danger } else { cx.theme().muted_foreground };
        let text = list.iter().map(|c| c.text()).collect::<Vec<_>>().join("\n");
        let icon = Icon::new(Lucide::GitCompare).xsmall().text_color(color);
        let mark = div().id(("card-conflict", task_id as u64)).flex_none().tooltip(tooltip_text(text)).child(icon);
        Some(mark.into_any_element())
    }

    /// The mark of the review of a card. With 2 or more reviewers, the count of approvals, for example
    /// `1/3`. The green `BadgeCheck` shows only when all of them approved. It sits on a tint of
    /// green, so it is not the check of the code next to it.
    pub(super) fn approval_mark(&self, task_id: i64, cx: &gpui::App) -> Option<AnyElement> {
        let progress = self.review_progress.get(&task_id);
        let count = progress.map(|list| {
            let lines = list.iter().map(|r| self.reviewer_text(r));
            let tip = lines.collect::<Vec<_>>().join("\n");
            let text = format!("{}/{}", approved_count(list), list.len());
            let color = cx.theme().muted_foreground;
            let mark = div().id(("card-reviewers", task_id as u64)).flex_none().text_xs().text_color(color);
            mark.tooltip(tooltip_text(tip)).child(text)
        });
        let seal = self.agent_approvals.get(&task_id).map(|agents| {
            let mut tip = match progress {
                Some(list) => {
                    let names = list.iter().map(|r| r.name.as_str()).collect::<Vec<_>>().join(", ");
                    format!("Approved by the reviewers {names}")
                }
                None => format!("Approved by the reviewer {}", agents.join(", ")),
            };
            if self.held_merges.contains(&task_id) {
                tip += ". Waits for your merge";
            }
            let green = theme::hex(theme::GREEN);
            let icon = Icon::new(Lucide::BadgeCheck).small().text_color(theme::text_color(green, cx));
            let mark = div().id(("card-approval", task_id as u64)).flex_none().p(px(2.)).rounded(px(4.));
            mark.bg(green.opacity(0.14)).tooltip(tooltip_text(tip)).child(icon)
        });
        if count.is_none() && seal.is_none() {
            return None;
        }
        Some(h_flex().flex_none().gap_1().children(count).children(seal).into_any_element())
    }

    /// The mark of a card: the run, or why the workflow does not start it yet.
    pub(super) fn run_mark(&self, task_id: i64, cx: &gpui::App) -> Option<AnyElement> {
        let waiting = self.run_waiting.get(&task_id);
        let (icon, text) = match (self.board_runs.get(&task_id), waiting) {
            (Some(run), _) => match self.quiet_text(run) {
                Some(quiet) => {
                    let icon = Icon::new(Lucide::TriangleAlert).xsmall().text_color(theme::question_color());
                    (icon, format!("Workflow: {}, {quiet}", self.run_text(run)))
                }
                None => (run_icon(run.state, cx), format!("Workflow: {}", self.run_text(run))),
            },
            (None, Some(reason)) => (run_icon(RunState::Queued, cx), format!("Workflow: {reason}")),
            _ => return None,
        };
        Some(
            div()
                .id(("card-run", task_id as u64))
                .flex_none()
                .tooltip(tooltip_text(text))
                .child(icon)
                .into_any_element(),
        )
    }

    /// "Send to author" and "Send to reviewer" of the card menu.
    pub(super) fn send_to_agent(&mut self, reference: &str, rule: RuleKind, cx: &mut Context<Self>) {
        // The default agent must be an installed one, as for a start by the dispatcher.
        let mut config = self.config.clone();
        config.find_agents(platform::login_shell_path());
        self.write(cx, |svc| svc.send_to_agent(&Actor::Human, reference, rule, &config));
    }

    /// The "Log", "Stop", "Continue" and "Start over" buttons of a run ("Try again" when the agent cannot continue). Only the `latest` run of a card can start again.
    pub(super) fn run_buttons(&self, run: &Run, latest: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let id = run.id;
        let mut buttons = Vec::new();
        let log = dispatch::log_path(&db::home_dir(), id);
        // The cleanup deletes old logs.
        if run.mode == RunMode::Acp && run.state != RunState::Queued {
            let button = Button::new(("run-talk", id as u64)).label("Conversation").ghost().xsmall();
            let show = cx.listener(move |this, _, window, cx| this.show_talk_of(SessionOwner::Run(id), window, cx));
            buttons.push(button.on_click(show).into_any_element());
        }
        if run.headless() && run.state != RunState::Queued && log.exists() {
            let button = Button::new(("run-log", id as u64)).label("Log").ghost().xsmall();
            buttons.push(button.on_click(move |_, _, cx| cx.open_with_system(&log)).into_any_element());
        }
        if run.state == RunState::Queued && run.resume_at.is_some() {
            let start = cx.listener(move |this, _, _, cx| {
                this.write(cx, |svc| svc.retry_run(&Actor::Human, id, None));
            });
            let button = Button::new(("run-start-now", id as u64)).label("Start now").outline().xsmall();
            let button = button.tooltip("Do not wait for the usage limit");
            buttons.push(button.on_click(start).into_any_element());
        }
        if run.state.active() {
            let button = Button::new(("run-stop", id as u64)).label("Stop").outline().xsmall();
            let stop = cx.listener(move |this, _, _, cx| {
                if this.write(cx, |svc| svc.cancel_run(&Actor::Human, id)) {
                    cx.background_spawn(async move { dispatch::stop_orphan(&db::home_dir(), id) }).detach();
                }
            });
            buttons.push(button.on_click(stop).into_any_element());
        } else if latest && matches!(run.state, RunState::Failed | RunState::Cancelled) {
            // A review run keeps its values. Only the author calculates them again.
            let over = if run.rule == RuleKind::Review {
                "The agent starts with a new conversation"
            } else {
                "The agent starts a new conversation with the present agent and model of the card"
            };
            let mut add = |key: &'static str, label: &'static str, tip: &'static str, fresh: bool| {
                let retry = cx.listener(move |this, _, _, cx| {
                    // The present configuration gives the agent and its options.
                    // The default agent must be an installed one, as for `send_to_agent`.
                    let config = fresh.then(|| {
                        let mut config = this.config.clone();
                        config.find_agents(platform::login_shell_path());
                        config
                    });
                    this.write(cx, |svc| svc.retry_run(&Actor::Human, id, config.as_ref()));
                });
                let button = Button::new((key, id as u64)).label(label).tooltip(tip).outline().xsmall();
                buttons.push(button.on_click(retry).into_any_element());
            };
            if run.can_continue {
                add("run-continue", "Continue", "The agent keeps its conversation", false);
                add("run-retry", "Start over", over, true);
            } else {
                add("run-retry", "Try again", over, true);
            }
        }
        buttons
    }

    /// The runs of the open task, newest first, with their buttons.
    pub(super) fn runs_section(&self, d: &TaskDetail, cx: &mut Context<Self>) -> Option<AnyElement> {
        let waiting = self.run_waiting.get(&d.task.id);
        if d.runs.is_empty() && waiting.is_none() {
            return None;
        }
        let (muted, now) = (cx.theme().muted_foreground, now());
        let mut list = v_flex().gap_1p5();
        if let Some(reason) = waiting {
            let icon = run_icon(RunState::Queued, cx);
            list = list.child(h_flex().gap_2().text_sm().child(icon).child(format!("Not started: {reason}")));
        }
        for r in self.review_progress.get(&d.task.id).into_iter().flatten() {
            let agent = self.agent_name(&r.agent, r.member);
            let id = SharedString::from(format!("reviewer-member-{}", r.name));
            let text = member_text(id, self.reviewer_text(r), &agent, r.member, cx);
            let row = h_flex().gap_2().text_sm().child(reviewer_icon(r.state, cx));
            list = list.child(row.child(div().min_w_0().child(text)));
        }
        for (i, run) in d.runs.iter().enumerate() {
            let member = run.choice.member;
            let agent = self.agent_name(&run.choice.agent, member);
            let id = SharedString::from(format!("run-member-{}", run.id));
            let text = member_text(id, self.run_text(run), &agent, member, cx);
            let mut row = h_flex()
                .gap_2()
                .text_sm()
                .child(run_icon(run.state, cx))
                .child(div().min_w_0().child(text))
                .child(div().flex_none().text_xs().text_color(muted).child(format!("{} ago", age(run.started_at, now))))
                .children(run.sandbox.then(|| sandbox_mark(cx)))
                .child(div().flex_1());
            row = row.children(self.run_buttons(run, d.is_latest_run(run.id), cx));
            list = list.child(row);
            if let Some(text) = d.spent.get(&run.id).and_then(Spent::text) {
                list = list.child(div().pl_6().text_xs().text_color(muted).child(text));
            }
            if let Some(branch) = run.branch.as_ref().filter(|_| i == 0) {
                let text: SharedString = format!("Branch {branch}").into();
                list = list.child(div().pl_6().text_xs().text_color(muted).child(text));
            }
        }
        // With "Run agent", the total is not the sum of the runs that show.
        if d.total_spent.sessions > 0 && (d.spent.len() > 1 || d.conversation.is_some()) {
            let text = d.total_spent.text().map(|text| format!("Total: {text}"));
            list = list.children(text.map(|text| div().text_xs().text_color(muted).child(text)));
        }
        Some(v_flex().gap_2().child(section_label("Workflow", cx)).child(list).into_any_element())
    }
}

/// `text`, where the name `agent` of a member opens the page of the member.
pub(super) fn member_text(
    id: impl Into<gpui::ElementId>,
    text: String,
    agent: &str,
    member: Option<i64>,
    cx: &mut Context<KartaroApp>,
) -> AnyElement {
    let place = member.and_then(|m| Some((m, text.find(agent)?)));
    let Some((member, start)) = place else { return div().child(text).into_any_element() };
    let range = start..start + agent.len();
    let style = gpui::HighlightStyle { color: Some(cx.theme().primary), ..Default::default() };
    let styled = gpui::StyledText::new(text).with_highlights([(range.clone(), style)]);
    let app = cx.entity().downgrade();
    gpui::InteractiveText::new(id, styled)
        .on_click(vec![range], move |_, window, cx| {
            let _ = app.update(cx, |this, cx| this.open_member(member, window, cx));
        })
        .into_any_element()
}

/// The mark of a run whose agent started in the sandbox.
fn sandbox_mark(cx: &gpui::App) -> AnyElement {
    div()
        .id("run-sandbox")
        .flex_none()
        .px_1()
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(cx.theme().border)
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child("Sandbox")
        .into_any_element()
}
