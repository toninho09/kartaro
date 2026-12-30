//! The filter box: the suggestions (G-35), the term chips (G-36) and the filter terms.
//! Doc: docs/search.md

use gpui::FontWeight;
use gpui::prelude::*;
use gpui::{AnyElement, Context, Focusable, Keystroke, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, IconName, Sizable, h_flex, v_flex};
use kartaro_core::journal::OrLog;
use kartaro_core::{RunState, Status};

use crate::theme;
use crate::theme::px;

use super::KartaroApp;

/// The prefixes of the filter that have suggestions.
pub(super) const SUGGESTION_PREFIXES: [&str; 11] =
    ["tag", "owner", "member", "project", "status", "priority", "is", "has", "no", "run", "sort"];

/// The autocomplete list under the filter box (G-35).
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Suggestions {
    /// The prefix before `:`, for example `tag`.
    pub(super) prefix: String,
    /// The text after `:` up to the caret.
    pub(super) typed: String,
    /// The place of the caret in the text.
    pub(super) caret: usize,
    /// The matching values, at most 8.
    pub(super) values: Vec<String>,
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
        let updated = suggestion_prefix(&text, caret).and_then(|(prefix, typed)| {
            let all = self.suggestion_values(&prefix)?;
            // The quote that opens a name with spaces is not a part of the name.
            let typed_lower = typed.trim_start_matches('"').to_ascii_lowercase();
            let values: Vec<String> =
                all.into_iter().filter(|v| v.to_ascii_lowercase().starts_with(&typed_lower)).take(8).collect();
            (!values.is_empty()).then_some(Suggestions { prefix, typed, caret, values, selected: 0 })
        });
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

    /// The values for a suggestion prefix. `None` = no suggestions for the prefix.
    pub(super) fn suggestion_values(&self, prefix: &str) -> Option<Vec<String>> {
        match prefix {
            "tag" => self.svc.tags(self.suggestion_project_id()).or_log("read.tags"),
            "owner" => self.svc.owners(self.suggestion_project_id()).or_log("read.owners"),
            "member" => Some(self.member_names()),
            "project" => {
                self.svc.list_projects().or_log("read.list_projects").map(|ps| ps.into_iter().map(|p| p.key).collect())
            }
            "status" => Some(Status::ALL.iter().map(|s| s.as_str().to_string()).collect()),
            "priority" => Some(vec!["P0".into(), "P1".into(), "P2".into(), "P3".into()]),
            "is" => Some(vec!["waiting".into(), "human".into(), "open".into(), "finished".into()]),
            "has" | "no" => {
                Some(vec!["deps".into(), "owner".into(), "priority".into(), "tags".into(), "description".into()])
            }
            "run" => Some(RunState::ALL.iter().map(|s| s.as_str().to_string()).collect()),
            "sort" if !matches!(self.scope, Some(super::Scope::Project(_))) => {
                Some(vec!["updated".into(), "created".into(), "priority".into(), "id".into()])
            }
            _ => None,
        }
    }

    /// The names of the active members of the project. With no project: of the visible projects, each name
    /// one time.
    fn member_names(&self) -> Vec<String> {
        if let Some(project) = self.project() {
            return self.team_of(&project.key).into_iter().map(|m| m.name.clone()).collect();
        }
        let teams = self.projects.iter().flat_map(|p| self.team_of(&p.key));
        let mut names: Vec<String> = teams.map(|m| m.name.clone()).collect();
        names.sort();
        names.dedup();
        names
    }

    /// The project of the tag, owner and member suggestions. `None` = all visible projects.
    pub(super) fn suggestion_project_id(&self) -> Option<i64> {
        self.project().map(|p| p.id)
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
                let selected = (s.selected + s.values.len() - 1) % s.values.len();
                self.suggestions = Some(Suggestions { selected, ..s });
                cx.notify();
                true
            }
            "down" => {
                let selected = (s.selected + 1) % s.values.len();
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
        let Some(value) = s.values.get(index).cloned() else { return };
        let (text, caret) = {
            let state = self.search.read(cx);
            (state.value().to_string(), state.cursor())
        };
        let start = caret.saturating_sub(s.typed.len());
        // The caret can move with no change of the text, for example with a click or Home.
        if caret != s.caret || text.get(start..caret) != Some(s.typed.as_str()) {
            self.suggestions = None;
            return cx.notify();
        }
        let mut end = caret;
        if let Some(ch) = text[end..].chars().next()
            && ch.is_whitespace()
        {
            end += ch.len_utf8();
        }
        let replacement = format!("{} ", term_value(&s.prefix, &value));
        self.search.update(cx, |state, cx| {
            state.set_selected_range(start..end, cx);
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
        for (i, value) in s.values.iter().enumerate() {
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
                    .child(div().flex_1().truncate().child(format!("{}:{}", s.prefix, term_value(&s.prefix, value))))
                    .on_click(cx.listener(move |this, _, window, cx| this.complete_value(i, window, cx))),
            );
        }
        list
    }

    /// The row of filter terms under the header (G-36). `None` when the filter has no terms.
    pub(super) fn render_filter_chips(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let text = self.search.read(cx).value().to_string();
        let terms = kartaro_core::filter::groups(&text);
        if terms.is_empty()
            || matches!(self.scope, Some(super::Scope::Overview | super::Scope::Agents | super::Scope::Guide))
        {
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

/// Adds `term` to the filter text, or removes it when it is already a term (G-33).
pub(super) fn toggle_filter_term(filter: &str, term: &str) -> String {
    let mut terms = kartaro_core::filter::groups(filter);
    if terms.iter().any(|t| t == term) {
        terms.retain(|t| t != term);
    } else {
        terms.push(term.to_string());
    }
    terms.join(" ")
}

/// The prefix and the typed text when the caret is right after `prefix:` (G-35).
pub(super) fn suggestion_prefix(text: &str, caret: usize) -> Option<(String, String)> {
    let before = text.get(..caret)?;
    let token = before.rsplit(char::is_whitespace).next().unwrap_or("");
    let (prefix, typed) = token.split_once(':')?;
    if !SUGGESTION_PREFIXES.contains(&prefix) {
        return None;
    }
    Some((prefix.to_string(), typed.to_string()))
}

/// The value as the term has it: a member name with a space has quotes.
pub(super) fn term_value(prefix: &str, value: &str) -> String {
    if prefix == "member" { kartaro_core::filter::member_value(value) } else { value.to_string() }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggestion_prefix_at_the_caret() {
        assert_eq!(suggestion_prefix("tag:ap", 6), Some(("tag".into(), "ap".into())));
        assert_eq!(suggestion_prefix("tag:x status:", 13), Some(("status".into(), String::new())));
        assert_eq!(suggestion_prefix("foo ba", 6), None);
        assert_eq!(suggestion_prefix("title:foo", 9), None);
        assert_eq!(suggestion_prefix("tag:ap status:todo", 6), Some(("tag".into(), "ap".into())));
        assert_eq!(suggestion_prefix("tag:ap status:todo", 8), None);
        assert_eq!(suggestion_prefix("", 0), None);
        assert_eq!(suggestion_prefix("tag:ap", 999), None);
        assert_eq!(suggestion_prefix("tag:ap", 2), None);
    }

    #[test]
    fn a_member_name_with_a_space_has_quotes() {
        assert_eq!(term_value("member", "Ana Maria"), r#""Ana Maria""#);
        assert_eq!(term_value("member", "Ana"), "Ana");
        assert_eq!(term_value("tag", "needs review"), "needs review");
        // The completed term is one term, and the parser reads it.
        let term = format!("member:{}", term_value("member", "Ana Maria"));
        assert_eq!(kartaro_core::filter::terms(&format!("{term} ")), [term]);
        assert_eq!(suggestion_prefix(r#"member:"An"#, 10), Some(("member".into(), r#""An"#.into())));
    }

    #[test]
    fn toggles_filter_terms() {
        assert_eq!(toggle_filter_term("", "tag:ui"), "tag:ui");
        assert_eq!(toggle_filter_term("status:todo", "tag:ui"), "status:todo tag:ui");
        assert_eq!(toggle_filter_term("tag:ui status:todo", "tag:ui"), "status:todo");
        assert_eq!(toggle_filter_term("status:todo tag:ui owner:me", "tag:ui"), "status:todo owner:me");
        assert_eq!(toggle_filter_term("  status:todo   priority:P1 ", "priority:P1"), "status:todo");
        assert_eq!(toggle_filter_term("tag:ui-extra", "tag:ui"), "tag:ui-extra tag:ui");
        // A term in an `OR` group stays, and the new term is a group of its own.
        assert_eq!(toggle_filter_term("tag:ui OR tag:x", "tag:ui"), "tag:ui OR tag:x tag:ui");
        assert_eq!(toggle_filter_term("tag:ui OR tag:x tag:ui", "tag:ui"), "tag:ui OR tag:x");
    }
}
