//! The conversations of a project, with no card (P-89).

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Extension, Form, Router};
use kartaro_app::agents::Launcher;
use kartaro_app::marks::Names;
use kartaro_app::palette;
use kartaro_app::talks::TalkState;
use kartaro_core::config::RunMode;
use kartaro_core::{AgentChoice, AgentSession, Error, Member, age};
use maud::{Html, html};
use serde::Deserialize;
use serde_json::json;

use crate::actions::{Reply, write};
use crate::address::{self, CHATS, Params};
use crate::agents::with_agents;
use crate::command::Run;
use crate::feed::nothing;
use crate::layer::{Choice, agent_fields, form_dialog};
use crate::live::Live;
use crate::shell::Page;
use crate::talk::{self, state_mark, talk_address};
use crate::ui::{colored, icon, menu_row};
use crate::{App, Browser, Shared, page};

type Who = Extension<Browser>;

pub(crate) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/layer/chat", get(new_chat))
        .route("/layer/chat-menu", get(chat_menu))
        .route("/do/chat", post(start))
}

/// The list and the open conversation.
pub(crate) fn content(page: &Page, live: &Live, members: &[Member]) -> Result<Html, Error> {
    let Some(project) = &page.project else {
        return Ok(nothing("message-square", "Conversations", "Open a project to see its conversations."));
    };
    let list = page.svc.chats(&project.key)?;
    // Each section keeps the order by creation. With no pin, the list has no labels.
    let (pinned, others): (Vec<_>, Vec<_>) = list.iter().partition(|s| s.pinned);
    let open = match page.params.talk {
        0 => None,
        id => Some(talk::content(page, live, id)?.1),
    };
    let names = Names { config: page.config, members };
    let new = address::with("/layer/chat", &[("project", &project.key)]);
    Ok(html! {
        div.chats data-open[open.is_some()] {
            nav.chat-list aria-label="Conversations" {
                button.button type="button" data-layer=(new) { (icon("message-square-plus")) "New conversation" }
                @if !pinned.is_empty() { h2.section { "Pinned" } }
                @for s in &pinned { (chat_row(page, live, s, &names)?) }
                @if !pinned.is_empty() && !others.is_empty() { h2.section { "Conversations" } }
                @for s in &others { (chat_row(page, live, s, &names)?) }
            }
            @if let Some(open) = open { (open) }
            @else if list.is_empty() {
                (nothing("message-square", "No conversations yet", "Talk with an agent about the project. It needs no card."))
            } @else { (nothing("message-square", "Conversations", "Open one, or start a new one.")) }
        }
    })
}

fn chat_row(page: &Page, live: &Live, s: &AgentSession, names: &Names) -> Result<Html, Error> {
    let state = if s.running { talk::read(page.svc, live, s.id)?.state() } else { TalkState::Ended };
    let (mark, tip) = match state {
        // An open conversation that waits for nothing.
        TalkState::Idle => (("message-square", Some(palette::GREEN)), "Active"),
        TalkState::Ended => (state_mark(state), "Ended"),
        TalkState::Working => (state_mark(state), "Working"),
        TalkState::Asks | TalkState::Waits => (state_mark(state), "Waits for you"),
    };
    let active = page.params.talk == s.id;
    let menu = address::with("/layer/chat-menu", &[("id", &s.id.to_string())]);
    Ok(html! {
        div.with-menu data-context {
            a.nav-item.chat.active[active].unread[s.unread] href=(talk_address(&s.project, s.id, true))
                aria-current=[active.then_some("page")] {
                span title=(tip) { (colored(mark)) }
                span.name {
                    (s.title)
                    small.muted { (names.agent(&s.agent, s.member)) " · " (age(s.created_at, page.now)) }
                }
                @if s.unread { span.dot title="New messages" {} }
            }
            button.icon-button.more type="button" title="Change the conversation" data-menu data-layer=(menu) { (icon("ellipsis")) }
        }
    })
}

#[derive(Deserialize)]
struct Id {
    id: i64,
}

async fn chat_menu(State(app): Shared, Extension(who): Who, Query(q): Query<Id>) -> Response {
    page(app, who, move |svc, _| {
        let s = svc.session(q.id)?;
        let pin = Run::Post("/do/chat-pin", json!({ "talk": s.id, "on": !s.pinned }));
        let delete = Run::Layer(address::with("/layer/chat-delete", &[("id", &s.id.to_string())]));
        Ok(html! {
            div.menu popover aria-label=(s.title) {
                (menu_row("pin", if s.pinned { "Unpin" } else { "Pin" }, &pin))
                // The agent must end first.
                @if s.running { p.muted.small { "End the conversation to delete it." } } @else { (menu_row("trash", "Delete…", &delete)) }
            }
        })
    })
    .await
}

#[derive(Deserialize)]
struct New {
    project: String,
    agent: Option<String>,
}

async fn new_chat(State(app): Shared, Extension(who): Who, Query(q): Query<New>) -> Response {
    page(app, who, move |svc, config| {
        let config = with_agents(config);
        let saved = AgentChoice::of(config.default_agent());
        let choice = match &q.agent {
            Some(value) => Choice::read(value, &saved),
            None => saved,
        };
        let project = svc.project(&q.project)?;
        let reload = address::with("/layer/chat", &[("project", &q.project)]);
        let fields = agent_fields(svc, &config, &project.key, true, &choice, &reload, None)?;
        let body = html! {
            input type="hidden" name="project" value=(project.key);
            label for="chat-text" { "Message" }
            textarea #chat-text name="text" rows="5" required autofocus data-draft={ "chat:" (project.key) } {}
            (fields)
            label.check {
                input type="checkbox" name="context" value="true" checked;
                "Send the instructions and the memory of the project"
            }
            p.muted.small {
                "The agent works in the repository folder of the project. It needs no card. Ask for a plan in Kartaro to get a draft of cards."
            }
        };
        let start = html! { button.button.primary { "Start" } };
        Ok(form_dialog("New conversation", "/do/chat", &body, &start))
    })
    .await
}

#[derive(Deserialize)]
struct Start {
    project: String,
    text: String,
    #[serde(default)]
    context: bool,
    #[serde(flatten)]
    choice: Choice,
}

async fn start(State(app): Shared, Extension(who): Who, Form(f): Form<Start>) -> Response {
    let exe = app.computer.exe.clone();
    write(app, who, move |h| {
        let config = h.agents_config()?;
        if f.choice.is_empty() || config.run_agents().is_empty() {
            return Err(Error::Invalid("Connect an agent CLI, or show one in Settings > Agents".into()));
        }
        let mut choice = f.choice.check(&config, "")?;
        // The preset of a member, before the defaults of its CLI (P-132).
        if let Some(id) = choice.member {
            choice = AgentChoice { member: Some(id), ..h.svc.member(id)?.choice };
        }
        let choice = config.resolve(choice, RunMode::Acp);
        let launcher = Launcher { home: h.home.to_path_buf(), exe, config: &config };
        let id = launcher.chat(h.svc, &f.project, &choice, f.context, &f.text)?;
        let view = Params { view: CHATS.into(), talk: id, ..Params::default() };
        Ok(Reply { open: Some(view.href(&address::project(&f.project))), ..Default::default() })
    })
    .await
}
