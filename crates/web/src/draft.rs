//! The page of a draft (P-36, G-113): the stages, the panel of a card, the notes and the approval. Each field saves
//! itself. The browser sends the shape of the draft that it shows, because the agent or another page can change the
//! cards at the same time.

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Extension, Form, Router};
use kartaro_app::agents::Launcher;
use kartaro_app::draft::{self, NO_PLAN, Note, REMOVE_NOTE};
use kartaro_app::marks::Names;
use kartaro_app::palette;
use kartaro_app::plans::{Tone, cards, goal_line};
use kartaro_app::reviewers;
use kartaro_app::text::{one_line, plain_title, split_list};
use kartaro_core::journal::OrLog;
use kartaro_core::plan::{remove_item, swap_items};
use kartaro_core::prompts::PromptKind;
use kartaro_core::{
    AcpRequestKind, Actor, Concurrency, Draft, DraftItem, Error, MAX_PLAN_ITEMS, Member, Plan, PlanItem, PlanProgress,
    PlanState, RuleKind, Status, Workflow, parse_priority,
};
use maud::{Html, html};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::actions::{Human, Reply, write};
use crate::address::{self, PLANS, Params};
use crate::card::reviewers_menu;
use crate::layer::confirm;
use crate::live::Live;
use crate::markdown::{Links, render};
use crate::plans::{
    AGENT, back, badge, check_talks, discard_button, plan_address, retry_buttons, talk_of, tone_class, waits_menu,
};
use crate::shell::Page;
use crate::talk;
use crate::ui::{icon, priority_bars};
use crate::{App, Browser, Shared, page, theme};

/// The value of `tab` for the texts of the whole plan.
const WHOLE: &str = "plan";
const CHANGED: &str = "The draft changed. Look at it, then try again.";

type Who = Extension<Browser>;

pub(crate) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/layer/draft-remove", get(ask_remove))
        .route("/do/draft", post(change))
        .route("/do/draft-new", post(use_new))
        .route("/do/draft-ask", post(ask))
        .route("/do/plan-approve", post(approve))
}

/// The revision and the origin of each card. A write for another shape is not for the cards that the human saw.
fn shape(draft: &Draft) -> String {
    let origins: Vec<_> = draft.items.iter().map(|d| d.origin.unwrap_or(0).to_string()).collect();
    format!("{}:{}", draft.revision, origins.join("."))
}

/// What the parts of the page use.
struct View<'a> {
    page: &'a Page<'a>,
    plan: &'a Plan,
    draft: Draft,
    shape: String,
    wf: Workflow,
    team: Vec<Member>,
    members: Vec<Member>,
    /// The index of the card in the panel.
    selected: usize,
}

impl View<'_> {
    /// The page with another card, or another tab of the panel.
    fn href(&self, item: usize, tab: &str, edit: bool) -> String {
        self.page.href(&Params { item, tab: tab.into(), edit, ..self.page.params.clone() })
    }

    /// The values of a write of the card `item`, from 1. 0 = the whole plan.
    fn values(&self, item: usize, field: &str, more: &Value) -> String {
        let mut values =
            json!({ "plan": self.plan.id, "shape": self.shape, "item": item, "seen": self.page.params.seen });
        if !field.is_empty() {
            values["field"] = field.into();
        }
        for (name, value) in more.as_object().into_iter().flatten() {
            values[name] = value.clone();
        }
        values.to_string()
    }

    /// The name of the draft of a text in the browser.
    fn key(&self, item: usize, field: &str) -> String {
        format!("plan:{}:{}:{item}:{field}", self.plan.id, self.shape)
    }

    fn member(&self, id: Option<i64>) -> Option<&Member> {
        self.members.iter().find(|m| Some(m.id) == id && m.archived_at.is_none())
    }

    fn names(&self) -> Names<'_> {
        Names { config: self.page.config, members: &self.members }
    }

    fn render(&self, text: &str) -> Html {
        let card = |card: &str| self.page.card(card);
        render(text, &Links { card: &card, files: &[] })
    }
}

/// The page of a plan that is not approved.
pub(crate) fn content(page: &Page, live: &Live, plan: &Plan, plans: &[PlanProgress]) -> Result<Html, Error> {
    let talk = talk_of(page.svc, plan)?;
    let runs = talk.as_ref().is_some_and(|s| s.running);
    let draft = plan.draft();
    let (label, tone) = draft::state(plan, &draft, runs);
    let ready = plan.state == PlanState::Ready;
    let top = html! {
        header.plan-top {
            div.line {
                (back(page))
                h2.name title=(plan.goal) { "#" (plan.id) " " (goal_line(plan)) }
                (badge(&label, tone))
                span.space {}
                (discard_button(plan))
            }
            @if ready { p.muted.small { (draft::facts(&draft)) } }
        }
    };
    if !ready {
        let main = match (plan.state, &talk) {
            (PlanState::Failed, _) => html! {
                div.nothing { (icon("triangle-alert")) strong { (NO_PLAN) } p.muted { (plan.reason) } p.line { (retry_buttons(plan)) } }
            },
            (_, Some(s)) => talk::content(page, live, s.id)?.1,
            _ => html! { p.muted.pad { "The agent starts…" } },
        };
        return Ok(html! { div.plans.plan { (top) (main) } });
    }
    let count = draft.items.len();
    let view = View {
        page,
        plan,
        shape: shape(&draft),
        selected: page.params.item.clamp(1, count.max(1)) - 1,
        draft,
        wf: page.svc.workflow(&plan.project)?,
        team: page.svc.team(&plan.project)?,
        members: page.svc.all_members()?,
    };
    let tab = page.params.tab.as_str();
    let tabs = [("", "Card"), (WHOLE, "Plan"), (AGENT, "Agent")];
    let panel = match (tab, &talk) {
        (AGENT, Some(s)) => talk::content(page, live, s.id)?.1,
        (AGENT, None) => html! {
            p.muted.pad { "The conversation of the agent is not here any more. \"Ask for changes\" starts the agent again." }
        },
        (WHOLE, _) => html! { div.panel-body { (whole(&view)) } },
        _ => html! { div.panel-body { (card(&view)) } },
    };
    // On a phone, the panel shows in place of the stages.
    let open = page.params.item > 0 || !tab.is_empty();
    Ok(html! {
        div.plans.plan {
            (top)
            (notes(&view, runs))
            div.draft data-open[open] {
                (stages(&view))
                aside.panel aria-label="Panel" {
                    nav.line aria-label="Panel" {
                        a.icon-button.to-stages href=(view.href(0, "", false)) title="Stages" { (icon("chevron-left")) }
                        div.segments {
                            @for (name, label) in tabs {
                                a.segment href=(view.href(view.selected + 1, name, false))
                                    aria-current=[(tab == name).then_some("true")] { (label) }
                            }
                        }
                    }
                    (panel)
                }
            }
            (footer(&view, runs, plans))
        }
    })
}

fn notes(v: &View, runs: bool) -> Html {
    let row = |note: &Note| {
        let (mark, tone, button) = match note {
            Note::Working => {
                let see = html! { a.button.quiet href=(v.href(v.selected + 1, AGENT, false)) { "Show the agent" } };
                ("loader-circle", Tone::Accent, see)
            }
            Note::Stopped => ("info", Tone::Question, html! {}),
            Note::Newer => {
                let values = json!({ "plan": v.plan.id }).to_string();
                let replace = html! { button.button type="button" data-post="/do/draft-new" data-values=(values) { "Use the new draft" } };
                ("info", Tone::Question, replace)
            }
            Note::Changes(_) => {
                let seen = Params { seen: v.plan.revision, ..v.page.params.clone() };
                ("list-ordered", Tone::Accent, html! { a.button.quiet href=(v.page.href(&seen)) { "Got it" } })
            }
            Note::LeftOut(_) => ("triangle-alert", Tone::Question, html! {}),
        };
        html! {
            p.bar.line { span class=(format!("tone {}", tone_class(tone))) { (icon(mark)) } span.name { (note.text()) } (button) }
        }
    };
    html! { @for note in draft::notes(v.plan, &v.draft, runs, v.page.params.seen) { (row(&note)) } }
}

// ---- The stages

fn stages(v: &View) -> Html {
    html! {
        div.stages {
            @for (stage, rows) in draft::grid(&v.draft).iter().enumerate() {
                section.stage aria-label={ "Stage " (stage + 1) } {
                    h3.line {
                        "Stage " (stage + 1) span.count.c-muted { (rows.len()) }
                        span.space {}
                        small.muted { (draft::stage_note(stage)) }
                    }
                    ul { @for i in rows { (stage_card(v, *i)) } }
                }
            }
            button.button.quiet type="button" data-post="/do/draft" data-values=(v.values(0, "add", &json!({}))) {
                (icon("plus")) "Add a card"
            }
        }
    }
}

fn stage_card(v: &View, i: usize) -> Html {
    let d = &v.draft.items[i];
    let title = plain_title(&d.item.title);
    let waits = d.item.waits_on.iter().map(usize::to_string).collect::<Vec<_>>().join(", ");
    let marks = draft::marks(v.plan, &v.draft, v.selected, i);
    html! {
        li.stage-card.selected[i == v.selected].faint[d.skip] {
            p.line.muted.small {
                button.icon-button type="button" role="checkbox" aria-checked=(!d.skip) data-post="/do/draft"
                    title=(if d.skip { "Create this card" } else { "Leave this card out" })
                    data-values=(v.values(i + 1, "skip", &json!({ "on": !d.skip }))) {
                    (icon(if d.skip { "square" } else { "square-check" }))
                }
                span.reference { (i + 1) }
                @if let Some(p) = d.item.priority { (priority_bars(p)) }
                span.space {}
                @if !d.comment.trim().is_empty() { span title="It has a comment for the agent" { (icon("message-square")) } }
            }
            a.cover href=(v.href(i + 1, "", v.page.params.edit)) {
                @if title.is_empty() { span.muted { "No title" } } @else { (title) }
            }
            @if !marks.is_empty() { p.line.small { @for (text, tone) in marks { (badge(text, tone)) } } }
            @if !d.item.tags.is_empty() { p.line.small { (tags(&d.item.tags)) } }
            // An archived member does not get the card (P-135).
            @if v.member(d.item.member).is_some() || !waits.is_empty() {
                p.line.muted.small {
                    @if v.member(d.item.member).is_some() { (icon("circle-user")) (v.names().agent("", d.item.member)) }
                    span.space {}
                    @if !waits.is_empty() { span title="The cards that it waits for" { (icon("link")) (waits) } }
                }
            }
        }
    }
}

fn tags(tags: &[String]) -> Html {
    html! { @for tag in tags { span.pill.(theme::class(Some(palette::tag_color(tag)))) { (tag) } } }
}

// ---- The panel

fn section(label: &str, content: Html) -> Html {
    html! { section { h3.section { (label) } (content) } }
}

/// A form whose fields save themselves (`data-saves`).
fn field_form(v: &View, item: usize, id: &str, fields: Html) -> Html {
    html! {
        // Another card or another draft has other fields: a text that is not saved does not go to it.
        form.fields id={ (id) "-" (item) "-" (v.shape.replace([':', '.'], "-")) } data-saves data-post="/do/draft"
            data-values=(v.values(item, "", &json!({}))) { (fields) }
    }
}

fn card(v: &View) -> Html {
    let i = v.selected;
    let Some(d) = v.draft.items.get(i) else { return html! { p.muted { "The plan has no cards." } } };
    let n = i + 1;
    let edit = v.page.params.edit;
    // A move exchanges the card with its neighbor of the same stage.
    let (stage, above, below) = draft::neighbors(&v.draft, i);
    let remove = [("plan", v.plan.id.to_string()), ("shape", v.shape.clone()), ("item", n.to_string())];
    let remove: Vec<_> = remove.iter().map(|(name, value)| (*name, value.as_str())).collect();
    let changed = draft::before_and_after(v.plan, &v.draft, i).map(|(before, after)| {
        let text = |item: &PlanItem, all: &[PlanItem]| {
            let mut text = draft::lines(item, all);
            text.extend(v.members.iter().find(|m| Some(m.id) == item.member).map(|m| format!("Member {}", m.name)));
            text.extend(reviewers::choice_line(&v.wf, &v.team, item.reviewers.as_ref()));
            text
        };
        draft::changed_lines(&text(before, &v.plan.previous), &text(after, &v.plan.items))
    });
    html! {
        p.line {
            span.muted.small { "Card " (n) " · Stage " (stage + 1) }
            span.space {}
            @if edit { a.button href=(v.href(n, "", false)) { "Done" } }
            @else { a.button.quiet href=(v.href(n, "", true)) { (icon("pencil")) "Edit" } }
            button.icon-button type="button" popovertarget="draft-card-menu" title="More" { (icon("ellipsis")) }
            div #draft-card-menu.menu.under popover {
                @for (label, mark, field, other) in [("Move up", "arrow-up", "up", above), ("Move down", "arrow-down", "down", below)] {
                    button.menu-item type="button" disabled[other.is_none()] data-post="/do/draft"
                        data-values=(v.values(n, field, &json!({ "on": edit }))) { (icon(mark)) span.name { (label) } }
                }
                button.menu-item type="button" data-layer=(address::with("/layer/draft-remove", &remove)) {
                    (icon("trash")) span.name { "Remove the card…" }
                }
            }
        }
        @if edit { (fields(v, i, d)) } @else { (reading(v, i, d)) }
        @if let Some(lines) = changed {
            (section("What the agent changed", html! {
                div.changes.small { @for (new, line) in &lines {
                    span.(if *new { "add" } else { "del" }) { (if *new { "+ " } else { "− " }) (line) }
                } }
            }))
        }
        (sent(v.plan.asked.as_ref().map_or("", |asked| asked.comment_on(d))))
        (section("Comment for the agent", field_form(v, n, "draft-comments", html! {
            textarea #draft-comment name="comment" rows="3" placeholder="What must change in this card?" aria-label="Comment for the agent"
                data-draft=(v.key(n, "comment")) { (d.comment) }
        })))
    }
}

/// The comment that the agent has and did not answer yet.
fn sent(text: &str) -> Html {
    html! { @if !text.is_empty() { (section("Sent to the agent", html! { p.sent.muted { (text) } })) } }
}

/// The card as text.
fn reading(v: &View, i: usize, d: &DraftItem) -> Html {
    let item = &d.item;
    let title = plain_title(&item.title);
    let needed = draft::needed_by(&v.draft.items, i);
    html! {
        div {
            h2 { @if title.is_empty() { span.muted { "No title" } } @else { (title) } }
            @if item.priority.is_some() || !item.tags.is_empty() {
                p.line { @if let Some(p) = item.priority { (priority_bars(p)) } (tags(&item.tags)) }
            }
        }
        // A project with no team shows no member (P-138).
        @if item.member.is_some() || !v.team.is_empty() {
            (section("Member", html! { p { (member_name(v, item)) } (archived_note(v, item)) }))
        }
        (section("Reviewers", html! {
            @let (label, note) = reviewers::summary(&v.wf, &v.team, item.reviewers.as_ref());
            p { (label) } @if let Some(note) = note { p.muted.small { (note) } }
            (warnings(v, item))
        }))
        @if item.description.trim().is_empty() { p.muted { "No description." } } @else { (v.render(&item.description)) }
        @if !item.steps.is_empty() {
            (section("Steps", html! { ul.plain-steps { @for step in &item.steps { li { (step) } } } }))
        }
        @if !item.waits_on.is_empty() { (section("Waits for", links(v, &item.waits_on))) }
        @if !needed.is_empty() { (section("Needed by", links(v, &needed))) }
    }
}

/// The cards at `positions`.
fn links(v: &View, positions: &[usize]) -> Html {
    html! {
        ul.subtasks {
            @for n in positions {
                @if let Some(d) = v.draft.items.get(n - 1) {
                    li { a.card-link href=(v.href(*n, "", false)) {
                        span.muted { (n) } @if d.skip { s.muted { (d.item.title) } } @else { span.name { (d.item.title) } }
                    } }
                }
            }
        }
    }
}

fn member_name(v: &View, item: &PlanItem) -> String {
    v.member(item.member).map_or("No member".to_string(), |m| v.names().agent("", Some(m.id)))
}

/// Why a card with an archived member has no member.
fn archived_note(v: &View, item: &PlanItem) -> Html {
    let archived = v.members.iter().find(|m| Some(m.id) == item.member && m.archived_at.is_some());
    html! {
        @if let Some(m) = archived { p.muted.small { (m.name) " is archived. The workflow decides who does the card." } }
    }
}

fn warnings(v: &View, item: &PlanItem) -> Html {
    let name = |id| v.members.iter().find(|m| m.id == id).map(|m| m.name.clone());
    let missing = reviewers::missing_reviewers(&v.wf, &v.team, item.reviewers.as_ref(), name);
    let others = v.wf.draft_reviewers(item, &v.team).warnings;
    html! {
        @for text in missing.into_iter().chain(others.iter().map(reviewers::warning_text)) { p.warning { (text) } }
    }
}

/// The fields of the card.
fn fields(v: &View, i: usize, d: &DraftItem) -> Html {
    let (item, n) = (&d.item, i + 1);
    let set = |field: &str, more: Value| v.values(n, field, &more);
    let choice = item.reviewers.as_ref();
    let waits = draft::wait_options(&v.draft.items, i);
    let row = |label: &str, picked: bool, values: String| {
        html! {
            button.menu-item type="button" role="menuitemradio" aria-checked=(picked) data-post="/do/draft" data-values=(values) {
                (icon(if picked { "check" } else { "circle-user" })) span.name { (label) }
            }
        }
    };
    let texts = html! {
        label for="draft-title" { "Title" }
        input #draft-title name="title" value=(item.title) autocomplete="off" data-draft=(v.key(n, "title"));
        label for="draft-description" { "Description" }
        textarea #draft-description name="description" rows="8" data-draft=(v.key(n, "description")) { (item.description) }
        label for="draft-steps" { "Steps" }
        textarea #draft-steps name="steps" rows="3" placeholder="One step on each line" data-draft=(v.key(n, "steps")) {
            (item.steps.join("\n"))
        }
        label for="draft-tags" { "Tags" }
        input #draft-tags name="tags" value=(item.tags.join(", ")) placeholder="Tags, with commas" autocomplete="off"
            data-draft=(v.key(n, "tags"));
    };
    html! {
        (field_form(v, n, "draft-texts", texts))
        @if item.member.is_some() || !v.team.is_empty() {
            (section("Member", html! {
                @let current = v.member(item.member).map(|m| m.id);
                button.button type="button" popovertarget="draft-member" { (icon("circle-user")) (member_name(v, item)) (icon("chevron-down")) }
                div #draft-member.menu.under popover {
                    (row("No member", current.is_none(), set("member", json!({ "text": "" }))))
                    @for m in &v.team {
                        (row(&v.names().agent("", Some(m.id)), current == Some(m.id), set("member", json!({ "text": m.id }))))
                    }
                }
                (archived_note(v, item))
            }))
        }
        (section("Reviewers", html! {
            p.line {
                (reviewers_menu(&v.wf, &v.team, choice, "/do/draft", &|id, on| match id {
                    Some(id) => set("reviewer", json!({ "text": id, "on": on })),
                    None => set("reviewers", json!({})),
                }))
                @if v.draft.items.len() > 1 {
                    button.button.quiet type="button" title="Give these reviewers to all the cards that are not left out"
                        data-post="/do/draft" data-values=(set("reviewers-all", json!({}))) { "Apply to all cards" }
                }
            }
            (warnings(v, item))
        }))
        (section("Priority", html! {
            div.line.wraps { @for p in [None, Some(0), Some(1), Some(2), Some(3)] {
                @let label = p.map_or("None".to_string(), |p: u8| format!("P{p}"));
                button.button.primary[item.priority == p] type="button" aria-pressed=(item.priority == p) data-post="/do/draft"
                    data-values=(set("priority", json!({ "text": p }))) { (label) }
            } }
        }))
        // A card that would make a cycle is not in the list.
        @if v.draft.items.len() > 1 {
            (section("Waits for", html! {
                div.line.wraps { @for other in waits {
                    @let on = item.waits_on.contains(&other);
                    button.button.primary[on] type="button" aria-pressed=(on) title=(v.draft.items[other - 1].item.title)
                        data-post="/do/draft" data-values=(set("wait", json!({ "text": other, "on": !on }))) { (other) }
                } }
            }))
        }
    }
}

/// The goal, the decisions, the comment on the whole plan and the cards that the last draft does not have.
fn whole(v: &View) -> Html {
    let removed = v.plan.changes().1;
    html! {
        (section("Goal", html! { p.goal { (v.plan.goal) } }))
        (field_form(v, 0, "draft-plan", html! {
            label for="draft-summary" { "Decisions for all the cards" }
            textarea #draft-summary name="summary" rows="8" placeholder="What must all the agents know?"
                data-draft=(v.key(0, "summary")) { (v.draft.summary) }
            label for="draft-notes" { "Comment on the whole plan" }
            textarea #draft-notes name="notes" rows="4" placeholder="What must change in the whole plan?"
                data-draft=(v.key(0, "notes")) { (v.draft.notes) }
        }))
        (sent(v.plan.asked.as_ref().map_or("", |asked| asked.notes.trim())))
        @if !removed.is_empty() {
            (section("Removed in the last draft", html! {
                ul.removed { @for item in removed.iter().filter_map(|n| v.plan.previous.get(*n)) {
                    li { s { (item.title) } p.muted.small { (item.description) } }
                } }
            }))
        }
    }
}

// ---- The footer

fn footer(v: &View, runs: bool, plans: &[PlanProgress]) -> Html {
    let count = draft::count(&v.draft);
    let ask = draft::ask(v.plan, &v.draft, runs);
    let starts = v.wf.rule(RuleKind::Work).enabled;
    let members = v.draft.items.iter().any(|d| !d.skip && v.member(d.item.member).is_some());
    let values = json!({ "plan": v.plan.id, "shape": v.shape }).to_string();
    html! {
        form.plan-foot data-post="/do/plan-approve" data-values=(values) {
            label { "Create in " select name="status" {
                @for s in [Status::Todo, Status::Backlog] { option value=(s.as_str()) { (s.label()) } }
            } }
            label.check title=(draft::same_agent_text(v.wf.concurrency == Concurrency::Worktree, members)) {
                input type="checkbox" name="same_agent" value="true" checked[v.wf.plan_same_agent];
                "Same agent for all the cards"
            }
            (waits_menu(v.plan, plans))
            @for s in [Status::Todo, Status::Backlog] {
                p.muted.small.hint.(s.as_str()) { (draft::hints(v.plan, &v.draft, s, starts)) }
            }
            button.button type="button" disabled[!ask.ready] title=(ask.tip) data-post="/do/draft-ask" data-values=(values) { (ask.label) }
            button.button.primary disabled[count == 0] { "Create " (cards(count)) }
        }
    }
}

// ---- The writes

/// The plan and its draft, when it is the draft that the human saw.
fn read(h: &Human, id: i64, seen: &str) -> Result<(Plan, Draft), Error> {
    let plan = h.svc.plan(id)?;
    let draft = plan.draft();
    if plan.state != PlanState::Ready || shape(&draft) != seen {
        return Err(Error::Invalid(CHANGED.into()));
    }
    Ok((plan, draft))
}

#[derive(Deserialize)]
struct Change {
    plan: i64,
    shape: String,
    /// The number of the card, from 1. 0 = the whole plan.
    item: usize,
    /// What changes. `text` and `on` have its value.
    field: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    on: bool,
    /// The revision whose changes the human closed. The next page keeps it.
    #[serde(default)]
    seen: i64,
}

async fn change(State(app): Shared, Extension(who): Who, Form(f): Form<Change>) -> Response {
    write(app, who, move |h| {
        let (plan, mut draft) = read(h, f.plan, &f.shape)?;
        // The card that shows after a change of the list.
        let mut next = None;
        let mut reply = Reply::default();
        let i = f.item.wrapping_sub(1);
        if f.item == 0 {
            match f.field.as_str() {
                "summary" => draft.summary.clone_from(&f.text),
                "notes" => draft.notes.clone_from(&f.text),
                "add" if draft.items.len() >= MAX_PLAN_ITEMS => {
                    return Err(Error::Invalid(format!("a plan has at most {MAX_PLAN_ITEMS} cards")));
                }
                "add" => {
                    draft.items.push(DraftItem::default());
                    next = Some((draft.items.len(), true));
                }
                other => return Err(unknown(other)),
            }
        } else if i < draft.items.len() {
            let (_, above, below) = draft::neighbors(&draft, i);
            match f.field.as_str() {
                "up" | "down" => {
                    let other = if f.field == "up" { above } else { below };
                    let other = other.ok_or_else(|| Error::Invalid(CHANGED.into()))?;
                    swap_items(&mut draft.items, i, other);
                    next = Some((other + 1, f.on));
                }
                "remove" => {
                    remove_item(&mut draft.items, i);
                    next = Some((f.item.min(draft.items.len()), false));
                }
                "reviewers-all" => {
                    draft::apply_reviewers(&mut draft.items, i);
                    reply = Reply::toast("Reviewers applied to all the cards".into());
                }
                "wait" => {
                    let n = f.text.parse().unwrap_or(0);
                    if !draft::wait_options(&draft.items, i).contains(&n) {
                        return Err(Error::Invalid(format!("card {} cannot wait for card {n}", f.item)));
                    }
                    let waits = &mut draft.items[i].item.waits_on;
                    waits.retain(|other| *other != n);
                    waits.extend(f.on.then_some(n));
                }
                _ => change_card(h, &plan, &mut draft.items[i], &f)?,
            }
        } else {
            return Err(Error::Invalid(CHANGED.into()));
        }
        // With no change of the human, the next draft of the agent takes its place.
        let same = plan.agent_draft() == draft;
        h.svc.save_draft(&Actor::Human, f.plan, (!same).then_some(&draft))?;
        if let Some((item, edit)) = next {
            let view = Params { plan: f.plan, item, edit, seen: f.seen, ..Params::view(PLANS) };
            reply.open = Some(view.href(&address::project(&plan.project)));
        }
        Ok(reply)
    })
    .await
}

fn unknown(field: &str) -> Error {
    Error::Invalid(format!("unknown field '{field}'"))
}

/// A change of one card that does not change the list.
fn change_card(h: &Human, plan: &Plan, d: &mut DraftItem, f: &Change) -> Result<(), Error> {
    let item = &mut d.item;
    match f.field.as_str() {
        "title" => item.title = one_line(&f.text),
        "description" => item.description.clone_from(&f.text),
        "steps" => item.steps = draft::steps(&f.text),
        "tags" => item.tags = split_list(&f.text),
        "comment" => d.comment.clone_from(&f.text),
        "priority" => item.priority = if f.text.is_empty() { None } else { Some(parse_priority(&f.text)?) },
        "skip" => d.skip = f.on,
        "member" if f.text.is_empty() => item.member = None,
        "member" => {
            let team = h.svc.team(&plan.project)?;
            let member = team.iter().find(|m| m.id.to_string() == f.text);
            item.member = Some(member.ok_or_else(|| Error::NotFound("this member is not in the team".into()))?.id);
        }
        "reviewers" => item.reviewers = None,
        "reviewer" => {
            let (wf, team) = (h.svc.workflow(&plan.project)?, h.svc.team(&plan.project)?);
            let id = f.text.parse().map_err(|_| unknown(&f.text))?;
            item.reviewers = Some(reviewers::toggle(&wf, &team, item.reviewers.as_ref(), id, f.on));
        }
        other => return Err(unknown(other)),
    }
    Ok(())
}

#[derive(Deserialize)]
struct Remove {
    plan: i64,
    shape: String,
    item: usize,
}

async fn ask_remove(State(app): Shared, Extension(who): Who, Query(q): Query<Remove>) -> Response {
    page(app, who, move |_, _| {
        // The agent can send a new draft while the question is open: the write has the shape too.
        let values = json!({ "plan": q.plan, "shape": q.shape, "item": q.item, "field": "remove" });
        let heading = format!("Remove card {} from the plan?", q.item);
        Ok(confirm(&heading, REMOVE_NOTE, "Remove", true, ("/do/draft", &values)))
    })
    .await
}

#[derive(Deserialize)]
struct Id {
    plan: i64,
}

async fn use_new(State(app): Shared, Extension(who): Who, Form(f): Form<Id>) -> Response {
    write(app, who, move |h| {
        let plan = h.svc.save_draft(&Actor::Human, f.plan, None)?;
        Ok(Reply { open: Some(plan_address(&plan.project, plan.id)), ..Default::default() })
    })
    .await
}

#[derive(Deserialize)]
struct Shown {
    plan: i64,
    shape: String,
}

async fn ask(State(app): Shared, Extension(who): Who, Form(f): Form<Shown>) -> Response {
    let exe = app.computer.exe.clone();
    write(app, who, move |h| {
        let config = h.agents_config()?;
        let (plan, draft) = read(h, f.plan, &f.shape)?;
        let runs = talk_of(h.svc, &plan)?.is_some_and(|s| s.running);
        if !draft::ask(&plan, &draft, runs).ready {
            return Err(Error::Invalid("There is nothing new for the agent.".into()));
        }
        if !runs && plan.chat.is_none() {
            check_talks(h.svc, &config, &plan.choice)?;
        }
        let plan = h.svc.ask_plan_changes(&Actor::Human, f.plan, &draft)?;
        let launcher = Launcher { home: h.home.to_path_buf(), exe, config: &config };
        launcher.ask_plan(h.svc, &plan, PromptKind::PlanChanges, plan.can_continue)?;
        let view = Params { plan: plan.id, tab: AGENT.into(), ..Params::view(PLANS) };
        Ok(Reply { open: Some(view.href(&address::project(&plan.project))), ..Default::default() })
    })
    .await
}

#[derive(Deserialize)]
struct Approve {
    plan: i64,
    shape: String,
    status: String,
    #[serde(default)]
    same_agent: bool,
}

async fn approve(State(app): Shared, Extension(who): Who, Form(f): Form<Approve>) -> Response {
    write(app, who, move |h| {
        let (plan, draft) = read(h, f.plan, &f.shape)?;
        if let Some(i) = draft::without_title(&draft) {
            let view = Params { plan: plan.id, item: i + 1, edit: true, ..Params::view(PLANS) };
            let open = Some(view.href(&address::project(&plan.project)));
            return Ok(Reply { error: Some(format!("Card {} has no title", i + 1)), open, ..Default::default() });
        }
        let status = Status::parse(&f.status)?;
        let items = draft.selected();
        let tasks = h.svc.approve_plan(&Actor::Human, plan.id, &draft.summary, &items, status, f.same_agent)?;
        // The own conversation of the plan has no more work. A conversation of the project continues.
        if plan.chat.is_none()
            && let Some(s) = talk_of(h.svc, &plan)?.filter(|s| s.running && s.acp)
        {
            h.svc.send_acp(s.id, AcpRequestKind::Close, "").or_log("plan.close_talk");
        }
        let open = Some(plan_address(&plan.project, plan.id));
        Ok(Reply { open, ..Reply::toast(format!("Created {}", cards(tasks.len()))) })
    })
    .await
}
