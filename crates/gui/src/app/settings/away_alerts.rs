//! The group "Away from the computer" of the page Notifications: the external alerts (P-108).

use gpui::prelude::*;
use gpui::{AnyElement, Context, Window};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::switch::Switch;
use gpui_component::{Disableable, Sizable, h_flex};
use kartaro_core::alert::{self, Alert, TEMPLATES, notice};
use kartaro_core::config::{ALERT_DELAY_MINUTES, AlertKind, AlertWhen};
use kartaro_core::db;

use super::general::{field_with_save, number_field};
use super::{choice, hint, rows, setting_block, setting_row};
use crate::app::KartaroApp;

const COMMAND_HELP: &str = "The command gets the title and the text of each alert, with the title and the question \
    of the card. They go through the service that you choose. The command and its tokens stay as plain text in \
    config.toml. The board or \"kartaro work\" must run.";

impl KartaroApp {
    pub(super) fn render_away_alerts(&self, cx: &mut Context<Self>) -> AnyElement {
        let alerts = &self.config.alerts;
        let on = !alerts.command.trim().is_empty();
        let save = Button::new("save-alert-command")
            .label("Save")
            .outline()
            .small()
            .on_click(cx.listener(|this, _, _, cx| this.save_alert_command(cx)));
        let command =
            setting_block("Command", Some(COMMAND_HELP), field_with_save(&self.alert_command_input, save), cx);

        let mut actions = h_flex().flex_wrap().items_center().gap_1();
        if crate::platform::HAS_ALERT_TEMPLATES {
            for (i, (name, _)) in TEMPLATES.iter().enumerate() {
                actions = actions.child(
                    Button::new(("alert-template", i))
                        .label(*name)
                        .outline()
                        .small()
                        .on_click(cx.listener(move |this, _, window, cx| this.pick_alert_template(i, window, cx))),
                );
            }
        }
        let mut actions = actions.child(
            Button::new("test-alert")
                .label("Send a test")
                .outline()
                .small()
                .disabled(self.alert_testing)
                .on_click(cx.listener(|this, _, _, cx| this.test_alert(cx))),
        );
        if let Some(i) = self.alert_template {
            actions = actions
                .child(hint("Replace the text of the field?", cx))
                .child(
                    Button::new("alert-replace")
                        .label("Replace")
                        .primary()
                        .small()
                        .on_click(cx.listener(move |this, _, window, cx| this.fill_alert_template(i, window, cx))),
                )
                .child(Button::new("alert-keep").label("Keep").outline().small().on_click(cx.listener(
                    |this, _, _, cx| {
                        this.alert_template = None;
                        cx.notify();
                    },
                )));
        }

        let mut when = h_flex().flex_wrap().gap_1();
        for (i, (value, label)) in [
            (AlertWhen::Always, "Always"),
            (AlertWhen::BoardClosed, "Only when the board is closed"),
            (AlertWhen::Unanswered, "When nobody acts"),
        ]
        .into_iter()
        .enumerate()
        {
            when = when.child(
                choice(("alert-when", i), label, alerts.when == value)
                    .on_click(cx.listener(move |this, _, _, cx| this.set_alert_when(value, cx))),
            );
        }
        let delay = (alerts.when == AlertWhen::Unanswered).then(|| {
            let field = number_field(&self.alert_delay_input, "min", "save-alert-delay", Self::save_alert_delay, cx);
            setting_row("Wait", Some("The time with no action before the alert goes out."), field, cx)
        });

        let switches = AlertKind::ALL.into_iter().enumerate().map(|(i, kind)| {
            let (label, help) = kind.text();
            let switch = Switch::new(("alert-kind", i))
                .checked(!alerts.muted.contains(&kind))
                .disabled(!on)
                .on_click(cx.listener(move |this, on: &bool, _, cx| this.set_alert_kind(kind, *on, cx)));
            setting_row(label, Some(help), switch, cx)
        });
        let switches: Vec<_> = switches.collect();
        let own = hint(
            "These switches are only for the alerts of the command. The notifications above do not change them, \
             and they do not change the notifications.",
            cx,
        );
        let top = [Some(command), Some(actions.py_2().into_any_element())];
        let when = setting_block("Send", None, when, cx);
        rows(top.into_iter().chain([Some(when), delay, Some(own)]).flatten().chain(switches), cx)
    }

    /// Puts the saved values in the fields.
    pub(in crate::app) fn refresh_alert_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.alert_template = None;
        let command = self.config.alerts.command.clone();
        let delay = self.config.alerts.delay_minutes.to_string();
        self.alert_command_input.update(cx, |s, cx| s.set_value(command, window, cx));
        self.alert_delay_input.update(cx, |s, cx| s.set_value(delay, window, cx));
    }

    /// The command of the field. `None`, with an error in the toast, when a template is not complete.
    fn typed_alert_command(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let command = self.alert_command_input.read(cx).value().trim().to_string();
        match alert::unfilled_placeholder(&command) {
            Some(part) => {
                self.error(format!("replace {part} in the command first"), cx);
                None
            }
            None => Some(command),
        }
    }

    pub(in crate::app) fn save_alert_command(&mut self, cx: &mut Context<Self>) {
        let Some(command) = self.typed_alert_command(cx) else { return };
        let notice = if command.is_empty() { "The external alerts are off" } else { "Saved the alert command" };
        self.config.alerts.command = command;
        self.save_config(cx);
        self.notice(notice, cx);
        cx.notify();
    }

    pub(in crate::app) fn save_alert_delay(&mut self, cx: &mut Context<Self>) {
        let minutes = self.alert_delay_input.read(cx).value().trim().parse::<u32>().ok();
        let Some(minutes) = minutes.filter(|m| ALERT_DELAY_MINUTES.contains(m)) else {
            let (min, max) = (ALERT_DELAY_MINUTES.start(), ALERT_DELAY_MINUTES.end());
            return self.error(format!("the wait must be {min} to {max} minutes"), cx);
        };
        self.config.alerts.delay_minutes = minutes;
        self.save_config(cx);
        self.notice("Saved the wait of the alerts", cx);
        cx.notify();
    }

    fn set_alert_when(&mut self, when: AlertWhen, cx: &mut Context<Self>) {
        self.config.alerts.when = when;
        self.save_config(cx);
        cx.notify();
    }

    fn set_alert_kind(&mut self, kind: AlertKind, on: bool, cx: &mut Context<Self>) {
        self.config.alerts.muted.retain(|k| *k != kind);
        if !on {
            self.config.alerts.muted.push(kind);
        }
        self.save_config(cx);
        cx.notify();
    }

    /// Fills the field with a template. It asks first when the field has a text.
    fn pick_alert_template(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.alert_command_input.read(cx).value();
        if text.trim().is_empty() || text.trim() == TEMPLATES[index].1 {
            return self.fill_alert_template(index, window, cx);
        }
        self.alert_template = Some(index);
        cx.notify();
    }

    fn fill_alert_template(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.alert_template = None;
        self.alert_command_input.update(cx, |s, cx| s.set_value(TEMPLATES[index].1, window, cx));
        cx.notify();
    }

    /// Runs the command of the field, out of the thread of the interface.
    fn test_alert(&mut self, cx: &mut Context<Self>) {
        let Some(command) = self.typed_alert_command(cx) else { return };
        if command.is_empty() {
            return self.error("type a command first", cx);
        }
        self.alert_testing = true;
        cx.notify();
        let test = Alert {
            kind: AlertKind::Question,
            project: "kartaro".into(),
            card: None,
            title: notice::TEST_TITLE.into(),
            body: notice::TEST_TEXT.into(),
        };
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { alert::send(&db::home_dir(), &command, &test) }).await;
            let _ = this.update(cx, |this, cx| {
                this.alert_testing = false;
                match result {
                    Ok(()) => this.notice("Test alert sent", cx),
                    Err(e) => this.error(format!("the alert command failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
