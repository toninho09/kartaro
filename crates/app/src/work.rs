//! The view "Agents" (G-110): each agent at work, the runs that need the human, the cards in the queue and the
//! last ended runs. Also the actions of a run, for the card and for the view.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use kartaro_core::config::RunMode;
use kartaro_core::journal::OrLog;
use kartaro_core::run::{self, HeadlessAgent};
use kartaro_core::{
    AgentUsage, RuleKind, Run, RunState, ScheduleRun, ScheduleState, Service, SessionOwner, Status, Task, age,
    dispatch, lease_expired,
};

use crate::marks::{self, Names, quiet_text, run_icon};
use crate::runs::Runs;
use crate::talks::{Talk, TalkState};
use crate::text::{count, progress_text};
use crate::worker::Flow;

/// The number of ended runs in "Recent".
const RECENT: usize = 20;
/// The most cards of agents that Kartaro did not start.
const EXTERNAL: usize = 50;
/// The time ranges of "Usage", in days.
pub const USAGE_DAYS: [i64; 2] = [7, 30];
pub const USAGE_NOTE: &str = "All the agents that Kartaro started. The cost is what the CLI reports; with a \
                              subscription it is not a bill. + means that some numbers are missing.";
pub const NO_USAGE: &str = "No agent ran in this time.";
pub const NOTHING: (&str, &str) =
    ("No agent is at work", "Use \"Run agent\" on a card, or turn on the workflow in the settings of a project.");

/// The agents of the schedules that work, wait or failed.
#[derive(Default)]
pub struct ScheduleRuns {
    pub list: Vec<ScheduleRun>,
    /// Why the agents of a project wait: the key and the text.
    blocked: Vec<(String, String)>,
}

impl ScheduleRuns {
    /// `false`: the read failed, and the data stays as it is.
    pub fn read(&mut self, svc: &Service) -> bool {
        let Some(runs) = svc.open_schedule_runs().or_log("read.open_schedule_runs") else { return false };
        let mut waiting: Vec<&String> =
            runs.iter().filter(|r| r.state == ScheduleState::Queued).map(|r| &r.project).collect();
        waiting.dedup();
        self.blocked = waiting
            .into_iter()
            .filter_map(|key| Some((key.clone(), svc.schedule_blocked(key).or_log("read.schedule_blocked")??)))
            .collect();
        self.list = runs;
        true
    }

    /// The reason of a run, or why it waits.
    pub fn detail(&self, run: &ScheduleRun) -> Option<String> {
        if run.state == ScheduleState::Queued {
            return self.blocked.iter().find(|(key, _)| *key == run.project).map(|(_, text)| text.clone());
        }
        (!run.reason.is_empty()).then(|| run.reason.clone())
    }
}

/// The icon and the color of the run of a schedule.
pub fn schedule_icon(state: ScheduleState) -> (&'static str, Option<u32>) {
    run_icon(match state {
        ScheduleState::Queued => RunState::Queued,
        ScheduleState::Starting | ScheduleState::Running => RunState::Running,
        ScheduleState::Done => RunState::Done,
        ScheduleState::Failed => RunState::Failed,
        ScheduleState::Cancelled => RunState::Cancelled,
        ScheduleState::Skipped => return ("circle-dashed", None),
    })
}

/// What a button of a run does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Opens the card to answer its question.
    Answer(String),
    /// Shows a terminal of the app.
    Terminal(u64),
    /// Shows a conversation, by the ID of its session.
    Talk(i64),
    /// Shows the last conversation of a run or of a schedule.
    TalkOf(SessionOwner),
    RunLog(i64),
    StartNow(i64),
    StopRun(i64),
    /// The agent keeps its conversation.
    Continue(i64),
    /// The agent starts with a new conversation. `true`: it could also continue.
    Restart(i64, bool),
    ScheduleLog(i64),
    StopSchedule(i64),
    /// Starts the schedule with this ID.
    RunSchedule(i64),
    /// The log of a headless "Run agent", by its process (G-120).
    ProcessLog(u32),
    StopProcess(u32),
}

impl Action {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Answer(_) => "Answer",
            Self::Terminal(_) => "Terminal",
            Self::Talk(_) | Self::TalkOf(_) => "Conversation",
            Self::RunLog(_) | Self::ScheduleLog(_) | Self::ProcessLog(_) => "Log",
            Self::StartNow(_) => "Start now",
            Self::StopRun(_) | Self::StopSchedule(_) | Self::StopProcess(_) => "Stop",
            Self::Continue(_) => "Continue",
            Self::Restart(_, true) => "Start over",
            Self::Restart(_, false) => "Try again",
            Self::RunSchedule(_) => "Run again",
        }
    }

    pub fn tip(&self) -> Option<&'static str> {
        match self {
            Self::StartNow(_) => Some("Do not wait for the usage limit"),
            Self::Continue(_) => Some("The agent keeps its conversation"),
            Self::Restart(..) => Some("The agent starts with a new conversation"),
            _ => None,
        }
    }

    /// `true` for a button that only shows something.
    pub fn quiet(&self) -> bool {
        matches!(self, Self::TalkOf(_) | Self::RunLog(_) | Self::ScheduleLog(_) | Self::ProcessLog(_))
    }
}

/// The actions of a run. Only the `latest` run of a card can start again.
pub fn run_actions(home: &Path, run: &Run, latest: bool) -> Vec<Action> {
    let id = run.id;
    let mut actions = Vec::new();
    if run.mode == RunMode::Acp && run.state != RunState::Queued {
        actions.push(Action::TalkOf(SessionOwner::Run(id)));
    }
    // The cleanup deletes old logs (P-53).
    if run.headless() && run.state != RunState::Queued && dispatch::log_path(home, id).exists() {
        actions.push(Action::RunLog(id));
    }
    if run.state == RunState::Queued && run.resume_at.is_some() {
        actions.push(Action::StartNow(id));
    }
    if run.state.active() {
        actions.push(Action::StopRun(id));
    } else if latest && matches!(run.state, RunState::Failed | RunState::Cancelled) {
        if run.can_continue {
            actions.push(Action::Continue(id));
        }
        actions.push(Action::Restart(id, run.can_continue));
    }
    actions
}

/// The actions of the agent of a schedule. `latest`: no newer run exists.
pub fn schedule_actions(run: &ScheduleRun, latest: bool) -> Vec<Action> {
    let mut actions = Vec::new();
    if run.started_at.is_some() && run.mode == Some(RunMode::Acp) {
        actions.push(Action::TalkOf(SessionOwner::Schedule(run.id)));
    } else if run.started_at.is_some() && run.reference.is_none() {
        actions.push(Action::ScheduleLog(run.id));
    }
    if run.state.active() {
        actions.push(Action::StopSchedule(run.id));
    } else if latest && run.state == ScheduleState::Failed {
        actions.push(Action::RunSchedule(run.schedule_id));
    }
    actions
}

/// Where the last output line comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    Run(i64),
    /// The process of a headless "Run agent".
    Process(u32),
}

/// What the agents with no window do now. It comes from the files, so a write of the board does not tell a
/// change.
#[derive(Default)]
pub struct Output {
    pub headless: Vec<HeadlessAgent>,
    pub lines: HashMap<Source, String>,
}

impl Output {
    /// Reads the last lines of the runs `runs` and of the headless agents.
    pub fn read(home: &Path, runs: &[i64]) -> Self {
        let headless = run::headless_agents(&dispatch::runs_dir(home));
        let of_runs = runs.iter().filter_map(|id| Some((Source::Run(*id), dispatch::last_output(home, *id)?)));
        let of_agents =
            headless.iter().filter_map(|a| Some((Source::Process(a.pid), dispatch::last_output_in(&a.log())?)));
        let lines = of_runs.chain(of_agents).collect();
        Self { headless, lines }
    }
}

/// The icon of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowIcon {
    Mark(&'static str, Option<u32>),
    State(TalkState),
}

/// One row of the view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub icon: RowIcon,
    pub tip: Option<String>,
    pub agent: String,
    /// The member of the team and the name of its CLI. With it, the row shows them in place of `agent`.
    pub member: Option<(String, String)>,
    pub reference: Option<String>,
    pub title: String,
    pub project: String,
    /// What the agent does, for example `review`.
    pub label: String,
    pub time: String,
    /// The last output line, or the reason of a failure.
    pub detail: Option<String>,
    pub danger: bool,
    pub actions: Vec<Action>,
}

/// A terminal of the app with an agent. The browser has none.
pub struct TerminalAgent {
    pub id: u64,
    pub running: bool,
    pub state: TalkState,
    pub agent: String,
    pub member: Option<i64>,
    pub reference: Option<String>,
    /// The title of the card.
    pub title: String,
    pub project: String,
    pub line: Option<String>,
}

/// The rows of the view. An empty section does not show.
#[derive(Default)]
pub struct Sections {
    pub attention: Vec<Row>,
    pub working: Vec<Row>,
    pub queue: Vec<Row>,
    pub recent: Vec<Row>,
}

impl Sections {
    pub fn is_empty(&self) -> bool {
        [&self.attention, &self.working, &self.queue, &self.recent].iter().all(|rows| rows.is_empty())
    }
}

/// The data of the view that the board does not have.
#[derive(Default)]
pub struct AgentsData {
    /// The cards in Doing with an agent: the task ID and the reference.
    pub at_work: Vec<(i64, String)>,
    /// The cards in Doing of the agents that Kartaro did not start.
    external: Vec<Task>,
    recent: Vec<Run>,
    /// The cards that wait for the workflow, with the reason.
    queue: Vec<(Task, String)>,
    /// The titles of the cards of the runs, by reference.
    titles: HashMap<String, String>,
    /// The runs whose card left the agent, and whose process did not end yet.
    ending: HashSet<i64>,
    pub usage: Vec<AgentUsage>,
    /// An agent ran in the longest range of `USAGE_DAYS`.
    pub has_usage: bool,
}

/// The project key of a task reference. An agent of a project has only the key.
fn key_of(reference: &str) -> &str {
    reference.split('#').next().unwrap_or_default()
}

impl AgentsData {
    /// Reads only what the count of the sidebar needs.
    pub fn read_count(&mut self, svc: &Service) {
        self.at_work = svc.agents_at_work().or_log("read.agents_at_work").unwrap_or_default();
    }

    /// Reads all the fields. `project` is the ID and the key of the project of the view, `range` the index in
    /// `USAGE_DAYS`.
    pub fn read(
        &mut self,
        svc: &Service,
        runs: &Runs,
        flow: &Flow,
        project: Option<(i64, &str)>,
        range: usize,
        now: i64,
    ) {
        self.read_count(svc);
        let (id, key) = project.unzip();
        let task = |id: i64| svc.task_by_id(id).or_log("read.task_by_id").flatten();
        self.recent = svc.recent_runs(id, RECENT + runs.cards.len()).or_log("read.recent_runs").unwrap_or_default();
        self.recent.retain(|r| runs.cards.get(&r.task_id).is_none_or(|b| b.id != r.id));
        self.recent.truncate(RECENT);
        let external = self
            .at_work
            .iter()
            .filter(|(id, r)| !runs.cards.contains_key(id) && key.is_none_or(|key| key == key_of(r)));
        self.external = external.take(EXTERNAL).filter_map(|(id, _)| task(*id)).collect();
        let reason = |id: &i64| Some((task(*id)?, flow.waiting.get(id)?.clone()));
        self.queue = flow.queue.iter().filter_map(reason).collect();
        let usage = |days: i64| svc.agent_usage(id, now - days * 86_400).or_log("read.agent_usage").unwrap_or_default();
        let (days, longest) = (USAGE_DAYS[range.min(1)], USAGE_DAYS[1]);
        self.usage = usage(days);
        self.has_usage = !self.usage.is_empty() || (days != longest && !usage(longest).is_empty());
        let finished = |r: &&Run| {
            let left = |t: Task| matches!(t.status, Status::Review | Status::Done | Status::Archived);
            r.verdict.is_some() || (r.rule != RuleKind::Review && task(r.task_id).is_some_and(left))
        };
        let active = runs.all().filter(|r| r.in_background() && r.state == RunState::Running);
        self.ending = active.filter(finished).map(|r| r.id).collect();
        let shown = runs.all().chain(&self.recent);
        self.titles = shown.filter_map(|r| task(r.task_id).map(|t| (r.reference.clone(), t.title))).collect();
    }
}

/// The parts of the board that the view uses.
pub struct Look<'a> {
    pub names: Names<'a>,
    pub runs: &'a Runs,
    pub flow: &'a Flow,
    pub schedules: &'a ScheduleRuns,
    pub talks: Vec<&'a Talk>,
    pub terminals: Vec<TerminalAgent>,
    /// The key of the project of the view. `None`: all the projects.
    pub project: Option<&'a str>,
    pub home: &'a Path,
    pub now: i64,
}

impl Look<'_> {
    fn in_view(&self, key: &str) -> bool {
        self.project.is_none_or(|project| project == key)
    }

    /// The number of agents at work, and `true` when a run failed. Each reviewer of a card is one agent.
    pub fn count(&self, data: &AgentsData) -> (usize, bool) {
        let own = |r: &&Run| self.in_view(&r.project);
        let runs = self.runs.all().filter(own).filter(|r| r.state.active() && r.state != RunState::Waiting).count();
        let at_work =
            data.at_work.iter().filter(|(id, r)| !self.runs.cards.contains_key(id) && self.in_view(key_of(r)));
        let mut cards: HashSet<&str> = at_work.map(|(_, r)| r.as_str()).collect();
        let has_run = |r: &str| self.runs.cards.values().any(|run| run.reference == r);
        let mut projects = 0;
        for t in self.terminals.iter().filter(|t| t.running && self.in_view(&t.project)) {
            match &t.reference {
                Some(r) if has_run(r) => {}
                Some(r) => _ = cards.insert(r),
                None => projects += 1,
            }
        }
        let schedules = || self.schedules.list.iter().filter(|r| self.in_view(&r.project));
        let failed = self.runs.cards.values().filter(own).any(|r| r.state == RunState::Failed)
            || schedules().any(|r| r.state == ScheduleState::Failed);
        (runs + cards.len() + projects + schedules().filter(|r| r.state.active()).count(), failed)
    }

    pub fn sections(&self, data: &AgentsData, output: &Output) -> Sections {
        let mut all = Sections::default();
        let mut shown: HashSet<&str> = HashSet::new();
        let mut runs: Vec<&Run> = self.runs.all().filter(|r| self.in_view(&r.project)).collect();
        runs.sort_by_key(|r| std::cmp::Reverse(r.id));
        for run in runs {
            shown.insert(&run.reference);
            let owner = SessionOwner::Run(run.id);
            let asks = run.state.active() && self.talks.iter().any(|t| t.session.owner == owner && t.needs_human());
            all.add(self.run_row(run, data, output), asks || matches!(run.state, RunState::Failed | RunState::Waiting));
        }
        for run in self.schedules.list.iter().filter(|r| self.in_view(&r.project)) {
            let row = self.schedule_row(run);
            // The agents of the schedules start before the cards.
            if run.state == ScheduleState::Queued {
                all.queue.push(row);
            } else {
                all.add(row, run.state == ScheduleState::Failed);
            }
        }
        // The terminals of "Run agent" with no run of the workflow.
        for t in self.terminals.iter().filter(|t| t.running && self.in_view(&t.project)) {
            if t.reference.as_deref().is_some_and(|r| shown.contains(r)) {
                continue;
            }
            shown.extend(t.reference.as_deref());
            all.add(self.terminal_row(t), t.state.needs_human());
        }
        // The conversations with no run of the workflow. A schedule has its own row.
        for t in &self.talks {
            let listed = t.reference.as_deref().is_some_and(|r| shown.contains(r));
            let other = !t.project.as_deref().is_none_or(|key| self.in_view(key));
            if !t.session.running || other || listed || matches!(t.session.owner, SessionOwner::Schedule(_)) {
                continue;
            }
            shown.extend(t.reference.as_deref());
            all.add(self.talk_row(t), t.needs_human());
        }
        for a in output.headless.iter().filter(|a| self.in_view(key_of(&a.reference))) {
            shown.insert(&a.reference);
            all.working.push(self.process_row(a, data, output));
        }
        let external = data.external.iter().filter(|t| !shown.contains(t.reference.as_str()));
        all.working.extend(external.map(|t| self.external_row(t)));
        let queue = data.queue.iter().filter(|(t, _)| self.in_view(&t.project));
        all.queue.extend(queue.map(|(t, reason)| self.queue_row(t, reason)));
        all.recent = data.recent.iter().map(|r| self.run_row(r, data, output)).collect();
        all
    }

    fn run_row(&self, run: &Run, data: &AgentsData, output: &Output) -> Row {
        let own = |t: &&TerminalAgent| {
            t.reference.as_ref() == Some(&run.reference) && run.state.active() && !run.in_background()
        };
        let terminal = self.terminals.iter().rfind(own);
        let line = || match terminal {
            Some(t) => t.line.clone(),
            None => output.lines.get(&Source::Run(run.id)).cloned(),
        };
        let quiet = || self.flow.quiet.get(&run.id).map(|since| quiet_text(*since, self.now));
        let mut actions = Vec::new();
        if run.state == RunState::Waiting {
            actions.push(Action::Answer(run.reference.clone()));
        }
        actions.extend(terminal.map(|t| Action::Terminal(t.id)));
        let current = self.runs.all().any(|r| r.id == run.id);
        actions.extend(run_actions(self.home, run, current));
        let (icon, color) = run_icon(run.state);
        Row {
            id: format!("agent-run-{}", run.id),
            icon: RowIcon::Mark(icon, color),
            tip: Some(self.names.run(run)),
            agent: run.choice.agent.clone(),
            member: self.names.member_and_cli(&run.choice.agent, run.choice.member),
            reference: Some(run.reference.clone()),
            title: data.titles.get(&run.reference).cloned().unwrap_or_default(),
            project: run.project.clone(),
            label: match run.verdict {
                _ if data.ending.contains(&run.id) => format!("{}: finishing", run.rule.as_str()),
                Some(verdict) => format!("{}: {}", run.rule.as_str(), verdict.as_str()),
                None => run.rule.as_str().to_string(),
            },
            time: self.time(run.started_at, run.ended_at),
            detail: if run.reason.is_empty() { quiet().or_else(line) } else { Some(run.reason.clone()) },
            danger: run.state == RunState::Failed,
            actions,
        }
    }

    fn time(&self, started: i64, ended: Option<i64>) -> String {
        match ended {
            Some(end) => format!("{} ago", age(end, self.now)),
            None => age(started, self.now),
        }
    }

    fn schedule_row(&self, run: &ScheduleRun) -> Row {
        let (icon, color) = schedule_icon(run.state);
        Row {
            member: self.names.member_and_cli(&run.choice.agent, run.choice.member),
            title: run.name.clone(),
            label: "schedule".into(),
            time: self.time(run.started_at.unwrap_or(run.created_at), run.ended_at),
            detail: self.schedules.detail(run),
            danger: run.state == ScheduleState::Failed,
            actions: schedule_actions(run, true),
            ..row(format!("agent-schedule-{}", run.id), RowIcon::Mark(icon, color), &run.choice.agent, &run.project)
        }
    }

    fn terminal_row(&self, t: &TerminalAgent) -> Row {
        Row {
            member: self.names.member_and_cli(&t.agent, t.member),
            reference: t.reference.clone(),
            title: t.title.clone(),
            label: "terminal".into(),
            detail: t.line.clone(),
            actions: vec![Action::Terminal(t.id)],
            ..row(format!("agent-terminal-{}", t.id), RowIcon::State(t.state), &t.agent, &t.project)
        }
    }

    fn talk_row(&self, t: &Talk) -> Row {
        let (agent, project) = (&t.session.agent, t.project.as_deref().unwrap_or_default());
        Row {
            member: self.names.member_and_cli(agent, t.session.member),
            reference: t.reference.clone(),
            title: if t.is_chat() { t.title.clone() } else { String::new() },
            label: "conversation".into(),
            time: age(t.session.started_at, self.now),
            detail: Some(t.state_text().to_string()),
            actions: vec![Action::Talk(t.session.id)],
            ..row(format!("agent-talk-{}", t.session.id), RowIcon::State(t.state()), agent, project)
        }
    }

    fn process_row(&self, a: &HeadlessAgent, data: &AgentsData, output: &Output) -> Row {
        let card = data.external.iter().find(|t| t.reference == a.reference);
        let (icon, color) = run_icon(RunState::Running);
        Row {
            member: self.names.member_and_cli(&a.agent, a.member),
            reference: a.reference.contains('#').then(|| a.reference.clone()),
            title: card.map(|t| t.title.clone()).unwrap_or_default(),
            label: "headless".into(),
            time: age(a.started_at, self.now),
            detail: output.lines.get(&Source::Process(a.pid)).cloned(),
            actions: vec![Action::ProcessLog(a.pid), Action::StopProcess(a.pid)],
            ..row(format!("agent-headless-{}", a.pid), RowIcon::Mark(icon, color), &a.agent, key_of(&a.reference))
        }
    }

    fn external_row(&self, t: &Task) -> Row {
        let expired = t.lease_at.filter(|lease| lease_expired(*lease, self.now));
        let (icon, color) = run_icon(RunState::Running);
        let agent = t.owner.as_deref().unwrap_or_default();
        Row {
            reference: Some(t.reference.clone()),
            title: t.title.clone(),
            label: "external".into(),
            time: age(t.status_at, self.now),
            detail: match expired {
                Some(lease) => Some(format!("No signal for {}", age(lease, self.now))),
                None => progress_text(t),
            },
            ..row(format!("agent-task-{}", t.id), RowIcon::Mark(icon, color), agent, &t.project)
        }
    }

    fn queue_row(&self, t: &Task, reason: &str) -> Row {
        let (icon, color) = run_icon(RunState::Queued);
        Row {
            reference: Some(t.reference.clone()),
            title: t.title.clone(),
            label: if self.flow.next.contains(&t.id) { "next".into() } else { String::new() },
            detail: Some(reason.to_string()),
            ..row(format!("agent-queue-{}", t.id), RowIcon::Mark(icon, color), "", &t.project)
        }
    }
}

impl Sections {
    fn add(&mut self, row: Row, needs_human: bool) {
        if needs_human { self.attention.push(row) } else { self.working.push(row) }
    }
}

/// A row with no text.
fn row(id: String, icon: RowIcon, agent: &str, project: &str) -> Row {
    Row {
        id,
        icon,
        tip: None,
        agent: agent.into(),
        member: None,
        reference: None,
        title: String::new(),
        project: project.into(),
        label: String::new(),
        time: String::new(),
        detail: None,
        danger: false,
        actions: Vec::new(),
    }
}

/// For example `3 cards · 1 back from review · 2h`.
pub fn usage_text(u: &AgentUsage) -> String {
    let mut facts = vec![count(usize::try_from(u.cards).unwrap_or_default(), "card")];
    if u.returned > 0 {
        facts.push(format!("{} back from review", u.returned));
    }
    facts.extend(u.spent.time_text());
    facts.join(" · ")
}

/// The mark of a card: the run, or why the workflow does not start it yet. An icon, its color and a text.
pub fn card_mark(names: &Names, runs: &Runs, flow: &Flow, task: i64, now: i64) -> Option<CardMark> {
    if let Some(run) = runs.cards.get(&task) {
        let quiet = flow.quiet.get(&run.id).map(|since| quiet_text(*since, now));
        return Some(match quiet {
            Some(quiet) => {
                let icon = ("triangle-alert", Some(crate::palette::ORANGE));
                CardMark { icon, text: format!("Workflow: {}, {quiet}", names.run(run)) }
            }
            None => CardMark { icon: marks::run_icon(run.state), text: format!("Workflow: {}", names.run(run)) },
        });
    }
    let reason = flow.waiting.get(&task)?;
    Some(CardMark { icon: run_icon(RunState::Queued), text: format!("Workflow: {reason}") })
}

pub struct CardMark {
    pub icon: (&'static str, Option<u32>),
    pub text: String,
}
