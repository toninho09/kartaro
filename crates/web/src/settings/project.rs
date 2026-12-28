//! The pages of a project in the settings (G-94, P-43, P-55, P-57, G-30). `workflow.rs` and `team.rs` have the
//! two large ones. The check command, the setup command and the sandbox only show, because they decide which
//! commands run on the computer.

use axum::Extension;
use axum::extract::{Form, State};
use axum::response::Response;
use kartaro_app::budget::{self, Limit};
use kartaro_app::palette::COLOR_NAMES;
use kartaro_app::settings::{add_column, delete_text};
use kartaro_core::forge::{Delivery, ForgeKind, ForgeSettings, OnOpen, OnProblem};
use kartaro_core::sandbox::SECRETS;
use kartaro_core::{
    Actor, Error, MAX_MEMORY_BYTES, Note, PROJECT_COLORS, PROJECT_ICONS, Project, Service, Status, age,
};
use maud::{Html, html};
use serde::Deserialize;
use serde_json::json;

use super::agents::ONLY_APP_NOTE;
use super::{Setting, To, Who, block, group, is_on, pick, row, team, toggle, word, workflow};
use crate::actions::{Human, Reply, answer, change};
use crate::address;
use crate::layer::{confirm, form_dialog};
use crate::shell::Page;
use crate::ui::{avatar, icon};
use crate::{Shared, theme};

/// The place of a project that is in no group of the switcher, and of a pinned one. A group is `group:<name>`.
const NO_GROUP: &str = "none";
const PINNED: &str = "pinned";

/// The page `open` of the project. `None`: there is no such page.
pub(super) fn content(page: &Page, p: &Project, open: &str) -> Result<Option<Html>, Error> {
    Ok(Some(match open {
        "project" => general(page, p),
        "workflow" => workflow::content(page, p)?,
        "team" => team::content(page, p)?,
        "budget" => limits(page, p)?,
        "server" => server(page, p)?,
        "sandbox" => sandbox(page, p)?,
        "memory" => memory(page, p)?,
        "columns" => columns(page, p),
        _ => return Ok(None),
    }))
}

fn general(page: &Page, p: &Project) -> Html {
    let to = To(&p.key);
    let gui = &page.config.gui;
    let draft = |field: &str| format!("setting-{}-{field}", p.key);
    let place = match (gui.is_pinned(&p.key), gui.group_of(&p.key)) {
        (true, _) => PINNED.to_string(),
        (_, Some(name)) => format!("group:{name}"),
        _ => NO_GROUP.to_string(),
    };
    let places = [(PINNED.to_string(), "Pinned".to_string()), (NO_GROUP.to_string(), "No group".to_string())];
    let groups = gui.groups.iter().map(|g| (format!("group:{}", g.name), g.name.clone()));
    let places = places.into_iter().chain(groups).map(|(value, name)| {
        let picked = value == place;
        (value, name, picked)
    });
    let colors = std::iter::once(("", "From key")).chain(PROJECT_COLORS.into_iter().zip(COLOR_NAMES));
    let command = |text: &str, secs: i64| {
        html! {
            @if text.is_empty() { p.muted { "None" } }
            @else { code.path { (text) } p.muted.small { "Time limit: " (secs) " s" } }
        }
    };
    html! {
        (group("folder", "Project", &html! {
            (row("Name", &format!("Task IDs keep the key {}.", p.key), &to.form("name", "", &html! {
                input type="text" name="text" value=(p.name) data-draft=(draft("name")) aria-label="Name of the project" autocomplete="off" required;
            })))
            (block("Icon", "The icon shows in the sidebar and in the project switcher. \"Letter\" shows the first letter of the key.", &html! {
                div.segments role="group" aria-label="Icon" {
                    button.segment type="button" aria-current=[p.icon.is_empty().then_some("true")] data-post="/do/setting"
                        data-values=(to.values("icon", "", "")) { "Letter" }
                    @for name in PROJECT_ICONS {
                        button.segment type="button" title=(name) aria-label=(name) aria-current=[(p.icon == name).then_some("true")]
                            data-post="/do/setting" data-values=(to.values("icon", "", name)) { (icon(name)) }
                    }
                }
            }))
            (block("Color", "", &html! {
                div.segments role="group" aria-label="Color" {
                    @for (value, name) in colors {
                        @let color = u32::from_str_radix(value.trim_start_matches('#'), 16).ok();
                        button.segment type="button" aria-current=[(p.color == value).then_some("true")] data-post="/do/setting"
                            data-values=(to.values("color", "", value)) {
                            @if let Some(color) = color { span class=(format!("swatch {}", theme::class(Some(color)))) {} }
                            (name)
                        }
                    }
                }
            }))
            (block("Place in the project switcher", "Pinned projects show at the top. Manage the groups on the Sidebar page.",
                &to.choices("Place in the project switcher", "place", places)))
        }))
        (group("bot", "Agents", &html! {
            (row("Pause agents", "next_task gives no task of this project to an agent.", &to.switch("Pause agents", "pause", "", p.paused)))
            (row("Agents can finish", "Agents can move tasks to Done and Archived.",
                &to.switch("Agents can finish", "finish", "", p.agents_can_finish)))
            (row("WIP limit for Doing", "Maximum cards in Doing, all agents. 0 = no limit.", &to.form("wip-limit", "", &html! {
                input type="number" name="text" min="0" value=(p.wip_limit) data-draft=(draft("wip-limit")) aria-label="WIP limit for Doing";
            })))
            (block("Instructions", "Goes in the prompts at {project_instructions}. The default prompts for new work, changes, reviews and plans have this field. Empty = no instructions. Maximum 8 KiB.",
                &to.form("instructions", "", &html! {
                    textarea name="text" rows="6" data-draft=(draft("instructions")) aria-label="Instructions of the project" { (p.instructions) }
                })))
        }))
        (group("terminal", "Commands", &html! {
            p.muted.small { (ONLY_APP_NOTE) }
            (block("Check command", "An agent move to Review runs this command in the folder of the agent first. A failure stops the move.",
                &command(&p.check_command, p.check_timeout_s)))
            (block("Setup command", "Runs one time in each new worktree, before the agent starts. A failure stops the run.",
                &command(&p.setup_command, p.setup_timeout_s)))
        }))
        (group("link", "Repositories", &html! {
            @for repo in &p.repos { p.setting { code.path { (repo) } } }
            @if p.repos.is_empty() { p.muted.small { "No repository. Agents in a linked folder use this project." } }
            div.setting {
                button.button type="button" data-layer=(address::with("/layer/folders", &[("project", &p.key)])) {
                    (icon("folder")) "Link repository folder…"
                }
            }
        }))
        (group("triangle-alert", "Archive and delete", &html! {
            (row(if p.archived { "Unarchive project" } else { "Archive project" }, "An archived project leaves the project switcher. Its tasks stay.", &html! {
                button.button type="button" data-post="/do/setting" data-values=(to.values("archived", "", if p.archived { "off" } else { "on" })) {
                    @if p.archived { "Unarchive" } @else { "Archive" }
                }
            }))
            (row("Delete project", "Deletes the project and all its tasks. You type the key to confirm.", &html! {
                button.button.danger type="button" data-layer=(to.question("delete", "")) { "Delete project…" }
            }))
        }))
    }
}

/// The question before the delete. The human types the key of the project.
pub(super) fn ask_delete(svc: &Service, key: &str) -> Result<Html, Error> {
    let p = svc.project(key)?;
    let body = html! {
        p { (delete_text(svc.count_tasks(Some(p.id), "")?)) " You cannot undo this." }
        input type="hidden" name="project" value=(p.key);
        input type="hidden" name="field" value="delete";
        label for="delete-key" { "Type " code { (p.key) } " to confirm" }
        input #delete-key type="text" name="text" autocomplete="off" spellcheck="false" required autofocus;
    };
    let buttons = html! { button.button.danger { "Delete" } };
    Ok(form_dialog(&format!("Delete project {}?", p.name), "/do/setting", &body, &buttons))
}

fn columns(page: &Page, p: &Project) -> Html {
    let to = To(&p.key);
    let list = page.config.gui.columns_for(&p.key);
    let arrow = |status: Status, mark: &str, label: &str, off: bool, delta: &str| {
        html! {
            button.icon-button type="button" title=(label) disabled[off] data-post="/do/setting"
                data-values=(to.values("column-order", status.as_str(), delta)) { (icon(mark)) }
        }
    };
    group(
        "kanban",
        "Columns",
        &html! {
            p.muted.small { "The visible columns in their order. A hidden column shows as a thin strip on the board; a click on the strip shows it again." }
            @for status in list.iter().copied().chain(Status::ALL.into_iter().filter(|s| !list.contains(s))) {
                @let position = list.iter().position(|s| *s == status);
                (row(status.label(), "", &html! {
                    @if let Some(i) = position {
                        (arrow(status, "arrow-up", "Move up", i == 0, "-1"))
                        (arrow(status, "arrow-down", "Move down", i + 1 == list.len(), "1"))
                    }
                    // A board keeps at least one visible column.
                    @if position.is_some() && list.len() == 1 { span.muted.small { "The last column" } }
                    @else { (to.switch(&format!("Show {}", status.label()), "column", status.as_str(), position.is_some())) }
                }))
            }
        },
    )
}

fn limits(page: &Page, p: &Project) -> Result<Html, Error> {
    let mut wf = page.svc.workflow(&p.key)?;
    let mut field = |limit: Limit| {
        let (label, hint) = limit.labels();
        let name = limit_name(limit);
        row(
            label,
            hint,
            &To(&p.key).form(
                "limit",
                name,
                &html! {
                    input.limit type="text" name="text" value=(limit.text(*limit.field(&mut wf))) placeholder="No limit"
                        aria-label=(label) data-draft={ "setting-" (p.key) "-" (name) } autocomplete="off";
                },
            ),
        )
    };
    let costs = [Limit::CardCost, Limit::CardTokens, Limit::DayCost, Limit::DayTokens].map(&mut field);
    let time = field(Limit::Minutes);
    Ok(html! {
        (group("wallet", "Budget", &html! { p.muted.small { (budget::NOTE) } @for row in costs { (row) } }))
        (group("clock", "Time", &time))
    })
}

fn limit_name(limit: Limit) -> &'static str {
    match limit {
        Limit::CardCost => "card-cost",
        Limit::CardTokens => "card-tokens",
        Limit::DayCost => "day-cost",
        Limit::DayTokens => "day-tokens",
        Limit::Minutes => "minutes",
    }
}

// ---- The memory

fn memory(page: &Page, p: &Project) -> Result<Html, Error> {
    let notes = page.svc.memory(&p.key)?;
    let pending: Vec<&Note> = page.notes.iter().filter(|n| n.project == p.key).collect();
    let size: usize = notes.iter().map(|n| n.body.len()).sum();
    let used = format!("{:.1} of {} KiB", size as f64 / 1024., MAX_MEMORY_BYTES / 1024);
    let note = |n: &Note| {
        let (id, project) = (n.id.to_string(), p.key.as_str());
        let delete = To(project).question("note-delete", &id);
        html! {
            div.setting.wide.memory-note {
                p.line.muted.small { (avatar(&n.author)) span { (n.author) } span { (age(n.created_at, page.now)) } }
                div.text { (n.body) }
                p.line {
                    span.space {}
                    button.button.quiet type="button" data-layer=(delete) { @if n.pending { "Discard" } @else { "Delete" } }
                    button.button.quiet type="button" data-layer=(address::with("/layer/note", &[("id", &id), ("project", project)])) { "Edit" }
                    @if n.pending {
                        button.button type="button" data-post="/do/note-accept" data-values=(json!({ "id": n.id, "text": n.body }).to_string()) {
                            (icon("check")) "Accept"
                        }
                    }
                }
            }
        }
    };
    Ok(html! {
        @if !pending.is_empty() { (group("bot", "Suggestions of the agents", &html! { @for n in pending { (note(n)) } })) }
        (group("book-open", "Notes", &html! {
            p.muted.small { "Each agent reads these notes with its first task. Write decisions and rules that the repository does not say. Do not write passwords. " (used) " in use." }
            @for n in &notes { (note(n)) }
            form.setting.wide id="set-note-new" data-post="/do/note" data-clear {
                input type="hidden" name="project" value=(p.key);
                textarea name="text" rows="3" placeholder="New note" aria-label="New note" data-draft={ "setting-" (p.key) "-note" } required {}
                div.line { span.space {} button.button { "Add" } }
            }
        }))
    })
}

/// The question before the delete of a note, or before the discard of a suggestion.
pub(super) fn ask_delete_note(svc: &Service, id: &str) -> Result<Html, Error> {
    let id: i64 = id.parse().map_err(|_| Error::Invalid("unknown note".into()))?;
    let pending = svc.pending_notes()?.iter().any(|n| n.id == id);
    let (heading, note, button) = match pending {
        true => ("Discard the suggestion?", "The agents do not suggest it again. You cannot undo this.", "Discard"),
        false => ("Delete the note?", "The agents do not get it anymore. You cannot undo this.", "Delete"),
    };
    Ok(confirm(heading, note, button, true, ("/do/note-delete", &json!({ "id": id }))))
}

// ---- The git server

fn server(page: &Page, p: &Project) -> Result<Html, Error> {
    let s = page.svc.forge(&p.key)?;
    let to = To(&p.key);
    let kinds = [ForgeKind::GitHub, ForgeKind::GitLab].map(|k| (word(k), k.name().to_string(), s.kind == Some(k)));
    let deliveries = [(Delivery::Local, "Local merge"), (Delivery::Request, "Pull or merge request")];
    let opens = [(OnOpen::Review, "Stays in Review"), (OnOpen::Done, "Goes to Done")];
    let problems = [(OnProblem::Ask, "Tell me"), (OnProblem::Agent, "Send to the agent")];
    let text = |id: &str, label: &str, value: &str, hint: &str| {
        html! {
            label for={ "server-" (id) } { (label) }
            input id={ "server-" (id) } type="text" name=(id) value=(value) placeholder=(hint) autocomplete="off" spellcheck="false"
                data-draft={ "setting-" (p.key) "-server-" (id) };
        }
    };
    let is_request = s.delivery == Delivery::Request;
    Ok(html! {
        form #set-server data-post="/do/server" {
            input type="hidden" name="project" value=(p.key);
            (group("server", "Server", &html! {
                p.muted.small {
                    "Kartaro uses the login of the official CLI: " code { "gh auth login" } " or "
                    code { "glab auth login --hostname <host>" } ". It saves no token."
                }
                (row("Kind", "", &to.choices("Kind", "server-kind", kinds)))
                div.setting.wide.fields {
                    (text("host", "Host", &s.host, "github.com"))
                    (text("path", "Path of the repository", &s.path, "group/project"))
                    @if is_request {
                        (text("remote", "Git remote", &s.remote, "origin"))
                        (text("branch", "Branch on the server", &s.branch_template, "kartaro/{key}-{number}"))
                        p.muted.small { "The branch name can have {key} and must have {number}." }
                    }
                    div.line {
                        button.button { "Save" }
                        button.button name="test" value="on" { "Save and test the connection" }
                    }
                }
            }))
        }
        (group("git-pull-request", "Merge", &html! {
            (row("Approved code", "With a request, only you push, also in an automatic project. The merge queue is not used.",
                &to.choices("Approved code", "server-delivery", deliveries.map(|(v, label)| (word(v), label.into(), s.delivery == v)))))
            @if is_request {
                (row("The card after you open the request", "In both cases, the cards that wait for it start after the merge.",
                    &to.choices("The card after you open the request", "server-open", opens.map(|(v, label)| (word(v), label.into(), s.on_open == v)))))
                (row("The CI fails, or a person asks for changes",
                    "The agent gets only the comments of the people who can push. You push its new commits.",
                    &to.choices("The CI fails, or a person asks for changes", "server-problem", problems.map(|(v, label)| (word(v), label.into(), s.on_problem == v)))))
                (row("Open each request as a draft", "", &to.switch("Open each request as a draft", "server-draft", "", s.draft)))
                @if s.kind == Some(ForgeKind::GitLab) {
                    (row("Squash the commits", "", &to.switch("Squash the commits", "server-squash", "", s.squash)))
                    (row("Delete the branch after the merge", "", &to.switch("Delete the branch after the merge", "server-delete-branch", "", s.delete_branch)))
                }
            }
        }))
    })
}

#[derive(Deserialize)]
pub(super) struct Server {
    project: String,
    host: String,
    path: String,
    remote: Option<String>,
    branch: Option<String>,
    #[serde(default)]
    test: String,
}

/// Changes the settings of the git server. A known host gives the kind.
fn change_server(h: &mut Human, key: &str, f: impl FnOnce(&mut ForgeSettings)) -> Result<ForgeSettings, Error> {
    let mut s = h.svc.forge(key)?;
    f(&mut s);
    s.kind = s.kind.or_else(|| ForgeKind::of_host(&s.host));
    h.svc.set_forge(&Actor::Human, key, s)?;
    h.svc.forge(key)
}

/// Saves the texts. The test asks the server, so it runs with no lock of the database.
pub(super) async fn save_server(State(app): Shared, Extension(who): Who, Form(form): Form<Server>) -> Response {
    answer(move || {
        let mut saved = None;
        let reply = change(&app, &who, |h| {
            saved = Some(change_server(h, &form.project, |s| {
                (s.host, s.path) = (form.host, form.path);
                s.remote = form.remote.unwrap_or(std::mem::take(&mut s.remote));
                s.branch_template = form.branch.unwrap_or(std::mem::take(&mut s.branch_template));
            })?);
            Ok(Reply::toast("Saved the git server".into()))
        })?;
        let Some(settings) = saved.filter(|_| form.test == "on") else { return Ok(reply) };
        let c = (app.computer.client)(&settings)?.test()?;
        if !c.can_push {
            let text = format!("Connected as {}, but this user cannot push to {}.", c.user, c.path);
            return Err(Error::Invalid(text));
        }
        Ok(Reply::toast(format!("Connected as {} to {}.", c.user, c.path)))
    })
    .await
}

// ---- The sandbox

fn sandbox(page: &Page, p: &Project) -> Result<Html, Error> {
    let s = &p.sandbox;
    let agents = if s.on { page.svc.keyring_agents(&p.key, &page.config.default_agent)? } else { Vec::new() };
    let list = |items: &[String]| {
        html! {
            @if items.is_empty() { p.muted { "None" } }
            @else { ul.paths { @for item in items { li { code { (item) } } } } }
        }
    };
    let secrets: Vec<(String, bool)> =
        SECRETS.iter().map(|s| format!("~/{s}")).map(|s| (s.clone(), p.sandbox.allowed.contains(&s))).collect();
    Ok(group(
        "shield",
        "Sandbox",
        &html! {
            p.muted.small { (ONLY_APP_NOTE) }
            (row("Run the agents in a sandbox",
                "An agent writes only in its folders and does not see the secrets or the board. The network stays open. It reads the rest of your home, and it can change the other local branches.",
                &html! { strong { @if s.on { "On" } @else { "Off" } } }))
            @if !agents.is_empty() {
                p.setting.warning-note {
                    "This project uses " (agents.join(", ")) ". To log in, it gets the session D-Bus, so in the sandbox it can still run commands outside, for example with systemd."
                }
            }
            (block("Extra writable folders", "The agents can always write in their run folder, the git folder, the state of their CLI and the caches.", &list(&s.writable)))
            (block("Hidden secrets", "", &html! {
                ul.paths {
                    @for (path, visible) in &secrets { li { code { (path) } @if *visible { span.pill.c-danger { "The agents can read it" } } } }
                    @for path in &s.hidden { li { code { (path) } } }
                }
            }))
            (block("Blocked commands", "The agents cannot run these programs. A copy of the program in another folder still runs.", &list(&s.blocked)))
        },
    ))
}

// ---- The writes

/// Changes a setting of these pages. `None`: the field is of another page.
pub(super) fn apply(h: &mut Human, key: &str, s: &Setting) -> Result<Option<Reply>, Error> {
    let text = s.text.trim();
    let me = Actor::Human;
    let mut reply = Reply::default();
    match s.field.as_str() {
        "name" => {
            h.svc.rename_project(key, text)?;
            reply = Reply::toast("Saved the name".into());
        }
        "icon" => h.svc.set_project_icon(key, text)?,
        "color" => h.svc.set_project_color(key, text)?,
        "place" => h.change_config(|config| {
            let gui = &mut config.gui;
            let group = text.strip_prefix("group:");
            if group.is_some_and(|name| !gui.groups.iter().any(|g| g.name == name)) {
                return Err(Error::Invalid("this group does not exist now".into()));
            }
            match text {
                PINNED if gui.is_pinned(key) => {}
                PINNED => gui.toggle_pin(key),
                _ if group.is_some() || text == NO_GROUP => {
                    gui.pinned.retain(|k| k != key);
                    gui.set_group(key, group);
                }
                _ => return Err(Error::Invalid(format!("'{text}' is not one of the choices"))),
            }
            Ok(())
        })?,
        "pause" => h.svc.set_paused(&me, key, is_on(text)?)?,
        "finish" => h.svc.set_agents_can_finish(key, is_on(text)?)?,
        "wip-limit" => {
            let limit = text.parse().ok().filter(|n: &i64| *n >= 0);
            let limit = limit.ok_or_else(|| Error::Invalid("WIP limit must be a number of 0 or more".into()))?;
            h.svc.set_wip_limit(&me, key, limit)?;
            reply = Reply::toast("Saved the WIP limit".into());
        }
        "instructions" => {
            h.svc.set_project_instructions(&me, key, &s.text)?;
            reply = Reply::toast("Saved the project instructions".into());
        }
        "archived" => h.svc.archive_project(key, is_on(text)?)?,
        "delete" => {
            let p = h.svc.project(key)?;
            if text != p.key {
                return Err(Error::Invalid(format!("Type {} to delete the project.", p.key)));
            }
            h.svc.delete_project(&me, key, true)?;
            h.change_config(|config| {
                config.gui.forget_project(key);
                Ok(())
            })?;
            reply = Reply { open: Some("/".into()), ..Reply::toast(format!("Deleted {}", p.name)) };
        }
        "column" | "column-order" => {
            let status = Status::parse(&s.item)?;
            h.change_config(|config| {
                let mut list = config.gui.columns_for(key);
                if s.field == "column-order" {
                    let delta = pick(&[-1_isize, 1], text, |n| n.to_string())?;
                    let from = list.iter().position(|v| *v == status);
                    if let Some((from, to)) = from.and_then(|i| Some((i, i.checked_add_signed(delta)?)))
                        && to < list.len()
                    {
                        list.swap(from, to);
                    }
                } else if is_on(text)? {
                    add_column(&mut list, status);
                } else {
                    toggle(&mut list, status, false);
                }
                if list.is_empty() {
                    return Err(Error::Invalid("a board has at least one column".into()));
                }
                // The file has only the projects with their own columns.
                match list == Status::ALL {
                    true => config.gui.columns.remove(key),
                    false => config.gui.columns.insert(key.to_string(), list),
                };
                Ok(())
            })?;
        }
        "limit" => {
            let limit = pick(&Limit::ALL, &s.item, |l| limit_name(l).into())?;
            let value = limit.parse(text).map_err(|hint| Error::Invalid(hint.into()))?;
            let mut wf = h.svc.workflow(key)?;
            *limit.field(&mut wf) = value;
            h.svc.set_workflow(&me, key, wf)?;
            reply = Reply::toast("Saved the limit".into());
        }
        "server-kind" => {
            let kind = pick(&[ForgeKind::GitHub, ForgeKind::GitLab], text, word)?;
            change_server(h, key, |s| s.kind = Some(kind))?;
        }
        "server-delivery" => {
            let delivery = pick(&[Delivery::Local, Delivery::Request], text, word)?;
            change_server(h, key, |s| s.delivery = delivery)?;
        }
        "server-open" => {
            let on_open = pick(&[OnOpen::Review, OnOpen::Done], text, word)?;
            change_server(h, key, |s| s.on_open = on_open)?;
        }
        "server-problem" => {
            let on_problem = pick(&[OnProblem::Ask, OnProblem::Agent], text, word)?;
            change_server(h, key, |s| s.on_problem = on_problem)?;
        }
        "server-draft" | "server-squash" | "server-delete-branch" => {
            let on = is_on(text)?;
            change_server(h, key, |f| match s.field.as_str() {
                "server-draft" => f.draft = on,
                "server-squash" => f.squash = on,
                _ => f.delete_branch = on,
            })?;
        }
        _ => return Ok(None),
    }
    Ok(Some(reply))
}
