//! The dialog of a card, over its board.

use kartaro_app::copy::comment_text;
use kartaro_app::palette;
use kartaro_core::{Comment, Error, TaskDetail, age};
use maud::{Html, html};

use crate::address;
use crate::shell::Page;
use crate::theme;
use crate::ui::{avatar, icon, priority_bars, status_icon};

/// The title of the document and the dialog.
pub(crate) fn dialog(page: &Page, reference: &str) -> Result<(String, Html), Error> {
    let d = page.svc.task_detail(reference)?;
    let t = &d.task;
    let close = page.params.href(&address::project(&t.project));
    let html = html! {
        // `app.js` opens it over the page. Escape follows the link "Close".
        dialog #card.dialog data-modal aria-labelledby="card-title" {
            header {
                span.status { (status_icon(t.status)) (t.status.label()) }
                span.mono.muted { (t.reference) }
                @if let Some(p) = t.priority { (priority_bars(p)) }
                span.space {}
                a.icon-button href=(close) data-close aria-label="Close" title="Close" { (icon("x")) }
            }
            div.scroll { (body(&d, page.now)) }
        }
    };
    Ok((format!("{} {}", t.reference, t.title), html))
}

fn body(d: &TaskDetail, now: i64) -> Html {
    let t = &d.task;
    html! {
        h2 #card-title.title { (t.title) }
        @if !t.tags.is_empty() || t.owner.is_some() {
            p.line {
                @if let Some(owner) = &t.owner { (avatar(owner)) span.muted { (owner) } }
                @for tag in &t.tags { span.pill.(theme::class(Some(palette::tag_color(tag)))) { (tag) } }
            }
        }
        @if !t.waits_on.is_empty() { p.muted { "Waits on " (t.waits_on.join(", ")) } }
        @if !t.description.is_empty() { div.text { (t.description) } }
        @if !t.steps.is_empty() {
            h3.section { "Steps" }
            ul.steps {
                @for step in &t.steps {
                    li.done[step.done] { (icon(if step.done { "circle-check" } else { "circle" })) span { (step.text) } }
                }
            }
        }
        @if !d.comment_list.is_empty() {
            h3.section { "Comments" }
            @for c in &d.comment_list { (comment(c, now)) }
        }
        @if !d.logs.is_empty() {
            h3.section { "Work log" }
            ul.log {
                @for l in &d.logs { li { span.muted { (age(l.created_at, now)) " · " (l.author) } " " (l.body) } }
            }
        }
    }
}

fn comment(c: &Comment, now: i64) -> Html {
    html! {
        section.comment {
            p.line { (avatar(&c.author)) strong { (c.author) } span.muted { (c.kind.as_str()) " · " (age(c.created_at, now)) } }
            div.text { (comment_text(c)) }
        }
    }
}
