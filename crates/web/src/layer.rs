//! The parts over the page that are not in its address: the menus, the palette, the help, the suggestions of the
//! filter and the short dialogs. The browser puts them in `#layer`, so a change of the board does not touch them.

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::response::Response;
use axum::routing::get;
use axum::{Extension, Router};
use kartaro_app::board::Board;
use kartaro_app::commands::{self, Cmd, Context};
use kartaro_app::copy::task_markdown;
use kartaro_app::edit::ColumnAction;
use kartaro_app::filter::Source;
use kartaro_app::shortcuts::{self, Web};
use kartaro_app::text::{count, split_list};
use kartaro_core::config::Config;
use kartaro_core::{Error, Project, Service, Status};
use maud::{Html, html};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::actions::{card_address, column_action, column_action_name};
use crate::address::{self, Params};
use crate::command::{self, Run};
use crate::shell::Page;
use crate::ui::{icon, key, menu_row};
use crate::{App, Browser, Shared, page};

pub(crate) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/layer/new", get(new_card))
        .route("/layer/card", get(card_menu))
        .route("/layer/markdown", get(markdown))
        .route("/layer/column", get(column_menu))
        .route("/layer/column-confirm", get(column_confirm))
        .route("/layer/delete", get(delete))
        .route("/layer/tag", get(tag))
        .route("/layer/view", get(view))
        .route("/layer/view-menu", get(view_menu))
        .route("/layer/view-delete", get(view_delete))
        .route("/layer/palette", get(palette))
        .route("/layer/palette-list", get(palette_list))
        .route("/layer/suggestions", get(suggestions))
        .route("/layer/help", get(help))
}

type Who = Extension<Browser>;

/// The values of the address of a layer. Each layer uses some of them.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Values {
    project: String,
    status: String,
    parent: String,
    card: String,
    /// The references `api#1,api#2`.
    cards: String,
    action: String,
    name: String,
    query: String,
    text: String,
    /// The text of the filter after the caret. `text` has the part before it.
    after: String,
}

impl Values {
    /// The key of the project. `None` = all the projects.
    fn key(&self) -> Option<&str> {
        (!self.project.is_empty()).then_some(self.project.as_str())
    }
}

/// The project `key`. `None`: the text is empty.
fn project(svc: &Service, key: &str) -> Result<Option<Project>, Error> {
    (!key.is_empty()).then(|| svc.project(key)).transpose()
}

/// A dialog with a title, a form and its buttons. The browser sends the form to `path`.
fn form_dialog(title: &str, path: &str, body: &Html, buttons: &Html) -> Html {
    html! {
        dialog.dialog.small data-modal aria-label=(title) {
            form data-post=(path) {
                header { h2.name { (title) } (close_button()) }
                div.scroll.fields { (body) }
                footer { button.button type="button" data-close { "Cancel" } (buttons) }
            }
        }
    }
}

fn close_button() -> Html {
    html! { button.icon-button type="button" data-close title="Close" { (icon("x")) } }
}

/// The question before a change that Undo does not revert.
fn confirm(heading: &str, note: &str, button: &str, danger: bool, run: (&str, &Value)) -> Html {
    let (path, values) = run;
    html! {
        dialog.dialog.confirm data-modal role="alertdialog" aria-label=(heading) {
            div.scroll { h2 { (heading) } p.muted { (note) } }
            footer {
                button.button type="button" data-close { "Cancel" }
                button.button.primary[!danger].danger[danger] type="button" autofocus data-post=(path)
                    data-values=(values.to_string()) { (button) }
            }
        }
    }
}

async fn new_card(State(app): Shared, Extension(who): Who, Query(q): Query<Values>) -> Response {
    page(app, who, move |svc, _| {
        let project = svc.project(&q.project)?;
        let status = Status::parse(&q.status)?;
        let body = html! {
            input type="hidden" name="project" value=(project.key);
            @if !q.parent.is_empty() { input type="hidden" name="parent" value=(q.parent); }
            input.title-field name="title" placeholder="Title" aria-label="Title" required autofocus autocomplete="off"
                data-draft={ "new-title:" (project.key) };
            textarea name="description" rows="6" placeholder="Description (Markdown)" aria-label="Description"
                data-draft={ "new-description:" (project.key) } {}
            div.properties {
                label for="new-status" { (icon("circle-dashed")) "Status" }
                select #new-status name="status" {
                    @for s in Status::ALL { option value=(s.as_str()) selected[s == status] { (s.label()) } }
                }
                label for="new-priority" { (icon("flag")) "Priority" }
                select #new-priority name="priority" {
                    option value="" { "None" }
                    @for p in 0..4 { option value=(p) { "P" (p) } }
                }
                label for="new-human" { (icon("user")) "Human only" }
                input #new-human.switch type="checkbox" role="switch" name="human" value="true";
                label for="new-tags" { (icon("tag")) "Tags" }
                input #new-tags name="tags" placeholder="bug, ux" autocomplete="off";
                label for="new-waits" { (icon("link")) "Waits on" }
                input #new-waits name="waits_on" placeholder=(format!("{0}#3, {0}#7", project.key)) autocomplete="off";
            }
        };
        let title = if q.parent.is_empty() {
            format!("New card in {}", project.name)
        } else {
            format!("New subtask of {}", q.parent)
        };
        Ok(form_dialog(&title, "/do/new", &body, &html! { button.button.primary { "Create card" } }))
    })
    .await
}

/// The menu of a card. On a phone, it is also the way to move a card.
async fn card_menu(State(app): Shared, Extension(who): Who, Query(q): Query<Values>) -> Response {
    page(app, who, move |svc, _| {
        let t = svc.task(&q.card)?;
        let card = t.reference.as_str();
        let script = |name| Run::Script(name, card.to_string());
        let markdown = Run::Script("copy-page", address::with("/layer/markdown", &[("card", card)]));
        Ok(html! {
            div.menu.pointer popover {
                a.menu-item href=(card_address(card, &Params::default())) target="_blank" {
                    (icon("external-link")) span.name { "Open in new tab" }
                }
                (menu_row("copy", "Copy reference", &script("copy")))
                (menu_row("file-text", "Copy as Markdown", &markdown))
                (menu_row("check", "Select", &script("select")))
                details {
                    summary.menu-item { (icon("circle-dot")) span.name { "Move to" } (icon("chevron-down")) }
                    @for s in Status::ALL.into_iter().filter(|s| *s != t.status) {
                        (menu_row(kartaro_app::marks::status_icon(s), s.label(),
                            &Run::Post("/do/move", json!({ "cards": card, "status": s.as_str() }))))
                    }
                }
                details {
                    summary.menu-item { (icon("flag")) span.name { "Priority" } (icon("chevron-down")) }
                    @for p in [None, Some(0), Some(1), Some(2), Some(3)] {
                        @let label = p.map_or("None".to_string(), |p: u8| format!("P{p}"));
                        (menu_row(if p == t.priority { "check" } else { "arrow-up" }, &label,
                            &Run::Post("/do/priority", json!({ "cards": card, "priority": p }))))
                    }
                }
                (menu_row("trash", "Delete…", &Run::Layer(address::with("/layer/delete", &[("cards", card)]))))
            }
        })
    })
    .await
}

async fn markdown(State(app): Shared, Extension(who): Who, Query(q): Query<Values>) -> Response {
    page(app, who, move |svc, _| Ok(html! { pre { (task_markdown(&svc.task_detail(&q.card)?)) } })).await
}

/// The actions of a column with the cards that each one changes.
fn column_cards(page: &Page, status: Status) -> Result<Vec<(ColumnAction, usize, Vec<String>)>, Error> {
    let mut board = Board::default();
    board.read(page.svc, &page.view())?;
    let project = page.board_project().map(|p| p.id);
    let actions = ColumnAction::of(status, project.is_some()).iter().map(|action| {
        let cards = action.references(page.svc, &board, project);
        let count = match action {
            // The action ignores the search box, so the count ignores it too.
            ColumnAction::DeleteAll => page.svc.count_tasks(project, "status:archived")?,
            _ => cards.len(),
        };
        Ok((*action, count, cards))
    });
    actions.collect()
}

async fn column_menu(
    State(app): Shared,
    Extension(who): Who,
    Query(params): Query<Params>,
    Query(q): Query<Values>,
) -> Response {
    page(app, who, move |svc, config| {
        let page = Page::new(svc, config, params, q.key())?;
        let actions = column_cards(&page, Status::parse(&q.status)?)?;
        Ok(html! {
            div.menu.pointer popover {
                @for (action, count, _) in actions {
                    @let query = [("action", column_action_name(action)), ("status", q.status.as_str())];
                    button.menu-item type="button" disabled[count == 0]
                        data-layer=(page.layer("/layer/column-confirm", &query)) {
                        (icon(if action == ColumnAction::Archive { "archive" } else { "trash" }))
                        span.name { (action.label(count)) }
                    }
                }
            }
        })
    })
    .await
}

async fn column_confirm(
    State(app): Shared,
    Extension(who): Who,
    Query(params): Query<Params>,
    Query(q): Query<Values>,
) -> Response {
    page(app, who, move |svc, config| {
        let page = Page::new(svc, config, params, q.key())?;
        let action = column_action(&q.action)?;
        let found = column_cards(&page, Status::parse(&q.status)?)?.into_iter().find(|(own, ..)| *own == action);
        let Some((_, count, cards)) = found else {
            return Err(Error::Invalid("This column does not have the action.".into()));
        };
        let c = action.confirm(count);
        let values = json!({ "action": q.action, "cards": cards.join(","), "project": q.project });
        Ok(confirm(c.heading, &c.note, c.button, c.danger, ("/do/column", &values)))
    })
    .await
}

async fn delete(State(app): Shared, Extension(who): Who, Query(q): Query<Values>) -> Response {
    page(app, who, move |svc, _| {
        let cards = split_list(&q.cards);
        let values = json!({ "cards": q.cards });
        let (heading, note) = match cards.as_slice() {
            [card] => {
                let heading = match svc.task(card)?.children.1 {
                    0 => format!("Delete {card}?"),
                    1 => format!("Delete {card} and its subtask?"),
                    n => format!("Delete {card} and its {n} subtasks?"),
                };
                (heading, "The comments and the files go away too. You cannot undo this.")
            }
            _ => (
                format!("Delete {}?", count(cards.len(), "card")),
                "Their subtasks, comments and files go away too. You cannot undo this.",
            ),
        };
        Ok(confirm(&heading, note, "Delete", true, ("/do/delete", &values)))
    })
    .await
}

async fn tag(State(app): Shared, Extension(who): Who, Query(q): Query<Values>) -> Response {
    page(app, who, move |_, _| {
        let body = html! {
            input type="hidden" name="cards" value=(q.cards);
            label for="tag" { "Tag" }
            input #tag name="tag" required autofocus autocomplete="off";
            p.muted { "Add the tag to or remove the tag from all selected cards." }
        };
        let buttons = html! {
            // `Enter` uses the first button of a form.
            button.button.primary.last name="on" value="true" { "Add tag" }
            button.button name="on" value="false" { "Remove tag" }
        };
        Ok(form_dialog(&format!("Tag {} selected", split_list(&q.cards).len()), "/do/tag", &body, &buttons))
    })
    .await
}

/// The dialog of a saved filter. With no name, it saves a new one.
async fn view(State(app): Shared, Extension(who): Who, Query(q): Query<Values>) -> Response {
    page(app, who, move |_, config| {
        let saved = config.gui.views.iter().find(|v| v.name == q.name);
        let body = html! {
            input type="hidden" name="old" value=(q.name);
            label for="view-name" { "Name" }
            input #view-name name="name" value=(q.name) required autofocus autocomplete="off";
            label for="view-query" { "Query" }
            input #view-query name="query" value=(saved.map_or(&q.query, |v| &v.query)) autocomplete="off";
        };
        let title = if q.name.is_empty() { "Save filter" } else { "Change filter" };
        Ok(form_dialog(title, "/do/view", &body, &html! { button.button.primary { "Save" } }))
    })
    .await
}

async fn view_menu(State(app): Shared, Extension(who): Who, Query(q): Query<Values>) -> Response {
    page(app, who, move |_, _| {
        let name = [("name", q.name.as_str())];
        let order = |delta: i32| Run::Post("/do/view-order", json!({ "name": q.name, "delta": delta }));
        Ok(html! {
            div.menu.pointer popover {
                (menu_row("pencil", "Edit…", &Run::Layer(address::with("/layer/view", &name))))
                (menu_row("arrow-up", "Move up", &order(-1)))
                (menu_row("arrow-down", "Move down", &order(1)))
                (menu_row("trash", "Delete…", &Run::Layer(address::with("/layer/view-delete", &name))))
            }
        })
    })
    .await
}

async fn view_delete(State(app): Shared, Extension(who): Who, Query(q): Query<Values>) -> Response {
    page(app, who, move |_, _| {
        let heading = format!("Delete the filter “{}”?", q.name);
        let values = json!({ "name": q.name });
        Ok(confirm(&heading, "The cards stay. You cannot undo this.", "Delete", true, ("/do/view-delete", &values)))
    })
    .await
}

async fn palette(State(app): Shared, Extension(who): Who, Query(q): Query<Values>) -> Response {
    page(app, who, move |svc, config| {
        let list = address::with("/layer/palette-list", &[("project", &q.project), ("card", &q.card)]);
        Ok(html! {
            dialog.palette data-modal aria-label="Command palette" {
                label.search {
                    (icon("search"))
                    input type="text" value=(q.text) placeholder="Type a command or find a card" autofocus
                        aria-label="Command or card" autocomplete="off" data-list=(list);
                }
                div #palette-list.scroll { (palette_rows(svc, config, &q)?) }
            }
        })
    })
    .await
}

async fn palette_list(State(app): Shared, Extension(who): Who, Query(q): Query<Values>) -> Response {
    page(app, who, move |svc, config| palette_rows(svc, config, &q)).await
}

/// The commands and the cards that match the text (G-132).
fn palette_rows(svc: &Service, config: &Config, q: &Values) -> Result<Html, Error> {
    let projects = svc.list_projects()?;
    let project = project(svc, &q.project)?;
    // The card can be deleted since the page showed it.
    let card = if q.card.is_empty() { None } else { svc.task(&q.card).ok() };
    let context = Context {
        config,
        projects: &projects,
        project: project.as_ref(),
        card: card.as_ref(),
        issues: false,
        native: false,
        terminals: Vec::new(),
        talks: Vec::new(),
    };
    let mut items = context.items(&q.text);
    items.extend(commands::cards(svc, &q.text));
    let rows: Vec<_> = items.into_iter().filter_map(|i| Some((command::of(&i.cmd, &context)?, i))).collect();
    let items: Vec<_> = rows.iter().map(|(_, item)| item.clone()).collect();
    Ok(html! {
        @if rows.is_empty() { p.empty { "No command or card" } }
        @for (ix, (run, item)) in rows.iter().enumerate() {
            @if commands::starts_group(&items, ix) { h2.group { (item.group) } }
            (run.row("menu-item", html! {
                (icon(item.cmd.icon()))
                span.name { (item.label) }
                @if item.cmd == Cmd::Undo { (key("secondary-z")) } @else if let Some(k) = item.cmd.key() { (key(k)) }
            }))
        }
    })
}

/// The values for the term at the caret of the filter (G-35).
async fn suggestions(
    State(app): Shared,
    Extension(who): Who,
    Query(params): Query<Params>,
    Query(q): Query<Values>,
) -> Response {
    page(app, who, move |svc, _| {
        let (projects, members, project) = (svc.list_projects()?, svc.all_members()?, project(svc, &q.project)?);
        let source = Source {
            svc,
            projects: &projects,
            members: &members,
            project: project.as_ref(),
            board: project.is_some() && params.view.is_empty(),
        };
        let (text, caret) = (format!("{}{}", q.text, q.after), q.text.len());
        let Some(list) = source.suggestions(&text, caret) else { return Ok(Html::default()) };
        let Some(range) = list.range(&text, caret) else { return Ok(Html::default()) };
        Ok(html! {
            @for value in &list.values {
                @let term = list.replacement(value);
                // The script puts `data-before` before the caret and `data-after` after it.
                button.menu-item type="button" tabindex="-1" data-before={ (text[..range.start]) (term) }
                    data-after=(text[range.end..]) { span.name { (list.prefix) ":" (term.trim_end()) } }
            }
        })
    })
    .await
}

/// The keys of the views that the web interface does not have yet.
const LATER: [&str; 5] = ["i", "r", "a", "shift-a", "shift-r"];

async fn help(State(app): Shared, Extension(who): Who) -> Response {
    page(app, who, |_, _| {
        let keys = |row: &shortcuts::Row| match row.web {
            Web::Same => row.keys,
            Web::Keys(keys) => keys,
            Web::No => &[],
        };
        let shown = |row: &&shortcuts::Row| !keys(row).is_empty() && !LATER.contains(&row.keys[0]);
        Ok(html! {
            dialog.dialog.small data-modal aria-label="Keyboard shortcuts" {
                header { h2.name { "Keyboard shortcuts" } (close_button()) }
                div.scroll {
                    @for section in shortcuts::SECTIONS.iter().filter(|s| s.title != "Plan") {
                        h2.section { (section.title) }
                        dl.keys {
                            @for row in section.rows.iter().filter(shown) {
                                dt { @for k in keys(row) { (key(k)) } }
                                dd.muted { (row.text) }
                            }
                        }
                    }
                }
            }
        })
    })
    .await
}
