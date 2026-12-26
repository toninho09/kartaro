//! The form of Slack in the page "Integrations" (G-182): the two ways to connect, the channel of the bot,
//! the test and the events.

use gpui::prelude::*;
use gpui::{AnyElement, ClipboardItem, Context, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::Input;
use gpui_component::{ActiveTheme, Disableable, Sizable, h_flex, v_flex};
use kartaro_core::config::{Destination, SlackConfig, SlackMode};
use kartaro_core::db;
use kartaro_core::integrations::slack::{API, Bot, Channel, SCOPES, SlackError, WEBHOOKS, Webhook};
use kartaro_core::secrets::{self, Secret};

use super::integrations::{disconnect_button, secret_field, test_button};
use super::{choice, hint, rows, setting_block};
use crate::app::KartaroApp;

const WEBHOOK_HELP: &str = "In api.slack.com/apps, make an app, turn on \"Incoming Webhooks\", add a webhook for a \
    channel and put its address here.";
const BOT_HELP: &str = "In api.slack.com/apps, make an app with these bot scopes, install it and put the \
    \"Bot User OAuth Token\" here. The scope groups:read is only for private channels.";
/// The most channels that the list shows. The search finds the others.
const MAX_SHOWN: usize = 8;

/// A bot token that Slack accepted, while the human selects the channel. The token is not saved before the
/// test of a channel works.
pub(in crate::app) struct Picker {
    pub(in crate::app) token: String,
    pub(in crate::app) workspace: String,
    pub(in crate::app) channels: Vec<Channel>,
}

/// The state of the form, which the file of the settings does not have.
#[derive(Default)]
pub(in crate::app) struct SlackForm {
    /// The way that the human selected. `None`: the saved one.
    pub(in crate::app) way: Option<SlackMode>,
    pub(in crate::app) picker: Option<Picker>,
    pub(in crate::app) error: Option<String>,
    /// A call to Slack runs.
    busy: bool,
    /// The number of the last call. A result of another one is too old.
    call: u64,
}

impl SlackForm {
    /// Starts a call and gives its number.
    fn start(&mut self) -> u64 {
        self.call += 1;
        self.busy = true;
        self.error = None;
        self.call
    }

    /// Drops the call that runs and the list of channels. Nothing of them stays.
    pub(in crate::app) fn cancel(&mut self) {
        self.call += 1;
        self.busy = false;
        self.picker = None;
    }

    /// Ends the call `call`. `false` when its result is too old.
    fn end(&mut self, call: u64) -> bool {
        let current = self.call == call;
        if current {
            self.busy = false;
        }
        current
    }
}

#[derive(Debug, PartialEq, Eq)]
enum View {
    Webhook,
    Token,
    Channels,
    Connected,
}

/// The part that the row shows. The list of channels is only for the bot.
fn view(way: SlackMode, saved: SlackMode, connected: bool, picking: bool) -> View {
    match way {
        SlackMode::Bot if picking => View::Channels,
        way if connected && way == saved => View::Connected,
        SlackMode::Webhook => View::Webhook,
        SlackMode::Bot => View::Token,
    }
}

/// The channels whose name has the text of the search.
fn found<'a>(channels: &'a [Channel], search: &str) -> Vec<&'a Channel> {
    let search = search.trim().trim_start_matches('#').to_lowercase();
    channels.iter().filter(|c| c.name.to_lowercase().contains(&search)).collect()
}

impl KartaroApp {
    pub(super) fn render_slack_form(&self, cx: &mut Context<Self>) -> AnyElement {
        let connected = self.config.is_connected(&self.secrets, Destination::Slack);
        let saved = self.config.integrations.slack.mode;
        let way = self.slack.way.unwrap_or(saved);
        let mut ways = h_flex().flex_wrap().gap_1();
        for (i, (value, label)) in
            [(SlackMode::Webhook, "Webhook (recommended)"), (SlackMode::Bot, "Bot")].into_iter().enumerate()
        {
            ways = ways.child(choice(("slack-way", i), label, way == value).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.slack.cancel();
                    this.slack.error = None;
                    this.slack.way = Some(value);
                    cx.notify();
                },
            )));
        }
        let ways_help = match way {
            SlackMode::Webhook => "One fixed channel.",
            SlackMode::Bot => "You choose the channel.",
        };
        let ways = setting_block("Way", Some(ways_help), ways, cx).into_any_element();
        let shown = view(way, saved, connected, self.slack.picker.is_some());
        let body = match shown {
            View::Webhook => {
                let connect = self.slack_connect("slack-webhook-connect");
                let connect =
                    connect.on_click(cx.listener(|this, _, window, cx| this.connect_slack_webhook(window, cx)));
                let field = secret_field(&self.slack_webhook_input, connect);
                setting_block("Webhook address", Some(WEBHOOK_HELP), field, cx).into_any_element()
            }
            View::Token => self.render_slack_token(cx),
            View::Channels => self.render_slack_channels(cx),
            View::Connected => self.render_slack_connected(cx),
        };
        let error = self
            .slack
            .error
            .clone()
            .map(|error| div().py_2().text_xs().text_color(cx.theme().danger).child(error).into_any_element());
        // The events are of the destination, also while a new way is not connected.
        let events = connected.then(|| self.event_switches(Destination::Slack, true, cx));
        rows([Some(ways), Some(body), error].into_iter().flatten().chain(events.into_iter().flatten()), cx)
    }

    fn slack_connect(&self, id: &'static str) -> Button {
        let label = if self.slack.busy { "Connecting…" } else { "Connect" };
        Button::new(id).label(label).outline().small().disabled(self.slack.busy)
    }

    fn render_slack_token(&self, cx: &mut Context<Self>) -> AnyElement {
        let scopes = SCOPES.join(", ");
        let copy = Button::new("slack-scopes-copy").label("Copy").ghost().small();
        let copy = copy.on_click(cx.listener(|this, _, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(SCOPES.join(",")));
            this.notice("Copied the scopes", cx);
        }));
        let mono = cx.theme().mono_font_family.clone();
        let connect = self.slack_connect("slack-bot-connect");
        let connect = connect.on_click(cx.listener(|this, _, window, cx| this.connect_slack_bot(window, cx)));
        let field = v_flex()
            .gap_2()
            .child(h_flex().gap_2().items_center().child(div().text_xs().font_family(mono).child(scopes)).child(copy))
            .child(secret_field(&self.slack_token_input, connect));
        setting_block("Bot token", Some(BOT_HELP), field, cx).into_any_element()
    }

    fn render_slack_channels(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(picker) = &self.slack.picker else { return div().into_any_element() };
        let channels = found(&picker.channels, &self.slack_search_input.read(cx).value());
        let more = channels.len().saturating_sub(MAX_SHOWN);
        let list =
            v_flex().items_start().children(channels.into_iter().take(MAX_SHOWN).enumerate().map(|(i, c)| {
                let label = if c.private { format!("#{} (private)", c.name) } else { format!("#{}", c.name) };
                let channel = c.clone();
                Button::new(("slack-channel", i)).label(label).ghost().small().disabled(self.slack.busy).on_click(
                    cx.listener(move |this, _, window, cx| this.pick_slack_channel(channel.clone(), window, cx)),
                )
            }));
        let refresh = Button::new("slack-refresh").label("Refresh").outline().small().disabled(self.slack.busy);
        let refresh = refresh.on_click(cx.listener(|this, _, window, cx| this.refresh_slack_channels(window, cx)));
        let cancel = Button::new("slack-cancel").label("Cancel").ghost().small();
        let cancel = cancel.on_click(cx.listener(|this, _, _, cx| {
            this.slack.cancel();
            this.slack.error = None;
            cx.notify();
        }));
        v_flex()
            .gap_2()
            .py_2()
            .child(div().text_sm().child(format!("Workspace: {}", picker.workspace)))
            .child(hint("Invite the bot to the channel first: type /invite @<name of the bot> there.", cx))
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(Input::new(&self.slack_search_input)))
                    .child(refresh)
                    .child(cancel),
            )
            .child(list)
            .when(picker.channels.is_empty(), |d| d.child(hint("Slack gave no channel.", cx)))
            .when(more > 0, |d| d.child(hint(format!("{more} more channels. Type to search."), cx)))
            .when(self.slack.busy, |d| d.child(hint("Waiting for Slack…", cx)))
            .into_any_element()
    }

    fn render_slack_connected(&self, cx: &mut Context<Self>) -> AnyElement {
        let config = &self.config.integrations.slack;
        let bot = config.mode == SlackMode::Bot;
        let channel = if config.channel_name.is_empty() { &config.channel_id } else { &config.channel_name };
        let text = match config.mode {
            SlackMode::Webhook => "Connected with a webhook".to_string(),
            SlackMode::Bot if config.workspace.is_empty() => format!("Connected with a bot · #{channel}"),
            SlackMode::Bot => format!("Connected with a bot · {} · #{channel}", config.workspace),
        };
        let test = test_button("slack-test", self.slack.busy)
            .on_click(cx.listener(|this, _, window, cx| this.test_slack(window, cx)));
        let change = bot.then(|| {
            Button::new("slack-change")
                .label("Change the channel")
                .outline()
                .small()
                .disabled(self.slack.busy)
                .on_click(cx.listener(|this, _, window, cx| this.refresh_slack_channels(window, cx)))
        });
        let disconnect = disconnect_button("slack-disconnect").on_click(cx.listener(|this, _, window, cx| {
            let note = "This deletes the secret of Slack from this computer.";
            let run = |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| this.disconnect_slack(cx);
            this.ask_delete("Disconnect Slack?", note, "Disconnect", run, window, cx);
        }));
        v_flex()
            .gap_2()
            .py_2()
            .child(div().text_sm().child(text))
            .child(h_flex().flex_wrap().gap_1().child(test).children(change).child(disconnect))
            .into_any_element()
    }

    /// Runs `work` out of the thread of the interface. `done` gets its result, when it is not too old.
    fn call_slack<T: Send + 'static>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        work: impl FnOnce() -> Result<T, SlackError> + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let call = self.slack.start();
        cx.notify();
        let work = cx.background_spawn(async move { work() });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if !this.slack.end(call) {
                    return;
                }
                cx.notify();
                match result {
                    Ok(value) => done(this, value, window, cx),
                    Err(e) => this.slack.error = Some(e.to_string()),
                }
            });
        })
        .detach();
    }

    /// Sends a test, and saves the address only when it works.
    pub(in crate::app) fn connect_slack_webhook(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.slack_webhook_input.read(cx).value().trim().to_string();
        if url.is_empty() || self.slack.busy {
            return;
        }
        let test = url.clone();
        let work = move || Webhook::new(WEBHOOKS, &test)?.send_test();
        self.call_slack(window, cx, work, move |this, (), window, cx| {
            let config = SlackConfig { mode: SlackMode::Webhook, ..this.new_slack_config() };
            this.save_slack(Secret::SlackWebhook, &url, config, window, cx);
        });
    }

    /// Checks the token and reads the channels of the bot.
    pub(in crate::app) fn connect_slack_bot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let token = self.slack_token_input.read(cx).value().trim().to_string();
        if !token.is_empty() && !self.slack.busy {
            self.read_slack_channels(token, window, cx);
        }
    }

    /// Reads the channels again, with the token of the list or with the saved one.
    fn refresh_slack_channels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let token = match &self.slack.picker {
            Some(picker) => Some(picker.token.clone()),
            None => self.secrets.get(Secret::SlackBotToken).map(String::from),
        };
        if let Some(token) = token {
            self.read_slack_channels(token, window, cx);
        }
    }

    fn read_slack_channels(&mut self, token: String, window: &mut Window, cx: &mut Context<Self>) {
        let work = move || {
            let bot = Bot::new(API, &token)?;
            let workspace = bot.workspace()?;
            let channels = bot.channels()?;
            Ok(Picker { token, workspace, channels })
        };
        self.call_slack(window, cx, work, |this, picker, window, cx| {
            this.slack.picker = Some(picker);
            for input in [&this.slack_token_input, &this.slack_search_input] {
                input.update(cx, |s, cx| s.set_value("", window, cx));
            }
        });
    }

    /// Sends a test to the channel, and saves it only when it works.
    fn pick_slack_channel(&mut self, channel: Channel, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = &self.slack.picker else { return };
        if self.slack.busy {
            return;
        }
        let (token, workspace) = (picker.token.clone(), picker.workspace.clone());
        let (test, id) = (token.clone(), channel.id.clone());
        let work = move || Bot::new(API, &test)?.send_test(&id);
        self.call_slack(window, cx, work, move |this, (), window, cx| {
            let config = SlackConfig {
                mode: SlackMode::Bot,
                channel_id: channel.id,
                channel_name: channel.name,
                workspace,
                ..this.new_slack_config()
            };
            this.save_slack(Secret::SlackBotToken, &token, config, window, cx);
        });
    }

    /// The settings of a new connection: on, with the events of the last one.
    fn new_slack_config(&self) -> SlackConfig {
        SlackConfig { enabled: true, muted: self.config.integrations.slack.muted.clone(), ..Default::default() }
    }

    /// Saves a connection that works. The secret of the other way goes away only now.
    fn save_slack(
        &mut self,
        secret: Secret,
        value: &str,
        config: SlackConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let other = match config.mode {
            SlackMode::Webhook => Secret::SlackBotToken,
            SlackMode::Bot => Secret::SlackWebhook,
        };
        let dir = db::home_dir();
        if let Err(e) = secrets::set(&dir, secret, value).and_then(|()| secrets::remove(&dir, other)) {
            self.slack.error = Some(e.to_string());
            return;
        }
        self.config.integrations.slack = config;
        self.slack.picker = None;
        self.slack.way = None;
        for input in [&self.slack_webhook_input, &self.slack_token_input] {
            input.update(cx, |s, cx| s.set_value("", window, cx));
        }
        self.save_config(cx);
        self.reload_integrations();
        self.notice("Test alert sent. Slack is connected.", cx);
    }

    /// Sends a test with the saved connection.
    fn test_slack(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let config = self.config.integrations.slack.clone();
        let secret = match config.mode {
            SlackMode::Webhook => Secret::SlackWebhook,
            SlackMode::Bot => Secret::SlackBotToken,
        };
        let Some(secret) = self.secrets.get(secret).map(String::from) else { return };
        let work = move || match config.mode {
            SlackMode::Webhook => Webhook::new(WEBHOOKS, &secret)?.send_test(),
            SlackMode::Bot => Bot::new(API, &secret)?.send_test(&config.channel_id),
        };
        self.call_slack(window, cx, work, |this, (), _, cx| this.notice("Test alert sent", cx));
    }

    fn disconnect_slack(&mut self, cx: &mut Context<Self>) {
        let dir = db::home_dir();
        let removed =
            secrets::remove(&dir, Secret::SlackWebhook).and_then(|()| secrets::remove(&dir, Secret::SlackBotToken));
        if let Err(e) = removed {
            return self.error(e.to_string(), cx);
        }
        let muted = std::mem::take(&mut self.config.integrations.slack.muted);
        self.config.integrations.slack = SlackConfig { muted, ..Default::default() };
        self.slack.cancel();
        self.slack.way = None;
        self.slack.error = None;
        self.save_config(cx);
        self.reload_integrations();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_part_of_the_row() {
        use SlackMode::{Bot, Webhook};
        assert_eq!(view(Webhook, Webhook, false, false), View::Webhook);
        assert_eq!(view(Bot, Webhook, false, false), View::Token);
        assert_eq!(view(Bot, Webhook, false, true), View::Channels);
        assert_eq!(view(Webhook, Webhook, true, false), View::Connected);
        assert_eq!(view(Bot, Webhook, true, false), View::Token);
        assert_eq!(view(Bot, Bot, true, false), View::Connected);
        assert_eq!(view(Bot, Bot, true, true), View::Channels);
        assert_eq!(view(Webhook, Bot, true, false), View::Webhook);
    }

    #[test]
    fn an_old_call_does_not_count() {
        let mut form = SlackForm::default();
        let first = form.start();
        form.cancel();
        assert!(!form.end(first) && !form.busy);
        let second = form.start();
        assert!(!form.end(first) && form.busy);
        assert!(form.end(second) && !form.busy);
    }

    #[test]
    fn the_search_of_the_channels() {
        let channel = |name: &str| Channel { id: name.into(), name: name.into(), private: false };
        let all = [channel("alerts"), channel("general")];
        assert_eq!(found(&all, "").len(), 2);
        assert_eq!(found(&all, " #ALE ")[0].name, "alerts");
    }
}
