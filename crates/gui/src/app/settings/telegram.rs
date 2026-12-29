//! The form of Telegram in the page "Integrations" (G-181): the connection to a chat, the test and the
//! events.
//! Doc: docs/gui/settings/general.md

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::prelude::*;
use gpui::{AnyElement, ClipboardItem, Context, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, Disableable, Sizable, h_flex, v_flex};
use kartaro_core::config::{Destination, TelegramConfig};
use kartaro_core::db;
use kartaro_core::integrations::telegram::{API, Bot, Link, TelegramError};
use kartaro_core::secrets::{self, Secret};

use super::integrations::{disconnect_button, secret_field, test_button};
use super::{hint, rows, setting_block};
use crate::app::KartaroApp;

const TOKEN_HELP: &str = "Make a bot with @BotFather in Telegram, then put its token here.";

/// Where the connection is. The saved settings say if a chat is connected.
#[derive(Default)]
pub(in crate::app) enum Step {
    #[default]
    Idle,
    /// The check of the token runs.
    Checking,
    /// The bot waits for the message of the user. The token is not saved before it comes.
    Waiting(Link),
}

/// The state of the form, which the file of the settings does not have.
#[derive(Default)]
pub(in crate::app) struct TelegramForm {
    pub(in crate::app) step: Step,
    /// The flag of the connection that runs. A result of another one is too old.
    cancel: Arc<AtomicBool>,
    testing: bool,
    pub(in crate::app) error: Option<String>,
}

impl TelegramForm {
    /// Starts a connection and gives its flag.
    fn start(&mut self) -> Arc<AtomicBool> {
        self.cancel();
        self.step = Step::Checking;
        self.error = None;
        self.cancel = Arc::default();
        self.cancel.clone()
    }

    /// Stops the connection that runs. Nothing of it stays.
    pub(in crate::app) fn cancel(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.step = Step::Idle;
    }

    fn is_current(&self, flag: &Arc<AtomicBool>) -> bool {
        Arc::ptr_eq(&self.cancel, flag) && !flag.load(Ordering::Relaxed)
    }

    fn fail(&mut self, error: impl ToString) {
        self.step = Step::Idle;
        self.error = Some(error.to_string());
    }
}

impl KartaroApp {
    pub(super) fn render_telegram_form(&self, cx: &mut Context<Self>) -> AnyElement {
        let connected = self.config.is_connected(&self.secrets, Destination::Telegram);
        let form = &self.telegram;
        let top = match &form.step {
            _ if connected => self.render_telegram_connected(cx),
            Step::Waiting(link) => self.render_telegram_waiting(link, cx),
            step => {
                let checking = matches!(step, Step::Checking);
                let connect = Button::new("telegram-connect")
                    .label(if checking { "Checking…" } else { "Connect" })
                    .outline()
                    .small()
                    .disabled(checking)
                    .on_click(cx.listener(|this, _, window, cx| this.connect_telegram(window, cx)));
                let field = secret_field(&self.telegram_token_input, connect);
                setting_block("Bot token", Some(TOKEN_HELP), field, cx).into_any_element()
            }
        };
        let error = form
            .error
            .clone()
            .map(|error| div().py_2().text_xs().text_color(cx.theme().danger).child(error).into_any_element());
        let events = connected.then(|| self.event_switches(Destination::Telegram, true, cx));
        rows([Some(top), error].into_iter().flatten().chain(events.into_iter().flatten()), cx)
    }

    fn render_telegram_waiting(&self, link: &Link, cx: &mut Context<Self>) -> AnyElement {
        let url = link.url.clone();
        let open = Button::new("telegram-open").label("Open Telegram").primary().small();
        let open = open.on_click(move |_, _, cx| cx.open_url(&url));
        let start = format!("/start {}", link.code);
        let copy = Button::new("telegram-copy").label("Copy").ghost().small();
        let text = start.clone();
        let copy = copy.on_click(cx.listener(move |this, _, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            this.notice("Copied the message", cx);
        }));
        let cancel = Button::new("telegram-cancel").label("Cancel").outline().small();
        let cancel = cancel.on_click(cx.listener(|this, _, _, cx| {
            this.telegram.cancel();
            cx.notify();
        }));
        let mono = cx.theme().mono_font_family.clone();
        v_flex()
            .gap_2()
            .py_2()
            .child(div().text_sm().child(format!("Bot @{}", link.bot)))
            .child(h_flex().child(open))
            .child(hint("Or send this message to the bot, from another device or in a group:", cx))
            .child(h_flex().gap_2().items_center().child(div().text_xs().font_family(mono).child(start)).child(copy))
            .child(h_flex().gap_2().items_center().child(hint("Waiting for your message…", cx)).child(cancel))
            .into_any_element()
    }

    fn render_telegram_connected(&self, cx: &mut Context<Self>) -> AnyElement {
        let config = &self.config.integrations.telegram;
        let chat = if config.chat_name.is_empty() { &config.chat_id } else { &config.chat_name };
        let text = match config.bot_name.as_str() {
            "" => format!("Chat: {chat}"),
            bot => format!("Bot @{bot} · Chat: {chat}"),
        };
        let test = test_button("telegram-test", self.telegram.testing)
            .on_click(cx.listener(|this, _, _, cx| this.test_telegram(cx)));
        let disconnect = disconnect_button("telegram-disconnect").on_click(cx.listener(|this, _, window, cx| {
            let note = "This deletes the token of the bot from this computer.";
            let run = |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| this.disconnect_telegram(cx);
            this.ask_delete("Disconnect Telegram?", note, "Disconnect", run, window, cx);
        }));
        v_flex()
            .gap_2()
            .py_2()
            .child(div().text_sm().child(text))
            .child(h_flex().gap_1().child(test).child(disconnect))
            .into_any_element()
    }

    /// Checks the token, shows the link and waits for the chat, out of the thread of the interface.
    pub(in crate::app) fn connect_telegram(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let token = self.telegram_token_input.read(cx).value().trim().to_string();
        if token.is_empty() || !matches!(self.telegram.step, Step::Idle) {
            return;
        }
        let flag = self.telegram.start();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let checked = cx
                .background_spawn(async move {
                    let bot = Bot::new(API, &token)?;
                    let link = bot.link()?;
                    Ok::<_, TelegramError>((bot, link, token))
                })
                .await;
            let started = this.update_in(cx, |this, window, cx| {
                if !this.telegram.is_current(&flag) {
                    return None;
                }
                cx.notify();
                match checked {
                    Ok((bot, link, token)) => {
                        this.telegram_token_input.update(cx, |s, cx| s.set_value("", window, cx));
                        this.telegram.step = Step::Waiting(link.clone());
                        Some((bot, link, token))
                    }
                    Err(e) => {
                        this.telegram.fail(e);
                        None
                    }
                }
            });
            let Ok(Some((bot, link, token))) = started else { return };
            let (name, cancel) = (link.bot.clone(), flag.clone());
            let chat = cx.background_spawn(async move { bot.wait_chat(&link, &cancel) }).await;
            let _ = this.update(cx, |this, cx| {
                if !this.telegram.is_current(&flag) {
                    return;
                }
                cx.notify();
                let chat = match chat {
                    Ok(chat) => chat,
                    Err(e) => return this.telegram.fail(e),
                };
                if let Err(e) = secrets::set(&db::home_dir(), Secret::TelegramToken, &token) {
                    return this.telegram.fail(e);
                }
                this.telegram.step = Step::Idle;
                let config = &mut this.config.integrations.telegram;
                config.enabled = true;
                config.chat_id = chat.id;
                config.chat_name = chat.name;
                config.bot_name = name;
                this.save_config(cx);
                this.reload_integrations();
                this.test_telegram(cx);
            });
        })
        .detach();
    }

    /// Sends a test to the saved chat.
    fn test_telegram(&mut self, cx: &mut Context<Self>) {
        let Some(token) = self.secrets.get(Secret::TelegramToken).map(String::from) else { return };
        let chat = self.config.integrations.telegram.chat_id.clone();
        self.telegram.testing = true;
        self.telegram.error = None;
        cx.notify();
        let send = cx.background_spawn(async move { Bot::new(API, &token)?.send_test(&chat) });
        cx.spawn(async move |this, cx| {
            let result = send.await;
            let _ = this.update(cx, |this, cx| {
                this.telegram.testing = false;
                match result {
                    Ok(()) => this.notice("Test alert sent", cx),
                    Err(e) => this.telegram.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn disconnect_telegram(&mut self, cx: &mut Context<Self>) {
        if let Err(e) = secrets::remove(&db::home_dir(), Secret::TelegramToken) {
            return self.error(e.to_string(), cx);
        }
        let muted = std::mem::take(&mut self.config.integrations.telegram.muted);
        self.config.integrations.telegram = TelegramConfig { muted, ..Default::default() };
        self.telegram.error = None;
        self.save_config(cx);
        self.reload_integrations();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_canceled_or_old_connection_does_not_count() {
        let mut form = TelegramForm::default();
        let first = form.start();
        assert!(form.is_current(&first) && matches!(form.step, Step::Checking));
        form.cancel();
        assert!(!form.is_current(&first) && first.load(Ordering::Relaxed));
        assert!(matches!(form.step, Step::Idle));
        let second = form.start();
        let third = form.start();
        assert!(!form.is_current(&second) && form.is_current(&third));
        form.fail("no");
        assert_eq!(form.error.as_deref(), Some("no"));
        assert!(matches!(form.step, Step::Idle));
        form.start();
        assert!(form.error.is_none());
    }
}
