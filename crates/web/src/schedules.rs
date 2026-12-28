//! The page "Schedules" of a project (P-47, G-118, G-119): the list, the calendar and the dialog of a schedule. The times
//! are the local times of the server, where the schedules start.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Extension, Form, Router};
use kartaro_app::marks::Names;
use kartaro_app::schedules::{
    AGENT_NOTE, CATCH_UP, Calendar, DAYS, DELETE_NOTE, Entry, HISTORY, MODES, NOTHING, OVERLAP, View, clock,
    day_entries, new_draft, new_time, next_hour, next_starts, note, run_text, summary,
};
use kartaro_app::text::split_list;
use kartaro_app::{palette, work};
use kartaro_core::config::Config;
use kartaro_core::schedule::{
    Date, DateTime, Time, civil, from_civil, hour_start, local_date, local_hour, local_text, local_zone,
};
use kartaro_core::{
    Actor, AgentChoice, CardTemplate, Error, Member, Project, Schedule, ScheduleAction, ScheduleDraft, ScheduleRun,
    Service, Timing, age, now, parse_priority,
};
use maud::{Html, html};
use serde::Deserialize;
use serde_json::json;

use crate::actions::{Reply, write};
use crate::address::{self, Params, SCHEDULES};
use crate::agents::{button, mode_of, with_agents};
use crate::layer::{Choice, agent_fields, close_button, confirm, form_dialog};
use crate::shell::Page;
use crate::ui::{colored, icon};
use crate::{App, Browser, Shared, page, theme};

/// The most entries that a day of a month shows.
const ENTRIES: usize = 4;
/// A week opens at this hour.
const FIRST_HOUR: i8 = 8;
const FIRST_CRON: &str = "0 9 1 * *";

type Who = Extension<Browser>;
/// A schedule with its runs, newest first.
type Row = (Schedule, Vec<ScheduleRun>);

pub(crate) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/layer/schedule", get(dialog))
        .route("/layer/schedule-agent", get(agent_part))
        .route("/layer/schedule-next", get(next))
        .route("/layer/schedule-day", get(day))
        .route("/layer/schedule-delete", get(ask_delete))
        .route("/do/schedule", post(save))
        .route("/do/schedule-on", post(turn))
        .route("/do/schedule-delete", post(delete))
}

fn read(svc: &Service, key: &str) -> Result<Vec<Row>, Error> {
    svc.schedules(key)?
        .into_iter()
        .map(|s| Ok((svc.schedule_runs(s.id)?, s)))
        .map(|r| r.map(|(runs, s)| (s, runs)))
        .collect()
}

/// The value of `tab` for a view.
fn tab(view: View) -> &'static str {
    match view {
        View::List => "",
        View::Month => "month",
        View::Week => "week",
    }
}

fn new_address(project: &str, at: Option<i64>) -> String {
    let at = at.map(|at| at.to_string());
    let at = at.as_deref().map(|at| ("at", at));
    address::with("/layer/schedule", &[("project", project)].into_iter().chain(at).collect::<Vec<_>>())
}

fn edit_address(project: &str, id: i64) -> String {
    address::with("/layer/schedule", &[("project", project), ("id", &id.to_string())])
}

// ---- The page

pub(crate) fn content(page: &Page, members: &[Member]) -> Result<Html, Error> {
    let project = page.project.as_ref().ok_or_else(|| Error::NotFound("project".into()))?;
    let names = Names { config: page.config, members };
    let list = read(page.svc, &project.key)?;
    let view = View::ALL.map(|(view, _)| view).into_iter().find(|v| tab(*v) == page.params.tab).unwrap_or_default();
    let today = local_date(page.now, &local_zone());
    let anchor = page.params.day.parse().unwrap_or(today);
    let calendar = Calendar::new(&list, view, anchor);
    let go = |view: View, day: String| page.href(&Params { tab: tab(view).into(), day, ..Params::view(SCHEDULES) });
    let new = html! {
        button.button.primary type="button" data-layer=(new_address(&project.key, None)) { (icon("plus")) "New schedule" }
    };
    let content = match view {
        View::List if list.is_empty() => {
            return Ok(html! { div.nothing {
                (icon("calendar")) strong { (NOTHING.0) } p.muted { (NOTHING.1) } (new)
            } });
        }
        View::List => html! {
            div.feed.wide {
                ul.cards { @for (s, runs) in &list { (row(page, project, &names, s, runs)) } }
                p.muted.small { (note(project.paused)) }
            }
        },
        View::Month => month(page.now, &project.key, &names, &calendar),
        View::Week => week(page.now, &project.key, &names, &calendar),
    };
    Ok(html! {
        div.plans {
            div.plans-top {
                nav.segments aria-label="View" {
                    @for (v, label) in View::ALL {
                        a.segment href=(go(v, page.params.day.clone())) aria-current=[(v == view).then_some("true")] { (label) }
                    }
                }
                @if view != View::List {
                    a.icon-button href=(go(view, view.moved(anchor, -1).to_string())) title="Earlier" { (icon("chevron-left")) }
                    a.button.quiet href=(go(view, String::new())) { "Today" }
                    a.icon-button href=(go(view, view.moved(anchor, 1).to_string())) title="Later" { (icon("chevron-right")) }
                    strong { (calendar.title(view)) }
                }
                span.space {}
                (new)
            }
            (content)
            @if view != View::List { p.muted.small.pad { (note(project.paused)) } }
        }
    })
}

fn row(page: &Page, project: &Project, names: &Names, s: &Schedule, runs: &[ScheduleRun]) -> Html {
    let tz = local_zone();
    let open = page.params.open_rows().any(|id| id == s.id);
    let id = |more: serde_json::Value| {
        let mut values = json!({ "id": s.id });
        if let (Some(values), Some(more)) = (values.as_object_mut(), more.as_object()) {
            values.extend(more.clone());
        }
        values.to_string()
    };
    html! {
        li.row.schedule id={ "schedule-" (s.id) } {
            div.about.off[!s.enabled] { h3 { span.name { (s.draft.name) } } p.muted.small { (summary(s, names, &tz)) } }
            button.button.quiet type="button" data-post="/do/run" data-values=(id(json!({ "what": "schedule" }))) { "Run now" }
            button.button type="button" data-layer=(edit_address(&project.key, s.id)) { "Edit" }
            button.switch type="button" role="switch" aria-checked=(s.enabled) title=(if s.enabled { "Turn off" } else { "Turn on" })
                data-post="/do/schedule-on" data-values=(id(json!({ "on": !s.enabled }))) {}
            @if let Some(run) = runs.first() {
                div.line.muted.small.last-run {
                    (colored(work::schedule_icon(run.state))) span.name { (run_text(run)) }
                    span { (age(run.created_at, page.now)) " ago" }
                    span.space {}
                    a.button.quiet href=(page.href(&page.params.with_open(s.id))) aria-expanded=(open) {
                        (if open { "Hide history" } else { "History" })
                    }
                }
            }
            @if open {
                ul.history {
                    @for (i, run) in runs.iter().take(HISTORY).enumerate() {
                        li {
                            (colored(work::schedule_icon(run.state)))
                            span.muted { (local_text(run.created_at, &tz)) }
                            span.name { (run_text(run)) }
                            @if let Some(r) = &run.reference { a.button.quiet href=(page.card(r)) { "Open" } }
                            @for action in work::schedule_actions(run, i == 0) { (button(page.svc, &action, &project.key)) }
                        }
                    }
                }
            }
        }
    }
}

// ---- The calendar

/// The starts of a schedule in a day or an hour. A click opens the schedule.
fn entry(project: &str, names: &Names, e: &Entry) -> Html {
    let (text, tip) = e.texts(names);
    html! {
        button.entry.past[e.state.is_some()].(theme::class(Some(palette::tag_color(&e.name)))) type="button" title=(tip)
            data-layer=(edit_address(project, e.schedule)) {
            @if let Some(state) = e.state { (colored(work::schedule_icon(state))) }
            span.name { (text) }
        }
    }
}

fn number(day: Date, today: Date) -> Html {
    html! { span.date aria-current=[(day == today).then_some("date")] { (day.day()) } }
}

fn month(now: i64, project: &str, names: &Names, calendar: &Calendar) -> Html {
    let today = local_date(now, &local_zone());
    let month = calendar.days.get(6).map(|d| d.month());
    html! {
        div.calendar.month {
            @for d in calendar.days.iter().take(7) { span.weekday { (d.strftime("%a").to_string()) } }
            @for (day, entries) in calendar.days.iter().zip(&calendar.slots) {
                @let shown = if entries.len() > ENTRIES { ENTRIES - 1 } else { entries.len() };
                @let all = address::with("/layer/schedule-day", &[("project", project), ("day", &day.to_string())]);
                div.day data-other[Some(day.month()) != month] {
                    (new_button(project, new_time(*day, now), &day.strftime("%B %-d").to_string()))
                    // A phone has no room for the names: a touch opens the day.
                    @if !entries.is_empty() { button.new.all-day type="button" data-layer=(all) aria-label={ "The starts of " (day) } {} }
                    (number(*day, today))
                    @for e in &entries[..shown] { (entry(project, names, e)) }
                    @if entries.len() > shown {
                        button.entry.more type="button" data-layer=(all) { span { "+" (entries.len() - shown) } }
                    }
                }
            }
        }
    }
}

fn new_button(project: &str, at: Option<i64>, when: &str) -> Html {
    html! {
        @if at.is_some() {
            button.new type="button" tabindex="-1" data-layer=(new_address(project, at)) aria-label={ "New schedule on " (when) } {}
        }
    }
}

fn week(now: i64, project: &str, names: &Names, calendar: &Calendar) -> Html {
    let tz = local_zone();
    let (today, this_hour) = (local_date(now, &tz), local_hour(now, &tz));
    html! {
        div.calendar.week {
            span.weekday {}
            @for d in &calendar.days { span.weekday { (d.strftime("%a").to_string()) (number(*d, today)) } }
            @for hour in 0..24_i8 {
                span.hour data-first[hour == FIRST_HOUR] { (format!("{hour:02}:00")) }
                @for (d, day) in calendar.days.iter().enumerate() {
                    @let start = hour_start(*day, hour, &tz);
                    div.day {
                        (new_button(project, (start > now).then_some(start), &local_text(start, &tz)))
                        @if *day == today && hour == this_hour {
                            @let y = format!("{:.1}%", (now - start) as f32 / 36.);
                            svg aria-hidden="true" { line x1="0" x2="100%" y1=(y) y2=(y) {} }
                        }
                        @for e in calendar.slots.get(d * 24 + usize::from(hour.unsigned_abs())).into_iter().flatten() {
                            (entry(project, names, e))
                        }
                    }
                }
            }
        }
    }
}

#[derive(Deserialize)]
struct Day {
    project: String,
    day: String,
}

/// All the starts of a day.
async fn day(State(app): Shared, Extension(who): Who, Query(q): Query<Day>) -> Response {
    page(app, who, move |svc, config| {
        let day: Date = q.day.parse().map_err(|_| Error::Invalid(format!("'{}' is not a day", q.day)))?;
        let members = svc.all_members()?;
        let names = Names { config, members: &members };
        let title = day.strftime("%A, %B %-d").to_string();
        Ok(html! {
            dialog.dialog.small data-modal aria-label=(title) {
                header { h2.name { (title) } (close_button()) }
                div.scroll {
                    ul.day-list {
                        @for e in day_entries(&read(svc, &q.project)?, day) {
                            li { small.muted { (clock(e.at)) } (entry(&q.project, &names, &e)) small.muted { (e.result()) } }
                        }
                    }
                }
                @if let Some(at) = new_time(day, now()) {
                    footer { button.button type="button" data-layer=(new_address(&q.project, Some(at))) { (icon("plus")) "New schedule" } }
                }
            }
        })
    })
    .await
}

// ---- The dialog of a schedule

#[derive(Deserialize)]
struct Shown {
    project: String,
    /// 0 = a new schedule.
    #[serde(default)]
    id: i64,
    /// A new schedule starts one time, at this time.
    at: Option<i64>,
    /// The new value of the field "Agent".
    agent: Option<String>,
}

fn find(svc: &Service, project: &str, id: i64) -> Result<Option<Schedule>, Error> {
    if id == 0 {
        return Ok(None);
    }
    let found = svc.schedules(project)?.into_iter().find(|s| s.id == id);
    found.map(Some).ok_or_else(|| Error::NotFound(format!("schedule {id}")))
}

/// The choice of one of `options`: a value, its label.
fn choices<'a>(name: &str, label: &str, options: impl IntoIterator<Item = (&'a str, &'a str)>, selected: &str) -> Html {
    html! {
        div.choices role="radiogroup" aria-label=(label) {
            @for (value, label) in options {
                label { input type="radio" name=(name) value=(value) checked[value == selected]; (label) }
            }
        }
    }
}

fn agent_of(svc: &Service, config: &Config, project: &str, id: i64, choice: &AgentChoice) -> Result<Html, Error> {
    let reload = address::with("/layer/schedule-agent", &[("project", project), ("id", &id.to_string())]);
    agent_fields(svc, config, project, true, choice, &reload, Some("Default"))
}

/// The fields of another agent.
async fn agent_part(State(app): Shared, Extension(who): Who, Query(q): Query<Shown>) -> Response {
    page(app, who, move |svc, config| {
        let saved = find(svc, &q.project, q.id)?.map(|s| s.draft.action.choice().clone()).unwrap_or_default();
        let choice = Choice::read(&q.agent.unwrap_or_default(), &saved);
        agent_of(svc, &with_agents(config), &q.project, q.id, &choice)
    })
    .await
}

async fn dialog(State(app): Shared, Extension(who): Who, Query(q): Query<Shown>) -> Response {
    page(app, who, move |svc, config| {
        let project = svc.project(&q.project)?;
        let old = find(svc, &q.project, q.id)?;
        let is_new = old.is_none();
        let draft = old.map_or_else(|| new_draft(q.at), |s| s.draft);
        let (card, prompt, mode) = match &draft.action {
            ScheduleAction::Card(card) => (card.clone(), String::new(), None),
            ScheduleAction::Agent { prompt, mode, .. } => (CardTemplate::default(), prompt.clone(), *mode),
        };
        let runs_agent = matches!(draft.action, ScheduleAction::Agent { .. });
        // The text of a new schedule stays when the human closes the dialog.
        let key = |field: &str| is_new.then(|| format!("schedule:{}:{field}", project.key));
        let text = |name: &str, label: &str, value: &str, hint: &str| {
            html! {
                label for={ "schedule-" (name) } { (label) }
                input id={ "schedule-" (name) } name=(name) value=(value) placeholder=(hint) autocomplete="off" data-draft=[key(name)];
            }
        };
        let area = |name: &str, label: &str, value: &str, hint: &str| {
            html! {
                label for={ "schedule-" (name) } { (label) }
                textarea id={ "schedule-" (name) } name=(name) rows="4" placeholder=(hint) data-draft=[key(name)] { (value) }
            }
        };
        let priority = card.priority.map(|p| format!("P{p}")).unwrap_or_default();
        let choice = draft.action.choice();
        let body = html! {
            input type="hidden" name="project" value=(project.key);
            input type="hidden" name="id" value=(q.id);
            (text("name", "Name", &draft.name, "A name for the schedule"))
            label { "Action" }
            (choices("action", "Action", [("card", "Create a card"), ("agent", "Run an agent")], if runs_agent { "agent" } else { "card" }))
            div.for-card {
                (text("title", "Title", &card.title, "Update the dependencies"))
                (area("description", "Description", &card.description, "What must the card do?"))
                (text("tags", "Tags", &card.tags.join(", "), "deps, chore"))
                label for="schedule-priority" { "Priority" }
                select #schedule-priority name="priority" {
                    option value="" { "None" }
                    @for p in ["P0", "P1", "P2", "P3"] { option value=(p) selected[p == priority] { (p) } }
                }
                label { "Column" }
                (choices("column", "Column", [("todo", "Todo"), ("backlog", "Backlog")], if card.backlog { "backlog" } else { "todo" }))
            }
            div.for-agent {
                (area("prompt", "Prompt", &prompt, "What must the agent do?"))
                label { "Works in" }
                (choices("mode", "Works in", MODES.map(|(label, mode)| (mode.map_or("", |m| m.as_str()), label)), mode.map_or("", |m| m.as_str())))
                p.muted.small { (AGENT_NOTE) }
            }
            div.fields data-part { (agent_of(svc, &with_agents(config), &project.key, q.id, choice)?) }
            p.muted.small.for-card { "Default: the workflow selects the agent of the card." }
            p.muted.small.for-agent { "Default: the default agent of the settings." }
            (time_fields(&draft.timing))
            label.check { input type="checkbox" name="catch_up" value="true" checked[draft.catch_up]; (CATCH_UP) }
            label.check { input type="checkbox" name="overlap" value="true" checked[draft.overlap]; (OVERLAP) }
        };
        let delete = address::with("/layer/schedule-delete", &[("project", &project.key), ("id", &q.id.to_string())]);
        let buttons = html! {
            @if !is_new { button.button.quiet.first type="button" data-layer=(delete) { "Delete" } }
            button.button.primary { "Save" }
        };
        let title = format!("{}: {}", if is_new { "New schedule" } else { "Schedule" }, project.name);
        Ok(form_dialog(&title, "/do/schedule", &body, &buttons))
    })
    .await
}

/// The time of a schedule. The other kinds of time start with useful values.
fn time_fields(timing: &Timing) -> Html {
    let (tz, hour) = (local_zone(), next_hour(now(), &local_zone()));
    let field = |at: i64| civil(at, &tz).strftime("%Y-%m-%dT%H:%M").to_string();
    let (mut at, mut from, mut hours) = (field(hour), field(hour), "24".to_string());
    let (mut days, mut time, mut cron) = (vec![1, 2, 3, 4, 5], "09:00".to_string(), FIRST_CRON.to_string());
    let when = match timing {
        Timing::Once(start) => {
            at = field(*start);
            "once"
        }
        Timing::Weekly { days: own, hour, minute } => {
            (days, time) = (own.clone(), format!("{hour:02}:{minute:02}"));
            "weekly"
        }
        Timing::Every { hours: own, start } => {
            (hours, from) = (own.to_string(), field(*start));
            "every"
        }
        Timing::Cron(text) => {
            cron.clone_from(text);
            "cron"
        }
    };
    let kinds = [("weekly", "Days"), ("every", "Interval"), ("once", "One time"), ("cron", "Cron")];
    html! {
        fieldset data-asks="/layer/schedule-next" {
            legend { "Time" }
            (choices("when", "Time", kinds, when))
            div.when.weekly {
                div.choices role="group" aria-label="Days" {
                    @for (day, label) in DAYS {
                        label { input type="checkbox" name={ "day" (day) } value="true" checked[days.contains(&day)]; (label) }
                    }
                }
                label { "at " input type="time" name="time" value=(time); }
            }
            div.when.every {
                label { "Every " input type="number" name="hours" min="1" max="8760" value=(hours); }
                label { "hours, from " input type="datetime-local" name="from" value=(from); }
            }
            div.when.once { label { "At " input type="datetime-local" name="at" value=(at); } }
            div.when.cron {
                input name="cron" value=(cron) aria-label="Cron" autocomplete="off" spellcheck="false";
                span.muted.small { "minute hour day month weekday" }
            }
            output { (next_starts(timing, now(), &tz).unwrap_or_default()) }
        }
    }
}

type Fields = HashMap<String, String>;

fn text<'a>(f: &'a Fields, name: &str) -> &'a str {
    f.get(name).map_or("", |text| text.trim())
}

/// The time from the fields of `time_fields`.
fn timing(f: &Fields) -> Result<Timing, Error> {
    let at = |name: &str| {
        let at: DateTime = text(f, name).parse().map_err(|_| Error::Invalid("select a date".into()))?;
        from_civil(at, &local_zone())
    };
    Ok(match text(f, "when") {
        "once" => Timing::Once(at("at")?),
        "every" => {
            let hours = text(f, "hours").parse();
            let hours = hours.map_err(|_| Error::Invalid("the interval must be 1 to 8760 hours".into()))?;
            Timing::Every { hours, start: at("from")? }
        }
        "cron" => Timing::Cron(text(f, "cron").to_string()),
        _ => {
            let time: Time = text(f, "time").parse().map_err(|_| Error::Invalid("select a time".into()))?;
            let mut days: Vec<u8> = (0..7).filter(|day| f.contains_key(&format!("day{day}"))).collect();
            days.sort_unstable();
            Timing::Weekly { days, hour: time.hour().unsigned_abs(), minute: time.minute().unsigned_abs() }
        }
    })
}

/// The next starts for the time in the dialog.
async fn next(State(app): Shared, Extension(who): Who, Query(f): Query<Fields>) -> Response {
    page(app, who, move |_, _| {
        let starts = timing(&f).ok().and_then(|timing| next_starts(&timing, now(), &local_zone()));
        Ok(html! { (starts.unwrap_or_default()) })
    })
    .await
}

#[derive(Deserialize)]
struct Save {
    project: String,
    id: i64,
    #[serde(flatten)]
    choice: Choice,
    #[serde(flatten)]
    fields: Fields,
}

async fn save(State(app): Shared, Extension(who): Who, Form(form): Form<Save>) -> Response {
    write(app, who, move |h| {
        let f = &form.fields;
        let old = find(h.svc, &form.project, form.id)?;
        let current = old.as_ref().map_or("", |s| s.draft.action.choice().agent.as_str());
        let choice = match form.choice {
            choice if choice.is_empty() => AgentChoice::default(),
            choice => choice.check(&h.agents_config()?, current)?,
        };
        let runs_agent = text(f, "action") == "agent";
        let action = if runs_agent {
            ScheduleAction::Agent { choice, mode: mode_of(text(f, "mode")), prompt: text(f, "prompt").to_string() }
        } else {
            let priority = Some(text(f, "priority")).filter(|p| !p.is_empty()).map(parse_priority).transpose()?;
            ScheduleAction::Card(CardTemplate {
                title: text(f, "title").to_string(),
                description: text(f, "description").to_string(),
                tags: split_list(text(f, "tags")),
                priority,
                backlog: text(f, "column") == "backlog",
                choice,
            })
        };
        let name = Some(text(f, "name")).filter(|name| !name.is_empty() || runs_agent);
        let draft = ScheduleDraft {
            name: name.unwrap_or(text(f, "title")).to_string(),
            action,
            timing: timing(f)?,
            catch_up: f.contains_key("catch_up"),
            overlap: f.contains_key("overlap"),
        };
        h.svc.save_schedule(&Actor::Human, &form.project, old.map(|s| s.id), draft, &local_zone())?;
        Ok(Reply::default())
    })
    .await
}

#[derive(Deserialize)]
struct Turn {
    id: i64,
    on: bool,
}

async fn turn(State(app): Shared, Extension(who): Who, Form(f): Form<Turn>) -> Response {
    write(app, who, move |h| {
        h.svc.set_schedule_enabled(&Actor::Human, f.id, f.on, &local_zone())?;
        Ok(Reply::default())
    })
    .await
}

async fn ask_delete(State(app): Shared, Extension(who): Who, Query(q): Query<Shown>) -> Response {
    page(app, who, move |svc, _| {
        let name = find(svc, &q.project, q.id)?.map(|s| s.draft.name).unwrap_or_default();
        let values = json!({ "id": q.id });
        Ok(confirm(&format!("Delete “{name}”?"), DELETE_NOTE, "Delete", true, ("/do/schedule-delete", &values)))
    })
    .await
}

#[derive(Deserialize)]
struct Id {
    id: i64,
}

async fn delete(State(app): Shared, Extension(who): Who, Form(f): Form<Id>) -> Response {
    write(app, who, move |h| {
        h.svc.delete_schedule(&Actor::Human, f.id)?;
        Ok(Reply::default())
    })
    .await
}
