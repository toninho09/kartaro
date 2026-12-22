//! The command palette (cmd-k) and the commands it runs.

use gpui::prelude::*;
use gpui::{App, ClickEvent, Context, Entity, Subscription, Window, div};
use gpui_component::WindowExt;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::kbd::Kbd;
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex};
use kartaro_core::config::ThemeChoice;
use kartaro_core::{Actor, Status, TaskUpdate};

use super::{KartaroApp, Scope};
use crate::theme;
use crate::theme::px;

#[derive(Clone)]
pub(crate) enum Cmd {
    Move(Status),
    Project(i64),
    Inbox,
    MyTasks,
    /// The "Agents" view (G-110).
    Agents,
    /// Open the saved filter `n` as a view (G-85).
    View(usize),
    /// Put the query of the saved filter `n` in the filter box (G-85).
    ApplyFilter(usize),
    /// Start the agent CLI for the selected task (G-86).
    RunAgent(String, kartaro_core::config::RunMode),
    /// Show the terminal with this ID (G-87).
    Terminal(u64),
    NewTerminal,
    /// "Plan with agent…" for the current project (G-111).
    Plan,
    /// The tab "Plans" of the current project (P-38).
    Plans,
    /// The tab "Schedules" of the current project (P-47).
    Schedules,
    NewSchedule,
    /// The tab "Costs" of the current project (P-52).
    Costs,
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
}

impl Cmd {
    fn icon(&self) -> Icon {
        match self {
            Cmd::Move(_) => gpui_kit_assets::IconName::CircleDot.into(),
            Cmd::Project(_) => IconName::Folder.into(),
            Cmd::Inbox => IconName::Inbox.into(),
            Cmd::MyTasks => IconName::User.into(),
            Cmd::Agents => IconName::Bot.into(),
            Cmd::View(_) | Cmd::ApplyFilter(_) => gpui_kit_assets::IconName::Bookmark.into(),
            Cmd::RunAgent(..) => IconName::Bot.into(),
            Cmd::Terminal(_) | Cmd::NewTerminal => gpui_kit_assets::IconName::SquareTerminal.into(),
            Cmd::Plans => gpui_kit_assets::IconName::ListOrdered.into(),
            Cmd::Schedules | Cmd::NewSchedule => IconName::Calendar.into(),
            Cmd::Costs => gpui_kit_assets::IconName::Coins.into(),
            Cmd::Plan => gpui_kit_assets::IconName::ListOrdered.into(),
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
        }
    }

    /// The key that runs the same action on the board, if one exists.
    fn key(&self) -> Option<&'static str> {
        match self {
            Cmd::NewCard => Some("N"),
            Cmd::Inbox => Some("I"),
            Cmd::MyTasks => Some("U"),
            Cmd::Agents => Some("A"),
            Cmd::Help => Some("?"),
            Cmd::Undo => Some(if cfg!(target_os = "macos") { "⌘Z" } else { "Ctrl+Z" }),
            _ => None,
        }
    }
}

pub(super) struct PaletteState {
    pub input: Entity<InputState>,
    pub selected: usize,
    _sub: Subscription,
}

/// The number of rows of the palette. The list does not scroll, so the selection stops at the last row.
pub(super) const PALETTE_ROWS: usize = 14;
/// The height of one row of the palette list.
const ROW_H: f32 = 34.;

impl KartaroApp {
    pub(crate) fn run_cmd(&mut self, cmd: Cmd, window: &mut Window, cx: &mut Context<Self>) {
        self.palette = None;
        self.focus_main(window, cx);
        let selected = self.selected().map(|t| (t.reference.clone(), t.human));
        match cmd {
            Cmd::Move(status) => {
                if let Some((r, _)) = selected {
                    self.move_task(&r, status, None, cx);
                }
            }
            Cmd::Project(id) => {
                self.hide_terminal(cx);
                self.scope = Some(Scope::Project(id));
                self.reload(cx);
            }
            Cmd::Inbox => {
                self.hide_terminal(cx);
                self.scope = Some(Scope::Inbox);
                self.reload(cx);
            }
            Cmd::MyTasks => {
                self.hide_terminal(cx);
                self.scope = Some(Scope::MyTasks);
                self.reload(cx);
            }
            Cmd::Agents => {
                self.hide_terminal(cx);
                self.scope = Some(Scope::Agents);
                self.reload(cx);
            }
            Cmd::View(i) => {
                self.hide_terminal(cx);
                self.scope = Some(Scope::View(i));
                self.reload(cx);
            }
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
            Cmd::Plans => {
                self.hide_terminal(cx);
                self.show_plans(None, cx);
            }
            Cmd::Schedules => {
                self.hide_terminal(cx);
                self.show_schedules(cx);
            }
            Cmd::Costs => {
                self.hide_terminal(cx);
                self.show_costs(cx);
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

    pub(super) fn palette_items(&self, cx: &App) -> Vec<(String, Cmd)> {
        let mut items: Vec<(String, Cmd)> = Vec::new();
        if self.selected().is_some() {
            for s in Status::ALL {
                items.push((format!("Move to {}", s.label()), Cmd::Move(s)));
            }
            items.push(("Release task (back to Todo)".into(), Cmd::Release));
            items.push(("Toggle human-only".into(), Cmd::ToggleHuman));
            for p in 0..4u8 {
                items.push((format!("Priority P{p}"), Cmd::Priority(Some(p))));
            }
            items.push(("Priority none".into(), Cmd::Priority(None)));
            items.push(("Open in floating window".into(), Cmd::Floating));
        }
        if self.selected().is_some_and(super::detail::can_run) {
            for (bin, name) in self.config.run_agents() {
                for mode in super::detail::RUN_MODES {
                    let label = format!("Run agent: {}", super::detail::run_label(&name, mode));
                    items.push((label, Cmd::RunAgent(bin.clone(), mode)));
                }
            }
        }
        items.push(("New card".into(), Cmd::NewCard));
        items.push(("Undo last change".into(), Cmd::Undo));
        items.push(("Go to Waiting for me".into(), Cmd::Inbox));
        items.push(("Go to My tasks".into(), Cmd::MyTasks));
        items.push(("Go to Agents".into(), Cmd::Agents));
        items.push(("New terminal".into(), Cmd::NewTerminal));
        for t in &self.terminals {
            let t = t.read(cx);
            items.push((format!("Go to terminal {}", t.title), Cmd::Terminal(t.id)));
        }
        for (i, v) in self.config.gui.views.iter().enumerate() {
            items.push((format!("Open view {}", v.name), Cmd::View(i)));
            items.push((format!("Apply filter {}", v.name), Cmd::ApplyFilter(i)));
        }
        for p in &self.projects {
            items.push((format!("Go to project {} ({})", p.name, p.key), Cmd::Project(p.id)));
        }
        if let Some(p) = self.project() {
            items.push((format!("Plans of {}", p.name), Cmd::Plans));
            items.push((format!("Plan with agent in {}", p.name), Cmd::Plan));
            items.push((format!("Schedules of {}", p.name), Cmd::Schedules));
            items.push((format!("Costs of {}", p.name), Cmd::Costs));
            items.push((format!("New schedule in {}", p.name), Cmd::NewSchedule));
            let state = if p.agents_can_finish { "on" } else { "off" };
            items.push((format!("Toggle agents can finish (now {state})"), Cmd::ToggleAgentsFinish));
            let pause = if p.paused {
                (format!("Resume agents in {}", p.name), Cmd::SetPaused(false))
            } else {
                (format!("Pause agents in {}", p.name), Cmd::SetPaused(true))
            };
            items.push(pause);
            if let Some(pos) = self.projects.iter().position(|x| x.id == p.id) {
                if self.section_neighbour(pos, -1).is_some() {
                    items.push(("Move project up".into(), Cmd::ProjectUp));
                }
                if self.section_neighbour(pos, 1).is_some() {
                    items.push(("Move project down".into(), Cmd::ProjectDown));
                }
            }
        }
        for choice in ThemeChoice::ALL {
            items.push((format!("Theme: {}", theme::label(choice)), Cmd::Theme(choice)));
        }
        items.push(("Settings".into(), Cmd::Settings));
        items.push(("Keyboard shortcuts".into(), Cmd::Help));
        let query = self.palette.as_ref().map(|p| p.input.read(cx).value().to_lowercase()).unwrap_or_default();
        items.retain(|(label, _)| {
            let label = label.to_lowercase();
            query.split_whitespace().all(|w| label.contains(w))
        });
        items
    }

    pub(super) fn open_palette(&mut self, filter: &str, window: &mut Window, cx: &mut Context<Self>) {
        // The palette does not open on top of a dialog.
        if window.has_active_dialog(cx) {
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Type a command or search…"));
        input.update(cx, |s, cx| {
            s.set_value(filter.to_string(), window, cx);
            s.focus(window, cx);
        });
        let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::PressEnter { .. } => {
                let selected = this.palette.as_ref().map_or(0, |p| p.selected);
                if let Some((_, cmd)) = this.palette_items(cx).into_iter().nth(selected) {
                    this.run_cmd(cmd, window, cx);
                }
            }
            InputEvent::Change => {
                if let Some(p) = &mut this.palette {
                    p.selected = 0;
                }
                cx.notify();
            }
            _ => {}
        });
        self.palette = Some(PaletteState { input, selected: 0, _sub: sub });
        cx.notify();
    }

    pub(super) fn render_palette(&self, p: &PaletteState, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let accent = theme::hex(theme::ACCENT);
        // The list is high enough for all `PALETTE_ROWS` rows (and the padding), so the selected row is visible.
        let mut list = v_flex().max_h(px(ROW_H * PALETTE_ROWS as f32 + 8.)).p_1().overflow_hidden();
        let items = self.palette_items(cx);
        if items.is_empty() {
            list = list.child(div().p_3().text_sm().text_color(theme.muted_foreground).child("No commands"));
        }
        for (i, (label, cmd)) in items.into_iter().enumerate().take(PALETTE_ROWS) {
            let active = i == p.selected;
            list = list.child(
                // The selected row has a tint of the accent color and a bar on the left (G-78).
                h_flex()
                    .id(("cmd", i))
                    .relative()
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
