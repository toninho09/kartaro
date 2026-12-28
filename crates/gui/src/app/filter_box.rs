//! The filter box: the suggestions (G-35), the term chips (G-36) and the filter terms.

use gpui::FontWeight;
use gpui::prelude::*;
use gpui::{AnyElement, Context, Focusable, Keystroke, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, IconName, Sizable, h_flex, v_flex};
use kartaro_app::filter::{self, Source, term_value, toggle_filter_term};

use crate::theme;
use crate::theme::px;

use super::KartaroApp;

/// The autocomplete list under the filter box (G-35).
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Suggestions {
    pub(super) list: filter::Suggestions,
    /// The highlighted value.
    pub(super) selected: usize,
}

impl KartaroApp {
    /// Adds `term` to the filter box, or removes it when it is already there, and reloads the board (G-33).
    pub(super) fn filter_by_term(&mut self, term: &str, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.search.read(cx).value().to_string();
        let next = toggle_filter_term(&current, term);
        if next == current {
            return;
        }
        self.search.update(cx, |s, cx| s.set_value(next, window, cx));
        self.reload(cx);
    }

    /// Writes the filter text that the menu "Member" made, and reloads the board (G-189).
    pub(super) fn set_filter(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |s, cx| s.set_value(text, window, cx));
        self.suggestions = None;
        self.reload(cx);
        cx.notify();
    }

    /// Recomputes the filter suggestions for the text and the caret (G-35).
    pub(super) fn update_suggestions(&mut self, cx: &mut Context<Self>) {
        let (text, caret) = {
            let state = self.search.read(cx);
            (state.value().to_string(), state.cursor())
        };
        let source = Source {
            svc: &self.svc,
            projects: &self.projects,
            members: &self.members,
            project: self.project(),
            board: matches!(self.scope, Some(super::Scope::Project(_))),
        };
        let updated = source.suggestions(&text, caret).map(|list| Suggestions { list, selected: 0 });
        if self.suggestions != updated {
            self.suggestions = updated;
            cx.notify();
        }
    }

    pub(super) fn clear_suggestions(&mut self, cx: &mut Context<Self>) {
        if self.suggestions.take().is_some() {
            cx.notify();
        }
    }

    /// Handles a key of the suggestion list. Returns `true` when the key is used here.
    pub(super) fn on_autocomplete_key(
        &mut self,
        key: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.search.read(cx).focus_handle(cx).is_focused(window) {
            return false;
        }
        let Some(s) = self.suggestions.clone() else {
            return false;
        };
        match key {
            "up" => {
                let selected = (s.selected + s.list.values.len() - 1) % s.list.values.len();
                self.suggestions = Some(Suggestions { selected, ..s });
                cx.notify();
                true
            }
            "down" => {
                let selected = (s.selected + 1) % s.list.values.len();
                self.suggestions = Some(Suggestions { selected, ..s });
                cx.notify();
                true
            }
            "tab" | "enter" => {
                self.complete_value(s.selected, window, cx);
                true
            }
            "escape" => {
                self.suggestions = None;
                cx.notify();
                true
            }
            "move" => {
                self.suggestions = None;
                cx.notify();
                false
            }
            _ => false,
        }
    }

    /// Replaces the typed part of the filter term with the value `index` and a space.
    pub(super) fn complete_value(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.suggestions.clone() else { return };
        let Some(value) = s.list.values.get(index) else { return };
        let (text, caret) = {
            let state = self.search.read(cx);
            (state.value().to_string(), state.cursor())
        };
        let Some(range) = s.list.range(&text, caret) else {
            self.suggestions = None;
            return cx.notify();
        };
        let replacement = s.list.replacement(value);
        self.search.update(cx, |state, cx| {
            state.set_selected_range(range, cx);
            state.replace(replacement, window, cx);
        });
        self.suggestions = None;
        self.reload(cx);
        cx.notify();
    }

    pub(super) fn render_suggestions(
        &self,
        s: &Suggestions,
        top: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let mut list = v_flex()
            .absolute()
            .top(px(top))
            .left_0()
            .right_0()
            .p_1()
            .gap_1()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .shadow(theme::lifted_shadow(cx));
        for (i, value) in s.list.values.iter().enumerate() {
            let active = i == s.selected;
            list = list.child(
                h_flex()
                    .id(("suggestion", i))
                    .h(px(28.))
                    .px_2()
                    .rounded(theme.radius)
                    .text_sm()
                    .cursor_pointer()
                    .when(active, |d| d.bg(theme.accent))
                    .hover(|d| d.bg(theme.accent))
                    .child(div().flex_1().truncate().child(format!(
                        "{}:{}",
                        s.list.prefix,
                        term_value(&s.list.prefix, value)
                    )))
                    .on_click(cx.listener(move |this, _, window, cx| this.complete_value(i, window, cx))),
            );
        }
        list
    }

    /// The row of filter terms under the header (G-36). `None` when the filter has no terms.
    pub(super) fn render_filter_chips(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let text = self.search.read(cx).value().to_string();
        let terms = kartaro_core::filter::groups(&text);
        if terms.is_empty() || matches!(self.scope, Some(super::Scope::Agents | super::Scope::Guide)) {
            return None;
        }
        let theme = cx.theme();
        let mut row = h_flex()
            .w_full()
            .justify_end()
            .items_center()
            .flex_wrap()
            .gap_1()
            .px(px(12.))
            .pb(px(6.))
            .child(div().text_xs().text_color(theme.muted_foreground).child("Filter:"));
        let accent = theme::hex(theme::ACCENT);
        for (i, term) in terms.into_iter().enumerate() {
            row = row.child(
                h_flex()
                    .gap_0p5()
                    .items_center()
                    .pl_2()
                    .pr_0p5()
                    .rounded_full()
                    .bg(accent.opacity(0.12))
                    .border_1()
                    .border_color(accent.opacity(0.3))
                    .text_xs()
                    .child(div().font_weight(FontWeight::MEDIUM).text_color(theme.foreground).child(term))
                    .child(
                        Button::new(("remove-term", i))
                            .icon(IconName::Close)
                            .ghost()
                            .xsmall()
                            .tooltip("Remove this term")
                            .on_click(cx.listener(move |this, _, window, cx| this.remove_filter_term(i, window, cx))),
                    ),
            );
        }
        Some(row.into_any_element())
    }

    pub(super) fn remove_filter_term(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.search.read(cx).value().to_string();
        let mut terms = kartaro_core::filter::groups(&text);
        if index >= terms.len() {
            return;
        }
        terms.remove(index);
        let next = terms.join(" ");
        self.search.update(cx, |s, cx| s.set_value(next, window, cx));
        self.update_suggestions(cx);
        self.reload(cx);
        cx.notify();
    }

    /// Clears the search box and shows the full board again (G-36).
    pub(super) fn clear_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |s, cx| s.set_value("", window, cx));
        self.suggestions = None;
        self.reload(cx);
        cx.notify();
    }
}

/// The key of the suggestion list, when it has no modifier (G-35).
pub(super) fn autocomplete_key(keystroke: &Keystroke) -> Option<&'static str> {
    let m = &keystroke.modifiers;
    if m.control || m.alt || m.platform || m.function {
        return None;
    }
    match keystroke.key.as_str() {
        "up" if !m.shift => Some("up"),
        "down" if !m.shift => Some("down"),
        "tab" if !m.shift => Some("tab"),
        "enter" if !m.shift => Some("enter"),
        "escape" => Some("escape"),
        "left" | "right" => Some("move"),
        _ => None,
    }
}
