//! The multi-select: marks, the selection bar in the header and the batch actions.

use gpui::FontWeight;
use gpui::prelude::*;
use gpui::{AnyElement, Context, SharedString, Window, div};
use gpui_component::WindowExt;
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::Input;
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex};
use kartaro_core::{Status, TaskUpdate};

use super::KartaroApp;
use super::dialogs::DialogSpec;

const TAG_W: f32 = 400.;

impl KartaroApp {
    /// `true` when the card with the row ID `id` is in the batch selection.
    pub(super) fn is_selected(&self, id: i64) -> bool {
        self.selection.contains(&id)
    }

    /// Clears the batch selection.
    pub(super) fn clear_selection(&mut self, cx: &mut Context<Self>) {
        if self.selection.is_empty() {
            return;
        }
        self.selection.clear();
        self.confirm_delete_selection = false;
        cx.notify();
    }

    /// Toggles the card with the row ID `id` in the batch selection.
    pub(super) fn toggle_select(&mut self, id: i64, cx: &mut Context<Self>) {
        if let Some(pos) = self.selection.iter().position(|x| *x == id) {
            self.selection.remove(pos);
        } else {
            self.selection.push(id);
        }
        self.confirm_delete_selection = false;
        cx.notify();
    }

    /// Toggles the selected card of the cursor.
    pub(super) fn toggle_focused_select(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.selected().map(|t| t.id) {
            self.toggle_select(id, cx);
        }
    }

    /// Selects the cards of column `col` from row `anchor` to row `row`, inclusive.
    pub(super) fn select_range(&mut self, col: usize, anchor: usize, row: usize, cx: &mut Context<Self>) {
        let Some(last) = self.columns[col].len().checked_sub(1) else { return };
        let (lo, hi) = (anchor.min(row).min(last), anchor.max(row).min(last));
        self.selection = self.columns[col][lo..=hi].iter().map(|t| t.id).collect();
        self.confirm_delete_selection = false;
        cx.notify();
    }

    /// The visible selected cards, in board order.
    fn selected_references(&self) -> Vec<String> {
        Status::ALL
            .iter()
            .flat_map(|s| self.columns[s.index()].iter())
            .filter(|t| self.selection.contains(&t.id))
            .map(|t| t.reference.clone())
            .collect()
    }

    /// Handles the drop of a card: the batch when the card is in the selection, else the card.
    pub(super) fn drop_cards(
        &mut self,
        reference: &str,
        group: bool,
        status: Status,
        before: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        if group && self.selection.len() > 1 {
            self.move_selected(status, before, cx);
            self.selection.clear();
            self.confirm_delete_selection = false;
            cx.notify();
        } else {
            self.clear_selection(cx);
            self.move_task(reference, status, before, cx);
        }
    }

    /// Moves the selected cards as one block to `status`, before row `before` (or to the end).
    fn move_selected(&mut self, status: Status, before: Option<usize>, cx: &mut Context<Self>) {
        let ids = self.selection.clone();
        let moving = self.selected_references();
        let n = moving.len();
        if n == 0 {
            return;
        }
        let col = status.index();
        let mut anchors = std::collections::HashMap::new();
        if let Some(row) = before {
            for task in self.columns[col].iter().skip(row).filter(|t| !ids.contains(&t.id)) {
                anchors.entry(task.project_id).or_insert_with(|| task.reference.clone());
            }
        }
        let from_review = self.columns[Status::Review.index()].iter().any(|t| ids.contains(&t.id));
        let first = moving[0].clone();
        self.batch(cx, |this, cx| {
            for reference in &moving {
                let target = this.svc.task(reference).ok().and_then(|task| anchors.get(&task.project_id));
                this.move_task_record(reference, status, cx, |svc| {
                    svc.place_task(reference, status, target.map(String::as_str))
                });
            }
        });
        // The columns were not new during the batch, so the test of the celebration runs now.
        if from_review && status != Status::Review && self.columns[Status::Review.index()].is_empty() {
            self.celebrate(cx);
        }
        if let Some(row) = self.columns[col].iter().position(|t| t.reference == first) {
            self.cursor = (col, row);
        }
    }

    /// Moves the selected cards to the end of the column of `status`.
    fn move_selected_to(&mut self, status: Status, cx: &mut Context<Self>) {
        self.move_selected(status, None, cx);
        self.selection.clear();
        self.confirm_delete_selection = false;
        cx.notify();
    }

    /// Sets or clears the priority of all selected cards.
    fn set_selected_priority(&mut self, priority: Option<u8>, cx: &mut Context<Self>) {
        self.batch(cx, |this, cx| {
            for reference in this.selected_references() {
                let up = TaskUpdate { priority: Some(priority), ..Default::default() };
                this.update_human(&reference, up, cx);
            }
        });
    }

    /// The first click asks for a second click. The second click deletes the selected cards.
    pub(super) fn batch_delete_clicked(&mut self, cx: &mut Context<Self>) {
        if self.selection.is_empty() {
            return;
        }
        if !self.confirm_delete_selection {
            self.confirm_delete_selection = true;
            return cx.notify();
        }
        self.confirm_delete_selection = false;
        self.batch(cx, |this, cx| {
            for reference in this.selected_references() {
                this.write(cx, |svc| svc.delete_task(&kartaro_core::Actor::Human, &reference));
            }
        });
        self.selection.clear();
        cx.notify();
    }

    /// Opens the dialog that adds or removes one tag on the selected cards.
    pub(super) fn open_tag_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.prepare_dialog(super::dialogs::PendingDiscard::OpenDialog(Self::open_tag_dialog), window, cx) {
            return;
        }
        self.selection_tag_input.update(cx, |s, cx| s.set_value("", window, cx));
        let spec = DialogSpec {
            width: TAG_W,
            title: |app, _, _| {
                div().child(SharedString::from(format!("Tag {} selected", app.selection.len()))).into_any_element()
            },
            body: |app, _, cx| app.render_tag_dialog(cx),
            footer: Some(|app, _, cx| app.render_tag_dialog_footer(cx)),
        };
        self.open_dialog(spec, window, cx);
        self.selection_tag_input.update(cx, |s, cx| s.focus(window, cx));
    }

    fn render_tag_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .gap_3()
            .child(div().text_sm().font_weight(FontWeight::MEDIUM).child("Tag"))
            .child(Input::new(&self.selection_tag_input))
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("Add the tag to or remove the tag from all selected cards."),
            )
            .into_any_element()
    }

    fn render_tag_dialog_footer(&self, cx: &mut Context<Self>) -> AnyElement {
        h_flex()
            .justify_end()
            .gap_2()
            .child(Button::new("selection-tag-remove").label("Remove tag").outline().small().on_click(cx.listener(
                |this, _, window, cx| {
                    if this.apply_selection_tag(false, cx) {
                        window.close_dialog(cx);
                    }
                },
            )))
            .child(Button::new("selection-tag-add").label("Add tag").primary().small().on_click(cx.listener(
                |this, _, window, cx| {
                    if this.apply_selection_tag(true, cx) {
                        window.close_dialog(cx);
                    }
                },
            )))
            .into_any_element()
    }

    /// Adds or removes one tag on the selected cards. Returns `false` on a bad tag.
    fn apply_selection_tag(&mut self, add: bool, cx: &mut Context<Self>) -> bool {
        let tag = self.selection_tag_input.read(cx).value().trim().trim_start_matches('#').to_lowercase();
        if tag.is_empty() || tag.contains([' ', ',']) {
            self.error("Enter one tag, without spaces", cx);
            return false;
        }
        self.batch(cx, |this, cx| {
            for reference in this.selected_references() {
                let Ok(task) = this.svc.task(&reference) else { continue };
                let mut tags = task.tags.clone();
                if add {
                    if tags.contains(&tag) {
                        continue;
                    }
                    tags.push(tag.clone());
                } else {
                    let before = tags.len();
                    tags.retain(|t| *t != tag);
                    if tags.len() == before {
                        continue;
                    }
                }
                let up = TaskUpdate { tags: Some(tags), ..Default::default() };
                this.update_human(&reference, up, cx);
            }
        });
        true
    }

    /// The selection bar of the header: count, Move to, Tag, Priority, Delete and Clear.
    pub(super) fn render_selection_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let n = self.selection.len();
        let delete_label =
            if self.confirm_delete_selection { format!("Click again to delete {n}") } else { "Delete".to_string() };
        h_flex()
            .gap_2()
            .items_center()
            .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(format!("{n} selected")))
            .child(move_menu(cx))
            .child(
                Button::new("selection-tag")
                    .icon(gpui_kit_assets::IconName::Tag)
                    .label("Tag")
                    .outline()
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| this.open_tag_dialog(window, cx))),
            )
            .child(priority_menu(cx))
            .child(
                Button::new("selection-delete")
                    .label(delete_label)
                    .danger()
                    .when(!self.confirm_delete_selection, |b| b.ghost())
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| this.batch_delete_clicked(cx))),
            )
            .child(
                Button::new("selection-clear")
                    .icon(IconName::Close)
                    .ghost()
                    .xsmall()
                    .tooltip("Clear selection (Esc)")
                    .on_click(cx.listener(|this, _, _, cx| this.clear_selection(cx))),
            )
            .into_any_element()
    }
}

/// The "Move to" menu of the selection bar.
fn move_menu(cx: &mut Context<KartaroApp>) -> AnyElement {
    let weak = cx.entity().downgrade();
    Button::new("selection-move")
        .child(h_flex().gap_1().child("Move to").child(Icon::new(IconName::ChevronDown).xsmall()))
        .outline()
        .small()
        .dropdown_menu(move |mut menu, _, _| {
            for s in Status::ALL {
                let weak = weak.clone();
                menu = menu.item(PopupMenuItem::new(s.label()).on_click(move |_, _, cx| {
                    let _ = weak.update(cx, |this, cx| this.move_selected_to(s, cx));
                }));
            }
            menu
        })
        .into_any_element()
}

/// The "Priority" menu of the selection bar: None or P0–P3.
fn priority_menu(cx: &mut Context<KartaroApp>) -> AnyElement {
    let weak = cx.entity().downgrade();
    Button::new("selection-priority")
        .child(h_flex().gap_1().child("Priority").child(Icon::new(IconName::ChevronDown).xsmall()))
        .outline()
        .small()
        .dropdown_menu(move |mut menu, _, _| {
            for p in [None, Some(0u8), Some(1), Some(2), Some(3)] {
                let weak = weak.clone();
                let text = p.map_or("None".to_string(), |p| format!("P{p}"));
                menu = menu.item(PopupMenuItem::new(text).on_click(move |_, _, cx| {
                    let _ = weak.update(cx, |this, cx| this.set_selected_priority(p, cx));
                }));
            }
            menu
        })
        .into_any_element()
}
