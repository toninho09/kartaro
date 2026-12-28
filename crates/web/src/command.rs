//! What a control of the page does in the browser. `assets/app.js` reads the `data-` values.

use kartaro_app::commands::{Cmd, Context, theme_label};
use kartaro_core::Status;
use maud::{Html, html};
use serde_json::{Value, json};

use crate::actions::card_address;
use crate::address::{self, AGENTS, CHATS, COSTS, INBOX, MY_TASKS, PLANS, Params, REVIEW, SCHEDULES, SETTINGS};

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
        Cmd::Inbox => Run::Go(Params::view(INBOX).href(&home)),
        Cmd::Review => Run::Go(Params::view(REVIEW).href(&home)),
        Cmd::MyTasks => Run::Go(Params::view(MY_TASKS).href(&home)),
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
        Cmd::Guide => Run::Post("/do/guide", json!({ "on": true, "project": project.unwrap_or_default() })),
        Cmd::Agents => Run::Go(Params::view(AGENTS).href(&home)),
        Cmd::Chats => Run::Go(Params::view(CHATS).href(&address::project(project?))),
        Cmd::Plan => Run::Layer(address::with("/layer/plan", &[("project", project?)])),
        Cmd::Plans => Run::Go(Params::view(PLANS).href(&address::project(project?))),
        Cmd::Schedules => Run::Go(Params::view(SCHEDULES).href(&address::project(project?))),
        Cmd::NewSchedule => Run::Layer(address::with("/layer/schedule", &[("project", project?)])),
        Cmd::Issues => Run::Layer(address::with("/layer/issues", &[("project", project?)])),
        Cmd::Costs => Run::Go(Params::view(COSTS).href(&address::project(project?))),
        Cmd::RunAgent(bin, mode) => {
            Run::Post("/do/run-agent", json!({ "card": card?, "agent": bin, "mode": mode.as_str() }))
        }
        Cmd::Settings => Run::Go(Params::view(SETTINGS).href(&home)),
        Cmd::ProjectSettings => Run::Go(Params::view(SETTINGS).href(&address::project(project?))),
        Cmd::Terminal(_) | Cmd::NewTerminal | Cmd::Floating | Cmd::NewWindow => {
            return None;
        }
    })
}

#[cfg(test)]
mod tests {
    use kartaro_core::config::{Config, ThemeChoice};
    use kartaro_core::{Actor, NewTask, Service};

    use super::*;

    /// The commands that need a project or a card do nothing without it, and the ones of the native window never do.
    #[test]
    fn a_command_needs_its_project_and_its_card() {
        let dir = std::env::temp_dir().join(format!("kartaro-web-command-{}", std::process::id()));
        let mut svc = Service::open(&dir.join("kartaro.db")).unwrap();
        svc.create_project("api", "The API").unwrap();
        svc.create_task(&Actor::Human, "api", NewTask { title: "One".into(), ..Default::default() }).unwrap();
        let (projects, card, config) = (svc.list_projects().unwrap(), svc.task("api#1").unwrap(), Config::default());
        let context = |full: bool| Context {
            config: &config,
            projects: &projects,
            project: full.then(|| &projects[0]),
            card: full.then_some(&card),
            issues: false,
            native: false,
            terminals: Vec::new(),
            talks: Vec::new(),
        };
        let go = |address: &str| Some(Run::Go(address.into()));
        let (with, without) = (context(true), context(false));
        for (cmd, one, all) in [
            (Cmd::Inbox, "/p/api?view=inbox", "/?view=inbox"),
            (Cmd::Review, "/p/api?view=review", "/?view=review"),
            (Cmd::MyTasks, "/p/api?view=my-tasks", "/?view=my-tasks"),
            (Cmd::AllProjects, "/", "/"),
            (Cmd::Project(projects[0].id), "/p/api", "/p/api"),
            (Cmd::Card("api#1".into()), "/p/api/1", "/p/api/1"),
        ] {
            assert_eq!((of(&cmd, &with), of(&cmd, &without)), (go(one), go(all)));
        }
        for (cmd, path) in [
            (Cmd::Move(Status::Doing), "/do/move"),
            (Cmd::Release, "/do/move"),
            (Cmd::ToggleHuman, "/do/human"),
            (Cmd::Priority(None), "/do/priority"),
            (Cmd::ToggleAgentsFinish, "/do/finish"),
            (Cmd::SetPaused(true), "/do/pause"),
            (Cmd::ProjectUp, "/do/order"),
            (Cmd::ProjectDown, "/do/order"),
        ] {
            assert!(matches!(of(&cmd, &with), Some(Run::Post(own, _)) if own == path), "{path}");
            assert_eq!(of(&cmd, &without), None, "{path}");
        }
        assert!(matches!(of(&Cmd::NewCard, &with), Some(Run::Layer(_))));
        for cmd in [Cmd::NewCard, Cmd::ApplyFilter(0), Cmd::View(9), Cmd::Project(99)] {
            assert_eq!(of(&cmd, &without), None);
        }
        for cmd in [Cmd::Theme(ThemeChoice::Dark), Cmd::Undo, Cmd::Help, Cmd::Switcher] {
            assert!(of(&cmd, &without).is_some());
        }
        for cmd in [Cmd::Terminal(1), Cmd::NewTerminal, Cmd::Floating, Cmd::NewWindow] {
            assert_eq!(of(&cmd, &with), None);
        }
    }
}
