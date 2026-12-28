//! The dialog of a card, over its board. A property saves at once. The texts save with "Save": the browser keeps
//! a text that is not saved, also when the page loads again.

use std::path::Path;

use kartaro_app::chart;
use kartaro_app::marks::{self, Names};
use kartaro_app::reviewers;
use kartaro_app::text::plain_title;
use kartaro_core::journal::OrLog;
use kartaro_core::{AgentChoice, CardReviewers, Error, Member, Status, Task, TaskDetail, Workflow, open_question};
use maud::{Html, html};
use serde_json::json;

use crate::activity;
use crate::address;
use crate::agents::{self, Agents};
use crate::code;
use crate::command::Run;
use crate::git::{self, Branches};
use crate::markdown::{Links, render};
use crate::plans::plan_address;
use crate::question;
use crate::shell::Page;
use crate::ui::{avatar, icon, menu_row, priority_bars, status_class, status_icon};

/// The form of the texts of the card. Its fields are in more than one part of the dialog.
const FORM: &str = "card-form";

/// The title of the document and the dialog.
pub(crate) fn dialog(page: &Page, agents: &Agents, home: &Path, reference: &str) -> Result<(String, Html), Error> {
    let d = page.svc.task_detail(reference)?;
    let t = &d.task;
    let card = t.reference.as_str();
    let address = |card: &str| page.card(card);
    let links = Links { card: &address, files: &d.attachments };
    let open = open_question(t.status, &d.comment_list);
    // The script marks the card as seen. The value lets it try one time for each state of the board.
    let unread = if page.overview.unread.contains(&t.id) { Some(page.svc.last_seq()?) } else { None };
    let panel = code::panel(page, &d);
    let branches = Branches::read(page.svc);
    let html = html! {
        // `app.js` opens it over the page. Escape follows the link "Close". Each card has its own ID, so the
        // text of one card does not go to the next one.
        dialog.dialog.card-dialog.with-code[panel.is_some()] id={ "dialog-" (t.id) } data-modal tabindex="-1" data-card=(card) data-status=(t.status.as_str())
            data-unread=[unread] aria-label={ (card) " " (t.title) } {
            header {
                span.status.(status_class(t.status)) { (status_icon(t.status)) (t.status.label()) }
                span.mono.muted { (card) }
                span.muted.name { (project_name(page, &t.project)) }
                span.space {}
                (code::toggle(&d, page.code.0))
                button.icon-button type="button" title="More" data-layer=(address::with("/layer/card", &[("card", card)])) {
                    (icon("ellipsis"))
                }
                a.icon-button href=(page.href(&page.params)) data-close aria-label="Close" title="Close" { (icon("x")) }
            }
            div.scroll {
                @if let Some(q) = open { section.asked { (question::form(card, q, "dialog", &links)) } }
                (texts(&d, &links))
                (activity::attachments(&d))
                (properties(page, &d))
                (agents::sections(page, &d, agents, home))
                (git::sections(page.svc, t, d.plan.as_ref().map(|p| p.id), &branches))
                (timeline(page, t))
                (activity::section(&d, &links, page.now))
            }
            @if let Some(panel) = panel { (panel) }
            (footer(page, &d, &branches))
        }
    };
    Ok((format!("{card} {}", plain_title(&t.title)), html))
}

fn project_name<'a>(page: &'a Page, key: &'a str) -> &'a str {
    page.projects.iter().find(|p| p.key == key).map_or(key, |p| &p.name)
}

/// A key for the text that the human did not save.
fn draft(field: &str, card: &str) -> String {
    format!("{field}:{card}")
}

fn texts(d: &TaskDetail, links: &Links) -> Html {
    let t = &d.task;
    let card = t.reference.as_str();
    html! {
        form #(FORM) data-post="/do/card" data-values=(json!({ "card": card }).to_string()) data-changes {}
        textarea.title-field form=(FORM) name="title" rows="1" aria-label="Title" data-line
            data-draft=(draft("title", card)) { (t.title) }
        div.description {
            div.segments role="group" aria-label="Description" {
                button.segment type="button" data-run="write" { "Edit" }
                button.segment type="button" data-run="preview" { "Preview" }
            }
            textarea form=(FORM) name="description" rows="5" placeholder="Description (Markdown)" aria-label="Description"
                data-files data-draft=(draft("description", card)) { (t.description) }
            div.preview {
                @if t.description.trim().is_empty() { p.muted { "No description." } } @else { (render(&t.description, links)) }
            }
            // The script puts the text that is not saved in it.
            div.unsaved-preview data-own {}
        }
    }
}

fn property(mark: &str, label: &str, value: Html) -> Html {
    html! { div.label { (icon(mark)) (label) } div.value { (value) } }
}

/// A button with a menu under it.
fn menu(id: &str, label: Html, rows: Html) -> Html {
    html! {
        button.button.quiet type="button" popovertarget=(id) { (label) (icon("chevron-down")) }
        div.menu.under id=(id) popover { (rows) }
    }
}

fn properties(page: &Page, d: &TaskDetail) -> Html {
    let t = &d.task;
    let card = t.reference.as_str();
    let wf = page.svc.workflow(&t.project).or_log("read.workflow").unwrap_or_default();
    let members = page.svc.all_members().or_log("read.members").unwrap_or_default();
    let names = Names { config: page.config, members: &members };
    let text = |name: &str, value: String, hint: &str| {
        html! {
            input form=(FORM) name=(name) value=(value) placeholder=(hint) autocomplete="off" aria-label=(name)
                data-draft=(draft(name, card));
        }
    };
    let priority = |p: Option<u8>| p.map_or("None".to_string(), |p| format!("P{p}"));
    html! {
        h3.section { "Properties" }
        div.properties.fields {
            (property("circle-dashed", "Status", menu("card-status", html! {
                span.status.(status_class(t.status)) { (status_icon(t.status)) (t.status.label()) }
            }, html! {
                @for s in Status::ALL {
                    @let mark = if s == t.status { "check" } else { marks::status_icon(s) };
                    (menu_row(mark, s.label(), &Run::Post("/do/move", json!({ "cards": card, "status": s.as_str() }))))
                }
            })))
            (property("flag", "Priority", menu("card-priority", html! {
                @if let Some(p) = t.priority { (priority_bars(p)) }
                (priority(t.priority))
            }, html! {
                @for p in [None, Some(0), Some(1), Some(2), Some(3)] {
                    (menu_row(if p == t.priority { "check" } else { "flag" }, &priority(p),
                        &Run::Post("/do/priority", json!({ "cards": card, "priority": p }))))
                }
            })))
            (property("circle-user", "Owner", html! {
                @if let Some(owner) = &t.owner {
                    span.line { (avatar(owner)) (owner) }
                    button.button.quiet type="button" title="Release to Todo" data-post="/do/move"
                        data-values=(json!({ "cards": card, "status": Status::Todo.as_str() }).to_string()) {
                        (icon("corner-up-left")) "Release"
                    }
                } @else { span.muted { "Nobody" } }
            }))
            (property("user", "Human only", html! {
                button.switch type="button" role="switch" aria-checked=(t.human) aria-label="Human only" data-post="/do/human"
                    data-values=(json!({ "card": card, "on": !t.human }).to_string()) {}
            }))
            // The agent of a card has no use without a workflow.
            @if t.agent.is_some() || wf.enabled() {
                (property("bot", "Agent", html! {
                    button.button.quiet type="button" data-layer=(address::with("/layer/agent", &[("card", card)])) {
                        (agent_text(&names, &members, t.agent.as_ref())) (icon("chevron-down"))
                    }
                }))
            }
            (property("users", "Reviewers", reviewers_field(page, d, &wf)))
            (property("tag", "Tags", text("tags", t.tags.join(", "), "bug, ux")))
            (property("link", "Waits on", html! {
                (text("waits_on", t.waits_on.join(", "), &format!("{0}#3, {0}#7", t.project)))
                @if !t.waits_on.is_empty() { span.line { @for own in &t.waits_on { (link(page, own)) } } }
                @if t.waiting {
                    @let plans = t.plans_text();
                    span.warning {
                        @if plans.is_empty() { "Waits on tasks or subtasks that are not finished" }
                        @else { "Waits on " (plans) }
                    }
                }
            }))
            (property("list-checks", "Steps", steps(d)))
            @if let Some(plan) = &d.plan {
                (property("list-ordered", "Plan", html! {
                    span title=(plan.goal) {
                        a.card-link href=(plan_address(&t.project, plan.id)) {
                            "#" (plan.id) " " (plan.goal.lines().next().unwrap_or_default())
                        }
                        span.muted { " · card " (plan.position) " of " (plan.total) }
                    }
                }))
            }
            @if t.children.1 == 0 {
                (property("corner-down-right", "Parent", html! {
                    (text("parent", t.parent.clone().unwrap_or_default(), &format!("{}#3", t.project)))
                    @if let Some(parent) = &t.parent { span.line { (link(page, parent)) } }
                }))
            }
            @if t.parent.is_none() { (property("list-tree", "Subtasks", subtasks(page, d))) }
            @if !d.blocks.is_empty() {
                (property("hash", "Blocks", html! {
                    span.line { @for b in &d.blocks { a.card-link href=(page.card(&b.reference)) { (status_icon(b.status)) (b.reference) } } }
                }))
            }
        }
    }
}

fn link(page: &Page, card: &str) -> Html {
    html! { a.card-link href=(page.card(card)) { (card) } }
}

fn agent_text(names: &Names, members: &[Member], choice: Option<&AgentChoice>) -> Html {
    let Some(choice) = choice else { return html! { "By the workflow" } };
    // A member brings its own agent and options (P-138).
    let member = choice.member.and_then(|id| members.iter().find(|m| m.id == id));
    let used = member.map_or(choice, |m| &m.choice);
    let options = used.options();
    html! {
        @if let Some(m) = member { (icon("circle-user")) (m.name) " · " }
        (names.cli(&used.agent))
        @if !options.is_empty() { span.muted { (options) } }
    }
}

/// The phases of the card on a time axis (G-185). A card that no agent started has none.
fn timeline(page: &Page, t: &Task) -> Html {
    let line = page.svc.card_timeline(t.id).or_log("read.card_timeline");
    let rows = line.map(|line| chart::card_rows(&t.reference, t.status, &line)).unwrap_or_default();
    html! { @if !rows.is_empty() { h3.section { "Timeline" } (crate::chart::chart(page, &rows, true)) } }
}

/// The menu of the reviewers of a card or of a card of a draft (P-142). `values` makes the values of the write `path`
/// from a reviewer and its new state. No reviewer = the default of the project.
pub(crate) fn reviewers_menu(
    wf: &Workflow,
    team: &[Member],
    choice: Option<&CardReviewers>,
    path: &str,
    values: &dyn Fn(Option<i64>, bool) -> String,
) -> Html {
    let (project, members) = reviewers::rows(wf, team, choice);
    let mark = |on: bool| icon(if on { "square-check" } else { "square" });
    let rows = html! {
        button.menu-item type="button" data-stay data-post=(path) data-values=(values(None, false)) {
            (mark(wf.choice_names(choice, team).is_none())) span.name { "Project default" }
        }
        @for (title, list) in [("Project", &project), ("Team", &members)] {
            @if !list.is_empty() { h4.group { (title) } }
            @for r in list {
                button.menu-item type="button" disabled[r.reviews_as.is_some()] data-stay data-post=(path)
                    data-values=(values(Some(r.id), !r.checked)) {
                    (mark(r.checked))
                    span.name { (r.label) @if let Some(own) = &r.reviews_as { " · reviews as " (own) } }
                }
            }
        }
    };
    let id = format!("reviewers{}", path.replace('/', "-"));
    menu(&id, html! { span.name { (reviewers::summary(wf, team, choice).0) } }, rows)
}

/// The reviewers of the card (P-142). Each check saves at once and has Undo.
fn reviewers_field(page: &Page, d: &TaskDetail, wf: &Workflow) -> Html {
    let t = &d.task;
    let choice = t.reviewers.as_ref();
    let Some(team) = page.svc.team(&t.project).or_log("read.team") else {
        return html! { span.error { "Cannot read the reviewers." } };
    };
    let note = reviewers::summary(wf, &team, choice).1;
    let warnings = page.svc.card_reviewers(&t.reference).or_log("read.card_reviewers").map(|r| r.warnings);
    let values = |id: Option<i64>, on: bool| {
        json!({ "card": t.reference, "id": id.unwrap_or(0), "on": on, "default": id.is_none() }).to_string()
    };
    html! {
        (reviewers_menu(wf, &team, choice, "/do/reviewers", &values))
        @if let Some(note) = note { span.muted { (note) } }
        @for warning in warnings.iter().flatten() { span.warning { (reviewers::warning_text(warning)) } }
        @if t.status == Status::Review { span.muted { "A change applies to the next review round." } }
    }
}

/// The checklist. Each change saves at once: an agent marks the steps at the same time.
fn steps(d: &TaskDetail) -> Html {
    let card = d.task.reference.as_str();
    html! {
        @if !d.task.steps.is_empty() {
            ul.steps {
                @for (i, step) in d.task.steps.iter().enumerate() {
                    @let change = |action: &str| json!({ "card": card, "action": action, "index": i, "text": step.text }).to_string();
                    li.done[step.done] {
                        button.icon-button type="button" role="checkbox" aria-checked=(step.done) aria-label=(step.text)
                            data-post="/do/step" data-values=(change(if step.done { "open" } else { "done" })) {
                            (icon(if step.done { "square-check" } else { "square" }))
                        }
                        span.name { (step.text) }
                        button.icon-button type="button" title="Remove step" data-post="/do/step" data-values=(change("remove")) {
                            (icon("x"))
                        }
                    }
                }
            }
        }
        form.add data-post="/do/step" data-values=(json!({ "card": card, "action": "add" }).to_string()) data-clear {
            input name="text" placeholder="Add a step" aria-label="Add a step" autocomplete="off" required
                data-draft=(draft("step", card));
            button.button { "Add" }
        }
    }
}

fn subtasks(page: &Page, d: &TaskDetail) -> Html {
    let t = &d.task;
    let (done, total) = t.children;
    let new = [("project", t.project.as_str()), ("status", Status::Todo.as_str()), ("parent", t.reference.as_str())];
    html! {
        @if total > 0 {
            span.muted { (done) " of " (total) " finished" }
            ul.subtasks {
                @for own in &d.subtasks {
                    li { a.card-link href=(page.card(&own.reference)) {
                        (status_icon(own.status)) (own.reference) span.name { (plain_title(&own.title)) }
                    } }
                }
            }
        }
        button.button.quiet type="button" data-layer=(address::with("/layer/new", &new)) { (icon("plus")) "Add subtask" }
    }
}

/// The reply box and the actions. They do not scroll (G-121).
fn footer(page: &Page, d: &TaskDetail, branches: &Branches) -> Html {
    let t = &d.task;
    let card = t.reference.as_str();
    let review = t.status == Status::Review;
    let approve = branches.approve(t);
    let can_revert = t.status == Status::Done && page.svc.can_revert(card).is_ok();
    html! {
        footer.reply {
            p.unsaved {
                span.muted { "Unsaved changes" }
                button.button.quiet type="button" data-run="discard" { "Discard" }
                button.button form=(FORM) { (icon("check")) "Save" }
            }
            form #reply-form data-post="/do/comment" data-values=(json!({ "card": card }).to_string()) data-clear {
                textarea #reply name="comment" rows="2" placeholder="Write a comment" aria-label="Comment" data-files
                    data-draft=(draft("reply", card)) {}
                div.line {
                    label.button.quiet title="Attach files (10 MB at most)" {
                        (icon("paperclip")) span.wide { "Attach" }
                        input.hidden-input type="file" multiple data-attach;
                    }
                    span.space {}
                    button.button { "Comment" }
                    @if review {
                        button.button name="action" value="changes" title="Request changes (Shift+R)" {
                            (icon("message-square")) "Request changes"
                        }
                        button.button.primary type="button" title={ (approve) " (Shift+A)" }
                            data-post="/do/approve" data-values=(json!({ "card": card }).to_string()) {
                            (icon("check")) (approve)
                        }
                    }
                    @if can_revert {
                        button.button type="button" data-layer=(address::with("/layer/revert", &[("card", card)])) {
                            (icon("undo-2")) "Revert…"
                        }
                    }
                }
            }
        }
    }
}
