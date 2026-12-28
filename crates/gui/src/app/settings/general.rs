//! The pages General, Appearance, Notifications and Terminals of Settings (G-94).

use gpui::prelude::*;
use gpui::{AnyElement, Context, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::Input;
use gpui_component::switch::Switch;
use gpui_component::{ActiveTheme, Disableable, Icon, IconName, Sizable, h_flex, v_flex};
use kartaro_app::commands::theme_label;
use kartaro_core::config::{
    self, CODE_FONT_SIZES, GuiConfig, MenuBarFormat, NotificationKind, TERMINAL_FONT_SIZES, TERMINAL_IDLE_SECONDS,
    TalkDetail, ThemeChoice, ZOOMS,
};
use kartaro_core::{Status, backup, db};

use super::{SettingsPage, choice, hint, page, rows, setting_block, setting_row, settings_group};
use crate::app::KartaroApp;
use crate::theme::px;
use crate::{notify, theme};

/// The keys of a shortcut for the display, for example `["⌘", "⇧", "K"]` (G-57).
fn shortcut_caps(text: &str) -> Vec<String> {
    text.split('-')
        .filter(|part| !part.is_empty())
        .map(|part| match part.to_ascii_lowercase().as_str() {
            "cmd" => "⌘".to_string(),
            "ctrl" => "⌃".to_string(),
            "alt" => "⌥".to_string(),
            "shift" => "⇧".to_string(),
            "space" => "Space".to_string(),
            "enter" | "return" => "↩".to_string(),
            "tab" => "⇥".to_string(),
            "backspace" => "⌫".to_string(),
            "escape" => "Esc".to_string(),
            other => other.to_uppercase(),
        })
        .collect()
}

/// One key of the shortcut display (G-57).
fn key_cap(text: String, cx: &gpui::App) -> impl IntoElement + use<> {
    div()
        .px_1p5()
        .py_0p5()
        .rounded(px(4.))
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().muted)
        .text_xs()
        .font_weight(gpui::FontWeight::MEDIUM)
        .child(text)
}

/// A field of the full width with a Save button.
pub(super) fn field_with_save(
    input: &gpui::Entity<gpui_component::input::InputState>,
    save: Button,
) -> impl IntoElement {
    h_flex().gap_2().child(div().flex_1().min_w_0().child(Input::new(input))).child(save)
}

/// A numeric input with a unit and a Save button. `save` runs on the button and on Enter (G-137).
pub(super) fn number_field(
    input: &gpui::Entity<gpui_component::input::InputState>,
    unit: &'static str,
    id: &'static str,
    save: fn(&mut KartaroApp, &mut gpui::Context<KartaroApp>),
    cx: &gpui::Context<KartaroApp>,
) -> impl IntoElement {
    h_flex()
        .gap_2()
        .child(div().w(px(64.)).child(Input::new(input)))
        .child(div().min_w(px(16.)).text_xs().text_color(cx.theme().muted_foreground).child(unit))
        .child(
            Button::new(id).label("Save").outline().small().on_click(cx.listener(move |this, _, _, cx| save(this, cx))),
        )
}

/// A path in small mono text that the user can select.
fn path_text(path: &std::path::Path, cx: &gpui::App) -> AnyElement {
    div()
        .text_xs()
        .font_family(cx.theme().mono_font_family.clone())
        .text_color(cx.theme().muted_foreground)
        .truncate()
        .child(path.display().to_string())
        .into_any_element()
}

impl KartaroApp {
    pub(super) fn render_general_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let my_tasks = setting_block(
            "Query for \"My tasks\"",
            Some("Uses the search syntax. An empty query hides the view."),
            field_with_save(
                &self.my_tasks_input,
                Button::new("save-my-tasks")
                    .label("Save")
                    .primary()
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| this.save_my_tasks_query(cx))),
            ),
            cx,
        );

        let shortcut = self.config.gui.quick_add_shortcut();
        let recording = self.shortcut_recording;
        let accent = theme::hex(theme::ACCENT);
        let mut recorder = h_flex()
            .id("quick-add-shortcut")
            .w(px(240.))
            .h(px(32.))
            .flex_none()
            .px_2()
            .gap_1()
            .items_center()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(if recording { accent } else { cx.theme().border })
            .bg(cx.theme().input_background())
            .cursor_pointer()
            .hover(|d| d.border_color(accent))
            .on_click(cx.listener(|this, _, _, cx| {
                this.shortcut_recording = true;
                cx.notify();
            }));
        if recording {
            recorder = recorder.child(div().text_sm().text_color(cx.theme().muted_foreground).child("Press the keys…"));
        } else if let Some(text) = &shortcut {
            for cap in shortcut_caps(text) {
                recorder = recorder.child(key_cap(cap, cx));
            }
        } else {
            recorder = recorder.child(div().text_sm().text_color(cx.theme().muted_foreground).child("Not set"));
        }
        let mut shortcut_row = h_flex().gap_2().child(recorder);
        if shortcut.is_some() && !recording {
            shortcut_row = shortcut_row.child(
                Button::new("clear-quick-add")
                    .label("Clear")
                    .ghost()
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| this.set_quick_add(None, cx))),
            );
        }
        let quick_add = setting_block(
            "Global shortcut",
            Some(
                "Click the field and press a key combination, for example cmd-shift-k. Esc cancels. Backspace clears.",
            ),
            shortcut_row,
            cx,
        );

        let home = db::home_dir();
        let path_row = |label, hint, path: std::path::PathBuf, control: AnyElement, cx: &mut Context<Self>| {
            v_flex().pb_2().child(setting_row(label, hint, control, cx)).child(path_text(&path, cx)).into_any_element()
        };
        let data = rows(
            [
                path_row(
                    "Data folder",
                    None,
                    home.clone(),
                    Button::new("open-data-folder")
                        .icon(IconName::FolderOpen)
                        .label(crate::platform::OPEN_FOLDER)
                        .outline()
                        .small()
                        .on_click(cx.listener(|_, _, _, cx| cx.reveal_path(&db::home_dir())))
                        .into_any_element(),
                    cx,
                ),
                path_row(
                    "Settings file",
                    Some("Kartaro reads config.toml at start."),
                    config::path(&home),
                    Button::new("open-config")
                        .icon(IconName::ExternalLink)
                        .label("Open config.toml")
                        .outline()
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| this.open_config_file(cx)))
                        .into_any_element(),
                    cx,
                ),
                path_row(
                    "Database",
                    Some("The board of the GUI, the MCP server and the CLI."),
                    db::default_db_path(),
                    div().into_any_element(),
                    cx,
                ),
                path_row(
                    "Backups",
                    Some(
                        "One copy of the database each day, for 7 days. `kartaro restore` lists them and puts one back.",
                    ),
                    backup::dir(&db::default_db_path()),
                    div().into_any_element(),
                    cx,
                ),
            ],
            cx,
        );
        let about = setting_row(
            format!("Kartaro {}", env!("CARGO_PKG_VERSION")),
            Some("A kanban board for humans and AI agents."),
            div(),
            cx,
        );

        // The global shortcut is only on macOS (G-95).
        let quick_add = crate::platform::HAS_QUICK_ADD_SHORTCUT
            .then(|| settings_group(Icon::new(gpui_kit_assets::IconName::Keyboard), "Quick add", quick_add, cx));
        page(
            [
                Some(settings_group(IconName::User.into(), "My tasks", my_tasks, cx)),
                quick_add,
                Some(settings_group(Icon::new(gpui_kit_assets::IconName::Database), "Data", data, cx)),
                Some(settings_group(IconName::Info.into(), "About", about, cx)),
            ]
            .into_iter()
            .flatten(),
        )
    }

    pub(super) fn render_appearance_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut themes = h_flex().gap_1();
        for (i, item) in ThemeChoice::ALL.into_iter().enumerate() {
            let icon: Icon = match item {
                ThemeChoice::Light => IconName::Sun.into(),
                ThemeChoice::Dark => IconName::Moon.into(),
                ThemeChoice::System => gpui_kit_assets::IconName::Monitor.into(),
            };
            themes = themes.child(
                choice(("theme", i), theme_label(item), self.theme == item)
                    .icon(icon)
                    .on_click(cx.listener(move |this, _, window, cx| this.set_theme(item, window, cx))),
            );
        }
        let zoom = self.config.gui.zoom();
        let zoom_buttons = h_flex()
            .gap_1()
            .child(
                choice("zoom-out", "−", false)
                    .disabled(zoom <= *ZOOMS.start())
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_out(cx))),
            )
            .child(
                choice("zoom-reset", format!("{zoom}%"), false)
                    .tooltip("Normal size")
                    .on_click(cx.listener(|this, _, _, cx| this.set_zoom(100, cx))),
            )
            .child(
                choice("zoom-in", "+", false)
                    .disabled(zoom >= *ZOOMS.end())
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_in(cx))),
            );
        let code_font =
            number_field(&self.code_font_input, "px", "save-code-font", KartaroApp::save_code_font_size, cx);
        let content = rows(
            [
                setting_row("Theme", Some("System follows the appearance of the desktop."), themes, cx),
                setting_row("Zoom", Some("The size of the text and the controls."), zoom_buttons, cx),
                setting_row(
                    "Code font size",
                    Some("10 to 20 points. The code review diff and the other code texts change at once."),
                    code_font,
                    cx,
                ),
                self.switch_row(
                    "celebrations",
                    "Celebration",
                    "Show confetti when a move empties the Review column.",
                    |g| &mut g.celebrations,
                    cx,
                ),
            ],
            cx,
        );
        let mut details = h_flex().flex_wrap().gap_1();
        for (i, detail) in TalkDetail::ALL.into_iter().enumerate() {
            let picked = self.config.gui.talk_detail == detail;
            details = details.child(
                choice(("talk-detail", i), detail.label(), picked)
                    .on_click(cx.listener(move |this, _, _, cx| this.set_talk_detail(detail, cx))),
            );
        }
        let help = "The summary shows the work between two messages in one line, for example \u{201c}Read 5 files · \
                    Ran 2 commands\u{201d}. Click the line to see the details.";
        let talks = rows([setting_block("Work of the agent", Some(help), details, cx)], cx);
        page([
            settings_group(IconName::Palette.into(), "Appearance", content, cx),
            settings_group(Icon::new(gpui_kit_assets::IconName::MessageSquare), "Conversations", talks, cx),
        ])
    }

    pub(super) fn render_notifications_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut waiting = h_flex().flex_wrap().gap_1();
        for (i, status) in Status::ALL.into_iter().enumerate() {
            let picked = self.config.gui.waiting_statuses.contains(&status);
            waiting = waiting.child(
                choice(("waiting", i), status.label(), picked)
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_waiting_status(status, cx))),
            );
        }
        let mut formats = h_flex().gap_1();
        for (i, format) in MenuBarFormat::ALL.into_iter().enumerate() {
            let picked = self.config.gui.menubar_format == format;
            formats = formats.child(
                choice(("menubar-format", i), format.label(), picked)
                    .on_click(cx.listener(move |this, _, _, cx| this.set_menubar_format(format, cx))),
            );
        }
        let waiting =
            rows([setting_block("Statuses that wait for you", Some(crate::platform::WAITING_HELP), waiting, cx)], cx);
        // The Dock badge and the menu bar item are only on macOS (G-95).
        let dock_badge = crate::platform::HAS_DOCK_BADGE.then(|| {
            self.switch_row(
                "dock-badge",
                "Dock badge",
                "Show the count of the cards that wait for you on the Dock icon.",
                |g| &mut g.dock_badge,
                cx,
            )
        });
        let alerts = rows(
            [
                Some(self.switch_row(
                    "notifications",
                    "Notifications",
                    "Turn all the notifications on or off. The groups below select them.",
                    |g| &mut g.notifications,
                    cx,
                )),
                Some(setting_row(
                    "Test notification",
                    Some("Post one now, also when the notifications are off."),
                    Button::new("test-notification")
                        .icon(IconName::Bell)
                        .label("Send test")
                        .outline()
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| this.test_notification(cx))),
                    cx,
                )),
                dock_badge,
                Some(self.switch_row(
                    "sounds",
                    "Sounds",
                    "Play a sound when an agent asks you, sends a card to review or a lease expires.",
                    |g| &mut g.sounds,
                    cx,
                )),
            ]
            .into_iter()
            .flatten(),
            cx,
        );
        let on = self.config.gui.notifications;
        let mut statuses = h_flex().flex_wrap().gap_1();
        for (i, status) in Status::ALL.into_iter().enumerate() {
            let picked = self.config.gui.notify_statuses().contains(&status);
            statuses = statuses.child(
                choice(("notify-status", i), status.label(), picked)
                    .disabled(!on)
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_notify_status(status, cx))),
            );
        }
        let help = "An agent moves a card to one of these statuses. Your own moves send nothing.";
        let cards = rows([setting_block("Cards that move to", Some(help), statuses, cx)], cx);
        let progress = rows(NotificationKind::PROGRESS.map(|kind| self.notification_row(kind, cx)), cx);
        let problems = rows(NotificationKind::PROBLEMS.map(|kind| self.notification_row(kind, cx)), cx);
        let menubar = rows(
            [
                self.switch_row(
                    "menubar-counters",
                    "Counters",
                    "Show the counters next to the icon. The icon always stays.",
                    |g| &mut g.menubar_counters,
                    cx,
                ),
                setting_row("Format", Some("The text of each counter."), formats, cx),
            ],
            cx,
        );
        let menubar =
            crate::platform::HAS_MENU_BAR.then(|| settings_group(IconName::Menu.into(), "Menu bar", menubar, cx));
        let open = Button::new("open-integrations").label("Open Integrations").outline().small();
        let open = open.on_click(cx.listener(|this, _, _, cx| {
            this.settings_page = SettingsPage::Integrations;
            this.reload_integrations();
            this.check_git_logins(cx);
        }));
        let away =
            setting_row("External alerts", Some("Send alerts to a service, in the page Integrations."), open, cx);
        page(
            [
                Some(settings_group(IconName::Inbox.into(), "Waiting for me", waiting, cx)),
                Some(settings_group(IconName::Bell.into(), "Alerts", alerts, cx)),
                Some(settings_group(Icon::new(gpui_kit_assets::IconName::Kanban), "Notify me about cards", cards, cx)),
                Some(settings_group(
                    Icon::new(gpui_kit_assets::IconName::CircleCheck),
                    "Notify me about progress",
                    progress,
                    cx,
                )),
                Some(settings_group(
                    Icon::new(gpui_kit_assets::IconName::TriangleAlert),
                    "Notify me about problems",
                    problems,
                    cx,
                )),
                menubar,
                Some(settings_group(Icon::new(IconName::Globe), "Away from the computer", away, cx)),
            ]
            .into_iter()
            .flatten(),
        )
    }

    pub(super) fn render_terminals_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let font =
            number_field(&self.terminal_font_input, "pt", "save-terminal-font", KartaroApp::save_terminal_prefs, cx);
        let idle =
            number_field(&self.terminal_idle_input, "s", "save-terminal-idle", KartaroApp::save_terminal_prefs, cx);
        let content = rows(
            [
                setting_row("Font size", Some("10 to 20 points. The open terminals change at once."), font, cx),
                setting_row(
                    "Idle after",
                    Some("2 to 60 seconds with no output. Then the terminal shows as idle, not as working."),
                    idle,
                    cx,
                ),
                self.switch_row(
                    "close-finished-terminals",
                    "Close finished terminals",
                    "Close the terminal of a workflow agent when its work is done.",
                    |g| &mut g.close_finished_terminals,
                    cx,
                ),
            ],
            cx,
        );
        page([
            settings_group(Icon::new(gpui_kit_assets::IconName::SquareTerminal), "Terminals", content, cx),
            hint("Agent commands and the terminal app of \"Run agent\" are on the Agents page.", cx),
        ])
    }

    /// One switch row that changes a `bool` of `GuiConfig` and saves `config.toml`.
    fn switch_row(
        &self,
        id: &'static str,
        label: &'static str,
        hint: &'static str,
        field: fn(&mut GuiConfig) -> &mut bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut gui = self.config.gui.clone();
        let on = *field(&mut gui);
        let switch = Switch::new(id)
            .checked(on)
            .on_click(cx.listener(move |this, value: &bool, _, cx| this.set_switch(field, *value, cx)));
        setting_row(label, Some(hint), switch, cx)
    }

    /// The switch of one kind of notification (G-154).
    fn notification_row(&self, kind: NotificationKind, cx: &mut Context<Self>) -> AnyElement {
        let (label, hint) = kind.text();
        let gui = &self.config.gui;
        let switch = Switch::new(label)
            .checked(!gui.muted_notifications.contains(&kind))
            .disabled(!gui.notifications)
            .on_click(cx.listener(move |this, on: &bool, _, cx| this.set_notification(kind, *on, cx)));
        setting_row(label, Some(hint), switch, cx)
    }

    /// Posts a test notification and shows the result in a toast (G-100).
    fn test_notification(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async { notify::post("Kartaro", "This is a test notification.") }).await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(()) => this.notice("Test notification sent", cx),
                Err(e) => this.error(format!("cannot send the notification: {e}"), cx),
            });
        })
        .detach();
    }

    /// Sets a `bool` of `GuiConfig`, saves `config.toml` and updates the menu bar item and the Dock.
    fn set_switch(&mut self, field: fn(&mut GuiConfig) -> &mut bool, on: bool, cx: &mut Context<Self>) {
        *field(&mut self.config.gui) = on;
        self.save_config(cx);
        self.update_menubar(cx);
        cx.notify();
    }

    /// Saves the font size and the idle time of the terminals and applies them to the open terminals.
    pub(in crate::app) fn save_terminal_prefs(&mut self, cx: &mut Context<Self>) {
        let font = self.terminal_font_input.read(cx).value().trim().parse::<f32>().ok();
        let Some(font) = font.filter(|f| TERMINAL_FONT_SIZES.contains(f)) else {
            return self.error("the font size must be 10 to 20", cx);
        };
        let idle = self.terminal_idle_input.read(cx).value().trim().parse::<u64>().ok();
        let Some(idle) = idle.filter(|s| TERMINAL_IDLE_SECONDS.contains(s)) else {
            return self.error("the idle time must be 2 to 60 seconds", cx);
        };
        self.config.gui.terminal_font_size = font;
        self.config.gui.terminal_idle_s = idle;
        self.save_config(cx);
        crate::app::set_terminal_prefs(&self.config.gui, cx);
        for t in self.terminals.clone() {
            t.update(cx, |_, cx| cx.notify());
        }
        self.notice("Saved the terminal settings", cx);
    }

    /// Saves the code font size and applies it to the mono font of the theme (G-137).
    pub(in crate::app) fn save_code_font_size(&mut self, cx: &mut Context<Self>) {
        let size = self.code_font_input.read(cx).value().trim().parse::<f32>().ok();
        let Some(size) = size.filter(|s| CODE_FONT_SIZES.contains(s)) else {
            return self.error("the font size must be 10 to 20", cx);
        };
        self.config.gui.code_font_size = size;
        self.save_config(cx);
        theme::set_zoom(self.config.gui.zoom(), self.config.gui.code_font_size(), cx);
        cx.notify();
    }

    /// Opens `config.toml` in the default app. A missing file is written first.
    fn open_config_file(&mut self, cx: &mut Context<Self>) {
        let path = config::path(&db::home_dir());
        if !path.exists() {
            self.save_config(cx);
        }
        cx.open_with_system(&path);
    }
}
