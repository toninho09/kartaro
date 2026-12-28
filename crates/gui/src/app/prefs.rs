//! The changes of `config.toml`: zoom, theme, columns, menu bar and shortcuts.

use gpui::{Context, Keystroke, Window};
use kartaro_app::settings::add_column;
use kartaro_core::config::{self, MenuBarFormat, NotificationKind, TalkDetail, ThemeChoice};
use kartaro_core::journal;
use kartaro_core::{Status, db};

use crate::theme;

use super::{KartaroApp, set_terminal_prefs};

impl KartaroApp {
    /// Saves the changes of the config in `config.toml` (A-46). An error goes to the toast.
    pub(super) fn save_config(&mut self, cx: &mut Context<Self>) {
        match config::save_changes(&db::home_dir(), &self.saved_config, &self.config) {
            Ok(()) => self.saved_config = self.config.clone(),
            Err(e) => self.error(e.to_string(), cx),
        }
        self.share_config(cx);
    }

    /// Takes the changes of `config.toml` by the browser, the CLI or an editor (A-55). A text field of the
    /// Settings keeps its text.
    pub(super) fn follow_config(&mut self, cx: &mut Context<Self>) {
        // The main window gives its config to the other windows.
        if self.is_extra() {
            return;
        }
        let (saved, config) = match self.config_file.news(&db::home_dir(), &self.saved_config, &self.config) {
            Ok(Some(news)) => news,
            Ok(None) => return,
            Err(e) => return self.error(format!("config.toml has an error, so its changes do not apply: {e}"), cx),
        };
        let old = std::mem::replace(&mut self.saved_config, saved);
        self.take_config(config, cx);
        // These values also have a copy outside of the config.
        let (level, gui) = (self.config.log_level, self.config.gui.clone());
        if gui.theme != old.gui.theme {
            theme::apply(gui.theme, None, cx);
        }
        theme::set_zoom(gui.zoom(), gui.code_font_size(), cx);
        set_terminal_prefs(&gui, cx);
        journal::set_level(level);
        let shortcut = gui.quick_add_shortcut();
        if shortcut != old.gui.quick_add_shortcut() && !crate::menubar::set_quick_add(shortcut.as_deref()) {
            journal::warn("shortcut", "", "cannot set the shortcut of Quick add");
        }
        self.share_config(cx);
        cx.refresh_windows();
    }

    /// Sets the zoom of the interface, in the limits, and saves it in `config.toml` (G-98).
    pub(super) fn set_zoom(&mut self, percent: u16, cx: &mut Context<Self>) {
        let percent = percent.clamp(*config::ZOOMS.start(), *config::ZOOMS.end());
        if percent == self.config.gui.zoom() {
            return;
        }
        self.config.gui.zoom = percent;
        self.save_config(cx);
        theme::set_zoom(percent, self.config.gui.code_font_size(), cx);
        set_terminal_prefs(&self.config.gui, cx);
        self.reset_lanes();
        cx.notify();
    }

    /// Makes the lists of the grouped board again: they keep the height of a card.
    pub(super) fn reset_lanes(&mut self) {
        self.lane_scrolls = Self::new_lane_scrolls();
        self.lanes.iter_mut().for_each(Vec::clear);
        self.rebuild_lanes();
    }

    pub(super) fn zoom_in(&mut self, cx: &mut Context<Self>) {
        self.set_zoom(self.config.gui.zoom() + config::ZOOM_STEP, cx);
    }

    pub(super) fn zoom_out(&mut self, cx: &mut Context<Self>) {
        self.set_zoom(self.config.gui.zoom() - config::ZOOM_STEP, cx);
    }

    /// Applies a theme and saves it in `config.toml`.
    pub(super) fn set_theme(&mut self, choice: ThemeChoice, window: &mut Window, cx: &mut Context<Self>) {
        self.theme = choice;
        theme::apply(choice, Some(window), cx);
        self.config.gui.theme = choice;
        self.save_config(cx);
        cx.notify();
    }

    /// Sets the format of the menu bar counters, saves the config and changes the item at once.
    /// The function reads no database: it uses the cards and the counters in memory (G-75).
    pub(super) fn set_menubar_format(&mut self, format: MenuBarFormat, cx: &mut Context<Self>) {
        self.config.gui.menubar_format = format;
        self.save_config(cx);
        self.update_menubar(cx);
        cx.notify();
    }

    /// Sets how much of the work of the agents the conversations show (G-161).
    pub(super) fn set_talk_detail(&mut self, detail: TalkDetail, cx: &mut Context<Self>) {
        self.config.gui.talk_detail = detail;
        self.save_config(cx);
        self.reload_talks(cx);
        cx.notify();
    }

    /// Sets the menu bar item and the Dock badge from the cards and the counters in memory,
    /// and the terminals that rang the bell (G-88).
    pub(super) fn update_menubar(&self, cx: &mut Context<Self>) {
        if self.is_extra() {
            return;
        }
        let bells: Vec<_> = self.bell_terminals(cx).into_iter().map(|b| (b.id, b.title)).collect();
        let gui = &self.config.gui;
        let look =
            crate::menubar::Look { format: gui.menubar_format, counters: gui.menubar_counters, badge: gui.dock_badge };
        crate::menubar::update(&self.menu_cards, &self.waiting_counts, &bells, look, cx);
    }

    /// Sets the statuses that wait for the user, saves the config and reloads the board.
    pub(super) fn set_waiting_statuses(&mut self, clicked: &[usize], cx: &mut Context<Self>) {
        self.config.gui.waiting_statuses = Status::ALL
            .into_iter()
            .enumerate()
            .filter(|(i, _)| clicked.contains(i))
            .map(|(_, status)| status)
            .collect();
        self.save_config(cx);
        self.reload(cx);
        cx.notify();
    }

    /// Adds or removes `status` from the statuses that wait for the user (G-56).
    pub(super) fn toggle_waiting_status(&mut self, status: Status, cx: &mut Context<Self>) {
        let mut clicked: Vec<usize> = Status::ALL
            .into_iter()
            .enumerate()
            .filter(|(_, s)| self.config.gui.waiting_statuses.contains(s))
            .map(|(i, _)| i)
            .collect();
        match clicked.iter().position(|i| Status::ALL[*i] == status) {
            Some(pos) => {
                clicked.remove(pos);
            }
            None => clicked.push(status.index()),
        }
        self.set_waiting_statuses(&clicked, cx);
    }

    /// Adds or removes `status` from the statuses that send a notification (G-154).
    pub(super) fn toggle_notify_status(&mut self, status: Status, cx: &mut Context<Self>) {
        let old = self.config.gui.notify_statuses();
        let new = Status::ALL.into_iter().filter(|s| old.contains(s) != (*s == status)).collect();
        self.config.gui.notify_statuses = Some(new);
        self.save_config(cx);
        cx.notify();
    }

    /// Turns one kind of notification on or off (G-154).
    pub(super) fn set_notification(&mut self, kind: NotificationKind, on: bool, cx: &mut Context<Self>) {
        let muted = &mut self.config.gui.muted_notifications;
        muted.retain(|k| *k != kind);
        if !on {
            muted.push(kind);
        }
        self.save_config(cx);
        cx.notify();
    }

    /// Saves the "My tasks" query in `config.toml` and reloads the board.
    pub(super) fn save_my_tasks_query(&mut self, cx: &mut Context<Self>) {
        self.config.gui.my_tasks_query = self.my_tasks_input.read(cx).value().trim().to_string();
        self.save_config(cx);
        self.reload(cx);
        cx.notify();
    }

    /// Shows the hidden column `status` of the current project and saves `config.toml` (G-30).
    pub(super) fn show_column(&mut self, status: Status, cx: &mut Context<Self>) {
        let Some(key) = self.project().map(|p| p.key.clone()) else { return };
        let mut list = self.config.gui.columns_for(&key);
        add_column(&mut list, status);
        self.save_columns(&key, list, cx);
    }

    /// Saves the visible columns of the project `key` in `config.toml`.
    /// The full default list removes the key, so the project uses the defaults.
    pub(super) fn save_columns(&mut self, key: &str, list: Vec<Status>, cx: &mut Context<Self>) {
        if list.as_slice() == Status::ALL.as_slice() {
            self.config.gui.columns.remove(key);
        } else {
            self.config.gui.columns.insert(key.to_string(), list);
        }
        self.save_config(cx);
        self.show_cursor();
        cx.notify();
    }

    /// Saves the global Quick add shortcut in `config.toml` and registers it (G-57).
    /// A shortcut that Carbon cannot register is not saved: the old shortcut stays active.
    pub(super) fn set_quick_add(&mut self, shortcut: Option<String>, cx: &mut Context<Self>) {
        let old = self.config.gui.quick_add_shortcut();
        let new = shortcut.as_deref().map(str::trim).filter(|s| !s.is_empty());
        if !crate::menubar::set_quick_add(new) {
            if !crate::menubar::set_quick_add(old.as_deref()) {
                journal::warn("shortcut", "", "cannot set the old shortcut again");
            }
            let text = new.unwrap_or_default();
            self.error(format!("cannot use {text}: another app uses it, or the key is not on the keyboard"), cx);
            return;
        }
        self.config.gui.quick_add_shortcut = shortcut;
        self.save_config(cx);
        cx.notify();
    }

    /// Handles the next key while the Quick add shortcut field waits for the keys (G-57).
    /// Returns `true` when the key belongs to the field.
    pub(super) fn on_shortcut_key(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) -> bool {
        if !self.shortcut_recording {
            return false;
        }
        match keystroke.key.to_ascii_lowercase().as_str() {
            "escape" => {
                self.shortcut_recording = false;
                cx.notify();
            }
            "backspace" | "delete" if !has_shortcut_modifier(&keystroke.modifiers) => {
                self.shortcut_recording = false;
                self.set_quick_add(None, cx);
            }
            _ => {
                if let Some(text) = shortcut_text(keystroke) {
                    self.shortcut_recording = false;
                    self.set_quick_add(Some(text), cx);
                }
            }
        }
        true
    }
}

/// `true` when the modifiers include one that a global shortcut needs (G-57).
pub(super) fn has_shortcut_modifier(m: &gpui::Modifiers) -> bool {
    m.platform || m.control || m.alt
}

/// The `config.toml` text of a keystroke, for example `cmd-shift-k` (G-57). `None` when the
/// keystroke cannot be a global shortcut.
pub(super) fn shortcut_text(keystroke: &Keystroke) -> Option<String> {
    let m = &keystroke.modifiers;
    if !has_shortcut_modifier(m) || keystroke.key.is_empty() {
        return None;
    }
    let mut text = String::new();
    for (set, name) in [(m.platform, "cmd-"), (m.control, "ctrl-"), (m.alt, "alt-"), (m.shift, "shift-")] {
        if set {
            text.push_str(name);
        }
    }
    text.push_str(&keystroke.key.to_ascii_lowercase());
    crate::menubar::is_valid_shortcut(&text).then_some(text)
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn makes_the_text_of_a_shortcut() {
        let key = Keystroke {
            modifiers: gpui::Modifiers { platform: true, shift: true, ..Default::default() },
            key: "k".into(),
            key_char: None,
        };
        assert_eq!(shortcut_text(&key).as_deref(), Some("cmd-shift-k"));
        let plain = Keystroke { key: "k".into(), ..Default::default() };
        assert!(shortcut_text(&plain).is_none());
        let no_key = Keystroke {
            modifiers: gpui::Modifiers { platform: true, ..Default::default() },
            key: String::new(),
            key_char: None,
        };
        assert!(shortcut_text(&no_key).is_none());
    }
}
