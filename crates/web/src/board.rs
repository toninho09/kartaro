//! The board of a project.

use std::collections::HashMap;

use kartaro_app::board::{ARCHIVED_SHOWN, Board, Scope, lanes_for};
use kartaro_app::commands::Cmd;
use kartaro_app::edit::ColumnAction;
use kartaro_app::marks::{self, Names};
use kartaro_app::palette;
use kartaro_app::text::{format_number, plain_title, progress_text};
use kartaro_core::config::Config;
use kartaro_core::journal::OrLog;
use kartaro_core::{Error, HUMAN, Member, RequestOf, Service, Spent, Status, Task, age, filter, lease_expired};
use maud::{Html, html};
use serde_json::json;

use crate::App;
use crate::address::{self, AGENTS, CARDS, CHATS, COSTS, GROUPS, GUIDE, PLANS, Params, SCHEDULES, SETTINGS};
use crate::agents::{self, Agents};
use crate::chats;
use crate::command::Run;
use crate::costs;
use crate::feed;
use crate::git::Branches;
use crate::guide;
use crate::live::Live;
use crate::plans;
use crate::projects;
use crate::schedules;
use crate::settings;
use crate::shell::{Page, Parts};
use crate::talk;
use crate::theme;
use crate::ui::{avatar, colored, count_pill, icon, menu_row, priority_bars, status_class, status_icon};

/// The number of tags a card shows.
const CARD_TAGS: usize = 2;

/// What the page knows about the cards and is not in `Task`.
struct Marks<'a> {
    agents: &'a Agents,
    branches: Branches,
    costs: HashMap<i64, Spent>,
}

impl<'a> Marks<'a> {
    fn read(svc: &Service, agents: &'a Agents) -> Self {
        Self {
            agents,
            branches: Branches::read(svc),
            costs: svc.card_costs().or_log("read.card_costs").unwrap_or_default(),
        }
    }
}

/// The board of the project `key` or of a view, with `dialog` over it. With no project and no view, it is the
/// list of the projects.
pub(crate) fn page(
    svc: &Service,
    config: &Config,
    app: &App,
    params: Params,
    key: Option<&str>,
    dialog: impl FnOnce(&Page, &Agents) -> Result<Option<(String, Html)>, Error>,
) -> Result<Html, Error> {
    let live = &*app.live;
    let mut page = Page::new(svc, config, params, key)?;
    let first = key.is_none() && page.params == Params::default() && guide::opens(svc, config)?;
    let guide = first || page.params.view == GUIDE;
    let clis = if guide || guide::is_active(config) { (app.computer.clis)() } else { Vec::new() };
    page.guide = (guide || guide::is_active(config)).then(|| guide::done(&page, &clis));
    let mut agents = Agents::read(svc, live);
    page.at_work = agents.count(&page, live);
    page.bells = agents.waiting();
    let mut away = live.away();
    away.reload(svc);
    page.away = away.digest().map(|(digest, from, to)| (digest.clone(), from, to));
    drop(away);
    let dialog = dialog(&page, &agents)?;
    let work = if guide {
        Some(((Cmd::Guide.icon(), "Getting started".to_string()), guide::content(&page, &clis)))
    } else if page.params.view == SETTINGS {
        Some(((Cmd::Settings.icon(), "Settings".to_string()), settings::content(&page, app)?))
    } else {
        work(&page, &mut agents, live)?
    };
    if let Some((heading, content)) = work {
        let (title, dialog) = dialog.map_or((heading.1.clone(), None), |(title, html)| (title, Some(html)));
        return Ok(page.html(Parts { title, heading, content, dialog, ..Default::default() }));
    }
    if page.scope.is_none() {
        return Ok(projects::page(&page, dialog));
    }
    let mut board = Board::default();
    // A filter with an error is not an error of the page: the human can still type.
    let error = match board.read(svc, &page.view()) {
        Ok(()) => None,
        Err(Error::Invalid(e)) => Some(e),
        Err(e) => return Err(e),
    };
    let marks = Marks::read(svc, &agents);
    let columns = match key {
        Some(key) => config.gui.columns_for(key),
        None => Status::ALL.to_vec(),
    };
    let heading = match page.scope {
        Some(Scope::Inbox) => (Cmd::Inbox.icon(), "Waiting for me".to_string()),
        Some(Scope::Review) => (Cmd::Review.icon(), "To review".to_string()),
        Some(Scope::MyTasks) => (Cmd::MyTasks.icon(), "My tasks".to_string()),
        Some(Scope::View(i)) => {
            (Cmd::View(i).icon(), config.gui.views.get(i).map(|v| v.name.clone()).unwrap_or_default())
        }
        _ => ("kanban", "Board".to_string()),
    };
    let name = page.project.as_ref().map_or(heading.1.clone(), |p| p.name.clone());
    let hidden = Status::ALL.into_iter().filter(|s| !columns.contains(s));
    let feed = match page.scope {
        Some(Scope::Inbox) => Some(feed::inbox(&page)?),
        Some(Scope::Review) => Some(feed::review(&page, &board, &agents.runs, &marks.branches)),
        _ => None,
    };
    let content = html! {
        @if let Some(e) = &error { p.error.bar role="alert" { (e) } }
        (chips(&page))
        @if let Some(feed) = &feed { (feed) } @else {
        (tabs(&page, &columns, &board))
        div.board id={ "board-" (key.unwrap_or("all")) } {
            @for status in &columns { (column(&page, *status, &board, &marks)) }
            // A drag shows the columns that the board hides.
            @for status in hidden {
                div.strip.zone.(status_class(status)) data-drop=(status.as_str()) {
                    (status_icon(status)) span.name { (status.label()) }
                }
            }
        }
        }
    };
    let tools = tools(&page, columns_count(&board), &agents.members);
    let (title, dialog) = dialog.map_or((name, None), |(title, html)| (title, Some(html)));
    Ok(page.html(Parts { title, heading, tools, content, dialog }))
}

/// The icon and the name of a view.
type Heading = (&'static str, String);

/// The agents, the plans, the schedules, the costs or the conversations of a project, in place of the board.
fn work(page: &Page, agents: &mut Agents, live: &Live) -> Result<Option<(Heading, Html)>, Error> {
    let heading = |cmd: &Cmd, name: &str| (cmd.icon(), name.to_string());
    Ok(match (page.params.view.as_str(), page.params.talk) {
        (AGENTS, _) => Some((heading(&Cmd::Agents, "Agents"), agents.page(page, live))),
        (CHATS, _) => Some((heading(&Cmd::Chats, "Conversations"), chats::content(page, live, &agents.members)?)),
        (PLANS, _) => Some((heading(&Cmd::Plans, "Plans"), plans::content(page, agents, live)?)),
        (SCHEDULES, _) => Some((heading(&Cmd::Schedules, "Schedules"), schedules::content(page, &agents.members)?)),
        (COSTS, _) => Some((heading(&Cmd::Costs, "Costs"), costs::content(page, &agents.members)?)),
        (_, 0) => None,
        (_, id) => Some((heading(&Cmd::Chats, "Conversation"), talk::content(page, live, id)?.1)),
    })
}

/// The terms of the filter. A click removes one.
fn chips(page: &Page) -> Html {
    let groups = filter::groups(&page.params.q);
    let without = |i: usize| {
        let others = groups.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, group)| group.as_str());
        page.href(&Params { q: others.collect::<Vec<_>>().join(" "), ..page.params.clone() })
    };
    html! {
        @if !groups.is_empty() {
            div.chips {
                span.muted { "Filter:" }
                @for (i, group) in groups.iter().enumerate() {
                    a.chip href=(without(i)) title="Remove this term" { span.name { (group) } (icon("x")) }
                }
            }
        }
    }
}

/// The controls of the header.
fn tools(page: &Page, shown: usize, members: &[Member]) -> Html {
    let q = &page.params.q;
    let group = page.params.group_by();
    html! {
        form.filter method="get" action=(page.path()) role="search" hx-trigger="input delay:300ms, submit" {
            label.search {
                (icon("search"))
                input #filter type="search" data-menu-of="#suggestions" name="q" value=(q) placeholder="Filter: tag:x status:todo priority:<=P1"
                    aria-label="Filter the cards" title="Filter the cards (/)" autocomplete="off";
            }
            @for (name, value) in page.params.others("q") { input type="hidden" name=(name) value=(value); }
            // The script fills it.
            div #suggestions.menu data-own popover="manual" data-source=(page.layer("/layer/suggestions", &[])) {}
        }
        @if !q.trim().is_empty() {
            span.muted.filter-count {
                (format_number(shown)) " of " (format_number(page.overview.filter_total)) " cards"
            }
        }
        button.icon-button type="button" popovertarget="saved-filters" title="Saved filters" { (icon("bookmark")) }
        div #saved-filters.menu.under popover {
            button.menu-item type="button" disabled[q.trim().is_empty()]
                data-layer=(address::with("/layer/view", &[("query", q)])) {
                (icon("plus")) span.name { "Save current filter…" }
            }
            @if !page.config.gui.views.is_empty() { hr; }
            @for view in &page.config.gui.views {
                @let params = Params { q: view.query.clone(), ..page.params.clone() };
                (menu_row("bookmark", &view.name, &Run::Go(page.href(&params))))
            }
        }
        @if let Some(p) = page.board_project() { (member_menu(page, members, &p.key)) }
        // The lists "Waiting for me" and "To review" have no columns.
        @if !matches!(page.scope, Some(Scope::Inbox | Scope::Review)) {
            button.button.wide type="button" popovertarget="group" title="Group the cards of each column" {
                "Group: " (group.label()) (icon("chevron-down"))
            }
            div #group.menu.under popover {
                @for (name, value) in GROUPS {
                    @let params = Params { group: name.into(), ..page.params.clone() };
                    (menu_row(if value == group { "check" } else { "layers" }, value.label(), &Run::Go(page.href(&params))))
                }
            }
        }
        @if let Some(p) = page.board_project() {
            button.button type="button" data-key="n" title="New card (N)" data-layer=(new_card(&p.key, Status::Todo)) {
                (icon("plus")) span.wide { "New card" }
            }
            button.icon-button.on[p.paused] type="button" title=(if p.paused { "Resume agents" } else { "Pause agents" })
                data-post="/do/pause" data-values=(json!({ "project": p.key, "on": !p.paused }).to_string()) {
                (icon(if p.paused { "play" } else { "pause" }))
            }
        }
        (page.selection())
    }
}

/// The members whose cards the board shows (G-189).
fn member_menu(page: &Page, members: &[Member], key: &str) -> Html {
    let q = &page.params.q;
    let selected = filter::selected_members(q);
    // The filter cannot have a quote in a name.
    let own = members.iter().filter(|m| m.project == key && m.archived_at.is_none() && !m.name.contains('"'));
    let names: Vec<&str> = own.map(|m| m.name.as_str()).collect();
    let label = match selected.as_slice() {
        [] => "Member".to_string(),
        [name] => name.clone(),
        list => format!("{} members", list.len()),
    };
    let go = |q: String| Run::Go(page.href(&Params { q, ..page.params.clone() }));
    let mark = |on: bool| if on { "check" } else { "user" };
    html! {
        @if !names.is_empty() {
            button.button.wide type="button" popovertarget="member"
                title="Show the cards that a member worked on or is assigned to" {
                span.name { (label) } (icon("chevron-down"))
            }
            div #member.menu.under popover {
                (menu_row(mark(selected.is_empty()), "All members", &go(filter::clear_members(q))))
                @for name in names {
                    @let on = selected.iter().any(|own| own == name);
                    (menu_row(mark(on), name, &go(filter::toggle_member(q, name))))
                }
            }
        }
    }
}

fn new_card(key: &str, status: Status) -> String {
    address::with("/layer/new", &[("project", key), ("status", status.as_str())])
}

/// The cards of the board, with the archived cards that it does not show.
fn columns_count(board: &Board) -> usize {
    Status::ALL.iter().map(|s| total(*s, board)).sum()
}

fn total(status: Status, board: &Board) -> usize {
    if status == Status::Archived { board.archived_total } else { board.columns[status.index()].len() }
}

/// `true` when the column can show as a narrow strip.
fn can_collapse(status: Status) -> bool {
    matches!(status, Status::Backlog | Status::Done | Status::Archived)
}

/// `true` when the column shows as a narrow strip (G-50, G-134).
fn is_strip(page: &Page, status: Status) -> bool {
    let first = match status {
        Status::Backlog => page.config.gui.backlog_collapsed,
        _ => true,
    };
    can_collapse(status) && first != page.params.is_changed(status)
}

/// The columns on a phone, which shows one column at a time.
fn tabs(page: &Page, columns: &[Status], board: &Board) -> Html {
    html! {
        nav.tabs aria-label="Columns" {
            @for status in columns {
                @let open = if is_strip(page, *status) { page.params.with_change(*status) } else { page.params.clone() };
                a href={ (page.href(&open)) "#col-" (status.as_str()) } data-column={ "col-" (status.as_str()) }
                    title=(status.label()) aria-label=(status.label()) {
                    (status_icon(*status)) span.name { (status.label()) } span.muted { (total(*status, board)) }
                }
            }
        }
    }
}

fn column(page: &Page, status: Status, board: &Board, marks: &Marks) -> Html {
    let (tasks, total) = (&board.columns[status.index()], total(status, board));
    let change = page.href(&page.params.with_change(status));
    if is_strip(page, status) {
        return html! {
            a.strip.(status_class(status)) id={ "strip-" (status.as_str()) } title={ "Open " (status.label()) }
                href=(change) data-drop=(status.as_str()) {
                (status_icon(status)) span.name { (status.label()) } (count_pill(total, palette::status_color(status)))
            }
        };
    }
    let limit = page.board_project().map_or(0, |p| p.wip_limit);
    let wip = (status == Status::Doing && limit > 0).then_some(limit);
    let full = wip.is_some_and(|limit| page.overview.doing_count as i64 >= limit);
    let warning = Some(palette::ORANGE);
    let has_menu = !ColumnAction::of(status, page.board_project().is_some()).is_empty();
    let key = page.project.as_ref().map_or("all", |p| p.key.as_str());
    html! {
        section.column.(status_class(status)).empty-column[tasks.is_empty()] id={ "col-" (status.as_str()) }
            aria-label=(status.label()) {
            header data-context title=[wip.map(|limit| format!("WIP limit {limit}"))] {
                (status_icon(status))
                h2.warning[full] { (status.label()) }
                (count_pill(total, if full { warning } else { None }))
                @if can_collapse(status) {
                    a.icon-button href=(change) title="Collapse column" { (icon("chevron-left")) }
                }
                @if has_menu {
                    button.icon-button type="button" title="Actions of the column" data-menu
                        data-layer=(page.layer("/layer/column", &[("status", status.as_str())])) { (icon("ellipsis")) }
                }
                @if let Some(p) = page.board_project() {
                    button.icon-button type="button" title="New card" data-layer=(new_card(&p.key, status)) {
                        (icon("plus"))
                    }
                }
            }
            @if let Some(limit) = wip {
                progress.wip.full[full] max=(limit) value=(page.overview.doing_count) aria-label="WIP limit" {}
            }
            @if status == Status::Archived { (archive_search(page, tasks.len(), total)) }
            ul.cards id={ "cards-" (key) "-" (status.as_str()) } data-drop=(status.as_str()) {
                (cards(page, tasks, marks))
            }
        }
    }
}

/// The search of the column Archived, and what the column shows (G-92).
fn archive_search(page: &Page, shown: usize, total: usize) -> Html {
    let text = &page.params.archive;
    html! {
        form.archive-search method="get" action=(page.path()) hx-trigger="input delay:300ms, submit" {
            label.search {
                (icon("search"))
                input #archive-search type="search" name="archive" value=(text) placeholder="Search archived cards"
                    aria-label="Search archived cards" autocomplete="off";
            }
            @for (name, value) in page.params.others("archive") { input type="hidden" name=(name) value=(value); }
        }
        p.muted.hint {
            @if !text.trim().is_empty() { (shown) " of " (total) " archived cards match." }
            @else if total > shown { "The last " (ARCHIVED_SHOWN) " archived cards. Search to find older cards." }
            @else { "Archived cards, newest first." }
        }
    }
}

/// The cards of a column, in lanes when the page groups them (G-29).
fn cards(page: &Page, tasks: &[Task], marks: &Marks) -> Html {
    let mut lanes: Vec<(Option<String>, Vec<usize>)> =
        lanes_for(tasks, page.params.group_by()).into_iter().map(|(name, rows)| (Some(name), rows)).collect();
    if lanes.is_empty() {
        lanes.push((None, (0..tasks.len()).collect()));
    }
    // A card with two tags is in two lanes.
    let all: usize = lanes.iter().map(|(_, rows)| rows.len()).sum();
    let shown = page.params.cards.max(CARDS);
    let next = lanes.iter().flat_map(|(_, rows)| rows).nth(shown).and_then(|row| tasks.get(*row));
    let mut left = shown;
    html! {
        @for (lane, (name, rows)) in lanes.iter().enumerate() {
            @let own = rows.len().min(left);
            @if let Some(name) = name && own > 0 { li.lane { span.name { (name) } (count_pill(rows.len(), None)) } }
            @for t in rows.iter().take(own).filter_map(|row| tasks.get(*row)) {
                li id={ "card-" (t.id) "-" (lane) } data-card=(t.reference) data-context draggable="true"
                    data-can-queue[marks.branches.can_queue(t)] {
                    (card(page, t, marks))
                }
            }
            ({ left -= own; "" })
        }
        @if let Some(next) = next {
            li data-next=(next.reference) {
                a.button href=(page.href(&Params { cards: shown + CARDS, ..page.params.clone() })) {
                    "Show more (" (all - shown) ")"
                }
            }
        }
    }
}

/// One card: ID and priority, the title, then tags and the owner.
fn card(page: &Page, t: &Task, marks: &Marks) -> Html {
    let waits = marks::waits_text(t);
    let run = marks.agents.runs.cards.get(&t.id);
    let names = Names { config: page.config, members: &marks.agents.members };
    let cost = marks.costs.get(&t.id).and_then(|spent| Some((spent.cost_text()?, spent.text()?)));
    let doing = t.status == Status::Doing;
    html! {
        article.card.waits[waits.is_some()].asks[t.status == Status::AwaitingHuman] {
            div.line {
                @if page.overview.unread.contains(&t.id) { span.unread title="Changed by an agent" {} }
                @if let Some(waits) = &waits { span title=(waits) { (icon("link")) } }
                span.reference { (t.reference) }
                @if marks.agents.flow.next.contains(&t.id) { span.pill title="Next card for the agents" { "Next" } }
                @if let Some((cost, text)) = cost { span title={ "Agents: " (text) } { (cost) } }
                @if let Some(p) = t.priority { (priority_bars(p)) }
                button.icon-button.more type="button" title="Actions of the card" data-menu
                    data-layer=(address::with("/layer/card", &[("card", &t.reference)])) { (icon("ellipsis")) }
            }
            // The link covers the card.
            h3 { a.cover href=(page.card(&t.reference)) draggable="false" { (plain_title(&t.title)) } }
            div.line {
                (labels(page, t))
                @if let Some((added, removed)) = t.code_stat { (code_stat(added, removed, t.checked)) }
                (approval(t, marks, &names))
                (counted("list-tree", t.children, "Subtasks"))
                @if !doing { (counted("list-checks", steps(t), "Steps")) }
                (queue(t, marks))
                (request(t, marks))
                (agents::card_marks(page, marks.agents, t.id))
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
        let href = page.href(&Params { q, ..page.params.clone() });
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
    let progress = marks.agents.runs.progress.get(&t.id);
    let agents = marks.agents.runs.approvals.get(&t.id);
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
    let queue = &marks.agents.runs.merge_queue;
    html! {
        @if let Some(q) = queue.iter().find(|q| q.task_id == t.id) {
            @let color = if q.reason.is_empty() { palette::ACCENT } else { palette::DANGER };
            span title=(marks::queue_text(queue, q)) { (colored(("git-merge", Some(color)))) }
        }
    }
}

fn request(t: &Task, marks: &Marks) -> Html {
    html! {
        @if let Some(q) = marks.branches.requests.get(&RequestOf::Card(t.id)) {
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
