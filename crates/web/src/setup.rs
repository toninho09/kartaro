//! A new project: the folder of its repository, the first commit of the folder and how the agents work (G-96,
//! P-84, P-106). The browser is on another computer, so the server shows its own folders.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Extension, Form, Router};
use kartaro_app::autonomy;
use kartaro_app::first_commit::{self, Committed, Listed, MAX_ROWS, alert_text, count_text, hidden_text, warning_text};
use kartaro_app::marks::Names;
use kartaro_core::config::Config;
use kartaro_core::first_commit::{FolderState, Preview, folder_state};
use kartaro_core::{AgentChoice, Autonomy, Error, Service, Workflow, key_from_name, platform, repo};
use maud::{Html, html};
use serde::Deserialize;

use crate::actions::{Reply, answer, change};
use crate::address;
use crate::agents::with_agents;
use crate::layer::{close_button, form_dialog};
use crate::ui::icon;
use crate::{App, Browser, Shared, page};

type Who = Extension<Browser>;

/// The list of the folders shows at most this number.
const MAX_FOLDERS: usize = 500;

pub(crate) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/layer/folders", get(folders))
        .route("/layer/project-new", get(new_project))
        .route("/layer/first-commit", get(first_files))
        .route("/do/project-new", post(create))
        .route("/do/project-link", post(link))
        .route("/do/first-commit", post(commit))
}

/// The fields of "New project". Each dialog of the way gives them to the next one.
#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct Fields {
    /// A project that exists: its folder is the only field.
    project: String,
    folder: String,
    name: String,
    key: String,
    autonomy: String,
}

impl Fields {
    fn address(&self, path: &str, folder: &str) -> String {
        let all = [
            ("project", self.project.as_str()),
            ("folder", folder),
            ("name", &self.name),
            ("key", &self.key),
            ("autonomy", &self.autonomy),
        ];
        let used: Vec<_> = all.into_iter().filter(|(_, value)| !value.is_empty()).collect();
        address::with(path, &used)
    }

    fn mode(&self) -> Option<Autonomy> {
        Autonomy::ALL.into_iter().find(|mode| autonomy::name(*mode) == self.autonomy)
    }
}

/// The home folder of the human, and the folder `path` in it. The browser gets no other folder and no hidden one,
/// because those have the keys and the settings of the programs. An error does not tell if a folder exists.
fn own_folder(app: &App, path: &str) -> Result<(PathBuf, PathBuf), Error> {
    let refused = || Error::Invalid("select a folder of your home folder that is not hidden".into());
    let home = app.computer.user_home.as_deref().and_then(|home| platform::real_path(home).ok());
    let home = home.ok_or_else(|| Error::Invalid("the home folder is not known".into()))?;
    let dir =
        if path.is_empty() { home.clone() } else { platform::real_path(Path::new(path)).map_err(|_| refused())? };
    let below = dir.strip_prefix(&home).map_err(|_| refused())?;
    let hidden = below.components().any(|part| part.as_os_str().to_string_lossy().starts_with('.'));
    if hidden || !dir.is_dir() { Err(refused()) } else { Ok((home, dir)) }
}

/// The ID of the link of a folder: the remote of its repository, or its path.
fn identity(dir: &Path) -> Result<String, Error> {
    let found = repo::identities(dir).into_iter().next();
    found.ok_or_else(|| Error::Invalid(format!("cannot read the folder {}", dir.display())))
}

/// The folders in `dir`, by name. A link to a folder does not show, because it can go out of the home folder.
fn children(dir: &Path) -> Result<Vec<String>, Error> {
    let read = std::fs::read_dir(dir).map_err(|e| Error::Invalid(format!("cannot read the folder: {e}")))?;
    let folders = read.flatten().filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()));
    let mut names: Vec<String> = folders.filter_map(|entry| entry.file_name().into_string().ok()).collect();
    names.retain(|name| !name.starts_with('.'));
    names.sort_by_key(|name| name.to_lowercase());
    Ok(names)
}

/// The folder as the human knows it, for example `~/work/api`.
fn short(home: &Path, dir: &Path) -> String {
    match dir.strip_prefix(home) {
        Ok(below) if below.as_os_str().is_empty() => "~".into(),
        Ok(below) => format!("~/{}", below.display()),
        Err(_) => dir.display().to_string(),
    }
}

async fn folders(State(app): Shared, Extension(who): Who, Query(q): Query<Fields>) -> Response {
    let state = app.clone();
    page(app, who, move |_, _| {
        let (home, dir) = own_folder(&state, &q.folder)?;
        let names = children(&dir)?;
        let open = |dir: &Path| q.address("/layer/folders", &dir.to_string_lossy());
        let row = |mark: &str, name: &str, dir: &Path| {
            html! {
                button.menu-item type="button" data-layer=(open(dir)) { (icon(mark)) span.name { (name) } }
            }
        };
        let folder = dir.to_string_lossy();
        Ok(html! {
            dialog.dialog.small data-modal aria-label="Select a folder" {
                header { h2.name { "Select a folder" } (close_button()) }
                div.fields.folder-top {
                    p.muted.small { (short(&home, &dir)) }
                    input type="search" placeholder="Find a folder" aria-label="Find a folder" autocomplete="off"
                        data-find="#folder-list button";
                }
                div #folder-list.scroll {
                    @if let Some(parent) = dir.parent().filter(|_| dir != home) { (row("corner-left-up", "..", parent)) }
                    @for name in names.iter().take(MAX_FOLDERS) {
                        @let child = dir.join(name);
                        (row(if child.join(".git").exists() { "git-branch" } else { "folder" }, name, &child))
                    }
                    @if names.is_empty() { p.muted.pad { "No folders here." } }
                    @if names.len() > MAX_FOLDERS { p.muted.pad { "and " (names.len() - MAX_FOLDERS) " more" } }
                }
                footer {
                    button.button type="button" data-close { "Cancel" }
                    // A project in the home folder gives all its files to the agents.
                    @if dir == home {
                        button.button.primary type="button" disabled { "Use this folder" }
                    } @else if q.project.is_empty() {
                        button.button.primary type="button" data-layer=(q.address("/layer/project-new", &folder)) { "Use this folder" }
                    } @else {
                        button.button.primary type="button" data-post="/do/project-link"
                            data-values=(serde_json::json!({ "project": q.project, "folder": folder }).to_string()) { "Use this folder" }
                    }
                }
            }
        })
    })
    .await
}

async fn new_project(State(app): Shared, Extension(who): Who, Query(q): Query<Fields>) -> Response {
    let state = app.clone();
    page(app, who, move |svc, config| {
        let config = with_agents(config);
        let folder = if q.folder.is_empty() { None } else { Some(own_folder(&state, &q.folder)?) };
        let base = folder.as_ref().and_then(|(_, dir)| dir.file_name()).map(|name| name.to_string_lossy().into_owned());
        let name = if q.name.is_empty() { base.unwrap_or_default() } else { q.name.clone() };
        let key = if name.is_empty() { "Made from the name".to_string() } else { key_from_name(&name) };
        let body = html! {
            label for="project-name" { "Name" }
            input #project-name name="name" value=(name) placeholder="For example Public API" autocomplete="off" required autofocus;
            label for="project-key" { "Key" }
            input #project-key name="key" value=(q.key) placeholder=(key) autocomplete="off" autocapitalize="none" spellcheck="false";
            p.muted.small { "Empty: made from the name. Task IDs use it, for example public-api#12." }
            label { "Repository folder (optional)" }
            div.line {
                span.name.muted { @if let Some((home, dir)) = &folder { (short(home, dir)) } @else { "No folder" } }
                @if folder.is_some() {
                    button.button.quiet type="button" data-layer="/layer/project-new" data-form="folder" { "Clear" }
                }
                button.button type="button" data-layer="/layer/folders" data-form { (icon("folder")) "Choose folder…" }
            }
            input type="hidden" name="folder" value=(q.folder);
            @if let Some((_, dir)) = &folder { (git_note(dir)) }
            p.muted.small { "Links the repository, so the agents that start in this folder find the project." }
            (autonomy_choice(svc, &config, q.mode(), folder.is_some()))
        };
        Ok(form_dialog("New project", "/do/project-new", &body, &html! { button.button.primary { "Create project" } }))
    })
    .await
}

/// What the agents cannot do in a folder with no commit, and the way to its first commit.
fn git_note(dir: &Path) -> Html {
    let text = match folder_state(dir) {
        Ok(FolderState::Ready) => return html! {},
        Ok(state) => warning_text(Some(state)).to_string(),
        Err(e) => e.to_string(),
    };
    html! {
        div.line.wraps.warning-note {
            p { (text) }
            button.button type="button" data-layer="/layer/first-commit" data-form { "Initialize repository" }
        }
    }
}

/// The three presets of the autonomy. Each one shows its notes when the human selects it.
fn autonomy_choice(svc: &Service, config: &Config, current: Option<Autonomy>, linked: bool) -> Html {
    html! {
        fieldset.presets {
            legend { "How the agents work" }
            @for mode in Autonomy::ALL {
                (preset(mode, current == Some(mode), html! { input type="radio" name="autonomy" value=(autonomy::name(mode)) required checked[current == Some(mode)]; }))
                @let notes = notes(svc, config, mode, linked);
                @if !notes.is_empty() { ul.notes { @for note in &notes { li { (note) } } } }
            }
        }
    }
}

pub(crate) fn preset_icon(mode: Autonomy) -> &'static str {
    match mode {
        Autonomy::Off => "user",
        Autonomy::Assisted => "eye",
        Autonomy::Automatic => "rocket",
    }
}

/// A preset of the autonomy: its control, its name and its text.
pub(crate) fn preset(mode: Autonomy, picked: bool, control: Html) -> Html {
    html! {
        label.preset.picked[picked] {
            (control) (icon(preset_icon(mode)))
            span { strong { (autonomy::name(mode)) } span.muted.small { (autonomy::text(mode)) } }
        }
    }
}

/// What the human must know before a project starts with `mode`.
fn notes(svc: &Service, config: &Config, mode: Autonomy, linked: bool) -> Vec<String> {
    let mut notes = Vec::new();
    if mode == Autonomy::Off {
        return notes;
    }
    if config.run_agents().is_empty() {
        notes.push("No agent CLI is connected. Connect one in Settings > Agents.".to_string());
    }
    if !linked {
        notes.push("The agents start after you link the repository.".to_string());
    }
    if mode == Autonomy::Automatic {
        notes.push(
            "Code merges into the base branch with no look of a human. Kartaro does not push. The cost has no limit: \
             set one in the settings of the project."
                .to_string(),
        );
        let setup = config.autonomy_setup(mode, &AgentChoice::default());
        let wf = Workflow::default().with_autonomy(&setup, true);
        let (can, cannot) = autonomy::asking_agents(svc, config, &wf);
        let asking = [can, cannot].concat();
        if !asking.is_empty() {
            let names = autonomy::agent_names(&Names { config, members: &[] }, &asking);
            notes.push(format!(
                "{names} can stop to ask for permissions. Permit them in the Kartaro app or in the CLI."
            ));
        }
    }
    notes
}

async fn create(State(app): Shared, Extension(who): Who, Form(f): Form<Fields>) -> Response {
    answer(move || {
        let name = f.name.trim();
        if name.is_empty() {
            return Err(Error::Invalid("Enter a name.".into()));
        }
        let mode = f.mode().ok_or_else(|| Error::Invalid("Select how the agents work.".into()))?;
        let key = if f.key.trim().is_empty() { key_from_name(name) } else { f.key.trim().to_string() };
        let link = if f.folder.is_empty() {
            None
        } else {
            let (_, dir) = own_folder(&app, &f.folder)?;
            Some((identity(&dir)?, dir))
        };
        change(&app, &who, |h| {
            let config = h.agents_config()?;
            let guided = crate::guide::is_active(&config) || crate::guide::opens(h.svc, &config)?;
            let setup = config.autonomy_setup(mode, &AgentChoice::default());
            let link = link.as_ref().map(|(id, dir)| (id.as_str(), Some(dir.as_path())));
            let (project, _) = h.svc.create_project_with(&key, name, link, &setup)?;
            // The guide shows its next step.
            if guided {
                h.change_config(|config| {
                    config.gui.guide_open = Some(true);
                    Ok(())
                })?;
            }
            let open = if guided { crate::guide::ADDRESS.to_string() } else { address::project(&project.key) };
            Ok(Reply { toast: Some(format!("Created {}", project.name)), open: Some(open), ..Default::default() })
        })
    })
    .await
}

#[derive(Deserialize)]
struct Link {
    project: String,
    folder: String,
}

async fn link(State(app): Shared, Extension(who): Who, Form(f): Form<Link>) -> Response {
    answer(move || {
        let (home, dir) = own_folder(&app, &f.folder)?;
        let id = identity(&dir)?;
        change(&app, &who, |h| {
            h.svc.link_repo(&f.project, &id, Some(&dir))?;
            Ok(Reply::toast(format!("Linked {}", short(&home, &dir))))
        })
    })
    .await
}

/// A short text for a list of files, to know that it is the one that the human read.
fn mark_of(preview: &Preview) -> String {
    let mut hasher = DefaultHasher::new();
    preview.files.hash(&mut hasher);
    format!("{:x}", hasher.finish())
}

async fn first_files(State(app): Shared, Extension(who): Who, Query(q): Query<Fields>) -> Response {
    let state = app.clone();
    page(app, who, move |_, _| {
        let (home, dir) = own_folder(&state, &q.folder)?;
        let back = q.address("/layer/project-new", &q.folder);
        let preview = match first_commit::list(&dir).map_err(Error::Invalid)? {
            Listed::Files(preview) => preview,
            Listed::Ready => return Err(Error::Invalid("The folder has a commit now. Open it again.".into())),
        };
        let body = html! {
            @for (name, value) in [("folder", &q.folder), ("name", &q.name), ("key", &q.key), ("autonomy", &q.autonomy), ("files", &mark_of(&preview))] {
                input type="hidden" name=(name) value=(value);
            }
            p { (count_text(preview.files.len())) " in " (short(&home, &preview.root)) "." }
            @if !preview.alerts.is_empty() {
                h3.section { "Check these (" (preview.alerts.len()) ")" }
                ul.files.warning-note { @for alert in &preview.alerts { li { (alert_text(alert)) } } }
                p.muted.small { "To leave one out, go back, add it to .gitignore and try again. You can also commit them." }
            }
            @if !preview.files.is_empty() {
                ul.files { @for file in preview.files.iter().take(MAX_ROWS) { li { (file) } } }
                @if let Some(more) = hidden_text(preview.files.len()) { p.muted.small { (more) } }
            }
        };
        let buttons = html! {
            button.button type="button" data-layer=(back) { "Back" }
            button.button.primary { "Create first commit" }
        };
        Ok(form_dialog("First commit", "/do/first-commit", &body, &buttons))
    })
    .await
}

#[derive(Deserialize)]
struct Confirmed {
    /// The list that the human read (`mark_of`).
    files: String,
    #[serde(flatten)]
    fields: Fields,
}

async fn commit(State(app): Shared, Extension(_): Who, Form(f): Form<Confirmed>) -> Response {
    answer(move || {
        let (_, dir) = own_folder(&app, &f.fields.folder)?;
        let form = f.fields.address("/layer/project-new", &f.fields.folder);
        let again = || Reply {
            error: Some("The files changed. Look at the list again and confirm it.".into()),
            layer: Some(f.fields.address("/layer/first-commit", &f.fields.folder)),
            ..Default::default()
        };
        let done = |toast: &str| Reply { toast: Some(toast.into()), layer: Some(form.clone()), ..Default::default() };
        let preview = match first_commit::list(&dir).map_err(Error::Invalid)? {
            Listed::Ready => return Ok(done("The folder has a commit now.")),
            Listed::Files(preview) => preview,
        };
        if mark_of(&preview) != f.files {
            return Ok(again());
        }
        match first_commit::commit(&dir, &preview.files) {
            Committed::Done => Ok(done("Created the first commit")),
            Committed::Changed(_) => Ok(again()),
            Committed::Failed(e) => Err(Error::Invalid(e)),
        }
    })
    .await
}
