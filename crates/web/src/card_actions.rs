//! The writes of the dialog of a card, of the questions and of the review. See `actions.rs` for the others.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path as UrlPath, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Form, Router};
use kartaro_app::text::{attachment_markdown, one_line, split_list};
use kartaro_app::{agents, review, reviewers};
use kartaro_core::{Actor, AgentChoice, Error, MAX_ATTACHMENT_BYTES, Status, Step, TaskUpdate, open_question};
use serde::Deserialize;

use crate::actions::{Human, Reply, celebrates, reviewed, write};
use crate::git;
use crate::markdown::is_image;
use crate::question::answers;
use crate::{App, Browser, Shared, problem};

/// A file that is a little too large gets the error of the core, which has the limit in its text.
const BODY_LIMIT: usize = MAX_ATTACHMENT_BYTES + 64 * 1024;

pub(crate) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/do/card", post(texts))
        .route("/do/step", post(step))
        .route("/do/reviewers", post(card_reviewers))
        .route("/do/agent", post(agent))
        .route("/do/seen", post(seen))
        .route("/do/comment", post(comment))
        .route("/do/comment-edit", post(edit_comment))
        .route("/do/comment-delete", post(delete_comment))
        .route("/do/answer", post(answer))
        .route("/do/approve", post(approve))
        .route("/do/note", post(note))
        .route("/do/note-accept", post(accept_note))
        .route("/do/note-delete", post(delete_note))
        .route("/do/attach", post(attach).layer(DefaultBodyLimit::max(BODY_LIMIT)))
        .route("/do/file-delete", post(delete_file))
        .route("/files/{id}", get(file))
}

type Who = Extension<Browser>;

/// The texts of a card. The browser sends only the ones that the human changed.
#[derive(Deserialize)]
struct Texts {
    card: String,
    title: Option<String>,
    description: Option<String>,
    tags: Option<String>,
    waits_on: Option<String>,
    parent: Option<String>,
}

async fn texts(State(app): Shared, Extension(who): Who, Form(form): Form<Texts>) -> Response {
    write(app, who, move |h| {
        let title = form.title.as_deref().map(one_line);
        if title.as_ref().is_some_and(String::is_empty) {
            return Err(Error::Invalid("Enter a title.".into()));
        }
        let up = TaskUpdate {
            title,
            description: form.description,
            tags: form.tags.as_deref().map(split_list),
            waits_on: form.waits_on.as_deref().map(split_list),
            parent: form.parent.map(|p| Some(p.trim().to_string()).filter(|p| !p.is_empty())),
            ..Default::default()
        };
        if !up.is_empty() {
            h.edit().update(&form.card, up)?;
        }
        Ok(Reply::default())
    })
    .await
}

#[derive(Deserialize)]
struct StepChange {
    card: String,
    /// `add`, `done`, `open` or `remove`.
    action: String,
    #[serde(default)]
    index: usize,
    text: String,
}

async fn step(State(app): Shared, Extension(who): Who, Form(form): Form<StepChange>) -> Response {
    write(app, who, move |h| {
        let mut steps = h.svc.task(&form.card)?.steps;
        if form.action == "add" {
            steps.push(Step { text: one_line(&form.text), ..Default::default() });
        } else {
            // An agent can change the list after the page. The change is only for the step that the human saw.
            let Some(own) = steps.get_mut(form.index).filter(|s| s.text == form.text) else {
                return Err(Error::Invalid("The steps changed. Try again.".into()));
            };
            match form.action.as_str() {
                "done" => own.done = true,
                "open" => own.done = false,
                "remove" => drop(steps.remove(form.index)),
                other => return Err(Error::Invalid(format!("unknown action '{other}'"))),
            }
        }
        h.edit().update(&form.card, TaskUpdate { steps: Some(steps), ..Default::default() })?;
        Ok(Reply::default())
    })
    .await
}

#[derive(Deserialize)]
struct ReviewerChoice {
    card: String,
    /// The ID of a reviewer of the project, or the negative ID of a member of the team (`reviewers::Row`).
    id: i64,
    on: bool,
    /// The card follows the project again.
    #[serde(default)]
    default: bool,
}

async fn card_reviewers(State(app): Shared, Extension(who): Who, Form(form): Form<ReviewerChoice>) -> Response {
    write(app, who, move |h| {
        let choice = if form.default {
            None
        } else {
            let t = h.svc.task(&form.card)?;
            let (wf, team) = (h.svc.workflow(&t.project)?, h.svc.team(&t.project)?);
            Some(reviewers::toggle(&wf, &team, t.reviewers.as_ref(), form.id, form.on))
        };
        h.edit().update(&form.card, TaskUpdate { reviewers: Some(choice), ..Default::default() })?;
        Ok(Reply::default())
    })
    .await
}

/// The start of the value of a member in the field "Agent". Its ID follows.
pub(crate) const MEMBER: &str = "member:";

#[derive(Deserialize)]
struct Agent {
    card: String,
    /// A CLI, or `member:3`. Empty = the workflow decides.
    agent: String,
    #[serde(default)]
    profile: String,
    #[serde(default)]
    model: String,
    #[serde(default)]
    effort: String,
}

async fn agent(State(app): Shared, Extension(who): Who, Form(form): Form<Agent>) -> Response {
    write(app, who, move |h| {
        let choice = if form.agent.is_empty() {
            None
        } else if let Some(id) = form.agent.strip_prefix(MEMBER) {
            let id = id.parse().map_err(|_| Error::Invalid("unknown member".into()))?;
            Some(AgentChoice { member: Some(id), ..Default::default() })
        } else {
            known_agent(h, &form.card, &form.agent)?;
            Some(AgentChoice {
                agent: form.agent,
                profile: form.profile.trim().into(),
                model: form.model.trim().into(),
                effort: form.effort.trim().into(),
                member: None,
            })
        };
        h.edit().update(&form.card, TaskUpdate { agent: Some(choice), ..Default::default() })?;
        Ok(Reply::default())
    })
    .await
}

/// Refuses a name that is not one of the agents of the config: Kartaro runs it as a program.
fn known_agent(h: &Human, card: &str, agent: &str) -> Result<(), Error> {
    let current = h.svc.task(card)?.agent.map(|a| a.agent).unwrap_or_default();
    let known = agents::options(&h.config()?, &current).iter().any(|(_, bin)| bin == agent);
    known.then_some(()).ok_or_else(|| Error::Invalid(format!("unknown agent '{agent}'")))
}

#[derive(Deserialize)]
struct Card {
    card: String,
}

/// The human sees the changes of the agents on the card (G-43).
async fn seen(State(app): Shared, Extension(who): Who, Form(form): Form<Card>) -> Response {
    write(app, who, move |h| {
        h.svc.mark_seen(&form.card)?;
        Ok(Reply::default())
    })
    .await
}

#[derive(Deserialize)]
struct NewComment {
    card: String,
    #[serde(default)]
    comment: String,
    /// `changes` also sends the card back to Todo. The comment is the reason.
    #[serde(default)]
    action: String,
}

async fn comment(State(app): Shared, Extension(who): Who, Form(form): Form<NewComment>) -> Response {
    write(app, who, move |h| {
        let comment = Some(form.comment.trim().to_string()).filter(|text| !text.is_empty());
        if form.action != "changes" {
            let comment = Some(comment.ok_or_else(|| Error::Invalid("Enter a comment.".into()))?);
            h.edit().update(&form.card, TaskUpdate { comment, ..Default::default() })?;
            return Ok(Reply::default());
        }
        let d = h.svc.task_detail(&form.card)?;
        // The page can be older than the card.
        if d.task.status != Status::Review {
            return Err(Error::Invalid(format!("{} is not in Review.", d.task.reference)));
        }
        if comment.is_none() && !review::has_note(&d) {
            return Err(Error::Invalid(review::NO_REASON.into()));
        }
        let left = reviewed(h.svc, std::slice::from_ref(&form.card), Status::Todo);
        let up = TaskUpdate { status: Some(Status::Todo), comment, ..Default::default() };
        h.edit().change_status(&form.card, up)?;
        Ok(Reply { celebrate: celebrates(h.svc, h.home, left)?, ..Default::default() })
    })
    .await
}

#[derive(Deserialize)]
struct CommentChange {
    card: String,
    id: i64,
    #[serde(default)]
    text: String,
}

async fn edit_comment(State(app): Shared, Extension(who): Who, Form(form): Form<CommentChange>) -> Response {
    write(app, who, move |h| {
        h.svc.update_comment(&Actor::Human, &form.card, form.id, form.text.trim())?;
        Ok(Reply::default())
    })
    .await
}

async fn delete_comment(State(app): Shared, Extension(who): Who, Form(form): Form<CommentChange>) -> Response {
    write(app, who, move |h| {
        h.svc.delete_comment(&Actor::Human, &form.card, form.id)?;
        Ok(Reply::default())
    })
    .await
}

/// The answers of the open question. The fields depend on the question, so the form has no fixed type.
async fn answer(State(app): Shared, Extension(who): Who, Form(fields): Form<Vec<(String, String)>>) -> Response {
    write(app, who, move |h| {
        let field = |name: &str| fields.iter().find(|(own, _)| own == name).map_or("", |(_, value)| value.as_str());
        let card = field("card");
        let d = h.svc.task_detail(card)?;
        // The answer is for the question that the human read, not for a newer one.
        let open = open_question(d.task.status, &d.comment_list).filter(|q| q.id.to_string() == field("question"));
        let open = open.ok_or_else(|| Error::Invalid(format!("{card} does not wait for this answer now.")))?;
        h.svc.answer(card, &answers(&open.questions, &fields)?)?;
        Ok(Reply { toast: Some(format!("Sent the answer to {card}")), ..Default::default() })
    })
    .await
}

#[derive(Deserialize)]
struct Approve {
    card: String,
    /// The branch of the card stays as it is.
    #[serde(default)]
    no_merge: bool,
}

async fn approve(State(app): Shared, Extension(who): Who, Form(form): Form<Approve>) -> Response {
    write(app, who, move |h| {
        let t = h.svc.task(&form.card)?;
        if t.status != Status::Review {
            return Err(Error::Invalid(format!("{} is not in Review.", t.reference)));
        }
        if !form.no_merge
            && let Some(layer) = git::approval(h.svc, &t)?
        {
            return Ok(Reply { layer: Some(layer), ..Default::default() });
        }
        let left = reviewed(h.svc, std::slice::from_ref(&t.reference), Status::Done);
        h.edit().change_status(&t.reference, TaskUpdate { status: Some(Status::Done), ..Default::default() })?;
        Ok(Reply { celebrate: celebrates(h.svc, h.home, left)?, close: Some(t.reference), ..Default::default() })
    })
    .await
}

#[derive(Deserialize)]
struct NewNote {
    project: String,
    text: String,
}

/// Keeps a text in the memory of a project (P-43).
async fn note(State(app): Shared, Extension(who): Who, Form(form): Form<NewNote>) -> Response {
    write(app, who, move |h| {
        h.svc.add_note(&Actor::Human, &form.project, &form.text)?;
        Ok(Reply { toast: Some(format!("Saved to the memory of {}", form.project)), ..Default::default() })
    })
    .await
}

#[derive(Deserialize)]
struct NoteChange {
    id: i64,
    #[serde(default)]
    text: String,
}

async fn accept_note(State(app): Shared, Extension(who): Who, Form(form): Form<NoteChange>) -> Response {
    write(app, who, move |h| {
        h.svc.accept_note(&Actor::Human, form.id, &form.text)?;
        Ok(Reply::default())
    })
    .await
}

async fn delete_note(State(app): Shared, Extension(who): Who, Form(form): Form<NoteChange>) -> Response {
    write(app, who, move |h| {
        h.svc.delete_note(&Actor::Human, form.id)?;
        Ok(Reply::default())
    })
    .await
}

#[derive(Deserialize)]
struct NewFile {
    card: String,
    name: String,
}

/// Attaches the body of the request. The reply has the Markdown of the file, for the field that got the paste.
async fn attach(
    State(app): Shared,
    Extension(who): Who,
    Query(new): Query<NewFile>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let mime = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).map(String::from);
    write(app, who, move |h| {
        let file = h.svc.add_attachment_bytes(&Actor::Human, &new.card, &new.name, mime.as_deref(), &body)?;
        Ok(Reply { insert: Some(attachment_markdown(&file)), ..Default::default() })
    })
    .await
}

#[derive(Deserialize)]
struct FileOf {
    card: String,
    id: i64,
}

async fn delete_file(State(app): Shared, Extension(who): Who, Form(form): Form<FileOf>) -> Response {
    write(app, who, move |h| {
        h.svc.delete_attachment(&form.card, form.id)?;
        Ok(Reply::default())
    })
    .await
}

/// A file of a card. The page shows the usual images. The browser only downloads each other type: an agent can
/// attach a page or an SVG with a script, and here it has the address of the board.
async fn file(State(app): Shared, UrlPath(id): UrlPath<i64>) -> Response {
    let read = move || {
        let file = app.pool.read(|svc| svc.attachment(id))?;
        let bytes = std::fs::read(&file.file).map_err(|_| Error::NotFound("The file does not exist.".into()))?;
        Ok::<_, Error>((file, bytes))
    };
    match tokio::task::spawn_blocking(read).await {
        Ok(Ok((file, bytes))) => {
            let shows = is_image(&file.mime);
            content(&file.name, if shows { &file.mime } else { "application/octet-stream" }, shows, bytes)
        }
        Ok(Err(Error::NotFound(e))) => problem(StatusCode::NOT_FOUND, &e),
        _ => problem(StatusCode::INTERNAL_SERVER_ERROR, "Kartaro cannot read the file."),
    }
}

/// The reply with a file. With `inline` the browser can show it as a page of its own, else it only downloads it.
pub(crate) fn content(name: &str, kind: &str, inline: bool, bytes: Vec<u8>) -> Response {
    let place = format!("{}; filename*=UTF-8''{}", if inline { "inline" } else { "attachment" }, encoded(name));
    let value = |text: &str| HeaderValue::from_str(text).unwrap_or(HeaderValue::from_static(""));
    ([(header::CONTENT_TYPE, value(kind)), (header::CONTENT_DISPOSITION, value(&place))], bytes).into_response()
}

/// A name for a header (RFC 5987).
fn encoded(name: &str) -> String {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"-._".contains(&b);
    name.bytes().map(|b| if plain(b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_cannot_change_the_header() {
        assert_eq!(encoded("report-1.pdf"), "report-1.pdf");
        assert_eq!(encoded("a\"; x=\r\n é"), "a%22%3B%20x%3D%0D%0A%20%C3%A9");
    }
}
