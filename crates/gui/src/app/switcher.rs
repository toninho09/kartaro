//! The project switcher (G-159): the button at the top of the sidebar, and the panel with "All projects", the
//! projects in their sections (G-93) and "New project". The panel is not a `Popover`, because the menus of the
//! projects and the drag need it to stay open.
//! Doc: docs/gui/layout/window.md

use std::collections::HashMap;

use gpui::prelude::*;
use gpui::{AnyElement, ClickEvent, Context, FontWeight, Hsla, SharedString, Window, div};
use gpui_component::input::Input;
use gpui_component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::Status;
use kartaro_core::config::RunMode;

use super::board::pill;
use super::detail::{RunTarget, mode_label};
use super::navigation::Place;
use super::palette::Cmd;
use super::projects::Section;
use super::sidebar::{nav_item, plain_item, project_mark};
use super::{KartaroApp, Scope, count_pill, tooltip_text};
use crate::theme;
use crate::theme::px;

const PANEL_W: f32 = 320.;

/// The number of things that wait for the human in the projects that the window does not show.
/// "All projects" (`None`) shows everything.
fn elsewhere(waiting: &HashMap<String, usize>, current: Option<&str>) -> usize {
    let Some(current) = current else { return 0 };
    waiting.iter().filter(|(key, _)| key.as_str() != current).map(|(_, n)| n).sum()
}

/// The shortcut that opens the project number `n`.
fn number_key(n: usize, cx: &gpui::App) -> gpui::Div {
    let key = crate::platform::PALETTE_KEY.replace('K', &n.to_string());
    div().flex_none().text_xs().text_color(cx.theme().muted_foreground.opacity(0.8)).child(key)
}

impl KartaroApp {
    /// What waits for the human in each project, by its key: the open questions, the plans, the notes of the
    /// memory and the terminals that rang the bell. A terminal with no project has the key "".
    pub(super) fn waiting_by_project(&self, cx: &gpui::App) -> HashMap<String, usize> {
        let mut waiting: HashMap<String, usize> = HashMap::new();
        for p in &self.projects {
            let questions = self.attention.get(&p.id).map_or(0, |a| a.questions);
            waiting.insert(p.key.clone(), questions);
        }
        let bells = self.bell_terminals(cx).into_iter().map(|b| b.home.unwrap_or_default());
        let plans = self.waiting_plans().map(|p| p.project.clone());
        let notes = self.memory_form.pending.iter().map(|n| n.project.clone());
        for key in bells.chain(plans).chain(notes) {
            *waiting.entry(key).or_default() += 1;
        }
        waiting
    }

    /// The count of "Waiting for me": of the project, or of all the projects.
    pub(super) fn waiting_here(&self, cx: &gpui::App) -> usize {
        let waiting = self.waiting_by_project(cx);
        match self.project() {
            Some(p) => waiting.get(&p.key).copied().unwrap_or(0),
            None => waiting.values().sum(),
        }
    }

    /// Opens the switcher with the focus in its search, or closes it.
    pub(super) fn open_switcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.switcher_open {
            return self.close_switcher(window, cx);
        }
        // The switcher does not open on top of a dialog.
        if window.has_active_dialog(cx) {
            return;
        }
        self.palette = None;
        self.switcher_open = true;
        self.project_search.update(cx, |s, cx| {
            s.set_value("", window, cx);
            s.focus(window, cx);
        });
        cx.notify();
    }

    fn close_switcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.switcher_open = false;
        self.focus_main(window, cx);
        cx.notify();
    }

    /// Opens the project number `n` of the switcher, from 1. A dialog keeps the project.
    pub(super) fn open_numbered(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        if let Some(id) = n.checked_sub(1).and_then(|i| self.numbered_projects().get(i).copied()) {
            self.run_cmd(Cmd::Project(id), window, cx);
        }
    }

    /// The button at the top of the sidebar: the project, and the count of what waits in the other projects.
    pub(super) fn render_switcher_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let project = self.project();
        let others = elsewhere(&self.waiting_by_project(cx), project.map(|p| p.key.as_str()));
        let theme = cx.theme();
        let (mark, name): (AnyElement, SharedString) = match project {
            Some(p) => (project_mark(p, 24.).into_any_element(), p.name.clone().into()),
            None if self.projects.is_empty() => (all_mark(24., cx), "No project".into()),
            None => (all_mark(24., cx), "All projects".into()),
        };
        h_flex()
            .id("project-switcher")
            .h(px(40.))
            .px_2()
            .gap_2()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.sidebar_border)
            .cursor_pointer()
            .when(self.switcher_open, |d| d.bg(theme.sidebar_accent))
            .hover(|d| d.bg(theme.sidebar_accent))
            .child(mark)
            .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(name))
            .children((others > 0).then(|| {
                div().id("others-waiting").tooltip(tooltip_text("Waiting for you in the other projects")).child(pill(
                    format!("+{others} other").into(),
                    theme::question_color(),
                    cx,
                ))
            }))
            .child(Icon::new(IconName::ChevronsUpDown).xsmall().text_color(theme.muted_foreground))
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_switcher(window, cx)))
    }

    /// The panel below the button. A click outside of it closes it.
    pub(super) fn render_switcher(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let projects = self.render_project_sections(muted.opacity(0.8), cx);
        let all = nav_item(
            "all-projects".into(),
            all_mark(20., cx),
            "All projects".into(),
            None,
            self.current.is_none() && !self.projects.is_empty(),
            Cmd::AllProjects,
            cx,
        );
        let end_drop = h_flex()
            .id("projects-end")
            .h(px(12.))
            .flex_none()
            .drag_over::<DraggedProject>(|s, _, _, cx| s.border_t_2().border_color(cx.theme().drag_border))
            .on_drop(cx.listener(|this, d: &DraggedProject, _, cx| {
                let dragged: &str = &d.key;
                this.reorder_project(dragged, None, cx);
                this.place_project(dragged, &Section::Ungrouped, cx);
            }));
        let new_project = plain_item("project-new", IconName::Plus.into(), "New project", cx)
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.show_project_form(window, cx)));
        let theme = cx.theme();
        let panel = v_flex()
            .id("switcher-panel")
            .occlude()
            .on_click(|_, _, cx| cx.stop_propagation())
            .absolute()
            .top(super::title_bar_height() + px(44.))
            .left(px(8.))
            .w(px(PANEL_W))
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .shadow(theme::lifted_shadow(cx))
            .p_2()
            .gap_1()
            .child(
                Input::new(&self.project_search)
                    .small()
                    .prefix(Icon::new(IconName::Search).xsmall().text_color(muted))
                    .cleanable(true),
            )
            .child(
                v_flex()
                    .id("switcher-list")
                    .max_h(px(480.))
                    .overflow_y_scroll()
                    .gap_0p5()
                    .pt_1()
                    .child(all)
                    .children(projects)
                    .child(end_drop),
            )
            .child(div().border_t_1().border_color(theme.border).pt_1().child(new_project));
        div()
            .id("switcher-backdrop")
            .absolute()
            .inset_0()
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.close_switcher(window, cx)))
            .child(panel)
    }
}

/// The mark of "All projects".
fn all_mark(size: f32, cx: &gpui::App) -> AnyElement {
    let color = cx.theme().muted_foreground;
    div()
        .size(px(size))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(size * 0.28))
        .bg(color.opacity(0.16))
        .child(Icon::new(Lucide::Layers).xsmall().text_color(color))
        .into_any_element()
}

impl KartaroApp {
    /// The project sections of the switcher (G-93): PINNED (only with pins), each group and PROJECTS.
    /// A search hides the sections with no match. A collapsed group shows only its header.
    fn render_project_sections(&self, section_color: Hsla, cx: &mut Context<Self>) -> Vec<AnyElement> {
        // The keys in display order. A drop shows the line on the side where the project goes.
        let order: Vec<String> = self.projects.iter().map(|p| p.key.clone()).collect();
        let searching = !self.project_query(cx).is_empty();
        let waiting = self.waiting_by_project(cx);
        let numbered = self.numbered_projects();
        let number = |id: i64| numbered.iter().position(|p| *p == id).map(|i| i + 1).filter(|n| *n <= 9);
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
                    items.push(self.project_row(p, &section, &order, &waiting, number(p.id), cx).into_any_element());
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
        waiting: &HashMap<String, usize>,
        number: Option<usize>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let waiting = waiting.get(&p.key).copied().unwrap_or(0);
        let reviews = self.attention.get(&p.id).map_or(0, |a| a.reviews);
        let (question, review) = (theme::question_color(), theme::status_color(Status::Review, cx));
        let pill = |id: &'static str, count: usize, color: Hsla, text: &'static str| {
            (count > 0).then(|| div().id(id).tooltip(tooltip_text(text)).child(count_pill(count, color, cx)))
        };
        let waiting = pill("project-waiting", waiting, question, "Waiting for me");
        let reviews = pill("project-reviews", reviews, review, "To review");
        let key = number.map(|n| number_key(n, cx));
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
            None,
            self.current == Some(p.id),
            Cmd::Project(p.id),
            cx,
        )
        .children(waiting)
        .children(reviews)
        .children(key)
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
pub(super) fn project_menu(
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
        let id = this.projects.iter().find(|p| p.key == key).map(|p| p.id);
        this.open_board_window(Place { project: id, view: "board".into() }, window, cx)
    });
    // Only a project with a git server has issues (G-165).
    if app.upgrade().is_some_and(|a| a.read(cx).has_git_server(&key)) {
        let issues = project_action(&app, &key, |this, key, window, cx| this.open_issues(key, window, cx));
        menu = menu.item(PopupMenuItem::new("Import issues…").on_click(issues));
    }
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
    let chat = project_action(&app, &key, |this, key, window, cx| {
        if let Some(id) = this.projects.iter().find(|p| p.key == key).map(|p| p.id) {
            this.switcher_open = false;
            let open = move |this: &mut KartaroApp, window: &mut Window, cx: &mut Context<KartaroApp>| {
                this.open_view(Scope::Project(id), cx);
                this.show_chats(None, window, cx);
            };
            this.leave_team_then(open, window, cx);
        }
    });
    menu = menu.item(PopupMenuItem::new("New conversation…").on_click(chat));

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
    .item(PopupMenuItem::new("Delete group…").on_click(action(KartaroApp::ask_remove_group)))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_badge_counts_only_the_other_projects() {
        let waiting = HashMap::from([("api".to_string(), 2), ("web".to_string(), 3), (String::new(), 1)]);
        assert_eq!(elsewhere(&waiting, Some("api")), 4);
        assert_eq!(elsewhere(&waiting, Some("web")), 3);
        assert_eq!(elsewhere(&waiting, None), 0);
    }
}
