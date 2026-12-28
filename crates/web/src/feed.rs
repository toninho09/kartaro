//! What waits for the human: the questions of the agents (G-64) and the cards in Review (G-135).

use kartaro_app::board::Board;
use kartaro_app::review;
use kartaro_app::runs::Runs;
use kartaro_app::talks::TalkState;
use kartaro_app::text::plain_title;
use kartaro_core::{Error, InboxItem, Note, Plan, Status, Task, age};
use maud::{Html, html};
use serde_json::json;

use crate::address;
use crate::away;
use crate::git::Branches;
use crate::markdown::{Links, render};
use crate::plans;
use crate::question;
use crate::shell::Page;
use crate::talk::state_mark;
use crate::ui::{avatar, colored, icon, status_icon};

/// "Waiting for me": the digest of an absence, the conversations that wait, each open question with its form, the plans, then the notes that the agents suggest.
pub(crate) fn inbox(page: &Page) -> Result<Html, Error> {
    let items = page.overview.inbox.iter().map(|item| question_item(page, item)).collect::<Result<Vec<_>, _>>()?;
    let notes: Vec<&Note> =
        page.notes.iter().filter(|n| page.project.as_ref().is_none_or(|p| p.key == n.project)).collect();
    let plans: Vec<&Plan> = plans::waiting(page).collect();
    let bells: Vec<_> =
        page.bells.iter().filter(|b| page.project.as_ref().is_none_or(|p| p.key == b.project)).collect();
    let away = away::digest(page);
    Ok(html! {
        div.feed {
            @if away.is_none() && bells.is_empty() && items.is_empty() && notes.is_empty() && plans.is_empty() { (nothing("circle-check", "All clear", "No question waits for you.")) }
            @if let Some(away) = away { (away) }
            @for bell in bells {
                div.row.bell-row {
                    (colored(state_mark(TalkState::Waits)))
                    div.about { h3 { a.cover href=(bell.address) { (bell.title) } } p.muted.small { (bell.text) } }
                    a.button.over href=(bell.address) { "Open" }
                }
            }
            ul.cards { @for item in &items { (item) } }
            @for plan in plans { (plans::waiting_item(page, plan)) }
            @for note in notes { (note_item(page, note)) }
        }
    })
}

/// The text of an empty list.
pub(crate) fn nothing(mark: &str, title: &str, text: &str) -> Html {
    html! { div.nothing { (icon(mark)) strong { (title) } p.muted { (text) } } }
}

fn question_item(page: &Page, item: &InboxItem) -> Result<Html, Error> {
    let t = &item.task;
    // The question can show a file of the card.
    let files = page.svc.task_detail(&t.reference)?.attachments;
    let address = |card: &str| page.card(card);
    let links = Links { card: &address, files: &files };
    let asked = age(item.question.created_at, page.now);
    Ok(html! {
        li.ask id={ "ask-" (t.id) } data-card=(t.reference) {
            p.line.muted {
                (status_icon(t.status))
                span.reference { (t.reference) }
                span { (t.project) }
                span.space {}
                (avatar(&item.question.author)) (item.question.author)
                span title={ "The agent asked " (asked) " ago" } { (asked) }
            }
            h3 { a.cover href=(page.card(&t.reference)) title="Open the card" { (plain_title(&t.title)) } }
            @if !t.description.trim().is_empty() {
                details { summary.muted { "Description" } (render(&t.description, &links)) }
            }
            (question::form(&t.reference, &item.question, "feed", &links))
        }
    })
}

/// A note that an agent suggests for the memory of a project (P-43). The agents read it after "Accept".
fn note_item(page: &Page, n: &Note) -> Html {
    let id = n.id.to_string();
    html! {
        section.ask.note {
            p.line.muted {
                (icon("book-open"))
                span.name { (n.author) " suggests a note for the memory of " (n.project) }
                span { (age(n.created_at, page.now)) }
            }
            div.text { (n.body) }
            p.line {
                span.space {}
                button.button.quiet type="button" data-post="/do/note-delete" data-values=(json!({ "id": n.id }).to_string()) {
                    "Delete"
                }
                button.button.quiet type="button" data-layer=(address::with("/layer/note", &[("id", &id)])) { "Edit" }
                button.button type="button" data-post="/do/note-accept"
                    data-values=(json!({ "id": n.id, "text": n.body }).to_string()) { (icon("check")) "Accept" }
            }
        }
    }
}

/// "To review": the cards in Review, in one list.
pub(crate) fn review(page: &Page, board: &Board, runs: &Runs, branches: &Branches) -> Html {
    let tasks = &board.columns[Status::Review.index()];
    html! {
        div.feed.wide {
            @if tasks.is_empty() {
                (nothing("eye", "Nothing to review", "The cards that agents finish show here."))
            }
            ul.cards.reviews { @for t in tasks { (review_item(page, t, runs, branches)) } }
        }
    }
}

fn review_item(page: &Page, t: &Task, runs: &Runs, branches: &Branches) -> Html {
    let agents = runs.approvals.get(&t.id).map(Vec::as_slice);
    let approval = review::approval_line(agents, runs.progress.get(&t.id).map(Vec::as_slice));
    html! {
        li.row id={ "review-" (t.id) } data-card=(t.reference) data-can-queue[branches.can_queue(t)] {
            (status_icon(t.status))
            div.about {
                h3 {
                    span.reference { (t.reference) }
                    a.cover href=(page.card(&t.reference)) { (plain_title(&t.title)) }
                }
                p.line.muted {
                    @if let Some(owner) = &t.owner { (avatar(owner)) (owner) " ·" }
                    span { (t.project) " · " (age(t.status_at, page.now)) " ·" }
                    @if let Some((text, all)) = approval { span.approved[all] { (text) } span { "·" } }
                    span { (review::code_text(t)) }
                }
            }
            div.line.over {
                button.button.quiet type="button" title="Request changes (Shift+R)" data-run="changes" data-value=(t.reference) {
                    "Request changes"
                }
                button.button type="button" title="Approve (Shift+A)" data-post="/do/approve"
                    data-values=(json!({ "card": t.reference }).to_string()) { (icon("check")) (branches.approve(t)) }
            }
        }
    }
}
