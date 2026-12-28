//! The git work of the human: the dialogs of a merge, a pull request, a revert and the merge queue, and their
//! writes. The browser reads an open dialog again after each change of the board, and `jobs` does the slow work.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Extension, Form, Router};
use kartaro_app::marks;
use kartaro_app::merge::{KINDS, MergeChoice, MergeOf, MergeStart, MergeState, fix_plan};
use kartaro_app::palette;
use kartaro_app::queue::{self, QUEUE_TEXT, QueueCard, QueueStart};
use kartaro_app::request::{Problems, RequestChoice, RequestDraft, Sent, has_problem};
use kartaro_app::revert::RevertStart;
use kartaro_app::summary::{Line, Mark, Summary};
use kartaro_app::text::{count, plain_title, safe_link, split_list};
use kartaro_core::forge::ForgeKind;
use kartaro_core::journal::OrLog;
use kartaro_core::merge::{MergeKind, Preview};
use kartaro_core::merge_check::Outcome;
use kartaro_core::{Actor, CardBranch, CardRequest, Error, MergeOrder, RequestOf, Service, Status, Task, TaskUpdate};
use maud::{Html, html};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::actions::{Reply, answer, celebrates, change, reviewed, write};
use crate::address;
use crate::layer::close_button;
use crate::ui::{colored, icon};
use crate::{App, Browser, Shared, jobs, page};

pub(crate) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/layer/merge", get(merge_dialog))
        .route("/layer/request", get(request_dialog))
        .route("/layer/revert", get(revert_dialog))
        .route("/layer/queue", get(queue_dialog))
        .route("/do/merge", post(merge))
        .route("/do/request", post(request))
        .route("/do/revert", post(revert))
        .route("/do/queue", post(add_to_queue))
        .route("/do/unqueue", post(unqueue))
        .route("/do/stop", post(stop))
        .route("/do/request-refresh", post(refresh_request))
        .route("/do/request-fix", post(fix_request))
}

type Who = Extension<Browser>;

/// What the board can do with the branches of the cards.
pub(crate) struct Branches {
    review: HashMap<i64, CardBranch>,
    /// `PR` or `MR` for each project that merges on its git server.
    servers: HashMap<String, &'static str>,
    pub requests: HashMap<RequestOf, CardRequest>,
}

impl Branches {
    pub(crate) fn read(svc: &Service) -> Self {
        Self {
            review: svc.review_branches().or_log("read.review_branches").unwrap_or_default(),
            servers: svc.request_projects().or_log("read.request_projects").unwrap_or_default(),
            requests: svc.requests().or_log("read.requests").unwrap_or_default(),
        }
    }

    /// The label of "Approve" for a card.
    pub(crate) fn approve(&self, t: &Task) -> String {
        let server = self.servers.get(&t.project).copied();
        marks::approve_label(self.review.contains_key(&t.id), server, self.requests.get(&RequestOf::Card(t.id)))
    }

    /// `true` when the card can go in the merge queue.
    pub(crate) fn can_queue(&self, t: &Task) -> bool {
        self.review.contains_key(&t.id) && !self.servers.contains_key(&t.project)
    }
}

/// The dialog that approves a card with a branch. `None`: the card has no branch.
pub(crate) fn approval(svc: &Service, t: &Task) -> Result<Option<String>, Error> {
    if !svc.review_branches()?.contains_key(&t.id) {
        return Ok(None);
    }
    let path = if svc.request_projects()?.contains_key(&t.project) { "/layer/request" } else { "/layer/merge" };
    Ok(Some(address::with(path, &[("card", &t.reference)])))
}

/// A card or a plan, with the branch that the human selected as the target.
#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct Of {
    card: String,
    plan: Option<i64>,
    target: String,
}

impl Of {
    /// The values of each write of the dialog.
    fn values(&self) -> Value {
        match self.plan {
            Some(id) => json!({ "plan": id }),
            None => json!({ "card": self.card }),
        }
    }

    /// The address of the dialog `path`.
    fn address(&self, path: &str) -> String {
        match self.plan {
            Some(id) => address::with(path, &[("plan", &id.to_string())]),
            None => address::with(path, &[("card", &self.card)]),
        }
    }

    fn merge(&self, svc: &Service) -> Result<MergeStart, Error> {
        match self.plan {
            Some(id) => MergeStart::plan(svc, id),
            None => MergeStart::card(svc, &self.card)?
                .ok_or_else(|| Error::Invalid(format!("{} has no branch in Review now.", self.card))),
        }
    }

    fn request(&self, svc: &Service) -> Result<RequestDraft, Error> {
        let of = match self.plan {
            Some(id) => RequestOf::Plan(id),
            None => RequestOf::Card(svc.task(&self.card)?.id),
        };
        RequestDraft::new(svc, of)
    }

    fn revert(&self, svc: &Service) -> Result<RevertStart, Error> {
        match self.plan {
            Some(id) => RevertStart::plan(svc, id),
            None => RevertStart::card(svc, &self.card),
        }
    }
}

// ---- The shared parts of the dialogs

fn summary_box(summary: &Summary) -> Html {
    html! { div.state { @for line in &summary.lines { (summary_line(line)) } } }
}

fn summary_line(line: &Line) -> Html {
    let state = |mark, text: Html| html! { p.line { (colored(mark)) span { (text) } } };
    match line {
        Line::State(mark, text) => {
            let mark = match mark {
                Mark::Wait => ("clock", None),
                Mark::Good => ("circle-check", Some(palette::GREEN)),
                Mark::Bad => ("triangle-alert", Some(palette::DANGER)),
                Mark::Warning => ("triangle-alert", Some(palette::ORANGE)),
                Mark::OtherCard { real } => ("git-compare", real.then_some(palette::ORANGE)),
            };
            state(mark, html! { (text) })
        }
        // The script counts the seconds.
        Line::Working(text, secs) => state(("clock", None), html! { (text) " " span data-seconds { (secs) } " s" }),
        Line::File(text) => html! { p.detail.file { (text) } },
        Line::Detail(text) => html! { p.detail { (text) } },
        Line::Next(text) => html! { p.detail.next { (text) } },
        Line::Output(text) => html! { pre.output { (text) } },
    }
}

/// A dialog that sends `path`.
struct Dialog<'a> {
    title: &'a str,
    path: &'a str,
    /// The browser reads the dialog again from this address after a change of the board.
    live: Option<String>,
    /// The work of the dialog. Its end closes the dialog.
    job: &'a str,
    /// The work did not end. The browser waits for its message.
    busy: bool,
    values: Value,
}

impl Dialog<'_> {
    fn html(&self, body: &Html, buttons: &Html) -> Html {
        html! {
            dialog.dialog.small.git data-modal aria-label=(self.title) data-live=[self.live.as_deref()] data-job=(self.job)
                data-busy[self.busy] {
                form data-post=(self.path) data-values=(self.values.to_string()) {
                    // "Enter" in a field uses the first button. This one does nothing.
                    button hidden disabled {}
                    header { h2.name { (self.title) } (close_button()) }
                    div.scroll.fields { (body) }
                    footer { (buttons) }
                }
            }
        }
    }
}

/// The branch and its target. `fixed`: the human cannot select the target now.
fn branches(branch: &Html, targets: &[String], target: &str, fixed: bool) -> Html {
    html! {
        div.line.branches {
            (branch) (icon("arrow-right"))
            @if fixed {
                span.mono { (target) }
                input type="hidden" name="target" value=(target);
            } @else {
                select.mono name="target" aria-label="Target branch" {
                    @for name in targets { option value=(name) selected[name == target] { (name) } }
                }
            }
        }
    }
}

fn kinds(selected: MergeKind, explain: bool) -> Html {
    html! {
        div.field {
            span.label-text { "Type" }
            div.kinds role="radiogroup" aria-label="Type" {
                @for (kind, label, text) in KINDS {
                    label.button {
                        input.hidden-input type="radio" name="kind" value=(kind.as_str()) checked[kind == selected];
                        (label)
                    }
                    @if explain { p.muted.explain { (text) } }
                }
            }
        }
    }
}

fn check_box(name: &str, label: &str, on: bool) -> Html {
    html! { label.check { input type="checkbox" name=(name) value="true" checked[on]; (label) } }
}

fn cancel(busy: bool) -> Html {
    html! { button.button type="button" data-close { @if busy { "Close" } @else { "Cancel" } } }
}

fn stop_button(key: &str) -> Html {
    html! {
        button.button type="button" data-stay data-post="/do/stop" data-values=(json!({ "job": key }).to_string()) {
            "Stop the check"
        }
    }
}

fn kind_of(name: &str) -> Result<MergeKind, Error> {
    let kind = KINDS.iter().map(|(kind, ..)| *kind).find(|kind| kind.as_str() == name);
    kind.ok_or_else(|| Error::Invalid(format!("{name} is not a type of a merge.")))
}

/// The target that the human selected, else the first one.
fn select(targets: &[String], wanted: &str, first: &str) -> String {
    targets.iter().find(|name| *name == wanted).map_or(first, String::as_str).to_string()
}

/// The texts that the human typed belong to this code. A new commit starts with new texts.
fn draft(field: &str, name: &str, preview: Option<&Preview>) -> String {
    format!("{field}:{name}:{}", preview.map_or("", |p| &p.branch_commit))
}

// ---- Merge (P-34, P-73)

fn merge_key(start: &MergeStart) -> String {
    format!("merge {}", start.reference)
}

fn preview(svc: &Service, start: &MergeStart, target: &str) -> Result<Preview, Error> {
    start.allowed(svc)?;
    start.preview(target)
}

async fn merge_dialog(State(app): Shared, Extension(who): Who, Query(of): Query<Of>) -> Response {
    let own = app.clone();
    page(app, who, move |svc, _| {
        let start = of.merge(svc)?;
        let key = merge_key(&start);
        let job = own.jobs.busy(&key);
        let targets = start.targets();
        let target = job.as_ref().map_or_else(|| select(&targets.all, &of.target, &targets.first), |j| j.target.clone());
        let preview = preview(svc, &start, &target).map_err(|e| e.to_string());
        let failed = preview.as_ref().ok().and_then(|p| own.jobs.failure(&key, &target, p));
        let busy = job.is_some();
        let state = start.summary(&MergeState {
            targets: &targets,
            target: &target,
            preview: Some(&preview),
            failed: failed.as_ref(),
            busy: job.as_ref().map(|j| j.secs()),
            conflicts: &[],
        });
        let is_plan = matches!(start.of, MergeOf::Plan(_));
        let fix = !busy && (state.conflict || failed.is_some());
        let body = html! {
            h3 { (start.reference) " " (start.title) }
            (branches(&html! { span.mono { (start.card.branch) } }, &targets.all, &target, busy))
            (summary_box(&state))
            @if let Some(text) = targets.other_base(&target) { (summary_line(&Line::State(Mark::Warning, text))) }
            fieldset.fields disabled[busy] {
                (kinds(start.prefs.kind, true))
                label.field {
                    span.label-text { "Commit message" }
                    input name="message" value=(start.message) required autocomplete="off"
                        data-draft=(draft("merge", &start.reference, preview.as_ref().ok()));
                }
                (check_box("delete_branch", "Delete the branch", true))
            }
            // The human approves this code, and not a newer one.
            @if let Ok(p) = &preview { input type="hidden" name="commit" value=(p.branch_commit); }
        };
        let buttons = html! {
            @if !is_plan && failed.is_none() && !busy {
                button.button.quiet.first type="button" data-post="/do/approve"
                    data-values=(json!({ "card": start.reference, "no_merge": true }).to_string()) { "Approve without merge" }
            }
            (cancel(busy))
            @if busy && start.checks { (stop_button(&key)) }
            @if failed.is_some() { button.button name="action" value="force" { "Merge anyway" } }
            @if !is_plan && !fix && !busy {
                button.button name="action" value="queue" disabled[!state.ready]
                    title="Kartaro merges it after the cards before it" { "Add to queue" }
            }
            @if fix {
                button.button.primary name="action" value="fix" formnovalidate { "Ask the agent to fix" }
            } @else {
                button.button.primary name="action" value="merge" disabled[busy || !state.ready] {
                    (icon("git-merge"))
                    @if busy && start.checks { "Checking…" } @else if busy { "Merging…" }
                    @else if is_plan { "Merge plan" } @else { "Approve and merge" }
                }
            }
        };
        let title = if is_plan { "Merge the plan" } else { "Approve and merge" };
        let live = Some(of.address("/layer/merge"));
        Ok(Dialog { title, path: "/do/merge", live, job: &key, busy, values: of.values() }.html(&body, &buttons))
    })
    .await
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct MergeForm {
    card: String,
    plan: Option<i64>,
    target: String,
    kind: String,
    message: String,
    delete_branch: bool,
    /// The commit of the branch that the human saw.
    commit: String,
    /// `merge`, `force` (after a failed check), `queue` or `fix`.
    action: String,
}

async fn merge(State(app): Shared, Extension(who): Who, Form(form): Form<MergeForm>) -> Response {
    answer(move || {
        let of = Of { card: form.card.clone(), plan: form.plan, ..Default::default() };
        let start = app.pool.read(|svc| of.merge(svc))?;
        match form.action.as_str() {
            "merge" | "force" => run_merge(&app, &who, start, form),
            "queue" => change(&app, &who, |h| {
                let order = MergeOrder {
                    target: form.target.clone(),
                    kind: kind_of(&form.kind)?,
                    message: form.message.clone(),
                    delete_branch: form.delete_branch,
                    branch_commit: form.commit.clone(),
                };
                h.svc.queue_merge(&Actor::Human, &start.reference, &order)?;
                Ok(Reply::toast(format!("Added {} to the merge queue", start.reference)))
            }),
            "fix" => fix_merge(&app, &who, &start, &form.target),
            other => Err(Error::Invalid(format!("{other} is not an action of a merge."))),
        }
    })
    .await
}

/// The page can be older than the branch. The human approves only the code that the page had.
fn same_code(name: &str, preview: &Preview, seen: &str) -> Result<(), Error> {
    if preview.branch_commit != seen {
        return Err(Error::Invalid(format!("The branch of {name} has other commits now. Read them, then try again.")));
    }
    Ok(())
}

fn run_merge(app: &Arc<App>, who: &Browser, start: MergeStart, form: MergeForm) -> Result<Reply, Error> {
    let kind = kind_of(&form.kind)?;
    let choice =
        MergeChoice { target: form.target.clone(), kind, message: form.message, force: form.action == "force" };
    let before = start.preview(&form.target)?;
    same_code(&start.reference, &before, &form.commit)?;
    let request = app.pool.read(|svc| start.request(svc, &app.home, choice))?;
    let key = merge_key(&start);
    let (own, delete) = (key.clone(), form.delete_branch);
    jobs::start(app, who, key, &form.target, move |app, stop| {
        let name = &start.reference;
        let merged = match start.run(&request, app.pool.db(), stop)? {
            Outcome::Merged(merged) => merged,
            Outcome::Stopped => return Ok(Reply::toast(format!("Stopped the check. {name} did not merge."))),
            Outcome::Failed(outcome) => {
                let failed = Some(format!("{name} did not merge: {}", outcome.summary()));
                app.jobs.fail(&own, &request.target, &before, outcome);
                return Ok(Reply { failed, ..Default::default() });
            }
        };
        let card = matches!(start.of, MergeOf::Card(_)).then(|| name.clone());
        app.pool.write(|svc| {
            let left = card.as_ref().and_then(|card| reviewed(svc, std::slice::from_ref(card), Status::Done));
            start.finish(svc, &merged, delete)?;
            let celebrate = celebrates(svc, &app.home, left)?;
            let toast = Some(format!("Merged {name} into {}", merged.target));
            Ok(Reply { toast, celebrate, done: true, close: card, ..Default::default() })
        })
    })
}

/// Sends the conflict or the failed check to the agent: the card goes back to Todo, and a plan gets a new card.
fn fix_merge(app: &App, who: &Browser, start: &MergeStart, target: &str) -> Result<Reply, Error> {
    let preview = app.pool.read(|svc| preview(svc, start, target))?;
    let failed = app.jobs.failure(&merge_key(start), target, &preview);
    if failed.is_none() && preview.conflicts.is_empty() {
        return Err(Error::Invalid(format!("{} has no problem to fix now.", start.reference)));
    }
    let problem = start.problem(target, failed.as_ref(), &preview.conflicts);
    change(app, who, |h| match start.of {
        MergeOf::Plan(id) => Ok(Reply::toast(format!("Created {}", fix_plan(h.svc, id, target, &problem)?.reference))),
        MergeOf::Card(_) => {
            let left = reviewed(h.svc, std::slice::from_ref(&start.reference), Status::Todo);
            let up = TaskUpdate { status: Some(Status::Todo), comment: Some(problem), ..Default::default() };
            h.edit().change_status(&start.reference, up)?;
            Ok(Reply { celebrate: celebrates(h.svc, &app.home, left)?, ..Default::default() })
        }
    })
}

#[derive(Deserialize)]
struct Stop {
    job: String,
}

async fn stop(State(app): Shared, Form(form): Form<Stop>) -> Response {
    answer(move || {
        if !app.jobs.stop(&form.job) {
            return Err(Error::Invalid("The work ended already.".into()));
        }
        Ok(Reply { stay: true, ..Default::default() })
    })
    .await
}

// ---- Pull requests and merge requests (P-92)

async fn request_dialog(State(app): Shared, Extension(who): Who, Query(of): Query<Of>) -> Response {
    let own = app.clone();
    page(app, who, move |svc, _| {
        let draft_of = of.request(svc)?;
        let key = format!("request {}", draft_of.reference);
        let job = own.jobs.busy(&key);
        let details = draft_of.details();
        let settings = &draft_of.start.settings;
        let is_new = draft_of.start.open.is_none();
        let target = match &job {
            Some(job) => job.target.clone(),
            None if is_new => select(&details.targets, &of.target, &details.target),
            None => details.target.clone(),
        };
        let preview = draft_of.preview(&target).map_err(|e| e.to_string());
        let failed = preview.as_ref().ok().and_then(|p| own.jobs.failure(&key, &target, p));
        let default_branch = details.default_branch.as_deref();
        let state = draft_of.summary(&target, default_branch, Some(&preview), failed.as_ref());
        let busy = job.is_some();
        let name = |field: &str| draft(field, &draft_of.reference, preview.as_ref().ok());
        let body = html! {
            (branches(&html! { span.mono { (draft_of.start.branch) } }, &details.targets, &target, busy || !is_new))
            (summary_box(&state))
            @if is_new {
                fieldset.fields disabled[busy] {
                    label.field {
                        span.label-text { "Title" }
                        input name="title" value=(draft_of.start.title) required autocomplete="off"
                            data-draft=(name("request-title"));
                    }
                    label.field {
                        span.label-text { "Text" }
                        textarea name="body" rows="6" data-draft=(name("request-text")) { (details.body) }
                    }
                    div.line {
                        (check_box("draft", "Draft", settings.draft))
                        // On GitHub, the person who merges selects it.
                        @if settings.kind == Some(ForgeKind::GitLab) {
                            (check_box("squash", "Squash the commits", settings.squash))
                        }
                    }
                }
            }
            @if let Ok(p) = &preview { input type="hidden" name="commit" value=(p.branch_commit); }
            p.muted.small { (draft_of.note()) }
        };
        let buttons = html! {
            (cancel(busy))
            @if busy { (stop_button(&key)) }
            @if failed.is_some() { button.button name="action" value="force" { "Push anyway" } }
            button.button.primary name="action" value="send" disabled[busy || !state.ready] {
                (icon("git-pull-request")) @if busy { "Working…" } @else { (draft_of.action()) }
            }
        };
        let (title, live) = (draft_of.heading(), Some(of.address("/layer/request")));
        let dialog = Dialog { title: &title, path: "/do/request", live, job: &key, busy, values: of.values() };
        Ok(dialog.html(&body, &buttons))
    })
    .await
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RequestForm {
    card: String,
    plan: Option<i64>,
    target: String,
    title: String,
    body: String,
    draft: bool,
    squash: bool,
    /// The commit of the branch that the human saw.
    commit: String,
    /// `send`, or `force` after a failed check.
    action: String,
}

async fn request(State(app): Shared, Extension(who): Who, Form(form): Form<RequestForm>) -> Response {
    answer(move || {
        let of = Of { card: form.card, plan: form.plan, ..Default::default() };
        let start = app.pool.read(|svc| of.request(svc))?;
        // The dialog of a request that is open has no fields.
        let choice = match &start.start.open {
            Some(open) => RequestChoice {
                target: open.target.clone(),
                title: start.start.title.clone(),
                body: String::new(),
                draft: false,
                squash: open.squash,
                force: form.action == "force",
            },
            None => RequestChoice {
                target: form.target,
                title: form.title,
                body: form.body,
                draft: form.draft,
                squash: form.squash,
                force: form.action == "force",
            },
        };
        let (target, squash) = (choice.target.clone(), choice.squash);
        let before = start.preview(&target)?;
        same_code(&start.reference, &before, &form.commit)?;
        let order = app.pool.read(|svc| start.order(svc, &app.home, choice))?;
        let key = format!("request {}", start.reference);
        let own = key.clone();
        jobs::start(&app, &who, key, &target.clone(), move |app, stop| {
            let name = &start.reference;
            match order.run(|settings| (app.computer.client)(settings), stop)? {
                Sent::Opened(opened) => {
                    app.pool.write(|svc| svc.save_request(&Actor::Human, start.of, &target, squash, &opened))?;
                    let toast = Some(format!("{name} is on the server: {}", opened.url));
                    Ok(Reply { toast, done: true, ..Default::default() })
                }
                Sent::Failed(outcome) => {
                    let failed = Some(format!("{name} was not pushed: {}", outcome.summary()));
                    app.jobs.fail(&own, &target, &before, outcome);
                    Ok(Reply { failed, ..Default::default() })
                }
                Sent::Stopped => Ok(Reply::toast(format!("Stopped the check. {name} was not pushed."))),
            }
        })
    })
    .await
}

#[derive(Deserialize)]
struct OneRequest {
    id: i64,
}

fn find_request(svc: &Service, id: i64) -> Result<CardRequest, Error> {
    let found = svc.requests()?.into_values().find(|q| q.id == id);
    found.ok_or_else(|| Error::NotFound("This request does not exist anymore.".into()))
}

/// Asks for the state of the request on the server now.
async fn refresh_request(State(app): Shared, Extension(who): Who, Form(form): Form<OneRequest>) -> Response {
    write(app, who, move |h| {
        let project = find_request(h.svc, form.id)?.project;
        h.svc.refresh_requests(&project)?;
        Ok(Reply::default())
    })
    .await
}

/// Sends the comments and the logs of the server to the agent.
async fn fix_request(State(app): Shared, Extension(who): Who, Form(form): Form<OneRequest>) -> Response {
    answer(move || {
        let q = app.pool.read(|svc| find_request(svc, form.id))?;
        let (id, name) = (q.id, q.reference.clone());
        let problems = app.pool.read(|svc| Problems::new(svc, q))?;
        jobs::start(&app, &who, format!("problems {id}"), "", move |app, _| {
            let Some(text) = problems.read(|settings| (app.computer.client)(settings))? else {
                return Ok(Reply::toast("The server has no open problem now.".into()));
            };
            app.pool.write(|svc| svc.return_request(Some(&Actor::Human), id, &text))?;
            Ok(Reply::toast(format!("Sent the problems of {name} to the agent")))
        })
    })
    .await
}

// ---- Revert (P-77, P-94)

async fn revert_dialog(State(app): Shared, Extension(who): Who, Query(of): Query<Of>) -> Response {
    let own = app.clone();
    page(app, who, move |svc, _| {
        let start = of.revert(svc)?;
        let key = format!("revert {}", start.name);
        let busy = own.jobs.busy(&key).is_some();
        let state = start.summary(Some(&start.preview().map_err(|e| e.to_string())));
        let commits = html! {
            @for commit in start.of.commits() { span.mono { (commit.chars().take(7).collect::<String>()) } }
        };
        let merges = merges(&start);
        let body = html! {
            h3 { (start.name) " " (start.title) }
            (branches(&commits, &[], start.of.target(), true))
            (summary_box(&state))
            fieldset.fields disabled[busy] {
                label.field {
                    span.label-text { "Commit message" }
                    textarea name="message" rows="3" required data-draft={ "revert:" (start.name) ":" (merges) } {
                        (start.message)
                    }
                }
                label.field {
                    span.label-text { "Reason (optional)" }
                    textarea name="reason" rows="2" placeholder="Why do you revert it?"
                        data-draft={ "revert-reason:" (start.name) ":" (merges) } {}
                }
            }
            input type="hidden" name="merges" value=(merges);
            p.muted.small { (start.note()) }
        };
        let buttons = html! {
            (cancel(busy))
            button.button.primary disabled[busy || !state.ready] { @if busy { "Reverting…" } @else { "Revert" } }
        };
        let (title, live) = (format!("Revert {}", start.name), Some(of.address("/layer/revert")));
        let dialog = Dialog { title: &title, path: "/do/revert", live, job: &key, busy, values: of.values() };
        Ok(dialog.html(&body, &buttons))
    })
    .await
}

/// The merges that the revert undoes, as text for the form.
fn merges(start: &RevertStart) -> String {
    start.of.merge_ids().iter().map(i64::to_string).collect::<Vec<_>>().join(",")
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RevertForm {
    card: String,
    plan: Option<i64>,
    message: String,
    reason: String,
    /// The merges that the human saw.
    merges: String,
}

async fn revert(State(app): Shared, Extension(who): Who, Form(form): Form<RevertForm>) -> Response {
    answer(move || {
        let of = Of { card: form.card, plan: form.plan, ..Default::default() };
        let start = app.pool.read(|svc| of.revert(svc))?;
        if merges(&start) != form.merges {
            return Err(Error::Invalid(format!("the merges of {} changed; try again", start.name)));
        }
        let key = format!("revert {}", start.name);
        let target = start.of.target().to_string();
        jobs::start(&app, &who, key, &target, move |app, _| {
            let done = start.run(&form.message)?;
            app.pool.write(|svc| start.finish(svc, &done, form.reason))?;
            let toast = Some(format!("Reverted {} in {}", start.name, done.target));
            Ok(Reply { toast, done: true, ..Default::default() })
        })
    })
    .await
}

// ---- The merge queue (P-67)

#[derive(Default, Deserialize)]
#[serde(default)]
struct Selection {
    /// The references `api#1,api#2`.
    cards: String,
    target: String,
}

async fn queue_dialog(State(app): Shared, Extension(who): Who, Query(q): Query<Selection>) -> Response {
    page(app, who, move |svc, _| {
        let mut tasks = split_list(&q.cards).iter().map(|card| svc.task(card)).collect::<Result<Vec<_>, _>>()?;
        // The cards merge in the order of the column.
        tasks.sort_by(|a, b| a.position.total_cmp(&b.position));
        let start = QueueStart::new(svc, &tasks)?;
        let start = start.ok_or_else(|| Error::Invalid("No selected card has a branch in Review.".into()))?;
        let git = start.branches();
        let target = select(&git.targets, &q.target, &git.first);
        let rows: Vec<_> = start.cards.iter().zip(&git.commits).collect();
        let orders: Vec<String> =
            rows.iter().filter_map(|(c, commit)| Some(format!("{}={}", c.reference, commit.as_ref()?))).collect();
        let body = html! {
            ul.queue {
                @for (card, commit) in &rows {
                    li.line {
                        span.muted { (card.reference) }
                        span.name { (plain_title(&card.title)) }
                        @if commit.is_none() { span.error.small { "no branch" } }
                    }
                }
            }
            @if start.left_out > 0 {
                p.muted.small { (count(start.left_out, "card")) " not in Review with a branch: left out" }
            }
            (branches(&html! { "Merge into" }, &git.targets, &target, false))
            (kinds(start.prefs.kind, false))
            (check_box("delete_branch", "Delete the branches", true))
            input type="hidden" name="orders" value=(orders.join(","));
            p.muted.small { (QUEUE_TEXT) }
        };
        let buttons = html! {
            (cancel(false))
            button.button.primary disabled[orders.is_empty()] {
                (icon("git-merge")) "Approve and merge " (count(orders.len(), "card"))
            }
        };
        let title = "Approve and add to the merge queue";
        Ok(Dialog { title, path: "/do/queue", live: None, job: "", busy: false, values: json!({}) }
            .html(&body, &buttons))
    })
    .await
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct QueueForm {
    /// Each card with the commit that the human saw: `api#1=<sha>,api#2=<sha>`.
    orders: String,
    target: String,
    kind: String,
    delete_branch: bool,
}

async fn add_to_queue(State(app): Shared, Extension(who): Who, Form(form): Form<QueueForm>) -> Response {
    write(app, who, move |h| {
        let kind = kind_of(&form.kind)?;
        let (mut added, mut left, mut error) = (0, Vec::new(), None);
        // A card with an error does not stop the others. The dialog keeps only the cards with an error.
        for order in split_list(&form.orders) {
            let (reference, commit) = order.split_once('=').unwrap_or((&order, ""));
            let result = h.svc.task(reference).and_then(|t| {
                let card = QueueCard { reference: t.reference, title: t.title, branch: String::new() };
                let order = queue::order(&card, commit.into(), &form.target, kind, form.delete_branch);
                h.svc.queue_merge(&Actor::Human, reference, &order)
            });
            match result {
                Ok(()) => added += 1,
                Err(e) => {
                    left.push(reference.to_string());
                    error = Some(e);
                }
            }
        }
        match error {
            None => Ok(Reply::toast(format!("Added {} to the merge queue", count(added, "card")))),
            Some(e) if added == 0 => Err(e),
            Some(e) => {
                let query = [("cards", left.join(",")), ("target", form.target)];
                let layer =
                    address::with("/layer/queue", &query.each_ref().map(|(name, value)| (*name, value.as_str())));
                Ok(Reply { error: Some(e.to_string()), layer: Some(layer), stay: true, ..Default::default() })
            }
        }
    })
    .await
}

#[derive(Deserialize)]
struct Card {
    card: String,
}

async fn unqueue(State(app): Shared, Extension(who): Who, Form(form): Form<Card>) -> Response {
    write(app, who, move |h| {
        h.svc.unqueue_merge(&Actor::Human, &form.card)?;
        Ok(Reply::default())
    })
    .await
}

// ---- The sections of the dialog of a card

/// The place of the card in the merge queue, and its request on the git server.
pub(crate) fn sections(svc: &Service, t: &Task, plan: Option<i64>, branches: &Branches) -> Html {
    let queue = svc.merge_queue().or_log("read.merge_queue").unwrap_or_default();
    let request = branches.requests.get(&RequestOf::Card(t.id));
    let request = request.or_else(|| plan.and_then(|id| branches.requests.get(&RequestOf::Plan(id))));
    html! {
        @if let Some(q) = queue.iter().find(|q| q.task_id == t.id) {
            @let color = if q.reason.is_empty() { palette::ACCENT } else { palette::DANGER };
            h2.section { "Merge" }
            div.line.work {
                (colored(("git-merge", Some(color))))
                span.grow { (marks::queue_text(&queue, q)) }
                button.button type="button" data-post="/do/unqueue"
                    data-values=(json!({ "card": t.reference }).to_string()) { "Remove from queue" }
            }
        }
        @if let Some(q) = request { (request_section(q)) }
    }
}

fn request_section(q: &CardRequest) -> Html {
    let kind = marks::request_kind(q);
    let values = json!({ "id": q.id }).to_string();
    html! {
        h2.section { @if kind == "MR" { "Merge request" } @else { "Pull request" } }
        div.line.work {
            (colored(("git-pull-request", marks::request_color(q))))
            span.grow {
                (kind) " " (marks::request_number(q)) " · " (q.text())
                @if !q.error.is_empty() { span.error.small { "No answer: " (q.error) } }
            }
            @if has_problem(q) {
                button.button type="button" data-post="/do/request-fix" data-values=(values)
                    title="Sends the comments and the logs of the server to the agent" { "Send to agent" }
            }
            button.button type="button" data-post="/do/request-refresh" data-values=(values) { "Refresh" }
            @if safe_link(&q.url) {
                a.button href=(q.url) target="_blank" rel="noopener noreferrer" {
                    (icon("external-link")) "Open in the browser"
                }
            }
        }
    }
}
