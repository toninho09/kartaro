//! The board: seven columns of cards, drag and drop, the "new card" input and the empty state.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use gpui::FontWeight;
use gpui::prelude::*;
use gpui::{
    AnyElement, ClickEvent, Context, ElementId, ListAlignment, ListState, SharedString, Window, div, linear_color_stop,
    linear_gradient, list, relative, uniform_list,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::Input;
use gpui_component::menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_component::scroll::{Scrollbar, ScrollbarMode};
use gpui_component::tooltip::Tooltip;
use gpui_component::{ActiveTheme, ElementExt, Icon, IconName, Sizable, h_flex, v_flex};
use kartaro_core::journal::OrLog;
use kartaro_core::{HUMAN, Status, Task, age, lease_expired, now};

use super::detail::{can_run, fill_task_menu};
use super::dialogs::{ColumnAction, cards_text};
use super::palette::Cmd;
use super::{
    ARCHIVED_SHOWN, GroupBy, Help, KartaroApp, Left, MoveCard, MyTasks, NewCard, OpenDetail, Right, Scope, Search,
    SelectCard, Undo, count_pill, owner_mark, priority_bars, tooltip_text,
};
use crate::theme;
use crate::theme::px;

mod card;
mod column;
mod lanes;

use card::{CARD_GAP, CARD_INSET, CardMarks, card, card_height, hero_icon, step_badge};
pub(super) use card::{attention_bar, pill, progress_text};

const COLUMN_MIN_W: f32 = 235.;

/// The value a card carries while the user drags it.
#[derive(Clone)]
struct DraggedCard {
    reference: SharedString,
    preview: SharedString,
    /// `true` when the card is in the batch selection: the drop moves the selection.
    group: bool,
}

struct DragPreview(SharedString);

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shadow = theme::lifted_shadow(cx);
        div()
            .w(px(240.))
            .px_3()
            .py_2()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().drag_border)
            .bg(cx.theme().popover)
            // GPUI draws the preview outside the root view, so it does not get the text style.
            .font_family(cx.theme().font_family.clone())
            .text_color(cx.theme().popover_foreground)
            .shadow(shadow)
            .text_sm()
            .font_weight(FontWeight::MEDIUM)
            .opacity(0.97)
            .child(self.0.clone())
    }
}

impl KartaroApp {
    pub(super) fn render_board(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let empty = self.projects.is_empty();
        let inbox = matches!(self.scope, Some(Scope::Inbox));
        let agents = self.scope == Some(Scope::Agents);
        let review = self.scope == Some(Scope::Review);
        let filtering = !agents && !self.search.read(cx).value().trim().is_empty();
        // The feed replaces the columns, so it is the only source of cards.
        let no_matches =
            !empty && filtering && if inbox { self.inbox.is_empty() } else { self.columns.iter().all(Vec::is_empty) };
        if inbox {
            self.sync_inbox_forms(window, cx);
        }
        let columns: Vec<AnyElement> = if empty || no_matches || inbox || agents || review {
            Vec::new()
        } else {
            let (visible, hidden) = self.board_columns();
            let mut columns: Vec<AnyElement> =
                visible.into_iter().map(|status| self.render_column(status.index(), cx).into_any_element()).collect();
            columns.extend(hidden.into_iter().map(|status| self.render_hidden_column(status, cx).into_any_element()));
            columns
        };
        let has_columns = !columns.is_empty();
        let board = h_flex()
            .id("board")
            .key_context("Board")
            .track_focus(&self.board_focus)
            .flex_1()
            .h_full()
            .min_w_0()
            .p_3()
            .gap_3()
            .items_start()
            .overflow_x_scroll()
            .track_scroll(&self.board_scroll)
            .on_action(cx.listener(|this, _: &Left, w, cx| this.on_side(-1, w, cx)))
            .on_action(cx.listener(|this, _: &Right, w, cx| this.on_side(1, w, cx)))
            .on_action(cx.listener(|this, _: &NewCard, w, cx| this.run_cmd(Cmd::NewCard, w, cx)))
            .on_action(cx.listener(|this, _: &Search, w, cx| {
                // The "Agents" view has no search box.
                if this.scope != Some(Scope::Agents) {
                    this.search.update(cx, |s, cx| s.focus(w, cx))
                }
            }))
            .on_action(cx.listener(|this, _: &MoveCard, w, cx| this.open_palette("move ", w, cx)))
            .on_action(cx.listener(|this, _: &OpenDetail, w, cx| this.open_task(w, cx)))
            .on_action(cx.listener(|this, _: &super::Inbox, w, cx| this.run_cmd(Cmd::Inbox, w, cx)))
            .on_action(cx.listener(|this, _: &super::ToReview, w, cx| this.run_cmd(Cmd::Review, w, cx)))
            .on_action(cx.listener(|this, _: &super::Approve, w, cx| {
                if let Some(reference) = this.selected_in_review() {
                    this.approve(&reference, w, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &super::RequestChanges, w, cx| {
                if let Some(reference) = this.selected_in_review() {
                    this.request_changes_from_card(&reference, w, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &MyTasks, w, cx| this.run_cmd(Cmd::MyTasks, w, cx)))
            .on_action(cx.listener(|this, _: &super::Agents, w, cx| this.run_cmd(Cmd::Agents, w, cx)))
            .on_action(cx.listener(|this, _: &Help, w, cx| this.open_help(w, cx)))
            .on_action(cx.listener(|this, _: &Undo, w, cx| this.undo(w, cx)))
            .on_action(cx.listener(|this, _: &SelectCard, w, cx| {
                this.board_focus.focus(w, cx);
                this.toggle_focused_select(cx);
            }))
            .when(empty, |d| d.child(self.render_empty(cx)))
            .when(no_matches, |d| d.child(self.render_no_matches(cx)))
            .when(inbox && !no_matches, |d| d.child(self.render_inbox(cx)))
            .when(review && !empty && !no_matches, |d| d.child(self.render_review(cx)))
            .when(agents && !empty, |d| d.child(self.render_agents(cx)))
            .children(columns);
        // The bar shows only when the columns do not fit. It stays visible, so the user sees that
        // there are more columns (G-122).
        h_flex().relative().flex_1().h_full().min_w_0().child(board).when(has_columns, |d| {
            d.child(
                div()
                    .absolute()
                    .inset_0()
                    .child(Scrollbar::horizontal(&self.board_scroll).id("board-scrollbar").mode(ScrollbarMode::Always)),
            )
        })
    }

    /// The visible and the hidden columns of the current view, in the order of the board (G-30).
    /// The "My tasks" view uses all 7 columns in the default order. The "Waiting for me"
    /// view is a feed and has no columns (G-64).
    pub(super) fn board_columns(&self) -> (Vec<Status>, Vec<Status>) {
        if self.scope == Some(Scope::Review) {
            return (vec![Status::Review], Vec::new());
        }
        let Some(project) = self.project() else {
            return (Status::ALL.to_vec(), Vec::new());
        };
        let visible = self.config.gui.columns_for(&project.key);
        let hidden = Status::ALL.into_iter().filter(|s| !visible.contains(s)).collect();
        (visible, hidden)
    }

    fn render_empty(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_3()
            .child(hero_icon(Icon::new(gpui_kit_assets::IconName::Kanban)))
            .child(div().mt_2().text_lg().font_weight(FontWeight::SEMIBOLD).child("No projects yet"))
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child("One board for you and your agents. Start in three steps."),
            )
            .child(
                v_flex()
                    .w(px(470.))
                    .gap_4()
                    .mt_4()
                    .p_5()
                    .rounded(theme.radius_lg)
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.popover)
                    .shadow(theme::card_shadow(cx))
                    .child(
                        h_flex().items_start().gap_3().child(step_badge(1, cx)).child(
                            v_flex()
                                .flex_1()
                                .gap_1()
                                .child(div().text_sm().font_weight(FontWeight::MEDIUM).child("Create a project"))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child("A project has its own board and task IDs."),
                                )
                                .child(
                                    Button::new("empty-new-project")
                                        .icon(IconName::Plus)
                                        .label("Create a project")
                                        .primary()
                                        .small()
                                        .on_click(
                                            cx.listener(|this, _, window, cx| this.show_project_form(window, cx)),
                                        ),
                                ),
                        ),
                    )
                    .child(
                        h_flex().items_start().gap_3().child(step_badge(2, cx)).child(
                            v_flex()
                                .flex_1()
                                .gap_1()
                                .child(div().text_sm().font_weight(FontWeight::MEDIUM).child("Link a repository"))
                                .child(div().text_xs().text_color(theme.muted_foreground).child(
                                    "After the first project: Settings → Project → \"Link repository folder…\".",
                                )),
                        ),
                    )
                    .child(
                        h_flex().items_start().gap_3().child(step_badge(3, cx)).child(
                            v_flex()
                                .flex_1()
                                .gap_1()
                                .child(div().text_sm().font_weight(FontWeight::MEDIUM).child("Connect an agent"))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child("Register the agent CLIs on this computer."),
                                )
                                .child(
                                    Button::new("empty-connect-agent")
                                        .icon(IconName::Bot)
                                        .label("Connect an agent")
                                        .outline()
                                        .small()
                                        .on_click(
                                            cx.listener(|this, _, window, cx| this.open_settings_agents(window, cx)),
                                        ),
                                ),
                        ),
                    ),
            )
    }

    /// The empty state when the filter matches no card (G-36).
    fn render_no_matches(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_3()
            .child(hero_icon(Icon::new(IconName::Search)))
            .child(div().mt_2().text_base().font_weight(FontWeight::SEMIBOLD).child("No card matches the filter"))
            .child(
                Button::new("clear-filter")
                    .icon(IconName::Close)
                    .label("Clear filter")
                    .outline()
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| this.clear_filter(window, cx))),
            )
            .child(div().text_xs().text_color(theme.muted_foreground).child("Change the terms or clear the filter."))
    }

    fn render_cards(
        &mut self,
        col: usize,
        range: Range<usize>,
        cx: &mut Context<Self>,
    ) -> Vec<impl IntoElement + use<>> {
        range
            .filter_map(|row| self.columns[col].get(row).map(|_| row))
            .map(|row| self.render_card_row(col, row, None, cx))
            .collect()
    }

    fn render_card_row(
        &self,
        col: usize,
        row: usize,
        lane: Option<usize>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (sel_col, sel_row) = self.cursor;
        let Some(t) = self.columns[col].get(row) else {
            return div().into_any_element();
        };
        let selected = col == sel_col && row == sel_row;
        let in_selection = self.is_selected(t.id);
        let id = t.id;
        let preview = if in_selection && self.selection.len() > 1 {
            SharedString::from(format!("{} cards", self.selection.len()))
        } else {
            t.title.clone().into()
        };
        let drag = DraggedCard { reference: t.reference.clone().into(), preview, group: in_selection };
        let target = (Status::ALL[col], row);
        let element_id: ElementId = match lane {
            Some(lane) => SharedString::from(format!("card-{id}-{lane}")).into(),
            None => ("card", id as u64).into(),
        };
        let actions_group = SharedString::from(format!("card-actions-{id}-{}", lane.unwrap_or(usize::MAX)));
        let weak = cx.entity().downgrade();
        let menu_reference = t.reference.clone();
        let prompts = self.task_prompts(&t.reference);
        let runnable = can_run(t);
        let marks = CardMarks {
            unread: self.unread.contains(&t.id),
            run: self.run_mark(t.id, cx),
            conflict: self.conflict_mark(t.id, cx),
            queue: self.queue_mark(t.id, cx),
            since: self.board_runs.get(&t.id).filter(|r| r.state.active()).map_or(t.status_at, |r| r.started_at),
            branch: self.review_branches.contains_key(&t.id),
            approval: self.approval_mark(t.id, cx),
            cost: self.card_cost(t.id, format!("card-cost-{id}-{}", lane.unwrap_or(usize::MAX)), cx),
        };
        div()
            .id(element_id)
            .h(px(card_height(Status::ALL[col])))
            .px(px(CARD_INSET))
            .pt(px(CARD_INSET))
            .pb(px(CARD_GAP - CARD_INSET))
            .child(card(t, selected, in_selection, marks, actions_group, cx))
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                this.board_focus.focus(window, cx);
                let mods = e.modifiers();
                if mods.shift {
                    let anchor = if this.cursor.0 == col { this.cursor.1 } else { row };
                    this.select(col, row, window, cx);
                    this.select_range(col, anchor, row, cx);
                } else if mods.secondary(cx) {
                    this.select(col, row, window, cx);
                    this.toggle_select(id, cx);
                } else {
                    this.clear_selection(cx);
                    this.select(col, row, window, cx);
                    this.open_task(window, cx);
                }
            }))
            .on_drag(drag, |d: &DraggedCard, _, _, cx| cx.new(|_| DragPreview(d.preview.clone())))
            .drag_over::<DraggedCard>(|s, _, _, cx| s.border_t_2().border_color(cx.theme().drag_border))
            .on_drop(cx.listener(move |this, d: &DraggedCard, _, cx| {
                this.drop_cards(&d.reference, d.group, target.0, Some(target.1), cx);
            }))
            .context_menu(move |menu, window, cx| {
                fill_task_menu(menu, menu_reference.clone(), prompts.clone(), runnable, weak.clone(), window, cx)
            })
            .into_any_element()
    }
}

/// An empty view for a tooltip that shows nothing, for a card title that is not cut (G-41).
struct EmptyTooltip;

impl Render for EmptyTooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

#[cfg(test)]
mod tests {
    use super::lanes::lanes_for;
    use super::*;
    use kartaro_core::Status;

    fn task(id: i64, priority: Option<u8>, owner: Option<&str>, tags: &[&str]) -> Task {
        Task {
            id,
            reference: format!("api#{id}"),
            project: "api".into(),
            project_id: 1,
            number: id,
            title: format!("task {id}"),
            description: String::new(),
            status: Status::Todo,
            position: id as f64,
            priority,
            human: false,
            owner: owner.map(str::to_string),
            created_by: "human".into(),
            tags: tags.iter().map(|t| t.to_string()).collect(),
            waits_on: Vec::new(),
            steps: Vec::new(),
            parent: None,
            children: (0, 0),
            last_log: None,
            waiting: false,
            comments: 0,
            created_at: 0,
            updated_at: 0,
            status_at: 0,
            lease_at: None,
            code_stat: None,
            checked: false,
            agent: None,
        }
    }

    #[test]
    fn progress_text_uses_the_steps_then_the_log() {
        let mut t = task(1, None, None, &[]);
        assert_eq!(progress_text(&t), None);
        t.last_log = Some("\n  make test: ok \nmore".into());
        assert_eq!(progress_text(&t).as_deref(), Some("make test: ok"));
        let step = |text: &str, done| kartaro_core::Step { text: text.into(), done };
        t.steps = vec![step("Read", true), step("Write tests", false), step("Fix", false)];
        assert_eq!(progress_text(&t).as_deref(), Some("1/3 · Write tests"));
        t.steps.iter_mut().for_each(|s| s.done = true);
        assert_eq!(progress_text(&t).as_deref(), Some("3/3"));
    }

    #[test]
    fn lanes_by_priority_owner_and_tag() {
        let tasks = vec![
            task(1, Some(1), Some("claude"), &["ui", "bug"]),
            task(2, None, None, &[]),
            task(3, Some(0), Some("human"), &["ui"]),
            task(4, Some(1), Some("codex"), &["api"]),
        ];

        let lanes = lanes_for(&tasks, GroupBy::Priority);
        let names: Vec<&str> = lanes.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["P0", "P1", "No priority"]);
        assert_eq!(lanes[1].1, [0, 3]);
        assert_eq!(lanes[2].1, [1]);

        let lanes = lanes_for(&tasks, GroupBy::Owner);
        let names: Vec<&str> = lanes.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["You", "claude", "codex", "Unassigned"]);
        assert_eq!(lanes[1].1, [0]);

        let lanes = lanes_for(&tasks, GroupBy::Tag);
        let names: Vec<&str> = lanes.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["api", "bug", "ui", "No tag"]);
        // Task 1 is in two lanes: `ui` and `bug`.
        assert_eq!(lanes[1].1, [0]);
        assert_eq!(lanes[2].1, [0, 2]);
        assert_eq!(lanes[3].1, [1]);
        assert!(lanes_for(&tasks, GroupBy::None).is_empty());
    }
}
