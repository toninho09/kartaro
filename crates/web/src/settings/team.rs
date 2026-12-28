//! The page Team of a project (P-132, P-145): the members, and the notes that each member keeps.

use axum::Extension;
use axum::extract::{Form, Query, State};
use axum::response::Response;
use kartaro_app::marks::Names;
use kartaro_app::settings::{uses_routes, uses_text};
use kartaro_app::workflow::member_agent_text;
use kartaro_core::config::Config;
use kartaro_core::{
    Actor, AgentChoice, Error, HUMAN, MAX_MEMORY_BYTES, Member, MemberDraft, MemberNote, NoteAction, NoteChange,
    Project, Service, age,
};
use maud::{Html, html};
use serde::Deserialize;
use serde_json::json;

use super::{Setting, To, Who, group, tab};
use crate::actions::{Human, Reply, write};
use crate::address::{self, Params};
use crate::agents::with_agents;
use crate::layer::{Choice, agent_fields, confirm, form_dialog};
use crate::shell::Page;
use crate::ui::{avatar, icon};
use crate::{Shared, page};

const MEMBER: &str = "member";
const RESERVE: &str = "reserve";

pub(super) fn content(page: &Page, p: &Project) -> Result<Html, Error> {
    let (team, archived) = (page.svc.team(&p.key)?, page.svc.archived_team(&p.key)?);
    // The address of the memory of a member has its ID in `item`.
    if page.params.item != 0 {
        let id = page.params.item as i64;
        let own = team.iter().chain(&archived).find(|m| m.id == id);
        return memory(page, p, own.ok_or_else(|| Error::NotFound("this member does not exist".into()))?);
    }
    let (config, members) = (with_agents(page.config), page.svc.all_members()?);
    let names = Names { config: &config, members: &members };
    let row = |m: &Member| member_row(page, p, &names, m);
    Ok(html! {
        (group("users", "Members", &html! {
            p.muted.small { "A member is an agent with its own guideline and its own memory. A card, a stage or a schedule can use it." }
            @for m in &team { (row(m)) }
            div.setting { button.button type="button" data-layer=(layer("/layer/member", &p.key, 0, MEMBER)) { (icon("plus")) "New member" } }
        }))
        @if !archived.is_empty() {
            details #team-archived {
                summary { "Archived (" (archived.len()) ")" }
                (group("archive", "Archived members", &html! { @for m in &archived { (row(m)) } }))
            }
        }
    })
}

fn layer(path: &str, project: &str, id: i64, of: &str) -> String {
    address::with(path, &[("project", project), ("id", &id.to_string()), ("of", of)])
}

fn member_row(page: &Page, p: &Project, names: &Names, m: &Member) -> Html {
    let (to, id) = (To(&p.key), m.id.to_string());
    let memory = page.href(&Params { item: m.id as usize, ..tab("team") });
    html! {
        div.setting {
            div.about {
                strong.line { (avatar(&m.name)) (m.name) }
                @if !m.use_for.is_empty() { p { (m.use_for) } }
                p.muted.small { (member_agent_text(names, &m.choice)) }
                @if !m.reserve.agent.is_empty() { p.muted.small { "Reserve: " (member_agent_text(names, &m.reserve)) } }
            }
            div.control {
                a.button.quiet href=(memory) { "Memory" }
                @if m.archived_at.is_some() {
                    button.button type="button" data-post="/do/setting" data-values=(to.values("member-restore", &id, "")) { "Restore" }
                } @else {
                    button.button.quiet type="button" data-layer=(to.question("member-archive", &id)) { "Archive" }
                    button.button.quiet type="button" data-layer=(layer("/layer/member", &p.key, m.id, RESERVE)) { "Reserve agent…" }
                    button.button type="button" data-layer=(layer("/layer/member", &p.key, m.id, MEMBER)) { "Edit" }
                }
            }
        }
    }
}

// ---- The dialog of a member

#[derive(Deserialize)]
pub(super) struct Of {
    project: String,
    /// 0 = a new member.
    id: i64,
    /// `MEMBER`, or `RESERVE` for its reserve agent.
    of: String,
    /// The agent of the field now. `None` = the saved one.
    agent: Option<String>,
}

fn draft(svc: &Service, id: i64) -> Result<MemberDraft, Error> {
    if id == 0 {
        return Ok(MemberDraft::default());
    }
    let m = svc.member(id)?;
    let (name, use_for, guideline) = (m.name, m.use_for, m.guideline);
    Ok(MemberDraft { name, use_for, choice: m.choice, reserve: m.reserve, guideline })
}

fn fields(svc: &Service, config: &Config, q: &Of) -> Result<Html, Error> {
    let config = with_agents(config);
    let (saved, is_reserve) = (draft(svc, q.id)?, q.of == RESERVE);
    let saved = if is_reserve { saved.reserve } else { saved.choice };
    let mut choice = q.agent.as_ref().map_or_else(|| saved.clone(), |agent| Choice::read(agent, &saved));
    if !is_reserve && choice.agent.is_empty() {
        choice = AgentChoice::of(config.default_agent());
    }
    let reload = layer("/layer/member-fields", &q.project, q.id, &q.of);
    // A member cannot be the agent of a member, so there is no team.
    agent_fields(
        svc,
        &config,
        &q.project,
        false,
        &choice,
        &reload,
        is_reserve.then_some("None: use the one of the project"),
    )
}

/// The fields of another agent.
pub(super) async fn agent_part(State(app): Shared, Extension(who): Who, Query(q): Query<Of>) -> Response {
    page(app, who, move |svc, config| fields(svc, config, &q)).await
}

pub(super) async fn dialog(State(app): Shared, Extension(who): Who, Query(q): Query<Of>) -> Response {
    page(app, who, move |svc, config| {
        let (d, is_new, is_reserve) = (draft(svc, q.id)?, q.id == 0, q.of == RESERVE);
        let body = html! {
            input type="hidden" name="project" value=(q.project);
            input type="hidden" name="id" value=(q.id);
            input type="hidden" name="of" value=(q.of);
            @if is_reserve {
                p.muted.small {
                    "Continues the work when the agent is at its usage limit. If it cannot start, the reserve agent of the project does."
                }
            } @else {
                label for="member-name" { "Name" }
                input #member-name type="text" name="name" value=(d.name) placeholder="For example: Ana" autocomplete="off" required autofocus;
                label for="member-use" { "When to use" }
                input #member-use type="text" name="use_for" value=(d.use_for) placeholder="For example: changes in the database" autocomplete="off";
                p.muted.small { "The planner reads this to suggest the member for a card." }
            }
            div.fields data-part { (fields(svc, config, &q)?) }
            @if !is_reserve {
                label for="member-guideline" { "Guideline" }
                textarea #member-guideline name="guideline" rows="6" placeholder="How this member works, and what to avoid." { (d.guideline) }
                p.muted.small { "The member gets this text when a conversation starts." }
            }
            p.muted.small { "Changes apply to the next new conversations." }
        };
        let title = match (is_reserve, is_new) {
            (true, _) => format!("Reserve agent of {}", d.name),
            (_, true) => "New member".into(),
            _ => "Edit member".into(),
        };
        let button = if is_new { "Create" } else { "Save" };
        Ok(form_dialog(&title, "/do/member", &body, &html! { button.button.primary { (button) } }))
    })
    .await
}

#[derive(Deserialize)]
pub(super) struct Saved {
    project: String,
    id: i64,
    of: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    use_for: String,
    #[serde(default)]
    guideline: String,
    #[serde(flatten)]
    choice: Choice,
}

pub(super) async fn save(State(app): Shared, Extension(who): Who, Form(f): Form<Saved>) -> Response {
    write(app, who, move |h| {
        let config = h.agents_config()?;
        let mut d = draft(h.svc, f.id)?;
        if f.of == RESERVE {
            d.reserve = match f.choice.is_empty() {
                true => AgentChoice::default(),
                false => f.choice.check(&config, &d.reserve.agent)?,
            };
        } else {
            d.choice = f.choice.check(&config, &d.choice.agent)?;
            (d.name, d.use_for, d.guideline) = (f.name, f.use_for, f.guideline);
        }
        let toast = if f.id == 0 { format!("Created {}", d.name.trim()) } else { format!("Saved {}", d.name.trim()) };
        match f.id {
            0 => drop(h.svc.create_member(&Actor::Human, &f.project, d)?),
            id => h.svc.update_member(&Actor::Human, id, d)?,
        }
        Ok(Reply::toast(toast))
    })
    .await
}

// ---- The memory of a member

/// Who wrote, for the human.
fn who(author: &str) -> &str {
    if author == HUMAN { "You" } else { author }
}

/// The name of a note in a write: its member, its ID and the time of the text that the human read.
fn note_id(n: &MemberNote) -> String {
    format!("{}.{}.{}", n.member, n.id, n.updated_at)
}

/// The member and the note of `note_id`. `None`: the note is gone.
fn read_note(svc: &Service, id: &str) -> Result<(i64, Option<MemberNote>, i64), Error> {
    let numbers: Vec<i64> = id.split('.').filter_map(|n| n.parse().ok()).collect();
    let [member, note, read] = numbers[..] else { return Err(Error::Invalid("unknown note".into())) };
    Ok((member, svc.member_notes(member)?.into_iter().find(|n| n.id == note), read))
}

fn memory(page: &Page, p: &Project, m: &Member) -> Result<Html, Error> {
    let (notes, history) = (page.svc.member_notes(m.id)?, page.svc.member_note_history(m.id)?);
    let (to, is_active) = (To(&p.key), m.archived_at.is_none());
    let size: usize = notes.iter().map(|n| n.body.len()).sum();
    let used = format!("{:.1} of {} KiB in use.", size as f64 / 1024., MAX_MEMORY_BYTES / 1024);
    let note = if is_active {
        "The member gets these notes when a conversation starts, and it writes them with no approval."
    } else {
        "The member is archived, so you can only read its memory."
    };
    Ok(html! {
        a.button.quiet.back href=(page.href(&tab("team"))) { (icon("arrow-left")) "Team" }
        (group("book-open", &format!("Memory of {}", m.name), &html! {
            p.muted.small { (note) " " (used) }
            @if notes.is_empty() { p.muted { "No notes yet." } }
            @for n in &notes {
                @let id = note_id(n);
                div.setting.wide.memory-note {
                    div.text { (n.body) }
                    p.line.muted.small {
                        span {
                            (who(&n.author)) " · " (age(n.created_at, page.now))
                            @if n.updated_at != n.created_at { " · changed " (age(n.updated_at, page.now)) }
                        }
                        span.space {}
                        @if is_active {
                            button.button.quiet type="button" data-layer=(to.question("member-note-delete", &id)) { "Delete" }
                            button.button.quiet type="button" data-layer=(to.question("member-note", &id)) { "Edit" }
                        }
                    }
                }
            }
            @if is_active {
                form.setting.wide id="set-member-note-new" data-post="/do/setting" data-clear
                    data-values=(to.values_of("member-note-add", &m.id.to_string())) {
                    textarea name="text" rows="3" placeholder="New note" aria-label="New note" data-draft={ "setting-member-note-" (m.id) } required {}
                    div.line { button.button { "Add note" } }
                }
            }
        }))
        @if !history.is_empty() {
            details #member-history {
                summary { "History (" (history.len()) ")" }
                div.group-rows { @for change in &history { (change_row(page, change)) } }
            }
        }
    })
}

fn change_row(page: &Page, change: &NoteChange) -> Html {
    let action = match change.action {
        NoteAction::Add => "added",
        NoteAction::Change => "changed",
        NoteAction::Delete => "deleted",
    };
    html! {
        div.setting.wide.memory-note {
            p.line.muted.small {
                span { (who(&change.actor)) " " (action) " a note · " (age(change.created_at, page.now)) }
                span.space {}
                // The old text is the one that the human can lose.
                @if let Some(old) = &change.old_body {
                    button.button.quiet type="button" data-run="copy" data-value=(old) { "Copy old text" }
                }
            }
            @if let Some(old) = &change.old_body { div.text { span.muted.small { "Old " } (old) } }
            @if let Some(new) = &change.new_body { div.text { span.muted.small { "New " } (new) } }
        }
    }
}

// ---- The questions and the writes

/// The dialogs of this page. `None`: the field is of another page.
pub(super) fn ask(svc: &Service, q: &Setting) -> Result<Option<Html>, Error> {
    let values = json!({ "project": q.project, "field": q.field, "item": q.item, "text": "" });
    Ok(Some(match q.field.as_str() {
        "member-archive" => {
            let m = svc.member(member_id(&q.item)?)?;
            let uses = svc.member_uses(m.id)?;
            let text = uses_text(&uses, &uses_routes(&uses, &svc.workflow(&m.project)?));
            confirm(&format!("Archive {}?", m.name), &text, "Archive", true, ("/do/setting", &values))
        }
        "member-note-delete" => {
            let note = "The member does not get it anymore. The history keeps its text.";
            confirm("Delete the note?", note, "Delete", true, ("/do/setting", &values))
        }
        "member-note" => {
            let (_, note, _) = read_note(svc, &q.item)?;
            let note = note.ok_or_else(|| Error::NotFound("The member deleted this note.".into()))?;
            let body = html! {
                input type="hidden" name="project" value=(q.project);
                input type="hidden" name="field" value="member-note";
                // The time is the one of the text in this dialog.
                input type="hidden" name="item" value=(note_id(&note));
                textarea name="text" rows="8" aria-label="Note" required autofocus { (note.body) }
            };
            form_dialog("Edit the note", "/do/setting", &body, &html! { button.button.primary { "Save" } })
        }
        _ => return Ok(None),
    }))
}

fn member_id(text: &str) -> Result<i64, Error> {
    text.parse().map_err(|_| Error::Invalid("unknown member".into()))
}

/// Changes a setting of this page. `None`: the field is of another page.
pub(super) fn apply(h: &mut Human, s: &Setting) -> Result<Option<Reply>, Error> {
    let me = Actor::Human;
    let mut reply = Reply::default();
    match s.field.as_str() {
        "member-archive" => h.svc.archive_member(&me, member_id(&s.item)?)?,
        "member-restore" => h.svc.restore_member(&me, member_id(&s.item)?)?,
        "member-note-add" => {
            h.svc.add_member_note(&me, member_id(&s.item)?, &s.text)?;
            reply = Reply::toast("Saved the note".into());
        }
        "member-note-delete" => {
            // A note that the member deleted already needs no error.
            if let (member, Some(note), _) = read_note(h.svc, &s.item)? {
                h.svc.delete_member_note(&me, member, note.id)?;
            }
        }
        "member-note" => {
            let (member, note, read) = read_note(h.svc, &s.item)?;
            // The history keeps each old text, so a save loses nothing.
            let toast = match &note {
                None => "The member deleted this note during your edit. Your text is a new note.",
                Some(n) if n.updated_at != read => {
                    "The note changed during your edit. Your text replaced it, and the history has the other text."
                }
                Some(_) => "Saved the note",
            };
            match note {
                None => drop(h.svc.add_member_note(&me, member, &s.text)?),
                Some(n) => h.svc.update_member_note(&me, member, n.id, &s.text)?,
            }
            reply = Reply::toast(toast.into());
        }
        _ => return Ok(None),
    }
    Ok(Some(reply))
}
