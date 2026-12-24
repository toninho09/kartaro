//! The sidebar: "Waiting for me", the projects, "New project", the terminals and "Settings".

use gpui::FontWeight;
use gpui::prelude::*;
use gpui::{
    AnyElement, ClickEvent, Context, ElementId, Hsla, SharedString, Window, div, linear_color_stop, linear_gradient,
};
use gpui_component::input::Input;
use gpui_component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, TitleBar, h_flex, v_flex};

use super::detail::{RunTarget, mode_label};
use super::palette::Cmd;
use super::projects::Section;
use super::{KartaroApp, SIDEBAR_W, Scope, count_pill, tooltip_text};
use crate::theme;
use crate::theme::px;
use kartaro_core::config::RunMode;

impl KartaroApp {
    pub(super) fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let section_color = muted.opacity(0.8);
        let projects = self.render_project_sections(section_color, cx);
        let end_drop = h_flex()
            .id("projects-end")
            .h(px(12.))
            .drag_over::<DraggedProject>(|s, _, _, cx| s.border_t_2().border_color(cx.theme().drag_border))
            .on_drop(cx.listener(|this, d: &DraggedProject, _, cx| {
                let dragged: &str = &d.key;
                this.reorder_project(dragged, None, cx);
                this.place_project(dragged, &Section::Ungrouped, cx);
            }));
        let new_project = plain_item("project-new", IconName::Plus.into(), "New project", cx)
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.show_project_form(window, cx)));
        let theme = cx.theme();
        let inbox_icon = Icon::new(IconName::Inbox).small().text_color(theme.muted_foreground).into_any_element();
        // A question waits for the human: the count has the color of questions (G-78).
        // The terminals that rang the bell count too (G-88).
        let waiting =
            self.inbox_count + self.bell_terminals(cx).len() + self.waiting_plans() + self.memory_form.pending.len();
        let inbox_count = (waiting > 0).then(|| (waiting, theme::question_color()));
        let review_icon = Icon::new(IconName::Eye).small().text_color(theme.muted_foreground).into_any_element();
        let review_color = theme::status_color(kartaro_core::Status::Review, cx);
        let review_count = (self.review_total > 0).then_some((self.review_total, review_color));
        let my_tasks_icon = Icon::new(IconName::User).small().text_color(theme.muted_foreground).into_any_element();
        let my_tasks_count = (self.my_tasks_count > 0).then(|| (self.my_tasks_count, theme.muted_foreground));
        let agents_icon = Icon::new(IconName::Bot).small().text_color(theme.muted_foreground).into_any_element();
        let (agents, agents_failed) = self.agents_count(cx);
        let agents_count = (agents > 0).then(|| (agents, theme::status_color(kartaro_core::Status::Doing, cx)));
        let danger = theme.danger;
        let views = self.render_view_items(cx);
        let terminals = self.render_terminal_items(cx);
        // The guide shows its progress until the user closes it (G-155).
        let guide_open = self.scope == Some(Scope::Guide);
        let guide = (guide_open || self.guide_active()).then(|| {
            let icon = Icon::new(gpui_kit_assets::IconName::Rocket).small().text_color(muted).into_any_element();
            let count = format!("{}/{}", self.guide_done(), super::guide::STEPS);
            nav_item("guide".into(), icon, "Getting started".into(), None, guide_open, Cmd::Guide, cx)
                .child(div().flex_none().text_xs().text_color(muted).child(count))
        });
        let new_terminal = plain_item("terminal-new", IconName::Plus.into(), "New terminal", cx)
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.new_terminal(window, cx)));
        let theme = cx.theme();
        let section = |label: &'static str| {
            div()
                .px_2()
                .pt_5()
                .pb_1()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(section_color)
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
                    .child(
                        h_flex()
                            .gap_2()
                            .px_2()
                            .pb_3()
                            .child(
                                div()
                                    .size(px(24.))
                                    .rounded(px(7.))
                                    .bg(linear_gradient(
                                        135.,
                                        linear_color_stop(theme::hex(theme::ACCENT), 0.),
                                        linear_color_stop(theme::hex(theme::VIOLET), 1.),
                                    ))
                                    .shadow(theme::focus_glow(theme::hex(theme::ACCENT).opacity(0.5)))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        Icon::new(gpui_kit_assets::IconName::Kanban).xsmall().text_color(gpui::white()),
                                    ),
                            )
                            .child(div().text_base().font_weight(FontWeight::BOLD).child("Kartaro")),
                    )
                    .children(guide)
                    .child(nav_item(
                        "inbox".into(),
                        inbox_icon,
                        "Waiting for me".into(),
                        inbox_count,
                        self.scope == Some(Scope::Inbox),
                        Cmd::Inbox,
                        cx,
                    ))
                    .child(nav_item(
                        "review".into(),
                        review_icon,
                        "To review".into(),
                        review_count,
                        self.scope == Some(Scope::Review),
                        Cmd::Review,
                        cx,
                    ))
                    .child(nav_item(
                        "my-tasks".into(),
                        my_tasks_icon,
                        "My tasks".into(),
                        my_tasks_count,
                        self.scope == Some(Scope::MyTasks),
                        Cmd::MyTasks,
                        cx,
                    ))
                    .child(
                        nav_item(
                            "agents".into(),
                            agents_icon,
                            "Agents".into(),
                            agents_count,
                            self.scope == Some(Scope::Agents),
                            Cmd::Agents,
                            cx,
                        )
                        // A failed run waits for the human.
                        .when(agents_failed, |d| d.child(div().flex_none().size(px(7.)).rounded_full().bg(danger))),
                    )
                    // With many projects the list scrolls. Settings stays at the bottom.
                    .child(
                        v_flex()
                            .id("sidebar-list")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .gap_0p5()
                            .children(views)
                            .child(
                                div().pt_4().child(
                                    Input::new(&self.project_search)
                                        .small()
                                        .prefix(Icon::new(IconName::Search).xsmall().text_color(muted))
                                        .cleanable(true),
                                ),
                            )
                            .children(projects)
                            .child(end_drop)
                            .child(div().pt_0p5().child(new_project))
                            // The terminals of the window (G-87).
                            .child(section("TERMINALS"))
                            .children(terminals)
                            .child(div().pt_0p5().child(new_terminal)),
                    )
                    .child(
                        div().pb_2().child(
                            plain_item("settings", IconName::Settings2.into(), "Settings", cx).on_click(
                                cx.listener(|this, _: &ClickEvent, window, cx| this.open_settings(window, cx)),
                            ),
                        ),
                    ),
            )
    }
}

impl KartaroApp {
    /// The project sections of the sidebar (G-93): PINNED (only with pins), each group and PROJECTS.
    /// A search hides the sections with no match. A collapsed group shows only its header.
    fn render_project_sections(&self, section_color: Hsla, cx: &mut Context<Self>) -> Vec<AnyElement> {
        // The keys in display order. A drop shows the line on the side where the project goes.
        let order: Vec<String> = self.projects.iter().map(|p| p.key.clone()).collect();
        let searching = !self.project_query(cx).is_empty();
        let weak = cx.entity().downgrade();
        let mut items = Vec::new();
        for (i, (section, list)) in self.project_sections(cx).into_iter().enumerate() {
            if list.is_empty() && (searching || section == Section::Pinned) {
                continue;
            }
            let group = match &section {
                Section::Group(name) => self.config.gui.groups.iter().find(|g| &g.name == name),
                _ => None,
            };
            let collapsed = group.is_some_and(|g| g.collapsed) && !searching;
            let label: SharedString = match &section {
                Section::Pinned => "PINNED".into(),
                Section::Group(name) => name.to_uppercase().into(),
                Section::Ungrouped => "PROJECTS".into(),
            };
            let drop_section = section.clone();
            let header = h_flex()
                .id(("project-section", i))
                .gap_1()
                .px_2()
                .pt_5()
                .pb_1()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(section_color)
                .drag_over::<DraggedProject>(|s, _, _, cx| s.text_color(cx.theme().drag_border))
                .on_drop(
                    cx.listener(move |this, d: &DraggedProject, _, cx| this.place_project(&d.key, &drop_section, cx)),
                );
            let header = match group {
                Some(g) => {
                    let (name, menu_name, weak) = (g.name.clone(), g.name.clone(), weak.clone());
                    let chevron = if collapsed { IconName::ChevronRight } else { IconName::ChevronDown };
                    header
                        .cursor_pointer()
                        .child(Icon::new(chevron).xsmall())
                        .child(div().flex_1().truncate().child(label))
                        .child(list.len().to_string())
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_group(&name, cx)))
                        .context_menu(move |menu, _, _| group_menu(menu, menu_name.clone(), weak.clone()))
                        .into_any_element()
                }
                None => header.child(label).into_any_element(),
            };
            items.push(header);
            if !collapsed {
                for p in list {
                    items.push(self.project_row(p, &section, &order, cx).into_any_element());
                }
            }
        }
        items
    }

    /// One project row: the click opens the board, a drag reorders the projects and moves the
    /// project to the section of the row, the right click opens the project menu.
    fn project_row(
        &self,
        p: &kartaro_core::Project,
        section: &Section,
        order: &[String],
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let drag = DraggedProject { key: p.key.clone().into(), name: p.name.clone().into() };
        let target = p.key.clone();
        let drop_target = target.clone();
        let drop_order = order.to_vec();
        let drop_section = section.clone();
        let weak = cx.entity().downgrade();
        let (menu_key, menu_name) = (p.key.clone(), p.name.clone());
        nav_item(
            ("project", p.id as u64).into(),
            project_mark(p, 20.).into_any_element(),
            p.name.clone(),
            Some((p.open_tasks.max(0) as usize, muted)),
            self.scope == Some(Scope::Project(p.id)),
            Cmd::Project(p.id),
            cx,
        )
        .when(p.paused, |d| d.tooltip(tooltip_text("Agents paused")))
        .on_drag(drag, |d: &DraggedProject, _, _, cx| cx.new(|_| ProjectDragPreview(d.name.clone())))
        .drag_over::<DraggedProject>(move |s, d: &DraggedProject, _, cx| {
            // A project from above goes after the target: the line shows at the bottom.
            let above = drop_order.iter().position(|k| k.as_str() == d.key.as_ref())
                < drop_order.iter().position(|k| k == &drop_target);
            (if above { s.border_b_2() } else { s.border_t_2() }).border_color(cx.theme().drag_border)
        })
        .on_drop(cx.listener(move |this, d: &DraggedProject, _, cx| {
            let dragged: &str = &d.key;
            if dragged != target {
                this.reorder_project(dragged, Some(target.as_str()), cx);
                this.place_project(dragged, &drop_section, cx);
            }
        }))
        .context_menu(move |menu, window, cx| {
            project_menu(menu, menu_key.clone(), menu_name.clone(), weak.clone(), window, cx)
        })
    }

    /// One sidebar item for each saved filter, with its count and a context menu (G-85).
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
                    self.scope == Some(Scope::View(i)),
                    Cmd::View(i),
                    cx,
                )
                .tooltip(tooltip_text(view.query.clone()))
                .context_menu(move |menu, _, _| {
                    super::views::view_menu(menu, i, name.clone(), query.clone(), weak.clone())
                })
                .into_any_element(),
            );
        }
        items
    }
}

/// The labels of `PROJECT_COLORS` (G-62).
pub(super) const COLOR_NAMES: [&str; 8] = ["Accent", "Green", "Orange", "Red", "Cyan", "Purple", "Yellow", "Gray"];

// Each color of the core has a label.
const _: () = assert!(COLOR_NAMES.len() == kartaro_core::PROJECT_COLORS.len());

/// The click handler of an item of the menu of a project: it runs `action` on the app with
/// the key of the project.
fn project_action(
    app: &gpui::WeakEntity<KartaroApp>,
    key: &str,
    action: impl Fn(&mut KartaroApp, &str, &mut Window, &mut Context<KartaroApp>) + 'static,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    let app = app.clone();
    let key = key.to_string();
    move |_, window, cx| {
        let _ = app.update(cx, |this, cx| action(this, key.as_str(), window, cx));
    }
}

/// The context menu of a project: settings (G-102), rename, "Run agent" (G-91), icon and color (G-62).
fn project_menu(
    mut menu: PopupMenu,
    key: String,
    name: String,
    app: gpui::WeakEntity<KartaroApp>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let rename = project_action(&app, &key, move |this, key, window, cx| {
        this.open_rename_project(key.to_string(), name.clone(), window, cx)
    });
    let settings = project_action(&app, &key, |this, key, window, cx| this.open_project_settings(key, window, cx));
    let new_window = project_action(&app, &key, |this, key, window, cx| {
        this.open_board_window(format!("project:{key}"), window, cx)
    });
    menu = menu
        .item(PopupMenuItem::new("Open in new window").on_click(new_window))
        .item(PopupMenuItem::new("Settings…").on_click(settings))
        .item(PopupMenuItem::new("Rename…").on_click(rename));

    // Pin and group (G-93).
    let (pinned, groups) = app
        .upgrade()
        .map(|a| {
            let gui = &a.read(cx).config.gui;
            (gui.is_pinned(&key), gui.groups.iter().map(|g| g.name.clone()).collect::<Vec<_>>())
        })
        .unwrap_or_default();
    let pin = project_action(&app, &key, |this, key, _, cx| this.toggle_pin(key, cx));
    menu = menu.item(PopupMenuItem::new(if pinned { "Unpin" } else { "Pin" }).on_click(pin));
    let group_app = app.clone();
    let group_key = key.clone();
    menu = menu.submenu("Move to group", window, cx, move |mut menu, _, _| {
        for name in &groups {
            let section = Section::Group(name.clone());
            let run =
                project_action(&group_app, &group_key, move |this, key, _, cx| this.place_project(key, &section, cx));
            menu = menu.item(PopupMenuItem::new(name.clone()).on_click(run));
        }
        let new = project_action(&group_app, &group_key, |this, key, window, cx| {
            this.open_group_dialog(None, Some(key.to_string()), window, cx)
        });
        let none =
            project_action(&group_app, &group_key, |this, key, _, cx| this.place_project(key, &Section::Ungrouped, cx));
        menu.separator()
            .item(PopupMenuItem::new("New group…").on_click(new))
            .item(PopupMenuItem::new("No group").on_click(none))
    });

    let plan = project_action(&app, &key, |this, key, window, cx| this.open_plan_goal(key, window, cx));
    menu = menu.item(PopupMenuItem::new("Plan with agent…").on_click(plan));

    // "Run agent" (G-91): the agent starts in the repo folder with no prompt. A headless run needs
    // a prompt, so the menu has only the terminal modes.
    let run_app = app.clone();
    let run_key = key.clone();
    let agents = app.upgrade().map(|a| a.read(cx).config.run_agents()).unwrap_or_default();
    if !agents.is_empty() {
        menu = menu.submenu("Run agent", window, cx, move |mut menu, window, cx| {
            for (bin, name) in &agents {
                let (run_app, run_key, bin) = (run_app.clone(), run_key.clone(), bin.clone());
                menu = menu.submenu(name.clone(), window, cx, move |mut menu, _, _| {
                    for mode in [RunMode::Terminal, RunMode::Kartaro] {
                        let bin = bin.clone();
                        let run = project_action(&run_app, &run_key, move |this, key, window, cx| {
                            this.run_agent(RunTarget::Project(key), &bin, mode, window, cx)
                        });
                        menu = menu.item(PopupMenuItem::new(mode_label(mode)).on_click(run));
                    }
                    menu
                });
            }
            menu
        });
    }
    menu = menu.separator();

    let icon_app = app.clone();
    let icon_key = key.clone();
    menu = menu.submenu("Icon", window, cx, move |mut menu, _, _| {
        let letter = project_action(&icon_app, &icon_key, |this, key, _, cx| this.save_project_icon(key, "", cx));
        menu = menu.item(PopupMenuItem::new("Letter").on_click(letter));
        for name in kartaro_core::PROJECT_ICONS {
            let run =
                project_action(&icon_app, &icon_key, move |this, key, _, cx| this.save_project_icon(key, name, cx));
            let item = match theme::project_icon(name) {
                Some(icon) => PopupMenuItem::new(name).icon(icon),
                None => PopupMenuItem::new(name),
            };
            menu = menu.item(item.on_click(run));
        }
        menu
    });

    let color_app = app.clone();
    let color_key = key.clone();
    menu = menu.submenu("Color", window, cx, move |mut menu, _, _| {
        let from_key = project_action(&color_app, &color_key, |this, key, _, cx| this.save_project_color(key, "", cx));
        menu = menu.item(PopupMenuItem::new("From key").on_click(from_key));
        for (name, color) in COLOR_NAMES.into_iter().zip(kartaro_core::PROJECT_COLORS) {
            let run =
                project_action(&color_app, &color_key, move |this, key, _, cx| this.save_project_color(key, color, cx));
            menu = menu.item(PopupMenuItem::new(name).on_click(run));
        }
        menu
    });
    let delete = project_action(&app, &key, |this, key, window, cx| this.open_delete_project(key, window, cx));
    menu.separator().item(PopupMenuItem::new("Delete project…").on_click(delete))
}

/// The context menu of a group (G-93): rename, move up or down, delete.
fn group_menu(menu: PopupMenu, name: String, app: gpui::WeakEntity<KartaroApp>) -> PopupMenu {
    let action =
        |run: fn(&mut KartaroApp, &str, &mut Window, &mut Context<KartaroApp>)| project_action(&app, &name, run);
    menu.item(
        PopupMenuItem::new("Rename…").on_click(action(|this, name, window, cx| {
            this.open_group_dialog(Some(name.to_string()), None, window, cx)
        })),
    )
    .item(PopupMenuItem::new("Move up").on_click(action(|this, name, _, cx| this.move_group(name, -1, cx))))
    .item(PopupMenuItem::new("Move down").on_click(action(|this, name, _, cx| this.move_group(name, 1, cx))))
    .separator()
    .item(PopupMenuItem::new("Delete group").on_click(action(|this, name, _, cx| this.remove_group(name, cx))))
}

/// A sidebar row: icon and label. The caller adds the click handler.
fn plain_item(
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

/// The mark of a project: its icon or first letter on a gradient of its color (G-59, G-78).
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
/// The active row has a tint of the accent color and a bar on the left (G-78).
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

/// The value a project row carries while the user drags it.
#[derive(Clone)]
struct DraggedProject {
    key: SharedString,
    name: SharedString,
}

struct ProjectDragPreview(SharedString);

impl Render for ProjectDragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(200.))
            .px_3()
            .py_2()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().drag_border)
            .bg(cx.theme().popover)
            // GPUI draws the preview outside the root view, so it does not get the text style.
            .font_family(cx.theme().font_family.clone())
            .text_color(cx.theme().popover_foreground)
            .shadow(theme::lifted_shadow(cx))
            .text_sm()
            .opacity(0.95)
            .child(self.0.clone())
    }
}
