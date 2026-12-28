//! The command palette (cmd-k) and the commands it runs.

use gpui::prelude::*;
use gpui::{App, ClickEvent, Context, Entity, FontWeight, ScrollHandle, Subscription, Window, div};
use gpui_component::WindowExt;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::kbd::Kbd;
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex};
use kartaro_core::{Actor, Status, TaskUpdate};

use super::{KartaroApp, Scope};
use crate::theme;
use crate::theme::px;
use kartaro_app::commands::{self, Item, starts_group};
use kartaro_app::projects::before;

pub(crate) use kartaro_app::commands::Cmd;

pub(super) struct PaletteState {
    pub input: Entity<InputState>,
    pub selected: usize,
    /// The cards that match the text.
    cards: Vec<Item>,
    /// The current project has a git server with issues (G-165).
    issues: bool,
    scroll: ScrollHandle,
    _sub: Subscription,
}

/// The key that runs the same action on the board, if one exists.
fn key(cmd: &Cmd) -> Option<&'static str> {
    if *cmd == Cmd::Undo { Some(crate::platform::UNDO_KEY) } else { cmd.key() }
}

/// The largest height of the palette list. More rows scroll.
const LIST_H: f32 = 480.;
/// The height of one row of the palette list.
const ROW_H: f32 = 34.;
impl KartaroApp {
    pub(crate) fn run_cmd(&mut self, cmd: Cmd, window: &mut Window, cx: &mut Context<Self>) {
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
            Cmd::AllProjects => self.open_all_projects(cx),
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
                    self.run_agent(kartaro_app::agents::RunTarget::Task(&r), &bin, mode, window, cx);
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
            Cmd::Chats => self.show_chats(None, window, cx),
            Cmd::Schedules => {
                self.hide_terminal(cx);
                self.show_schedules(cx);
            }
            Cmd::Costs => {
                self.hide_terminal(cx);
                self.show_costs(cx);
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

    /// Moves the current project one place up (-1) or down (1) in its sidebar section.
    fn move_project(&mut self, delta: i32, cx: &mut Context<Self>) {
        let Some((id, key)) = self.project().map(|p| (p.id, p.key.clone())) else { return };
        let Some(before) = before(&self.projects, &self.config.gui, id, delta) else { return };
        self.write(cx, |svc| svc.reorder_project(&key, before.as_deref()));
    }

    /// The commands that match the text, in groups, then the cards that match it (G-132).
    pub(super) fn palette_items(&self, cx: &App) -> Vec<Item> {
        let context = commands::Context {
            config: &self.config,
            projects: &self.projects,
            project: self.project(),
            card: self.selected(),
            issues: self.palette.as_ref().is_some_and(|palette| palette.issues),
            native: true,
            terminals: self.terminals.iter().map(|t| t.read(cx)).map(|t| (t.id, t.title.to_string())).collect(),
            talks: self.talks.iter().map(|t| t.read(cx)).map(|t| (t.id, t.data.title.to_string())).collect(),
        };
        let text = self.palette.as_ref().map(|p| p.input.read(cx).value().to_string()).unwrap_or_default();
        let mut items = context.items(&text);
        items.extend(self.palette.iter().flat_map(|p| p.cards.clone()));
        items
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
                let cards = commands::cards(&this.svc, &text);
                if let Some(p) = &mut this.palette {
                    p.cards = cards;
                }
                this.select_palette_row(0, cx);
            }
            _ => {}
        });
        let issues = self.project().is_some_and(|p| kartaro_app::issues::has_server(&self.svc, &p.key));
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
        for (i, Item { group, label, cmd }) in items.into_iter().enumerate() {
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
                // The selected row has a tint of the accent color and a bar on the left (G-78).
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
                    .child(theme::lucide(cmd.icon()).small().text_color(if active {
                        accent
                    } else {
                        theme.muted_foreground
                    }))
                    .child(div().flex_1().truncate().child(label))
                    .children(key(&cmd).map(Kbd::label))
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
