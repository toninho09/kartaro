//! The form of ntfy in the page "Integrations" (G-183): the server, the topic, the token, the test and the
//! events.

use gpui::prelude::*;
use gpui::{AnyElement, ClipboardItem, Context, Entity, Window, div};
use gpui_component::button::Button;
use gpui_component::input::{Input, InputState};
use gpui_component::{ActiveTheme, Disableable, Sizable, h_flex, v_flex};
use kartaro_app::integrations::{
    Connection, HTTP_WARNING, Services, TOKEN_HELP, TOPIC_HELP, connected_text, disconnect, disconnect_text,
    unencrypted,
};
use kartaro_core::config::Destination;
use kartaro_core::integrations::ntfy::random_topic;
use kartaro_core::secrets::Secret;
use kartaro_core::{Error, db};

use super::integrations::{disconnect_button, secret_field, test_button};
use super::{hint, rows, setting_block};
use crate::app::KartaroApp;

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
            let note = disconnect_text(Destination::Ntfy);
            let run = |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| this.disconnect_ntfy(window, cx);
            this.ask_delete("Disconnect ntfy?", note, "Disconnect", run, window, cx);
        }));
        v_flex()
            .gap_2()
            .py_2()
            .child(div().text_sm().child(connected_text(&self.config, &self.secrets, Destination::Ntfy)))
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
        let text = |input: &Entity<InputState>| input.read(cx).value().to_string();
        let topic = text(&self.ntfy_topic_input);
        if topic.trim().is_empty() || self.ntfy.busy {
            return;
        }
        let new = Connection::ntfy(&text(&self.ntfy_server_input), &topic, &text(&self.ntfy_token_input));
        let test = new.clone();
        let work = move || test.test(&Services::default());
        self.call_ntfy(window, cx, work, move |this, (), window, cx| {
            if let Err(e) = new.save(&db::home_dir(), &mut this.config) {
                this.ntfy.error = Some(e.to_string());
                return;
            }
            this.clear_ntfy_fields(window, cx);
            this.save_config(cx);
            this.reload_integrations();
            this.notice("Test alert sent. ntfy is connected.", cx);
        });
    }

    /// Sends a test with the saved connection.
    fn test_ntfy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(saved) = Connection::saved(&self.config, &self.secrets, Destination::Ntfy) else { return };
        let work = move || saved.test(&Services::default());
        self.call_ntfy(window, cx, work, |this, (), _, cx| this.notice("Test alert sent", cx));
    }

    fn call_ntfy(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        work: impl FnOnce() -> Result<(), Error> + Send + 'static,
        done: impl FnOnce(&mut Self, (), &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.call_service(|this| &mut this.ntfy, window, cx, work, done);
    }

    fn disconnect_ntfy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(e) = disconnect(&db::home_dir(), &mut self.config, Destination::Ntfy) {
            return self.error(e.to_string(), cx);
        }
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
