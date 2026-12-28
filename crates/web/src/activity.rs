//! The activity of a card: the changes, the work log and the comments on one time line, oldest first (G-84).

use kartaro_core::{Comment, CommentKind, HUMAN, LineRef, Side, TaskDetail, age, answer_of, open_question};
use maud::{Html, html};

use crate::address;
use crate::markdown::{Links, file_address, is_image, render};
use crate::question;
use crate::ui::{avatar, icon};

/// One entry: its time, its place between the entries of the same time, its author and its content.
struct Entry<'a> {
    at: i64,
    /// A change comes before a line of the log, and the comments come last.
    order: u8,
    author: &'a str,
    question: bool,
    content: Html,
}

pub(crate) fn section(d: &TaskDetail, links: &Links, now: i64) -> Html {
    let t = &d.task;
    let ago = |at: i64| format!("{} ago", age(at, now));
    let changes = d.changes.iter().rev().map(|c| Entry {
        at: c.created_at,
        order: 0,
        author: who(&c.actor_kind, &c.actor_name),
        question: false,
        content: html! { p { (c.line(now)) } },
    });
    let logs = d.logs.iter().map(|l| Entry {
        at: l.created_at,
        order: 1,
        author: who(&l.author_kind, &l.author),
        question: false,
        content: html! {
            p.line.muted { strong { (l.author) } " logged · " (ago(l.created_at)) }
            div.text { (l.body) }
        },
    });
    let open = open_question(t.status, &d.comment_list).map(|q| q.id);
    let comments = d.comment_list.iter().map(|c| Entry {
        at: c.created_at,
        order: 2,
        author: who(&c.author_kind, &c.author),
        question: c.kind == CommentKind::Question,
        content: comment(d, c, open == Some(c.id), links, &ago(c.created_at)),
    });
    let mut entries: Vec<Entry> = changes.chain(logs).chain(comments).collect();
    entries.sort_by_key(|e| (e.at, e.order));
    html! {
        h3.section { "Activity" }
        p.muted { "Created by " (t.created_by) " · " (ago(t.created_at)) }
        @if entries.is_empty() { p.muted { "No activity yet" } }
        ol.activity {
            @for e in &entries {
                li.asks[e.question] {
                    (avatar(e.author))
                    div.entry { (e.content) }
                }
            }
        }
    }
}

fn comment(d: &TaskDetail, c: &Comment, open: bool, links: &Links, ago: &str) -> Html {
    let card = &d.task.reference;
    let id = c.id.to_string();
    let what = match c.kind {
        CommentKind::Question => " asked",
        CommentKind::Answer => " answered",
        CommentKind::Note => "",
    };
    html! {
        p.line.muted {
            strong { (c.author) } (what) " · " (ago)
            @if c.edited_at.is_some() { " (edited)" }
            @if let Some(n) = &c.note {
                span.place { "on " (n.path) ":" (n.lines()) " · round " (n.round) " · "
                    @if c.open_note() { "open" } @else { "resolved" } }
            }
            span.space {}
            @if c.kind == CommentKind::Note {
                @let query = [("card", card.as_str()), ("id", id.as_str())];
                span.actions {
                    button.button.quiet type="button" data-layer=(address::with("/layer/comment", &query)) { "Edit" }
                    button.button.quiet.danger type="button"
                        data-layer=(address::with("/layer/comment-delete", &query)) { "Delete" }
                }
            }
        }
        @if open {
            p.muted { "Answer it at the top" }
        } @else if c.kind == CommentKind::Question && !c.questions.is_empty() {
            (question::answered(&d.task.project, c, answer_of(&d.comment_list, c.id), links))
        } @else if c.kind == CommentKind::Answer && !c.answers.is_empty() {
            // The question above shows the selected options.
            p.muted { "Sent the answer" }
        } @else {
            @if let Some(n) = &c.note { (quoted(n)) }
            (render(&c.body, links))
        }
    }
}

/// The code of a line note, with a bar in the color of its side (G-80).
fn quoted(n: &LineRef) -> Html {
    html! {
        pre.quoted.old[n.side == Side::Old] {
            @if !n.is_range() { span.muted { (n.line) "  " } }
            (n.code)
        }
    }
}

/// The name for the mark of an author.
fn who<'a>(kind: &str, name: &'a str) -> &'a str {
    if kind == HUMAN { HUMAN } else { name }
}

/// The files of a card.
pub(crate) fn attachments(d: &TaskDetail) -> Html {
    html! {
        @if !d.attachments.is_empty() {
            h3.section { "Attachments" }
            ul.files {
                @for a in &d.attachments {
                    @let id = a.id.to_string();
                    li {
                        a.thumb href=(file_address(a)) target="_blank" title="Open" {
                            @if is_image(&a.mime) { img src=(file_address(a)) alt="" loading="lazy"; }
                            @else { (icon("file-text")) }
                        }
                        span.name { strong { (a.name) } small.muted { (kartaro_core::size_text(a.size)) } }
                        a.button.quiet href=(file_address(a)) target="_blank" {
                            @if is_image(&a.mime) { "Open" } @else { "Download" }
                        }
                        button.button.quiet.danger type="button"
                            data-layer=(address::with("/layer/file-delete", &[("card", d.task.reference.as_str()),
                                ("name", a.name.as_str()), ("id", id.as_str())])) { "Delete" }
                    }
                }
            }
        }
    }
}
