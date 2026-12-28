//! The menu above the message field (P-126), for the commands and for `@`. `gpui-component` has no completion for a `Textarea`, so the
//! menu takes its keys before the field does.

use gpui::prelude::*;
use gpui::{AnyElement, Context, ScrollHandle, Window, div};
use gpui_component::input::{Enter, Escape, IndentInline, MoveDown, MoveUp};
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex};

use super::Conversation;
use crate::theme::px;
use kartaro_app::completion::{self, Item, Kind};

#[derive(Default)]
pub(super) struct Menu {
    selected: usize,
    /// The human closed the menu. It stays closed until the text changes.
    closed: bool,
    scroll: ScrollHandle,
}

impl Menu {
    /// The human closed the menu.
    pub fn closed(&self) -> bool {
        self.closed
    }

    /// A new text opens the menu again, at its first row.
    pub fn text_changed(&mut self) {
        (self.selected, self.closed) = (0, false);
        self.scroll.scroll_to_item(0);
    }
}

impl Conversation {
    /// The rows of the menu. Empty = the menu is closed, and the keys work as usual.
    fn menu_items(&self, cx: &gpui::App) -> Vec<Item> {
        let Some(input) = self.input.as_ref().filter(|_| !self.menu.closed).map(|i| i.read(cx)) else {
            return Vec::new();
        };
        let text = input.value();
        match completion::command_word(&text, input.cursor()) {
            Some(word) => completion::commands(&self.log.commands, word),
            None => self.mention_items(cx),
        }
    }

    /// Puts the row `ix` in the field, in the place of the first word or of the word with `@`. It does not
    /// send the message.
    fn choose(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.menu_items(cx).into_iter().nth(ix) else { return };
        let Some(input) = self.input.clone() else { return };
        input.update(cx, |input, cx| {
            let (new, end) = completion::choose(&input.value(), input.cursor(), &item);
            input.replace_all(new, window, cx);
            input.set_selected_range(end..end, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    fn move_in_menu(&mut self, down: bool, cx: &mut Context<Self>) {
        let count = self.menu_items(cx).len();
        if count == 0 {
            return;
        }
        let at = self.menu.selected.min(count - 1);
        self.menu.selected = if down { (at + 1) % count } else { (at + count - 1) % count };
        self.menu.scroll.scroll_to_item(self.menu.selected);
        cx.stop_propagation();
        cx.notify();
    }

    fn choose_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.menu_items(cx).len();
        if count == 0 {
            return;
        }
        // The field does not get the key, so Enter does not send the message.
        cx.stop_propagation();
        self.choose(self.menu.selected.min(count - 1), window, cx);
    }

    /// The menu and `field` below it. The keys of the open menu do not go to the field.
    pub(super) fn with_menu(&self, field: impl IntoElement, cx: &mut Context<Self>) -> AnyElement {
        let items = self.menu_items(cx);
        let selected = self.menu.selected.min(items.len().saturating_sub(1));
        let (muted, active) = (cx.theme().muted_foreground, cx.theme().primary.opacity(0.14));
        let (border, background, radius) = (cx.theme().border, cx.theme().popover, cx.theme().radius);
        let rows = items.into_iter().enumerate().map(|(ix, item)| {
            let icon = match item.kind {
                Kind::Command => None,
                Kind::Folder => Some(IconName::Folder),
                Kind::File => Some(IconName::File),
            };
            h_flex()
                .id(("talk-menu-row", ix))
                .flex_none()
                .gap_3()
                .px_2()
                .py_1()
                .text_sm()
                .cursor_pointer()
                .when(ix == selected, |d| d.bg(active))
                .children(icon.map(|icon| Icon::new(icon).small().text_color(muted)))
                .child(div().flex_none().child(item.label))
                .child(div().flex_1().min_w_0().truncate().text_color(muted).child(item.detail))
                .on_click(cx.listener(move |this, _, window, cx| this.choose(ix, window, cx)))
        });
        let rows: Vec<_> = rows.collect();
        let menu = (!rows.is_empty()).then(|| {
            v_flex()
                .id("talk-menu")
                .max_h(px(240.))
                .overflow_y_scroll()
                .track_scroll(&self.menu.scroll)
                .border_1()
                .border_color(border)
                .rounded(radius)
                .bg(background)
                .children(rows)
        });
        v_flex()
            .gap_1p5()
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| this.move_in_menu(false, cx)))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| this.move_in_menu(true, cx)))
            .capture_action(cx.listener(|this, key: &Enter, window, cx| {
                if !key.shift && !key.secondary {
                    this.choose_selected(window, cx);
                }
            }))
            .capture_action(cx.listener(|this, _: &IndentInline, window, cx| this.choose_selected(window, cx)))
            .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                if !this.menu_items(cx).is_empty() {
                    this.leave_quotes(window, cx);
                    this.menu.closed = true;
                    this.sync_mentions(cx);
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .children(menu)
            .child(field)
            .into_any_element()
    }
}

#[cfg(test)]
pub(super) mod tests;
