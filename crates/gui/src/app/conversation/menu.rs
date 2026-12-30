//! The menu above the message field (P-126), for the commands and for `@`. `gpui-component` has no completion for a `Textarea`, so the
//! menu takes its keys before the field does.
//! Doc: docs/gui/agents/conversations.md

use gpui::prelude::*;
use gpui::{AnyElement, Context, ScrollHandle, Window, div};
use gpui_component::input::{Enter, Escape, IndentInline, MoveDown, MoveUp};
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex};

use super::Conversation;
use super::events::Command;
use super::mentions::insert;
use crate::theme::px;

/// One row of the menu.
pub(super) struct MenuItem {
    /// Only the rows of `@` have one.
    pub icon: Option<IconName>,
    /// The name. A choice of a command puts it in the field.
    pub label: String,
    pub detail: String,
}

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

/// The first word of `text` without its `/`, when the message is a command and the cursor is in that word.
pub(super) fn command_word(text: &str, cursor: usize) -> Option<&str> {
    let rest = text.strip_prefix('/')?;
    let word = &rest[..rest.find(char::is_whitespace).unwrap_or(rest.len())];
    (cursor <= word.len() + 1).then_some(word)
}

/// The commands for `word`, with no difference of case: first the names that start with it, then the
/// names that contain it.
fn matches(commands: &[Command], word: &str) -> Vec<MenuItem> {
    let word = word.to_lowercase();
    let mut found: Vec<(bool, &Command)> = commands
        .iter()
        .filter_map(|c| {
            let name = c.name.to_lowercase();
            name.contains(&word).then(|| (!name.starts_with(&word), c))
        })
        .collect();
    // The sort keeps the order of the agent in each part.
    found.sort_by_key(|(inside, _)| *inside);
    let item = |c: &Command| MenuItem {
        icon: None,
        label: format!("/{}", c.name),
        detail: c.description.split_whitespace().collect::<Vec<_>>().join(" "),
    };
    found.into_iter().map(|(_, c)| item(c)).collect()
}

impl Conversation {
    /// The rows of the menu. Empty = the menu is closed, and the keys work as usual.
    fn menu_items(&self, cx: &gpui::App) -> Vec<MenuItem> {
        let Some(input) = self.input.as_ref().filter(|_| !self.menu.closed).map(|i| i.read(cx)) else {
            return Vec::new();
        };
        let text = input.value();
        match command_word(&text, input.cursor()) {
            Some(word) => matches(&self.log.commands, word),
            None => self.mention_items(cx),
        }
    }

    /// Puts the row `ix` in the field, in the place of the first word or of the word with `@`. It does not
    /// send the message.
    fn choose(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.menu_items(cx).into_iter().nth(ix) else { return };
        let Some(input) = self.input.clone() else { return };
        let mention = self.mention(cx);
        input.update(cx, |input, cx| {
            let text = input.value();
            let (new, end) = if let Some(word) = mention {
                insert(&text, word.range, &item.detail)
            } else {
                // At most one space goes away: the new lines after the word stay.
                let rest = text.find(char::is_whitespace).map_or("", |at| &text[at..]);
                let rest = rest.strip_prefix(' ').unwrap_or(rest);
                let start = format!("{} ", item.label);
                (format!("{start}{rest}"), start.len())
            };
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
            h_flex()
                .id(("talk-menu-row", ix))
                .flex_none()
                .gap_3()
                .px_2()
                .py_1()
                .text_sm()
                .cursor_pointer()
                .when(ix == selected, |d| d.bg(active))
                .children(item.icon.map(|icon| Icon::new(icon).small().text_color(muted)))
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
