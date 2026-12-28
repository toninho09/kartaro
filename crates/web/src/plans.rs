//! The plans of a project (P-38): the list, the roadmap, the progress of a plan, and the start and the end of a plan.
//! `draft.rs` has the page of a draft.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Extension, Form, Router};
use kartaro_app::agents::Launcher;
use kartaro_app::chart::{plan_rows, roadmap_rows};
use kartaro_app::commands::Cmd;
use kartaro_app::draft::{DISCARD_NOTE, START_NOTE};
use kartaro_app::palette;
use kartaro_app::plans::{
    NO_MATCH, NO_OTHER_PLAN, NOTHING, Sections, Tone, WAITS_TIP, archive_text, cards, goal_line, needs_user,
    progress_parts, progress_text, state_text, wait_choices, waits_label, waits_text,
};
use kartaro_app::text::plain_title;
use kartaro_core::config::{Config, RunMode};
use kartaro_core::journal::OrLog;
use kartaro_core::plan::stages;
use kartaro_core::prompts::PromptKind;
use kartaro_core::{
    Actor, AgentChoice, AgentSession, Error, Plan, PlanProgress, PlanState, Service, SessionOwner, Spent, Task, age,
};
use maud::{Html, html};
use serde::Deserialize;
use serde_json::json;

use crate::actions::{Reply, write};
use crate::address::{self, PLANS, Params};
use crate::agents::{self, Agents, with_agents};
use crate::chart::{TIMELINE, chart, switch};
use crate::draft;
use crate::feed::nothing;
use crate::layer::{Choice, agent_fields, confirm, form_dialog};
use crate::live::Live;
use crate::markdown::{Links, render};
use crate::shell::Page;
use crate::ui::{avatar, icon, status_icon};
use crate::{App, Browser, Shared, page, theme};

/// The value of `tab` for the conversation of the agent of a plan.
pub(crate) const AGENT: &str = "agent";

/// The web has no terminal, so the agent of a plan must be a conversation.
const NEEDS_APP: &str = "This agent opens in a terminal. Select another agent, or use the Kartaro app.";

type Who = Extension<Browser>;

pub(crate) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/layer/plan", get(new_plan))
        .route("/layer/plan-discard", get(ask_discard))
        .route("/layer/plan-archive", get(ask_archive))
        .route("/do/plan", post(start))
        .route("/do/plan-retry", post(retry))
        .route("/do/plan-discard", post(discard))
        .route("/do/plan-archive", post(archive))
        .route("/do/plan-waits", post(waits))
}

/// The address of a plan in the page of its project.
pub(crate) fn plan_address(project: &str, id: i64) -> String {
    Params { plan: id, ..Params::view(PLANS) }.href(&address::project(project))
}

/// The class of the color of a mark.
pub(crate) fn tone_class(tone: Tone) -> String {
    match tone {
        Tone::Accent => theme::class(Some(palette::ACCENT)),
        Tone::Question => theme::class(Some(palette::ORANGE)),
        Tone::Danger => "c-danger".into(),
        Tone::Good => theme::class(Some(palette::GREEN)),
        Tone::Muted => theme::class(None),
    }
}

pub(crate) fn badge(text: &str, tone: Tone) -> Html {
    html! { span class=(format!("pill {}", tone_class(tone))) { (text) } }
}

/// The last conversation of the agent of a plan: its own one, or the one of the project that started it (P-105).
pub(crate) fn talk_of(svc: &Service, plan: &Plan) -> Result<Option<AgentSession>, Error> {
    match plan.chat {
        Some(chat) => svc.session(chat).map(Some),
        None => svc.last_session(SessionOwner::Plan(plan.id)),
    }
}

/// The plans of the project, or the plan of the address.
pub(crate) fn content(page: &Page, agents: &Agents, live: &Live) -> Result<Html, Error> {
    let Some(project) = &page.project else {
        return Ok(nothing("list-ordered", "Plans", "Open a project to see its plans."));
    };
    let plans = page.svc.project_plans(project.id)?;
    let id = page.params.plan;
    if id == 0 {
        return list(page, agents, &plans);
    }
    // An approved plan with no card is not in the list.
    let plan = page.svc.plan(id)?;
    if plan.project != project.key {
        return Err(Error::NotFound(format!("no plan {id} in the project '{}'", project.key)));
    }
    match (plan.state, plans.iter().find(|p| p.plan.id == id)) {
        (PlanState::Discarded, _) => Ok(nothing("list-ordered", &format!("Plan #{id}"), "This plan is discarded.")),
        (PlanState::Approved, Some(p)) => progress(page, agents, p, &plans),
        (PlanState::Approved, None) => {
            Ok(nothing("list-ordered", &format!("Plan #{id}"), "The cards of this plan are deleted."))
        }
        _ => draft::content(page, live, &plan, &plans),
    }
}

fn new_button(page: &Page) -> Html {
    let project = page.project.as_ref().map_or("", |p| p.key.as_str());
    html! {
        button.button.primary type="button" data-layer=(address::with("/layer/plan", &[("project", project)])) {
            (icon(Cmd::Plan.icon())) "New plan"
        }
    }
}

// ---- The list and the roadmap

fn list(page: &Page, agents: &Agents, plans: &[PlanProgress]) -> Result<Html, Error> {
    if plans.is_empty() {
        return Ok(html! { div.nothing {
            (icon("list-ordered")) strong { (NOTHING.0) } p.muted { (NOTHING.1) } (new_button(page))
        } });
    }
    let query = page.params.q.trim();
    let top = html! {
        div.plans-top {
            (switch(page, "List"))
            form.filter method="get" action=(page.path()) role="search" hx-trigger="input delay:300ms, submit" {
                label.search {
                    (icon("search"))
                    input #filter type="search" name="q" value=(page.params.q) placeholder="Search plans…" aria-label="Search plans"
                        autocomplete="off";
                }
                @for (name, value) in page.params.others("q") { input type="hidden" name=(name) value=(value); }
            }
            span.space {}
            (new_button(page))
        }
    };
    if page.params.tab == TIMELINE {
        let project = page.project.as_ref().map_or(0, |p| p.id);
        let lines = page.svc.plan_timelines(project)?;
        let open: HashSet<i64> = page.params.open_rows().collect();
        let content = match roadmap_rows(plans, &lines, query, &open) {
            Ok(rows) => chart(page, &rows, false),
            Err(text) => html! { p.muted.pad { (text) } },
        };
        return Ok(html! { div.plans { (top) (content) } });
    }
    let all = Sections::new(plans, query);
    let accent = theme::class(Some(palette::ACCENT));
    let question = theme::class(Some(palette::ORANGE));
    let good = theme::class(Some(palette::GREEN));
    let section = |title: &str, class: &str, plans: &[&PlanProgress]| {
        html! {
            @if !plans.is_empty() {
                h2.section { span class=(format!("dot-of {class}")) {} (title) " " span.muted { (plans.len()) } }
                ul.cards { @for p in plans { (plan_row(page, agents, p)) } }
            }
        }
    };
    Ok(html! {
        div.plans {
            (top)
            div.feed.wide {
                @if all.is_empty() { p.muted { (NO_MATCH) } }
                (section("Drafts", &question, &all.drafts))
                (section("In progress", &accent, &all.working))
                (section("Finished", &good, &all.finished))
                @if !all.archived.is_empty() {
                    // A search shows what it finds.
                    details.archived open[!query.is_empty()] {
                        summary.section { "Archived " span.muted { (all.archived.len()) } }
                        ul.cards { @for p in &all.archived { (plan_row(page, agents, p)) } }
                    }
                }
            }
        }
    })
}

fn plan_row(page: &Page, agents: &Agents, p: &PlanProgress) -> Html {
    let plan = &p.plan;
    let (mark, text) = state_text(p, &agents.runs);
    let approved = plan.state == PlanState::Approved;
    html! {
        li.row id={ "plan-" (plan.id) } {
            div.about {
                h3 {
                    span.reference { "#" (plan.id) }
                    a.cover href=(page.href(&Params { plan: plan.id, ..Params::view(PLANS) })) title=(plan.goal) { (goal_line(plan)) }
                }
                p.line.muted {
                    @if let Some((label, tone)) = &mark { (badge(label, *tone)) }
                    @if let Some(plans) = plan.held_by() { (badge(&format!("Waits for {plans}"), Tone::Question)) }
                    span { (text) }
                    span.space {}
                    @if let Some(cost) = p.spent.cost_text() { span title=[p.spent.text()] { (cost) } }
                    span { (age(plan.created_at, page.now)) }
                }
                @if approved { (progress_bar(p)) }
            }
        }
    }
}

/// The finished cards, then the cards at work.
fn progress_bar(p: &PlanProgress) -> Html {
    let (done, work) = progress_parts(p);
    let percent = |part: f32| format!("{:.2}%", part * 100.);
    html! {
        svg.progress width="100%" height="6" role="img" aria-label=(progress_text(p)) {
            rect.(theme::class(Some(palette::GREEN))) width=(percent(done)) height="6" {}
            rect.(theme::class(Some(palette::ACCENT))) x=(percent(done)) width=(percent(work)) height="6" {}
        }
    }
}

// ---- The progress of a plan

fn progress(page: &Page, agents: &Agents, p: &PlanProgress, plans: &[PlanProgress]) -> Result<Html, Error> {
    let plan = &p.plan;
    let id = plan.id.to_string();
    let layer = |path: &str| address::with(path, &[("plan", &id)]);
    let address = |card: &str| page.card(card);
    let links = Links { card: &address, files: &[] };
    let summary = plan.summary.trim();
    let needs = p.cards.iter().flatten().filter_map(|t| needs_user(&agents.runs, t).map(|why| (t, why)));
    let needs: Vec<(&Task, &str)> = needs.collect();
    let merge = if agents_request(page, plan)? { "/layer/request" } else { "/layer/merge" };
    let main = if page.params.tab == TIMELINE {
        let project = page.project.as_ref().map_or(0, |own| own.id);
        chart(page, &plan_rows(p, &page.svc.plan_timelines(project)?), false)
    } else {
        stage_columns(page, agents, p)
    };
    Ok(html! {
        div.plans.plan {
            header.plan-top {
                div.line {
                    (back(page))
                    h2.name title=(plan.goal) { "#" (id) " " (goal_line(plan)) }
                    @if plan.archived { (badge("Archived", Tone::Muted)) }
                    @else if p.finished() { (badge("Finished", Tone::Good)) }
                    @if plan.same_agent { (badge("Same agent", Tone::Muted)) }
                    span.space {}
                    @if p.merge.is_some() {
                        button.button.primary type="button" title="Merge the branch with the code of all the cards" data-layer=(layer(merge)) {
                            (icon("git-merge")) "Merge plan"
                        }
                    }
                    @if p.revertable {
                        button.button.quiet type="button" title="Remove the code of all the cards from the target branch"
                            data-layer=(layer("/layer/revert")) { (icon("undo-2")) "Revert plan…" }
                    }
                    @if !plan.archived && !p.finished() { (waits_menu(plan, plans)) }
                    @if plan.archived {
                        button.button type="button" data-post="/do/plan-archive"
                            data-values=(json!({ "plan": plan.id, "on": false }).to_string()) { "Unarchive" }
                    } @else {
                        button.button.quiet type="button" data-layer=(layer("/layer/plan-archive")) { "Archive…" }
                    }
                }
                @if !p.merge_stopped.is_empty() { p.warning { "The automatic merge stopped: " (p.merge_stopped) } }
                (progress_bar(p))
                p.line.muted.small {
                    span { (progress_text(p)) }
                    span.space {}
                    @if let Some(spent) = p.spent.text() { span { (spent) } }
                }
                @if !summary.is_empty() {
                    details.decisions { summary.muted { "Decisions for all the cards" } (render(summary, &links)) }
                }
            }
            @if !needs.is_empty() {
                p.needs.line {
                    strong { "Needs you" }
                    @for (t, why) in needs {
                        a.button href=(page.card(&t.reference)) title=(t.title) { (t.reference) " · " (why) }
                    }
                }
            }
            div.plans-top { (switch(page, "Stages")) }
            (main)
        }
    })
}

/// `true` when the code of the plan goes through a pull request.
fn agents_request(page: &Page, plan: &Plan) -> Result<bool, Error> {
    Ok(page.svc.request_projects()?.contains_key(&plan.project))
}

/// The link to the list.
pub(crate) fn back(page: &Page) -> Html {
    html! { a.icon-button href=(page.href(&Params::view(PLANS))) title="All the plans" { (icon("chevron-left")) } }
}

fn stage_columns(page: &Page, agents: &Agents, p: &PlanProgress) -> Html {
    let costs = page.svc.card_costs().or_log("read.card_costs").unwrap_or_default();
    // The stages of the plan stay, also when the dependencies of the cards change later.
    let numbers = stages(&p.plan.agent_draft().items);
    let count = numbers.iter().copied().max().unwrap_or(0);
    html! {
        div.stages {
            @for stage in 1..=count {
                @let rows: Vec<usize> = (0..numbers.len()).filter(|i| numbers[*i] == stage).collect();
                @let own: Vec<&Task> = rows.iter().filter_map(|i| p.cards[*i].as_ref()).collect();
                @let done = own.iter().filter(|t| t.status.finished()).count();
                section.stage aria-label={ "Stage " (stage) } {
                    h3.line {
                        "Stage " (stage) span.count.c-muted { (rows.len()) }
                        span.space {}
                        small.muted { (done) " of " (own.len()) " done" }
                    }
                    ul {
                        @for i in rows {
                            @match &p.cards[i] {
                                Some(t) => { (progress_card(page, agents, t, &costs)) }
                                None => { li.stage-card.gone { s { (plain_title(&p.plan.items[i].title)) } small.muted { "Deleted" } } }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn progress_card(page: &Page, agents: &Agents, t: &Task, costs: &HashMap<i64, Spent>) -> Html {
    let need = needs_user(&agents.runs, t);
    // Why the card does not move: the workflow says it, else the cards and plans that it waits for.
    let blocked = agents.flow.waiting.get(&t.id).cloned().or_else(|| waits_text(t));
    let agent = agents.runs.cards.get(&t.id).map(|r| r.choice.agent.clone()).or_else(|| t.owner.clone());
    let cost = costs.get(&t.id).and_then(|spent| Some((spent.cost_text()?, spent.text()?)));
    html! {
        li.stage-card.need[need.is_some()].faint[t.status.finished()] data-card=(t.reference) {
            p.line.muted.small {
                (status_icon(t.status)) span.reference { (t.reference) }
                span.space {}
                (agents::card_marks(page, agents, t.id))
            }
            a.cover href=(page.card(&t.reference)) { (plain_title(&t.title)) }
            p.line.muted.small {
                @if let Some(agent) = agent { (avatar(&agent)) (agent) }
                span { (t.status.label()) " for " (age(t.status_at, page.now)) }
                span.space {}
                @if let Some((cost, text)) = cost { span title=(text) { (cost) } }
            }
            @if let Some(why) = need { (badge(why, Tone::Question)) }
            @if let Some(text) = blocked { small.muted { (text) } }
        }
    }
}

/// The plans that must finish before the cards of this plan start (P-85).
pub(crate) fn waits_menu(plan: &Plan, plans: &[PlanProgress]) -> Html {
    let choices = wait_choices(plan, plans);
    html! {
        button.button.quiet type="button" popovertarget="plan-waits" title=(WAITS_TIP) { (waits_label(plan)) (icon("chevron-down")) }
        div #plan-waits.menu.under popover {
            @if choices.is_empty() { p.muted.small { (NO_OTHER_PLAN) } }
            @for (id, label, picked) in choices {
                button.menu-item type="button" role="menuitemcheckbox" aria-checked=(picked) data-stay data-post="/do/plan-waits"
                    data-values=(json!({ "plan": plan.id, "other": id, "on": !picked }).to_string()) {
                    (icon(if picked { "square-check" } else { "square" })) span.name { (label) }
                }
            }
        }
    }
}

// ---- "Waiting for me"

/// The plans that wait for the human, in the project of the page or in all of them.
pub(crate) fn waiting<'a>(page: &'a Page) -> impl Iterator<Item = &'a Plan> {
    let own = page.project.as_ref().map(|p| p.key.as_str());
    page.plans.iter().filter(move |p| p.state != PlanState::Planning && own.is_none_or(|key| key == p.project))
}

pub(crate) fn waiting_item(page: &Page, plan: &Plan) -> Html {
    let text = match plan.state {
        PlanState::Failed => format!("The plan failed: {}", plan.reason),
        _ if plan.asked.is_some() => "You asked the agent for changes.".into(),
        _ => format!("A draft of {} waits for you.", cards(plan.items.len())),
    };
    html! {
        section.ask.note {
            p.line.muted {
                (icon("list-ordered"))
                a.name href=(plan_address(&plan.project, plan.id)) { "Plan for " (plan.project) ": " (goal_line(plan)) }
                span { (age(plan.created_at, page.now)) }
            }
            p { (text) }
            p.line {
                span.space {}
                @if plan.state == PlanState::Failed { (discard_button(plan)) (retry_buttons(plan)) }
                @else { a.button href=(plan_address(&plan.project, plan.id)) { "Open" } }
            }
        }
    }
}

pub(crate) fn discard_button(plan: &Plan) -> Html {
    let layer = address::with("/layer/plan-discard", &[("plan", &plan.id.to_string())]);
    html! { button.button.quiet type="button" data-layer=(layer) { "Discard" } }
}

/// The new start of a plan that failed. An agent that can continue has two ways.
pub(crate) fn retry_buttons(plan: &Plan) -> Html {
    let values = |fresh: bool| json!({ "plan": plan.id, "fresh": fresh }).to_string();
    html! {
        @if plan.can_continue && plan.chat.is_none() {
            button.button type="button" title="Start the agent with no memory of this conversation" data-post="/do/plan-retry"
                data-values=(values(true)) { "Start over" }
        }
        button.button.primary type="button" data-post="/do/plan-retry" data-values=(values(false)) {
            @if plan.can_continue { "Continue" } @else { "Try again" }
        }
    }
}

// ---- The writes

#[derive(Deserialize)]
struct New {
    project: String,
    agent: Option<String>,
}

async fn new_plan(State(app): Shared, Extension(who): Who, Query(q): Query<New>) -> Response {
    page(app, who, move |svc, config| {
        let config = with_agents(config);
        let saved = AgentChoice::of(config.default_agent());
        let choice = q.agent.as_deref().map_or_else(|| saved.clone(), |value| Choice::read(value, &saved));
        let project = svc.project(&q.project)?;
        let reload = address::with("/layer/plan", &[("project", &q.project)]);
        let body = html! {
            input type="hidden" name="project" value=(project.key);
            label for="plan-goal" { "Goal" }
            textarea #plan-goal name="goal" rows="6" required autofocus placeholder="What do you want to build or change?"
                data-draft={ "plan-goal:" (project.key) } {}
            (agent_fields(svc, &config, &project.key, true, &choice, &reload, None)?)
            p.muted.small { (START_NOTE) }
        };
        let start = html! { button.button.primary { "Start the plan" } };
        Ok(form_dialog(&format!("Plan with an agent: {}", project.name), "/do/plan", &body, &start))
    })
    .await
}

/// An error when the agent opens in a terminal.
pub(crate) fn check_talks(svc: &Service, config: &Config, choice: &AgentChoice) -> Result<(), Error> {
    let preset = choice.member.map(|id| svc.member(id)).transpose()?.map(|m| m.choice);
    if config.run_mode(preset.as_ref().unwrap_or(choice), None) == RunMode::Acp {
        return Ok(());
    }
    Err(Error::Invalid(NEEDS_APP.into()))
}

#[derive(Deserialize)]
struct Start {
    project: String,
    goal: String,
    #[serde(flatten)]
    choice: Choice,
}

async fn start(State(app): Shared, Extension(who): Who, Form(f): Form<Start>) -> Response {
    let exe = app.computer.exe.clone();
    write(app, who, move |h| {
        let config = h.agents_config()?;
        if f.choice.is_empty() || config.run_agents().is_empty() {
            return Err(Error::Invalid("Connect an agent CLI, or show one in Settings > Agents".into()));
        }
        if h.svc.repo_path(&f.project)?.is_none() {
            return Err(Error::Invalid("Link the repository folder first".into()));
        }
        let choice = f.choice.check(&config, "")?;
        check_talks(h.svc, &config, &choice)?;
        // `start_plan` reads the preset of a member.
        let choice = if choice.member.is_some() { choice } else { config.resolve(choice, RunMode::Acp) };
        let plan = h.svc.start_plan(&Actor::Human, &f.project, &f.goal, choice)?;
        let launcher = Launcher { home: h.home.to_path_buf(), exe, config: &config };
        launcher.ask_plan(h.svc, &plan, PromptKind::Plan, false)?;
        Ok(Reply { open: Some(plan_address(&f.project, plan.id)), ..Default::default() })
    })
    .await
}

#[derive(Deserialize)]
struct Retry {
    plan: i64,
    fresh: bool,
}

async fn retry(State(app): Shared, Extension(who): Who, Form(f): Form<Retry>) -> Response {
    let exe = app.computer.exe.clone();
    write(app, who, move |h| {
        let config = h.agents_config()?;
        let old = h.svc.plan(f.plan)?;
        if old.chat.is_none() {
            check_talks(h.svc, &config, &old.choice)?;
        }
        let resume = old.can_continue && !f.fresh;
        let kind = if resume { PromptKind::PlanContinue } else { PromptKind::Plan };
        let plan = h.svc.retry_plan(&Actor::Human, f.plan)?;
        let launcher = Launcher { home: h.home.to_path_buf(), exe, config: &config };
        launcher.ask_plan(h.svc, &plan, kind, resume)?;
        Ok(Reply { open: Some(plan_address(&plan.project, plan.id)), ..Default::default() })
    })
    .await
}

#[derive(Deserialize)]
struct Id {
    plan: i64,
}

async fn ask_discard(State(app): Shared, Extension(who): Who, Query(q): Query<Id>) -> Response {
    page(app, who, move |svc, _| {
        let id = svc.plan(q.plan)?.id;
        let run = ("/do/plan-discard", &json!({ "plan": id }));
        Ok(confirm(&format!("Discard plan #{id}?"), DISCARD_NOTE, "Discard", true, run))
    })
    .await
}

async fn discard(State(app): Shared, Extension(who): Who, Form(f): Form<Id>) -> Response {
    write(app, who, move |h| {
        let project = h.svc.plan(f.plan)?.project;
        h.svc.discard_plan(&Actor::Human, f.plan)?;
        let open = Params::view(PLANS).href(&address::project(&project));
        Ok(Reply { open: Some(open), ..Reply::toast(format!("Discarded plan #{}", f.plan)) })
    })
    .await
}

async fn ask_archive(State(app): Shared, Extension(who): Who, Query(q): Query<Id>) -> Response {
    page(app, who, move |svc, _| {
        let project = svc.project(&svc.plan(q.plan)?.project)?.id;
        let plans = svc.project_plans(project)?;
        let gone = || Error::NotFound(format!("no plan {}", q.plan));
        let (note, warning) = archive_text(plans.iter().find(|p| p.plan.id == q.plan).ok_or_else(gone)?);
        let note = warning.map_or(note.clone(), |warning| format!("{warning} {note}"));
        let run = ("/do/plan-archive", &json!({ "plan": q.plan, "on": true }));
        Ok(confirm(&format!("Archive plan #{}?", q.plan), &note, "Archive", false, run))
    })
    .await
}

#[derive(Deserialize)]
struct Archive {
    plan: i64,
    on: bool,
}

async fn archive(State(app): Shared, Extension(who): Who, Form(f): Form<Archive>) -> Response {
    write(app, who, move |h| {
        let text = if f.on {
            h.svc.archive_plan(&Actor::Human, f.plan)?;
            "Archived"
        } else {
            h.svc.unarchive_plan(&Actor::Human, f.plan)?;
            "Unarchived"
        };
        Ok(Reply::toast(format!("{text} plan #{}", f.plan)))
    })
    .await
}

#[derive(Deserialize)]
struct Waits {
    plan: i64,
    other: i64,
    on: bool,
}

async fn waits(State(app): Shared, Extension(who): Who, Form(f): Form<Waits>) -> Response {
    write(app, who, move |h| {
        let plan = h.svc.plan(f.plan)?;
        let mut waits: Vec<i64> = plan.waits_on.iter().map(|w| w.id).filter(|id| *id != f.other).collect();
        waits.extend(f.on.then_some(f.other));
        h.svc.set_plan_waits(&Actor::Human, f.plan, &waits)?;
        Ok(Reply::default())
    })
    .await
}
