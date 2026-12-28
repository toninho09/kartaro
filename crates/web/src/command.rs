//! What a control of the page does in the browser. `assets/app.js` reads the `data-` values.

use kartaro_app::commands::{Cmd, Context, theme_label};
use kartaro_core::Status;
use maud::{Html, html};
use serde_json::{Value, json};

use crate::actions::card_address;
use crate::address::{self, Params};

/// The action of a control.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Run {
    /// Opens a page.
    Go(String),
    /// Sends a write to `/do/…`.
    Post(&'static str, Value),
    /// Opens a menu or a dialog over the page.
    Layer(String),
    /// A function of the script, and its value.
    Script(&'static str, String),
}

impl Run {
    /// A row of a menu or of the palette.
    pub(crate) fn row(&self, class: &str, content: Html) -> Html {
        html! {
            @match self {
                Self::Go(href) => { a.(class) href=(href) { (content) } }
                Self::Post(path, values) => {
                    button.(class) type="button" data-post=(path) data-values=(values.to_string()) { (content) }
                }
                Self::Layer(path) => { button.(class) type="button" data-layer=(path) { (content) } }
                Self::Script(name, value) => {
                    button.(class) type="button" data-run=(name) data-value=(value) { (content) }
                }
            }
        }
    }
}

/// The action of a command of the palette. `None`: the web interface does not have it.
pub(crate) fn of(cmd: &Cmd, context: &Context) -> Option<Run> {
    let card = context.card.map(|t| t.reference.as_str());
    let project = context.project.map(|p| p.key.as_str());
    let home = project.map_or("/".to_string(), address::project);
    Some(match cmd {
        Cmd::Card(reference) => Run::Go(card_address(reference, &Params::default())),
        Cmd::Move(status) => Run::Post("/do/move", json!({ "cards": card?, "status": status.as_str() })),
        Cmd::Release => Run::Post("/do/move", json!({ "cards": card?, "status": Status::Todo.as_str() })),
        Cmd::ToggleHuman => Run::Post("/do/human", json!({ "card": card?, "on": !context.card?.human })),
        Cmd::Priority(priority) => Run::Post("/do/priority", json!({ "cards": card?, "priority": priority })),
        Cmd::Project(id) => Run::Go(address::project(&context.projects.iter().find(|p| p.id == *id)?.key)),
        Cmd::AllProjects => Run::Go("/".into()),
        Cmd::Switcher => Run::Script("switcher", String::new()),
        Cmd::MyTasks => Run::Go(Params::my_tasks().href(&home)),
        Cmd::View(i) => Run::Go(Params::filter(&context.config.gui.views.get(*i)?.name).href(&home)),
        Cmd::ApplyFilter(i) => {
            let q = context.config.gui.views.get(*i)?.query.clone();
            Run::Go(Params { q, ..Params::default() }.href(&address::project(project?)))
        }
        Cmd::NewCard => {
            Run::Layer(address::with("/layer/new", &[("project", project?), ("status", Status::Todo.as_str())]))
        }
        Cmd::ToggleAgentsFinish => {
            Run::Post("/do/finish", json!({ "project": project?, "on": !context.project?.agents_can_finish }))
        }
        Cmd::SetPaused(paused) => Run::Post("/do/pause", json!({ "project": project?, "on": paused })),
        Cmd::ProjectUp => Run::Post("/do/order", json!({ "name": project?, "delta": -1 })),
        Cmd::ProjectDown => Run::Post("/do/order", json!({ "name": project?, "delta": 1 })),
        Cmd::Theme(theme) => Run::Post("/do/theme", json!({ "theme": theme_label(*theme) })),
        Cmd::Help => Run::Layer("/layer/help".into()),
        Cmd::Undo => Run::Post("/do/undo", json!({})),
        Cmd::ProjectSettings
        | Cmd::Inbox
        | Cmd::Review
        | Cmd::Agents
        | Cmd::Guide
        | Cmd::RunAgent(..)
        | Cmd::Terminal(_)
        | Cmd::NewTerminal
        | Cmd::Plan
        | Cmd::Plans
        | Cmd::Chats
        | Cmd::Schedules
        | Cmd::NewSchedule
        | Cmd::Costs
        | Cmd::Issues
        | Cmd::Settings
        | Cmd::Floating
        | Cmd::NewWindow => return None,
    })
}
