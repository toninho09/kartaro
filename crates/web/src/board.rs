//! The board of a project.

use std::collections::HashMap;

use kartaro_app::board::{ARCHIVED_SHOWN, Board};
use kartaro_app::marks::{self, Names};
use kartaro_app::palette;
use kartaro_app::runs::Runs;
use kartaro_app::text::{format_number, plain_title, progress_text};
use kartaro_core::config::Config;
use kartaro_core::journal::OrLog;
use kartaro_core::{CardRequest, Error, HUMAN, Member, RequestOf, Service, Spent, Status, Task, age, lease_expired};
use maud::{Html, html};

use crate::address::{self, CARDS, Params};
use crate::shell::{Page, Parts};
use crate::theme;
use crate::ui::{avatar, colored, count_pill, icon, priority_bars, status_class, status_icon};

/// The number of tags a card shows.
const CARD_TAGS: usize = 2;

/// What the page knows about the cards and is not in `Task`.
struct Marks {
    runs: Runs,
    requests: HashMap<RequestOf, CardRequest>,
    costs: HashMap<i64, Spent>,
    members: Vec<Member>,
}

impl Marks {
    fn read(svc: &Service) -> Self {
        let mut runs = Runs::default();
        runs.read(svc);
        Self {
            runs,
            requests: svc.requests().or_log("read.requests").unwrap_or_default(),
            costs: svc.card_costs().or_log("read.card_costs").unwrap_or_default(),
            members: svc.all_members().or_log("read.members").unwrap_or_default(),
        }
    }
}

/// The board of the project `key`, with `dialog` over it.
pub(crate) fn page(
    svc: &Service,
    config: &Config,
    params: Params,
    key: &str,
    dialog: impl FnOnce(&Page) -> Result<Option<(String, Html)>, Error>,
) -> Result<Html, Error> {
    let page = Page::new(svc, config, params, Some(key))?;
    let dialog = dialog(&page)?;
    let mut board = Board::default();
    // A filter with an error is not an error of the page: the human can still type.
    let error = match board.read(svc, &page.view()) {
        Ok(()) => None,
        Err(Error::Invalid(e)) => Some(e),
        Err(e) => return Err(e),
    };
    let marks = Marks::read(svc);
    let columns = config.gui.columns_for(key);
    let name = page.project.as_ref().map(|p| p.name.clone()).unwrap_or_default();
    let shown: usize = columns_count(&board);
    let content = html! {
        @if let Some(e) = &error { p.error.bar role="alert" { (e) } }
        (tabs(&page, key, &columns, &board))
        div.board id={ "board-" (key) } {
            @for status in columns { (column(&page, key, status, &board, &marks)) }
        }
    };
    let tools = html! {
        form.filter method="get" action=(address::project(key)) role="search" hx-trigger="input delay:300ms, submit" {
            label.search {
                (icon("search"))
                input #filter type="search" name="q" value=(page.params.q)
                    placeholder="Filter: tag:x status:todo priority:<=P1" aria-label="Filter the cards"
                    autocomplete="off";
            }
            @if !page.params.open.is_empty() { input type="hidden" name="open" value=(page.params.open); }
        }
        @if !page.params.q.trim().is_empty() {
            span.muted.filter-count {
                (format_number(shown)) " of " (format_number(page.overview.filter_total)) " cards"
            }
        }
    };
    let (title, dialog) = dialog.map_or((name, None), |(title, html)| (title, Some(html)));
    Ok(page.html(Parts { title, heading: ("kanban", "Board".into()), tools, content, dialog }))
}

/// The cards of the board, with the archived cards that it does not show.
fn columns_count(board: &Board) -> usize {
    Status::ALL.iter().map(|s| total(*s, board)).sum()
}

fn total(status: Status, board: &Board) -> usize {
    if status == Status::Archived { board.archived_total } else { board.columns[status.index()].len() }
}

/// `true` when the column shows as a narrow strip (G-50, G-134).
fn is_strip(page: &Page, status: Status) -> bool {
    let strip = match status {
        Status::Backlog => page.config.gui.backlog_collapsed,
        Status::Done | Status::Archived => true,
        _ => false,
    };
    strip && !page.params.is_open(status)
}

/// The columns on a phone, which shows one column at a time.
fn tabs(page: &Page, key: &str, columns: &[Status], board: &Board) -> Html {
    let path = address::project(key);
    html! {
        nav.tabs aria-label="Columns" {
            @for status in columns {
                @let open = if is_strip(page, *status) { page.params.with_open(*status, true) } else { page.params.clone() };
                a href={ (open.href(&path)) "#col-" (status.as_str()) } data-column={ "col-" (status.as_str()) }
                    title=(status.label()) aria-label=(status.label()) {
                    (status_icon(*status)) span.name { (status.label()) } span.muted { (total(*status, board)) }
                }
            }
        }
    }
}

fn column(page: &Page, key: &str, status: Status, board: &Board, marks: &Marks) -> Html {
    let (tasks, total) = (&board.columns[status.index()], total(status, board));
    let (path, id) = (address::project(key), format!("col-{}", status.as_str()));
    if is_strip(page, status) {
        return html! {
            a.strip.(status_class(status)) id={ "strip-" (status.as_str()) } title={ "Open " (status.label()) }
                href=(page.params.with_open(status, true).href(&path)) {
                (status_icon(status)) span.name { (status.label()) } (count_pill(total, palette::status_color(status)))
            }
        };
    }
    let limit = page.project.as_ref().map_or(0, |p| p.wip_limit);
    let wip = (status == Status::Doing && limit > 0).then_some(limit);
    let full = wip.is_some_and(|limit| page.overview.doing_count as i64 >= limit);
    let warning = Some(palette::ORANGE);
    let can_close = matches!(status, Status::Done | Status::Archived) || page.params.is_open(status);
    let shown = page.params.cards.max(CARDS);
    html! {
        section.column.(status_class(status)).empty-column[tasks.is_empty()] id=(id) aria-label=(status.label()) {
            header title=[wip.map(|limit| format!("WIP limit {limit}"))] {
                (status_icon(status))
                h2.warning[full] { (status.label()) }
                (count_pill(total, if full { warning } else { None }))
                @if can_close {
                    a.icon-button href=(page.params.with_open(status, false).href(&path)) title="Collapse column" {
                        (icon("chevron-left"))
                    }
                }
            }
            @if let Some(limit) = wip {
                progress.wip.full[full] max=(limit) value=(page.overview.doing_count) aria-label="WIP limit" {}
            }
            ul.cards id={ "cards-" (key) "-" (status.as_str()) } {
                @for t in tasks.iter().take(shown) { li id={ "card-" (t.id) } { (card(page, t, marks)) } }
                @if tasks.len() > shown {
                    li {
                        a.button href=(Params { cards: shown + CARDS, ..page.params.clone() }.href(&path)) {
                            "Show more (" (tasks.len() - shown) ")"
                        }
                    }
                }
                @if status == Status::Archived && total > tasks.len() {
                    li.muted.hint { "The last " (ARCHIVED_SHOWN) " cards. Use the filter to find the others." }
                }
            }
        }
    }
}

/// One card: ID and priority, the title, then tags and the owner.
fn card(page: &Page, t: &Task, marks: &Marks) -> Html {
    let waits = marks::waits_text(t);
    let run = marks.runs.cards.get(&t.id);
    let names = Names { config: page.config, members: &marks.members };
    let cost = marks.costs.get(&t.id).and_then(|spent| Some((spent.cost_text()?, spent.text()?)));
    let href = page.params.href(&format!("/p/{}/{}", t.project, t.number));
    let doing = t.status == Status::Doing;
    html! {
        article.card.waits[waits.is_some()].asks[t.status == Status::AwaitingHuman] {
            div.line {
                @if page.overview.unread.contains(&t.id) { span.unread title="Changed by an agent" {} }
                @if let Some(waits) = &waits { span title=(waits) { (icon("link")) } }
                span.reference { (t.reference) }
                @if let Some((cost, text)) = cost { span title={ "Agents: " (text) } { (cost) } }
                @if let Some(p) = t.priority { (priority_bars(p)) }
            }
            // The link covers the card.
            h3 { a.cover href=(href) { (plain_title(&t.title)) } }
            div.line {
                (labels(page, t))
                @if let Some((added, removed)) = t.code_stat { (code_stat(added, removed, t.checked)) }
                (approval(t, marks, &names))
                (counted("list-tree", t.children, "Subtasks"))
                @if !doing { (counted("list-checks", steps(t), "Steps")) }
                (queue(t, marks))
                (request(t, marks))
                @if let Some(run) = run {
                    span title={ "Workflow: " (names.run(run)) } { (colored(marks::run_icon(run.state))) }
                }
                (no_signal(t, page.now))
                @if !doing { (in_column(t, page.now)) }
                @if let Some((name, cli)) = names.of_card(t, run) {
                    span.pill.c-muted title={ (name) " · " (cli) } { (name) }
                }
                @if let Some(owner) = &t.owner { (avatar(owner)) }
            }
            @if doing {
                @let since = run.filter(|r| r.state.active()).map_or(t.status_at, |r| r.started_at);
                (progress(t, since, page.now))
            }
        }
    }
}

/// The labels on the left of the last line of a card.
fn labels(page: &Page, t: &Task) -> Html {
    let crowded = t.plan.is_some()
        || t.code_stat.is_some()
        || t.children.1 > 0
        || (t.status != Status::Doing && !t.steps.is_empty());
    let (shown, more) = t.tags.split_at(t.tags.len().min(if crowded { 1 } else { CARD_TAGS }));
    let tag = |tag: &String| {
        let q = kartaro_app::filter::toggle_filter_term(&page.params.q, &format!("tag:{tag}"));
        let href = Params { q, ..page.params.clone() }.href(&address::project(&t.project));
        let class = theme::class(Some(palette::tag_color(tag)));
        html! { a.pill.(class) href=(href) title={ "Filter by tag:" (tag) } { (tag) } }
    };
    html! {
        span.labels {
            @if let Some(plan) = t.plan { span.mono title={ "Plan #" (plan) } { (icon("list-ordered")) "#" (plan) } }
            @if t.human { span.pill.c-muted { (HUMAN) } }
            @if let Some(parent) = &t.parent {
                span.mono title={ "Subtask of " (parent) } { (icon("corner-down-right")) (parent) }
            }
            @for t in shown { (tag(t)) }
            @if !more.is_empty() { span title={ "Tags: " (more.join(", ")) } { "+" (more.len()) } }
        }
    }
}

fn steps(t: &Task) -> (i64, i64) {
    (t.steps.iter().filter(|s| s.done).count() as i64, t.steps.len() as i64)
}

/// `2/5` with an icon, in green when all are finished.
fn counted(mark: &str, (done, total): (i64, i64), what: &str) -> Html {
    html! {
        @if total > 0 {
            span.fact.complete[done == total] title={ (what) ": " (done) " of " (total) " finished" } {
                (icon(mark)) (done) "/" (total)
            }
        }
    }
}

/// `+12 −3` of the latest code round (G-80), and a check mark when its check passed (P-29).
fn code_stat(added: u32, removed: u32, checked: bool) -> Html {
    let end = if checked { ". The check passed." } else { "" };
    html! {
        span.fact.mono title={ "Code: " (added) " lines added, " (removed) " removed" (end) } {
            span.added { "+" (added) } span.removed { "−" (removed) }
            @if checked { (colored(("circle-check", Some(palette::GREEN)))) }
        }
    }
}

/// The approvals of the reviewer agents (P-124, G-138).
fn approval(t: &Task, marks: &Marks, names: &Names) -> Html {
    let progress = marks.runs.progress.get(&t.id);
    let agents = marks.runs.approvals.get(&t.id);
    html! {
        @if let Some(list) = progress {
            @let lines: Vec<String> = list.iter().map(|r| names.reviewer(r)).collect();
            span.fact title=(lines.join("\n")) { (marks::approved_count(list)) "/" (list.len()) }
        }
        @if let Some(agents) = agents {
            span.seal title=(marks::approval_text(progress.map(Vec::as_slice), agents)) {
                (colored(("badge-check", Some(palette::GREEN))))
            }
        }
    }
}

fn queue(t: &Task, marks: &Marks) -> Html {
    let queue = &marks.runs.merge_queue;
    html! {
        @if let Some(q) = queue.iter().find(|q| q.task_id == t.id) {
            @let color = if q.reason.is_empty() { palette::ACCENT } else { palette::DANGER };
            span title=(marks::queue_text(queue, q)) { (colored(("git-merge", Some(color)))) }
        }
    }
}

fn request(t: &Task, marks: &Marks) -> Html {
    html! {
        @if let Some(q) = marks.requests.get(&RequestOf::Card(t.id)) {
            @let number = marks::request_number(q);
            span.fact.tone.(theme::class(marks::request_color(q)))
                title={ (marks::request_kind(q)) " " (number) ": " (q.text()) } { (icon("git-pull-request")) (number) }
        }
    }
}

/// The warning for a card in Doing whose agent is quiet (P-15).
fn no_signal(t: &Task, now: i64) -> Html {
    html! {
        @if t.status == Status::Doing && let (Some(owner), Some(lease)) = (&t.owner, t.lease_at)
            && lease_expired(lease, now) {
            span title={ "No signal from " (owner) " for " (age(lease, now)) } {
                (colored(("clock", Some(palette::ORANGE))))
            }
        }
    }
}

fn in_column(t: &Task, now: i64) -> Html {
    let age = age(t.status_at, now);
    html! { span title={ (age) " in " (t.status.as_str()) } { (age) } }
}

/// The last line of a card in Doing: a bar of the steps, the current step and the time of work (G-109).
fn progress(t: &Task, since: i64, now: i64) -> Html {
    let (done, total) = steps(t);
    let (text, time) = (progress_text(t), age(since, now));
    html! {
        @if total > 0 { progress.steps max=(total) value=(done) aria-label="Steps" {} }
        div.line {
            span.now title=[text.as_deref()] { (text.as_deref().unwrap_or("No progress reported yet")) }
            span title={ "Working for " (time) } { (time) }
        }
    }
}
