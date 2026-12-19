//! The board: seven columns of cards, drag and drop, the "new card" input and the empty state.

use std::ops::Range;

use gpui::FontWeight;
use gpui::prelude::*;
use gpui::{ClickEvent, Context, SharedString, Window, div, px, uniform_list};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex};
use kartaro_core::{Status, Task, age, now};

use super::palette::Cmd;
use super::{Help, KartaroApp, Left, MoveCard, MyTasks, NewCard, OpenDetail, Right, Search, SelectCard, Undo, dot};
use crate::theme;

/// The height of one card row, with the gap below the card. `uniform_list` needs a fixed height.
const CARD_H: f32 = 86.;
const CARD_GAP: f32 = 6.;
const COLUMN_MIN_W: f32 = 250.;
/// The number of tags a card shows.
const CARD_TAGS: usize = 3;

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
        div()
            .w(px(240.))
            .px_3()
            .py_2()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().drag_border)
            .bg(cx.theme().popover)
            .shadow_lg()
            .text_sm()
            .opacity(0.95)
            .child(self.0.clone())
    }
}

impl KartaroApp {
    pub(super) fn render_board(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let empty = self.projects.is_empty();
        let columns: Vec<_> =
            if empty { Vec::new() } else { (0..Status::ALL.len()).map(|c| self.render_column(c, cx)).collect() };
        h_flex()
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
            .on_action(cx.listener(|this, _: &Left, w, cx| this.on_side(-1, w, cx)))
            .on_action(cx.listener(|this, _: &Right, w, cx| this.on_side(1, w, cx)))
            .on_action(cx.listener(|this, _: &NewCard, w, cx| this.run_cmd(Cmd::NewCard, w, cx)))
            .on_action(cx.listener(|this, _: &Search, w, cx| this.search.update(cx, |s, cx| s.focus(w, cx))))
            .on_action(cx.listener(|this, _: &MoveCard, w, cx| this.open_palette("move ", w, cx)))
            .on_action(cx.listener(|this, _: &OpenDetail, w, cx| this.open_task(w, cx)))
            .on_action(cx.listener(|this, _: &super::Inbox, w, cx| this.run_cmd(Cmd::Inbox, w, cx)))
            .on_action(cx.listener(|this, _: &MyTasks, w, cx| this.run_cmd(Cmd::MyTasks, w, cx)))
            .on_action(cx.listener(|this, _: &Help, w, cx| this.open_help(w, cx)))
            .on_action(cx.listener(|this, _: &Undo, w, cx| this.undo(w, cx)))
            .on_action(cx.listener(|this, _: &SelectCard, w, cx| {
                this.board_focus.focus(w, cx);
                this.toggle_focused_select(cx);
            }))
            .when(empty, |d| d.child(self.render_empty(cx)))
            .children(columns)
    }

    fn render_empty(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_3()
            .child(
                div()
                    .size(px(48.))
                    .rounded(theme.radius_lg)
                    .bg(theme.muted)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(gpui_kit_assets::IconName::Kanban).large().text_color(theme.muted_foreground)),
            )
            .child(div().text_base().font_weight(FontWeight::MEDIUM).child("No projects yet"))
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child("Create a project, then link it to a git repository."),
            )
            .child(
                Button::new("empty-new-project")
                    .icon(IconName::Plus)
                    .label("New project")
                    .primary()
                    .on_click(cx.listener(|this, _, window, cx| this.show_project_form(window, cx))),
            )
    }

    fn render_column(&self, col: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let status = Status::ALL[col];
        let count = self.columns[col].len();
        let can_add = self.project().is_some();
        let theme = cx.theme();
        let header = h_flex()
            .h(px(32.))
            .px_2()
            .gap_2()
            .text_sm()
            .child(dot(theme::status_color(status, cx), 9.))
            .child(div().font_weight(FontWeight::MEDIUM).child(status.label()))
            .child(div().text_color(theme.muted_foreground).child(count.to_string()))
            .child(div().flex_1())
            .when(can_add, |d| {
                d.child(
                    Button::new(("add", col))
                        .icon(IconName::Plus)
                        .ghost()
                        .xsmall()
                        .tooltip(format!("New card in {}", status.label()))
                        .on_click(cx.listener(move |this, _, window, cx| this.open_new_card(status, window, cx))),
                )
            });
        v_flex()
            .id(("column", col))
            .flex_1()
            .min_w(px(COLUMN_MIN_W))
            .h_full()
            .min_h_0()
            .p_1()
            .gap_1()
            .rounded(cx.theme().radius_lg)
            .bg(cx.theme().muted.opacity(0.6))
            .drag_over::<DraggedCard>(|s, _, _, cx| s.bg(cx.theme().drop_target))
            .on_drop(
                cx.listener(move |this, d: &DraggedCard, _, cx| {
                    this.drop_cards(&d.reference, d.group, status, None, cx)
                }),
            )
            .child(header)
            .child(
                uniform_list(
                    ("cards", col),
                    count,
                    cx.processor(move |this, range, _, cx| this.render_cards(col, range, cx)),
                )
                .track_scroll(&self.scrolls[col])
                .flex_1()
                .min_h_0(),
            )
    }

    fn render_cards(
        &mut self,
        col: usize,
        range: Range<usize>,
        cx: &mut Context<Self>,
    ) -> Vec<impl IntoElement + use<>> {
        let (sel_col, sel_row) = self.cursor;
        range
            .filter_map(|row| self.columns[col].get(row).map(|t| (row, t)))
            .map(|(row, t)| {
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
                div()
                    .id(("card", t.id as u64))
                    .h(px(CARD_H))
                    .pb(px(CARD_GAP))
                    .child(card(t, selected, in_selection, cx))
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
            })
            .collect()
    }
}

/// One card: ID and priority, the title, then tags and the owner.
fn card(t: &Task, selected: bool, in_selection: bool, cx: &Context<KartaroApp>) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let mut meta = h_flex().gap_1().min_w_0().overflow_hidden();
    if t.human {
        meta = meta.child(pill("human".into(), cx));
    }
    for tag in t.tags.iter().take(CARD_TAGS) {
        meta = meta.child(pill(tag.clone().into(), cx));
    }
    let owner = t.owner.clone().map(|o| {
        let icon = if o == "human" { IconName::User } else { IconName::Bot };
        h_flex()
            .flex_none()
            .gap_1()
            .text_xs()
            .text_color(muted)
            .child(Icon::new(icon).xsmall())
            .child(div().max_w(px(90.)).truncate().child(o))
    });
    let priority = t.priority.map(|p| {
        div()
            .flex_none()
            .text_xs()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme::priority_color(Some(p), cx))
            .child(format!("P{p}"))
    });
    let awaiting = t.status == Status::AwaitingHuman;
    let in_column = div().flex_none().text_xs().text_color(muted).child(age(t.status_at, now()));
    let steps = (!t.steps.is_empty()).then(|| {
        let done = t.steps.iter().filter(|s| s.done).count();
        h_flex()
            .flex_none()
            .gap_1()
            .items_center()
            .text_xs()
            .text_color(muted)
            .child(Icon::new(gpui_kit_assets::IconName::ListChecks).xsmall())
            .child(div().child(format!("{done}/{}", t.steps.len())))
    });

    h_flex()
        .size_full()
        .rounded(theme.radius)
        .border_1()
        .border_color(if selected {
            theme.ring
        } else if in_selection {
            crate::theme::hex(crate::theme::ACCENT)
        } else {
            theme.border
        })
        .bg(if in_selection { theme.accent } else { theme.popover })
        .hover(|d| d.bg(theme.accent))
        .cursor_pointer()
        .overflow_hidden()
        .when(t.waiting, |d| d.opacity(0.55))
        .when(awaiting, |d| d.child(div().w(px(3.)).h_full().flex_none().bg(theme::question_color())))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .px_3()
                .py_2()
                .gap_1()
                .child(
                    h_flex()
                        .gap_2()
                        .text_xs()
                        .text_color(muted)
                        .when(in_selection, |d| {
                            d.child(
                                Icon::new(IconName::Check).xsmall().text_color(crate::theme::hex(crate::theme::ACCENT)),
                            )
                        })
                        .when(t.waiting, |d| d.child(Icon::new(gpui_kit_assets::IconName::Link).xsmall()))
                        .child(div().flex_1().truncate().child(t.reference.clone()))
                        .children(priority),
                )
                .child(div().text_sm().font_weight(FontWeight::MEDIUM).truncate().child(t.title.clone()))
                .child(
                    h_flex()
                        .gap_2()
                        .child(div().flex_1().min_w_0().child(meta))
                        .children(steps)
                        .child(in_column)
                        .children(owner),
                ),
        )
}

/// A small rounded label, for tags.
fn pill(text: SharedString, cx: &Context<KartaroApp>) -> impl IntoElement + use<> {
    div()
        .flex_none()
        .px_1p5()
        .rounded(px(4.))
        .border_1()
        .border_color(cx.theme().border)
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text)
}
