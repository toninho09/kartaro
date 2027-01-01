//! The sidebar: the project switcher, the pages and the views of the project, the terminals and the
//! settings. "All projects" has the views of all the projects.
//! Doc: docs/gui/layout/window.md

use gpui::FontWeight;
use gpui::prelude::*;
use gpui::{AnyElement, ClickEvent, Context, ElementId, Hsla, div, linear_color_stop, linear_gradient};
use gpui_component::menu::ContextMenuExt;
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, TitleBar, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::Status;

use super::palette::Cmd;
use super::{KartaroApp, SIDEBAR_W, Scope, count_pill, tooltip_text};
use crate::theme;
use crate::theme::px;

/// A page of the project: the element ID, the name, the icon, the count, "it shows now" and the command.
type PageRow = (&'static str, &'static str, Icon, Option<(usize, Hsla)>, bool, Cmd);

impl KartaroApp {
    pub(super) fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let switcher = self.render_switcher_button(cx);
        let guide = self.render_guide_item(cx);
        let pages = self.render_page_items(cx);
        let attention = self.render_attention_items(cx);
        let views = self.render_view_items(cx);
        let terminals = self.render_terminal_items(cx);
        let new_terminal = plain_item("terminal-new", IconName::Plus.into(), "New terminal", cx)
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.run_cmd(Cmd::NewTerminal, window, cx)));
        let project_settings = self.project().map(|_| {
            plain_item("project-settings", IconName::Settings.into(), "Project settings", cx).on_click(
                cx.listener(|this, _: &ClickEvent, window, cx| this.run_cmd(Cmd::ProjectSettings, window, cx)),
            )
        });
        let settings = plain_item("settings", IconName::Settings2.into(), "Settings", cx)
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_settings(window, cx)));
        let theme = cx.theme();
        let section = |label: &'static str| {
            div()
                .px_2()
                .pt_5()
                .pb_1()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.muted_foreground.opacity(0.8))
                .child(label)
        };

        v_flex()
            .w(px(SIDEBAR_W))
            .flex_none()
            .h_full()
            .bg(theme.sidebar)
            .text_color(theme.sidebar_foreground)
            .border_r_1()
            .border_color(theme.sidebar_border)
            // The empty title bar keeps space for the macOS window buttons and moves the window.
            // The Linux window buttons are in the title bar of the main area.
            .child(
                TitleBar::new()
                    .h(super::title_bar_height())
                    .window_controls(false)
                    .bg(theme.sidebar)
                    .border_color(theme.sidebar),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .px_2()
                    .gap_0p5()
                    .child(div().pb_2().child(switcher))
                    // A long list scrolls. The settings stay at the bottom.
                    .child(
                        v_flex()
                            .id("sidebar-list")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .gap_0p5()
                            .children(guide)
                            .when(!pages.is_empty(), |d| {
                                d.children(pages)
                                    .child(div().flex_none().h(px(1.)).mx_2().my_2().bg(theme.sidebar_border))
                            })
                            .children(attention)
                            .when(!views.is_empty(), |d| d.child(section("FILTERS")).children(views))
                            // The terminals of the project.
                            .child(section("TERMINALS"))
                            .children(terminals)
                            .child(div().pt_0p5().child(new_terminal)),
                    )
                    .child(v_flex().pt_1().pb_2().gap_0p5().children(project_settings).child(settings)),
            )
    }

    /// The guide shows its progress until the user closes it.
    fn render_guide_item(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let open = self.shows(Scope::Guide);
        if !open && !self.guide_active() {
            return None;
        }
        let muted = cx.theme().muted_foreground;
        let count = format!("{}/{}", self.guide_done(), super::guide::STEPS);
        let item =
            nav_item("guide".into(), mark(Lucide::Rocket, cx), "Getting started".into(), None, open, Cmd::Guide, cx)
                .child(div().flex_none().text_xs().text_color(muted).child(count));
        Some(item.into_any_element())
    }

    /// `true` when the main area shows the view `scope`, not a terminal or the page of a plan.
    fn shows(&self, scope: Scope) -> bool {
        self.scope == Some(scope) && self.terminal_open.is_none() && self.plan_page.is_none()
    }

    /// The pages of the project: Board, Plans, Coordinator (in the autonomous mode), Conversations, Team, Schedules and Costs. "All projects" has none.
    fn render_page_items(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some((id, cards)) = self.project().map(|p| (p.id, p.open_tasks.max(0) as usize)) else {
            return Vec::new();
        };
        let shown = self.shows(Scope::Project(id));
        let (plans, schedules, costs) =
            (shown && self.plans_open(), shown && self.schedules_open(), shown && self.costs_open());
        let (chats, team) = (shown && self.chats_open(), shown && self.team_open());
        let coordinator = chats && self.shows_coordinator();
        let plan_page = self.plan_page.is_some() && self.terminal_open.is_none();
        let board = shown && !plans && !schedules && !costs && !chats && !team;
        let muted = cx.theme().muted_foreground;
        let count = |n: usize| (n > 0).then_some((n, muted));
        let mut rows: Vec<PageRow> = vec![
            ("page-board", "Board", Lucide::Kanban.into(), count(cards), board, Cmd::Project(id)),
            (
                "page-plans",
                "Plans",
                Lucide::ListOrdered.into(),
                count(self.open_plans()),
                plans || plan_page,
                Cmd::Plans,
            ),
            ("page-chats", "Conversations", Lucide::MessageSquare.into(), None, chats && !coordinator, Cmd::Chats),
            ("page-team", "Team", Lucide::Users.into(), None, team, Cmd::Team),
            (
                "page-schedules",
                "Schedules",
                IconName::Calendar.into(),
                count(self.schedules_on()),
                schedules,
                Cmd::Schedules,
            ),
            ("page-costs", "Costs", Lucide::Coins.into(), None, costs, Cmd::Costs),
        ];
        if self.coordinator_on() {
            let icon = Lucide::Compass.into();
            rows.insert(
                2,
                (
                    "page-coordinator",
                    "Coordinator",
                    icon,
                    count(self.coordinator_pending()),
                    coordinator,
                    Cmd::Coordinator,
                ),
            );
        }
        let (unread, coordinator_unread) = (self.chats_unread(), self.coordinator_unread());
        rows.into_iter()
            .map(|(key, label, icon, count, active, cmd)| {
                nav_item(key.into(), mark(icon, cx), label.into(), count, active, cmd, cx)
                    .when(key == "page-chats" && unread || key == "page-coordinator" && coordinator_unread, |d| {
                        d.child(div().flex_none().size(px(7.)).rounded_full().bg(theme::hex(theme::ACCENT)))
                    })
                    .into_any_element()
            })
            .collect()
    }

    /// "Overview" for all the projects. Then "Waiting for me", "To review", "My tasks" and "Agents", of the
    /// project or of all the projects.
    fn render_attention_items(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        // A question waits for the human: the count has the color of questions.
        let waiting = self.waiting_here(cx);
        let (agents, agents_failed) = self.agents_count(cx);
        let (muted, danger) = (cx.theme().muted_foreground, cx.theme().danger);
        let review = theme::status_color(Status::Review, cx);
        let doing = theme::status_color(Status::Doing, cx);
        let rows: [(&'static str, &'static str, IconName, usize, Hsla, Scope, Cmd); 4] = [
            ("inbox", "Waiting for me", IconName::Inbox, waiting, theme::question_color(), Scope::Inbox, Cmd::Inbox),
            ("review", "To review", IconName::Eye, self.review_total, review, Scope::Review, Cmd::Review),
            ("my-tasks", "My tasks", IconName::User, self.my_tasks_count, muted, Scope::MyTasks, Cmd::MyTasks),
            ("agents", "Agents", IconName::Bot, agents, doing, Scope::Agents, Cmd::Agents),
        ];
        let overview = self.current.is_none().then(|| {
            let shown = self.shows(Scope::Overview);
            nav_item("overview".into(), mark(Lucide::Layers, cx), "Overview".into(), None, shown, Cmd::Overview, cx)
                .into_any_element()
        });
        let rows: Vec<AnyElement> = rows
            .into_iter()
            .map(|(key, label, icon, count, color, scope, cmd)| {
                let count = (count > 0).then_some((count, color));
                nav_item(key.into(), mark(icon, cx), label.into(), count, self.shows(scope), cmd, cx)
                    // A failed run waits for the human.
                    .when(scope == Scope::Agents && agents_failed, |d| {
                        d.child(div().flex_none().size(px(7.)).rounded_full().bg(danger))
                    })
                    .into_any_element()
            })
            .collect();
        overview.into_iter().chain(rows).collect()
    }
}

/// The icon of a sidebar row.
fn mark(icon: impl Into<Icon>, cx: &gpui::App) -> AnyElement {
    let icon: Icon = icon.into();
    icon.small().text_color(cx.theme().muted_foreground).into_any_element()
}

impl KartaroApp {
    /// One sidebar item for each saved filter, with its count and a context menu.
    fn render_view_items(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let muted = cx.theme().muted_foreground;
        let weak = cx.entity().downgrade();
        let mut items = Vec::new();
        for (i, view) in self.config.gui.views.iter().enumerate() {
            let count = self.view_counts.get(i).copied().filter(|n| *n > 0).map(|n| (n, muted));
            let icon = Icon::new(gpui_kit_assets::IconName::Bookmark).small().text_color(muted).into_any_element();
            let (weak, name, query) = (weak.clone(), view.name.clone(), view.query.clone());
            items.push(
                nav_item(
                    ("view", i as u64).into(),
                    icon,
                    view.name.clone(),
                    count,
                    self.shows(Scope::View(i)),
                    Cmd::View(i),
                    cx,
                )
                .tooltip(tooltip_text(view.query.clone()))
                .context_menu(move |menu, _, _| {
                    super::views::view_menu(menu, name.clone(), query.clone(), weak.clone())
                })
                .into_any_element(),
            );
        }
        items
    }
}

/// A sidebar row: icon and label. The caller adds the click handler.
pub(super) fn plain_item(
    id: impl Into<ElementId>,
    icon: Icon,
    label: &'static str,
    cx: &Context<KartaroApp>,
) -> gpui::Stateful<gpui::Div> {
    let theme = cx.theme();
    h_flex()
        .id(id)
        .h(px(28.))
        .px_2()
        .gap_2()
        .rounded(theme.radius)
        .text_sm()
        .cursor_pointer()
        .hover(|d| d.bg(theme.sidebar_accent))
        .child(icon.small().text_color(theme.muted_foreground))
        .child(label)
}

/// The mark of a project: its icon or first letter on a gradient of its color.
/// A paused project shows the pause icon.
pub(super) fn project_mark(p: &kartaro_core::Project, size: f32) -> gpui::Div {
    let letter = p.key.chars().next().unwrap_or('?').to_ascii_uppercase().to_string();
    let icon = theme::project_icon(&p.icon);
    let color = theme::project_color_of(&p.key, &p.color);
    div()
        .size(px(size))
        .flex_none()
        .rounded(px(size * 0.28))
        .bg(linear_gradient(
            160.,
            linear_color_stop(color.blend(gpui::white().opacity(0.18)), 0.),
            linear_color_stop(color, 1.),
        ))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(size * 0.55))
        .font_weight(FontWeight::BOLD)
        .text_color(gpui::white())
        .when(p.paused, |d| d.child(Icon::new(IconName::Pause).xsmall().text_color(gpui::white())))
        .when(!p.paused, |d| match icon {
            Some(icon) => d.child(icon.xsmall().text_color(gpui::white())),
            None => d.child(letter),
        })
}

/// A sidebar row that runs a command: mark, label and an optional count in a pill on the right.
/// The active row has a tint of the accent color and a bar on the left.
pub(super) fn nav_item(
    id: ElementId,
    mark: AnyElement,
    label: String,
    count: Option<(usize, Hsla)>,
    active: bool,
    cmd: Cmd,
    cx: &mut Context<KartaroApp>,
) -> gpui::Stateful<gpui::Div> {
    let theme = cx.theme();
    let accent = theme::hex(theme::ACCENT);
    h_flex()
        .id(id)
        .relative()
        .h(px(30.))
        .px_2()
        .gap_2()
        .rounded(theme.radius)
        .text_sm()
        .cursor_pointer()
        .when(active, |d| {
            d.bg(accent.opacity(0.14))
                .text_color(theme.foreground)
                .font_weight(FontWeight::MEDIUM)
                .child(div().absolute().left(px(-8.)).top(px(7.)).w(px(3.)).h(px(16.)).rounded_full().bg(accent))
        })
        .when(!active, |d| d.hover(|d| d.bg(theme.sidebar_accent)))
        .child(mark)
        .child(div().flex_1().truncate().child(label))
        .children(count.map(|(n, color)| count_pill(n, color, cx)))
        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.run_cmd(cmd.clone(), window, cx)))
}
