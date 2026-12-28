//! The writes of the human: one address `/do/…` for each action. The browser sends them one after the other
//! and reads the board again after each one.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Extension, Form, Router};
use kartaro_app::commands::theme_label;
use kartaro_app::edit::{ColumnAction, Edit, one_tag, still_in};
use kartaro_app::projects;
use kartaro_app::text::{one_line, split_list};
use kartaro_app::undo::UndoStack;
use kartaro_core::config::{self, Config, ThemeChoice};
use kartaro_core::journal;
use kartaro_core::{Actor, Error, NewTask, Service, Status, TaskUpdate, parse_priority, parse_reference};
use serde::{Deserialize, Serialize};

use crate::address::{self, Params};
use crate::agents::with_agents;
use crate::{App, Browser, Shared, THEME};

pub(crate) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/do/move", post(move_cards))
        .route("/do/priority", post(priority))
        .route("/do/tag", post(tag))
        .route("/do/human", post(human))
        .route("/do/delete", post(delete))
        .route("/do/column", post(column))
        .route("/do/undo", post(undo))
        .route("/do/new", post(new_card))
        .route("/do/pause", post(pause))
        .route("/do/finish", post(finish))
        .route("/do/order", post(order))
        .route("/do/view", post(save_view))
        .route("/do/view-delete", post(delete_view))
        .route("/do/view-order", post(move_view))
        .route("/do/theme", post(theme))
}

/// What the browser does after a write.
#[derive(Default, Serialize)]
pub(crate) struct Reply {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub toast: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The card that gets the cursor.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card: Option<String>,
    /// The address of the next page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open: Option<String>,
    /// The menu or the dialog that the human must use now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layer: Option<String>,
    /// The card whose dialog closes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub close: Option<String>,
    /// The text that goes in the field that sent a file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub insert: Option<String>,
    /// The long work that ended (`jobs`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub job: Option<String>,
    /// The long work has its result, so its dialog closes.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub done: bool,
    /// The check failed. The dialog of the work shows it. With no dialog, it is a message.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
    /// The dialog that sent the write stays open.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub stay: bool,
    /// An absence ended, so the page can have a new digest.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub away: bool,
    /// The human finished the last card in Review.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub celebrate: bool,
}

impl Reply {
    pub(crate) fn toast(text: String) -> Self {
        Self { toast: Some(text), ..Default::default() }
    }

    pub(crate) fn text(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    fn into_response(self, status: StatusCode) -> Response {
        (status, [(header::CONTENT_TYPE, "application/json")], self.text()).into_response()
    }
}

/// The human in a browser: what a write changes.
pub(crate) struct Human<'a> {
    pub svc: &'a mut Service,
    undo: &'a mut UndoStack,
    batch: u64,
    /// The data folder.
    pub home: &'a Path,
}

impl Human<'_> {
    /// One change that Undo reverts.
    pub(crate) fn edit(&mut self) -> Edit<'_> {
        Edit { svc: self.svc, undo: self.undo, batch: None }
    }

    /// The same change of many cards. Undo reverts them together. A card that cannot change does not stop the
    /// others: the reply has its error.
    fn each(
        &mut self,
        cards: &[String],
        change: impl Fn(&mut Edit, &str) -> Result<(), Error>,
    ) -> Result<Reply, Error> {
        let mut edit = Edit { svc: self.svc, undo: self.undo, batch: Some(self.batch) };
        let (mut done, mut error) = (cards.is_empty(), None);
        for card in cards {
            match change(&mut edit, card) {
                Ok(()) => done = true,
                Err(e) => error = Some(e),
            }
        }
        match error {
            Some(e) if !done => Err(e),
            e => Ok(Reply { error: e.map(|e| e.to_string()), ..Default::default() }),
        }
    }

    pub(crate) fn config(&self) -> Result<Config, Error> {
        config::read(self.home).map_err(Error::Invalid)
    }

    /// The config, with the agent CLIs that this computer has.
    pub(crate) fn agents_config(&self) -> Result<Config, Error> {
        self.config().map(|config| with_agents(&config))
    }

    /// Changes `config.toml`. The changes of the other processes stay.
    pub(crate) fn change_config(&self, change: impl FnOnce(&mut Config) -> Result<(), Error>) -> Result<(), Error> {
        let base = self.config()?;
        let mut mine = base.clone();
        change(&mut mine)?;
        config::save_changes(self.home, &base, &mine)
    }
}

/// Runs a write on a thread that can block.
pub(crate) async fn write(
    app: Arc<App>,
    browser: Browser,
    f: impl FnOnce(&mut Human) -> Result<Reply, Error> + Send + 'static,
) -> Response {
    answer(move || change(&app, &browser, f)).await
}

/// Runs a write on this thread.
pub(crate) fn change(
    app: &App,
    browser: &Browser,
    f: impl FnOnce(&mut Human) -> Result<Reply, Error>,
) -> Result<Reply, Error> {
    let mut undo = browser.session.undo();
    let batch = browser.session.batch();
    app.pool.write(|svc| f(&mut Human { svc, undo: &mut undo, batch, home: &app.home }))
}

/// Runs `work` on a thread that can block, and makes the reply from its result.
pub(crate) async fn answer(work: impl FnOnce() -> Result<Reply, Error> + Send + 'static) -> Response {
    let failed = |status, e: String| Reply { error: Some(e), ..Default::default() }.into_response(status);
    match tokio::task::spawn_blocking(work).await {
        Ok(Ok(reply)) => reply.into_response(StatusCode::OK),
        Ok(Err(e @ Error::NotFound(_))) => failed(StatusCode::NOT_FOUND, e.to_string()),
        Ok(Err(e @ Error::Db(_))) => {
            journal::error("web.write", "", &e);
            failed(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
        }
        Ok(Err(e)) => failed(StatusCode::UNPROCESSABLE_ENTITY, e.to_string()),
        Err(e) => {
            journal::error("web.write", "", &e);
            let text = "The change has an error. The service log has more data.";
            failed(StatusCode::INTERNAL_SERVER_ERROR, text.into())
        }
    }
}

type Who = Extension<Browser>;

/// The references `api#1,api#2`.
#[derive(Deserialize)]
struct Cards {
    cards: String,
}

#[derive(Deserialize)]
struct Move {
    cards: String,
    status: String,
    /// The place in the column: for each project, the card that comes after. Empty = the end. Absent = the
    /// human gave no place.
    before: Option<String>,
}

async fn move_cards(State(app): Shared, Extension(who): Who, Form(form): Form<Move>) -> Response {
    write(app, who, move |h| {
        let status = Status::parse(&form.status)?;
        let cards = split_list(&form.cards);
        let next = split_list(form.before.as_deref().unwrap_or_default());
        let anchors: HashMap<&str, &str> =
            next.iter().filter_map(|r| r.split_once('#').map(|(project, _)| (project, r.as_str()))).collect();
        let reviewed = reviewed(h.svc, &cards, status);
        let mut reply = match (cards.as_slice(), &form.before) {
            ([card], None) => {
                let up = TaskUpdate { status: Some(status), ..Default::default() };
                h.edit().change_status(card, up)?;
                Reply::default()
            }
            _ => h.each(&cards, |e, card| {
                let project = card.split('#').next().unwrap_or_default();
                e.place(card, status, anchors.get(project).copied()).map(|_| ())
            })?,
        };
        reply.celebrate = celebrates(h.svc, h.home, reviewed)?;
        reply.card = cards.into_iter().next();
        Ok(reply)
    })
    .await
}

/// The project of a card that leaves Review with the move to `status`.
pub(crate) fn reviewed(svc: &Service, cards: &[String], status: Status) -> Option<i64> {
    let mut tasks = cards.iter().filter_map(|card| svc.task(card).ok());
    tasks.find(|t| t.status == Status::Review && status != Status::Review).map(|t| t.project_id)
}

/// `true` when no card of the project stays in Review after the move of the card of `reviewed`.
pub(crate) fn celebrates(svc: &Service, home: &Path, reviewed: Option<i64>) -> Result<bool, Error> {
    match reviewed {
        Some(project) if svc.count_tasks(Some(project), "status:review")? == 0 => {
            Ok(config::read(home).map_err(Error::Invalid)?.gui.celebrations)
        }
        _ => Ok(false),
    }
}

#[derive(Deserialize)]
struct Priority {
    cards: String,
    /// `0` to `3`. Empty = none.
    priority: String,
}

async fn priority(State(app): Shared, Extension(who): Who, Form(form): Form<Priority>) -> Response {
    write(app, who, move |h| {
        let priority = optional_priority(&form.priority)?;
        h.each(&split_list(&form.cards), |e, card| {
            e.update(card, TaskUpdate { priority: Some(priority), ..Default::default() }).map(|_| ())
        })
    })
    .await
}

fn optional_priority(text: &str) -> Result<Option<u8>, Error> {
    (!text.is_empty()).then(|| parse_priority(text)).transpose()
}

#[derive(Deserialize)]
struct Tag {
    cards: String,
    tag: String,
    /// `false` removes the tag.
    on: bool,
}

async fn tag(State(app): Shared, Extension(who): Who, Form(form): Form<Tag>) -> Response {
    write(app, who, move |h| {
        let tag = one_tag(&form.tag)?;
        h.each(&split_list(&form.cards), |e, card| e.toggle_tag(card, &tag, form.on).map(|_| ()))
    })
    .await
}

#[derive(Deserialize)]
struct HumanOnly {
    card: String,
    on: bool,
}

async fn human(State(app): Shared, Extension(who): Who, Form(form): Form<HumanOnly>) -> Response {
    write(app, who, move |h| {
        h.edit().update(&form.card, TaskUpdate { human: Some(form.on), ..Default::default() })?;
        Ok(Reply::default())
    })
    .await
}

async fn delete(State(app): Shared, Extension(who): Who, Form(form): Form<Cards>) -> Response {
    write(app, who, move |h| {
        let cards = split_list(&form.cards);
        let mut reply = h.each(&cards, |e, card| e.svc.delete_task(&Actor::Human, card).map(|_| ()))?;
        reply.close = cards.into_iter().next();
        Ok(reply)
    })
    .await
}

#[derive(Deserialize)]
struct Column {
    action: String,
    /// The cards that the human confirmed.
    #[serde(default)]
    cards: String,
    #[serde(default)]
    project: String,
}

async fn column(State(app): Shared, Extension(who): Who, Form(form): Form<Column>) -> Response {
    write(app, who, move |h| {
        let cards = split_list(&form.cards);
        match column_action(&form.action)? {
            ColumnAction::Archive => {
                let cards = still_in(h.svc, cards, Status::Done);
                h.each(&cards, |e, card| e.place(card, Status::Archived, None).map(|_| ()))
            }
            ColumnAction::Delete => {
                let cards = still_in(h.svc, cards, Status::Archived);
                h.each(&cards, |e, card| e.svc.delete_task(&Actor::Human, card).map(|_| ()))
            }
            ColumnAction::DeleteAll => {
                let project = h.svc.project(&form.project)?.id;
                h.svc.delete_archived(&Actor::Human, project)?;
                Ok(Reply::default())
            }
        }
    })
    .await
}

/// The names of the actions of a column in an address.
const COLUMN_ACTIONS: [(&str, ColumnAction); 3] =
    [("archive", ColumnAction::Archive), ("delete", ColumnAction::Delete), ("delete-all", ColumnAction::DeleteAll)];

pub(crate) fn column_action(name: &str) -> Result<ColumnAction, Error> {
    let action = COLUMN_ACTIONS.into_iter().find(|(own, _)| *own == name).map(|(_, action)| action);
    action.ok_or_else(|| Error::Invalid(format!("unknown action '{name}'")))
}

pub(crate) fn column_action_name(action: ColumnAction) -> &'static str {
    COLUMN_ACTIONS.into_iter().find(|(_, own)| *own == action).map_or("", |(name, _)| name)
}

async fn undo(State(app): Shared, Extension(who): Who) -> Response {
    write(app, who, |h| {
        let done = h.undo.undo(h.svc).map_err(Error::Invalid)?;
        Ok(Reply { toast: Some(done.text), card: Some(done.reference), ..Default::default() })
    })
    .await
}

#[derive(Deserialize)]
struct New {
    project: String,
    title: String,
    #[serde(default)]
    description: String,
    status: String,
    #[serde(default)]
    priority: String,
    #[serde(default)]
    human: bool,
    #[serde(default)]
    tags: String,
    #[serde(default)]
    waits_on: String,
    /// The reference of the parent of a subtask.
    #[serde(default)]
    parent: String,
}

async fn new_card(State(app): Shared, Extension(who): Who, Form(form): Form<New>) -> Response {
    write(app, who, move |h| {
        let new = NewTask {
            title: one_line(&form.title),
            description: form.description,
            tags: split_list(&form.tags),
            priority: optional_priority(&form.priority)?,
            status: Some(Status::parse(&form.status)?),
            waits_on: split_list(&form.waits_on),
            human: form.human,
            parent: Some(form.parent).filter(|parent| !parent.is_empty()),
            ..Default::default()
        };
        if new.title.is_empty() {
            return Err(Error::Invalid("Enter a title.".into()));
        }
        let card = h.svc.create_task(&Actor::Human, &form.project, new)?;
        Ok(Reply { card: Some(card.reference), ..Default::default() })
    })
    .await
}

/// A switch of a project.
#[derive(Deserialize)]
struct Switch {
    project: String,
    on: bool,
}

async fn pause(State(app): Shared, Extension(who): Who, Form(form): Form<Switch>) -> Response {
    write(app, who, move |h| {
        h.svc.set_paused(&Actor::Human, &form.project, form.on)?;
        Ok(Reply::default())
    })
    .await
}

/// The agents can move a card to Done.
async fn finish(State(app): Shared, Extension(who): Who, Form(form): Form<Switch>) -> Response {
    write(app, who, move |h| {
        h.svc.set_agents_can_finish(&form.project, form.on)?;
        Ok(Reply::default())
    })
    .await
}

#[derive(Deserialize)]
struct Order {
    /// The key of a project, or the name of a saved filter.
    name: String,
    /// One place up (-1) or down (1).
    delta: i32,
}

async fn order(State(app): Shared, Extension(who): Who, Form(form): Form<Order>) -> Response {
    write(app, who, move |h| {
        let (id, list) = (h.svc.project(&form.name)?.id, h.svc.list_projects()?);
        if let Some(before) = projects::before(&list, &h.config()?.gui, id, form.delta) {
            h.svc.reorder_project(&form.name, before.as_deref())?;
        }
        Ok(Reply::default())
    })
    .await
}

#[derive(Deserialize)]
struct SavedFilter {
    /// The name before the change. Empty = a new filter.
    #[serde(default)]
    old: String,
    name: String,
    query: String,
}

async fn save_view(State(app): Shared, Extension(who): Who, Form(form): Form<SavedFilter>) -> Response {
    write(app, who, move |h| {
        let old = (!form.old.is_empty()).then_some(form.old.as_str());
        h.change_config(|config| config.gui.save_view(old, &form.name, &form.query))?;
        Ok(Reply::default())
    })
    .await
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

async fn delete_view(State(app): Shared, Extension(who): Who, Form(form): Form<Named>) -> Response {
    write(app, who, move |h| {
        h.change_config(|config| {
            config.gui.views.retain(|v| v.name != form.name);
            Ok(())
        })?;
        Ok(Reply::default())
    })
    .await
}

async fn move_view(State(app): Shared, Extension(who): Who, Form(form): Form<Order>) -> Response {
    write(app, who, move |h| {
        h.change_config(|config| {
            let views = &mut config.gui.views;
            let from = views.iter().position(|v| v.name == form.name);
            let to = from.and_then(|from| from.checked_add_signed(form.delta.signum() as isize));
            if let (Some(from), Some(to)) = (from, to.filter(|to| *to < views.len())) {
                views.swap(from, to);
            }
            Ok(())
        })?;
        Ok(Reply::default())
    })
    .await
}

#[derive(Deserialize)]
struct Theme {
    theme: String,
}

/// The theme of a name of the palette. It is a choice of one browser, so it is in a cookie.
pub(crate) fn theme_of(name: &str) -> Option<ThemeChoice> {
    ThemeChoice::ALL.into_iter().find(|theme| theme_label(*theme).eq_ignore_ascii_case(name))
}

async fn theme(Form(form): Form<Theme>) -> Response {
    let Some(theme) = theme_of(&form.theme) else {
        let error = Some(format!("unknown theme '{}'", form.theme));
        return Reply { error, ..Default::default() }.into_response(StatusCode::UNPROCESSABLE_ENTITY);
    };
    let name = theme_label(theme).to_lowercase();
    let cookie = format!("{THEME}={name}; Path=/; HttpOnly; SameSite=Strict; Max-Age=31536000");
    ([(header::SET_COOKIE, cookie)], Reply::default().into_response(StatusCode::OK)).into_response()
}

/// The address of a card, over its board.
pub(crate) fn card_address(reference: &str, params: &Params) -> String {
    let path = parse_reference(reference).map(|(key, number)| format!("{}/{number}", address::project(key)));
    params.href(&path.unwrap_or_else(|_| "/".into()))
}
