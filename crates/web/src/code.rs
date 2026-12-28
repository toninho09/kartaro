//! The code panel of a card: the rounds, the files, the diff and the line notes (G-80 to G-83, P-58).
//!
//! The page has the header, the list of the files and the notes. The diff can have 2 MB and does not change, so
//! `app.js` asks for it one time (`/code/…`) and puts the notes of the page under their lines.

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;

use axum::extract::{Path as UrlPath, Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Extension, Form, Router};
use kartaro_app::diff::{self, Change, FileChange, FileDiff, Line};
use kartaro_app::text::count;
use kartaro_core::journal::OrLog;
use kartaro_core::{
    Actor, CodeRound, Comment, Error, HUMAN, LineNote, LineRef, MAX_NOTE_LINES, Service, Side, TaskDetail, TaskUpdate,
    age, review_note,
};
use maud::{Html, html};
use serde::Deserialize;
use serde_json::json;

use crate::actions::{Reply, write};
use crate::address;
use crate::card_actions::content;
use crate::highlight::{self, Spans};
use crate::markdown::is_image;
use crate::shell::Page;
use crate::ui::{avatar, icon};
use crate::{App, Browser, Shared, page, problem};

/// A reply has files until this number of lines. The browser asks for the next files when they come near.
const LINES: usize = 1500;
/// A longer line has no colors: each color is an element of the page.
const COLOR_BYTES: usize = 2000;

pub(crate) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/code/{key}/{number}/{round}", get(diff_files))
        .route("/code/{key}/{number}/{round}/image/{index}", get(image))
        .route("/layer/image", get(large_image))
        .route("/do/line-note", post(add_note))
        .route("/do/note-resolve", post(resolve_note))
}

/// The part of a round that shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    All,
    Since,
    Commit(usize),
}

impl Part {
    /// The part of an address. A part that the round does not have is `All`.
    fn of(text: &str, round: &CodeRound) -> Self {
        match text.parse() {
            _ if text == "since" && round.since => Self::Since,
            Ok(i) if round.commits.len() > 1 && i < round.commits.len() => Self::Commit(i),
            _ => Self::All,
        }
    }

    fn text(self) -> String {
        match self {
            Self::All => String::new(),
            Self::Since => "since".into(),
            Self::Commit(i) => i.to_string(),
        }
    }

    fn files(self, svc: &Service, round: &CodeRound) -> Result<Vec<FileDiff>, Error> {
        let patches = svc.code_patches(round.id)?;
        let patch = match self {
            Self::All => patches.combined.unwrap_or_else(|| patches.commits.concat()),
            Self::Since => patches.since.unwrap_or_default(),
            Self::Commit(i) => patches.commits.into_iter().nth(i).unwrap_or_default(),
        };
        diff::parse(&patch).map_err(|e| Error::Invalid(format!("Kartaro cannot read the patch: {e}")))
    }
}

/// The round with this number. 0 = the newest one.
fn round_of(d: &TaskDetail, number: i64) -> Option<&CodeRound> {
    if number == 0 { d.rounds.last() } else { d.rounds.iter().find(|r| r.round == number) }
}

/// `+12 −3` in green and red.
fn stat(added: u32, removed: u32) -> Html {
    html! { span.stat.mono { span.plus { "+" (added) } " " span.minus { "−" (removed) } } }
}

/// The button in the title of the dialog, and the two tabs of a narrow window.
pub(crate) fn toggle(d: &TaskDetail, number: i64) -> Html {
    let Some(round) = round_of(d, number).or(d.rounds.last()) else { return html! {} };
    html! {
        button.button.code-toggle type="button" data-run="code" title="Show or hide the code" {
            (icon("code")) (stat(round.added, round.removed))
        }
        div.segments.card-tabs role="group" aria-label="Parts of the card" {
            button.segment type="button" data-run="tab" data-value="task" { "Task" }
            button.segment type="button" data-run="tab" data-value="code" { "Code" }
        }
    }
}

/// The panel. `None`: the card has no code round.
pub(crate) fn panel(page: &Page, d: &TaskDetail) -> Option<Html> {
    let (number, part) = (page.code.0, page.code.1.as_str());
    let round = round_of(d, number).or(d.rounds.last())?;
    let part = Part::of(part, round);
    let card = d.task.reference.as_str();
    let address = code_address(d, round);
    let link = |round: &CodeRound, part: Part| page.code_address(card, round.round, &part.text());
    let label = |r: &CodeRound| format!("Round {} · {} · {} ago", r.round, r.author, age(r.created_at, page.now));
    let source = match (&round.branch, &round.base) {
        (Some(branch), Some(base)) => format!("{branch} → {base}"),
        _ => count(round.commits.len(), "commit"),
    };
    // The counts of the list are for all the round. "Since" shows only its own files.
    let own = (part == Part::Since).then(|| part.files(page.svc, round).or_log("web.code").unwrap_or_default());
    let listed = |path: &str| own.as_ref().is_none_or(|files| files.iter().any(|f| f.path == path));
    let chip = |text: String, own: Part| {
        html! { a.chip.active[own == part] href=(link(round, own)) title=(text) { span.name { (text) } } }
    };
    let query = [("part", part.text())];
    let query: Vec<(&str, &str)> = query.iter().map(|(k, v)| (*k, v.as_str())).collect();
    Some(html! {
        div.divider data-divider role="separator" aria-orientation="vertical" {}
        section.code data-round=(round.round) data-part=(part.text()) aria-label="Code" {
            header {
                div.line {
                    button.icon-button.files-button type="button" data-run="files" title="Show or hide the files" {
                        (icon("panel-left"))
                    }
                    button.button.quiet type="button" popovertarget="code-rounds" disabled[d.rounds.len() == 1] {
                        (icon("git-branch")) span.name { (label(round)) }
                        @if d.rounds.len() > 1 { (icon("chevron-down")) }
                    }
                    div.menu.under id="code-rounds" popover {
                        // The first item stays on the newest round, also when a new one comes.
                        @for (i, r) in d.rounds.iter().rev().enumerate() {
                            @let to = page.code_address(card, if i == 0 { 0 } else { r.round }, "");
                            a.menu-item href=(to) {
                                (icon(if r.id == round.id { "check" } else { "git-branch" })) span.name { (label(r)) }
                            }
                        }
                    }
                    span.muted.name { (source) }
                    @if let Some(secs) = round.check_secs {
                        // The check of the project passed before the move to review (P-29).
                        span.passed { (icon("circle-check")) "check passed (" (secs) " s)" }
                    }
                    span.space {}
                    (open_notes(page, d))
                    (stat(round.added, round.removed))
                    div.segments.modes role="group" aria-label="Diff" {
                        button.segment type="button" data-run="split" data-value="" { "Unified" }
                        button.segment type="button" data-run="split" data-value="true" { "Split" }
                    }
                }
                div.line.parts {
                    @if round.commits.len() > 1 || round.since { (chip("All".into(), Part::All)) }
                    @if round.since { (chip(format!("Since round {}", round.round - 1), Part::Since)) }
                    @for (i, c) in round.commits.iter().enumerate() {
                        @let text = format!("{} {}", c.sha.chars().take(7).collect::<String>(), c.subject);
                        @if round.commits.len() > 1 { (chip(text, Part::Commit(i))) } @else { span.muted.name { (text) } }
                    }
                    @if part != Part::All { span.space {} span.muted { "Select All to add line notes" } }
                }
            }
            nav.code-files aria-label="Files" {
                h4 { "Files · " span #viewed-count data-own { "0" } "/" (round.files.len()) " viewed" }
                @for (i, f) in round.files.iter().enumerate().filter(|(_, f)| listed(&f.path)) {
                    @let (folder, name) = f.path.rsplit_once('/').map_or(("", f.path.as_str()), |(d, n)| (d, n));
                    @let image = f.image.is_some();
                    @let hint = "not shown (binary, large, lock file or past the size limit)";
                    @let title = if f.shown || image { f.path.clone() } else { format!("{} — {hint}", f.path) };
                    @let index = i.to_string();
                    @let large = address::with("/layer/image",
                        &[("card", card), ("round", &round.round.to_string()), ("index", &index)]);
                    button.code-file.dim[!f.shown && !image] type="button" title=(title) data-path=(f.path)
                        data-layer=[image.then_some(large)] data-run=[(f.shown && !image).then_some("file")]
                        data-value=(f.path) {
                        (icon(if image { "image" } else { "file" }))
                        span.name {
                            strong { (name) }
                            @if !folder.is_empty() { small.muted { (folder) "/" } }
                            @if image { img src=(format!("{address}/image/{i}")) alt="" loading="lazy"; }
                        }
                        @if part == Part::Since {}
                        @else if f.shown { (stat(f.added, f.removed)) }
                        @else { span.muted { (if image { "image" } else { "not shown" }) } }
                    }
                }
            }
            // The script fills it one time: the ID is different for each part.
            div.diff id=(format!("diff-{}-{}", round.id, part.text())) data-own data-diff=(address::with(&address, &query)) {}
            div.code-notes hidden {
                @if part == Part::All {
                    @for c in &d.comment_list {
                        @if let Some(at) = c.note.as_ref().filter(|n| n.round_id == round.id) {
                            (note(d, c, at, page.now))
                        }
                    }
                    template { (note_form(card, round.round)) }
                }
            }
        }
    })
}

fn code_address(d: &TaskDetail, round: &CodeRound) -> String {
    let (key, number) = d.task.reference.split_once('#').unwrap_or_default();
    format!("/code/{key}/{number}/{}", round.round)
}

/// The menu of the line notes that nobody resolved, of all the rounds (P-58).
fn open_notes(page: &Page, d: &TaskDetail) -> Html {
    let open = d.comment_list.iter().filter(|c| c.open_note()).filter_map(|c| Some((c, c.note.as_ref()?)));
    let notes: Vec<(&Comment, &LineRef)> = open.collect();
    html! {
        @if !notes.is_empty() {
            button.button.quiet type="button" popovertarget="open-notes" {
                (count(notes.len(), "open note")) (icon("chevron-down"))
            }
            div.menu.under id="open-notes" popover {
                @for (c, at) in notes {
                    @let text: String = c.body.lines().next().unwrap_or_default().chars().take(60).collect();
                    a.menu-item href=(page.code_address(&d.task.reference, at.round, "")) data-goto=(c.id) {
                        (icon("message-square"))
                        span.name { "Round " (at.round) " · " (at.path) ":" (at.lines()) " · " (text) }
                    }
                }
            }
        }
    }
}

/// A saved note. The script copies it under its line.
fn note(d: &TaskDetail, c: &Comment, at: &LineRef, now: i64) -> Html {
    let human = c.author_kind == HUMAN;
    let resolved = c.resolved.as_ref().map(|(by, _)| if by == HUMAN { "you" } else { by.as_str() });
    let memory = json!({ "project": d.task.project, "text": review_note(&c.body) });
    let change = json!({ "card": d.task.reference, "id": c.id, "resolved": resolved.is_none() });
    html! {
        article.line-note.resolved[resolved.is_some()] data-note=(c.id) data-path=(at.path) data-side=(at.side.as_str())
            data-line=(at.line) {
            (avatar(if human { HUMAN } else { &c.author }))
            div.entry {
                p.line.muted {
                    strong { (if human { "You" } else { &c.author }) }
                    @if at.is_range() { "· lines " (at.lines()) " " }
                    "· " (age(c.created_at, now)) " ago"
                    @if let Some(by) = resolved { span.passed { "· resolved by " (by) } }
                    span.space {}
                    button.button.quiet type="button" data-post="/do/note" data-values=(memory.to_string()) { "Save to memory" }
                    button.button.quiet type="button" data-post="/do/note-resolve" data-values=(change.to_string()) {
                        (if resolved.is_none() { "Resolve" } else { "Reopen" })
                    }
                }
                div.text { (c.body) }
            }
        }
    }
}

/// The editor of a new note. The script adds the lines.
fn note_form(card: &str, round: i64) -> Html {
    html! {
        form.note-form data-post="/do/line-note" data-values=(json!({ "card": card, "round": round }).to_string()) {
            @for name in ["path", "start_side", "start", "side", "line"] { input type="hidden" name=(name); }
            textarea name="body" rows="3" placeholder="Write a note for the agent" aria-label="Line note" required {}
            div.line {
                span.muted.lines-text {}
                span.space {}
                button.button type="button" data-run="cancel-note" { "Cancel" }
                button.button.primary { "Add note" }
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(default)]
#[derive(Default)]
struct DiffOf {
    part: String,
    split: bool,
    /// The index of the first file.
    from: usize,
}

type Who = Extension<Browser>;

/// The files of a part of a round, from the file `from`.
async fn diff_files(
    State(app): Shared,
    Extension(who): Who,
    UrlPath((key, number, round)): UrlPath<(String, i64, i64)>,
    Query(q): Query<DiffOf>,
) -> Response {
    page(app, who, move |svc, _| {
        let d = svc.task_detail(&format!("{key}#{number}"))?;
        let round = find_round(&d, round)?;
        let part = Part::of(&q.part, round);
        let files = part.files(svc, round)?;
        if files.is_empty() {
            let text = if part == Part::Since { "No changes since the last round." } else { "No code to show." };
            return Ok(html! { p.empty.muted { (text) } });
        }
        let mut lines = 0;
        let shown = files.iter().skip(q.from).take_while(|f| {
            // A reply has one file or more.
            let first = lines == 0;
            lines += f.lines().count().max(1);
            first || lines <= LINES
        });
        let end = q.from.saturating_add(shown.count()).min(files.len());
        let next = || {
            let (from, part) = (end.to_string(), part.text());
            let split = q.split.to_string();
            address::with(&code_address(&d, round), &[("part", &part), ("split", &split), ("from", &from)])
        };
        Ok(highlight::with_limit(|stop| {
            html! {
                @for f in files.get(q.from..end).unwrap_or_default() { (file(f, q.split, stop)) }
                @if end < files.len() { div.more-files data-more=(next()) { "Reading the next files…" } }
            }
        }))
    })
    .await
}

fn find_round(d: &TaskDetail, number: i64) -> Result<&CodeRound, Error> {
    round_of(d, number).ok_or_else(|| Error::NotFound(format!("{} has no code round {number}", d.task.reference)))
}

/// The header of a hunk, its lines and the rows of "Split".
type DrawnHunk<'a> = (&'a str, Vec<Drawn<'a>>, Vec<(Option<usize>, Option<usize>)>);

/// A line with its colors and the part that is different from the line that it replaces.
struct Drawn<'a> {
    line: &'a Line,
    colors: Spans,
    changed: Option<Range<usize>>,
}

fn file(f: &FileDiff, split: bool, stop: &AtomicUsize) -> Html {
    // Each side is a text of its own, so a removed line does not change the colors of an added line.
    let side = |other: Change| -> std::vec::IntoIter<Spans> {
        let own: Vec<&str> = f.lines().filter(|l| l.change != other).map(|l| l.text.as_str()).collect();
        highlight::lines(&f.path, &own, stop).into_iter()
    };
    let (mut old, mut new) = (side(Change::Added), side(Change::Removed));
    let (mut added, mut removed) = (0, 0);
    let hunks: Vec<DrawnHunk> = f
        .hunks
        .iter()
        .map(|h| {
            let mut lines: Vec<Drawn> = Vec::new();
            for line in &h.lines {
                let before = if line.change != Change::Added { old.next() } else { None };
                let after = if line.change != Change::Removed { new.next() } else { None };
                added += u32::from(line.change == Change::Added);
                removed += u32::from(line.change == Change::Removed);
                lines.push(Drawn { line, colors: after.or(before).unwrap_or_default(), changed: None });
            }
            let pairs = h.pairs();
            for (a, b) in pairs.iter().filter_map(|(a, b)| Some(((*a)?, (*b)?))).filter(|(a, b)| a != b) {
                if let Some((before, after)) = diff::changed(&h.lines[a].text, &h.lines[b].text) {
                    (lines[a].changed, lines[b].changed) = (Some(before), Some(after));
                }
            }
            (h.header.as_str(), lines, pairs)
        })
        .collect();
    let what = match f.change {
        _ if f.renamed_from.is_some() => "Renamed file",
        FileChange::Added => "Added file",
        FileChange::Removed => "Removed file",
        FileChange::Changed => "",
    };
    html! {
        details.file-diff open data-path=(f.path) {
            summary {
                (icon("chevron-down"))
                span.name { @if let Some(old) = &f.renamed_from { span.muted { (old) " → " } } (f.path) }
                (stat(added, removed))
                @if !what.is_empty() { span.muted { (what) } }
                label.viewed { input type="checkbox" data-viewed=(f.path); "Viewed" }
            }
            @if hunks.is_empty() { p.empty.muted { "The patch has no lines of this file." } }
            table.split[split] {
                // The first row has one cell, so it cannot give the widths.
                colgroup { col.number; @if split { col; } col.number; col; }
                @for (header, lines, pairs) in &hunks {
                    tr.hunk { td colspan=(if split { 4 } else { 3 }) { (header) } }
                    @if split {
                        @for (a, b) in pairs {
                            tr {
                                (half(a.map(|i| &lines[i]), Side::Old))
                                (half(b.map(|i| &lines[i]), Side::New))
                            }
                        }
                    } @else {
                        @for own in lines {
                            tr.(class(own.line.change)) {
                                (number(own.line, Side::Old)) (number(own.line, Side::New)) (code(own))
                            }
                        }
                    }
                }
            }
        }
    }
}

fn class(change: Change) -> &'static str {
    match change {
        Change::Same => "same",
        Change::Added => "added",
        Change::Removed => "removed",
    }
}

/// One side of a row of "Split".
fn half(own: Option<&Drawn>, side: Side) -> Html {
    let Some(own) = own else { return html! { td.n {} td.none {} } };
    html! { (number(own.line, side)) (code(own)) }
}

/// The number is not text, so a copy of the code does not have it. A click on it opens the note editor.
fn number(line: &Line, side: Side) -> Html {
    match line.number(side) {
        Some(n) => html! { td.n data-side=(side.as_str()) data-n=(n) {} },
        None => html! { td.n {} },
    }
}

fn code(own: &Drawn) -> Html {
    let text = own.line.text.as_str();
    let colors = if text.len() > COLOR_BYTES { &[][..] } else { &own.colors[..] };
    let mut cuts = vec![0, text.len()];
    cuts.extend(colors.iter().flat_map(|(part, _)| [part.start, part.end]));
    cuts.extend(own.changed.iter().flat_map(|part| [part.start, part.end]));
    cuts.sort_unstable();
    cuts.dedup();
    let mut next = colors.iter().peekable();
    let parts = cuts.windows(2).map(|cut| {
        while next.next_if(|(part, _)| part.end <= cut[0]).is_some() {}
        let color = next.peek().filter(|(part, _)| part.start <= cut[0]).map(|(_, name)| *name);
        let changed = own.changed.as_ref().is_some_and(|part| part.contains(&cut[0]));
        (&text[cut[0]..cut[1]], color, changed)
    });
    let parts: Vec<(&str, Option<usize>, bool)> = parts.collect();
    html! {
        td.code-line.(class(own.line.change)) {
            @for (text, color, changed) in parts {
                @let class = color.map(|name| highlight::class(highlight::NAMES[name]));
                @if changed { mark class=[class] { (text) } }
                @else if class.is_some() { span class=[class] { (text) } }
                @else { (text) }
            }
        }
    }
}

/// An image of a round. As an image of the page, an SVG runs no script; as a page of its own it only downloads.
async fn image(
    State(app): Shared,
    UrlPath((key, number, round, index)): UrlPath<(String, i64, i64, usize)>,
) -> Response {
    let read = move || {
        let d = app.pool.read(|svc| svc.task_detail(&format!("{key}#{number}")))?;
        let file = find_round(&d, round)?.files.get(index).and_then(|f| Some((f.path.clone(), f.image.clone()?)));
        let missing = || Error::NotFound("The image does not exist.".into());
        let (path, copy) = file.ok_or_else(missing)?;
        Ok::<_, Error>((path, std::fs::read(copy).map_err(|_| missing())?))
    };
    match tokio::task::spawn_blocking(read).await {
        Ok(Ok((path, bytes))) => {
            let name = path.rsplit('/').next().unwrap_or(&path);
            let kind = kartaro_core::guess_mime(name);
            content(name, &kind, is_image(&kind), bytes)
        }
        Ok(Err(Error::NotFound(e))) => problem(StatusCode::NOT_FOUND, &e),
        _ => problem(StatusCode::INTERNAL_SERVER_ERROR, "Kartaro cannot read the image."),
    }
}

#[derive(Deserialize)]
struct ImageOf {
    card: String,
    round: i64,
    index: usize,
}

/// An image in the size of the window (G-83).
async fn large_image(State(app): Shared, Extension(who): Who, Query(q): Query<ImageOf>) -> Response {
    page(app, who, move |svc, _| {
        let d = svc.task_detail(&q.card)?;
        let round = find_round(&d, q.round)?;
        let missing = || Error::NotFound("The image does not exist.".into());
        let f = round.files.get(q.index).filter(|f| f.image.is_some()).ok_or_else(missing)?;
        Ok(html! {
            dialog.dialog.large-image data-modal aria-label=(f.path) {
                header {
                    button.button type="button" data-close { (icon("arrow-left")) "Back to the diff" }
                    span.muted.name { (f.path) }
                    span.space {}
                    kbd { "Esc" }
                }
                div.scroll { img src=(format!("{}/image/{}", code_address(&d, round), q.index)) alt=(f.path); }
            }
        })
    })
    .await
}

#[derive(Deserialize)]
struct NewNote {
    card: String,
    round: i64,
    path: String,
    start_side: String,
    start: u32,
    side: String,
    line: u32,
    body: String,
}

/// Adds a note to one line or more. The server reads the quote from the patch: the browser sends only the lines.
async fn add_note(State(app): Shared, Extension(who): Who, Form(form): Form<NewNote>) -> Response {
    write(app, who, move |h| {
        let body = form.body.trim().to_string();
        if body.is_empty() {
            return Err(Error::Invalid("Enter a note.".into()));
        }
        let d = h.svc.task_detail(&form.card)?;
        let round = find_round(&d, form.round)?;
        let files = Part::All.files(h.svc, round)?;
        let (start_side, side) = (Side::parse(&form.start_side), Side::parse(&form.side));
        // Commits that are not one chain can have the same file more than one time.
        let quotes = files.iter().filter(|f| f.path == form.path);
        let quote = quotes.filter_map(|f| f.quote((start_side, form.start), (side, form.line))).next();
        let quote = quote.ok_or_else(|| Error::Invalid("The code does not have these lines.".into()))?;
        if quote.len() > MAX_NOTE_LINES {
            return Err(Error::Invalid(format!("Select at most {MAX_NOTE_LINES} lines for one note.")));
        }
        let at = LineRef {
            round_id: round.id,
            round: round.round,
            path: form.path,
            start: form.start,
            start_side,
            line: form.line,
            side,
            code: quote.join("\n").trim_end_matches(['\n', '\r']).to_string(),
        };
        let up = TaskUpdate { notes: vec![LineNote { at, body }], ..Default::default() };
        h.edit().update(&form.card, up)?;
        Ok(Reply::default())
    })
    .await
}

#[derive(Deserialize)]
struct Resolve {
    card: String,
    id: i64,
    resolved: bool,
}

async fn resolve_note(State(app): Shared, Extension(who): Who, Form(form): Form<Resolve>) -> Response {
    write(app, who, move |h| {
        h.svc.resolve_note(&Actor::Human, &form.card, form.id, form.resolved)?;
        Ok(Reply::default())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(text: &str, colors: Spans, changed: Option<Range<usize>>) -> String {
        let line = Line { change: Change::Added, old: None, new: Some(1), text: text.into() };
        code(&Drawn { line: &line, colors, changed }).into_string()
    }

    #[test]
    fn the_code_has_its_colors_and_its_different_part() {
        let keyword = highlight::NAMES.iter().position(|n| *n == "keyword").unwrap();
        assert_eq!(drawn("a<b", vec![], None), "<td class=\"code-line added\">a&lt;b</td>");
        assert_eq!(
            drawn("let é = 1;", vec![(0..3, keyword)], Some(2..6)),
            "<td class=\"code-line added\"><span class=\"s-keyword\">le</span><mark class=\"s-keyword\">t</mark>\
             <mark> é</mark> = 1;</td>"
        );
        assert_eq!(drawn("", vec![], Some(0..0)), "<td class=\"code-line added\"></td>");
        let long = "x".repeat(COLOR_BYTES + 1);
        assert!(!drawn(&long, vec![(0..3, keyword)], None).contains("span"));
    }

    #[test]
    fn the_rows_of_the_two_modes() {
        let patch = "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,2 +1,3 @@\n fn a() {}\n-let x = 1;\n\
                     +let x = 2;\n+<b>\n";
        let file_of = |split| file(&diff::parse(patch).unwrap()[0], split, &AtomicUsize::new(0)).into_string();
        let (unified, split) = (file_of(false), file_of(true));
        assert_eq!((unified.matches("<tr").count(), split.matches("<tr").count()), (5, 4));
        for html in [&unified, &split] {
            assert!(html.contains("data-side=\"old\" data-n=\"2\"") && html.contains("data-side=\"new\" data-n=\"3\""));
            assert!(html.contains("&lt;<span class=\"s-type\">b</span>&gt;") && !html.contains("<b>"), "{html}");
            assert!(html.contains("+2") && html.contains("−1") && html.contains("s-keyword"), "{html}");
            assert_eq!(html.matches("<mark").count(), 2, "{html}");
        }
        assert!(split.contains("<td class=\"none\">"));
    }
}
