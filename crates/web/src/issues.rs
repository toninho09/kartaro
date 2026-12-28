//! The dialog "Import issues" (P-91, G-165). The browser sends only the numbers of the issues: the server reads the text of
//! each one from the git server.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Extension, Form, Router};
use kartaro_app::issues::{self, FILTERS, Import, NO_ISSUE, NOTE};
use kartaro_core::forge::{Client, Issue, IssueQuery};
use kartaro_core::{Actor, Error};
use maud::{Html, html};
use serde::Deserialize;

use crate::actions::{Reply, answer, change};
use crate::layer::close_button;
use crate::ui::icon;
use crate::{App, Browser, Shared, page};

/// The issues that the server reads at the same time.
const READS: usize = 8;
/// The name of the field of an issue is this text and the number of the issue.
const PICKED: &str = "issue-";

type Who = Extension<Browser>;
type Fields = HashMap<String, String>;

pub(crate) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/layer/issues", get(dialog))
        .route("/layer/issue-list", get(list))
        .route("/do/issues", post(import))
}

#[derive(Deserialize)]
struct Of {
    project: String,
}

async fn dialog(State(app): Shared, Extension(who): Who, Query(q): Query<Of>) -> Response {
    page(app, who, move |svc, _| {
        let title = issues::title(&issues::server(svc, &q.project)?);
        Ok(html! {
            dialog.dialog.issues data-modal aria-label=(title) {
                header { h2.name { (title) } (close_button()) }
                // The script sends it when the dialog opens, and puts the reply in the list.
                form #issue-search data-list="/layer/issue-list" {
                    input type="hidden" name="project" value=(q.project);
                    @for name in FILTERS {
                        input name=(name.to_lowercase()) placeholder=(name) aria-label=(name) autocomplete="off";
                    }
                    button.button { (icon("search")) "Search" }
                }
                form #issue-import data-post="/do/issues" {
                    input type="hidden" name="project" value=(q.project);
                    div.scroll data-part data-counts="Import,issue" { p.muted { "Reading the issues…" } }
                    p.muted.small { (NOTE) }
                    footer {
                        button.button type="button" data-close { "Cancel" }
                        button.button.primary disabled { (issues::button(0)) }
                    }
                }
            }
        })
    })
    .await
}

/// The numbers of the selected issues.
fn picked(f: &Fields) -> BTreeSet<i64> {
    f.keys().filter_map(|name| name.strip_prefix(PICKED)?.parse().ok()).collect()
}

/// One page of the issues. The selected issues of the other pages stay as hidden fields.
async fn list(State(app): Shared, Extension(who): Who, Query(f): Query<Fields>) -> Response {
    let client = app.computer.client.clone();
    page(app, who, move |svc, _| {
        let text = |name: &str| f.get(name).map(|text| text.trim().to_string()).unwrap_or_default();
        let project = text("project");
        let settings = issues::server(svc, &project)?;
        let number = text("page").parse().unwrap_or(1).max(1);
        let [search, label, assignee, milestone] = FILTERS.map(|name| text(&name.to_lowercase()));
        let query = IssueQuery { search, label, assignee, milestone, page: number };
        let known = svc.imported_issues(&project, &settings.host, &settings.path)?;
        let mut picked = picked(&f);
        // The error of the git server is the content of the list.
        let (shown, more, error) = match client(&settings).and_then(|client| client.issues(&query)) {
            Ok(page) => (page.issues, page.more, None),
            Err(e) => (Vec::new(), false, Some(e.to_string())),
        };
        let rows: Vec<Html> =
            shown.iter().map(|issue| row(issue, picked.remove(&issue.number), known.get(&issue.number))).collect();
        let step = |label: &str, to: usize, on: bool| {
            html! { button.button.quiet form="issue-search" name="page" value=(to) disabled[!on] { (label) } }
        };
        Ok(html! {
            @if let Some(e) = &error { p.error { (e) } } @else if rows.is_empty() { p.muted { (NO_ISSUE) } }
            ul { @for row in &rows { (row) } }
            @for number in &picked { input type="hidden" name={ (PICKED) (number) } value="on"; }
            div.line {
                (step("Previous", number.saturating_sub(1).max(1), number > 1))
                small.muted { "Page " (number) }
                (step("Next", number + 1, more))
            }
        })
    })
    .await
}

/// An issue with a card has no choice: the card is there already.
fn row(issue: &Issue, is_picked: bool, card: Option<&String>) -> Html {
    html! {
        li {
            input type="checkbox" name={ (PICKED) (issue.number) } checked[is_picked || card.is_some()] disabled[card.is_some()]
                aria-label={ "#" (issue.number) };
            details {
                summary.line {
                    span.muted.small { "#" (issue.number) }
                    span.name { (issue.title) }
                    small.muted { (issue.labels.join(", ")) }
                    @if let Some(card) = card { small.muted { "in " (card) } }
                }
                p.plain { @if issue.body.trim().is_empty() { "#" (issue.number) " has no text." } @else { (issue.body) } }
            }
        }
    }
}

/// Reads the issues from the git server, some of them at the same time. One error stops the import before the first card.
fn read(client: &Client, numbers: &[i64]) -> Result<Vec<Issue>, Error> {
    let mut found = Vec::with_capacity(numbers.len());
    for part in numbers.chunks(READS) {
        let issues: Vec<_> = std::thread::scope(|s| {
            let reads: Vec<_> = part.iter().map(|number| s.spawn(|| client.issue(*number))).collect();
            reads.into_iter().map(std::thread::ScopedJoinHandle::join).collect()
        });
        for issue in issues {
            found.push(issue.map_err(|_| Error::Invalid("the issue was not read".into()))??);
        }
    }
    Ok(found)
}

async fn import(State(app): Shared, Extension(who): Who, Form(f): Form<Fields>) -> Response {
    answer(move || {
        let project = f.get("project").map_or("", String::as_str);
        let (settings, known) = app.pool.read(|svc| {
            let settings = issues::server(svc, project)?;
            let known = svc.imported_issues(project, &settings.host, &settings.path)?;
            Ok((settings, known))
        })?;
        // After an error, the dialog can send an issue that has its card.
        let numbers: Vec<i64> = picked(&f).into_iter().filter(|number| !known.contains_key(number)).collect();
        if numbers.is_empty() {
            return Err(Error::Invalid("select an issue".into()));
        }
        let found = read(&(app.computer.client)(&settings)?, &numbers)?;
        change(&app, &who, |h| {
            let mut import = Import::default();
            for issue in &found {
                import.add(&h.svc.import_issue(&Actor::Human, project, &settings, issue)?);
            }
            Ok(Reply::toast(import.text()))
        })
    })
    .await
}
