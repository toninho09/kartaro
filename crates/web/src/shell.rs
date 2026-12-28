//! The frame of each page: the document, the sidebar, the project switcher and the header.

use kartaro_app::board::{Scope, View};
use kartaro_app::overview::Overview;
use kartaro_app::palette;
use kartaro_app::projects::{Section, sections};
use kartaro_core::config::{Config, ThemeChoice};
use kartaro_core::{Error, Project, Service, Status, now};
use maud::{DOCTYPE, Html, html};

use crate::address::{self, Params};
use crate::ui::{all_mark, asset, count_pill, icon, project_mark};

/// htmx runs no code from the page and keeps no page in the storage of the browser.
const HTMX: &str = r#"{"allowEval":false,"allowScriptTags":false,"includeIndicatorStyles":false,"historyCacheSize":0,"scrollIntoViewOnBoost":false}"#;

/// What all the parts of a page read.
pub(crate) struct Page<'a> {
    pub svc: &'a Service,
    pub config: &'a Config,
    pub params: Params,
    pub projects: Vec<Project>,
    /// `None` = all the projects.
    pub project: Option<Project>,
    pub scope: Option<Scope>,
    pub overview: Overview,
    pub now: i64,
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
    pub(crate) fn new(svc: &'a Service, config: &'a Config, params: Params, key: Option<&str>) -> Result<Self, Error> {
        let project = key.map(|key| svc.project(key)).transpose()?;
        let scope = project.as_ref().map(|p| Scope::Project(p.id));
        let mut page = Self {
            svc,
            config,
            params,
            projects: svc.list_projects()?,
            project,
            scope,
            overview: Overview::default(),
            now: now(),
        };
        let mut overview = Overview::default();
        overview.read(svc, &page.view(), &page.projects)?;
        page.overview = overview;
        Ok(page)
    }

    pub(crate) fn view(&self) -> View<'_> {
        View {
            scope: self.scope,
            project: self.project.as_ref().map(|p| p.id),
            search: &self.params.q,
            archive_search: "",
            gui: &self.config.gui,
        }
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
                }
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
                    div #live hidden hx-get="" hx-trigger="sse:change" hx-sync="#app:queue last" {}
                    div #app { (app) }
                    div #toasts role="status" {}
                }
            },
        )
    }

    fn sidebar(&self) -> Html {
        let project = self.project.as_ref();
        let waiting = |p: &Project| self.overview.attention.get(&p.id).map_or(0, |a| a.questions);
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
                @if let Some(p) = project {
                    @let board = matches!(self.scope, Some(Scope::Project(_)));
                    (nav_item(&address::project(&p.key), icon("kanban"), "Board", p.open_tasks.max(0) as usize, None, board))
                }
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

    /// What waits for the human in a project (G-159).
    pub(crate) fn attention(&self, p: &Project) -> Html {
        let (questions, reviews) = self.overview.attention.get(&p.id).map_or((0, 0), |a| (a.questions, a.reviews));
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
