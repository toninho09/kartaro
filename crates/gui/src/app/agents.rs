//! The "Agents" view (G-110): each agent at work in all the projects, the runs that need the
//! human, the cards in the queue and the last ended runs.
//! Doc: docs/gui/agents/views.md

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, SharedString, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::journal::OrLog;
use kartaro_core::run::HeadlessAgent;
use kartaro_core::{
    AgentUsage, RuleKind, Run, RunState, ScheduleRun, ScheduleState, SessionOwner, Status, Task, age, db, dispatch,
    lease_expired, now, run,
};

use super::terminals::TerminalState;
use super::widgets::cost_label;
use super::workflow::run_icon;
use super::{KartaroApp, Scope, count_pill, owner_chip, tooltip_text};
use crate::theme;
use crate::theme::px;

/// The time between two reads of the last output lines.
const OUTPUT: Duration = Duration::from_secs(1);
/// The number of ended runs in "Recent".
const RECENT: usize = 20;
/// The most cards of agents that Kartaro did not start.
const EXTERNAL: usize = 50;
/// The time ranges of "Usage", in days.
const USAGE_DAYS: [i64; 2] = [7, 30];

/// The data of the view. A reload fills it while the view is open. `at_work` is always correct,
/// because the sidebar shows its count.
#[derive(Default)]
pub(super) struct AgentsView {
    /// The cards in Doing with an agent: the task ID and the reference.
    at_work: Vec<(i64, String)>,
    /// The cards in Doing of the agents that Kartaro did not start.
    external: Vec<Task>,
    recent: Vec<Run>,
    /// The reference and the title of the cards that wait for the workflow, with the reason.
    queue: Vec<(Task, String)>,
    titles: HashMap<String, String>,
    output: HashMap<Source, String>,
    /// Wakes the loop of the output when the view opens.
    wake: Option<async_channel::Sender<()>>,
    /// The headless agents of "Run agent" (G-120). The loop of the output reads them.
    headless: Vec<HeadlessAgent>,
    /// The runs whose card is complete while the process still works (P-51).
    ending: HashSet<i64>,
    /// The index in `USAGE_DAYS`.
    usage_range: usize,
    usage: Vec<AgentUsage>,
    /// An agent ran in the longest range of `USAGE_DAYS`.
    has_usage: bool,
}

/// Where the last output line comes from.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Source {
    Run(i64),
    Terminal(u64),
    /// The process of a headless "Run agent".
    Process(u32),
}

/// One row of the view.
pub(super) struct Row {
    pub(super) id: SharedString,
    pub(super) icon: AnyElement,
    pub(super) agent: String,
    /// The member of the team and the name of its CLI. With it, the row shows them in place of `agent`.
    pub(super) member: Option<super::members::MemberLabel>,
    pub(super) reference: Option<String>,
    pub(super) title: String,
    pub(super) project: String,
    /// What the agent does, for example `review`.
    pub(super) label: String,
    pub(super) time: String,
    /// Shows before `detail`, on the same line.
    pub(super) mark: Option<AnyElement>,
    /// The last output line, or the reason of a failure.
    pub(super) detail: Option<String>,
    pub(super) danger: bool,
    pub(super) actions: Vec<AnyElement>,
}

/// The rows of the agents, by what they do now.
pub(super) struct AgentRows {
    /// A failure, or an agent that waits for the human.
    pub(super) attention: Vec<Row>,
    pub(super) working: Vec<Row>,
    /// The rows of `working` that wait for a free slot.
    pub(super) queued: HashSet<SharedString>,
    /// The agents of the schedules that did not start.
    scheduled: Vec<Row>,
}

/// The cards, the time, the tokens and the cost of each agent CLI.
pub(super) fn usage_rows(usage: &[AgentUsage], cx: &gpui::App) -> Vec<AnyElement> {
    let row = |(i, u): (usize, &AgentUsage)| {
        let mut facts = vec![format!("{} card{}", u.cards, if u.cards == 1 { "" } else { "s" })];
        if u.returned > 0 {
            facts.push(format!("{} back from review", u.returned));
        }
        facts.extend(u.spent.time_text());
        let tokens = div().text_xs().text_color(cx.theme().muted_foreground).child(u.spent.tokens_text());
        h_flex()
            .gap_3()
            .px_3()
            .py_2()
            .child(div().flex_none().w(px(120.)).child(owner_chip(&u.agent, ("usage-agent", i), cx)))
            .child(v_flex().flex_1().min_w_0().child(div().text_sm().child(facts.join(" · "))).child(tokens))
            .child(div().flex_none().text_sm().children(cost_label(format!("usage-cost-{i}"), u.spent.cost_text())))
            .into_any_element()
    };
    usage.iter().enumerate().map(row).collect()
}

/// The project key of a task reference. An agent of a project has only the key.
fn key_of(reference: &str) -> &str {
    reference.split('#').next().unwrap_or_default()
}

impl KartaroApp {
    /// `true` when the open view has rows of agents.
    fn shows_agents(&self) -> bool {
        matches!(self.scope, Some(Scope::Agents | Scope::Overview))
    }

    /// Starts the loop that reads the last output lines while the view is open.
    pub(super) fn start_agent_output(&mut self, cx: &mut Context<Self>) {
        let (wake, opened) = async_channel::bounded(1);
        self.agents_view.wake = Some(wake);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(OUTPUT).await;
                let sources = this.update(cx, |this, cx| (this.output_sources(cx), this.shows_agents()));
                let Ok((sources, open)) = sources else { break };
                let Some((runs, mut output)) = sources else {
                    // Without the view, the loop has no timer.
                    if !open && opened.recv().await.is_err() {
                        break;
                    }
                    continue;
                };
                let home = db::home_dir();
                let read = cx
                    .background_executor()
                    .spawn(async move {
                        let headless = run::headless_agents(&dispatch::runs_dir(&home));
                        let runs = runs
                            .into_iter()
                            .filter_map(|id| Some((Source::Run(id), dispatch::last_output(&home, id)?)));
                        let agents = headless
                            .iter()
                            .filter_map(|a| Some((Source::Process(a.pid), dispatch::last_output_in(&a.log())?)));
                        let lines = runs.chain(agents).collect::<Vec<_>>();
                        (headless, lines)
                    })
                    .await;
                let (headless, lines) = read;
                output.extend(lines);
                let updated = this.update(cx, |this, cx| {
                    this.agents_view.headless = headless;
                    this.agents_view.output = output;
                    // The times of the rows change too.
                    cx.notify();
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// The headless runs to read, and the last lines of the terminals. `None` when the view is not open.
    fn output_sources(&self, cx: &gpui::App) -> Option<(Vec<i64>, HashMap<Source, String>)> {
        if !self.shows_agents() || self.terminal_open.is_some() || self.plan_page.is_some() {
            return None;
        }
        let runs = self.all_runs().filter(|r| r.headless()).map(|r| r.id).collect();
        let lines = self
            .terminals
            .iter()
            .map(|t| t.read(cx))
            .filter(|t| t.project.is_some())
            .filter_map(|t| Some((Source::Terminal(t.id), t.last_line()?)))
            .collect();
        Some((runs, lines))
    }

    /// Reads the data of the view. `reload_counts` calls it after the runs.
    pub(super) fn reload_agents(&mut self) {
        self.agents_view.at_work = self.svc.agents_at_work().or_log("read.agents_at_work").unwrap_or_default();
        if !self.shows_agents() {
            return;
        }
        if let Some(wake) = &self.agents_view.wake {
            let _ = wake.try_send(());
        }
        let own: HashSet<i64> = self.board_runs.keys().copied().collect();
        self.agents_view.recent =
            self.svc.recent_runs(self.current, RECENT + own.len()).or_log("read.recent_runs").unwrap_or_default();
        self.agents_view.recent.retain(|r| self.board_runs.get(&r.task_id).is_none_or(|b| b.id != r.id));
        self.agents_view.recent.truncate(RECENT);
        let task = |id: i64| self.svc.task_by_id(id).or_log("read.task_by_id").flatten();
        let external = self.agents_view.at_work.iter().filter(|(id, r)| !own.contains(id) && self.in_view(key_of(r)));
        self.agents_view.external = external.take(EXTERNAL).filter_map(|(id, _)| task(*id)).collect();
        let reason = |id: &i64| Some((task(*id)?, self.run_waiting.get(id)?.clone()));
        self.agents_view.queue = self.queue_order.iter().filter_map(reason).collect();
        let usage = |days: i64| {
            self.svc.agent_usage(self.current, now() - days * 86_400).or_log("read.agent_usage").unwrap_or_default()
        };
        let (days, longest) = (USAGE_DAYS[self.agents_view.usage_range], USAGE_DAYS[1]);
        self.agents_view.usage = usage(days);
        self.agents_view.has_usage =
            !self.agents_view.usage.is_empty() || (days != longest && !usage(longest).is_empty());
        let finished = |r: &&Run| {
            let left = |t: Task| matches!(t.status, Status::Review | Status::Done | Status::Archived);
            r.verdict.is_some() || (r.rule != RuleKind::Review && task(r.task_id).is_some_and(left))
        };
        let active = self.all_runs().filter(|r| r.in_background() && r.state == RunState::Running);
        self.agents_view.ending = active.filter(finished).map(|r| r.id).collect();
        let runs = self.all_runs().chain(&self.agents_view.recent);
        self.agents_view.titles =
            runs.filter_map(|r| task(r.task_id).map(|t| (r.reference.clone(), t.title))).collect();
    }

    /// The number of agents at work, and `true` when a run failed.
    pub(super) fn agents_count(&self, cx: &gpui::App) -> (usize, bool) {
        let working = |r: &&Run| r.state.active() && r.state != RunState::Waiting;
        let own = |r: &&Run| self.in_view(&r.project);
        // Each reviewer of a card is one agent.
        let runs_at_work = self.all_runs().filter(own).filter(working).count();
        let mut cards: HashSet<&str> = HashSet::new();
        let has_run = |r: &str| self.board_runs.values().any(|run| run.reference == r);
        let waits = |id: &i64| self.board_runs.contains_key(id);
        let at_work = self.agents_view.at_work.iter().filter(|(id, r)| !waits(id) && self.in_view(key_of(r)));
        cards.extend(at_work.map(|(_, r)| r.as_str()));
        let mut projects = 0;
        for t in self.terminals.iter().map(|t| t.read(cx)).filter(|t| t.running()) {
            if !t.project.as_deref().is_some_and(|key| self.in_view(key)) {
                continue;
            }
            match &t.reference {
                Some(r) => {
                    if !has_run(r) {
                        cards.insert(r);
                    }
                }
                None => projects += 1,
            }
        }
        let runs = || self.schedules.runs.iter().filter(|r| self.in_view(&r.project));
        let failed = self.board_runs.values().filter(own).any(|r| r.state == RunState::Failed)
            || runs().any(|r| r.state == ScheduleState::Failed);
        (runs_at_work + cards.len() + projects + runs().filter(|r| r.state.active()).count(), failed)
    }

    /// The rows of the agents in the view.
    pub(super) fn agent_rows(&self, now: i64, cx: &mut Context<Self>) -> AgentRows {
        let mut attention = Vec::new();
        let mut working = Vec::new();
        let mut queued = HashSet::new();
        let mut shown: HashSet<String> = HashSet::new();
        let mut runs: Vec<&Run> = self.all_runs().filter(|r| self.in_view(&r.project)).collect();
        runs.sort_by_key(|r| std::cmp::Reverse(r.id));
        for run in runs {
            shown.insert(run.reference.clone());
            let asks = run.state.active()
                && self.talks.iter().any(|t| {
                    let t = t.read(cx);
                    t.session.owner == SessionOwner::Run(run.id) && t.needs_human()
                });
            let needs_human = asks || matches!(run.state, RunState::Failed | RunState::Waiting);
            let row = self.run_row(run, now, cx);
            if run.state == RunState::Queued {
                queued.insert(row.id.clone());
            }
            if needs_human { attention.push(row) } else { working.push(row) }
        }
        let mut scheduled = Vec::new();
        for run in self.schedules.runs.iter().filter(|r| self.in_view(&r.project)) {
            let row = self.schedule_row(run, now, cx);
            match run.state {
                ScheduleState::Failed => attention.push(row),
                ScheduleState::Queued => scheduled.push(row),
                _ => working.push(row),
            }
        }
        // The terminals of "Run agent" with no run of the workflow.
        for t in &self.terminals {
            let s = t.read(cx);
            let Some(project) = s.project.clone().filter(|key| s.running() && self.in_view(key)) else { continue };
            if s.reference.as_ref().is_some_and(|r| shown.contains(r)) {
                continue;
            }
            let state = self.terminal_state(s, cx);
            let needs_human = matches!(state, TerminalState::Asks | TerminalState::Bell);
            let (id, reference) = (s.id, s.reference.clone());
            let agent = s.title.split(' ').next().unwrap_or_default().to_string();
            shown.extend(reference.clone());
            let title =
                reference.as_ref().and_then(|r| self.terminal_tasks.get(r)).map(|t| t.2.clone()).unwrap_or_default();
            let row = Row {
                id: format!("agent-terminal-{id}").into(),
                icon: super::terminals::state_icon(state, ("agent-terminal-state", id), cx),
                member: self.member_label(&agent, s.member),
                agent,
                reference,
                title,
                project,
                label: "terminal".into(),
                time: String::new(),
                mark: None,
                detail: self.agents_view.output.get(&Source::Terminal(id)).cloned(),
                danger: false,
                actions: vec![self.terminal_button(id, cx)],
            };
            if needs_human { attention.push(row) } else { working.push(row) }
        }
        // The conversations with no run of the workflow. A schedule has its own row.
        for talk in &self.talks {
            let t = talk.read(cx);
            let listed = t.reference.as_ref().is_some_and(|r| shown.contains(r));
            let other = !t.project.as_deref().is_none_or(|key| self.in_view(key));
            if !t.running() || other || listed || matches!(t.session.owner, SessionOwner::Schedule(_)) {
                continue;
            }
            let (id, needs_human) = (t.id, t.needs_human());
            shown.extend(t.reference.clone());
            let row = Row {
                id: format!("agent-talk-{id}").into(),
                icon: super::terminals::state_icon(t.state(), ("agent-talk-state", id), cx),
                agent: t.session.agent.clone(),
                member: self.member_label(&t.session.agent, t.session.member),
                reference: t.reference.clone(),
                title: if t.chat() { t.title.clone() } else { String::new() },
                project: t.project.clone().unwrap_or_default(),
                label: "conversation".into(),
                time: age(t.session.started_at, now),
                mark: None,
                detail: Some(t.state_text().to_string()),
                danger: false,
                actions: vec![self.terminal_button(id, cx)],
            };
            if needs_human { attention.push(row) } else { working.push(row) }
        }
        for a in self.agents_view.headless.iter().filter(|a| self.in_view(key_of(&a.reference))) {
            let project = key_of(&a.reference).to_string();
            let reference = a.reference.contains('#').then(|| a.reference.clone());
            let card = self.agents_view.external.iter().find(|t| t.reference == a.reference);
            shown.extend(reference.clone());
            working.push(Row {
                id: format!("agent-headless-{}", a.pid).into(),
                icon: run_icon(RunState::Running, cx).into_any_element(),
                agent: a.agent.clone(),
                member: self.member_label(&a.agent, a.member),
                title: card.map(|t| t.title.clone()).unwrap_or_default(),
                reference,
                project,
                label: "headless".into(),
                time: age(a.started_at, now),
                mark: None,
                detail: self.agents_view.output.get(&Source::Process(a.pid)).cloned(),
                danger: false,
                actions: self.headless_buttons(a, cx),
            });
        }
        for t in self.agents_view.external.iter().filter(|t| !shown.contains(&t.reference)) {
            let expired = t.lease_at.filter(|l| lease_expired(*l, now));
            working.push(Row {
                id: format!("agent-task-{}", t.id).into(),
                icon: run_icon(RunState::Running, cx).into_any_element(),
                agent: t.owner.clone().unwrap_or_default(),
                member: None,
                reference: Some(t.reference.clone()),
                title: t.title.clone(),
                project: t.project.clone(),
                label: "external".into(),
                time: age(t.status_at, now),
                mark: None,
                detail: match expired {
                    Some(lease) => Some(format!("No signal for {}", age(lease, now))),
                    None => super::board::progress_text(t),
                },
                danger: false,
                actions: Vec::new(),
            });
        }
        AgentRows { attention, working, queued, scheduled }
    }

    pub(super) fn render_agents(&self, cx: &mut Context<Self>) -> AnyElement {
        let now = now();
        let AgentRows { attention, working, scheduled, .. } = self.agent_rows(now, cx);
        let cards = self.agents_view.queue.iter().filter(|(t, _)| self.in_view(&t.project)).map(|(t, reason)| Row {
            id: format!("agent-queue-{}", t.id).into(),
            icon: run_icon(RunState::Queued, cx).into_any_element(),
            agent: String::new(),
            member: None,
            reference: Some(t.reference.clone()),
            title: t.title.clone(),
            project: t.project.clone(),
            label: if self.next_cards.contains(&t.id) { "next".into() } else { String::new() },
            time: String::new(),
            mark: None,
            detail: Some(reason.clone()),
            danger: false,
            actions: Vec::new(),
        });
        // The agents of the schedules start before the cards.
        let queue: Vec<Row> = scheduled.into_iter().chain(cards).collect();
        let recent: Vec<Row> = self.agents_view.recent.iter().map(|r| self.run_row(r, now, cx)).collect();
        let muted = cx.theme().muted_foreground;
        let usage = self.render_usage(cx);
        if usage.is_none() && attention.is_empty() && working.is_empty() && queue.is_empty() && recent.is_empty() {
            return v_flex()
                .flex_1()
                .h_full()
                .items_center()
                .justify_center()
                .gap_2()
                .child(Icon::new(IconName::Bot).large().text_color(muted))
                .child(div().text_base().font_weight(FontWeight::SEMIBOLD).child("No agent is at work"))
                .child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child("Use \"Run agent\" on a card, or turn on the workflow in the settings of a project."),
                )
                .into_any_element();
        }
        let sections = [
            ("Needs attention", attention, cx.theme().danger),
            ("Working", working, theme::status_color(Status::Doing, cx)),
            ("Queue", queue, muted),
            ("Recent", recent, muted),
        ];
        let mut list =
            v_flex().id("agents").w_full().max_w(px(860.)).h_full().min_h_0().gap_5().p_1().overflow_y_scroll();
        for (name, rows, color) in sections.into_iter().filter(|(_, rows, _)| !rows.is_empty()) {
            let count = rows.len();
            let last = count - 1;
            let mut group = v_flex()
                .rounded(cx.theme().radius_lg)
                .border_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().popover)
                .shadow(theme::card_shadow(cx))
                .overflow_hidden();
            for (i, row) in rows.into_iter().enumerate() {
                group = group.child(agent_row(row, i < last, cx));
            }
            let header = h_flex()
                .gap_2()
                .px_1()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(name)
                .child(count_pill(count, color, cx));
            list = list.child(v_flex().flex_none().gap_2().child(header).child(group));
        }
        list = list.children(usage);
        // `min_w_0` keeps the buttons of the rows inside a small window.
        h_flex().flex_1().min_w_0().h_full().min_h_0().justify_center().child(list).into_any_element()
    }

    /// The time, the tokens and the cost of each agent CLI (P-40). `None`: no agent ran in the longest range.
    fn render_usage(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let view = &self.agents_view;
        // With an empty short range, the user can still select the long one.
        if !view.has_usage {
            return None;
        }
        let ranges = h_flex().gap_1().children(USAGE_DAYS.iter().enumerate().map(|(i, days)| {
            let button = Button::new(("usage-range", i)).label(format!("{days} days")).xsmall();
            let button = if i == view.usage_range { button.outline() } else { button.ghost() };
            button.on_click(cx.listener(move |this, _, _, cx| {
                this.agents_view.usage_range = i;
                this.reload_agents();
                cx.notify();
            }))
        }));
        let muted = cx.theme().muted_foreground;
        let header = h_flex()
            .gap_2()
            .px_1()
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child("Usage"))
            .child(div().flex_1())
            .child(ranges);
        let mut rows = usage_rows(&view.usage, cx);
        if rows.is_empty() {
            let text = "No agent ran in this time.";
            rows.push(div().px_3().py_2().text_sm().text_color(muted).child(text).into_any_element());
        }
        let group = super::costs::group(rows, cx);
        let note = "All the agents that Kartaro started. The cost is what the CLI reports; with a subscription it is not a bill. + means that some numbers are missing.";
        Some(
            v_flex()
                .flex_none()
                .gap_2()
                .child(header)
                .child(group)
                .child(div().px_1().text_xs().text_color(muted).child(note))
                .into_any_element(),
        )
    }

    fn run_row(&self, run: &Run, now: i64, cx: &mut Context<Self>) -> Row {
        let terminal = self
            .terminals
            .iter()
            .map(|t| t.read(cx))
            .rfind(|t| t.reference.as_ref() == Some(&run.reference) && run.state.active() && !run.in_background())
            .map(|t| t.id);
        let output = || {
            let source = terminal.map_or(Source::Run(run.id), Source::Terminal);
            self.agents_view.output.get(&source).cloned()
        };
        let mut actions = Vec::new();
        if run.state == RunState::Waiting {
            let reference = run.reference.clone();
            actions.push(
                Button::new(("run-answer", run.id as u64))
                    .label("Answer")
                    .outline()
                    .xsmall()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let _ = this.open_reference(&reference, window, cx);
                    }))
                    .into_any_element(),
            );
        }
        actions.extend(terminal.map(|id| self.terminal_button(id, cx)));
        let current = self.all_runs().any(|r| r.id == run.id);
        actions.extend(self.run_buttons(run, current, cx));
        let time = match run.ended_at {
            Some(end) => format!("{} ago", age(end, now)),
            None => age(run.started_at, now),
        };
        Row {
            id: format!("agent-run-{}", run.id).into(),
            icon: div()
                .id(("agent-run-state", run.id as u64))
                .tooltip(tooltip_text(self.run_text(run)))
                .child(run_icon(run.state, cx))
                .into_any_element(),
            agent: run.choice.agent.clone(),
            member: self.member_label(&run.choice.agent, run.choice.member),
            reference: Some(run.reference.clone()),
            title: self.agents_view.titles.get(&run.reference).cloned().unwrap_or_default(),
            project: run.project.clone(),
            label: match run.verdict {
                _ if self.agents_view.ending.contains(&run.id) => format!("{}: finishing", run.rule.as_str()),
                Some(verdict) => format!("{}: {}", run.rule.as_str(), verdict.as_str()),
                None => run.rule.as_str().to_string(),
            },
            time,
            mark: None,
            detail: if run.reason.is_empty() { self.quiet_text(run).or_else(output) } else { Some(run.reason.clone()) },
            danger: run.state == RunState::Failed,
            actions,
        }
    }

    fn schedule_row(&self, run: &ScheduleRun, now: i64, cx: &mut Context<Self>) -> Row {
        Row {
            id: format!("agent-schedule-{}", run.id).into(),
            icon: super::schedules::state_icon(run.state, cx).into_any_element(),
            agent: run.choice.agent.clone(),
            member: self.member_label(&run.choice.agent, run.choice.member),
            reference: None,
            title: run.name.clone(),
            project: run.project.clone(),
            label: "schedule".into(),
            time: match run.ended_at {
                Some(end) => format!("{} ago", age(end, now)),
                None => age(run.started_at.unwrap_or(run.created_at), now),
            },
            mark: None,
            detail: self.schedule_run_detail(run),
            danger: run.state == ScheduleState::Failed,
            actions: self.schedule_run_buttons(run, true, cx),
        }
    }

    /// The "Log" and "Stop" buttons of a headless "Run agent" (G-120).
    fn headless_buttons(&self, agent: &HeadlessAgent, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (log, agent, pid) = (agent.log(), agent.clone(), agent.pid as u64);
        let log = Button::new(("headless-log", pid))
            .label("Log")
            .ghost()
            .xsmall()
            .on_click(move |_, _, cx| cx.open_with_system(&log));
        let stop = Button::new(("headless-stop", pid)).label("Stop").outline().xsmall().on_click(cx.listener(
            move |this, _, _, cx| {
                let (agent, grace) = (agent.clone(), this.config.stop_grace());
                this.notice(format!("Stopping {} on {}", agent.agent, agent.reference), cx);
                cx.background_spawn(async move { agent.stop(grace) }).detach();
            },
        ));
        vec![log.into_any_element(), stop.into_any_element()]
    }

    fn terminal_button(&self, id: u64, cx: &mut Context<Self>) -> AnyElement {
        Button::new(("agent-terminal", id))
            .icon(Lucide::SquareTerminal)
            .label("Terminal")
            .outline()
            .xsmall()
            .on_click(cx.listener(move |this, _, window, cx| this.show_terminal(id, window, cx)))
            .into_any_element()
    }
}

pub(super) fn agent_row(row: Row, border: bool, cx: &mut Context<KartaroApp>) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let (muted, mono) = (theme.muted_foreground, theme.mono_font_family.clone());
    let name = if row.title.is_empty() { row.project.clone() } else { crate::app::widgets::plain_title(&row.title) };
    let mut title = div()
        .id(SharedString::from(format!("{}-title", row.id)))
        .min_w_0()
        .truncate()
        .text_sm()
        .font_weight(FontWeight::MEDIUM)
        .child(name);
    if let Some(reference) = row.reference.clone() {
        title = title
            .cursor_pointer()
            .hover(|d| d.text_color(theme.primary))
            .tooltip(tooltip_text("Open the card"))
            .on_click(cx.listener(move |this, _, window, cx| {
                let _ = this.open_reference(&reference, window, cx);
            }));
    }
    let detail_color = if row.danger { theme::text_color(theme.danger, cx) } else { muted };
    h_flex()
        .id(row.id.clone())
        .gap_3()
        .px_3()
        .py_2()
        .when(border, |d| d.border_b_1().border_color(theme.border))
        .child(div().flex_none().w(px(16.)).child(row.icon))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(
                    h_flex()
                        .gap_2()
                        .children(
                            row.reference.map(|r| {
                                div().flex_none().text_xs().text_color(muted).font_family(mono.clone()).child(r)
                            }),
                        )
                        .child(title),
                )
                .when(row.mark.is_some() || row.detail.is_some(), |d| {
                    d.child(h_flex().gap_1().min_w_0().text_xs().children(row.mark).children(row.detail.map(|text| {
                        div()
                            .id(SharedString::from(format!("{}-detail", row.id)))
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(detail_color)
                            .tooltip(tooltip_text(text.clone()))
                            .child(text)
                    })))
                }),
        )
        // Each cell has a fixed width, so the cells of all the rows are in line (G-133).
        .child(div().flex_none().w(px(96.)).truncate().text_right().text_xs().text_color(muted).child(row.label))
        .child(h_flex().flex_none().w(px(104.)).map(|d| {
            let id = SharedString::from(format!("{}-agent", row.id));
            match row.member {
                // The name of the member first, then the CLI as a smaller text.
                Some(super::members::MemberLabel { id: member, name, cli }) => d.child(
                    v_flex()
                        .id(SharedString::from(format!("{}-member", row.id)))
                        .w_full()
                        .min_w_0()
                        .cursor_pointer()
                        .hover(|d| d.opacity(0.7))
                        .on_click(cx.listener(move |this, _, window, cx| this.open_member(member, window, cx)))
                        .child(owner_chip(&name, id, cx))
                        .child(div().truncate().text_xs().text_color(muted).child(cli)),
                ),
                None if !row.agent.is_empty() => d.child(owner_chip(&row.agent, id, cx)),
                None => d,
            }
        }))
        .child(div().flex_none().w(px(56.)).text_right().text_xs().text_color(muted).child(row.time))
        .child(h_flex().flex_none().min_w(px(112.)).justify_end().gap_1().children(row.actions))
}
