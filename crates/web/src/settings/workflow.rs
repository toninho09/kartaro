//! The page Workflow of a project (P-41, P-61, P-84, P-95, P-142): when the agents start, who they are and their
//! limits. The stages show below each other, so the page needs no selected stage.

use axum::Extension;
use axum::extract::{Form, Query, State};
use axum::response::Response;
use kartaro_app::autonomy;
use kartaro_app::marks::Names;
use kartaro_app::workflow::{self, choice_label, field_prompt, mode_name, mode_text, ready_text, stage_fields};
use kartaro_core::config::{Config, RunMode};
use kartaro_core::{
    Actor, AgentChoice, Autonomy, Concurrency, Error, MAX_REVIEWERS, PARALLEL_RANGE, Project, ROUNDS_RANGE, RUNS_RANGE,
    ReviewOrder, Reviewer, Route, RuleKind, Service, Workflow, merge,
};
use maud::{Html, html};
use serde::Deserialize;
use serde_json::json;

use super::{Setting, To, Who, group, is_on, pick, row, word};
use crate::actions::{Human, Reply, write};
use crate::address;
use crate::agents::with_agents;
use crate::layer::{Choice, agent_fields, confirm, form_dialog};
use crate::setup::preset_icon;
use crate::shell::Page;
use crate::ui::icon;
use crate::{Shared, page};

/// The places of the page that have an agent, next to the stages.
const RESERVE: &str = "reserve";
const ROUTE: &str = "route";
const REVIEWER: &str = "reviewer.";

const MODES: [Option<RunMode>; 4] = [None, Some(RunMode::Kartaro), Some(RunMode::Acp), Some(RunMode::Headless)];

/// A number of the limits: its name in a write, its label and its values.
type Step = (&'static str, &'static str, std::ops::RangeInclusive<i64>, fn(&mut Workflow) -> &mut i64);

const STEPS: [Step; 3] = [
    ("max-parallel", "Maximum agents", PARALLEL_RANGE, |wf| &mut wf.max_parallel),
    ("max-runs", "Runs of a card", RUNS_RANGE, |wf| &mut wf.max_runs),
    ("review-rounds", "Review rounds", ROUNDS_RANGE, |wf| &mut wf.review_rounds),
];

/// What the parts of the page read.
struct View<'a> {
    page: &'a Page<'a>,
    p: &'a Project,
    to: To<'a>,
    wf: Workflow,
    config: &'a Config,
    names: Names<'a>,
}

pub(super) fn content(page: &Page, p: &Project) -> Result<Html, Error> {
    let (config, members) = (with_agents(page.config), page.svc.all_members()?);
    let names = Names { config: &config, members: &members };
    let v = View { page, p, to: To(&p.key), wf: page.svc.workflow(&p.key)?, config: &config, names };
    Ok(html! {
        @if p.repos.is_empty() {
            div.warning-note.line {
                p { "Agents need the folder of the repository." }
                button.button type="button" data-layer=(address::with("/layer/folders", &[("project", &p.key)])) { "Link repository folder…" }
            }
        }
        (group("rocket", "Autonomy", &v.autonomy()))
        @for kind in RuleKind::ALL { (group(stage_icon(kind), workflow::stage_name(kind), &v.stage(kind)?)) }
        (group("tag", "Agents by card", &v.routes()?))
        (group("gauge", "Limits", &v.limits()?))
    })
}

fn stage_icon(kind: RuleKind) -> &'static str {
    match kind {
        RuleKind::Work => "play",
        RuleKind::Changes => "undo-2",
        RuleKind::Review => "scan-search",
    }
}

impl View<'_> {
    /// One card for each choice, with its text.
    fn cards(&self, field: &str, cards: &[(&str, &str, &str, &str, bool)]) -> Html {
        html! {
            div.choice-cards {
                @for (value, mark, name, text, picked) in cards {
                    button.choice-card type="button" aria-pressed=(picked) data-post="/do/setting" data-values=(self.to.values(field, "", value)) {
                        (icon(mark)) strong { (name) } span.muted.small { (text) }
                    }
                }
            }
        }
    }

    fn autonomy(&self) -> Html {
        let current = self.wf.autonomy(self.p.agents_can_finish);
        let cards = Autonomy::ALL.map(|mode| {
            let name = autonomy::name(mode);
            (name, preset_icon(mode), name, autonomy::text(mode), current == Some(mode))
        });
        let (can, cannot) = match current {
            Some(Autonomy::Automatic) => autonomy::asking_agents(self.page.svc, self.config, &self.wf),
            _ => Default::default(),
        };
        let asking = [can, cannot].concat();
        html! {
            (self.cards("autonomy", &cards))
            p.muted.small { (if current.is_some() { workflow::PRESET_NOTE } else { workflow::CUSTOM_NOTE }) }
            @if !asking.is_empty() {
                p.warning-note {
                    (autonomy::agent_names(&self.names, &asking)) " can stop to ask for permissions, and the card then waits for you. "
                    "The Kartaro app can change their commands."
                }
            }
        }
    }

    fn stage(&self, kind: RuleKind) -> Result<Html, Error> {
        let (to, wf) = (self.to, &self.wf);
        let switch = |label: &str, hint: &str, field: &str, on| row(label, hint, &to.switch(label, field, "", on));
        let own = workflow::self_review_text(&self.names, &wf.self_reviewers());
        let start =
            to.switch(&format!("Start {}", workflow::stage_name(kind)), "stage", kind.as_str(), wf.rule(kind).enabled);
        Ok(html! {
            (row("Start the agent", workflow::stage_text(kind), &start))
            @match kind {
                RuleKind::Work => { (switch("Same agent for the cards of a plan", workflow::SAME_AGENT_NOTE, "plan-same-agent", wf.plan_same_agent)) }
                RuleKind::Changes => { (switch("Continue the conversation", workflow::KEEP_NOTE, "keep-conversation", wf.keep_conversation)) }
                RuleKind::Review => {
                    (switch("Approve automatically", workflow::approve_text(wf), "auto-approve", wf.auto_approve))
                    @if let Some(text) = own { p.warning-note { (text) } }
                    (self.reviewers()?)
                }
            }
            @if kind != RuleKind::Review { (self.agent_of(kind, 0)?) }
        })
    }

    fn reviewers(&self) -> Result<Html, Error> {
        let (to, wf) = (self.to, &self.wf);
        let all = wf.reviewers();
        let order = [("One after the other", ReviewOrder::Sequence), ("At the same time", ReviewOrder::Parallel)];
        let order = order.map(|(label, v)| (word(v), label.to_string(), wf.review_order == v));
        let tool = |mark: &str, label: &str, off: bool, field: &str, id: i64, text: &str| {
            html! {
                button.icon-button type="button" title=(label) disabled[off] data-post="/do/setting"
                    data-values=(to.values(field, &id.to_string(), text)) { (icon(mark)) }
            }
        };
        Ok(html! {
            @if all.len() > 1 {
                (row("Order", workflow::order_text(wf.review_order), &to.choices("Order", "review-order", order)))
                @if let Some(text) = workflow::runs_warning(wf) { p.warning-note { (text) } }
            }
            @for (i, r) in all.iter().enumerate() {
                @if all.len() > 1 {
                    div.reviewer {
                        div.line {
                            strong { (i + 1) ". " (r.label()) }
                            span.space {}
                            // The first one does not move: the switch of the stage turns off the review.
                            @if i > 0 {
                                (tool("arrow-up", "Move up", i == 1, "reviewer-order", r.id, "-1"))
                                (tool("arrow-down", "Move down", i + 1 == all.len(), "reviewer-order", r.id, "1"))
                                (tool("x", "Remove", false, "reviewer-remove", r.id, ""))
                            }
                        }
                        (row("Name", "", &to.form("reviewer-name", &place(RuleKind::Review, r.id), &html! {
                            input type="text" name="text" value=(r.name) placeholder="Reviewer" aria-label="Name of the reviewer" autocomplete="off"
                                data-draft={ "setting-" (self.p.key) "-reviewer-" (r.id) };
                        })))
                        (self.agent_of(RuleKind::Review, r.id)?)
                    }
                } @else { (self.agent_of(RuleKind::Review, r.id)?) }
            }
            @if all.len() < MAX_REVIEWERS {
                div.setting {
                    p.muted.small { @if all.len() > 1 { "All of them must approve." } }
                    button.button type="button" data-post="/do/setting" data-values=(to.values("reviewer-add", "", "")) { (icon("plus")) "Add reviewer" }
                }
            }
        })
    }

    /// The agent, the place where it opens and the prompt of a stage or of a reviewer.
    fn agent_of(&self, kind: RuleKind, reviewer: i64) -> Result<Html, Error> {
        let (to, item) = (self.to, place(kind, reviewer));
        let mut wf = self.wf.clone();
        let own = wf.agent_rule(kind);
        let (choice, mode, prompt) = stage_fields(&mut wf, kind, reviewer);
        let (choice, mode, prompt) = (choice.clone(), *mode, prompt.clone());
        let modes =
            MODES.map(|m| (m.map_or("default", RunMode::as_str).to_string(), mode_name(m).to_string(), m == mode));
        let default = self.config.prompt(kind.prompt_kind());
        // The changes have no agent of their own when they continue the conversation (P-63).
        let worker = if own == kind { choice.clone() } else { self.wf.rule(own).choice.clone() };
        Ok(html! {
            @if own == kind {
                (row("Agent", "", &html! { span { (self.choice_text(&choice)) } (self.change_button(&item)) }))
            }
            (row("Opens in", mode_text(mode), &to.choices_of("Opens in", "stage-mode", &item, modes)))
            @if mode == Some(RunMode::Headless) { (self.permissions(worker)?) }
            details.setting.wide id={ "prompt-" (item) } {
                summary { "Customize prompt" span.muted.small { @if prompt.is_empty() { " · Default text" } @else { " · Your text" } } }
                (to.form("stage-prompt", &item, &html! {
                    textarea name="text" rows="8" aria-label={ "Prompt of " (workflow::stage_name(kind)) } data-draft={ "setting-" (self.p.key) "-prompt-" (item) } {
                        (field_prompt(&prompt, default))
                    }
                }))
                @if !prompt.is_empty() {
                    div.line { button.button.quiet type="button" data-layer=(to.question("stage-prompt", &item)) { "Restore default" } }
                }
                p.muted.small {
                    "{ref} is the card. {project_instructions} is the instructions from the Project page; it disappears when they are empty. \
                     {moves} is the moves that the agent can do with the settings of the project. The default text is the one of Settings → Prompts."
                }
            }
        })
    }

    /// The note of a headless stage. The browser does not change the command of an agent.
    fn permissions(&self, choice: AgentChoice) -> Result<Html, Error> {
        // A choice of a member has no agent until the core fills it (P-132).
        let agent = self.config.resolve(self.page.svc.expand_choice(choice)?, RunMode::Headless).agent;
        Ok(html! {
            @if !self.config.skips_permissions(&agent, RunMode::Headless) {
                p.warning-note {
                    "A headless agent cannot ask for permissions. Its command must permit file changes. The Kartaro app can change the command."
                }
            }
        })
    }

    fn choice_text(&self, choice: &AgentChoice) -> String {
        let options = choice.options();
        let label = choice_label(&self.names, choice);
        if options.is_empty() || choice.member.is_some() { label } else { format!("{label} · {options}") }
    }

    fn change_button(&self, of: &str) -> Html {
        let path = address::with("/layer/workflow-agent", &[("project", &self.p.key), ("of", of)]);
        html! { button.button type="button" data-layer=(path) { "Change…" } }
    }

    fn routes(&self) -> Result<Html, Error> {
        let to = self.to;
        let cards = self.page.svc.count_route_cards(&self.p.key)?;
        let last = self.wf.routes.len();
        let move_button = |route: &str, mark: &str, label: &str, off: bool, by: &str| {
            html! {
                button.icon-button type="button" title=(label) disabled[off] data-post="/do/setting"
                    data-values=(to.values("route-order", route, by)) { (icon(mark)) }
            }
        };
        Ok(html! {
            p.muted.small { (workflow::ROUTES_NOTE) }
            @for (i, route) in self.wf.routes.iter().enumerate() {
                @let id = route_id(route);
                div.setting {
                    div.about { strong { (workflow::route_text(route)) } p.muted.small { (self.choice_text(&route.choice)) } }
                    div.control {
                        span.muted.small { (cards.get(i).copied().unwrap_or(0)) " in Todo" }
                        (move_button(&id, "arrow-up", "Move up", i == 0, "-1"))
                        (move_button(&id, "arrow-down", "Move down", i + 1 == last, "1"))
                        button.icon-button type="button" title="Remove" data-layer=(to.question("route-remove", &id)) { (icon("x")) }
                    }
                }
            }
            div.setting {
                button.button type="button" data-layer=(address::with("/layer/workflow-agent", &[("project", &self.p.key), ("of", ROUTE)])) {
                    (icon("plus")) "Add a row…"
                }
            }
        })
    }

    fn limits(&self) -> Result<Html, Error> {
        let (to, wf) = (self.to, &self.wf);
        let folders = [
            (Concurrency::Sequential, "list-ordered", "One at a time", "The next card waits for its turn."),
            (Concurrency::Parallel, "layers", "Same folder", "Agents can change the same files."),
            (
                Concurrency::Worktree,
                "git-branch",
                "Worktrees",
                "Each card has its own folder and branch. It merges when the card is approved.",
            ),
        ];
        let values = folders.map(|(value, ..)| word(value));
        let folders: Vec<_> = folders
            .iter()
            .zip(&values)
            .map(|((v, mark, name, text), value)| (value.as_str(), *mark, *name, *text, wf.concurrency == *v))
            .collect();
        let step = |(field, label, range, number): Step| {
            let value = *number(&mut wf.clone());
            let hint = match field {
                "max-parallel" => "At the same time.",
                "max-runs" => "Your move starts the count again.",
                _ => workflow::rounds_text(wf.review_rounds),
            };
            let off = field == "max-parallel" && wf.concurrency == Concurrency::Sequential;
            let button = |mark: &str, name: &str, value: i64| {
                html! {
                    button.icon-button type="button" title=(name) disabled[off || !range.contains(&value)] data-post="/do/setting"
                        data-values=(to.values(field, "", &value.to_string())) { (icon(mark)) }
                }
            };
            row(
                label,
                hint,
                &html! { (button("minus", "Less", value - 1)) strong.step { (value) } (button("plus", "More", value + 1)) },
            )
        };
        let branches = match self.page.svc.repo_path(&self.p.key)? {
            Some(repo) if wf.concurrency == Concurrency::Worktree => merge::targets(&repo),
            _ => Vec::new(),
        };
        Ok(html! {
            (self.cards("concurrency", &folders))
            @if wf.concurrency == Concurrency::Worktree {
                (row("Base branch", "A new worktree starts here. A card waits until the code of its dependencies is here.",
                    &to.form("base-branch", "", &html! {
                        select name="text" aria-label="Base branch" {
                            option value="" { "The current branch of the repository" }
                            // The saved branch can be gone.
                            @if !wf.base_branch.is_empty() && !branches.contains(&wf.base_branch) {
                                option value=(wf.base_branch) selected { (wf.base_branch) }
                            }
                            @for b in &branches { option value=(b) selected[*b == wf.base_branch] { (b) } }
                        }
                    })))
            }
            @for s in STEPS { (step(s)) }
            (row("Reserve agent", workflow::RESERVE_NOTE, &html! {
                span { @if wf.reserve.agent.is_empty() { "None" } @else { (self.choice_text(&wf.reserve)) } }
                (self.change_button(RESERVE))
            }))
        })
    }
}

/// The name of a stage or of a reviewer in a write.
fn place(kind: RuleKind, reviewer: i64) -> String {
    if reviewer == 0 { kind.as_str().into() } else { format!("{REVIEWER}{reviewer}") }
}

/// The stage and the reviewer of `place`. Another page can remove a reviewer.
fn read_place(wf: &Workflow, text: &str) -> Result<(RuleKind, i64), Error> {
    let Some(id) = text.strip_prefix(REVIEWER) else { return Ok((RuleKind::parse(text)?, 0)) };
    let own = wf.extra_reviewers.iter().find(|r| r.id.to_string() == id);
    own.map(|r| (RuleKind::Review, r.id)).ok_or_else(|| Error::NotFound("This reviewer does not exist now.".into()))
}

/// A row of "Agents by card" has no ID. So a write has the full row, and another page cannot change its place.
fn route_id(route: &Route) -> String {
    serde_json::to_string(route).unwrap_or_default()
}

fn route_place(wf: &Workflow, id: &str) -> Result<usize, Error> {
    let own = wf.routes.iter().position(|r| route_id(r) == id);
    own.ok_or_else(|| Error::NotFound("This row does not exist now.".into()))
}

// ---- The dialog of an agent

#[derive(Deserialize)]
pub(super) struct Of {
    project: String,
    /// A stage, a reviewer, `RESERVE` or `ROUTE`.
    of: String,
    /// The agent of the field now. `None` = the saved one.
    agent: Option<String>,
}

/// The saved agent of a place, and the name of the choice of no agent.
fn saved_agent(svc: &Service, q: &Of) -> Result<(AgentChoice, Option<&'static str>), Error> {
    let mut wf = svc.workflow(&q.project)?;
    Ok(match q.of.as_str() {
        RESERVE => (wf.reserve, Some("None: wait for the reset")),
        ROUTE => (AgentChoice::default(), None),
        of => {
            let (kind, reviewer) = read_place(&wf, of)?;
            (stage_fields(&mut wf, kind, reviewer).0.clone(), Some("Default agent"))
        }
    })
}

fn fields(svc: &Service, config: &Config, q: &Of) -> Result<Html, Error> {
    let config = with_agents(config);
    let (saved, none) = saved_agent(svc, q)?;
    let mut choice = q.agent.as_ref().map_or_else(|| saved.clone(), |agent| Choice::read(agent, &saved));
    if none.is_none() && choice.agent.is_empty() && choice.member.is_none() {
        choice = AgentChoice::of(config.default_agent());
    }
    // The reserve agent cannot be a member of the team.
    let reload = address::with("/layer/workflow-fields", &[("project", &q.project), ("of", &q.of)]);
    agent_fields(svc, &config, &q.project, q.of != RESERVE, &choice, &reload, none)
}

/// The fields of another agent.
pub(super) async fn agent_part(State(app): Shared, Extension(who): Who, Query(q): Query<Of>) -> Response {
    page(app, who, move |svc, config| fields(svc, config, &q)).await
}

pub(super) async fn agent_dialog(State(app): Shared, Extension(who): Who, Query(q): Query<Of>) -> Response {
    page(app, who, move |svc, config| {
        let is_route = q.of == ROUTE;
        let body = html! {
            input type="hidden" name="project" value=(q.project);
            input type="hidden" name="of" value=(q.of);
            @if is_route {
                label for="route-tag" { "Tag" }
                input #route-tag type="text" name="tag" placeholder="Any tag" autocomplete="off";
                label for="route-priority" { "Priority" }
                select #route-priority name="priority" {
                    option value="" { "Any priority" }
                    @for p in 0..=3 { option value=(p) { "P" (p) } }
                }
            }
            div.fields data-part { (fields(svc, config, &q)?) }
        };
        let title = match q.of.as_str() {
            ROUTE => "Agent for some cards",
            RESERVE => "Reserve agent",
            _ => "Agent of the stage",
        };
        let button = if is_route { "Add" } else { "Save" };
        Ok(form_dialog(title, "/do/workflow-agent", &body, &html! { button.button.primary { (button) } }))
    })
    .await
}

#[derive(Deserialize)]
pub(super) struct NewAgent {
    project: String,
    of: String,
    #[serde(default)]
    tag: String,
    #[serde(default)]
    priority: String,
    #[serde(flatten)]
    choice: Choice,
}

pub(super) async fn save_agent(State(app): Shared, Extension(who): Who, Form(f): Form<NewAgent>) -> Response {
    write(app, who, move |h| {
        let mut wf = h.svc.workflow(&f.project)?;
        let q = Of { project: f.project, of: f.of, agent: None };
        let (saved, none) = saved_agent(h.svc, &q)?;
        let choice = match f.choice.is_empty() && none.is_some() {
            true => AgentChoice::default(),
            false => f.choice.check(&h.agents_config()?, &saved.agent)?,
        };
        match q.of.as_str() {
            RESERVE => wf.reserve = choice,
            ROUTE => {
                let priority = match f.priority.as_str() {
                    "" => None,
                    p => Some(p.parse().map_err(|_| Error::Invalid("the priority must be 0 to 3".into()))?),
                };
                wf.routes.push(Route { tag: f.tag.trim().into(), priority, choice });
            }
            of => {
                let (kind, reviewer) = read_place(&wf, of)?;
                *stage_fields(&mut wf, kind, reviewer).0 = choice;
            }
        }
        h.svc.set_workflow(&Actor::Human, &q.project, wf)?;
        Ok(Reply::toast("Saved the agent".into()))
    })
    .await
}

// ---- The writes

fn mode_of(name: &str) -> Result<Autonomy, Error> {
    pick(&Autonomy::ALL, name, |mode| autonomy::name(mode).into())
}

/// The questions of this page. `None`: the field is of another page.
pub(super) fn ask(svc: &Service, q: &Setting) -> Result<Option<Html>, Error> {
    let to = To(&q.project);
    let run = |field: &str, text: &str| -> serde_json::Value {
        json!({ "project": to.0, "field": field, "item": q.item, "text": text })
    };
    let wf = svc.workflow(&q.project)?;
    Ok(Some(match q.field.as_str() {
        "autonomy" => {
            let mode = mode_of(&q.item)?;
            let note = ready_text(autonomy::ready_cards(svc, &q.project, &wf, mode)?);
            let heading = format!("Set the autonomy to {}?", autonomy::name(mode));
            confirm(&heading, &note, "Turn on", false, ("/do/setting", &run("autonomy-now", &q.item)))
        }
        "stage" => {
            let kind = RuleKind::parse(&q.item)?;
            let note = ready_text(svc.count_rule_cards(&q.project, kind)?);
            let heading = format!("Start the agents of {}?", workflow::stage_name(kind));
            confirm(&heading, &note, "Turn on", false, ("/do/setting", &run("stage-now", "on")))
        }
        "stage-prompt" => {
            read_place(&wf, &q.item)?;
            let note = "The text of the project goes away. You cannot undo this.";
            confirm("Restore the default prompt?", note, "Restore", true, ("/do/setting", &run("stage-prompt", "")))
        }
        "route-remove" => {
            route_place(&wf, &q.item)?;
            let note = "Its cards go to the next row that matches, or to the agent of the stage.";
            let heading = "Remove the row of “Agents by card”?";
            confirm(heading, note, "Remove", true, ("/do/setting", &run("route-remove", "")))
        }
        _ => return Ok(None),
    }))
}

/// Changes a setting of this page. `None`: the field is of another page. When cards are ready, the reply opens a
/// question, and its button sends the field with `-now`.
pub(super) fn apply(h: &mut Human, key: &str, s: &Setting) -> Result<Option<Reply>, Error> {
    let text = s.text.trim();
    let mut wf = h.svc.workflow(key)?;
    let mut reply = Reply::default();
    let asks = |field: &str, item: &str| Reply { layer: Some(To(key).question(field, item)), ..Default::default() };
    match s.field.as_str() {
        "autonomy" | "autonomy-now" => {
            let mode = mode_of(if s.field == "autonomy" { text } else { &s.item })?;
            if s.field == "autonomy" {
                if wf.autonomy(h.svc.project(key)?.agents_can_finish) == Some(mode) {
                    return Ok(Some(reply));
                }
                if autonomy::ready_cards(h.svc, key, &wf, mode)? > 0 {
                    return Ok(Some(asks("autonomy", autonomy::name(mode))));
                }
            }
            let author = h.svc.expand_choice(wf.work.choice)?;
            let setup = h.agents_config()?.autonomy_setup(mode, &author);
            h.svc.set_autonomy(&Actor::Human, key, &setup)?;
            return Ok(Some(Reply::toast(format!("Autonomy: {}", autonomy::name(mode)))));
        }
        "stage" | "stage-now" => {
            let (kind, on) = (RuleKind::parse(&s.item)?, is_on(text)?);
            if on && s.field == "stage" && !wf.rule(kind).enabled && h.svc.count_rule_cards(key, kind)? > 0 {
                return Ok(Some(asks("stage", kind.as_str())));
            }
            wf.rule_mut(kind).enabled = on;
        }
        "plan-same-agent" => wf.plan_same_agent = is_on(text)?,
        "keep-conversation" => wf.keep_conversation = is_on(text)?,
        "auto-approve" => wf.auto_approve = is_on(text)?,
        "stage-mode" => {
            let (kind, reviewer) = read_place(&wf, &s.item)?;
            let mode = pick(&MODES, text, |m| m.map_or("default", RunMode::as_str).into())?;
            *stage_fields(&mut wf, kind, reviewer).1 = mode;
        }
        "stage-prompt" => {
            let (kind, reviewer) = read_place(&wf, &s.item)?;
            let prompt = workflow::stored_prompt(&s.text, h.config()?.prompt(kind.prompt_kind()));
            let text = if text.is_empty() { "Restored the default prompt" } else { "Saved the prompt" };
            *stage_fields(&mut wf, kind, reviewer).2 = prompt;
            reply = Reply::toast(text.into());
        }
        "review-order" => wf.review_order = pick(&[ReviewOrder::Sequence, ReviewOrder::Parallel], text, word)?,
        "reviewer-add" => {
            let name = workflow::new_reviewer_name(&wf);
            wf.extra_reviewers.push(Reviewer { name, ..Default::default() });
        }
        "reviewer-name" => match read_place(&wf, &s.item)? {
            (RuleKind::Review, 0) => wf.review_name = text.into(),
            (_, id) => wf.extra_reviewers.iter_mut().filter(|r| r.id == id).for_each(|r| r.name = text.into()),
        },
        "reviewer-remove" | "reviewer-order" => {
            let (_, id) = read_place(&wf, &format!("{REVIEWER}{}", s.item))?;
            let from = wf.extra_reviewers.iter().position(|r| r.id == id).unwrap_or_default();
            if s.field == "reviewer-remove" {
                wf.extra_reviewers.remove(from);
            } else {
                swap(&mut wf.extra_reviewers, from, text)?;
            }
        }
        "route-remove" => drop(wf.routes.remove(route_place(&wf, &s.item)?)),
        "route-order" => {
            let from = route_place(&wf, &s.item)?;
            swap(&mut wf.routes, from, text)?;
        }
        "concurrency" => {
            wf.concurrency =
                pick(&[Concurrency::Sequential, Concurrency::Parallel, Concurrency::Worktree], text, word)?;
        }
        "base-branch" => {
            // Git gets the name, so it must be a branch of the repository.
            let known = h.svc.repo_path(key)?.map(|repo| merge::targets(&repo)).unwrap_or_default();
            if !text.is_empty() && text != wf.base_branch && !known.iter().any(|b| b == text) {
                return Err(Error::Invalid(format!("the repository has no branch '{text}'")));
            }
            wf.base_branch = text.into();
        }
        field => {
            let Some((_, _, _, number)) = STEPS.into_iter().find(|(name, ..)| *name == field) else { return Ok(None) };
            *number(&mut wf) = text.parse().map_err(|_| Error::Invalid(format!("'{text}' is not a number")))?;
        }
    }
    h.svc.set_workflow(&Actor::Human, key, wf)?;
    Ok(Some(reply))
}

/// Moves an item of a list one place. `by` is `-1` or `1`.
fn swap<T>(list: &mut [T], from: usize, by: &str) -> Result<(), Error> {
    let by = pick(&[-1_isize, 1], by, |n| n.to_string())?;
    if let Some(to) = from.checked_add_signed(by).filter(|to| *to < list.len()) {
        list.swap(from, to);
    }
    Ok(())
}
