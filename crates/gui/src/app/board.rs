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
    SelectCard, Undo, count_pill, owner_chip, priority_bars, tooltip_text,
};
use crate::theme;
use crate::theme::px;

/// The height of one card row, with the gap below the card. `uniform_list` needs a fixed height.
const CARD_H: f32 = 92.;
/// The height of the progress line of a card in Doing (G-109).
const PROGRESS_H: f32 = 24.;
const CARD_GAP: f32 = 8.;
/// The space around a card in its row. The list clips its rows, thus the shadow of a card needs it.
const CARD_INSET: f32 = 3.;
const COLUMN_MIN_W: f32 = 250.;
/// A column with no cards shows only its header, at least this wide (G-34). The header sets the
/// width, so the name shows in full (G-79).
const EMPTY_COLUMN_W: f32 = 120.;
/// The width of the collapsed Done and Archived columns (G-50).
const COLLAPSED_COLUMN_W: f32 = 48.;
/// The number of tags a card shows.
const CARD_TAGS: usize = 3;

/// The height of a card row in the column of `status`. All the rows of a column have the same height.
fn card_height(status: Status) -> f32 {
    if status == Status::Doing { CARD_H + PROGRESS_H } else { CARD_H }
}

/// The text of the progress line: the first open step, else the last line of the work log (G-109).
pub(super) fn progress_text(t: &Task) -> Option<String> {
    if t.steps.is_empty() {
        let line = t.last_log.as_deref()?.lines().map(str::trim).find(|l| !l.is_empty())?;
        return Some(line.to_string());
    }
    let done = t.steps.iter().filter(|s| s.done).count();
    let count = format!("{done}/{}", t.steps.len());
    Some(match t.steps.iter().find(|s| !s.done) {
        Some(step) => format!("{count} · {}", step.text),
        None => count,
    })
}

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
        let filtering = !agents && !self.search.read(cx).value().trim().is_empty();
        // The feed replaces the columns, so it is the only source of cards.
        let no_matches =
            !empty && filtering && if inbox { self.inbox.is_empty() } else { self.columns.iter().all(Vec::is_empty) };
        if inbox {
            self.sync_inbox_forms(window, cx);
        }
        let columns: Vec<AnyElement> = if empty || no_matches || inbox || agents {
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
        let Some(project) = self.project() else {
            return (Status::ALL.to_vec(), Vec::new());
        };
        let visible = self.config.gui.columns_for(&project.key);
        let hidden = Status::ALL.into_iter().filter(|s| !visible.contains(s)).collect();
        (visible, hidden)
    }

    /// A thin strip for a hidden column: status icon, count and the name in a column of letters.
    /// A click shows the column again and saves `config.toml`.
    fn render_hidden_column(&self, status: Status, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let count = self.columns[status.index()].len();
        let letters: Vec<String> = status.label().chars().filter(|c| *c != ' ').map(|c| c.to_string()).collect();
        v_flex()
            .id(("hidden-column", status.index()))
            .flex_none()
            .w(px(40.))
            .h_full()
            .items_center()
            .gap_2()
            .pt_2()
            .rounded(theme.radius_lg)
            .bg(theme.muted)
            .hover(|d| d.bg(theme.accent))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.show_column(status, cx)))
            .child(theme::status_icon(status, cx).xsmall())
            .child(count_pill(count, theme.muted_foreground))
            .child(
                v_flex().items_center().children(
                    letters.into_iter().map(|ch| div().text_xs().text_color(theme.muted_foreground).child(ch)),
                ),
            )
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

    /// The list of each column for the grouped board (G-70). A lane header and a card do not have
    /// the same height, thus the list measures the rows that it shows.
    pub(super) fn new_lane_scrolls() -> Vec<ListState> {
        Status::ALL
            .into_iter()
            .map(|s| ListState::new(0, ListAlignment::Top, px(0.)).with_uniform_item_height(px(card_height(s))))
            .collect()
    }

    /// Sets the grouping of the board (G-29) and builds the lanes of each column.
    pub(super) fn set_group_by(&mut self, value: GroupBy, cx: &mut Context<Self>) {
        self.group_by = value;
        self.rebuild_lanes();
        cx.notify();
    }

    /// Builds the lanes of each column from the cards. The scroll of a column stays where it is.
    pub(super) fn rebuild_lanes(&mut self) {
        for (col, tasks) in self.columns.iter().enumerate() {
            let lanes = if self.group_by == GroupBy::None { Vec::new() } else { lanes_for(tasks, self.group_by) };
            if self.lanes[col] == lanes {
                continue;
            }
            let state = &self.lane_scrolls[col];
            let old = state.item_count();
            let count: usize = lanes.iter().map(|(_, rows)| rows.len() + 1).sum();
            if old != count {
                state.splice(0..old, count);
            }
            // A row can be a header now and a card later. The list measures the rows again.
            state.remeasure_items(0..count);
            self.lanes[col] = lanes;
        }
    }

    /// The row of the lane list that shows the card `row` of the column `col`. `None` when the
    /// board is not grouped or the card is in no lane.
    pub(super) fn grouped_row(&self, col: usize, row: usize) -> Option<usize> {
        let mut ix = 0;
        for (_, rows) in &self.lanes[col] {
            ix += 1;
            if let Some(i) = rows.iter().position(|r| *r == row) {
                return Some(ix + i);
            }
            ix += rows.len();
        }
        None
    }

    /// The "Group" menu of the header: None, Priority, Owner or Tag (G-29).
    pub(super) fn render_group_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let weak = cx.entity().downgrade();
        let value = self.group_by.label();
        let label = match (self.narrow, self.group_by) {
            (true, GroupBy::None) => "Group".to_string(),
            (true, _) => value.to_string(),
            _ => format!("Group: {value}"),
        };
        Button::new("group-by").label(label).outline().small().tooltip("Group the cards of each column").dropdown_menu(
            move |mut menu, _, _| {
                for value in [GroupBy::None, GroupBy::Priority, GroupBy::Owner, GroupBy::Tag] {
                    let weak = weak.clone();
                    menu = menu.item(PopupMenuItem::new(value.label()).on_click(move |_, _, cx| {
                        let _ = weak.update(cx, |this, cx| this.set_group_by(value, cx));
                    }));
                }
                menu
            },
        )
    }

    /// A thin strip for Done and Archived: status icon, the name in a column of letters and a count.
    /// A click opens the column for this session; a drag over the strip widens it for the drop (G-50).
    fn render_collapsed_column(&self, status: Status, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let count = self.column_count(status);
        let weak = cx.entity().downgrade();
        let color = match status {
            Status::Archived => theme.muted_foreground,
            _ => theme::status_color(status, cx),
        };
        let letters: Vec<String> = status.label().chars().filter(|c| *c != ' ').map(|c| c.to_string()).collect();
        v_flex()
            .id(("collapsed-column", status.index()))
            .flex_none()
            .w(px(COLLAPSED_COLUMN_W))
            .h_full()
            .items_center()
            .justify_between()
            .py_3()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(color.opacity(0.25))
            .bg(color.opacity(0.08))
            .hover(|d| d.bg(color.opacity(0.16)))
            .cursor_pointer()
            .tooltip(tooltip_text(match status {
                Status::Archived => "Open Archived: the last 10 cards and a search for older cards".to_string(),
                _ => format!("Open {}", status.label()),
            }))
            .drag_over::<DraggedCard>(move |s, _, _, cx| s.w(px(COLUMN_MIN_W)).bg(cx.theme().drop_target))
            .on_drop(
                cx.listener(move |this, d: &DraggedCard, _, cx| {
                    this.drop_cards(&d.reference, d.group, status, None, cx)
                }),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_collapsed.insert(status);
                cx.notify();
            }))
            .child(theme::status_icon(status, cx).small().text_color(color))
            .child(v_flex().items_center().gap_0p5().children(letters.into_iter().map(|ch| {
                div()
                    .text_xs()
                    .line_height(px(14.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.muted_foreground)
                    .child(ch)
            })))
            .child(count_pill(count, color))
            .context_menu(move |menu, _, cx| column_menu(menu, status, weak.clone(), cx))
    }

    /// The count of the column header. Archived counts also the cards that it does not show (G-92).
    fn column_count(&self, status: Status) -> usize {
        match status {
            Status::Archived => self.archived_total,
            _ => self.columns[status.index()].len(),
        }
    }

    /// The search field and the hint of the Archived column (G-92).
    fn render_archive_search(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let shown = self.columns[Status::Archived.index()].len();
        let total = self.archived_total;
        let searching = !self.archive_search.read(cx).value().trim().is_empty();
        let hint = if searching {
            format!("{shown} of {total} archived cards match.")
        } else if total > ARCHIVED_SHOWN {
            format!("The last {ARCHIVED_SHOWN} archived cards. Search to find older cards.")
        } else {
            "Archived cards, newest first.".to_string()
        };
        v_flex()
            .px_1()
            .pb_2()
            .gap_1()
            .child(
                Input::new(&self.archive_search)
                    .small()
                    .prefix(Icon::new(IconName::Search).xsmall().text_color(cx.theme().muted_foreground))
                    .cleanable(true),
            )
            .child(div().px_1().text_xs().text_color(cx.theme().muted_foreground).child(hint))
    }

    fn render_column(&self, col: usize, cx: &mut Context<Self>) -> AnyElement {
        let status = Status::ALL[col];
        let collapsible = matches!(status, Status::Done | Status::Archived);
        if collapsible && !self.open_collapsed.contains(&status) {
            return self.render_collapsed_column(status, cx).into_any_element();
        }
        let count = self.columns[col].len();
        let archive_search = (status == Status::Archived).then(|| self.render_archive_search(cx));
        let empty = count == 0;
        let can_add = self.project().is_some();
        let theme = cx.theme();
        let wip_limit = self.project().map(|p| p.wip_limit).unwrap_or(0);
        let has_wip = status == Status::Doing && wip_limit > 0;
        let wip_full = has_wip && self.doing_count as i64 >= wip_limit;
        let warning = cx.theme().warning;
        let status_color = theme::status_color(status, cx);
        let count_color = if wip_full { warning } else { theme.muted_foreground };
        let header =
            h_flex()
                .id(("column-header", col))
                .when(collapsible, |d| {
                    d.cursor_pointer().tooltip(tooltip_text("Collapse column")).on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| {
                            this.open_collapsed.remove(&status);
                            cx.notify();
                        },
                    ))
                })
                .when(has_wip, |d| d.tooltip(tooltip_text(format!("WIP limit {wip_limit}"))))
                .h(px(34.))
                .pl_2()
                .pr_1()
                .gap_2()
                .text_sm()
                .child(theme::status_icon(status, cx).small())
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .when(wip_full, |d| d.text_color(warning))
                        .child(status.label()),
                )
                .child(count_pill(self.column_count(status), count_color))
                .child(div().flex_1())
                .when(can_add, |d| {
                    d.child(
                        Button::new(("add", col)).icon(IconName::Plus).ghost().xsmall().tooltip("New card").on_click(
                            cx.listener(move |this, _, window, cx| this.open_new_card(status, None, window, cx)),
                        ),
                    )
                });
        // The WIP bar of Doing: the share of the limit that the cards in doing use (G-78).
        let wip_bar = has_wip.then(|| {
            let share = (self.doing_count as f32 / wip_limit as f32).min(1.);
            let fill = if wip_full { warning } else { status_color };
            div()
                .mx_2()
                .mb_1()
                .h(px(3.))
                .rounded_full()
                .bg(theme.muted_foreground.opacity(0.15))
                .child(div().h_full().w(relative(share)).rounded_full().bg(fill))
        });
        // The column has a light of its status color at the top (G-78).
        let base = theme.muted;
        let background = linear_gradient(
            180.,
            linear_color_stop(base.blend(status_color.opacity(0.11)), 0.),
            linear_color_stop(base, 0.3),
        );
        let weak = cx.entity().downgrade();
        let header: AnyElement = if collapsible {
            header.context_menu(move |menu, _, cx| column_menu(menu, status, weak.clone(), cx)).into_any_element()
        } else {
            header.into_any_element()
        };
        v_flex()
            .id(("column", col))
            .when(empty, |d| d.flex_none().min_w(px(EMPTY_COLUMN_W)))
            .when(!empty, |d| d.flex_1().min_w(px(COLUMN_MIN_W)))
            .h_full()
            .min_h_0()
            .p_1()
            .rounded(cx.theme().radius_lg)
            .border_1()
            .border_color(cx.theme().border.opacity(0.5))
            .bg(background)
            .drag_over::<DraggedCard>(move |s, _, _, cx| {
                let s = s.bg(cx.theme().drop_target);
                if empty { s.w(px(COLUMN_MIN_W)) } else { s }
            })
            .on_drop(
                cx.listener(move |this, d: &DraggedCard, _, cx| {
                    this.drop_cards(&d.reference, d.group, status, None, cx)
                }),
            )
            .child(header)
            .children(wip_bar)
            .children(archive_search)
            // A project with no card: an agent can make the first cards (G-111).
            .when(status == Status::Todo && can_add && self.filter_total == 0, |d| {
                d.child(
                    Button::new("plan-first")
                        .label("Plan with agent…")
                        .icon(IconName::Bot)
                        .outline()
                        .small()
                        .on_click(cx.listener(|this, _, window, cx| this.run_cmd(Cmd::Plan, window, cx))),
                )
            })
            .child(self.render_column_body(col, count, cx))
            .into_any_element()
    }

    /// The cards of a column: a fast uniform list for the plain board, or the lanes when grouped.
    fn render_column_body(&self, col: usize, count: usize, cx: &mut Context<Self>) -> AnyElement {
        if self.group_by == GroupBy::None {
            return uniform_list(
                ("cards", col),
                count,
                cx.processor(move |this, range, _, cx| this.render_cards(col, range, cx)),
            )
            .track_scroll(&self.scrolls[col])
            .flex_1()
            .min_h_0()
            .into_any_element();
        }
        let state = self.lane_scrolls[col].clone();
        list(state, cx.processor(move |this, ix, _, cx| this.render_lane_row(col, ix, cx)))
            .flex_1()
            .min_h_0()
            .into_any_element()
    }

    /// One row of the lane list of a column: the header of a lane, or a card. The lanes after the
    /// first have a padding above them. The list stacks the sizes of the rows, thus the gap is a
    /// padding and not a margin.
    fn render_lane_row(&self, col: usize, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let mut ix = ix;
        for (lane, (name, rows)) in self.lanes[col].iter().enumerate() {
            if ix == 0 {
                return self.render_lane_header(lane, name, rows.len(), cx).into_any_element();
            }
            ix -= 1;
            if let Some(&row) = rows.get(ix) {
                return self.render_card_row(col, row, Some(lane), cx).into_any_element();
            }
            ix -= rows.len();
        }
        div().into_any_element()
    }

    /// The header of a lane: the name and the count of its cards.
    fn render_lane_header(
        &self,
        lane: usize,
        name: &str,
        count: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        h_flex()
            .gap_1p5()
            .px(px(CARD_INSET + 2.))
            .pt_1()
            .when(lane > 0, |el| el.pt_3())
            .pb_0p5()
            .text_xs()
            .text_color(muted)
            .child(div().font_weight(FontWeight::SEMIBOLD).child(name.to_uppercase()))
            .child(count_pill(count, muted))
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
            since: self.board_runs.get(&t.id).filter(|r| r.state.active()).map_or(t.status_at, |r| r.started_at),
            branch: self.review_branches.contains_key(&t.id),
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

/// The context menu of the Done and Archived columns (G-58, G-92). It reads the counts when it opens.
fn column_menu(menu: PopupMenu, status: Status, weak: gpui::WeakEntity<KartaroApp>, cx: &gpui::App) -> PopupMenu {
    let Some(app) = weak.upgrade() else { return menu };
    let app = app.read(cx);
    let items = match status {
        Status::Done => vec![(ColumnAction::Archive, app.done_references().len())],
        Status::Archived => {
            let mut items = vec![(ColumnAction::Delete, app.columns[status.index()].len())];
            // The action ignores the search box, so the count ignores it too.
            if let Some(Scope::Project(id)) = app.scope {
                let count = app.svc.count_tasks(Some(id), "status:archived").or_log("read.count_tasks").unwrap_or(0);
                items.push((ColumnAction::DeleteAll, count));
            }
            items
        }
        _ => Vec::new(),
    };
    items.into_iter().fold(menu, |menu, (action, count)| {
        let label = match action {
            ColumnAction::Archive => format!("Archive {}", cards_text(count)),
            ColumnAction::Delete => format!("Delete {}", cards_text(count)),
            ColumnAction::DeleteAll => format!("Delete all archived cards ({count})"),
        };
        let weak = weak.clone();
        menu.item(PopupMenuItem::new(label).disabled(count == 0).on_click(move |_, window, cx| {
            let _ = weak.update(cx, |this, cx| this.open_column_confirm(action, count, window, cx));
        }))
    })
}

/// The number of a step of the empty state (G-45).
fn step_badge(n: u32, _cx: &gpui::App) -> impl IntoElement + use<> {
    let accent = theme::hex(theme::ACCENT);
    div()
        .size(px(24.))
        .flex_none()
        .rounded_full()
        .bg(accent.opacity(0.15))
        .border_1()
        .border_color(accent.opacity(0.35))
        .flex()
        .items_center()
        .justify_center()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(accent)
        .child(n.to_string())
}

/// A large icon on a gradient of the accent color, in two rings, for the empty states (G-78).
fn hero_icon(icon: Icon) -> impl IntoElement {
    let accent = theme::hex(theme::ACCENT);
    let ring = |size: f32, alpha: f32| {
        div()
            .size(px(size))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .border_1()
            .border_color(accent.opacity(alpha))
    };
    ring(112., 0.1).child(
        ring(84., 0.22).child(
            div()
                .size(px(56.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(16.))
                .bg(linear_gradient(
                    135.,
                    linear_color_stop(accent, 0.),
                    linear_color_stop(theme::hex(theme::VIOLET), 1.),
                ))
                .shadow(theme::focus_glow(accent))
                .child(icon.large().text_color(gpui::white())),
        ),
    )
}

/// What the app knows about a card that is not in its `Task`.
struct CardMarks {
    unread: bool,
    run: Option<gpui::AnyElement>,
    /// Another card changes the same files (P-59).
    conflict: Option<gpui::AnyElement>,
    /// The start of the work: the active run, else the time the card came into its column.
    since: i64,
    /// The card has a branch to merge (P-34).
    branch: bool,
    /// The cost of its agents (P-52).
    cost: Option<gpui::AnyElement>,
}

/// One card: ID and priority, the title, then tags and the owner.
/// A card in `review` has Approve and Request changes buttons (G-31).
fn card(
    t: &Task,
    selected: bool,
    in_selection: bool,
    marks: CardMarks,
    actions_group: SharedString,
    cx: &mut Context<KartaroApp>,
) -> impl IntoElement + use<> {
    let CardMarks { unread, run: run_mark, conflict, since, branch, cost } = marks;
    let muted = cx.theme().muted_foreground;
    let accent_color = cx.theme().accent;
    let theme_radius = cx.theme().radius;
    let theme_ring = cx.theme().ring;
    let theme_border = cx.theme().border;
    let theme_popover = cx.theme().popover;
    let mono = cx.theme().mono_font_family.clone();
    let accent = theme::hex(theme::ACCENT);
    let rest_shadow = theme::card_shadow(cx);
    let hover_shadow = theme::lifted_shadow(cx);
    let hover_border = muted.opacity(0.4);
    let mut meta = h_flex().gap_1().min_w_0().overflow_hidden();
    if t.human {
        meta = meta.child(pill(HUMAN.into(), accent));
    }
    // A subtask shows its parent (P-30).
    if let Some(parent) = &t.parent {
        meta = meta.child(
            h_flex()
                .id(SharedString::from(format!("card-parent-{actions_group}")))
                .flex_none()
                .gap_0p5()
                .items_center()
                .text_xs()
                .text_color(muted)
                .tooltip(tooltip_text(format!("Subtask of {parent}")))
                .child(Icon::new(gpui_kit_assets::IconName::CornerDownRight).xsmall())
                .child(div().font_family(mono.clone()).child(parent.clone())),
        );
    }
    for tag in t.tags.iter().take(CARD_TAGS) {
        meta = meta.child(tag_chip(&actions_group, tag, cx));
    }
    let owner = t.owner.clone().map(|o| {
        div()
            .flex_none()
            .max_w(px(120.))
            .overflow_hidden()
            .child(owner_chip(&o, SharedString::from(format!("owner-{actions_group}"))))
    });
    let priority = t.priority.map(|p| {
        let term = format!("priority:P{p}");
        let hover = accent_color;
        let id = SharedString::from(format!("priority-filter-{actions_group}"));
        div()
            .id(id)
            .flex_none()
            .p_0p5()
            .rounded(px(4.))
            .cursor_pointer()
            .hover(move |d| d.bg(hover))
            .tooltip(tooltip_text(format!("Priority P{p}")))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                let term = term.clone();
                this.filter_by_term(&term, window, cx);
            }))
            .child(priority_bars(p, cx))
    });
    let awaiting = t.status == Status::AwaitingHuman;
    let question = theme::question_color();
    let now_ts = now();
    let in_column_age = age(t.status_at, now_ts);
    let in_column = div()
        .id(SharedString::from(format!("card-age-{actions_group}")))
        .flex_none()
        .text_xs()
        .text_color(muted)
        .tooltip(tooltip_text(format!("{in_column_age} in {}", t.status.as_str())))
        .child(in_column_age);
    // The warning is only for a card in doing (P-15).
    let no_signal = match (t.status, &t.owner, t.lease_at) {
        (Status::Doing, Some(owner), Some(lease)) if lease_expired(lease, now_ts) => {
            let warning = cx.theme().warning;
            Some(
                div()
                    .id(SharedString::from(format!("card-nosignal-{actions_group}")))
                    .flex_none()
                    .tooltip(tooltip_text(format!("No signal from {owner} for {}", age(lease, now_ts))))
                    .child(Icon::new(gpui_kit_assets::IconName::Clock).xsmall().text_color(warning)),
            )
        }
        _ => None,
    };
    let doing = t.status == Status::Doing;
    let progress = doing.then(|| progress_line(t, since, now_ts, &actions_group, cx));
    // A card in doing shows its steps and its time in the progress line.
    let steps = (!doing && !t.steps.is_empty()).then(|| {
        let done = t.steps.iter().filter(|s| s.done).count();
        let all_done = done == t.steps.len();
        h_flex()
            .flex_none()
            .gap_1()
            .items_center()
            .text_xs()
            .text_color(if all_done { theme::hex(theme::GREEN) } else { muted })
            .child(Icon::new(gpui_kit_assets::IconName::ListChecks).xsmall())
            .child(div().child(format!("{done}/{}", t.steps.len())))
    });

    // The subtasks (P-30): the finished count and the total.
    let subtasks = (t.children.1 > 0).then(|| {
        let (done, total) = t.children;
        h_flex()
            .id(SharedString::from(format!("card-subtasks-{actions_group}")))
            .flex_none()
            .gap_1()
            .items_center()
            .text_xs()
            .text_color(if done == total { theme::hex(theme::GREEN) } else { muted })
            .tooltip(tooltip_text(format!("Subtasks: {done} of {total} finished")))
            .child(Icon::new(gpui_kit_assets::IconName::ListTree).xsmall())
            .child(div().child(format!("{done}/{total}")))
    });

    // The size of the latest code round (G-80), and a check mark when its check passed (P-29).
    let checked = t.checked;
    let code = t.code_stat.map(|(added, removed)| {
        let text = if checked {
            format!("Code: {added} lines added, {removed} removed. The check passed.")
        } else {
            format!("Code: {added} lines added, {removed} removed")
        };
        h_flex()
            .id(SharedString::from(format!("card-code-{actions_group}")))
            .flex_none()
            .gap_1()
            .items_center()
            .tooltip(tooltip_text(text))
            .child(super::code::stat(added, removed, cx))
            .when(checked, |d| {
                d.child(Icon::new(gpui_kit_assets::IconName::CircleCheck).xsmall().text_color(theme::hex(theme::GREEN)))
            })
    });

    let review = (t.status == Status::Review).then(|| {
        let approve = t.reference.clone();
        let request = t.reference.clone();
        h_flex()
            .flex_none()
            .gap_1()
            .when(!selected, |d| d.opacity(0.).group_hover(actions_group.clone(), |s| s.opacity(1.)))
            .child(
                Button::new(("approve-card", t.id as u64))
                    .icon(IconName::Check)
                    .ghost()
                    .xsmall()
                    .tooltip(if branch { "Approve and merge…" } else { "Approve" })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        let reference = approve.clone();
                        this.approve(&reference, window, cx);
                    })),
            )
            .child(
                Button::new(("request-card", t.id as u64))
                    .icon(gpui_kit_assets::IconName::MessageSquare)
                    .ghost()
                    .xsmall()
                    .tooltip("Request changes")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        let reference = request.clone();
                        this.request_changes_from_card(&reference, window, cx);
                    })),
            )
    });

    // The title shows a tooltip with the full text only when the line is cut (G-41).
    let title_truncated = Rc::new(Cell::new(false));
    let title_tooltip = t.title.clone();
    let title_measure = t.title.clone();
    let title_cell = title_truncated.clone();
    let title = div()
        .id(SharedString::from(format!("card-title-{actions_group}")))
        .text_sm()
        .font_weight(FontWeight::MEDIUM)
        .truncate()
        .on_prepaint(move |bounds, window, _| {
            let style = window.text_style();
            let run = style.to_run(title_measure.len());
            let font_size = style.font_size.to_pixels(window.rem_size());
            let layout = window.text_system().layout_line(title_measure.clone(), font_size, &[run], None);
            title_cell.set(layout.width > bounds.size.width);
        })
        .tooltip(move |window, cx| {
            if title_truncated.get() {
                Tooltip::new(title_tooltip.clone()).build(window, cx)
            } else {
                cx.new(|_| EmptyTooltip).into()
            }
        })
        .child(t.title.clone());

    let waiting_id = SharedString::from(format!("card-waiting-{actions_group}"));
    let unread_id = SharedString::from(format!("card-unread-{actions_group}"));
    let background = if in_selection {
        theme_popover.blend(accent.opacity(0.12))
    } else if awaiting {
        theme_popover.blend(question.opacity(0.06))
    } else {
        theme_popover
    };
    let border = if selected {
        theme_ring
    } else if in_selection {
        accent.opacity(0.7)
    } else if awaiting {
        question.opacity(0.35)
    } else {
        theme_border
    };
    h_flex()
        .group(actions_group)
        .size_full()
        .rounded(theme_radius)
        .border_1()
        .border_color(border)
        .bg(background)
        .shadow(if selected { theme::focus_glow(theme_ring) } else { rest_shadow })
        .when(!selected, |d| d.hover(move |d| d.border_color(hover_border).shadow(hover_shadow)))
        .cursor_pointer()
        .overflow_hidden()
        .when(t.waiting, |d| d.opacity(0.55))
        .when(awaiting, |d| d.child(div().w(px(3.)).h_full().flex_none().bg(question)))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .px_3()
                .py_2()
                .justify_between()
                .child(
                    h_flex()
                        .gap_1p5()
                        .h(px(18.))
                        .text_xs()
                        .text_color(muted)
                        .when(in_selection, |d| d.child(Icon::new(IconName::Check).xsmall().text_color(accent)))
                        .when(unread, |d| {
                            d.child(
                                div()
                                    .id(unread_id)
                                    .tooltip(tooltip_text("Changed by an agent"))
                                    .flex_none()
                                    .size(px(7.))
                                    .rounded_full()
                                    .bg(accent)
                                    .shadow(vec![
                                        gpui::BoxShadow::new(px(0.), px(0.), accent.opacity(0.8)).blur_radius(px(5.)),
                                    ]),
                            )
                        })
                        .when(t.waiting, |d| {
                            let mut parts = Vec::new();
                            if !t.waits_on.is_empty() {
                                parts.push(format!("Waits on {}", t.waits_on.join(", ")));
                            }
                            if t.children.0 < t.children.1 {
                                parts.push("Waits on its subtasks".to_string());
                            }
                            let waits =
                                if parts.is_empty() { "Waits on another task".to_string() } else { parts.join(". ") };
                            d.child(
                                div()
                                    .id(waiting_id)
                                    .tooltip(tooltip_text(waits))
                                    .child(Icon::new(gpui_kit_assets::IconName::Link).xsmall()),
                            )
                        })
                        .child(div().flex_1().truncate().font_family(mono).child(t.reference.clone()))
                        .children(review)
                        .children(cost)
                        .children(priority),
                )
                .child(title)
                .child(
                    h_flex()
                        .gap_2()
                        .h(px(18.))
                        .child(div().flex_1().min_w_0().child(meta))
                        .children(code)
                        .children(subtasks)
                        .children(steps)
                        .children(conflict)
                        .children(run_mark)
                        .children(no_signal)
                        .when(!doing, |d| d.child(in_column))
                        .children(owner),
                )
                .children(progress),
        )
}

/// The last line of a card in Doing: a thin bar of the steps, the current step and the time of work (G-109).
fn progress_line(t: &Task, since: i64, now: i64, id: &SharedString, cx: &gpui::App) -> impl IntoElement + use<> {
    let muted = cx.theme().muted_foreground;
    let text = progress_text(t);
    let done = t.steps.iter().filter(|s| s.done).count();
    let part = done as f32 / t.steps.len().max(1) as f32;
    let color = theme::status_color(Status::Doing, cx);
    let time = age(since, now);
    v_flex()
        .h(px(PROGRESS_H - 2.))
        .gap_0p5()
        .child(
            div()
                .w_full()
                .flex_none()
                .h(px(3.))
                .rounded_full()
                .when(!t.steps.is_empty(), |d| d.bg(muted.opacity(0.2)))
                .child(div().h_full().w(gpui::relative(part)).rounded_full().bg(color)),
        )
        .child(
            h_flex()
                .gap_2()
                .text_xs()
                .text_color(muted)
                .child(
                    div()
                        .id(SharedString::from(format!("card-progress-{id}")))
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .children(text.clone())
                        .when_some(text, |d, text| d.tooltip(tooltip_text(text))),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("card-work-time-{id}")))
                        .flex_none()
                        .tooltip(tooltip_text(format!("Working for {time}")))
                        .child(time),
                ),
        )
}

/// A small rounded label in `color` on a tint of `color`, for tags (G-78).
pub(super) fn pill(text: SharedString, color: gpui::Hsla) -> gpui::Div {
    div()
        .flex_none()
        .px_1p5()
        .h(px(18.))
        .flex()
        .items_center()
        .rounded(px(5.))
        .bg(color.opacity(0.14))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(color)
        .child(text)
}

/// A tag chip of a card, in the color of the tag. A click toggles `tag:<tag>` in the filter box (G-33).
fn tag_chip(base: &SharedString, tag: &str, cx: &mut Context<KartaroApp>) -> gpui::Stateful<gpui::Div> {
    let term = format!("tag:{tag}");
    let color = theme::tag_color(tag);
    let id = SharedString::from(format!("tag-filter-{base}-{tag}"));
    pill(tag.to_string().into(), color)
        .id(id)
        .cursor_pointer()
        .hover(move |d| d.bg(color.opacity(0.26)))
        .tooltip(tooltip_text(format!("Filter by tag:{tag}")))
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            let term = term.clone();
            this.filter_by_term(&term, window, cx);
        }))
}

/// An empty view for a tooltip that shows nothing, for a card title that is not cut (G-41).
struct EmptyTooltip;

impl Render for EmptyTooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// The lanes of `tasks` for `group_by`: the name of each lane and the rows of `tasks` in it.
/// Empty lanes are not in the result. The rows keep the order of `tasks`.
fn lanes_for(tasks: &[Task], group_by: GroupBy) -> Vec<(String, Vec<usize>)> {
    match group_by {
        GroupBy::None => Vec::new(),
        GroupBy::Priority => [Some(0u8), Some(1), Some(2), Some(3), None]
            .into_iter()
            .filter_map(|p| {
                let rows: Vec<usize> = tasks
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| t.priority.filter(|p| *p <= 3) == p)
                    .map(|(i, _)| i)
                    .collect();
                if rows.is_empty() {
                    return None;
                }
                let name = p.map_or("No priority".to_string(), |p| format!("P{p}"));
                Some((name, rows))
            })
            .collect(),
        GroupBy::Owner => {
            let rows = |owner: Option<&str>| -> Vec<usize> {
                tasks.iter().enumerate().filter(|(_, t)| t.owner.as_deref() == owner).map(|(i, _)| i).collect()
            };
            let mut lanes = Vec::new();
            let you = rows(Some(HUMAN));
            if !you.is_empty() {
                lanes.push(("You".to_string(), you));
            }
            let mut agents: Vec<&str> =
                tasks.iter().filter_map(|t| t.owner.as_deref()).filter(|owner| *owner != HUMAN).collect();
            agents.sort_unstable();
            agents.dedup();
            for agent in agents {
                lanes.push((agent.to_string(), rows(Some(agent))));
            }
            let none = rows(None);
            if !none.is_empty() {
                lanes.push(("Unassigned".to_string(), none));
            }
            lanes
        }
        GroupBy::Tag => {
            let mut tags: Vec<&str> = tasks.iter().flat_map(|t| t.tags.iter().map(String::as_str)).collect();
            tags.sort_unstable();
            tags.dedup();
            let mut lanes: Vec<(String, Vec<usize>)> = tags
                .into_iter()
                .map(|tag| {
                    let rows = tasks
                        .iter()
                        .enumerate()
                        .filter(|(_, t)| t.tags.iter().any(|x| x == tag))
                        .map(|(i, _)| i)
                        .collect();
                    (tag.to_string(), rows)
                })
                .collect();
            let none: Vec<usize> =
                tasks.iter().enumerate().filter(|(_, t)| t.tags.is_empty()).map(|(i, _)| i).collect();
            if !none.is_empty() {
                lanes.push(("No tag".to_string(), none));
            }
            lanes
        }
    }
}

#[cfg(test)]
mod tests {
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
