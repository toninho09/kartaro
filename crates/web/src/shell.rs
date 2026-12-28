//! The frame of each page: the document, the sidebar, the project switcher and the header.

use kartaro_app::board::{Scope, View};
use kartaro_app::commands::Cmd;
use kartaro_app::guide::STEPS;
use kartaro_app::overview::Overview;
use kartaro_app::palette;
use kartaro_app::plans::open_count;
use kartaro_app::projects::{Section, sections};
use kartaro_core::config::{Config, ThemeChoice};
use kartaro_core::journal::OrLog;
use kartaro_core::{Digest, Error, Note, Plan, Project, Service, Status, now};
use maud::{DOCTYPE, Html, html};
use serde_json::json;

use crate::actions::card_address;
use crate::address::{self, AGENTS, CHATS, COSTS, GUIDE, INBOX, MY_TASKS, PLANS, Params, REVIEW, SCHEDULES, SETTINGS};
use crate::away;
use crate::command::Run;
use crate::plans;
use crate::ui::{all_mark, asset, count_pill, icon, menu_row, project_mark};

/// htmx runs no code from the page and keeps no page in the storage of the browser.
const HTMX: &str = r#"{"allowEval":false,"allowScriptTags":false,"includeIndicatorStyles":false,"historyCacheSize":0,"scrollIntoViewOnBoost":false}"#;

/// What all the parts of a page read.
pub(crate) struct Page<'a> {
    pub svc: &'a Service,
    pub config: &'a Config,
    pub params: Params,
    /// The round and the part of the code of the open card.
    pub code: (i64, String),
    pub projects: Vec<Project>,
    /// `None` = all the projects.
    pub project: Option<Project>,
    /// `None` = the list of the projects.
    pub scope: Option<Scope>,
    pub overview: Overview,
    /// The notes that wait for the human, of all the projects.
    pub notes: Vec<Note>,
    /// The plans that are not approved, of all the projects.
    pub plans: Vec<Plan>,
    /// The conversations that wait for the human, of all the projects.
    pub bells: Vec<Bell>,
    /// What happened while the human was away, with the start and the end of the absence.
    pub away: Option<(Digest, i64, i64)>,
    pub now: i64,
    /// The steps of "Getting started" that are done. `None`: the guide is closed.
    pub guide: Option<usize>,
    /// The number of agents at work, and `true` when a run failed.
    pub at_work: (usize, bool),
}

/// A conversation that waits for the human (G-88).
pub(crate) struct Bell {
    pub project: String,
    pub address: String,
    pub title: String,
    /// What the agent waits for.
    pub text: &'static str,
}

/// The parts of a page that are not the same on each page.
#[derive(Default)]
pub(crate) struct Parts {
    /// The title of the document.
    pub title: String,
    /// The icon and the name of the view in the header.
    pub heading: (&'static str, String),
    /// The controls of the header.
    pub tools: Html,
    pub content: Html,
    /// The dialog over the content.
    pub dialog: Option<Html>,
}

impl<'a> Page<'a> {
    /// A page of the project `key`, or of all the projects.
    pub(crate) fn new(
        svc: &'a Service,
        config: &'a Config,
        mut params: Params,
        key: Option<&str>,
    ) -> Result<Self, Error> {
        let project = key.map(|key| svc.project(key)).transpose()?;
        let board = project.as_ref().map(|p| Scope::Project(p.id));
        let scope = match params.filter_name() {
            // The human can delete a filter that another page shows.
            Some(name) => config.gui.views.iter().position(|v| v.name == name).map(Scope::View).or(board),
            None => match params.view.as_str() {
                INBOX => Some(Scope::Inbox),
                REVIEW => Some(Scope::Review),
                MY_TASKS => Some(Scope::MyTasks),
                AGENTS => Some(Scope::Agents),
                _ => board,
            },
        };
        // Only the address of a card needs it, and `key` has it now.
        params.all = false;
        let code = (std::mem::take(&mut params.round), std::mem::take(&mut params.part));
        let mut page = Self {
            svc,
            config,
            params,
            code,
            projects: svc.list_projects()?,
            project,
            scope,
            overview: Overview::default(),
            notes: svc.pending_notes().or_log("read.pending_notes").unwrap_or_default(),
            plans: svc.open_plans().or_log("read.open_plans").unwrap_or_default(),
            now: now(),
            bells: Vec::new(),
            away: None,
            guide: None,
            at_work: (0, false),
        };
        let mut overview = Overview::default();
        // The read of the board gives the error of a filter. The other parts of `overview` are correct.
        match overview.read(svc, &page.view(), &page.projects) {
            Ok(()) | Err(Error::Invalid(_)) => {}
            Err(e) => return Err(e),
        }
        page.overview = overview;
        Ok(page)
    }

    pub(crate) fn view(&self) -> View<'_> {
        View {
            scope: self.scope,
            project: self.project.as_ref().map(|p| p.id),
            // The plans, the costs and the log have their own search.
            search: if [PLANS, COSTS, SETTINGS].contains(&self.params.view.as_str()) { "" } else { &self.params.q },
            archive_search: &self.params.archive,
            gui: &self.config.gui,
        }
    }

    /// The project whose board the page shows. `None`: another view.
    pub(crate) fn board_project(&self) -> Option<&Project> {
        let is_board = matches!(self.scope, Some(Scope::Project(_)))
            && ![CHATS, PLANS, SCHEDULES, COSTS, GUIDE, SETTINGS].contains(&self.params.view.as_str())
            && self.params.talk == 0;
        self.project.as_ref().filter(|_| is_board)
    }

    /// The address of the view, without its values.
    pub(crate) fn path(&self) -> String {
        self.project.as_ref().map_or("/".into(), |p| address::project(&p.key))
    }

    /// The view with other values.
    pub(crate) fn href(&self, params: &Params) -> String {
        params.href(&self.path())
    }

    /// The address of a card over this view.
    pub(crate) fn card(&self, reference: &str) -> String {
        self.code_address(reference, 0, "")
    }

    /// The address of a part of the code of a card over this view.
    pub(crate) fn code_address(&self, reference: &str, round: i64, part: &str) -> String {
        card_address(reference, &Params { all: self.project.is_none(), ..self.params.with_code(round, part) })
    }

    /// The address of a layer that reads the cards of this view.
    pub(crate) fn layer(&self, path: &str, query: &[(&str, &str)]) -> String {
        let mut query = query.to_vec();
        query.extend(self.project.as_ref().map(|p| ("project", p.key.as_str())));
        let own = self.params.others("");
        query.extend(own.iter().map(|(name, value)| (name.as_str(), value.as_str())));
        address::with(path, &query)
    }

    pub(crate) fn html(&self, parts: Parts) -> Html {
        let (mark, name) = &parts.heading;
        let app = html! {
            (self.sidebar())
            main.main {
                header.header {
                    button.icon-button.menu-button popovertarget="sidebar" aria-label="Menu" { (icon("menu")) }
                    span.view-mark { (icon(mark)) }
                    h1 { (name) }
                    (parts.tools)
                    button #palette-button.icon-button type="button" title="Command palette" data-card
                        data-layer=(self.layer_of_project("/layer/palette")) { (icon("command")) }
                    @let new = self.overview.new_activity(&self.config.gui);
                    button.icon-button.bell type="button" title="Activity" data-layer=(self.layer_of_project("/layer/activity")) {
                        (icon("bell")) @if new > 0 { span.bubble { (new) } }
                    }
                }
                (away::bar(self))
                (parts.content)
            }
            @if let Some(dialog) = parts.dialog { (dialog) }
        };
        document(
            &parts.title,
            self.config.gui.theme,
            // A link, a form and a change of the board read a full page. htmx puts only its new parts in
            // `#app` (`morph`), so the scroll, the menus and the text in a field stay.
            html! {
                body hx-ext="sse,morph" sse-connect="/events" hx-boost="true" hx-target="#app" hx-select="#app > *"
                    hx-swap="morph:innerHTML" hx-sync="#app:replace" {
                    // The empty address is the address of the page.
                    div #live hidden hx-get="" hx-trigger="sse:change, changed" hx-sync="#app:queue last" {}
                    div #app { (app) }
                    div #layer {}
                    div #toasts role="status" popover="manual" {}
                }
            },
        )
    }

    fn layer_of_project(&self, path: &str) -> String {
        self.project.as_ref().map_or(path.to_string(), |p| address::with(path, &[("project", &p.key)]))
    }

    fn sidebar(&self) -> Html {
        let project = self.project.as_ref();
        let waiting = |p: &Project| self.waiting(p).0;
        let others: usize = project.map_or(0, |own| self.projects.iter().filter(|p| p.id != own.id).map(waiting).sum());
        html! {
            // On a phone, the menu button opens it.
            nav #sidebar.sidebar popover aria-label="Kartaro" {
                button.switcher-button popovertarget="switcher" {
                    @match project {
                        Some(p) => { (project_mark(p)) span.name { (p.name) } }
                        None => { (all_mark()) span.name { "All projects" } }
                    }
                    @if others > 0 {
                        span title="Waiting for you in the other projects" { (count_pill(others, Some(palette::ORANGE))) }
                    }
                    (icon("chevrons-up-down"))
                }
                (self.switcher())
                @if let Some(done) = self.guide {
                    a.nav-item.active[self.params.view == GUIDE] href=(self.href(&Params::view(GUIDE)))
                        aria-current=[(self.params.view == GUIDE).then_some("page")] {
                        (icon(Cmd::Guide.icon())) span.name { "Getting started" } span.count { (done) "/" (STEPS) }
                    }
                }
                @if let Some(p) = project {
                    @let board = self.board_project().is_some();
                    (nav_item(&self.path(), icon("kanban"), "Board", p.open_tasks.max(0) as usize, None, board))
                    @let plans = self.svc.project_plans(p.id).or_log("read.project_plans").unwrap_or_default();
                    (nav_item(&self.href(&Params::view(PLANS)), icon(Cmd::Plans.icon()), "Plans", open_count(&plans), None,
                        self.params.view == PLANS))
                    @let chats = self.svc.chats(&p.key).or_log("read.chats").unwrap_or_default();
                    div.with-dot[chats.iter().any(|s| s.unread)] title=[chats.iter().any(|s| s.unread).then_some("New messages")] {
                        (nav_item(&self.href(&Params::view(CHATS)), icon(Cmd::Chats.icon()), "Conversations", 0, None,
                            self.params.view == CHATS))
                    }
                        @let schedules = self.svc.schedules(&p.key).or_log("read.schedules").unwrap_or_default();
                    (nav_item(&self.href(&Params::view(SCHEDULES)), icon(Cmd::Schedules.icon()), "Schedules",
                        schedules.iter().filter(|s| s.enabled).count(), None, self.params.view == SCHEDULES))
                    (nav_item(&self.href(&Params::view(COSTS)), icon(Cmd::Costs.icon()), "Costs", 0, None, self.params.view == COSTS))
                    hr;
                }
                @let own = |p: &&Project| project.is_none_or(|own| own.id == p.id);
                @let waits: usize = self.projects.iter().filter(own).map(waiting).sum();
                @let review = palette::status_color(Status::Review);
                @for (key, view, cmd, label, count, color, scope) in [
                    ("i", INBOX, Cmd::Inbox, "Waiting for me", waits, Some(palette::ORANGE), Scope::Inbox),
                    ("r", REVIEW, Cmd::Review, "To review", self.overview.review_total, review, Scope::Review),
                    ("u", MY_TASKS, Cmd::MyTasks, "My tasks", self.overview.my_tasks_count, None, Scope::MyTasks),
                ] {
                    div data-key=(key) {
                        (nav_item(&self.href(&Params::view(view)), icon(cmd.icon()), label, count, color,
                            self.scope == Some(scope)))
                    }
                }
                // A failed run waits for the human.
                @let (at_work, failed) = self.at_work;
                div.failed[failed] data-key="a" title=[failed.then_some("An agent failed")] {
                    (nav_item(&self.href(&Params::view(AGENTS)), icon(Cmd::Agents.icon()), "Agents", at_work,
                        palette::status_color(Status::Doing), self.scope == Some(Scope::Agents)))
                }
                @if !self.config.gui.views.is_empty() {
                    h2.section { "Filters" }
                    @for (i, view) in self.config.gui.views.iter().enumerate() { (self.saved_filter(i, &view.name)) }
                }
                hr;
                (nav_item(&self.href(&Params::view(SETTINGS)), icon(Cmd::Settings.icon()), "Settings", 0, None,
                    self.params.view == SETTINGS))
                // The script shows it while the browser did not ask the human yet.
                button.button.quiet #notify type="button" data-own hidden data-run="notify" { (icon("bell")) "Turn on notifications" }
            }
        }
    }

    fn saved_filter(&self, i: usize, name: &str) -> Html {
        let count = self.overview.view_counts.get(i).copied().unwrap_or(0);
        html! {
            div.with-menu data-context {
                (nav_item(&self.href(&Params::filter(name)), icon(Cmd::View(i).icon()), name, count, None,
                    self.scope == Some(Scope::View(i))))
                button.icon-button.more type="button" title="Change the filter" data-menu
                    data-layer=(address::with("/layer/view-menu", &[("name", name)])) { (icon("ellipsis")) }
            }
        }
    }

    /// The controls of the selected cards. They show in place of the other controls of the header.
    pub(crate) fn selection(&self) -> Html {
        html! {
            div.selection {
                strong #selected data-own {}
                button.button type="button" popovertarget="selected-move" { "Move to" (icon("chevron-down")) }
                div #selected-move.menu.under popover {
                    @for s in Status::ALL {
                        div data-selection {
                            (menu_row(kartaro_app::marks::status_icon(s), s.label(),
                                &Run::Post("/do/move", json!({ "status": s.as_str() }))))
                        }
                    }
                }
                button.button type="button" data-selection data-layer="/layer/tag" { "Tag" }
                button.button type="button" popovertarget="selected-priority" { "Priority" (icon("chevron-down")) }
                div #selected-priority.menu.under popover {
                    @for p in [None, Some(0), Some(1), Some(2), Some(3)] {
                        @let label = p.map_or("None".to_string(), |p: u8| format!("P{p}"));
                        div data-selection {
                            (menu_row("flag", &label, &Run::Post("/do/priority", json!({ "priority": p }))))
                        }
                    }
                }
                // The script shows it when a selected card can go in the merge queue.
                button.button #selected-merge type="button" data-selection data-layer="/layer/queue" hidden {
                    (icon("git-merge")) "Merge"
                }
                button.button.danger type="button" data-selection data-layer="/layer/delete" { "Delete" }
                button.icon-button type="button" data-run="clear" title="Clear selection (Esc)" { (icon("x")) }
            }
        }
    }

    fn switcher(&self) -> Html {
        let current = self.project.as_ref().map(|p| p.id);
        html! {
            div #switcher.menu.switcher popover {
                label.search {
                    (icon("search"))
                    input type="search" placeholder="Find a project" aria-label="Find a project" autocomplete="off"
                        data-find="#switcher a";
                }
                (nav_item("/", all_mark(), "All projects", 0, None, current.is_none()))
                @for (section, list) in sections(&self.projects, &self.config.gui, "") {
                    @if !list.is_empty() {
                        h2.section { (section_label(&section)) }
                        @for p in list { (self.switcher_item(p, current == Some(p.id))) }
                    }
                }
            }
        }
    }

    fn switcher_item(&self, p: &Project, active: bool) -> Html {
        html! {
            a.nav-item.active[active] href=(address::project(&p.key)) aria-current=[active.then_some("page")]
                title=[p.paused.then_some("Agents paused")] {
                (project_mark(p))
                span.name { (p.name) }
                (self.attention(p))
            }
        }
    }

    /// The questions, the conversations that wait, the suggested notes and the drafts of a project, and its cards in Review.
    fn waiting(&self, p: &Project) -> (usize, usize) {
        let (questions, reviews) = self.overview.attention.get(&p.id).map_or((0, 0), |a| (a.questions, a.reviews));
        let notes = self.notes.iter().filter(|n| n.project == p.key).count();
        let plans = plans::waiting(self).filter(|plan| plan.project == p.key).count();
        let bells = self.bells.iter().filter(|b| b.project == p.key).count();
        (questions + bells + notes + plans, reviews)
    }

    /// What waits for the human in a project (G-159).
    pub(crate) fn attention(&self, p: &Project) -> Html {
        let (questions, reviews) = self.waiting(p);
        let review = palette::status_color(Status::Review);
        html! {
            @if questions > 0 { span title="Waiting for me" { (count_pill(questions, Some(palette::ORANGE))) } }
            @if reviews > 0 { span title="To review" { (count_pill(reviews, review)) } }
        }
    }
}

pub(crate) fn section_label(section: &Section) -> &str {
    match section {
        Section::Pinned => "Pinned",
        Section::Group(name) => name,
        Section::Ungrouped => "Projects",
    }
}

fn nav_item(href: &str, mark: Html, label: &str, count: usize, color: Option<u32>, active: bool) -> Html {
    html! {
        a.nav-item.active[active] href=(href) aria-current=[active.then_some("page")] {
            (mark)
            span.name { (label) }
            @if count > 0 { (count_pill(count, color)) }
        }
    }
}

fn document(title: &str, theme: ThemeChoice, body: Html) -> Html {
    let scheme = match theme {
        ThemeChoice::System => "light dark",
        ThemeChoice::Light => "light",
        ThemeChoice::Dark => "dark",
    };
    html! {
        (DOCTYPE)
        html lang="en" data-scheme=(scheme) {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover";
                meta name="color-scheme" content=(scheme);
                meta name="htmx-config" content=(HTMX);
                title { (title) }
                link rel="icon" href=(asset!("icon.png"));
                link rel="stylesheet" href=(asset!("theme.css"));
                link rel="stylesheet" href=(asset!("style.css"));
                script src=(asset!("htmx.js")) defer {}
                script src=(asset!("sse.js")) defer {}
                script src=(asset!("morph.js")) defer {}
                script src=(asset!("app.js")) defer {}
                script src=(asset!("talk.js")) defer {}
            }
            (body)
        }
    }
}

pub(crate) fn login(error: Option<&str>) -> Html {
    document(
        "Kartaro",
        ThemeChoice::System,
        html! {
            body {
                main.login {
                    img src=(asset!("icon.png")) alt="" width="56" height="56";
                    h1 { "Kartaro" }
                    form method="post" action="/login" {
                        label for="token" { "Token" }
                        input #token type="password" name="token" autocomplete="current-password" required autofocus;
                        @if let Some(error) = error { p.error role="alert" { (error) } }
                        button.button.primary { "Open the board" }
                    }
                    p.muted { "Run " code { "kartaro serve --show-token" } " on the computer of the board." }
                }
            }
        },
    )
}

/// A page with only a message. htmx shows the message in a toast, when it asked for the page.
pub(crate) fn problem(text: &str) -> Html {
    document(
        "Kartaro",
        ThemeChoice::System,
        html! {
            body {
                main.login {
                    p.error role="alert" { (text) }
                    a.button href="/" { "All projects" }
                }
            }
        },
    )
}
