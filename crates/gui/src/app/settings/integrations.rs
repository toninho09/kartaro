//! The page "Integrations" (P-108, G-180): the external alerts and the git servers.

use gpui::prelude::*;
use gpui::{AnyElement, ClipboardItem, Context, Entity, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputState};
use gpui_component::switch::Switch;
use gpui_component::{ActiveTheme, Disableable, Icon, IconName, Sizable, h_flex, v_flex};
use kartaro_core::alert::{self, Alert, TEMPLATES, notice};
use kartaro_core::config::{ALERT_DELAY_MINUTES, AlertKind, AlertWhen, Destination};
use kartaro_core::forge::{self, CliLogin, ForgeKind};
use kartaro_core::journal::OrLog;
use kartaro_core::{DestinationState, age, db, now, platform, secrets};

use super::general::{field_with_save, number_field};
use super::{choice, hint, page, rows, setting_block, setting_row, settings_group};
use crate::app::KartaroApp;
use crate::theme;

const COMMAND_HELP: &str = "The command gets the title and the text of each alert. The command and its tokens \
    stay as plain text in config.toml.";
const SERVICE_WARNING: &str = "An alert has the title and the question of the card. They go through the service \
    that you choose. The board or \"kartaro work\" must run.";

/// A field for a secret, which shows no character, with its button.
pub(super) fn secret_field(input: &Entity<InputState>, button: Button) -> impl IntoElement {
    h_flex().gap_2().child(div().flex_1().min_w_0().child(Input::new(input))).child(button)
}

/// "Send a test" of a connected destination.
pub(super) fn test_button(id: &'static str, busy: bool) -> Button {
    Button::new(id).label("Send a test").outline().small().disabled(busy)
}

/// "Disconnect" of a connected destination. The click asks first.
pub(super) fn disconnect_button(id: &'static str) -> Button {
    Button::new(id).label("Disconnect").ghost().small()
}

/// The calls of a form to its service. Only the result of the last one counts.
#[derive(Default)]
pub(in crate::app) struct Calls {
    pub(in crate::app) error: Option<String>,
    /// A call runs.
    pub(super) busy: bool,
    /// The number of the last call. A result of another one is too old.
    last: u64,
}

impl Calls {
    /// Starts a call and gives its number.
    pub(super) fn start(&mut self) -> u64 {
        self.last += 1;
        self.busy = true;
        self.error = None;
        self.last
    }

    /// Drops the call that runs.
    pub(in crate::app) fn cancel(&mut self) {
        self.last += 1;
        self.busy = false;
    }

    /// Ends the call `call`. `false` when its result is too old.
    pub(super) fn end(&mut self, call: u64) -> bool {
        let current = self.last == call;
        if current {
            self.busy = false;
        }
        current
    }
}

/// One destination of the alerts, as its row shows it.
struct DestinationRow {
    destination: Destination,
    icon: Icon,
    name: &'static str,
    /// The form and the switches of the events.
    body: AnyElement,
}

impl KartaroApp {
    /// Runs `work` out of the thread of the interface. `done` gets its result, when it is not too old.
    /// `calls` gives the calls of the form, which also keep the error.
    pub(super) fn call_service<T: Send + 'static, E: std::fmt::Display + Send + 'static>(
        &mut self,
        calls: fn(&mut Self) -> &mut Calls,
        window: &mut Window,
        cx: &mut Context<Self>,
        work: impl FnOnce() -> Result<T, E> + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let call = calls(self).start();
        cx.notify();
        let work = cx.background_spawn(async move { work() });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if !calls(this).end(call) {
                    return;
                }
                cx.notify();
                match result {
                    Ok(value) => done(this, value, window, cx),
                    Err(e) => calls(this).error = Some(e.to_string()),
                }
            });
        })
        .detach();
    }

    pub(super) fn render_integrations_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let send = self.render_alert_send(cx);
        let command = DestinationRow {
            destination: Destination::Command,
            icon: Icon::new(gpui_kit_assets::IconName::SquareTerminal),
            name: "Custom command",
            body: self.render_command_form(cx),
        };
        let telegram = DestinationRow {
            destination: Destination::Telegram,
            icon: Icon::new(gpui_kit_assets::IconName::Send),
            name: "Telegram",
            body: self.render_telegram_form(cx),
        };
        let slack = DestinationRow {
            destination: Destination::Slack,
            icon: Icon::new(gpui_kit_assets::IconName::Hash),
            name: "Slack",
            body: self.render_slack_form(cx),
        };
        let ntfy = DestinationRow {
            destination: Destination::Ntfy,
            icon: Icon::new(gpui_kit_assets::IconName::BellRing),
            name: "ntfy",
            body: self.render_ntfy_form(cx),
        };
        let alerts = [telegram, slack, ntfy, command].map(|row| self.destination_row(row, cx));
        let alerts = rows(alerts, cx);
        let git = self.render_git_servers(cx);
        page([
            settings_group(IconName::Bell.into(), "Send alerts", send, cx),
            settings_group(Icon::new(IconName::Globe), "Alerts", alerts, cx),
            settings_group(Icon::new(gpui_kit_assets::IconName::Server), "Git servers", git, cx),
        ])
    }

    /// When the alerts go out, for all the destinations.
    fn render_alert_send(&self, cx: &mut Context<Self>) -> AnyElement {
        let alerts = &self.config.alerts;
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
        let warning = hint(SERVICE_WARNING, cx);
        let when = setting_block("Send", None, when, cx);
        rows([Some(when), delay, Some(warning)].into_iter().flatten(), cx)
    }

    /// The row that all the destinations share: the state, the last send, the switch and the part that opens.
    fn destination_row(&self, row: DestinationRow, cx: &mut Context<Self>) -> AnyElement {
        let destination = row.destination;
        let state = self.config.destination_state(&self.secrets, destination, &self.alert_last);
        let open = self.integration_open == Some(destination);
        let theme = cx.theme();
        let (muted, danger) = (theme.muted_foreground, theme.danger);
        let (label, color) = match state {
            DestinationState::NotConnected => ("Not connected", muted),
            DestinationState::Off => ("Off", muted),
            DestinationState::On => ("On", theme::hex(theme::GREEN)),
            DestinationState::Error => ("Error", danger),
        };
        let last = self.alert_last.iter().find(|d| d.destination == destination).map(|d| {
            let age = age(d.at, now());
            match &d.error {
                None => (format!("Last send: {age} ago"), muted),
                Some(error) => (format!("Last send failed {age} ago: {error}"), danger),
            }
        });
        let connected = state != DestinationState::NotConnected;
        let switch = Switch::new(("destination-on", destination as usize))
            .checked(connected && self.config.is_on(destination))
            .disabled(!connected)
            .on_click(cx.listener(move |this, on: &bool, _, cx| this.set_destination_on(destination, *on, cx)));
        let chevron = if open { IconName::ChevronDown } else { IconName::ChevronRight };
        let title = h_flex()
            .id(("destination", destination as usize))
            .flex_1()
            .min_w_0()
            .gap_2()
            .items_center()
            .cursor_pointer()
            .child(Icon::new(chevron).xsmall().text_color(muted))
            .child(row.icon.small())
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(div().text_sm().child(row.name))
                            .child(div().text_xs().text_color(color).child(label)),
                    )
                    .when_some(last, |d, (text, color)| d.child(div().text_xs().text_color(color).child(text))),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.integration_open = (this.integration_open != Some(destination)).then_some(destination);
                cx.notify();
            }));
        v_flex()
            .child(h_flex().gap_4().py_2().items_center().child(title).child(switch))
            .when(open, |d| d.child(div().pl_5().child(row.body)))
            .into_any_element()
    }

    fn render_command_form(&self, cx: &mut Context<Self>) -> AnyElement {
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

        let top = [command, actions.py_2().into_any_element()];
        rows(top.into_iter().chain(self.event_switches(Destination::Command, on, cx)), cx)
    }

    /// The switches of the events of one destination, with the text that says so.
    pub(super) fn event_switches(&self, destination: Destination, on: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let muted = match destination {
            Destination::Command => &self.config.alerts.muted,
            Destination::Telegram => &self.config.integrations.telegram.muted,
            Destination::Slack => &self.config.integrations.slack.muted,
            Destination::Ntfy => &self.config.integrations.ntfy.muted,
        };
        let switches = AlertKind::ALL.into_iter().enumerate().map(|(i, kind)| {
            let (label, help) = kind.text();
            let switch = Switch::new(("alert-kind", destination as usize * AlertKind::ALL.len() + i))
                .checked(!muted.contains(&kind))
                .disabled(!on)
                .on_click(cx.listener(move |this, on: &bool, _, cx| this.set_alert_kind(destination, kind, *on, cx)));
            setting_row(label, Some(help), switch, cx).into_any_element()
        });
        let switches: Vec<_> = switches.collect();
        let own = hint(
            "These switches are only for the alerts of this destination. The notifications do not change them, \
             and they do not change the notifications.",
            cx,
        );
        [own.into_any_element()].into_iter().chain(switches).collect()
    }

    fn render_git_servers(&self, cx: &mut Context<Self>) -> AnyElement {
        let note = hint(
            "Kartaro saves no token of these. The repository is in the settings of each project, page Git server.",
            cx,
        );
        let servers = [ForgeKind::GitHub, ForgeKind::GitLab].into_iter().enumerate().map(|(i, kind)| {
            let login = self.git_logins.as_ref().and_then(|all| all.iter().find(|(k, _)| *k == kind));
            let state = match login.map(|(_, login)| login) {
                None => "Checking…".to_string(),
                Some(CliLogin::NotInstalled) => format!("{} is not installed", kind.bin()),
                Some(CliLogin::NoLogin) => "No login".to_string(),
                Some(CliLogin::Unknown) => format!("{} did not answer", kind.bin()),
                Some(CliLogin::LoggedIn(accounts)) => {
                    let all: Vec<_> = accounts.iter().map(|(user, host)| format!("{user} on {host}")).collect();
                    format!("Logged in: {}", all.join(", "))
                }
            };
            let command = kind.login_command();
            let copy = Button::new(("copy-git-login", i)).label("Copy").ghost().small();
            let text = command.clone();
            let copy = copy.on_click(cx.listener(move |this, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                this.notice("Copied the command", cx);
            }));
            let muted = cx.theme().muted_foreground;
            v_flex()
                .gap_0p5()
                .py_2()
                .child(div().text_sm().child(kind.name()))
                .child(div().text_xs().text_color(muted).child(state))
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(div().text_xs().font_family(cx.theme().mono_font_family.clone()).child(command))
                        .child(copy),
                )
                .into_any_element()
        });
        let servers: Vec<_> = servers.collect();
        rows(servers.into_iter().chain([note]), cx)
    }

    /// Reads what the page shows of the files and the database, so a render reads none.
    pub(in crate::app) fn reload_integrations(&mut self) {
        self.secrets = secrets::read(&db::home_dir()).or_log("read.secrets").unwrap_or_default();
        self.alert_last = self.svc.last_deliveries().or_log("read.last_deliveries").unwrap_or_default();
    }

    /// Asks the CLIs for their logins, out of the thread of the interface.
    pub(in crate::app) fn check_git_logins(&mut self, cx: &mut Context<Self>) {
        self.git_logins = None;
        let check = cx.background_spawn(async move {
            let path = platform::login_shell_path();
            [ForgeKind::GitHub, ForgeKind::GitLab].map(|kind| (kind, forge::cli_login(kind, path)))
        });
        cx.spawn(async move |this, cx| {
            let logins = check.await;
            let _ = this.update(cx, |this, cx| {
                this.git_logins = Some(logins.to_vec());
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn set_destination_on(&mut self, destination: Destination, on: bool, cx: &mut Context<Self>) {
        match destination {
            Destination::Command => self.config.alerts.command_off = !on,
            Destination::Telegram => self.config.integrations.telegram.enabled = on,
            Destination::Slack => self.config.integrations.slack.enabled = on,
            Destination::Ntfy => self.config.integrations.ntfy.enabled = on,
        }
        self.save_config(cx);
        cx.notify();
    }

    /// Puts the saved values in the fields.
    pub(in crate::app) fn refresh_alert_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.alert_template = None;
        let command = self.config.alerts.command.clone();
        let delay = self.config.alerts.delay_minutes.to_string();
        self.alert_command_input.update(cx, |s, cx| s.set_value(command, window, cx));
        self.alert_delay_input.update(cx, |s, cx| s.set_value(delay, window, cx));
        let server = self.config.integrations.ntfy.server.clone();
        self.ntfy_server_input.update(cx, |s, cx| s.set_value(server, window, cx));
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
        let notice = if command.is_empty() {
            "The external alerts are off"
        } else if self.config.alerts.command_off {
            "Saved the alert command. It is off."
        } else {
            "Saved the alert command"
        };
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

    fn set_alert_kind(&mut self, destination: Destination, kind: AlertKind, on: bool, cx: &mut Context<Self>) {
        let muted = match destination {
            Destination::Command => &mut self.config.alerts.muted,
            Destination::Telegram => &mut self.config.integrations.telegram.muted,
            Destination::Slack => &mut self.config.integrations.slack.muted,
            Destination::Ntfy => &mut self.config.integrations.ntfy.muted,
        };
        muted.retain(|k| *k != kind);
        if !on {
            muted.push(kind);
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
