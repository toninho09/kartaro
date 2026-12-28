//! The settings (G-94, G-159): the pages of Kartaro and the pages of a project.
//!
//! A login of the browser must not be a way to run a command on the computer. So the settings that decide which
//! commands run only show here, and `refused` is the answer of the server to a write of one of them.

mod agents;
mod integrations;
mod project;
mod team;
mod workflow;

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Extension, Form, Router};
use kartaro_app::commands::theme_label;
use kartaro_app::settings::{bytes, cleanup_text, entry_text, level_name, limit_text, prompt_text, short_time};
use kartaro_core::config::{CLEANUP_DAYS, Config, NotificationKind, STORAGE_LIMITS_MB, TalkDetail, ThemeChoice};
use kartaro_core::journal::{self, Entry, Level};
use kartaro_core::prompts::PromptKind;
use kartaro_core::{Actor, Error, Status};
use maud::{Html, html};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::actions::{Reply, write};
use crate::address::{self, Params, SETTINGS};
use crate::layer::confirm;
use crate::shell::Page;
use crate::ui::icon;
use crate::{App, Browser, Shared, page};

pub(crate) use integrations::Connecting;

type Who = Extension<Browser>;

/// The log shows at most this number of lines. The page reads them again each 2 s.
const LINES: usize = 200;

/// The pages of Kartaro: the value of `tab`, the name and the icon.
const APP: [(&str, &str, &str); 9] = [
    ("general", "General", "settings"),
    ("appearance", "Appearance", "palette"),
    ("notifications", "Notifications", "bell"),
    ("integrations", "Integrations", "globe"),
    ("agents", "Agents", "bot"),
    ("prompts", "Prompts", "message-square"),
    ("storage", "Storage", "database"),
    ("log", "Log", "scroll-text"),
    ("sidebar", "Sidebar", "panel-left"),
];

/// The pages of a project. Their values of `tab` are different from the ones of `APP`.
const PROJECT: [(&str, &str, &str); 8] = [
    ("project", "Project", "folder"),
    ("workflow", "Workflow", "workflow"),
    ("team", "Team", "users"),
    ("budget", "Budget", "wallet"),
    ("server", "Git server", "git-pull-request"),
    ("sandbox", "Sandbox", "shield"),
    ("memory", "Memory", "book-open"),
    ("columns", "Columns", "kanban"),
];

pub(crate) fn routes() -> Router<Arc<App>> {
    Router::new()
        .merge(integrations::routes())
        .route("/do/setting", post(set))
        .route("/do/agent-options", post(agents::save_options))
        .route("/do/server", post(project::save_server))
        .route("/do/workflow-agent", post(workflow::save_agent))
        .route("/do/member", post(team::save))
        .route("/layer/workflow-agent", get(workflow::agent_dialog))
        .route("/layer/workflow-fields", get(workflow::agent_part))
        .route("/layer/member", get(team::dialog))
        .route("/layer/member-fields", get(team::agent_part))
        .route("/do/clean-up", post(clean_up))
        .route("/layer/setting", get(ask))
}

/// The address of a page of the settings.
fn tab(name: &str) -> Params {
    Params { tab: name.into(), ..Params::view(SETTINGS) }
}

pub(crate) fn content(page: &Page, app: &App) -> Result<Html, Error> {
    let own = page.project.as_ref();
    let first = if own.is_some() { PROJECT[0].0 } else { APP[0].0 };
    let open = if page.params.tab.is_empty() { first } else { page.params.tab.as_str() };
    let of_project = own.map(|p| project::content(page, p, open)).transpose()?.flatten();
    let key = own.filter(|_| of_project.is_some()).map_or("", |p| p.key.as_str());
    let body = match open {
        _ if of_project.is_some() => of_project.unwrap_or_default(),
        "general" => general(page, app),
        "appearance" => appearance(page),
        "notifications" => notifications(page),
        "integrations" => integrations::content(page, app)?,
        "agents" => agents::content(page, app),
        "prompts" => prompts(page)?,
        "storage" => storage(page)?,
        "log" => log(page, app),
        "sidebar" => sidebar(page)?,
        _ => return Err(Error::NotFound("this page of the settings does not exist".into())),
    };
    let link = |(name, label, mark): (&str, &str, &str)| {
        html! {
            a.nav-item.active[name == open] href=(page.href(&tab(name))) aria-current=[(name == open).then_some("page")] {
                (icon(mark)) span.name { (label) }
            }
        }
    };
    Ok(html! {
        div.settings {
            nav.settings-pages aria-label="Pages of the settings" {
                @if let Some(p) = own {
                    h2.section { (p.name) }
                    @for item in PROJECT { (link(item)) }
                    h2.section { "Kartaro" }
                }
                @for item in APP { (link(item)) }
            }
            // Each page has its own ID, so the text of a field does not go to the field of another page.
            div.scroll.settings-page id={ "settings-" (open) "-" (key) } { (body) }
        }
    })
}

// ---- The parts of a page

/// Where a change goes: the project with this key, or `config.toml` when it is empty.
#[derive(Clone, Copy)]
struct To<'a>(&'a str);

impl To<'_> {
    /// The address of the question before a change that nobody can undo.
    fn question(self, field: &str, item: &str) -> String {
        let all = [("project", self.0), ("field", field), ("item", item)];
        address::with("/layer/setting", if self.0.is_empty() { &all[1..] } else { &all })
    }

    /// The values of a write to `/do/setting`. `item` is the thing that the setting is about, for example a status.
    fn values(self, field: &str, item: &str, text: &str) -> String {
        let mut values = json!({ "field": field, "item": item, "text": text });
        if !self.0.is_empty() {
            values["project"] = self.0.into();
        }
        values.to_string()
    }

    fn switch(self, label: &str, field: &str, item: &str, on: bool) -> Html {
        html! {
            button.switch type="button" role="switch" aria-checked=(on) aria-label=(label) data-post="/do/setting"
                data-values=(self.values(field, item, if on { "off" } else { "on" })) {}
        }
    }

    /// One button for each choice. `choices` has the value, the label and `true` for the current one.
    fn choices(self, label: &str, field: &str, choices: impl IntoIterator<Item = (String, String, bool)>) -> Html {
        self.choices_of(label, field, "", choices)
    }

    /// The same for the thing `item`.
    fn choices_of(
        self,
        label: &str,
        field: &str,
        item: &str,
        choices: impl IntoIterator<Item = (String, String, bool)>,
    ) -> Html {
        html! {
            div.segments role="group" aria-label=(label) {
                @for (value, name, picked) in choices {
                    button.segment type="button" aria-current=[picked.then_some("true")] data-post="/do/setting"
                        data-values=(self.values(field, item, &value)) { (name) }
                }
            }
        }
    }

    /// The values of a form that has its own field `text`.
    fn values_of(self, field: &str, item: &str) -> String {
        json!({ "project": self.0, "field": field, "item": item }).to_string()
    }

    /// A form that saves the field `text` of `control`.
    fn form(self, field: &str, item: &str, control: &Html) -> Html {
        html! {
            form.line id={ "set-" (field) "-" (item) } data-post="/do/setting" {
                @if !self.0.is_empty() { input type="hidden" name="project" value=(self.0); }
                input type="hidden" name="field" value=(field);
                @if !item.is_empty() { input type="hidden" name="item" value=(item); }
                (control)
                button.button { "Save" }
            }
        }
    }
}

fn question(field: &str, item: &str) -> String {
    To("").question(field, item)
}

/// The word of a value in `config.toml`.
fn word(value: impl Serialize) -> String {
    serde_json::to_value(value).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
}

/// A section with an icon and a title.
pub(crate) fn group(mark: &str, title: &str, body: &Html) -> Html {
    html! { section.group-box { h2 { (icon(mark)) (title) } div.group-rows { (body) } } }
}

/// A setting with its control at the right.
pub(crate) fn row(label: &str, hint: &str, control: &Html) -> Html {
    html! {
        div.setting {
            div.about { strong { (label) } @if !hint.is_empty() { p.muted.small { (hint) } } }
            div.control { (control) }
        }
    }
}

/// A setting whose control needs the full width.
pub(crate) fn block(label: &str, hint: &str, control: &Html) -> Html {
    html! {
        div.setting.wide { strong { (label) } (control) @if !hint.is_empty() { p.muted.small { (hint) } } }
    }
}

fn values(field: &str, item: &str, text: &str) -> String {
    To("").values(field, item, text)
}

fn switch(label: &str, field: &str, item: &str, on: bool) -> Html {
    To("").switch(label, field, item, on)
}

fn choices(label: &str, field: &str, choices: impl IntoIterator<Item = (String, String, bool)>) -> Html {
    To("").choices(label, field, choices)
}

/// One button for each status. A click adds the status to a list or takes it out.
fn statuses(label: &str, field: &str, list: &[Status]) -> Html {
    html! {
        div.segments role="group" aria-label=(label) {
            @for s in Status::ALL {
                @let on = list.contains(&s);
                button.segment type="button" aria-pressed=(on) data-post="/do/setting"
                    data-values=(values(field, s.as_str(), if on { "off" } else { "on" })) { (s.label()) }
            }
        }
    }
}

// ---- The pages

fn general(page: &Page, app: &App) -> Html {
    let query = html! {
        form.line id="set-my-tasks" data-post="/do/setting" {
            input type="hidden" name="field" value="my-tasks";
            input type="text" name="text" value=(page.config.gui.my_tasks_query) data-draft="setting-my-tasks"
                aria-label="Query for My tasks" autocomplete="off" spellcheck="false";
            button.button { "Save" }
        }
    };
    let path = |path: &std::path::Path| html! { code.path { (path.display()) } };
    html! {
        (group("user", "My tasks", &block("Query for \"My tasks\"", "Uses the search syntax. An empty query hides the view.", &query)))
        (group("database", "Data", &html! {
            (row("Data folder", "On the computer of the server.", &path(&app.home)))
            (row("Settings file", "The browser and the Kartaro app change the same file.", &path(&kartaro_core::config::path(&app.home))))
        }))
        (group("info", "About", &row(&format!("Kartaro {}", env!("CARGO_PKG_VERSION")), "A kanban board for humans and AI agents.", &html! {})))
    }
}

fn appearance(page: &Page) -> Html {
    let gui = &page.config.gui;
    let themes = html! {
        div.segments role="group" aria-label="Theme" {
            @for theme in ThemeChoice::ALL {
                button.segment type="button" aria-current=[(gui.theme == theme).then_some("true")] data-post="/do/theme"
                    data-values=(json!({ "theme": theme_label(theme) }).to_string()) { (theme_label(theme)) }
            }
        }
    };
    let size = gui.code_font_size().round() as i64;
    let sizes = html! {
        button.button type="button" data-post="/do/setting" data-values=(values("code-font", "", &(size - 1).to_string()))
            disabled[size <= 10] aria-label="Smaller" { "−" }
        span.value { (size) " px" }
        button.button type="button" data-post="/do/setting" data-values=(values("code-font", "", &(size + 1).to_string()))
            disabled[size >= 20] aria-label="Larger" { "+" }
    };
    let details = TalkDetail::ALL.map(|d| (word(d), d.label().to_string(), gui.talk_detail == d));
    html! {
        (group("palette", "Appearance", &html! {
            (row("Theme", "Only for this browser. System follows the appearance of the device.", &themes))
            (row("Code font size", "10 to 20. Also for the Kartaro app.", &sizes))
            (row("Celebration", "Show confetti when a move empties the Review column.",
                &switch("Celebration", "celebrations", "", gui.celebrations)))
        }))
        (group("message-square", "Conversations",
            &block("Work of the agent", "How much of the work a conversation shows.", &choices("Work of the agent", "talk-detail", details))))
    }
}

fn notifications(page: &Page) -> Html {
    let gui = &page.config.gui;
    let kinds = |kinds: &[NotificationKind]| {
        html! {
            @for kind in kinds {
                @let (label, hint) = kind.text();
                (row(label, hint, &switch(label, "notify-kind", &word(*kind), !gui.muted_notifications.contains(kind))))
            }
        }
    };
    html! {
        p.muted.small { "These settings are also for the Kartaro app. The button \"Turn on notifications\" in the sidebar is only for this browser." }
        (group("inbox", "Waiting for me", &block("Statuses that wait for you", "The Kartaro app counts these cards in its icon.",
            &statuses("Statuses that wait for you", "waiting", &gui.waiting_statuses))))
        (group("bell", "Alerts", &row("Notifications", "All the notifications, on or off.",
            &switch("Notifications", "notifications", "", gui.notifications))))
        // With the notifications off, the choices below do nothing.
        fieldset.plain disabled[!gui.notifications] {
            (group("kanban", "Notify me about cards", &block("Statuses", "A card that an agent moves to one of these statuses.",
                &statuses("Statuses", "notify-status", gui.notify_statuses()))))
            (group("list-ordered", "Notify me about progress", &kinds(&NotificationKind::PROGRESS)))
            (group("triangle-alert", "Notify me about problems", &kinds(&NotificationKind::PROBLEMS)))
        }
    }
}

fn prompts(page: &Page) -> Result<Html, Error> {
    use PromptKind::*;
    let config = page.config;
    let one = |kind: PromptKind| {
        let (label, note) = prompt_text(kind);
        let name = kind.as_str();
        let own = config.prompts.contains_key(name);
        html! {
            form.setting.wide id={ "set-prompt-" (name) } data-post="/do/setting" {
                input type="hidden" name="field" value="prompt";
                input type="hidden" name="item" value=(name);
                label for={ "prompt-" (name) } { strong { (label) } @if own { span.muted.small { " Your text" } } }
                textarea id={ "prompt-" (name) } name="text" rows="6" spellcheck="false" data-draft={ "setting-prompt-" (name) } {
                    (config.prompt(kind))
                }
                div.line {
                    p.muted.small.name { (note) }
                    @if own {
                        button.button.quiet type="button" data-layer=(question("prompt", name)) { "Restore default" }
                    }
                    button.button { "Save" }
                }
            }
        }
    };
    let list = |kinds: &[PromptKind]| html! { @for kind in kinds { (one(*kind)) } };
    let agents = page.svc.agents()?;
    Ok(html! {
        p.muted.small {
            "The texts that Kartaro gives to the agents. " code { "{project_instructions}" }
            " becomes the instructions of the project. " code { "{moves}" }
            " becomes the moves that the agent can do; only \"Author\", \"Changes\", \"Reviewer\" and \"Continue\" have it."
        }
        @if !config.prompts.is_empty() || !config.agent_prompts.is_empty() {
            div.line { span.name {} button.button type="button" data-layer=(question("prompts-restore", "")) { "Restore all defaults…" } }
        }
        (group("bot", "Cards", &list(&[Task])))
        (group("workflow", "Workflow", &html! {
            p.muted.small { "A project can have its own text in its Workflow page. That text wins." }
            (list(&[Work, Changes, Review, Resume, Continue]))
        }))
        (group("list-ordered", "Plans", &list(&[Plan, PlanChanges, PlanContinue])))
        @if !agents.is_empty() {
            (group("message-square", "For one agent", &html! {
                p.muted.small { "A text for one agent, in place of \"Work on a card\". " code { "{ref}" } " is the card." }
                @for agent in &agents {
                    form.setting.wide id={ "set-agent-" (agent) } data-post="/do/setting" {
                        input type="hidden" name="field" value="agent-prompt";
                        input type="hidden" name="item" value=(agent);
                        label for={ "agent-prompt-" (agent) } { strong { (agent) } }
                        div.line {
                            input type="text" id={ "agent-prompt-" (agent) } name="text" autocomplete="off" spellcheck="false"
                                placeholder="The text of \"Work on a card\"" data-draft={ "setting-agent-" (agent) }
                                value=(config.agent_prompts.get(agent).map(String::as_str).unwrap_or_default());
                            button.button { "Save" }
                        }
                    }
                }
            }))
        }
    })
}

fn storage(page: &Page) -> Result<Html, Error> {
    let config = page.config;
    let days = CLEANUP_DAYS.map(|n| (n.to_string(), format!("{n} days"), config.cleanup_days == n));
    let limits = STORAGE_LIMITS_MB.map(|mb| (mb.to_string(), limit_text(mb), config.storage_limit_mb == mb));
    let old = page.svc.cleanup_preview(config.cleanup_days)?;
    let nothing = old.cards == 0 && old.files == 0 && old.bytes == 0;
    // Only the folder of the worktrees can be large, and its card tells when it goes away.
    let used = page.svc.storage_use(false);
    let size = |n: u64| html! { span.value { (bytes(n)) } };
    Ok(html! {
        (group("archive", "Clean up", &html! {
            (row("Cards archived for more than", "With their subtasks, comments and attachments, in all the projects.",
                &choices("Cards archived for more than", "cleanup-days", days)))
            (row(if nothing { "There is nothing to delete." } else { "Old content" },
                &if nothing { String::new() } else { format!("Deletes {}. This cannot be undone.", cleanup_text(&old)) },
                &html! {
                    button.button.danger type="button" disabled[nothing] data-layer=(question("clean-up", "")) { "Clean up old content…" }
                }))
            p.muted.small { "The cleanup also deletes the files that no card uses, and the scripts and logs of the agents that ended. The costs of the project stay." }
        }))
        (group("database", "Space in use", &html! {
            (row("Database", "The cards, the comments and the diffs.", &size(used.database)))
            (row("Attachments and images", "", &size(used.files)))
            (row("Scripts and logs of the agents", "", &size(used.runs)))
            (row("Service log", "", &size(used.logs)))
            (row("Backups", "Deleted cards stay in the backups for up to 7 days.", &size(used.backups)))
            (row("Total", "Without the worktrees of the cards at work.", &size(used.counted())))
        }))
        (group("bell", "Limit", &row("Warn above", "The Kartaro app shows a message at the start and each day. It deletes nothing.",
            &choices("Warn above", "storage-limit", limits))))
    })
}

/// The level that the page shows, from its address. 0 = Info, as in the app.
fn shown_level(range: usize) -> Level {
    range.checked_sub(1).and_then(|i| Level::ALL.get(i).copied()).unwrap_or(Level::Info)
}

fn log(page: &Page, app: &App) -> Html {
    let shown = shown_level(page.params.range);
    let q = &page.params.q;
    let read = journal::read_last(&app.home, shown, q, LINES);
    let at = |i: usize| Params { q: q.clone(), range: i + 1, ..tab("log") };
    let record = Level::ALL.map(|l| (l.as_str().to_string(), level_name(l).to_string(), page.config.log_level == l));
    // Two equal lines get two IDs. With an ID, an open line stays open when new lines come above it.
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut id = |e: &Entry| {
        let key = format!("log-{}-{}-{}-{}", e.at, e.pid, e.op, e.reference).replace([' ', '#'], "-");
        let n = seen.entry(key.clone()).or_default();
        *n += 1;
        format!("{key}-{n}")
    };
    html! {
        (group("scroll-text", "Service log", &html! {
            div.line.wraps {
                div.segments role="group" aria-label="Show" {
                    @for (i, level) in Level::ALL.into_iter().enumerate() {
                        a.segment href=(page.href(&at(i))) aria-current=[(level == shown).then_some("true")] { (level_name(level)) }
                    }
                }
                form.name method="get" action=(page.path()) role="search" hx-trigger="input delay:300ms, submit" {
                    input type="hidden" name="view" value=(SETTINGS);
                    input type="hidden" name="tab" value="log";
                    input type="hidden" name="range" value=(page.params.range);
                    input #log-search type="search" name="q" value=(q) placeholder="Search the log" aria-label="Search the log" autocomplete="off";
                }
            }
            @match &read {
                Err(e) => p.error { "Cannot read the log: " (e) },
                Ok(list) if list.is_empty() => p.muted.pad { "No line for this filter." },
                Ok(list) => {
                    div.log-lines data-again {
                        @for e in list {
                            details id=(id(e)) {
                                summary class=(e.level.as_str()) {
                                    time { (short_time(&e.at)) } span.level { (level_name(e.level)) }
                                    span { (e.source) } span { (e.op) } span { (e.reference) } span.name { (e.text) }
                                }
                                pre { (entry_text(e)) }
                            }
                        }
                    }
                    @if list.len() == LINES { p.muted.small { "The newest " (LINES) " lines." } }
                },
            }
        }))
        (group("settings", "Level", &html! {
            (row("Record from", "This level and the more important ones. Debug also has each read of an agent.",
                &choices("Record from", "log-level", record)))
            p.muted.small { "The other processes of Kartaro use a new level at their next start." }
        }))
    }
}

fn sidebar(page: &Page) -> Result<Html, Error> {
    let gui = &page.config.gui;
    let archived = page.svc.list_archived_projects()?;
    let tool = |mark: &str, label: &str, off: bool, path: &str, values: String| {
        html! {
            button.icon-button type="button" title=(label) disabled[off] data-post=(path) data-values=(values) { (icon(mark)) }
        }
    };
    let (views, groups) = (gui.views.len(), gui.groups.len());
    Ok(html! {
        (group("bookmark", "Saved filters", &html! {
            @if gui.views.is_empty() { p.muted.small { "No saved filter. Type a search on a board, then click the bookmark icon." } }
            @for (i, v) in gui.views.iter().enumerate() {
                (row(&v.name, &v.query, &html! {
                    (tool("arrow-up", "Move up", i == 0, "/do/view-order", json!({ "name": v.name, "delta": -1 }).to_string()))
                    (tool("arrow-down", "Move down", i + 1 == views, "/do/view-order", json!({ "name": v.name, "delta": 1 }).to_string()))
                    button.icon-button type="button" title="Change…" data-menu
                        data-layer=(address::with("/layer/view-menu", &[("name", &v.name)])) { (icon("ellipsis")) }
                }))
            }
        }))
        (group("folder", "Project groups", &html! {
            @if gui.groups.is_empty() { p.muted.small { "No group. A group puts projects together in the project switcher." } }
            @for (i, g) in gui.groups.iter().enumerate() {
                form.setting id={ "set-group-" (i) } data-post="/do/setting" {
                    input type="hidden" name="field" value="group";
                    input type="hidden" name="item" value=(g.name);
                    input.name type="text" name="text" value=(g.name) aria-label="Name of the group" autocomplete="off";
                    div.control {
                        span.muted.small { (g.projects.len()) @if g.projects.len() == 1 { " project" } @else { " projects" } }
                        (tool("arrow-up", "Move up", i == 0, "/do/setting", values("group-order", &g.name, "-1")))
                        (tool("arrow-down", "Move down", i + 1 == groups, "/do/setting", values("group-order", &g.name, "1")))
                        (tool("trash", "Delete (the projects stay)", false, "/do/setting", values("group-delete", &g.name, "")))
                        button.button { "Rename" }
                    }
                }
            }
            form.setting id="set-group-new" data-post="/do/setting" data-clear {
                input type="hidden" name="field" value="group";
                input.name type="text" name="text" placeholder="New group" aria-label="New group" autocomplete="off" required;
                div.control { button.button { "Add" } }
            }
        }))
        @if !archived.is_empty() {
            (group("archive", "Archived projects", &html! {
                @for p in &archived {
                    (row(&p.name, &p.key, &html! {
                        button.button type="button" data-post="/do/setting" data-values=(values("unarchive", &p.key, "")) { "Unarchive" }
                    }))
                }
            }))
        }
    })
}

// ---- The writes

#[derive(Deserialize)]
struct Setting {
    /// The key of the project whose setting changes. Empty = `config.toml`.
    #[serde(default)]
    project: String,
    field: String,
    #[serde(default)]
    item: String,
    #[serde(default)]
    text: String,
}

/// The settings that decide which commands run on the computer. The names are for the message: each name that
/// `apply` does not know is also an error.
const ONLY_APP: [&str; 9] = [
    "command",
    "custom-agent",
    "skip-permissions",
    "shell",
    "alert-command",
    "check-command",
    "setup-command",
    "sandbox",
    "terminal-app",
];

pub(crate) fn refused(field: &str) -> Error {
    if ONLY_APP.contains(&field) {
        let why = "it decides which commands run on this computer";
        return Error::Forbidden(format!("only the Kartaro app changes this setting, because {why}"));
    }
    Error::Invalid(format!("unknown setting '{field}'"))
}

fn is_on(text: &str) -> Result<bool, Error> {
    match text {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err(Error::Invalid(format!("'{text}' is not 'on' or 'off'"))),
    }
}

/// The value of `all` whose name is `text`.
fn pick<T: Copy>(all: &[T], text: &str, name: impl Fn(T) -> String) -> Result<T, Error> {
    let found = all.iter().copied().find(|value| name(*value) == text);
    found.ok_or_else(|| Error::Invalid(format!("'{text}' is not one of the choices")))
}

/// Adds `value` to a list, or takes it out.
fn toggle<T: PartialEq>(list: &mut Vec<T>, value: T, on: bool) {
    list.retain(|v| *v != value);
    if on {
        list.push(value);
    }
}

/// Changes one setting of `config.toml` and gives the message for the human.
fn apply(config: &mut Config, s: &Setting) -> Result<Option<&'static str>, Error> {
    if agents::apply(config, s)? || integrations::apply(config, s)? {
        return Ok(None);
    }
    let text = s.text.trim();
    let gui = &mut config.gui;
    match s.field.as_str() {
        "my-tasks" => {
            gui.my_tasks_query = text.to_string();
            return Ok(Some("Saved the query"));
        }
        "celebrations" => gui.celebrations = is_on(text)?,
        "talk-detail" => gui.talk_detail = pick(&TalkDetail::ALL, text, word)?,
        "code-font" => {
            let size: u8 = text
                .parse()
                .ok()
                .filter(|n| (10..=20).contains(n))
                .ok_or_else(|| Error::Invalid("the size must be 10 to 20".into()))?;
            gui.code_font_size = size.into();
        }
        "notifications" => gui.notifications = is_on(text)?,
        "waiting" => toggle(&mut gui.waiting_statuses, Status::parse(&s.item)?, is_on(text)?),
        "notify-status" => {
            let mut list = gui.notify_statuses().to_vec();
            toggle(&mut list, Status::parse(&s.item)?, is_on(text)?);
            gui.notify_statuses = Some(list);
        }
        "notify-kind" => {
            let all = [&NotificationKind::PROGRESS[..], &NotificationKind::PROBLEMS[..]].concat();
            toggle(&mut gui.muted_notifications, pick(&all, &s.item, word)?, !is_on(text)?);
        }
        "group" => gui.save_group((!s.item.is_empty()).then_some(s.item.as_str()), text)?,
        "group-order" => gui.move_group(&s.item, if text == "-1" { -1 } else { 1 }),
        "group-delete" => gui.remove_group(&s.item),
        "prompt" => {
            config.set_prompt(pick(&PromptKind::ALL, &s.item, |k| k.as_str().into())?, text)?;
            return Ok(Some(if text.is_empty() { "Restored the default prompt" } else { "Saved the prompt" }));
        }
        "agent-prompt" => {
            if text.is_empty() {
                config.agent_prompts.remove(&s.item);
            } else {
                config.agent_prompts.insert(s.item.clone(), text.to_string());
            }
            return Ok(Some("Saved the prompt"));
        }
        "prompts-restore" => {
            config.prompts.clear();
            config.agent_prompts.clear();
            return Ok(Some("Restored the default prompts"));
        }
        "cleanup-days" => config.cleanup_days = pick(&CLEANUP_DAYS, text, |n| n.to_string())?,
        "storage-limit" => config.storage_limit_mb = pick(&STORAGE_LIMITS_MB, text, |n| n.to_string())?,
        "log-level" => config.log_level = pick(&Level::ALL, text, |l| l.as_str().into())?,
        field => return Err(refused(field)),
    }
    Ok(None)
}

async fn set(State(app): Shared, Extension(who): Who, Form(form): Form<Setting>) -> Response {
    write(app, who, move |h| {
        if !form.project.is_empty() {
            let reply = match project::apply(h, &form.project, &form)? {
                Some(reply) => Some(reply),
                None => team::apply(h, &form)?,
            };
            let reply = reply.map_or_else(|| workflow::apply(h, &form.project, &form), |reply| Ok(Some(reply)))?;
            return reply.ok_or_else(|| refused(&form.field));
        }
        // The archive of a project is in the database.
        if form.field == "unarchive" {
            h.svc.archive_project(&form.item, false)?;
            return Ok(Reply::default());
        }
        let mut toast = None;
        h.change_config(|config| {
            toast = apply(config, &form)?;
            Ok(())
        })?;
        if form.field == "log-level" {
            journal::set_level(h.config()?.log_level);
        }
        Ok(Reply { toast: toast.map(Into::into), ..Default::default() })
    })
    .await
}

async fn ask(State(app): Shared, Extension(who): Who, Query(q): Query<Setting>) -> Response {
    page(app, who, move |svc, config| {
        if !q.project.is_empty() {
            return match q.field.as_str() {
                "delete" => project::ask_delete(svc, &q.project),
                "note-delete" => project::ask_delete_note(svc, &q.item),
                field => {
                    let own = workflow::ask(svc, &q)?;
                    let own = own.map_or_else(|| team::ask(svc, &q), |own| Ok(Some(own)))?;
                    own.ok_or_else(|| refused(field))
                }
            };
        }
        let write = json!({ "field": q.field, "item": q.item, "text": "" });
        Ok(match q.field.as_str() {
            "prompt" => {
                let (label, _) = prompt_text(pick(&PromptKind::ALL, &q.item, |k| k.as_str().into())?);
                let heading = format!("Restore the default of “{label}”?");
                confirm(&heading, "Your text goes away. You cannot undo this.", "Restore", true, ("/do/setting", &write))
            }
            "prompts-restore" => {
                let note = "All your texts of this page go away, also the texts for one agent. The texts of the projects stay. You cannot undo this.";
                confirm("Restore all the default prompts?", note, "Restore all", true, ("/do/setting", &write))
            }
            "clean-up" => {
                let days = config.cleanup_days;
                let note = format!("This deletes {}. You cannot undo this.", cleanup_text(&svc.cleanup_preview(days)?));
                confirm("Clean up old content?", &note, "Delete", true, ("/do/clean-up", &json!({ "days": days })))
            }
            field => return Err(refused(field)),
        })
    })
    .await
}

#[derive(Deserialize)]
struct Days {
    /// The age that the human read in the question.
    days: u32,
}

async fn clean_up(State(app): Shared, Extension(who): Who, Form(form): Form<Days>) -> Response {
    write(app, who, move |h| {
        if h.config()?.cleanup_days != form.days {
            return Err(Error::Invalid("The age of the old content changed. Look at the list again.".into()));
        }
        let before = h.svc.storage_use(false).counted();
        let done = h.svc.clean_up(&Actor::Human, form.days)?;
        let freed = before.saturating_sub(h.svc.storage_use(false).counted());
        Ok(Reply::toast(format!("Deleted {}. {} are free.", cleanup_text(&done), bytes(freed))))
    })
    .await
}
