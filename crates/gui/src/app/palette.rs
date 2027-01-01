//! The command palette (cmd-k) and the commands it runs.
//! Doc: docs/gui/input.md

use gpui::prelude::*;
use gpui::{App, ClickEvent, Context, Entity, FontWeight, ScrollHandle, SharedString, Subscription, Window, div};
use gpui_component::WindowExt;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::kbd::Kbd;
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex};
use kartaro_core::config::ThemeChoice;
use kartaro_core::{Actor, Status, TaskUpdate};

use super::widgets::plain_title;
use super::{KartaroApp, Scope};
use crate::theme;
use crate::theme::px;

#[derive(Clone)]
pub(crate) enum Cmd {
    /// Open the card with this reference.
    Card(String),
    Move(Status),
    /// The board of a project.
    Project(i64),
    /// The views of all the projects together.
    AllProjects,
    /// The state of each project.
    Overview,
    /// The project switcher.
    Switcher,
    /// The settings of the current project.
    ProjectSettings,
    Inbox,
    /// The "To review" view.
    Review,
    MyTasks,
    /// The "Agents" view.
    Agents,
    /// The guide "Getting started".
    Guide,
    /// Open the saved filter `n` as a view.
    View(usize),
    /// Put the query of the saved filter `n` in the filter box.
    ApplyFilter(usize),
    /// Start the agent CLI for the selected task.
    RunAgent(String, kartaro_core::config::RunMode),
    /// Show the terminal with this ID.
    Terminal(u64),
    NewTerminal,
    /// "Plan with agent…" for the current project.
    Plan,
    /// "Merge branches…" for the current project.
    MergeBranches,
    /// The tab "Plans" of the current project.
    Plans,
    /// The conversation of the coordinator of the current project.
    Coordinator,
    /// The page "Conversations" of the current project, with the fields of a new one.
    Chats,
    /// The tab "Schedules" of the current project.
    Schedules,
    NewSchedule,
    /// The tab "Costs" of the current project.
    Costs,
    /// The page "Team" of the current project.
    Team,
    /// The dialog "Import issues" of the current project.
    Issues,
    NewCard,
    Release,
    ToggleHuman,
    Priority(Option<u8>),
    ToggleAgentsFinish,
    SetPaused(bool),
    ProjectUp,
    ProjectDown,
    Theme(ThemeChoice),
    Settings,
    Help,
    Undo,
    Floating,
    /// Open another board window with the current view.
    NewWindow,
}

impl Cmd {
    /// `true` when the command shows another page in the main area.
    fn leaves_page(&self) -> bool {
        matches!(
            self,
            Cmd::Project(_)
                | Cmd::AllProjects
                | Cmd::Overview
                | Cmd::Inbox
                | Cmd::Review
                | Cmd::MyTasks
                | Cmd::Agents
                | Cmd::Guide
                | Cmd::View(_)
                | Cmd::Terminal(_)
                | Cmd::NewTerminal
                | Cmd::Plans
                | Cmd::Coordinator
                | Cmd::Chats
                | Cmd::Schedules
                | Cmd::Costs
                | Cmd::Team
        )
    }

    fn icon(&self) -> Icon {
        match self {
            Cmd::Card(_) => gpui_kit_assets::IconName::Kanban.into(),
            Cmd::Move(_) => gpui_kit_assets::IconName::CircleDot.into(),
            Cmd::Project(_) => IconName::Folder.into(),
            Cmd::AllProjects | Cmd::Overview => gpui_kit_assets::IconName::Layers.into(),
            Cmd::Switcher => IconName::ChevronsUpDown.into(),
            Cmd::ProjectSettings => IconName::Settings.into(),
            Cmd::Inbox => IconName::Inbox.into(),
            Cmd::Review => IconName::Eye.into(),
            Cmd::MyTasks => IconName::User.into(),
            Cmd::Agents => IconName::Bot.into(),
            Cmd::Guide => gpui_kit_assets::IconName::Rocket.into(),
            Cmd::View(_) | Cmd::ApplyFilter(_) => gpui_kit_assets::IconName::Bookmark.into(),
            Cmd::RunAgent(..) => IconName::Bot.into(),
            Cmd::Terminal(_) | Cmd::NewTerminal => gpui_kit_assets::IconName::SquareTerminal.into(),
            Cmd::Plans => gpui_kit_assets::IconName::ListOrdered.into(),
            Cmd::Coordinator => gpui_kit_assets::IconName::Compass.into(),
            Cmd::Chats => gpui_kit_assets::IconName::MessageSquare.into(),
            Cmd::Schedules | Cmd::NewSchedule => IconName::Calendar.into(),
            Cmd::Issues => gpui_kit_assets::IconName::Download.into(),
            Cmd::Costs => gpui_kit_assets::IconName::Coins.into(),
            Cmd::Team => gpui_kit_assets::IconName::Users.into(),
            Cmd::Plan => gpui_kit_assets::IconName::ListOrdered.into(),
            Cmd::MergeBranches => gpui_kit_assets::IconName::GitMerge.into(),
            Cmd::NewCard => IconName::Plus.into(),
            Cmd::Release => gpui_kit_assets::IconName::CornerUpLeft.into(),
            Cmd::ToggleHuman => IconName::User.into(),
            Cmd::Priority(_) => IconName::ArrowUp.into(),
            Cmd::ToggleAgentsFinish => IconName::Bot.into(),
            Cmd::SetPaused(true) => IconName::Pause.into(),
            Cmd::SetPaused(false) => IconName::Play.into(),
            Cmd::ProjectUp => IconName::ArrowUp.into(),
            Cmd::ProjectDown => IconName::ArrowDown.into(),
            Cmd::Theme(ThemeChoice::Light) => IconName::Sun.into(),
            Cmd::Theme(ThemeChoice::Dark) => IconName::Moon.into(),
            Cmd::Theme(ThemeChoice::System) => gpui_kit_assets::IconName::Monitor.into(),
            Cmd::Settings => IconName::Settings2.into(),
            Cmd::Help => IconName::Info.into(),
            Cmd::Undo => IconName::Undo2.into(),
            Cmd::Floating => IconName::Maximize.into(),
            Cmd::NewWindow => gpui_kit_assets::IconName::AppWindow.into(),
        }
    }

    /// The key that runs the same action on the board, if one exists.
    fn key(&self) -> Option<&'static str> {
        match self {
            Cmd::NewCard => Some("N"),
            Cmd::Switcher => Some("P"),
            Cmd::Inbox => Some("I"),
            Cmd::Review => Some("R"),
            Cmd::MyTasks => Some("U"),
            Cmd::Agents => Some("A"),
            Cmd::Help => Some("?"),
            Cmd::Undo => Some(crate::platform::UNDO_KEY),
            _ => None,
        }
    }
}

pub(super) struct PaletteState {
    pub input: Entity<InputState>,
    pub selected: usize,
    /// The reference and the title of the cards that match the text.
    cards: Vec<(String, String)>,
    /// The current project has a git server with issues.
    issues: bool,
    scroll: ScrollHandle,
    _sub: Subscription,
}

/// One row of the palette. The rows of one group are together, below the title of the group.
pub(super) struct PaletteItem {
    group: SharedString,
    label: String,
    cmd: Cmd,
}

/// `true` when the row `ix` is the first row of its group.
fn starts_group(items: &[PaletteItem], ix: usize) -> bool {
    items.get(ix).is_some_and(|item| ix == 0 || items[ix - 1].group != item.group)
}

/// The largest height of the palette list. More rows scroll.
const LIST_H: f32 = 480.;
/// The height of one row of the palette list.
const ROW_H: f32 = 34.;
/// The largest number of cards that the palette shows.
const PALETTE_CARDS: usize = 8;

/// The commands of the selected card. A command that changes nothing does not show.
fn card_commands(status: Status, owned: bool, priority: Option<u8>) -> Vec<(String, Cmd)> {
    let mut card: Vec<(String, Cmd)> = Status::ALL
        .into_iter()
        .filter(|s| *s != status)
        .map(|s| (format!("Move to {}", s.label()), Cmd::Move(s)))
        .collect();
    if owned {
        card.push(("Release task (back to Todo)".into(), Cmd::Release));
    }
    card.push(("Toggle human-only".into(), Cmd::ToggleHuman));
    for p in (0..4u8).map(Some).chain([None]).filter(|p| *p != priority) {
        let name = p.map_or_else(|| "none".to_string(), |p| format!("P{p}"));
        card.push((format!("Priority {name}"), Cmd::Priority(p)));
    }
    card.push(("Open in floating window".into(), Cmd::Floating));
    card
}

impl KartaroApp {
    pub(crate) fn run_cmd(&mut self, cmd: Cmd, window: &mut Window, cx: &mut Context<Self>) {
        let again = cmd.clone();
        if cmd.leaves_page() && self.ask_leave_team(move |this, w, cx| this.run_cmd(again, w, cx), window, cx) {
            return;
        }
        self.palette = None;
        self.switcher_open = false;
        self.focus_main(window, cx);
        let selected = self.selected().map(|t| (t.reference.clone(), t.human));
        match cmd {
            Cmd::Card(reference) => {
                let _ = self.open_reference(&reference, window, cx);
            }
            Cmd::Move(status) => {
                if let Some((r, _)) = selected {
                    self.move_task(&r, status, None, cx);
                }
            }
            Cmd::Project(id) => self.open_project(id, window, cx),
            Cmd::AllProjects | Cmd::Overview => self.open_all_projects(cx),
            Cmd::Switcher => self.open_switcher(window, cx),
            Cmd::ProjectSettings => {
                if let Some(key) = self.project().map(|p| p.key.clone()) {
                    self.open_project_settings(&key, window, cx);
                }
            }
            Cmd::Inbox => self.open_view(Scope::Inbox, cx),
            Cmd::Review => self.open_view(Scope::Review, cx),
            Cmd::MyTasks => self.open_view(Scope::MyTasks, cx),
            Cmd::Agents => self.open_view(Scope::Agents, cx),
            Cmd::Guide => self.open_guide(cx),
            Cmd::View(i) => self.open_view(Scope::View(i), cx),
            Cmd::ApplyFilter(i) => self.apply_view(i, window, cx),
            Cmd::RunAgent(bin, mode) => {
                if let Some((r, _)) = selected {
                    self.run_agent(super::detail::RunTarget::Task(&r), &bin, mode, window, cx);
                }
            }
            Cmd::Terminal(id) => self.show_terminal(id, window, cx),
            Cmd::NewTerminal => self.new_terminal(window, cx),
            Cmd::Plan => {
                if let Some(key) = self.project().map(|p| p.key.clone()) {
                    self.open_plan_goal(&key, window, cx);
                }
            }
            Cmd::MergeBranches => self.open_merge_branches(window, cx),
            Cmd::Plans => {
                self.hide_terminal(cx);
                self.show_plans(None, cx);
            }
            Cmd::Coordinator => self.show_coordinator(window, cx),
            Cmd::Chats => self.show_chats(None, window, cx),
            Cmd::Schedules => {
                self.hide_terminal(cx);
                self.show_schedules(cx);
            }
            Cmd::Costs => {
                self.hide_terminal(cx);
                self.show_costs(cx);
            }
            Cmd::Team => {
                self.hide_terminal(cx);
                self.show_team(None, window, cx);
            }
            Cmd::Issues => {
                if let Some(key) = self.project().map(|p| p.key.clone()) {
                    self.open_issues(&key, window, cx);
                }
            }
            Cmd::NewSchedule => self.open_schedule(None, None, window, cx),
            Cmd::NewCard => self.open_new_card(Status::Todo, None, window, cx),
            Cmd::Release => {
                if let Some((r, _)) = selected {
                    self.move_task(&r, Status::Todo, None, cx);
                }
            }
            Cmd::ToggleHuman => {
                if let Some((r, human)) = selected {
                    let up = TaskUpdate { human: Some(!human), ..Default::default() };
                    self.update_human(&r, up, cx);
                }
            }
            Cmd::Priority(p) => {
                if let Some((r, _)) = selected {
                    let up = TaskUpdate { priority: Some(p), ..Default::default() };
                    self.update_human(&r, up, cx);
                }
            }
            Cmd::ToggleAgentsFinish => {
                if let Some(p) = self.project() {
                    let (key, value) = (p.key.clone(), !p.agents_can_finish);
                    self.write(cx, |svc| svc.set_agents_can_finish(&key, value));
                }
            }
            Cmd::SetPaused(paused) => {
                if let Some(p) = self.project() {
                    let key = p.key.clone();
                    self.write(cx, |svc| svc.set_paused(&Actor::Human, &key, paused));
                }
            }
            Cmd::ProjectUp => self.move_project(-1, cx),
            Cmd::ProjectDown => self.move_project(1, cx),
            Cmd::Theme(choice) => self.set_theme(choice, window, cx),
            Cmd::Settings => self.open_settings(window, cx),
            Cmd::Help => self.open_help(window, cx),
            Cmd::Undo => self.undo(window, cx),
            Cmd::NewWindow => self.open_board_window(self.place(), window, cx),
            Cmd::Floating => {
                if let Some((r, _)) = selected {
                    self.open_floating(&r, cx);
                }
            }
        }
    }

    /// The index in `projects` of the project above (-1) or below (1) `pos` in the same sidebar section.
    fn section_neighbour(&self, pos: usize, delta: i32) -> Option<usize> {
        let gui = &self.config.gui;
        let section = |i: &usize| {
            let key = &self.projects[*i].key;
            if gui.is_pinned(key) { (true, None) } else { (false, gui.group_of(key)) }
        };
        let own = section(&pos);
        if delta < 0 {
            (0..pos).rev().find(|i| section(i) == own)
        } else {
            (pos + 1..self.projects.len()).find(|i| section(i) == own)
        }
    }

    /// Moves the current project one place up (-1) or down (1) in its sidebar section.
    fn move_project(&mut self, delta: i32, cx: &mut Context<Self>) {
        let Some(cur) = self.project().map(|p| (p.id, p.key.clone())) else { return };
        let Some(pos) = self.projects.iter().position(|p| p.id == cur.0) else { return };
        let Some(next) = self.section_neighbour(pos, delta) else { return };
        let before = self.projects.get(if delta < 0 { next } else { next + 1 }).map(|p| p.key.clone());
        self.write(cx, |svc| svc.reorder_project(&cur.1, before.as_deref()));
    }

    /// The commands that match the text, in groups, then the cards that match it.
    pub(super) fn palette_items(&self, cx: &App) -> Vec<PaletteItem> {
        let mut card: Vec<(String, Cmd)> = Vec::new();
        let (mut go, mut create) = (Vec::new(), Vec::new());
        let (mut project, mut app) = (Vec::new(), Vec::new());
        if let Some(task) = self.selected() {
            card.extend(card_commands(task.status, task.owner.is_some(), task.priority));
        }
        if self.selected().is_some_and(super::detail::can_run) {
            for (bin, name) in self.config.run_agents() {
                for mode in super::detail::run_modes(&self.config, &bin) {
                    let label = format!("Run agent: {}", super::detail::run_label(&name, mode));
                    card.push((label, Cmd::RunAgent(bin.clone(), mode)));
                }
            }
        }
        create.push(("New card".into(), Cmd::NewCard));
        app.push(("Undo last change".into(), Cmd::Undo));
        go.push(("Switch project".into(), Cmd::Switcher));
        go.push(("Go to All projects".into(), Cmd::AllProjects));
        go.push(("Go to Waiting for me".into(), Cmd::Inbox));
        go.push(("Go to To review".into(), Cmd::Review));
        go.push(("Go to My tasks".into(), Cmd::MyTasks));
        go.push(("Go to Agents".into(), Cmd::Agents));
        create.push(("New terminal".into(), Cmd::NewTerminal));
        for t in &self.terminals {
            let t = t.read(cx);
            go.push((format!("Go to terminal {}", t.title), Cmd::Terminal(t.id)));
        }
        for t in &self.talks {
            let t = t.read(cx);
            go.push((format!("Go to conversation {}", t.title), Cmd::Terminal(t.id)));
        }
        for (i, v) in self.config.gui.views.iter().enumerate() {
            go.push((format!("Open view {}", v.name), Cmd::View(i)));
            go.push((format!("Apply filter {}", v.name), Cmd::ApplyFilter(i)));
        }
        for p in &self.projects {
            go.push((format!("Go to project {} ({})", p.name, p.key), Cmd::Project(p.id)));
        }
        if let Some(p) = self.project() {
            project.push((format!("Plans of {}", p.name), Cmd::Plans));
            project.push((format!("Plan with agent in {}", p.name), Cmd::Plan));
            project.push((format!("Merge branches in {}", p.name), Cmd::MergeBranches));
            if p.coordinator.on {
                project.push((format!("Coordinator of {}", p.name), Cmd::Coordinator));
            }
            project.push((format!("Conversations of {}", p.name), Cmd::Chats));
            project.push((format!("New conversation in {}", p.name), Cmd::Chats));
            project.push((format!("Team of {}", p.name), Cmd::Team));
            project.push((format!("Schedules of {}", p.name), Cmd::Schedules));
            project.push((format!("Costs of {}", p.name), Cmd::Costs));
            if self.palette.as_ref().is_some_and(|palette| palette.issues) {
                project.push((format!("Import issues in {}", p.name), Cmd::Issues));
            }
            project.push((format!("New schedule in {}", p.name), Cmd::NewSchedule));
            project.push((format!("Settings of {}", p.name), Cmd::ProjectSettings));
            let state = if p.agents_can_finish { "on" } else { "off" };
            project.push((format!("Toggle agents can finish (now {state})"), Cmd::ToggleAgentsFinish));
            let pause = if p.paused {
                (format!("Resume agents in {}", p.name), Cmd::SetPaused(false))
            } else {
                (format!("Pause agents in {}", p.name), Cmd::SetPaused(true))
            };
            project.push(pause);
            if let Some(pos) = self.projects.iter().position(|x| x.id == p.id) {
                if self.section_neighbour(pos, -1).is_some() {
                    project.push(("Move project up".into(), Cmd::ProjectUp));
                }
                if self.section_neighbour(pos, 1).is_some() {
                    project.push(("Move project down".into(), Cmd::ProjectDown));
                }
            }
        }
        for choice in ThemeChoice::ALL {
            app.push((format!("Theme: {}", theme::label(choice)), Cmd::Theme(choice)));
        }
        app.push(("New window".into(), Cmd::NewWindow));
        app.push(("Settings".into(), Cmd::Settings));
        app.push(("Getting started".into(), Cmd::Guide));
        app.push(("Keyboard shortcuts".into(), Cmd::Help));
        let query = self.palette.as_ref().map(|p| p.input.read(cx).value().to_lowercase()).unwrap_or_default();
        let selected = self.selected().map(|t| t.reference.clone()).unwrap_or_default();
        let groups = [
            (selected.into(), card),
            ("Go to".into(), go),
            ("Create".into(), create),
            ("Project".into(), project),
            ("App".into(), app),
        ];
        let mut items: Vec<PaletteItem> = groups
            .into_iter()
            .flat_map(|(group, commands): (SharedString, _)| {
                commands.into_iter().map(move |(label, cmd)| PaletteItem { group: group.clone(), label, cmd })
            })
            .filter(|item| {
                let label = item.label.to_lowercase();
                query.split_whitespace().all(|w| label.contains(w))
            })
            .collect();
        items.extend(self.palette.iter().flat_map(|p| &p.cards).map(|(reference, title)| PaletteItem {
            group: "Cards".into(),
            label: format!("{reference}  {title}"),
            cmd: Cmd::Card(reference.clone()),
        }));
        items
    }

    /// The cards that match the text of the palette: `api#12`, or words as in the filter box.
    fn palette_cards(&self, text: &str) -> Vec<(String, String)> {
        let text = text.trim();
        if text.chars().count() < 2 {
            return Vec::new();
        }
        let query = if text.contains('#') { format!("id:{text}") } else { text.to_string() };
        // A text that is not a correct filter finds no card. This is not an error here.
        let cards = self.svc.list_tasks(None, &query, Some(PALETTE_CARDS)).unwrap_or_default();
        cards.into_iter().map(|t| (t.reference, plain_title(&t.title))).collect()
    }

    /// Selects the row `ix` of the palette and scrolls to it.
    pub(super) fn select_palette_row(&mut self, ix: usize, cx: &mut Context<Self>) {
        let items = self.palette_items(cx);
        let ix = ix.min(items.len().saturating_sub(1));
        // Each group has a title, and the title is a child of the list too.
        let titles = (0..=ix).filter(|i| starts_group(&items, *i)).count();
        if let Some(p) = &mut self.palette {
            p.selected = ix;
            p.scroll.scroll_to_item(if ix == 0 { 0 } else { ix + titles });
        }
        cx.notify();
    }

    pub(super) fn open_palette(&mut self, filter: &str, window: &mut Window, cx: &mut Context<Self>) {
        // The palette does not open on top of a dialog.
        if window.has_active_dialog(cx) {
            return;
        }
        self.switcher_open = false;
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Type a command or search…"));
        input.update(cx, |s, cx| {
            s.set_value(filter.to_string(), window, cx);
            s.focus(window, cx);
        });
        let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::PressEnter { .. } => {
                let selected = this.palette.as_ref().map_or(0, |p| p.selected);
                if let Some(item) = this.palette_items(cx).into_iter().nth(selected) {
                    this.run_cmd(item.cmd, window, cx);
                }
            }
            InputEvent::Change => {
                let text = this.palette.as_ref().map(|p| p.input.read(cx).value()).unwrap_or_default();
                let cards = this.palette_cards(&text);
                if let Some(p) = &mut this.palette {
                    p.cards = cards;
                }
                this.select_palette_row(0, cx);
            }
            _ => {}
        });
        let issues = self.project().is_some_and(|p| self.has_git_server(&p.key));
        self.palette = Some(PaletteState {
            input,
            selected: 0,
            cards: Vec::new(),
            issues,
            scroll: ScrollHandle::new(),
            _sub: sub,
        });
        cx.notify();
    }

    pub(super) fn render_palette(&self, p: &PaletteState, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let accent = theme::hex(theme::ACCENT);
        let mut list = v_flex().id("palette-list").max_h(px(LIST_H)).p_1().overflow_y_scroll().track_scroll(&p.scroll);
        let items = self.palette_items(cx);
        if items.is_empty() {
            list = list.child(div().p_3().text_sm().text_color(theme.muted_foreground).child("No command or card"));
        }
        let starts: Vec<bool> = (0..items.len()).map(|i| starts_group(&items, i)).collect();
        for (i, PaletteItem { group, label, cmd }) in items.into_iter().enumerate() {
            let active = i == p.selected;
            if starts[i] {
                list = list.child(
                    div()
                        .flex_none()
                        .px_2()
                        .pt_2()
                        .pb_1()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.muted_foreground)
                        .child(group),
                );
            }
            list = list.child(
                // The selected row has a tint of the accent color and a bar on the left.
                h_flex()
                    .id(("cmd", i))
                    .relative()
                    .flex_none()
                    .h(px(ROW_H))
                    .px_2()
                    .gap_2()
                    .rounded(theme.radius)
                    .text_sm()
                    .when(active, |d| {
                        d.bg(accent.opacity(0.14)).child(
                            div().absolute().left_0().top(px(8.)).bottom(px(8.)).w(px(2.)).rounded_full().bg(accent),
                        )
                    })
                    .when(!active, |d| d.hover(|d| d.bg(theme.accent)))
                    .child(cmd.icon().small().text_color(if active { accent } else { theme.muted_foreground }))
                    .child(div().flex_1().truncate().child(label))
                    .children(cmd.key().map(Kbd::label))
                    .on_click(
                        cx.listener(move |this, _: &ClickEvent, window, cx| this.run_cmd(cmd.clone(), window, cx)),
                    ),
            );
        }
        div()
            .id("palette-backdrop")
            .absolute()
            .inset_0()
            .flex()
            .justify_center()
            // The palette is only as high as its rows.
            .items_start()
            .pt(px(96.))
            .bg(theme.overlay)
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.palette = None;
                this.focus_main(window, cx);
                cx.notify();
            }))
            .child(
                v_flex()
                    .id("palette")
                    .key_context("Palette")
                    .w(px(560.))
                    .h_auto()
                    .rounded(theme.radius_lg)
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.popover)
                    .shadow(theme::lifted_shadow(cx))
                    .overflow_hidden()
                    // A click inside the palette must not close it.
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .p_2()
                            .border_b_1()
                            .border_color(theme.border)
                            .child(Input::new(&p.input).appearance(false).prefix(Icon::new(IconName::Search).small())),
                    )
                    .child(list),
            )
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_command_that_changes_nothing_does_not_show() {
        let labels: Vec<String> =
            super::card_commands(kartaro_core::Status::Todo, false, Some(1)).into_iter().map(|c| c.0).collect();
        for hidden in ["Move to Todo", "Release task (back to Todo)", "Priority P1"] {
            assert!(!labels.iter().any(|l| l == hidden), "{hidden}");
        }
        assert!(labels.iter().any(|l| l == "Priority none"));
    }
}
