//! The agents at work: the page "Agents" (G-110), the workflow and the conversation in the dialog of a card, and the
//! starts and the stops.

use std::path::Path;
use std::sync::Arc;

use axum::extract::{Path as UrlPath, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Form, Router};
use kartaro_app::agents::{self, Launcher, RunTarget, Started};
use kartaro_app::marks::{self, Names};
use kartaro_app::palette;
use kartaro_app::runs::Runs;
use kartaro_app::talks::Talk;
use kartaro_app::work::{
    Action, AgentsData, Look, NO_USAGE, NOTHING, Output, Row, RowIcon, ScheduleRuns, USAGE_DAYS, USAGE_NOTE,
    run_actions, usage_text,
};
use kartaro_app::worker::Flow;
use kartaro_core::config::{self, Config, RunMode};
use kartaro_core::journal::OrLog;
use kartaro_core::run::headless_agents;
use kartaro_core::{
    Actor, AgentUsage, Error, Member, RuleKind, RunState, Service, TaskDetail, age, dispatch, platform,
};
use maud::{Html, html};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::actions::{Reply, write};
use crate::address::{self, AGENTS, Params};
use crate::command::Run;
use crate::live::Live;
use crate::shell::{Bell, Page};
use crate::talk::{state_mark, talk_address};
use crate::ui::{avatar, colored, menu_row};
use crate::{App, Browser, Shared, page};

/// The largest part of a log that a page shows: its end.
const MAX_LOG: u64 = 1024 * 1024;

type Who = Extension<Browser>;

pub(crate) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/log/{kind}/{id}", get(log))
        .route("/layer/run-agent", get(run_menu))
        .route("/do/run", post(change_run))
        .route("/do/run-agent", post(run_agent))
        .route("/do/continue", post(continue_talk))
        .route("/do/send", post(send_to_agent))
}

/// The parts of the board that the agents use.
pub(crate) struct Agents {
    pub runs: Runs,
    pub flow: Arc<Flow>,
    schedules: ScheduleRuns,
    talks: Vec<Talk>,
    pub members: Vec<Member>,
    data: AgentsData,
}

impl Agents {
    /// Reads what the marks of the cards and the count of the sidebar need.
    pub(crate) fn read(svc: &Service, live: &Live) -> Self {
        let open = svc.open_talks().or_log("read.open_talks").unwrap_or_default();
        let mut own = Self {
            runs: Runs::default(),
            flow: live.flow(),
            schedules: ScheduleRuns::default(),
            talks: open.iter().filter_map(|s| crate::talk::read(svc, live, s.id).or_log("read.talk")).collect(),
            members: svc.all_members().or_log("read.members").unwrap_or_default(),
            data: AgentsData::default(),
        };
        own.runs.read(svc);
        own.schedules.read(svc);
        own.data.read_count(svc);
        own
    }

    fn look<'a>(&'a self, page: &'a Page, home: &'a Path) -> Look<'a> {
        Look {
            names: Names { config: page.config, members: &self.members },
            runs: &self.runs,
            flow: &self.flow,
            schedules: &self.schedules,
            talks: self.talks.iter().collect(),
            terminals: Vec::new(),
            project: page.project.as_ref().map(|p| p.key.as_str()),
            home,
            now: page.now,
        }
    }

    /// The conversations that wait for the human.
    pub(crate) fn waiting(&self) -> Vec<Bell> {
        let talks = self.talks.iter().filter(|t| t.needs_human());
        talks
            .map(|t| Bell {
                project: t.session.project.clone(),
                address: talk_address(&t.session.project, t.session.id, t.is_chat()),
                title: t.title.clone(),
                text: t.state_text(),
            })
            .collect()
    }

    /// The number of agents at work, and `true` when a run failed.
    pub(crate) fn count(&self, page: &Page, live: &Live) -> (usize, bool) {
        self.look(page, &live.home).count(&self.data)
    }

    /// The page "Agents".
    pub(crate) fn page(&mut self, page: &Page, live: &Live) -> Html {
        let range = page.params.range.min(1);
        let project = page.project.as_ref().map(|p| (p.id, p.key.as_str()));
        self.data.read(page.svc, &self.runs, &self.flow, project, range, page.now);
        let running = self.runs.all().filter(|r| r.in_background() && r.state == RunState::Running);
        let output = Output::read(&live.home, &running.map(|r| r.id).collect::<Vec<_>>());
        let look = self.look(page, &live.home);
        let sections = look.sections(&self.data, &output);
        let (nothing, note) = NOTHING;
        html! {
            // The last output of an agent is not in the board, so the script reads the page again while it shows.
            div.feed.wide.agents data-again {
                @if sections.is_empty() && !self.data.has_usage { (crate::feed::nothing("bot", nothing, note)) }
                @for (title, rows) in [
                    ("Needs attention", &sections.attention), ("Working", &sections.working),
                    ("Queue", &sections.queue), ("Recent", &sections.recent),
                ] {
                    @if !rows.is_empty() {
                        section {
                            h2.section { (title) }
                            ul.cards.reviews { @for row in rows { (agent_row(page, row)) } }
                        }
                    }
                }
                @if self.data.has_usage { (self.usage(page, range)) }
            }
        }
    }

    fn usage(&self, page: &Page, range: usize) -> Html {
        let names = Names { config: page.config, members: &self.members };
        html! {
            section {
                h2.section.line {
                    span title=(USAGE_NOTE) { "Usage" }
                    span.space {}
                    span.segments {
                        @for (i, days) in USAGE_DAYS.iter().enumerate() {
                            a.segment aria-current=[(i == range).then_some("true")]
                                href=(page.href(&Params { range: i, ..Params::view(AGENTS) })) { (days) " days" }
                        }
                    }
                }
                @if self.data.usage.is_empty() { p.muted { (NO_USAGE) } }
                (usage_rows(&names, &self.data.usage))
            }
        }
    }
}

/// The use of each agent CLI.
pub(crate) fn usage_rows(names: &Names, usage: &[AgentUsage]) -> Html {
    html! {
        ul.cards.reviews {
            @for u in usage {
                li.row {
                    (avatar(&u.agent))
                    div.about { h3 { (names.cli(&u.agent)) } p.muted { (usage_text(u)) } }
                    @if let Some(text) = u.spent.text() { span.muted { (text) } }
                }
            }
        }
    }
}

fn agent_row(page: &Page, row: &Row) -> Html {
    let mark = match row.icon {
        RowIcon::Mark(name, color) => (name, color),
        RowIcon::State(state) => state_mark(state),
    };
    let project = row.reference.as_deref().and_then(|r| r.split_once('#')).map_or(row.project.as_str(), |(key, _)| key);
    html! {
        li.row id=(row.id) data-card=[row.reference.as_deref()] {
            span title=[row.tip.as_deref()] { (colored(mark)) }
            div.about {
                h3 {
                    @match &row.reference {
                        Some(r) => { span.reference { (r) } a.cover href=(page.card(r)) { (row.title) } }
                        None => { span { (row.title) } }
                    }
                }
                p.line.muted {
                    @if !row.agent.is_empty() {
                        (avatar(&row.agent))
                        @match &row.member { Some((name, cli)) => { (name) " · " (cli) } None => { (row.agent) } }
                    }
                    span { @if !row.label.is_empty() { "· " (row.label) " " } "· " (row.time) }
                }
                @if let Some(detail) = &row.detail { p.muted.small.output-line.error[row.danger] { (detail) } }
            }
            div.line.over { @for action in &row.actions { (button(page.svc, action, project)) } }
        }
    }
}

/// The button of an action. The app has the terminals, so their actions do not come here.
pub(crate) fn button(svc: &Service, action: &Action, project: &str) -> Html {
    let post = |what: &str, id: Value| Run::Post("/do/run", json!({ "what": what, "id": id }));
    let run = match action {
        Action::Answer(reference) => Run::Go(crate::actions::card_address(reference, &Params::default())),
        Action::Terminal(_) => return Html::default(),
        Action::Talk(id) => Run::Go(talk_address(project, *id, false)),
        Action::TalkOf(owner) => match svc.last_session(*owner).or_log("read.session").flatten() {
            Some(s) => Run::Go(talk_address(project, s.id, false)),
            None => return Html::default(),
        },
        Action::RunLog(id) => Run::Go(format!("/log/run/{id}")),
        Action::ScheduleLog(id) => Run::Go(format!("/log/schedule/{id}")),
        Action::ProcessLog(pid) => Run::Go(format!("/log/process/{pid}")),
        Action::StartNow(id) | Action::Continue(id) => post("continue", json!(id)),
        Action::Restart(id, _) => post("restart", json!(id)),
        Action::StopRun(id) => post("stop", json!(id)),
        Action::StopSchedule(id) => post("stop-schedule", json!(id)),
        Action::RunSchedule(id) => post("schedule", json!(id)),
        Action::StopProcess(pid) => post("stop-process", json!(pid)),
    };
    let class = if action.quiet() { "button quiet" } else { "button" };
    html! {
        @match &run {
            // A log is a text and not a page of Kartaro.
            Run::Go(href) if href.starts_with("/log/") => {
                a.(class) href=(href) target="_blank" title="Open in a new tab" { (action.label()) }
            }
            Run::Go(href) => { a.(class) href=(href) { (action.label()) } }
            Run::Post(path, values) => {
                button.(class) type="button" title=[action.tip()] data-post=(path) data-values=(values.to_string()) { (action.label()) }
            }
            Run::Layer(_) | Run::Script(..) => {}
        }
    }
}

/// The mark of a card on the board: its run, or why it waits, and its conflicts.
pub(crate) fn card_marks(page: &Page, agents: &Agents, task: i64) -> Html {
    let names = Names { config: page.config, members: &agents.members };
    let mark = kartaro_app::work::card_mark(&names, &agents.runs, &agents.flow, task, page.now);
    let conflicts = agents.flow.conflicts.get(&task).map_or(&[][..], Vec::as_slice);
    let real = conflicts.iter().any(|c| c.real);
    let lines: Vec<String> = conflicts.iter().map(|c| c.text()).collect();
    html! {
        @if let Some(mark) = mark { span title=(mark.text) { (colored(mark.icon)) } }
        @if !conflicts.is_empty() {
            span title=(lines.join("\n")) { (colored(("git-compare", real.then_some(palette::DANGER)))) }
        }
    }
}

/// The sections "Workflow" and "Conversation" of a card.
pub(crate) fn sections(page: &Page, d: &TaskDetail, agents: &Agents, home: &Path) -> Html {
    let (t, names) = (&d.task, Names { config: page.config, members: &agents.members });
    let waits = agents.flow.waiting.get(&t.id);
    let progress = agents.runs.progress.get(&t.id).map_or(&[][..], Vec::as_slice);
    let several = d.spent.len() > 1 || d.conversation.is_some();
    let total = d.total_spent.text().filter(|_| d.total_spent.sessions > 0);
    html! {
        @if !d.runs.is_empty() || waits.is_some() {
            section.runs {
                h3.section { "Workflow" }
                @if let Some(reason) = waits {
                    p.line { (colored(marks::run_icon(RunState::Queued))) span { "Not started: " (reason) } }
                }
                @for r in progress { p.line { (colored(marks::reviewer_icon(r.state))) span { (names.reviewer(r)) } } }
                @for (i, run) in d.runs.iter().enumerate() {
                    div.run {
                        p.line {
                            (colored(marks::run_icon(run.state)))
                            span.name { (names.run(run)) }
                            span.muted { (age(run.started_at, page.now)) " ago" }
                            @if run.sandbox { span.pill { "Sandbox" } }
                            span.space {}
                            @for action in run_actions(home, run, i == 0) { (button(page.svc, &action, &t.project)) }
                        }
                        @if let Some(text) = d.spent.get(&run.id).and_then(|s| s.text()) { p.muted.small.under-mark { (text) } }
                        @if let Some(branch) = run.branch.as_ref().filter(|_| i == 0) {
                            p.muted.small.under-mark { "Branch " code { (branch) } }
                        }
                    }
                }
                @if let Some(text) = total.as_ref().filter(|_| several) { p.muted.small { "Total: " (text) } }
            }
        }
        @if let Some(s) = &d.conversation {
            @let state = if s.running && !s.acp { "open in a terminal" }
                else if s.running { "running" }
                else if s.session.is_empty() { "cannot continue: conversation not found" }
                else { "ended" };
            section.runs {
                h3.section { "Conversation" }
                p.line {
                    (avatar(&s.agent)) span { (names.agent(&s.agent, s.member)) }
                    span.muted { (state) " · started " (age(s.started_at, page.now)) " ago" }
                    span.space {}
                    @if s.acp { a.button.quiet href=(talk_address(&t.project, s.id, false)) { "Show conversation" } }
                    // The terminals are only in the app.
                    @if !s.running && s.acp && !s.session.is_empty() {
                        button.button type="button" title="Open the conversation with the agent again" data-post="/do/continue"
                            data-values=(json!({ "card": t.reference }).to_string()) { "Continue" }
                    }
                }
                @if let Some(text) = total.as_ref().filter(|_| d.runs.is_empty()) { p.muted.small { (text) } }
            }
        }
    }
}

// ---- The logs

/// The output of an agent with no window. It is a text, so the browser runs nothing in it.
async fn log(State(app): Shared, UrlPath((kind, id)): UrlPath<(String, i64)>) -> Response {
    let read = move || {
        let path = match kind.as_str() {
            "run" => dispatch::log_path(&app.home, id),
            "schedule" => dispatch::schedule_log_path(&app.home, id),
            _ => process(&app.home, id)?.log(),
        };
        read_end(&path).ok_or_else(|| Error::NotFound("the log does not exist, or the cleanup deleted it".into()))
    };
    let kind = [(header::CONTENT_TYPE, "text/plain; charset=utf-8")];
    match tokio::task::spawn_blocking(read).await {
        Ok(Ok(text)) => (kind, text).into_response(),
        Ok(Err(e)) => (StatusCode::NOT_FOUND, kind, e.to_string()).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, kind, e.to_string()).into_response(),
    }
}

fn read_end(path: &Path) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(size.saturating_sub(MAX_LOG))).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_LOG).read_to_end(&mut bytes).ok()?;
    Some(dispatch::plain_text(&String::from_utf8_lossy(&bytes)))
}

fn process(home: &Path, pid: i64) -> Result<kartaro_core::run::HeadlessAgent, Error> {
    let own = headless_agents(&dispatch::runs_dir(home)).into_iter().find(|a| i64::from(a.pid) == pid);
    own.ok_or_else(|| Error::NotFound("the agent ended".into()))
}

// ---- The writes

#[derive(Deserialize)]
struct Change {
    what: String,
    id: i64,
}

/// Starts, continues or stops the agent of a run, of a schedule, or a process of "Run agent".
async fn change_run(State(app): Shared, Extension(who): Who, Form(f): Form<Change>) -> Response {
    write(app, who, move |h| {
        let (human, id) = (&Actor::Human, f.id);
        // The process of an agent can need some seconds to end.
        let home = h.home.to_path_buf();
        match f.what.as_str() {
            "continue" => h.svc.retry_run(human, id, false)?,
            "restart" => h.svc.retry_run(human, id, true)?,
            "schedule" => h.svc.run_schedule_now(human, id)?,
            "stop" => {
                h.svc.cancel_run(human, id)?;
                std::thread::spawn(move || dispatch::stop_orphan(&home, id));
            }
            "stop-schedule" => {
                h.svc.cancel_schedule_run(human, id)?;
                std::thread::spawn(move || dispatch::stop_schedule_orphan(&home, id));
            }
            "stop-process" => {
                let (agent, grace) = (process(&home, id)?, h.config()?.stop_grace());
                let text = format!("Stopping {} on {}", agent.agent, agent.reference);
                std::thread::spawn(move || agent.stop(grace));
                return Ok(Reply::toast(text));
            }
            _ => return Err(Error::Invalid(format!("unknown action '{}'", f.what))),
        }
        Ok(Reply::default())
    })
    .await
}

#[derive(Deserialize)]
struct Start {
    card: String,
    agent: String,
    mode: String,
}

/// The modes that work with no terminal.
pub(crate) fn mode_of(name: &str) -> Option<RunMode> {
    [RunMode::Acp, RunMode::Headless].into_iter().find(|mode| mode.as_str() == name)
}

async fn run_agent(State(app): Shared, Extension(who): Who, Form(f): Form<Start>) -> Response {
    let exe = app.computer.exe.clone();
    write(app, who, move |h| {
        let config = h.agents_config()?;
        // Kartaro runs the name as a program, and only in a mode that the menu shows.
        let mode = mode_of(&f.mode).filter(|mode| agents::run_modes(&config, &f.agent, false).contains(mode));
        let known = config.run_agents().iter().any(|(bin, _)| *bin == f.agent);
        let mode = mode.filter(|_| known).ok_or_else(|| Error::Invalid(format!("'{}' cannot run here", f.agent)))?;
        let t = h.svc.task(&f.card)?;
        if !agents::can_run(&t) {
            return Err(Error::Invalid(format!("an agent cannot start on {} now", t.reference)));
        }
        let launcher = Launcher { home: h.home.to_path_buf(), exe, config: &config };
        let started = launcher.run(h.svc, RunTarget::Task(&t.reference), &f.agent, mode)?;
        started_reply(started, &t.project, format!("Started {} for {}", f.agent, t.reference))
    })
    .await
}

fn started_reply(started: Started, project: &str, text: String) -> Result<Reply, Error> {
    match started {
        Started::Talk(id) => Ok(Reply { open: Some(talk_address(project, id, false)), ..Default::default() }),
        Started::Background => Ok(Reply::toast(text)),
        // `mode_of` permits only the modes with no terminal.
        Started::Terminal(_) | Started::External => Err(Error::Invalid(kartaro_app::worker::NEEDS_APP.into())),
    }
}

#[derive(Deserialize)]
struct Card {
    card: String,
}

/// Opens the last conversation of "Run agent" of a card again (P-45).
async fn continue_talk(State(app): Shared, Extension(who): Who, Form(f): Form<Card>) -> Response {
    let exe = app.computer.exe.clone();
    write(app, who, move |h| {
        let config = h.agents_config()?;
        let t = h.svc.task(&f.card)?;
        // The conversations of the CLIs with a terminal continue in the app.
        if h.svc.task_conversation(t.id)?.is_some_and(|s| !s.acp) {
            return Err(Error::Invalid(kartaro_app::worker::NEEDS_APP.into()));
        }
        match (Launcher { home: h.home.to_path_buf(), exe, config: &config }).resume(h.svc, &t.reference)? {
            Some(started) => started_reply(started, &t.project, String::new()),
            None => Err(Error::Invalid(format!("{} has no conversation to continue", t.reference))),
        }
    })
    .await
}

#[derive(Deserialize)]
struct SendTo {
    card: String,
    rule: String,
}

/// "Send to reviewer" and "Send to author". The dispatcher starts the agent.
async fn send_to_agent(State(app): Shared, Extension(who): Who, Form(f): Form<SendTo>) -> Response {
    write(app, who, move |h| {
        let config = h.agents_config()?;
        let rule = RuleKind::parse(&f.rule)?;
        h.svc.send_to_agent(&Actor::Human, &f.card, rule, &config)?;
        Ok(Reply::toast(format!(
            "Sent {} to the {}",
            f.card,
            if rule == RuleKind::Review { "reviewer" } else { "author" }
        )))
    })
    .await
}

/// The config with the agent CLIs that this computer has. The menus show only these.
pub(crate) fn with_agents(config: &Config) -> Config {
    let mut config = config.clone();
    config.find_agents(platform::login_shell_path());
    config
}

/// The agents that can start on a card: its own agent first.
async fn run_menu(State(app): Shared, Extension(who): Who, Query(q): Query<Card>) -> Response {
    page(app, who, move |svc, config| {
        let config = with_agents(config);
        let t = svc.task(&q.card)?;
        let send = svc.send_rule(&t.reference)?;
        let busy = svc.task_detail(&t.reference)?.runs.iter().any(|run| run.state.active());
        let own = t.agent.as_ref().map(|a| a.agent.clone()).unwrap_or_default();
        let mut list = config.run_agents();
        list.sort_by_key(|(bin, _)| *bin != own);
        let rows = list.iter().flat_map(|(bin, name)| {
            agents::run_modes(&config, bin, false).into_iter().map(move |mode| (bin, agents::run_label(name, mode), mode))
        });
        let rows: Vec<_> = rows.collect();
        let instructions = svc.project(&t.project)?.instructions;
        let prompt = |agent: &str| config::fill_prompt(&config.prompt_for(agent), &t.reference, &instructions);
        let names = svc.agents()?;
        Ok(html! {
            div.menu popover aria-label="Agent" {
                @if let Some(rule) = send.filter(|_| !busy) {
                    @let label = if rule == RuleKind::Review { "Send to reviewer" } else { "Send to author" };
                    (menu_row("send", label, &Run::Post("/do/send", json!({ "card": t.reference, "rule": rule.as_str() }))))
                    hr;
                }
                h2.section { "Run agent" }
                @if !agents::can_run(&t) { p.muted.small { "An agent cannot start on this card now." } }
                @else if rows.is_empty() { p.muted.small { "Connect an agent CLI, or show one in Settings > Agents." } }
                @else {
                    @for (bin, label, mode) in &rows {
                        (menu_row("play", label, &Run::Post("/do/run-agent",
                            json!({ "card": t.reference, "agent": bin, "mode": mode.as_str() }))))
                    }
                }
                @if !names.is_empty() { hr; h2.section { "Copy prompt for" } }
                @for name in &names { (menu_row("copy", name, &Run::Script("copy-prompt", prompt(name)))) }
            }
        })
    })
    .await
}

/// The address of the menu "Run agent" of a card.
pub(crate) fn menu_address(card: &str) -> String {
    address::with("/layer/run-agent", &[("card", card)])
}
