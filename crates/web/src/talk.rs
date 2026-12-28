//! A conversation with an ACP agent (P-80). The page has its state, its requests and the field. The messages come
//! apart, because they change many times in a second: the script asks only for the new ones (`/talk/{id}/items`).

use std::ops::Range;
use std::sync::Arc;

use axum::extract::{Path as UrlPath, Query, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Extension, Form, Router};
use kartaro_app::agents::Launcher;
use kartaro_app::completion::{self, Item as Row, Kind};
use kartaro_app::conversation::{Item, Log, Part, Tool, summary};
use kartaro_app::marks::Names;
use kartaro_app::palette;
use kartaro_app::plans::chat_line;
use kartaro_app::talks::{Talk, TalkState};
use kartaro_core::config::{Config, TalkDetail};
use kartaro_core::schedule::local_zone;
use kartaro_core::{AcpRequest, AcpRequestKind, Actor, Error, Service, SessionOwner, files, now};
use maud::{Html, html};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::actions::{Reply, card_address, write};
use crate::address::{self, CHATS, Params};
use crate::live::Live;
use crate::markdown::{Links, render};
use crate::plans::{plan_address, tone_class};
use crate::pool::lock;
use crate::question;
use crate::shell::Page;
use crate::ui::{colored, icon};
use crate::{App, Browser, Shared, page};

/// The units that a page shows first, and that "Show earlier messages" adds.
const UNITS: usize = 100;
/// The rows of the menu of the field.
const ROWS: usize = 50;

type Who = Extension<Browser>;

pub(crate) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/talk/{id}/items", get(items))
        .route("/talk/{id}/item/{ix}", get(item_body))
        .route("/layer/talk-menu", get(menu))
        .route("/layer/chat-delete", get(ask_delete))
        .route("/do/talk-send", post(send))
        .route("/do/talk-stop", post(stop))
        .route("/do/talk-end", post(end))
        .route("/do/talk-permission", post(permission))
        .route("/do/talk-answer", post(answer))
        .route("/do/talk-skip", post(skip))
        .route("/do/talk-seen", post(seen))
        .route("/do/chat-pin", post(pin))
        .route("/do/chat-delete", post(delete))
}

/// The address of a conversation in the page of its project.
pub(crate) fn talk_address(project: &str, id: i64, is_chat: bool) -> String {
    let view = if is_chat { CHATS.to_string() } else { String::new() };
    Params { view, talk: id, ..Params::default() }.href(&address::project(project))
}

/// The icon and the color of a state.
pub(crate) fn state_mark(state: TalkState) -> (&'static str, Option<u32>) {
    match state {
        TalkState::Working => ("loader-circle", Some(palette::GREEN)),
        TalkState::Asks | TalkState::Waits => ("bell", Some(palette::ORANGE)),
        TalkState::Idle | TalkState::Ended => ("message-square", None),
    }
}

/// The conversation `id` as it is now.
pub(crate) fn read(svc: &Service, live: &Live, id: i64) -> Result<Talk, Error> {
    let session = svc.session(id)?;
    let mut talk = Talk::new(session.clone());
    // The thread of the notifications sends the notice, so this read does not.
    let _ = talk.read(svc, session, true);
    talk.late_answer = live.is_late(id);
    Ok(talk)
}

/// The title and the content of the main area.
pub(crate) fn content(page: &Page, live: &Live, id: i64) -> Result<(String, Html), Error> {
    let talk = read(page.svc, live, id)?;
    let s = &talk.session;
    let state = talk.state();
    let busy = matches!(state, TalkState::Working | TalkState::Asks);
    let queued = talk.requests.iter().filter(|r| r.kind == AcpRequestKind::Message).count();
    let values = json!({ "talk": id }).to_string();
    let address = |card: &str| page.card(card);
    let links = Links { card: &address, files: &[] };
    // The open plan that this conversation of a project started (P-105).
    let plan = page.plans.iter().find(|p| p.chat == Some(id));
    // Only a conversation of a project starts again with a message.
    let can_write = s.running || talk.is_chat();
    let html = html! {
        section.talk id={ "talk-" (id) } data-talk=(id) data-busy[busy] data-unread[s.unread] aria-label=(talk.title) {
            header.line {
                span title=(talk.state_text()) { (colored(state_mark(state))) }
                strong.name { (talk.title) }
                span.muted role="status" { (talk.state_text()) }
                span.space {}
                @if let Some(card) = &talk.reference { a.button.quiet href=(page.card(card)) { (icon("kanban")) (card) } }
                @if s.running {
                    button.button.quiet type="button" data-post="/do/talk-end" data-values=(values) { "End conversation" }
                } @else if talk.is_chat() {
                    button.button.quiet type="button" data-layer=(address::with("/layer/chat-delete", &[("id", &id.to_string())])) {
                        "Delete…"
                    }
                }
            }
            @if let Some(plan) = plan {
                @let (text, tone) = chat_line(plan);
                p.bar.line {
                    span class=(format!("tone {}", tone_class(tone))) { (icon("list-ordered")) } span.name { (text) }
                    a.button href=(plan_address(&plan.project, plan.id)) { "Open plan" }
                }
            }
            // The script puts the messages in it.
            div.messages data-own data-source=(format!("/talk/{id}")) tabindex="0" role="log" aria-label="Messages" {
                p.muted.empty { @if s.running { "The agent starts…" } @else { "The conversation has no messages." } }
            }
            div.requests {
                @for r in talk.requests.iter().filter(|r| r.waits()) {
                    @if let Some(ask) = r.question() {
                        form.answer.asked id={ "ask-talk-" (r.id) } data-post="/do/talk-answer" {
                            input type="hidden" name="talk" value=(id);
                            input type="hidden" name="request" value=(r.id);
                            @if !ask.message.is_empty() { (render(&ask.message, &links)) }
                            (question::fields(&ask.questions, &ask.other, &format!("talk:{}", r.id), &links))
                            p.line {
                                button.button.primary { (icon("check")) "Send answer" }
                                button.button.quiet type="button" data-post="/do/talk-skip"
                                    data-values=(json!({ "request": r.id }).to_string()) { "Skip" }
                            }
                        }
                    } @else { (permission_card(r, live)) }
                }
            }
            @if can_write {
                form.message-form id={ "message-" (id) } data-post="/do/talk-send" data-values=(values) data-clear {
                    textarea name="text" rows="2" placeholder="Message to the agent" aria-label="Message to the agent"
                        data-enter data-menu-of="#talk-menu" data-draft={ "talk:" (id) } {}
                    div #talk-menu.menu data-own popover="manual"
                        data-source=(address::with("/layer/talk-menu", &[("talk", &id.to_string())])) {}
                    p.line {
                        span.muted.small.space {
                            @if !s.running { "The conversation ended. A message starts the agent again." }
                            @if queued > 0 { (queued) " waiting for the end of the turn" }
                        }
                        @if busy {
                            button.button type="button" data-post="/do/talk-stop" data-values=(values) { "Stop turn" }
                        }
                        button.button.primary { "Send" }
                    }
                }
            }
            p.facts.muted data-own {}
        }
    };
    Ok((talk.title.clone(), html))
}

/// The request of a permission, with one button for each option of the agent.
fn permission_card(r: &AcpRequest, live: &Live) -> Html {
    let body: Value = serde_json::from_str(&r.body).unwrap_or_default();
    // The request can have only the ID of a tool call that the conversation shows already.
    let id = body["toolCall"]["toolCallId"].as_str().unwrap_or_default();
    let log = live.talk(r.session);
    let known = lock(&log).log.items.iter().rev().find_map(|item| match item {
        Item::Tool(tool) if tool.id == id => Some(tool.clone()),
        _ => None,
    });
    let mut tool = known.unwrap_or_default();
    tool.change(&body["toolCall"]);
    let title = if tool.title.is_empty() { "use a tool" } else { &tool.title };
    html! {
        section.asked id={ "ask-talk-" (r.id) } {
            p.line { (colored(("bell", Some(palette::ORANGE)))) strong { "The agent asks for permission: " (title) } }
            div.limited { (tool_body(&tool)) }
            p.line {
                @for option in body["options"].as_array().into_iter().flatten() {
                    @if let Some(value) = option["optionId"].as_str() {
                        button.button.primary[option["kind"] == "allow_once"] type="button" data-post="/do/talk-permission"
                            data-values=(json!({ "request": r.id, "option": value }).to_string()) {
                            (option["name"].as_str().unwrap_or(value))
                        }
                    }
                }
            }
        }
    }
}

// ---- The messages

/// What a page has already.
#[derive(Deserialize)]
struct Have {
    /// The last number of the page: `{key}.{number}`. Empty = nothing.
    #[serde(default)]
    after: String,
    /// Gives the messages before this item.
    before: Option<usize>,
}

/// The items that show together. The agent works in a run of tool calls and thoughts, and a change of one of them
/// can change the groups of the run. A run never gets another first item, so its number is its name.
fn units(log: &Log) -> Vec<Range<usize>> {
    let mut units = Vec::new();
    let mut at = 0;
    while at < log.items.len() {
        let unit = log.work(at).unwrap_or(at..at + 1);
        at = unit.end;
        units.push(unit);
    }
    units
}

async fn items(
    State(app): Shared,
    Extension(who): Who,
    UrlPath(id): UrlPath<i64>,
    Query(have): Query<Have>,
) -> Response {
    let live = app.live.clone();
    page(app, who, move |svc, config| {
        let session = svc.session(id)?;
        let members = svc.all_members()?;
        let name = Names { config, members: &members }.agent(&session.agent, session.member);
        let shared = live.talk(id);
        let talk = lock(&shared);
        let log = &talk.log;
        let known = have.after.split_once('.').filter(|(key, _)| *key == talk.key.to_string());
        let known: Option<u64> = known.and_then(|(_, number)| number.parse().ok());
        let mut units = units(log);
        // The first message that the page does not have.
        let mut more = 0;
        match (have.before, known) {
            (None, Some(number)) => {
                let mut changed = talk.changed_after(number).peekable();
                units.retain(|unit| {
                    while changed.next_if(|ix| *ix < unit.start).is_some() {}
                    changed.peek().is_some_and(|ix| unit.contains(ix))
                });
            }
            (before, _) => {
                units.retain(|unit| before.is_none_or(|ix| unit.end <= ix));
                units.drain(..units.len().saturating_sub(UNITS));
                more = units.first().map_or(0, |unit| unit.start);
            }
        }
        let view = if matches!(session.owner, SessionOwner::Chat(_)) { CHATS.to_string() } else { String::new() };
        let under = Params { view, talk: id, ..Params::default() };
        let address = |card: &str| card_address(card, &under);
        let links = Links { card: &address, files: &[] };
        let detail = config.gui.talk_detail;
        Ok(html! {
            div data-at=(format!("{}.{}", talk.key, talk.number)) data-more=(more)
                data-all[known.is_none() && have.before.is_none()] {
                @for unit in units { (render_unit(log, unit, detail, id, &talk.changed, &links)) }
                p.facts { (facts(log, &name)) }
            }
        })
    })
    .await
}

fn render_unit(log: &Log, unit: Range<usize>, detail: TalkDetail, talk: i64, changed: &[u64], links: &Links) -> Html {
    let item = |ix: usize| render_item(&log.items[ix], ix, talk, changed[ix], links);
    let start = unit.start;
    let mut parts = Vec::new();
    let mut at = start;
    while at < unit.end {
        let Some(group) = log.group(at, detail) else {
            parts.push(item(at));
            at += 1;
            continue;
        };
        at = group.end;
        let items = &log.items[group.clone()];
        let works = items.iter().any(|i| matches!(i, Item::Tool(tool) if tool.open()));
        parts.push(html! {
            details.group id={ "group-" (talk) "-" (group.start) } {
                // The style sheet shows the icon only in the last group of an agent that works.
                summary { (icon("wrench")) span.name { (summary(items)) } @if works { span.works { (status_mark("in_progress")) } } }
                div.inside { @for ix in group { (item(ix)) } }
            }
        });
    }
    html! { section.unit id={ "unit-" (talk) "-" (start) } data-unit=(start) { @for part in parts { (part) } } }
}

fn render_item(item: &Item, ix: usize, talk: i64, changed: u64, links: &Links) -> Html {
    let id = format!("item-{talk}-{ix}");
    let fold = |mark: &str, label: &str, text: &str| {
        html! { details.fold id=(id) { summary { (icon(mark)) span.name { (label) } } (render(text, links)) } }
    };
    match item {
        Item::User(text) => html! { div.said id=(id) { (render(text, links)) } },
        Item::Agent(text) => html! { div.agent-text id=(id) { (render(text, links)) } },
        Item::Thought(text) => fold("brain", "Thinking", text),
        Item::Context(text) => fold("book-open", "Instructions and memory of the project", text),
        Item::Tool(tool) => html! {
            // A change of a file is important, so the script opens its diff at once. It reads the body of an open one.
            details.tool id=(id) data-diff[tool.has_diff()] data-body=(format!("/talk/{talk}/item/{ix}")) data-at=(changed) {
                summary {
                    (icon("wrench"))
                    span.name { (if tool.title.is_empty() { "Tool" } else { &tool.title }) }
                    (status_mark(&tool.status))
                }
                div.tool-body data-own {}
            }
        },
        Item::Plan(steps) => html! {
            ul.steps-of-agent id=(id) {
                @for (text, status) in steps { li.line.muted[status == "completed"] { (status_mark(status)) span { (text) } } }
            }
        },
        Item::Note(text) => html! { p.line.muted.small id=(id) { (icon("info")) span { (text) } } },
        Item::Question { state, questions, answers } => html! {
            div.answered-questions id=(id) {
                (question::with_answers(questions, |i| answers.get(i), links))
                @match state.as_str() {
                    "declined" => { p.muted.small { "You did not answer." } }
                    "cancelled" => { p.muted.small { "The question was cancelled." } }
                    _ => {}
                }
            }
        },
    }
}

/// The state of a tool call or of a step of the agent.
fn status_mark(status: &str) -> Html {
    let (mark, color, label) = match status {
        "completed" => ("circle-check", Some(palette::GREEN), "Done"),
        "failed" => ("circle-x", Some(palette::RED), "Failed"),
        "in_progress" => ("loader-circle", Some(palette::GREEN), "Working"),
        _ => ("clock", None, "Waiting"),
    };
    html! { span title=(label) { (colored((mark, color))) } }
}

/// The arguments, the output and the changes of a tool call.
fn tool_body(tool: &Tool) -> Html {
    html! {
        @if !tool.input.is_empty() && !tool.has_diff() { pre { (tool.input) } }
        @for part in &tool.parts {
            @match part {
                Part::Text(text) => { pre.muted { (text) } }
                Part::Diff { path, lines } => {
                    p.muted.small.mono { (path) }
                    pre.changes {
                        @for (mark, line) in lines {
                            span.add[*mark == '+'].del[*mark == '-'] { (mark) " " (line) "\n" }
                        }
                    }
                }
            }
        }
    }
}

/// The body of one tool call. It can be large, so it comes when the human opens it.
async fn item_body(State(app): Shared, Extension(who): Who, UrlPath((id, ix)): UrlPath<(i64, usize)>) -> Response {
    let live = app.live.clone();
    page(app, who, move |svc, _| {
        svc.session(id)?;
        let talk = live.talk(id);
        let talk = lock(&talk);
        match talk.log.items.get(ix) {
            Some(Item::Tool(tool)) => Ok(tool_body(tool)),
            _ => Err(Error::NotFound(format!("the tool call {ix}"))),
        }
    })
    .await
}

/// The agent, the model, the effort, the context, the cost and the limit.
fn facts(log: &Log, name: &str) -> Html {
    let cost = "Total of this conversation, reported by the agent. With a subscription, it is not a charge.";
    html! {
        span { (name) }
        @for fact in log.facts() { span { " · " (fact) } }
        @if let Some(text) = log.cost_text() { span title=(cost) { " · " (text) } }
        @if let Some((text, times)) = log.limit_text(now(), &local_zone()) { span title=(times) { " · " (text) } }
    }
}

// ---- The menu of the field

#[derive(Deserialize)]
struct Line {
    talk: i64,
    /// The line of the cursor: the text before the cursor and after it.
    #[serde(default)]
    text: String,
    #[serde(default)]
    after: String,
    /// The line is the first one of the message. Only the first word of a message is a command.
    #[serde(default)]
    first: bool,
}

/// The commands of the agent for `/` (P-126), and the files of its folder for `@` (P-128).
async fn menu(State(app): Shared, Extension(who): Who, Query(q): Query<Line>) -> Response {
    let live = app.live.clone();
    page(app, who, move |svc, _| {
        let start = if q.first { "" } else { "\n" };
        let text = format!("{start}{}{}", q.text, q.after);
        let cursor = start.len() + q.text.len();
        let rows = if let Some(word) = completion::command_word(&text, cursor) {
            completion::commands(&lock(&live.talk(q.talk)).log.commands, word)
        } else if let Some(word) = completion::mention(&text, cursor) {
            completion::files(&files::list(&svc.session(q.talk)?.folder), &word.query)
        } else {
            Vec::new()
        };
        let split =
            |(text, cursor): (String, usize)| (text[start.len()..cursor].to_string(), text[cursor..].to_string());
        Ok(html! {
            @for row in rows.iter().take(ROWS) {
                @let (before, after) = split(completion::choose(&text, cursor, row));
                (menu_row(row, &before, &after))
            }
            // Escape goes out of the quotes of a path.
            @if let Some((before, after)) = completion::leave_quotes(&text, cursor).map(split) {
                i hidden data-leave data-before=(before) data-after=(after) {}
            }
        })
    })
    .await
}

fn menu_row(row: &Row, before: &str, after: &str) -> Html {
    let mark = match row.kind {
        Kind::Command => "terminal",
        Kind::Folder => "folder",
        Kind::File => "file",
    };
    html! {
        button.menu-item type="button" data-before=(before) data-after=(after) {
            (icon(mark)) span { (row.label) } span.muted.small.name { (row.detail) }
        }
    }
}

// ---- The writes

#[derive(Deserialize)]
struct One {
    talk: i64,
}

#[derive(Deserialize)]
struct Message {
    talk: i64,
    text: String,
}

async fn send(State(app): Shared, Extension(who): Who, Form(f): Form<Message>) -> Response {
    let exe = app.computer.exe.clone();
    write(app, who, move |h| {
        let session = h.svc.session(f.talk)?;
        if session.running || !matches!(session.owner, SessionOwner::Chat(_)) {
            h.svc.send_acp(f.talk, AcpRequestKind::Message, &f.text)?;
        } else {
            let config: Config = h.agents_config()?;
            Launcher { home: h.home.to_path_buf(), exe, config: &config }.continue_chat(h.svc, f.talk, &f.text)?;
        }
        Ok(Reply::default())
    })
    .await
}

async fn stop(State(app): Shared, Extension(who): Who, Form(f): Form<One>) -> Response {
    write(app, who, move |h| h.svc.send_acp(f.talk, AcpRequestKind::Cancel, "").map(|()| Reply::default())).await
}

async fn end(State(app): Shared, Extension(who): Who, Form(f): Form<One>) -> Response {
    write(app, who, move |h| h.svc.send_acp(f.talk, AcpRequestKind::Close, "").map(|()| Reply::default())).await
}

#[derive(Deserialize)]
struct Permission {
    request: i64,
    option: String,
}

async fn permission(State(app): Shared, Extension(who): Who, Form(f): Form<Permission>) -> Response {
    write(app, who, move |h| h.svc.answer_permission(f.request, &f.option).map(|()| Reply::default())).await
}

async fn answer(State(app): Shared, Extension(who): Who, Form(fields): Form<Vec<(String, String)>>) -> Response {
    write(app, who, move |h| {
        let request = fields.iter().find(|(name, _)| name == "request").and_then(|(_, id)| id.parse::<i64>().ok());
        let talk = fields.iter().find(|(name, _)| name == "talk").and_then(|(_, id)| id.parse::<i64>().ok());
        let old = || Error::Invalid("the question has an answer, or the turn ended".into());
        let (request, talk) = (request.ok_or_else(old)?, talk.ok_or_else(old)?);
        let open = h.svc.acp_requests(talk)?;
        let ask = open.iter().find(|r| r.id == request).and_then(AcpRequest::question).ok_or_else(old)?;
        h.svc.answer_question(request, &question::answers(&ask.questions, &fields)?)?;
        Ok(Reply::default())
    })
    .await
}

#[derive(Deserialize)]
struct Request {
    request: i64,
}

async fn skip(State(app): Shared, Extension(who): Who, Form(f): Form<Request>) -> Response {
    write(app, who, move |h| h.svc.decline_question(f.request).map(|()| Reply::default())).await
}

async fn seen(State(app): Shared, Extension(who): Who, Form(f): Form<One>) -> Response {
    write(app, who, move |h| h.svc.mark_chat_seen(f.talk).map(|()| Reply::default())).await
}

#[derive(Deserialize)]
struct Pin {
    talk: i64,
    on: bool,
}

async fn pin(State(app): Shared, Extension(who): Who, Form(f): Form<Pin>) -> Response {
    write(app, who, move |h| h.svc.pin_chat(&Actor::Human, f.talk, f.on).map(|()| Reply::default())).await
}

async fn ask_delete(State(app): Shared, Extension(who): Who, Query(q): Query<Id>) -> Response {
    page(app, who, move |svc, _| {
        let title = svc.session(q.id)?.title;
        let note = "Its messages go away. Its cost stays in the project. You cannot undo this.";
        let values = json!({ "talk": q.id });
        Ok(crate::layer::confirm(&format!("Delete “{title}”?"), note, "Delete", true, ("/do/chat-delete", &values)))
    })
    .await
}

#[derive(Deserialize)]
struct Id {
    id: i64,
}

async fn delete(State(app): Shared, Extension(who): Who, Form(f): Form<One>) -> Response {
    write(app, who, move |h| {
        let project = h.svc.session(f.talk)?.project;
        h.svc.delete_chat(&Actor::Human, f.talk)?;
        let open = Some(Params::view(CHATS).href(&address::project(&project)));
        Ok(Reply { open, ..Reply::toast("Deleted the conversation".into()) })
    })
    .await
}
