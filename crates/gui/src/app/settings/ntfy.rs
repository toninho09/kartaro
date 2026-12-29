//! The form of ntfy in the page "Integrations" (G-183): the server, the topic, the token, the test and the
//! events.
//! Doc: docs/gui/settings/general.md

use gpui::prelude::*;
use gpui::{AnyElement, ClipboardItem, Context, Window, div};
use gpui_component::button::Button;
use gpui_component::input::Input;
use gpui_component::{ActiveTheme, Disableable, Sizable, h_flex, v_flex};
use kartaro_core::config::{Destination, NtfyConfig};
use kartaro_core::db;
use kartaro_core::integrations::ntfy::{Ntfy, NtfyError, random_topic};
use kartaro_core::secrets::{self, Secret};

use super::integrations::{disconnect_button, secret_field, test_button};
use super::{hint, rows, setting_block};
use crate::app::KartaroApp;

const TOPIC_HELP: &str = "On a public server, each person who knows the topic can read the alerts. Subscribe to \
    the same topic in the ntfy app of the phone.";
const TOKEN_HELP: &str = "Optional: only for a server or a topic that asks for one.";
const HTTP_WARNING: &str = "With http://, the topic, the token and the alerts go with no encryption.";

/// `true` when the address of the server has no encryption.
fn unencrypted(server: &str) -> bool {
    server.trim().starts_with("http://")
}

impl KartaroApp {
    pub(super) fn render_ntfy_form(&self, cx: &mut Context<Self>) -> AnyElement {
        let connected = self.config.is_connected(&self.secrets, Destination::Ntfy);
        let body = if connected { self.render_ntfy_connected(cx) } else { self.render_ntfy_setup(cx) };
        let error = self
            .ntfy
            .error
            .clone()
            .map(|error| div().py_2().text_xs().text_color(cx.theme().danger).child(error).into_any_element());
        let events = connected.then(|| self.event_switches(Destination::Ntfy, true, cx));
        rows([Some(body), error].into_iter().flatten().chain(events.into_iter().flatten()), cx)
    }

    fn render_ntfy_setup(&self, cx: &mut Context<Self>) -> AnyElement {
        let server = v_flex()
            .gap_1()
            .child(Input::new(&self.ntfy_server_input))
            .when(unencrypted(&self.ntfy_server_input.read(cx).value()), |d| d.child(hint(HTTP_WARNING, cx)));
        let generate = Button::new("ntfy-generate").label("Generate").outline().small();
        let generate = generate.on_click(cx.listener(|this, _, window, cx| this.generate_ntfy_topic(window, cx)));
        let topic = secret_field(&self.ntfy_topic_input, generate);
        let label = if self.ntfy.busy { "Connecting…" } else { "Connect" };
        let connect = Button::new("ntfy-connect").label(label).outline().small().disabled(self.ntfy.busy);
        let connect = connect.on_click(cx.listener(|this, _, window, cx| this.connect_ntfy(window, cx)));
        let token = secret_field(&self.ntfy_token_input, connect);
        v_flex()
            .child(setting_block("Server", None, server, cx))
            .child(setting_block("Topic", Some(TOPIC_HELP), topic, cx))
            .child(setting_block("Access token", Some(TOKEN_HELP), token, cx))
            .into_any_element()
    }

    fn render_ntfy_connected(&self, cx: &mut Context<Self>) -> AnyElement {
        let server = &self.config.integrations.ntfy.server;
        let token = if self.secrets.get(Secret::NtfyToken).is_some() { " with an access token" } else { "" };
        // The page does not print the topic: it is a secret.
        let copy = Button::new("ntfy-copy-topic").label("Copy the topic").outline().small();
        let copy = copy.on_click(cx.listener(|this, _, _, cx| {
            let Some(topic) = this.secrets.get(Secret::NtfyTopic).map(String::from) else { return };
            cx.write_to_clipboard(ClipboardItem::new_string(topic));
            this.notice("Copied the topic", cx);
        }));
        let test = test_button("ntfy-test", self.ntfy.busy)
            .on_click(cx.listener(|this, _, window, cx| this.test_ntfy(window, cx)));
        let disconnect = disconnect_button("ntfy-disconnect").on_click(cx.listener(|this, _, window, cx| {
            let note = "This deletes the topic and the token of ntfy from this computer.";
            let run = |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| this.disconnect_ntfy(window, cx);
            this.ask_delete("Disconnect ntfy?", note, "Disconnect", run, window, cx);
        }));
        v_flex()
            .gap_2()
            .py_2()
            .child(div().text_sm().child(format!("Connected to {server}{token}")))
            .when(unencrypted(server), |d| d.child(hint(HTTP_WARNING, cx)))
            .child(h_flex().flex_wrap().gap_1().child(copy).child(test).child(disconnect))
            .into_any_element()
    }

    fn generate_ntfy_topic(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match random_topic() {
            Ok(topic) => self.ntfy_topic_input.update(cx, |s, cx| s.set_value(topic, window, cx)),
            Err(e) => self.ntfy.error = Some(e.to_string()),
        }
        cx.notify();
    }

    /// Sends a test, and saves the connection only when it works.
    pub(in crate::app) fn connect_ntfy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let server = self.ntfy_server_input.read(cx).value().trim().trim_end_matches('/').to_string();
        let topic = self.ntfy_topic_input.read(cx).value().trim().to_string();
        let token = self.ntfy_token_input.read(cx).value().trim().to_string();
        if topic.is_empty() || self.ntfy.busy {
            return;
        }
        let server = if server.is_empty() { NtfyConfig::default().server } else { server };
        let (to, name, key) = (server.clone(), topic.clone(), token.clone());
        let work = move || Ntfy::new(&to, &name, Some(&key))?.send_test();
        self.call_ntfy(window, cx, work, move |this, (), window, cx| {
            let dir = db::home_dir();
            // An empty token removes the one of an old connection.
            let saved = secrets::set(&dir, Secret::NtfyToken, &token)
                .and_then(|()| secrets::set(&dir, Secret::NtfyTopic, &topic));
            if let Err(e) = saved {
                this.ntfy.error = Some(e.to_string());
                return;
            }
            let muted = std::mem::take(&mut this.config.integrations.ntfy.muted);
            this.config.integrations.ntfy = NtfyConfig { enabled: true, muted, server };
            this.clear_ntfy_fields(window, cx);
            this.save_config(cx);
            this.reload_integrations();
            this.notice("Test alert sent. ntfy is connected.", cx);
        });
    }

    /// Sends a test with the saved connection.
    fn test_ntfy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let server = self.config.integrations.ntfy.server.clone();
        let Some(topic) = self.secrets.get(Secret::NtfyTopic).map(String::from) else { return };
        let token = self.secrets.get(Secret::NtfyToken).map(String::from);
        let work = move || Ntfy::new(&server, &topic, token.as_deref())?.send_test();
        self.call_ntfy(window, cx, work, |this, (), _, cx| this.notice("Test alert sent", cx));
    }

    fn call_ntfy(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        work: impl FnOnce() -> Result<(), NtfyError> + Send + 'static,
        done: impl FnOnce(&mut Self, (), &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.call_service(|this| &mut this.ntfy, window, cx, work, done);
    }

    fn disconnect_ntfy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dir = db::home_dir();
        let removed = secrets::remove(&dir, Secret::NtfyTopic).and_then(|()| secrets::remove(&dir, Secret::NtfyToken));
        if let Err(e) = removed {
            return self.error(e.to_string(), cx);
        }
        let muted = std::mem::take(&mut self.config.integrations.ntfy.muted);
        self.config.integrations.ntfy = NtfyConfig { muted, ..Default::default() };
        self.ntfy.cancel();
        self.ntfy.error = None;
        self.clear_ntfy_fields(window, cx);
        self.save_config(cx);
        self.reload_integrations();
        cx.notify();
    }

    /// Empties the secrets of the form and shows the saved server.
    fn clear_ntfy_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for input in [&self.ntfy_topic_input, &self.ntfy_token_input] {
            input.update(cx, |s, cx| s.set_value("", window, cx));
        }
        let server = self.config.integrations.ntfy.server.clone();
        self.ntfy_server_input.update(cx, |s, cx| s.set_value(server, window, cx));
    }
}

#[cfg(test)]
mod tests {
    use super::super::integrations::Calls;
    use super::*;

    #[test]
    fn the_warning_of_a_server_with_no_encryption() {
        assert!(unencrypted(" http://ntfy.lan"));
        assert!(!unencrypted("https://ntfy.sh"));
        assert!(!unencrypted(""));
    }

    #[test]
    fn an_old_call_does_not_count() {
        let mut calls = Calls::default();
        let first = calls.start();
        calls.cancel();
        assert!(!calls.end(first) && !calls.busy);
        let second = calls.start();
        assert!(!calls.end(first) && calls.busy);
        assert!(calls.end(second) && !calls.busy);
    }
}
