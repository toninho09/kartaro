//! The view "Overview": the totals, one card for each project and the activity of all the projects.
//! Doc: docs/gui/layout/overview.md

use std::collections::{HashMap, HashSet};

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, Hsla, SharedString, Window, div, relative};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::menu::ContextMenuExt;
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::journal::OrLog;
use kartaro_core::schedule::{Date, add_days, local_date, local_zone};
use kartaro_core::usage::{Spent, since_days};
use kartaro_core::{
    DayWork, InboxItem, OverviewEvent, OverviewEventKind, PlanCount, PlanState, Project, ProjectOverview, Status, Task,
    age, now,
};

use super::agents::Row;
use super::palette::Cmd;
use super::plan::PlanTab;
use super::sidebar::project_mark;
use super::switcher::project_menu;
use super::widgets::plain_title;
use super::{KartaroApp, Scope, avatar, tooltip_text};
use crate::theme;
use crate::theme::px;

/// The time ranges of the charts and of the activity, in days.
const RANGES: [i64; 2] = [7, 30];
/// The most items, agents and plans in a card that is not expanded.
const ITEMS: usize = 4;
const PLANS: usize = 3;
/// The most cards to review in an expanded card. "To review" has all of them.
const REVIEWS: usize = 20;
const EVENTS: usize = 40;
/// The maximum height of the rows of the activity. More rows scroll.
const FEED_HEIGHT: f32 = 600.;

/// The data of the view. A reload fills it while the view is open.
#[derive(Default)]
pub(super) struct OverviewView {
    projects: HashMap<i64, ProjectOverview>,
    events: Vec<OverviewEvent>,
    reviews: Vec<Task>,
    /// An index in `RANGES`.
    range: usize,
    /// The questions that show their answer form.
    answering: HashSet<i64>,
    /// The projects that show all their items.
    expanded: HashSet<i64>,
}

impl OverviewView {
    fn days(&self) -> i64 {
        RANGES[self.range]
    }
}

/// The order of the cards.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Section {
    NeedsYou,
    Working,
    Quiet,
}

/// One item of "For you", with the ID of its question when the card can answer it.
struct Item {
    row: Row,
    question: Option<i64>,
}

/// What a project shows in addition to its `ProjectOverview`.
#[derive(Default)]
struct Now {
    items: Vec<Item>,
    agents: Vec<Row>,
    waiting: usize,
    reviews: usize,
    failed: usize,
}

impl Now {
    /// The first section that applies.
    fn section(&self) -> Section {
        if self.waiting + self.reviews + self.failed > 0 || !self.items.is_empty() {
            Section::NeedsYou
        } else if !self.agents.is_empty() {
            Section::Working
        } else {
            Section::Quiet
        }
    }
}

/// The work of each of the last `days` days, with the empty days.
fn day_bars(projects: &[&ProjectOverview], days: i64, today: Date) -> Vec<(Date, DayWork)> {
    let work = |day: Date| {
        let mut all = DayWork::default();
        for d in projects.iter().filter_map(|p| p.days.get(&day)) {
            all.done += d.done;
            all.spent.add(&d.spent);
        }
        (day, all)
    };
    (1 - days..=0).map(|n| work(add_days(today, n))).collect()
}

fn total(bars: &[(Date, DayWork)]) -> (usize, Spent) {
    bars.iter().fold(Default::default(), |(done, mut spent), (_, d)| {
        spent.add(&d.spent);
        (done + d.done, spent)
    })
}

impl KartaroApp {
    /// Reads the state of the projects while the view is open.
    pub(super) fn reload_overview(&mut self) {
        if self.scope != Some(Scope::Overview) {
            return;
        }
        let tz = local_zone();
        let since = since_days(self.overview.days(), now(), &tz);
        self.overview.projects = self.svc.overview(since, &tz).or_log("read.overview").unwrap_or_default();
        self.overview.events =
            self.svc.overview_events(since, EVENTS).or_log("read.overview_events").unwrap_or_default();
        self.overview.reviews =
            self.svc.list_tasks(None, "status:review", None).or_log("read.list_tasks").unwrap_or_default();
    }

    /// What waits and who works now, by the key of the project. The key "" has the terminals with no project.
    fn projects_now(&self, cx: &mut Context<Self>) -> HashMap<String, Now> {
        let mut all: HashMap<String, Now> = HashMap::new();
        for (key, waiting) in self.waiting_by_project(cx) {
            all.entry(key).or_default().waiting = waiting;
        }
        for item in &self.inbox {
            let row = self.question_row(item, cx);
            all.entry(item.task.project.clone())
                .or_default()
                .items
                .push(Item { row, question: Some(item.question.id) });
        }
        let agents = self.agent_rows(now(), cx);
        let mut shown: HashSet<SharedString> = HashSet::new();
        let mut cards: HashSet<String> = self.inbox.iter().map(|i| i.task.reference.clone()).collect();
        for row in agents.attention {
            let state = all.entry(row.project.clone()).or_default();
            state.failed += usize::from(row.danger);
            // The question of the card is already an item.
            if !row.danger && row.reference.as_ref().is_some_and(|r| cards.contains(r)) {
                continue;
            }
            shown.insert(row.id.clone());
            cards.extend(row.reference.clone());
            state.items.push(Item { row, question: None });
        }
        // The agents that run show before the ones that wait for a slot.
        let mut working = agents.working;
        working.sort_by_key(|row| agents.queued.contains(&row.id));
        for row in working {
            all.entry(row.project.clone()).or_default().agents.push(row);
        }
        for bell in self.listed_bells(cx) {
            let ids = [format!("agent-terminal-{}", bell.id), format!("agent-talk-{}", bell.id)];
            let card = self.talk(bell.id, cx).and_then(|t| t.read(cx).reference.clone());
            if ids.iter().any(|id| shown.contains(id.as_str())) || card.is_some_and(|r| cards.contains(&r)) {
                continue;
            }
            let (id, key) = (bell.id, bell.home.unwrap_or_default());
            let open = Button::new(("overview-bell", id))
                .on_click(cx.listener(move |this, _, window, cx| this.show_terminal(id, window, cx)));
            let row = waiting_row(format!("overview-bell-row-{id}"), IconName::Bell, bell.title, &key, open);
            all.entry(key).or_default().items.push(Item { row, question: None });
        }
        for p in self.waiting_plans() {
            let id = p.id;
            let open = Button::new(("overview-plan", id as u64))
                .on_click(cx.listener(move |this, _, window, cx| this.open_plan(id, PlanTab::Card, window, cx)));
            let failed = p.state == PlanState::Failed;
            let row = waiting_row(
                format!("overview-plan-row-{id}"),
                Lucide::ListOrdered,
                first_line(&p.goal),
                &p.project,
                open,
            );
            let detail = match (failed, self.plan_asks.get(&id)) {
                (true, _) => format!("The plan failed: {}", p.reason),
                (false, Some(text)) => text.to_string(),
                (false, None) => format!("A draft of a plan, {} cards", p.items.len()),
            };
            let row = Row { detail: Some(detail), danger: failed, ..row };
            all.entry(p.project.clone()).or_default().items.push(Item { row, question: None });
        }
        for p in &self.approved_plans {
            let Some(change) = self.plan_changes.get(&p.id) else { continue };
            let (id, key) = (p.id, p.project.clone());
            let open = Button::new(("overview-change", id as u64))
                .on_click(cx.listener(move |this, _, window, cx| this.open_plan_progress(&key, id, window, cx)));
            let row = waiting_row(
                format!("overview-change-row-{id}"),
                Lucide::ListOrdered,
                first_line(&p.goal),
                &p.project,
                open,
            );
            let row = Row { detail: Some(format!("A change to the plan: {}", change.reason)), ..row };
            all.entry(p.project.clone()).or_default().items.push(Item { row, question: None });
        }
        for note in &self.memory_form.pending {
            let project = self.projects.iter().find(|p| p.key == note.project).map(|p| p.id);
            let open = Button::new(("overview-note", note.id as u64)).on_click(cx.listener(move |this, _, _, cx| {
                if let Some(project) = project {
                    this.open_project_view(project, Scope::Inbox, cx);
                }
            }));
            let title = first_line(&note.body);
            let row =
                waiting_row(format!("overview-note-row-{}", note.id), Lucide::BookOpen, title, &note.project, open);
            let row = Row { detail: Some(format!("{} suggests a note for the memory", note.author)), ..row };
            all.entry(note.project.clone()).or_default().items.push(Item { row, question: None });
        }
        for t in &self.overview.reviews {
            let state = all.entry(t.project.clone()).or_default();
            state.reviews += 1;
            if state.reviews <= REVIEWS {
                let row = Row { label: String::new(), ..self.review_row(t, cx) };
                state.items.push(Item { row, question: None });
            }
        }
        all
    }

    fn question_row(&self, item: &InboxItem, cx: &mut Context<Self>) -> Row {
        let id = item.question.id;
        let open = self.overview.answering.contains(&id);
        let text = item.question.questions.first().map_or(&item.question.body, |q| &q.question);
        let button = Button::new(("overview-answer", id as u64)).label(if open { "Close" } else { "Answer" }).xsmall();
        let button = if open { button.ghost() } else { button.primary() };
        Row {
            id: format!("overview-question-{id}").into(),
            icon: theme::status_icon(Status::AwaitingHuman, cx).xsmall().into_any_element(),
            agent: item.question.author.clone(),
            member: None,
            reference: Some(item.task.reference.clone()),
            title: item.task.title.clone(),
            project: item.task.project.clone(),
            label: String::new(),
            time: age(item.question.created_at, now()),
            mark: None,
            detail: Some(first_line(text)),
            danger: false,
            actions: vec![
                button
                    .on_click(cx.listener(move |this, _, _, cx| {
                        toggle(&mut this.overview.answering, id);
                        cx.notify();
                    }))
                    .into_any_element(),
            ],
        }
    }

    pub(super) fn render_overview(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut states = self.projects_now(cx);
        let today = local_date(now(), &local_zone());
        let other = states.remove("").filter(|s| !s.items.is_empty());
        let mut projects: Vec<(&Project, Now)> = self
            .numbered_projects()
            .iter()
            .filter_map(|id| self.projects.iter().find(|p| p.id == *id))
            .map(|p| (p, states.remove(&p.key).unwrap_or_default()))
            .collect();
        // The sort keeps the order of the switcher in each section.
        projects.sort_by_key(|(_, state)| state.section());
        let totals = self.overview_totals(&projects, today, cx);
        let count = if self.narrow { 1 } else { 2 };
        let mut columns: Vec<gpui::Div> = (0..count).map(|_| v_flex().flex_1().min_w_0().gap_3()).collect();
        // Each card goes to the column with the fewest rows. An open answer form does not move the cards.
        let mut rows = vec![0; count];
        let mut add = |size: usize, card: AnyElement| {
            let i = (0..count).min_by_key(|i| rows[*i]).unwrap_or_default();
            rows[i] += size;
            columns[i].extend([card]);
        };
        if let Some(state) = other {
            add(state.items.len(), self.other_card(state, cx));
        }
        for (p, state) in projects {
            let limit = if self.overview.expanded.contains(&p.id) { usize::MAX } else { ITEMS };
            // The header and the charts are as high as 2 rows.
            let size = 2 + state.items.len().min(limit) + state.agents.len().min(limit);
            add(size, self.project_card(p, state, today, cx));
        }
        let feed = self.overview_feed(today, cx);
        let grid = h_flex().flex_1().min_w_0().items_start().gap_3().children(columns);
        let main = match self.narrow {
            true => v_flex().gap_3().child(h_flex().w_full().child(grid)).child(feed),
            false => h_flex().items_start().gap_3().child(grid).child(div().flex_none().w(px(300.)).child(feed)),
        };
        let list = v_flex()
            .id("overview")
            .w_full()
            .max_w(px(1500.))
            .h_full()
            .min_h_0()
            .gap_3()
            .p_1()
            .overflow_y_scroll()
            .children(self.render_away(cx))
            .child(totals)
            .child(main.flex_none().w_full());
        h_flex().flex_1().min_w_0().h_full().min_h_0().justify_center().child(list).into_any_element()
    }

    /// The numbers of all the projects, with the charts and the time range.
    fn overview_totals(&self, projects: &[(&Project, Now)], today: Date, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let days = self.overview.days();
        let data: Vec<&ProjectOverview> = self.overview.projects.values().collect();
        let bars = day_bars(&data, days, today);
        let (done, spent) = total(&bars);
        let needs = projects.iter().filter(|(_, s)| s.section() == Section::NeedsYou).count();
        // The same number as in the sidebar.
        let (agents, _) = self.agents_count(cx);
        let tile = |label: String, value: String, color: Hsla| {
            v_flex()
                .flex_none()
                .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).text_color(color).child(value))
                .child(div().text_xs().text_color(muted).child(label))
        };
        let text = cx.theme().foreground;
        let color = |n: usize, color: Hsla| if n > 0 { theme::text_color(color, cx) } else { muted };
        let needs_color = color(needs, theme::question_color());
        let agents_color = color(agents, theme::status_color(Status::Doing, cx));
        let of = format!("of {} projects need you", projects.len());
        let at_work = if agents == 1 { "agent at work" } else { "agents at work" };
        let ranges = h_flex().flex_none().gap_1().children(RANGES.iter().enumerate().map(|(i, days)| {
            let button = Button::new(("overview-range", i)).label(format!("{days} days")).xsmall();
            let button = if i == self.overview.range { button.outline() } else { button.ghost() };
            button.on_click(cx.listener(move |this, _, _, cx| {
                this.overview.range = i;
                this.reload_overview();
                cx.notify();
            }))
        }));
        let chart = |tile: gpui::Div, chart: AnyElement| {
            h_flex().flex_1().min_w(px(200.)).gap_3().child(tile).child(div().flex_1().min_w_0().child(chart))
        };
        let cost = spent.cost_text().unwrap_or_else(|| "–".into());
        panel(cx)
            .flex_none()
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_x_6()
                    .gap_y_3()
                    .px_4()
                    .py_3()
                    .child(tile(of, needs.to_string(), needs_color))
                    .child(tile(at_work.into(), agents.to_string(), agents_color))
                    .child(chart(tile("cards done".into(), done.to_string(), text), done_chart("all", &bars, 44., cx)))
                    .child(chart(tile("cost of the agents".into(), cost, text), cost_chart("all", &bars, 44., cx)))
                    .child(ranges),
            )
            .into_any_element()
    }

    fn project_card(&self, p: &Project, mut state: Now, today: Date, cx: &mut Context<Self>) -> AnyElement {
        let empty = ProjectOverview::default();
        let data = self.overview.projects.get(&p.id).unwrap_or(&empty);
        let (id, muted) = (p.id, cx.theme().muted_foreground);
        let section = state.section();
        let pills = [
            ("waiting", state.waiting, theme::question_color(), Scope::Inbox),
            ("to review", state.reviews, theme::status_color(Status::Review, cx), Scope::Review),
            ("failed", state.failed, cx.theme().danger, Scope::Agents),
        ];
        let pills = pills
            .into_iter()
            .filter(|(_, n, ..)| *n > 0)
            .map(|(label, n, color, scope)| attention_pill(id, label, n, color, scope, cx))
            .collect::<Vec<_>>();
        let last = data.last_activity.map(|at| {
            div()
                .id(("overview-last", id as u64))
                .flex_none()
                .text_xs()
                .text_color(muted)
                .tooltip(tooltip_text("The last activity"))
                .child(format!("{} ago", age(at, now())))
        });
        let counts = match p.paused {
            true => format!("Paused · {} todo · {} doing", data.todo, data.doing),
            false => format!("{} todo · {} doing", data.todo, data.doing),
        };
        let weak = cx.entity().downgrade();
        let (key, name) = (p.key.clone(), p.name.clone());
        let hover = cx.theme().muted.opacity(0.5);
        let header = h_flex()
            .id(("overview-project", id as u64))
            .gap_2p5()
            .px_4()
            .py_3()
            .cursor_pointer()
            .hover(move |d| d.bg(hover))
            .on_click(cx.listener(move |this, _, window, cx| this.run_cmd(Cmd::Project(id), window, cx)))
            .child(project_mark(p, 28.))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().text_sm().font_weight(FontWeight::SEMIBOLD).child(p.name.clone()))
                    .child(div().truncate().text_xs().text_color(muted).child(counts)),
            )
            .child(v_flex().flex_none().items_end().gap_1().child(h_flex().gap_1().children(pills)).children(last))
            .context_menu(move |menu, window, cx| {
                project_menu(menu, key.clone(), name.clone(), weak.clone(), window, cx)
            });

        let expanded = self.overview.expanded.contains(&id);
        let all = state.items.len().max(state.agents.len());
        let limit = if expanded { usize::MAX } else { ITEMS };
        let hidden = state.items.len().saturating_sub(limit) + state.agents.len().saturating_sub(limit);
        state.items.truncate(limit);
        state.agents.truncate(limit);
        let more = (hidden > 0 || (expanded && all > ITEMS)).then(|| {
            let label = if expanded { "Show less".to_string() } else { format!("Show {hidden} more") };
            h_flex().px_3().pb_2().child(
                Button::new(("overview-more", id as u64)).label(label).ghost().xsmall().on_click(cx.listener(
                    move |this, _, _, cx| {
                        toggle(&mut this.overview.expanded, id);
                        cx.notify();
                    },
                )),
            )
        });
        let items = state.items.into_iter().map(|item| self.item(item, cx)).collect::<Vec<_>>();
        let agents = state.agents.into_iter().map(|row| compact_row(row, cx)).collect::<Vec<_>>();

        let more_plans = data.plans.len().saturating_sub(PLANS);
        let plans = data.plans.iter().take(PLANS).map(|plan| plan_line(&p.key, plan, cx)).collect::<Vec<_>>();
        let bars = day_bars(&[data], self.overview.days(), today);
        let (done, spent) = total(&bars);
        let key = format!("project-{id}");
        let trend = |label: String, chart: AnyElement| {
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(div().truncate().text_xs().text_color(muted).child(label))
                .child(chart)
        };
        let footer = if data.days.is_empty() {
            div()
                .text_xs()
                .text_color(muted)
                .child(format!("No finished card and no cost in the last {} days", self.overview.days()))
        } else {
            h_flex().gap_4().child(trend(format!("{done} done"), done_chart(&key, &bars, 32., cx))).child(trend(
                format!("{} cost", spent.cost_text().unwrap_or_else(|| "No".into())),
                cost_chart(&key, &bars, 32., cx),
            ))
        };
        let border = cx.theme().border;
        panel(cx)
            .child(header)
            .children(part("For you", items, cx))
            .children(part("Agents at work", agents, cx))
            .children(more)
            .children(part("Plans", plans, cx))
            .when(more_plans > 0, |d| {
                d.child(div().px_4().pb_2().text_xs().text_color(muted).child(format!("+{more_plans} more")))
            })
            .child(div().px_4().py_3().border_t_1().border_color(border).child(footer))
            // Last, so the lines between the parts do not cut it.
            .when(section == Section::NeedsYou, |d| d.child(super::board::attention_bar(theme::question_color())))
            .into_any_element()
    }

    /// The terminals that wait and have no project.
    fn other_card(&self, state: Now, cx: &mut Context<Self>) -> AnyElement {
        let items = state.items.into_iter().map(|item| self.item(item, cx)).collect::<Vec<_>>();
        panel(cx)
            .children(part("No project", items, cx))
            .child(super::board::attention_bar(theme::question_color()))
            .into_any_element()
    }

    /// A row of "For you", with the answer form when it is open.
    fn item(&self, item: Item, cx: &mut Context<Self>) -> AnyElement {
        let form = item
            .question
            .filter(|id| self.overview.answering.contains(id))
            .and_then(|id| self.inbox_forms.iter().find(|f| f.read(cx).id == id).cloned());
        v_flex()
            .child(compact_row(item.row, cx))
            .children(form.map(|form| div().px_4().pb_3().child(form)))
            .into_any_element()
    }

    /// The finished cards, the approved plans and the failures of all the projects.
    fn overview_feed(&self, today: Date, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let tz = local_zone();
        // The title stays in its place. Only the rows scroll.
        let title = div().px_4().pt_3().pb_1().text_sm().font_weight(FontWeight::SEMIBOLD).child("Activity");
        let mut list = v_flex().id("overview-activity").max_h(px(FEED_HEIGHT)).overflow_y_scroll().pb_2();
        if self.overview.events.is_empty() {
            let text = format!("Nothing in the last {} days", self.overview.days());
            list = list.child(div().px_4().pb_1().text_xs().text_color(muted).child(text));
        }
        let mut day = None;
        for (i, event) in self.overview.events.iter().enumerate() {
            let date = local_date(event.at, &tz);
            if day != Some(date) {
                day = Some(date);
                let label = match date {
                    d if d == today => "Today".to_string(),
                    d if d == add_days(today, -1) => "Yesterday".to_string(),
                    d => d.strftime("%b %-d").to_string(),
                };
                list = list.child(div().px_4().pt_2().pb_1().text_xs().text_color(muted).child(label));
            }
            list = list.child(self.event_row(i, event, cx));
        }
        panel(cx).child(title).child(list).into_any_element()
    }

    fn event_row(&self, i: usize, event: &OverviewEvent, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, hover) = (theme.muted_foreground, theme.muted.opacity(0.5));
        let (icon, color, verb): (Icon, Hsla, &str) = match event.kind {
            OverviewEventKind::Finished => (IconName::CircleCheck.into(), theme::hex(theme::GREEN), "done"),
            OverviewEventKind::PlanApproved => (Lucide::ListOrdered.into(), theme.primary, "plan approved"),
            OverviewEventKind::Failed => (IconName::CircleX.into(), theme.danger, "failed"),
        };
        let name = self.projects.iter().find(|p| p.key == event.project).map_or(&event.project, |p| &p.name);
        let what = event.reference.as_ref().unwrap_or(name);
        let title = plain_title(&first_line(&event.title));
        let tip = if event.detail.is_empty() { title.clone() } else { format!("{title}\n{}", event.detail) };
        let (reference, plan, project) = (event.reference.clone(), event.plan, event.project.clone());
        h_flex()
            .id(("overview-event", i))
            .items_start()
            .gap_2()
            .px_4()
            .py_1p5()
            .cursor_pointer()
            .hover(move |d| d.bg(hover))
            .tooltip(tooltip_text(tip))
            .on_click(cx.listener(move |this, _, window, cx| match (&reference, plan) {
                (Some(reference), _) => {
                    let _ = this.open_reference(reference, window, cx);
                }
                (None, Some(plan)) => this.open_plan_progress(&project, plan, window, cx),
                (None, None) => {
                    if let Some(id) = this.projects.iter().find(|p| p.key == project).map(|p| p.id) {
                        this.open_project_view(id, Scope::Agents, cx);
                    }
                }
            }))
            .child(div().flex_none().pt_0p5().child(icon.xsmall().text_color(color)))
            .child(
                v_flex().flex_1().min_w_0().child(div().truncate().text_sm().child(title)).child(
                    h_flex()
                        .gap_2()
                        .text_xs()
                        .text_color(muted)
                        .child(div().flex_1().min_w_0().truncate().child(format!("{what} · {verb}")))
                        .child(div().flex_none().child(age(event.at, now()))),
                ),
            )
            .into_any_element()
    }
}

fn toggle(set: &mut HashSet<i64>, id: i64) {
    if !set.remove(&id) {
        set.insert(id);
    }
}

fn first_line(text: &str) -> String {
    text.trim().lines().next().unwrap_or_default().to_string()
}

/// The row of something that waits and has no card. `open` gets its label here.
fn waiting_row(id: String, icon: impl Into<Icon>, title: String, project: &str, open: Button) -> Row {
    Row {
        id: id.into(),
        icon: icon.into().xsmall().text_color(theme::question_color()).into_any_element(),
        agent: String::new(),
        member: None,
        reference: None,
        title,
        project: project.to_string(),
        label: String::new(),
        time: String::new(),
        mark: None,
        detail: None,
        danger: false,
        actions: vec![open.label("Open").outline().xsmall().into_any_element()],
    }
}

fn panel(cx: &gpui::App) -> gpui::Div {
    v_flex()
        .w_full()
        .relative()
        .rounded(cx.theme().radius_lg)
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().popover)
        .shadow(theme::card_shadow(cx))
        .overflow_hidden()
}

/// A part of a card with its name. `None` with no rows.
fn part(name: &'static str, rows: Vec<AnyElement>, cx: &gpui::App) -> Option<AnyElement> {
    let theme = cx.theme();
    (!rows.is_empty()).then(|| {
        v_flex()
            .border_t_1()
            .border_color(theme.border)
            .py_2()
            .child(
                div()
                    .px_4()
                    .pb_1()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.muted_foreground)
                    .child(name),
            )
            .children(rows)
            .into_any_element()
    })
}

/// A row in two lines for a narrow card: the title and the time, then the agent, the detail and the buttons.
fn compact_row(row: Row, cx: &mut Context<KartaroApp>) -> AnyElement {
    let theme = cx.theme();
    let (muted, primary) = (theme.muted_foreground, theme.primary);
    let detail_color = if row.danger { theme::text_color(theme.danger, cx) } else { muted };
    let name = if row.title.is_empty() { row.label.clone() } else { plain_title(&row.title) };
    let agent = row.member.map_or_else(|| row.agent.clone(), |m| m.name);
    let mut title = div()
        .id(SharedString::from(format!("{}-title", row.id)))
        .flex_1()
        .min_w_0()
        .truncate()
        .text_sm()
        .font_weight(FontWeight::MEDIUM)
        .child(name);
    if let Some(reference) = row.reference.clone() {
        title = title.cursor_pointer().hover(move |d| d.text_color(primary)).on_click(cx.listener(
            move |this, _, window, cx| {
                let _ = this.open_reference(&reference, window, cx);
            },
        ));
    }
    let mono = theme.mono_font_family.clone();
    let detail = row.detail.unwrap_or(row.label);
    h_flex()
        .id(row.id.clone())
        .items_start()
        .gap_2()
        .px_4()
        .py_1p5()
        .child(div().flex_none().w(px(16.)).pt_0p5().child(row.icon))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(
                    h_flex()
                        .gap_2()
                        .children(
                            row.reference
                                .map(|r| div().flex_none().text_xs().text_color(muted).font_family(mono).child(r)),
                        )
                        .child(title)
                        .child(div().flex_none().text_xs().text_color(muted).child(row.time)),
                )
                .child(
                    h_flex()
                        .min_h(px(22.))
                        .gap_1p5()
                        .text_xs()
                        .when(!agent.is_empty(), |d| {
                            d.child(
                                div()
                                    .id(SharedString::from(format!("{}-agent", row.id)))
                                    .flex_none()
                                    .tooltip(tooltip_text(theme::agent_display(&agent)))
                                    .child(avatar(&agent, 16., cx)),
                            )
                        })
                        .children(row.mark)
                        .child(
                            div()
                                .id(SharedString::from(format!("{}-detail", row.id)))
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(detail_color)
                                .when(!detail.is_empty(), |d| d.tooltip(tooltip_text(detail.clone())))
                                .child(detail),
                        )
                        .child(h_flex().flex_none().gap_1().children(row.actions)),
                ),
        )
        .into_any_element()
}

/// For example "2 waiting". A click opens the view `scope` of the project.
fn attention_pill(
    project: i64,
    label: &'static str,
    count: usize,
    color: Hsla,
    scope: Scope,
    cx: &mut Context<KartaroApp>,
) -> AnyElement {
    div()
        .id(SharedString::from(format!("overview-{project}-{label}")))
        .flex_none()
        .px_1p5()
        .rounded_full()
        .bg(color.opacity(0.14))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme::text_color(color, cx))
        .cursor_pointer()
        .hover(move |d| d.bg(color.opacity(0.28)))
        .on_click(cx.listener(move |this, _, _, cx| {
            // The header of the card opens the project.
            cx.stop_propagation();
            this.open_project_view(project, scope, cx);
        }))
        .child(format!("{count} {label}"))
        .into_any_element()
}

/// The goal, the bar and the count of a plan. A click opens its progress page.
fn plan_line(project: &str, plan: &PlanCount, cx: &mut Context<KartaroApp>) -> AnyElement {
    let part = plan.done as f32 / plan.total.max(1) as f32;
    let (id, project) = (plan.id, project.to_string());
    let hover = cx.theme().muted.opacity(0.5);
    h_flex()
        .id(("overview-plan-line", id as u64))
        .gap_2()
        .px_4()
        .py_1()
        .cursor_pointer()
        .hover(move |d| d.bg(hover))
        .on_click(
            cx.listener(move |this, _, window: &mut Window, cx| this.open_plan_progress(&project, id, window, cx)),
        )
        .child(div().flex_1().min_w_0().truncate().text_sm().child(first_line(&plan.goal)))
        .child(
            div()
                .flex_none()
                .w(px(80.))
                .h(px(6.))
                .rounded_full()
                .overflow_hidden()
                .bg(cx.theme().muted)
                .child(div().h_full().w(relative(part)).bg(theme::hex(theme::GREEN))),
        )
        .child(
            div()
                .flex_none()
                .w(px(36.))
                .text_right()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(format!("{}/{}", plan.done, plan.total)),
        )
        .into_any_element()
}

fn done_chart(id: &str, bars: &[(Date, DayWork)], height: f32, cx: &gpui::App) -> AnyElement {
    let values = bars.iter().map(|(_, d)| (d.done as f64, format!("{} done", d.done)));
    small_chart(&format!("overview-done-{id}"), bars, values.collect(), theme::hex(theme::GREEN), height, cx)
}

fn cost_chart(id: &str, bars: &[(Date, DayWork)], height: f32, cx: &gpui::App) -> AnyElement {
    let text = |s: &Spent| s.cost_text().unwrap_or_else(|| "no cost".into());
    let values = bars.iter().map(|(_, d)| (d.spent.cost.unwrap_or(0.), text(&d.spent)));
    small_chart(&format!("overview-cost-{id}"), bars, values.collect(), theme::hex(theme::ACCENT), height, cx)
}

/// One column for each day. The highest column has the full height.
fn small_chart(
    id: &str,
    bars: &[(Date, DayWork)],
    values: Vec<(f64, String)>,
    color: Hsla,
    height: f32,
    cx: &gpui::App,
) -> AnyElement {
    let max = values.iter().map(|(v, _)| *v).fold(0., f64::max).max(f64::MIN_POSITIVE);
    let columns = bars
        .iter()
        .zip(values)
        .map(|((day, _), (value, text))| ((value / max) as f32, format!("{}: {text}", day.strftime("%b %-d"))));
    h_flex()
        .w_full()
        .h(px(height))
        .items_end()
        .gap(px(2.))
        .border_b_1()
        .border_color(cx.theme().border)
        .children(super::costs::chart_columns(id, columns, color, cx))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_is_in_the_first_section_that_applies() {
        assert_eq!(Now::default().section(), Section::Quiet);
        for state in [
            Now { waiting: 1, ..Default::default() },
            Now { reviews: 1, ..Default::default() },
            Now { failed: 1, ..Default::default() },
        ] {
            assert_eq!(state.section(), Section::NeedsYou);
        }
        assert!(Section::NeedsYou < Section::Working && Section::Working < Section::Quiet);
    }

    #[test]
    fn the_charts_have_the_empty_days_and_the_sum_of_the_projects() {
        let today = local_date(now(), &local_zone());
        let work = |done, cost| DayWork { done, spent: Spent { cost: Some(cost), sessions: 1, ..Default::default() } };
        let project =
            |day, done, cost| ProjectOverview { days: [(day, work(done, cost))].into(), ..Default::default() };
        let (a, b) = (project(today, 2, 1.), project(today, 1, 0.5));
        let old = project(add_days(today, -7), 9, 9.);
        let bars = day_bars(&[&a, &b, &old], 7, today);
        assert_eq!(bars.len(), 7);
        assert_eq!(bars[0].1, DayWork::default());
        let (done, spent) = total(&bars);
        assert_eq!((done, spent.cost, spent.sessions), (3, Some(1.5), 2));
    }
}
