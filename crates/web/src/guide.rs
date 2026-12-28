//! "Getting started" (G-155): the page that takes a new human to the first plan.

use std::sync::Arc;

use axum::extract::State;
use axum::response::Response;
use axum::routing::post;
use axum::{Extension, Form, Router};
use kartaro_app::clis::AgentCli;
use kartaro_app::commands::Cmd;
use kartaro_app::guide::{self, FirstPlan, Guide};
use kartaro_app::plans::Tone;
use kartaro_core::config::Config;
use kartaro_core::connect::ConnectState;
use kartaro_core::{Error, PlanState, Service};
use maud::{Html, html};
use serde::Deserialize;
use serde_json::json;

use crate::actions::{Reply, answer, change, write};
use crate::address::{self, GUIDE, INBOX, PLANS, Params, REVIEW};
use crate::agents::with_agents;
use crate::plans::tone_class;
use crate::shell::Page;
use crate::ui::icon;
use crate::{App, Browser, Shared};

type Who = Extension<Browser>;

pub(crate) const ADDRESS: &str = "/?view=guide";

pub(crate) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/do/guide", post(show))
        .route("/do/connect", post(connect))
        .route("/do/default-agent", post(default_agent))
}

/// The guide is in the sidebar until "Skip the guide" or "Finish".
pub(crate) fn is_active(config: &Config) -> bool {
    config.gui.guide_open == Some(true)
}

/// `true` when the first page is the guide: the human has no project and did not skip the guide.
pub(crate) fn opens(svc: &Service, config: &Config) -> Result<bool, Error> {
    let count = svc.list_projects()?.len() + svc.list_archived_projects()?.len();
    Ok(config.gui.guide_open != Some(false) && guide::opens_by_itself(count))
}

/// The number of steps that are done.
pub(crate) fn done(page: &Page, clis: &[AgentCli]) -> usize {
    read(page).steps(clis).into_iter().filter(|done| *done).count()
}

fn read(page: &Page) -> Guide {
    Guide::read(page.svc, &page.projects, page.project.as_ref().map(|p| p.id))
}

pub(crate) fn content(page: &Page, clis: &[AgentCli]) -> Html {
    let state = read(page);
    let done = state.steps(clis);
    let current = done.iter().position(|done| !done);
    let (title, text) = guide::heading(current.is_none());
    let steps = [agent_step(page, clis, done[0]), project_step(&state), plan_step(&state, done[0] && done[1])];
    let key = state.project.as_ref().map(|p| p.key.as_str()).unwrap_or_default();
    let close = json!({ "on": false, "project": key }).to_string();
    html! {
        div.scroll.guide {
            div.hero { (icon("rocket")) }
            h2 { (title) }
            p.muted { (text) }
            div.steps-box {
                @for (i, step) in steps.iter().enumerate() {
                    section.done[done[i]].current[current == Some(i)] aria-current=[(current == Some(i)).then_some("step")] {
                        span.step-mark { @if done[i] { (icon("check")) } @else { (i + 1) } }
                        div { h3 { (guide::NAMES[i]) } (step) }
                    }
                }
                @if current.is_none() { (next(key)) }
            }
            button.button.primary[current.is_none()].quiet[current.is_some()] type="button" data-post="/do/guide" data-values=(close) {
                @if current.is_none() { "Finish" } @else { "Skip the guide" }
            }
        }
    }
}

/// The installed CLIs with "Connect", and the default agent when there is a choice.
fn agent_step(page: &Page, clis: &[AgentCli], done: bool) -> Html {
    let config = with_agents(page.config);
    let installed: Vec<_> = clis.iter().filter(|cli| cli.path.is_some()).collect();
    let agents = config.run_agents();
    html! {
        p { (guide::agent_text(clis)) }
        // A step that is done is short, so that the next step is on the screen.
        @if !done { ul.clis { @for cli in &installed { (cli_row(cli)) } } }
        @if agents.len() > 1 && (done || !installed.is_empty()) {
            p { (guide::DEFAULT_AGENT) }
            (default_agents(&config, &agents))
        }
        div.line.wraps {
            @if !done { a.button href=(page.href(&Params::view(GUIDE))) { "Check again" } }
        }
    }
}

/// One CLI, with its state and the button that connects it.
pub(crate) fn cli_row(cli: &AgentCli) -> Html {
    let tone = match cli.state {
        ConnectState::Connected => Tone::Good,
        ConnectState::NotConnected => Tone::Muted,
        ConnectState::Unknown => Tone::Question,
    };
    html! {
        li id={ "cli-" (cli.target.bin) } {
            div.about {
                strong { (cli.name()) }
                p.small { span class={ "tone " (tone_class(tone)) } { (cli.state.label()) } span.muted { " · " (cli.place()) } }
            }
            @if cli.path.is_some() {
                button.button.quiet[cli.connected()] type="button" data-post="/do/connect"
                    data-values=(json!({ "agent": cli.target.bin }).to_string()) { (cli.button()) }
            } @else {
                button.button type="button" data-run="copy-command" data-value=(cli.target.command) { "Copy command" }
            }
        }
    }
}

/// The choice of the agent that works when the human selects no other one.
pub(crate) fn default_agents(config: &Config, agents: &[(String, String)]) -> Html {
    let current = config.default_agent();
    html! {
        div.segments role="group" aria-label="Default agent" {
            @for (bin, name) in agents {
                button.segment type="button" aria-current=[(*bin == current).then_some("true")] data-post="/do/default-agent"
                    data-values=(json!({ "agent": bin }).to_string()) { (name) }
            }
        }
    }
}

fn project_step(state: &Guide) -> Html {
    let Some(p) = &state.project else {
        return html! {
            @for text in guide::NEW_PROJECT { p { (text) } }
            (new_project_buttons())
        };
    };
    if state.linked {
        return html! { p { (p.name) " is linked to its folder." } };
    }
    html! {
        p { (p.name) " has no repository folder. An agent needs the folder to make a plan." }
        div.line {
            button.button.primary type="button" data-layer=(address::with("/layer/folders", &[("project", &p.key)])) {
                (icon("folder")) "Link repository folder…"
            }
        }
    }
}

/// The two ways to a new project, for the guide and for the list with no project.
pub(crate) fn new_project_buttons() -> Html {
    html! {
        div.line.wraps {
            button.button.primary type="button" data-layer="/layer/folders" { (icon("folder")) "Open a repository…" }
            button.button.quiet type="button" data-layer="/layer/project-new" { "Project without a repository" }
        }
    }
}

fn plan_step(state: &Guide, ready: bool) -> Html {
    let (text, label) = guide::plan_text(state.plan, ready);
    let key = state.project.as_ref().map(|p| p.key.as_str()).unwrap_or_default();
    html! {
        p { (text) }
        @if let Some(label) = label {
            div.line {
                @match state.plan {
                    FirstPlan::Open(id, plan) => {
                        // The conversation is the part of the page that shows what the agent does.
                        @let agent = matches!(plan, PlanState::Planning | PlanState::Failed);
                        @let tab = if agent { crate::plans::AGENT } else { "" };
                        a.button.primary href=(Params { plan: id, tab: tab.into(), ..Params::view(PLANS) }.href(&address::project(key))) { (label) }
                    }
                    _ => {
                        button.button.primary type="button" data-layer=(address::with("/layer/plan", &[("project", key)])) { (label) }
                    }
                }
            }
        }
    }
}

/// Where the human finds the work after the first plan.
fn next(key: &str) -> Html {
    let rows = [
        ("kanban", "Board", guide::BOARD_TEXT, address::project(key)),
        (Cmd::Inbox.icon(), "Waiting for me", guide::INBOX_TEXT, Params::view(INBOX).href("/")),
        (Cmd::Review.icon(), "To review", guide::REVIEW_TEXT, Params::view(REVIEW).href("/")),
    ];
    html! {
        ul.next {
            @for (mark, name, text, href) in rows {
                li { a.button href=(href) { (icon(mark)) (name) } span.muted { (text) } }
            }
        }
    }
}

#[derive(Deserialize)]
struct Show {
    on: bool,
    /// The project of the guide.
    #[serde(default)]
    project: String,
}

async fn show(State(app): Shared, Extension(who): Who, Form(form): Form<Show>) -> Response {
    write(app, who, move |h| {
        h.change_config(|config| {
            config.gui.guide_open = Some(form.on);
            Ok(())
        })?;
        let home = if form.project.is_empty() { "/".to_string() } else { address::project(&form.project) };
        let open = if form.on { Params::view(GUIDE).href(&home) } else { home };
        Ok(Reply { open: Some(open), ..Default::default() })
    })
    .await
}

#[derive(Deserialize)]
struct Agent {
    agent: String,
}

/// Runs the command that gives a known CLI the tools of the board. The browser selects only which CLI.
async fn connect(State(app): Shared, Extension(_): Who, Form(form): Form<Agent>) -> Response {
    answer(move || {
        let clis = (app.computer.clis)();
        let cli = clis.iter().find(|cli| cli.target.bin == form.agent && cli.path.is_some());
        let cli = cli.ok_or_else(|| Error::Invalid(format!("the agent CLI '{}' is not on the PATH", form.agent)))?;
        (app.computer.connect)(cli).map_err(|e| Error::Invalid(format!("{}: {e}", cli.name())))?;
        Ok(Reply::toast(format!("Connected {}", cli.name())))
    })
    .await
}

async fn default_agent(State(app): Shared, Extension(who): Who, Form(form): Form<Agent>) -> Response {
    answer(move || {
        change(&app, &who, |h| {
            h.change_config(|config| {
                // Kartaro runs the name as a program, so the browser cannot give a new one.
                if !config.all_agents().iter().any(|(bin, _)| *bin == form.agent) {
                    return Err(Error::Invalid(format!("unknown agent '{}'", form.agent)));
                }
                config.default_agent = form.agent;
                Ok(())
            })?;
            Ok(Reply::default())
        })
    })
    .await
}
