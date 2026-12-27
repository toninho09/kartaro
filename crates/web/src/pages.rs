//! The pages. `maud` escapes each text, because the text of a card comes from agents and from issues.

use kartaro_app::board::{ARCHIVED_SHOWN, Board, Scope, View};
use kartaro_app::copy::comment_text;
use kartaro_app::projects::{Section, sections};
use kartaro_app::text::{count, progress_text};
use kartaro_core::config::Config;
use kartaro_core::{Attention, Error, Project, Service, Status, Task, age, now};
use maud::{DOCTYPE, Html, html};

/// The version makes a new address for the files of a new Kartaro.
macro_rules! asset {
    ($file:literal) => {
        concat!("/assets/", $file, "?v=", env!("CARGO_PKG_VERSION"))
    };
}

/// htmx runs no code from the page and keeps no page in the storage of the browser.
const HTMX: &str = r#"{"allowEval":false,"allowScriptTags":false,"includeIndicatorStyles":false,"historyCacheSize":0,"refreshOnHistoryMiss":true}"#;

fn shell(title: &str, body: Html) -> Html {
    html! {
        (DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                meta name="color-scheme" content="light dark";
                meta name="htmx-config" content=(HTMX);
                title { (title) }
                link rel="icon" href=(asset!("icon.png"));
                link rel="stylesheet" href=(asset!("style.css"));
                script src=(asset!("htmx.js")) defer {}
                script src=(asset!("sse.js")) defer {}
            }
            body { (body) }
        }
    }
}

/// A page that reads `content` again after each change of the board. `tools` stays as it is, so the user can
/// type in it. The two kinds of request use one queue (`hx-sync`): an old reply never replaces a new one.
fn live(title: &str, place: Html, tools: Html, content: Html) -> Html {
    shell(
        title,
        html! {
            header.top {
                nav { a href="/" { "Kartaro" } (place) }
                (tools)
            }
            main #main hx-ext="sse" sse-connect="/events" {
                // The empty address is the address of the page, with its filter.
                div #content hx-get="" hx-trigger="sse:change" hx-select="#content > *" hx-swap="innerHTML"
                    hx-sync="#main:queue last" { (content) }
            }
        },
    )
}

pub(crate) fn login(error: Option<&str>) -> Html {
    shell(
        "Kartaro",
        html! {
            main.login {
                h1 { "Kartaro" }
                form method="post" action="/login" {
                    label for="token" { "Token" }
                    input #token type="password" name="token" autocomplete="current-password" required autofocus;
                    @if let Some(error) = error { p.error role="alert" { (error) } }
                    button { "Open the board" }
                }
                p.muted { "Run " code { "kartaro serve --show-token" } " on the computer of the board." }
            }
        },
    )
}

pub(crate) fn problem(text: &str) -> Html {
    shell(
        "Kartaro",
        html! {
            header.top { nav { a href="/" { "Kartaro" } } }
            main { p.error role="alert" { (text) } }
        },
    )
}

pub(crate) fn projects(svc: &Service, config: &Config) -> Result<Html, Error> {
    let projects = svc.list_projects()?;
    let attention = svc.attention()?;
    let content = html! {
        @if projects.is_empty() { p.muted { "No projects yet." } }
        @for (section, list) in sections(&projects, &config.gui, "") {
            @if !list.is_empty() {
                section {
                    h2 {
                        @match &section {
                            Section::Pinned => "Pinned",
                            Section::Group(name) => (name),
                            Section::Ungrouped => "Projects",
                        }
                    }
                    ul.projects { @for p in list { li { (project(p, attention.get(&p.id))) } } }
                }
            }
        }
    };
    Ok(live("Kartaro", html! {}, html! {}, content))
}

fn project(p: &Project, attention: Option<&Attention>) -> Html {
    let (questions, reviews) = attention.map_or((0, 0), |a| (a.questions, a.reviews));
    html! {
        a.project href={ "/p/" (p.key) } {
            strong { (p.name) }
            span.muted { (p.key) }
            span { (count(p.open_tasks.max(0) as usize, "open card")) }
            @if questions > 0 { span.awaiting_human { (count(questions, "question")) } }
            @if reviews > 0 { span.review { (reviews) " to review" } }
            @if p.paused { span.muted { "paused" } }
        }
    }
}

pub(crate) fn board(svc: &Service, config: &Config, key: &str, search: &str) -> Result<Html, Error> {
    let project = svc.project(key)?;
    let view = View {
        scope: Some(Scope::Project(project.id)),
        project: Some(project.id),
        search,
        archive_search: "",
        gui: &config.gui,
    };
    let mut board = Board::default();
    // A filter with an error is not an error of the page: the user can still type.
    let error = match board.read(svc, &view) {
        Ok(()) => None,
        Err(Error::Invalid(e)) => Some(e),
        Err(e) => return Err(e),
    };
    let content = html! {
        @if let Some(e) = &error { p.error role="alert" { (e) } }
        div.board {
            @for status in config.gui.columns_for(&project.key) {
                (column(status, &board.columns[status.index()], board.archived_total))
            }
        }
    };
    let tools = html! {
        form method="get" role="search" {
            input type="search" name="q" value=(search) placeholder="Filter, for example tag:api"
                aria-label="Filter the cards" autocomplete="off" hx-get={ "/p/" (project.key) }
                hx-trigger="input changed delay:300ms" hx-target="#content" hx-select="#content > *"
                hx-swap="innerHTML" hx-sync="#main:replace" hx-replace-url="true";
        }
    };
    Ok(live(&project.name, html! { span { (project.name) } }, tools, content))
}

fn column(status: Status, tasks: &[Task], archived: usize) -> Html {
    let total = if status == Status::Archived { archived } else { tasks.len() };
    html! {
        section.column {
            h2 class=(status.as_str()) { (status.label()) " " span.muted { (total) } }
            ul { @for t in tasks { li { (small_card(t)) } } }
            @if total > tasks.len() { p.muted { "The last " (ARCHIVED_SHOWN) " cards. Use the filter to find the others." } }
        }
    }
}

fn link(t: &Task) -> String {
    format!("/p/{}/{}", t.project, t.number)
}

fn small_card(t: &Task) -> Html {
    html! {
        a.card href=(link(t)) {
            span.muted { (t.reference) @if let Some(p) = t.priority { " · P" (p) } }
            span.title { (t.title) }
            (facts(t))
        }
    }
}

/// The small marks of a card.
fn facts(t: &Task) -> Html {
    html! {
        span.facts {
            @if let Some(owner) = &t.owner { span { (owner) } }
            @if t.human { span { "human" } }
            @if t.waiting { span { "waits" } }
            @if let Some(steps) = progress_text(t) { span { (steps) } }
            @if t.comments > 0 { span { (count(t.comments as usize, "comment")) } }
            @for tag in &t.tags { span.tag { (tag) } }
        }
    }
}

pub(crate) fn card(svc: &Service, reference: &str) -> Result<Html, Error> {
    let d = svc.task_detail(reference)?;
    let (t, now) = (&d.task, now());
    let content = html! {
        article {
            p { span class={ "status " (t.status.as_str()) } { (t.status.label()) } @if let Some(p) = t.priority { " P" (p) } }
            h1 { (t.title) }
            (facts(t))
            @if !t.waits_on.is_empty() { p.muted { "Waits for " (t.waits_on.join(", ")) } }
            @if !t.description.is_empty() { div.text { (t.description) } }
            @if !t.steps.is_empty() {
                h2 { "Steps" }
                ul.steps { @for step in &t.steps { li.done[step.done] { (if step.done { "✓" } else { "○" }) " " (step.text) } } }
            }
            @if !d.comment_list.is_empty() {
                h2 { "Comments" }
                @for c in &d.comment_list {
                    section.comment {
                        p.muted { strong { (c.author) } " · " (c.kind.as_str()) " · " (age(c.created_at, now)) }
                        div.text { (comment_text(c)) }
                    }
                }
            }
            @if !d.logs.is_empty() {
                h2 { "Work log" }
                ul.log { @for l in &d.logs { li { span.muted { (age(l.created_at, now)) " · " (l.author) } " " (l.body) } } }
            }
        }
    };
    let place = html! { a href={ "/p/" (t.project) } { (t.project) } span { (t.reference) } };
    Ok(live(&format!("{} {}", t.reference, t.title), place, html! {}, content))
}
