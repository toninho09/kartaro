//! The form of Slack in the page "Integrations" (G-182): the two ways to connect, the channel of the bot,
//! the test and the events.

use gpui::prelude::*;
use gpui::{AnyElement, ClipboardItem, Context, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::Input;
use gpui_component::{ActiveTheme, Disableable, Sizable, h_flex, v_flex};
use kartaro_app::integrations::{
    BOT_HELP, Connection, Services, SlackBot, WAYS, WEBHOOK_HELP, channel_label, connected_text, disconnect,
    disconnect_text,
};
use kartaro_core::config::{Destination, SlackMode};
use kartaro_core::integrations::slack::{Channel, SCOPES};
use kartaro_core::secrets::Secret;
use kartaro_core::{Error, db};

use super::integrations::{Calls, disconnect_button, secret_field, test_button};
use super::{choice, hint, rows, setting_block};
use crate::app::KartaroApp;

/// The most channels that the list shows. The search finds the others.
const MAX_SHOWN: usize = 8;

/// The state of the form, which the file of the settings does not have.
#[derive(Default)]
pub(in crate::app) struct SlackForm {
    /// The way that the human selected. `None`: the saved one.
    pub(in crate::app) way: Option<SlackMode>,
    pub(in crate::app) picker: Option<SlackBot>,
    pub(in crate::app) calls: Calls,
}

impl SlackForm {
    /// Drops the call that runs and the list of channels. Nothing of them stays.
    pub(in crate::app) fn cancel(&mut self) {
        self.calls.cancel();
        self.picker = None;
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
        for (i, (value, label, _)) in WAYS.into_iter().enumerate() {
            ways = ways.child(choice(("slack-way", i), label, way == value).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.slack.cancel();
                    this.slack.calls.error = None;
                    this.slack.way = Some(value);
                    cx.notify();
                },
            )));
        }
        let ways_help = WAYS.into_iter().find(|(value, ..)| *value == way).map_or("", |(.., help)| help);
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
            .calls
            .error
            .clone()
            .map(|error| div().py_2().text_xs().text_color(cx.theme().danger).child(error).into_any_element());
        // The events are of the destination, also while a new way is not connected.
        let events = connected.then(|| self.event_switches(Destination::Slack, true, cx));
        rows([Some(ways), Some(body), error].into_iter().flatten().chain(events.into_iter().flatten()), cx)
    }

    fn slack_connect(&self, id: &'static str) -> Button {
        let label = if self.slack.calls.busy { "Connecting…" } else { "Connect" };
        Button::new(id).label(label).outline().small().disabled(self.slack.calls.busy)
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
                let label = channel_label(c);
                let channel = c.clone();
                Button::new(("slack-channel", i)).label(label).ghost().small().disabled(self.slack.calls.busy).on_click(
                    cx.listener(move |this, _, window, cx| this.pick_slack_channel(channel.clone(), window, cx)),
                )
            }));
        let refresh = Button::new("slack-refresh").label("Refresh").outline().small().disabled(self.slack.calls.busy);
        let refresh = refresh.on_click(cx.listener(|this, _, window, cx| this.refresh_slack_channels(window, cx)));
        let cancel = Button::new("slack-cancel").label("Cancel").ghost().small();
        let cancel = cancel.on_click(cx.listener(|this, _, _, cx| {
            this.slack.cancel();
            this.slack.calls.error = None;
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
            .when(self.slack.calls.busy, |d| d.child(hint("Waiting for Slack…", cx)))
            .into_any_element()
    }

    fn render_slack_connected(&self, cx: &mut Context<Self>) -> AnyElement {
        let config = &self.config.integrations.slack;
        let bot = config.mode == SlackMode::Bot;
        let text = connected_text(&self.config, &self.secrets, Destination::Slack);
        let test = test_button("slack-test", self.slack.calls.busy)
            .on_click(cx.listener(|this, _, window, cx| this.test_slack(window, cx)));
        let change = bot.then(|| {
            Button::new("slack-change")
                .label("Change the channel")
                .outline()
                .small()
                .disabled(self.slack.calls.busy)
                .on_click(cx.listener(|this, _, window, cx| this.refresh_slack_channels(window, cx)))
        });
        let disconnect = disconnect_button("slack-disconnect").on_click(cx.listener(|this, _, window, cx| {
            let note = disconnect_text(Destination::Slack);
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

    fn call_slack<T: Send + 'static>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        work: impl FnOnce() -> Result<T, Error> + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.call_service(|this| &mut this.slack.calls, window, cx, work, done);
    }

    /// Sends a test, and saves the address only when it works.
    pub(in crate::app) fn connect_slack_webhook(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.slack_webhook_input.read(cx).value().trim().to_string();
        if url.is_empty() || self.slack.calls.busy {
            return;
        }
        self.try_slack(Connection::SlackWebhook { url }, window, cx);
    }

    /// Checks the token and reads the channels of the bot.
    pub(in crate::app) fn connect_slack_bot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let token = self.slack_token_input.read(cx).value().trim().to_string();
        if !token.is_empty() && !self.slack.calls.busy {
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
        let work = move || SlackBot::read(&Services::default(), token);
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
        if self.slack.calls.busy {
            return;
        }
        let new = picker.clone().connection(channel);
        self.try_slack(new, window, cx);
    }

    /// Sends a test, and saves the connection only when it works.
    fn try_slack(&mut self, new: Connection, window: &mut Window, cx: &mut Context<Self>) {
        let test = new.clone();
        let work = move || test.test(&Services::default());
        self.call_slack(window, cx, work, move |this, (), window, cx| {
            if let Err(e) = new.save(&db::home_dir(), &mut this.config) {
                this.slack.calls.error = Some(e.to_string());
                return;
            }
            this.slack.picker = None;
            this.slack.way = None;
            for input in [&this.slack_webhook_input, &this.slack_token_input] {
                input.update(cx, |s, cx| s.set_value("", window, cx));
            }
            this.save_config(cx);
            this.reload_integrations();
            this.notice("Test alert sent. Slack is connected.", cx);
        });
    }

    /// Sends a test with the saved connection.
    fn test_slack(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(saved) = Connection::saved(&self.config, &self.secrets, Destination::Slack) else { return };
        let work = move || saved.test(&Services::default());
        self.call_slack(window, cx, work, |this, (), _, cx| this.notice("Test alert sent", cx));
    }

    fn disconnect_slack(&mut self, cx: &mut Context<Self>) {
        if let Err(e) = disconnect(&db::home_dir(), &mut self.config, Destination::Slack) {
            return self.error(e.to_string(), cx);
        }
        self.slack.cancel();
        self.slack.way = None;
        self.slack.calls.error = None;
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
    fn the_search_of_the_channels() {
        let channel = |name: &str| Channel { id: name.into(), name: name.into(), private: false };
        let all = [channel("alerts"), channel("general")];
        assert_eq!(found(&all, "").len(), 2);
        assert_eq!(found(&all, " #ALE ")[0].name, "alerts");
    }
}
