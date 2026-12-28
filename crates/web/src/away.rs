//! "While you were away" (P-68). A key or the mouse in the browser is a use of the board, as in the window.

use std::sync::Arc;

use axum::extract::State;
use axum::response::Response;
use axum::routing::post;
use axum::{Extension, Router};
use kartaro_app::away::{ITEMS_SHOWN, TITLE, detail, line, more};
use kartaro_app::board::Scope;
use kartaro_app::palette;
use kartaro_app::text::plain_title;
use kartaro_core::{DigestItem, Status, age, now};
use maud::{Html, html};

use crate::actions::{Reply, answer};
use crate::address::{INBOX, Params};
use crate::shell::Page;
use crate::ui::{colored, icon, status_icon};
use crate::{App, Browser, Shared};

pub(crate) fn routes() -> Router<Arc<App>> {
    Router::new().route("/do/used", post(used)).route("/do/away-dismiss", post(dismiss))
}

/// The script sends it at most one time each minute.
async fn used(State(app): Shared, Extension(_): Extension<Browser>) -> Response {
    answer(move || {
        let away = app.pool.read(|svc| Ok(app.live.away().used(svc, now())))?;
        Ok(Reply { away, ..Default::default() })
    })
    .await
}

async fn dismiss(State(app): Shared, Extension(_): Extension<Browser>) -> Response {
    answer(move || {
        app.live.away().dismiss();
        Ok(Reply::default())
    })
    .await
}

/// `true` when the page shows the full digest: "Waiting for me" of all the projects, because the digest is of all of them.
fn shows_digest(page: &Page) -> bool {
    page.scope == Some(Scope::Inbox) && page.project.is_none()
}

fn dismiss_button() -> Html {
    html! { button.button.quiet type="button" data-post="/do/away-dismiss" { "Dismiss" } }
}

/// The line above the other pages.
pub(crate) fn bar(page: &Page) -> Html {
    let digest = page.away.as_ref().filter(|_| !shows_digest(page));
    html! {
        @if let Some((digest, ..)) = digest {
            div.away-line {
                (icon("clock")) span.name { (line(digest)) }
                a.button.quiet href=(Params::view(INBOX).href("/")) { "Show" }
                (dismiss_button())
            }
        }
    }
}

/// The digest at the top of "Waiting for me".
pub(crate) fn digest(page: &Page) -> Option<Html> {
    let (digest, from, to) = page.away.as_ref().filter(|_| shows_digest(page))?;
    let failed = colored(("triangle-alert", Some(palette::DANGER)));
    Some(html! {
        section.away {
            h2.line { (icon("clock")) (TITLE) small.muted { (age(*from, *to)) } span.space {} (dismiss_button()) }
            (group(page, "Finished", &status_icon(Status::Done), &digest.finished))
            (group(page, "Failed", &failed, &digest.failed))
            @if let Some(text) = digest.spent.text() { p.line { (icon("coins")) "Agents: " (text) } }
            (group(page, "Ready for review", &status_icon(Status::Review), &digest.review))
        }
    })
}

fn group(page: &Page, name: &str, mark: &Html, items: &[DigestItem]) -> Html {
    let text = |item: &DigestItem| {
        html! {
            @if let Some(r) = &item.reference { span.reference { (r) } }
            span.name { (plain_title(&item.title)) }
            small.muted.name { (detail(item)) }
        }
    };
    html! {
        @if !items.is_empty() {
            h3.line { (mark) (name) " (" (items.len()) ")" }
            ul {
                @for item in items.iter().take(ITEMS_SHOWN) {
                    li {
                        @if let Some(r) = &item.reference { a.line href=(page.card(r)) { (text(item)) } }
                        @else { span.line { (text(item)) } }
                    }
                }
            }
            @if let Some(more) = more(items) { p.muted.small { (more) } }
        }
    }
}
