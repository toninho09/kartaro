//! The settings of Kartaro: what the browser changes, what it only shows, and the connections of the alerts.

use std::sync::Mutex;

use kartaro_core::config::{self, Config, NotificationKind};
use kartaro_core::prompts::PromptKind;
use serde_json::{Value, json};

use super::*;

const SECRET: &str = "123456:the-secret";

fn config(b: &Bench) -> Config {
    config::read(&b.dir).unwrap()
}

async fn tab(b: &Bench, name: &str) -> String {
    let reply = b.get(&format!("/?view=settings&tab={name}")).await;
    assert_eq!(reply.status, StatusCode::OK, "{name}: {}", reply.text);
    reply.text
}

async fn set(b: &Bench, field: &str, item: &str, text: &str) -> Value {
    b.done("/do/setting", &[("field", field), ("item", item), ("text", text)]).await
}

#[tokio::test]
async fn each_page_of_the_settings_opens_and_escapes_its_texts() {
    let mut b = Bench::login("settings-pages").await;
    b.s.create_project("old", &format!("Old {SCRIPT}")).unwrap();
    b.s.archive_project("old", true).unwrap();
    set(&b, "group", "", &format!("Team {SCRIPT}")).await;
    set(&b, "my-tasks", "", &format!("tag:{SCRIPT}")).await;
    let pages =
        ["general", "appearance", "notifications", "integrations", "agents", "prompts", "storage", "log", "sidebar"];
    for name in pages {
        let page = tab(&b, name).await;
        assert!(page.contains(&format!("id=\"settings-{name}-\"")) && !page.contains(SCRIPT), "{name}: {page}");
    }
    assert_eq!(b.get("/?view=settings&tab=none").await.status, StatusCode::NOT_FOUND);
    let sidebar = tab(&b, "sidebar").await;
    assert!(sidebar.contains("Old &lt;script") && sidebar.contains("Unarchive"), "{sidebar}");
    set(&b, "unarchive", "old", "").await;
    assert!(b.s.list_projects().unwrap().iter().any(|p| p.key == "old"));
}

#[tokio::test]
async fn a_setting_goes_to_the_config_file() {
    let b = Bench::login("settings-write").await;
    for (field, item, text) in [
        ("celebrations", "", "off"),
        ("talk-detail", "", "full"),
        ("code-font", "", "15"),
        ("notifications", "", "off"),
        ("waiting", "review", "on"),
        ("notify-status", "done", "on"),
        ("notify-kind", "plan_ready", "off"),
        ("prompt", "work", "My work on {ref}"),
        ("agent-prompt", "claude", "For Claude {ref}"),
        ("cleanup-days", "", "30"),
        ("storage-limit", "", "500"),
        ("stop-grace", "", "30"),
        ("quiet-minutes", "", "0"),
        ("stash-days", "", "30"),
        ("show-agent", "codex", "off"),
        ("acp", "claude", "off"),
        ("alert-when", "", "unanswered"),
        ("alert-delay", "", "45"),
        ("alert-kind", "slack.question", "off"),
    ] {
        set(&b, field, item, text).await;
    }
    let c = config(&b);
    assert!(!c.gui.celebrations && !c.gui.notifications && c.gui.waiting_statuses.contains(&Status::Review));
    assert_eq!((c.gui.code_font_size, c.cleanup_days, c.storage_limit_mb), (15., 30, 500));
    assert!(
        c.gui.notify_statuses().contains(&Status::Done)
            && c.gui.muted_notifications.contains(&NotificationKind::PlanReady)
    );
    assert_eq!((c.prompt(PromptKind::Work), c.prompt_for("claude").as_str()), ("My work on {ref}", "For Claude {ref}"));
    assert_eq!((c.stop_grace_s, c.quiet_minutes, c.merge_stash_days), (30, 0, 30));
    assert!(!c.shows_agent("codex") && !c.wants_acp("claude"));
    assert_eq!((c.alerts.delay_minutes, c.integrations.slack.muted.len()), (45, 1));

    let options = [("agent", "claude"), ("model", " opus "), ("effort", "high")];
    assert_eq!(b.done("/do/agent-options", &options).await["toast"], "Saved the options");
    let saved = config(&b).agent_defaults["claude"].clone();
    assert_eq!((saved.model.as_str(), saved.effort.as_str(), saved.acp), ("opus", "high", false));
    // The file keeps no row for a CLI with the default options.
    b.done("/do/agent-options", &[("agent", "claude")]).await;
    set(&b, "acp", "claude", "on").await;
    assert!(!config(&b).agent_defaults.contains_key("claude"));

    let ask = b.get("/layer/setting?field=prompts-restore&item=").await.text;
    assert!(ask.contains("Restore all the default prompts?"), "{ask}");
    set(&b, "prompts-restore", "", "").await;
    assert!(config(&b).prompts.is_empty() && config(&b).agent_prompts.is_empty());
}

/// The browser must not decide which commands run on the computer.
#[tokio::test]
async fn the_server_refuses_the_settings_that_run_commands() {
    let b = Bench::login("settings-refused").await;
    let text = "custom_agent = \"mine\"\n[alerts]\ncommand = \"notify-me --secret-flag\"\n";
    std::fs::write(b.dir.join("config.toml"), text).unwrap();
    for field in [
        "command",
        "custom-agent",
        "skip-permissions",
        "shell",
        "alert-command",
        "check-command",
        "setup-command",
        "sandbox",
        "terminal-app",
    ] {
        let error = b.refused("/do/setting", &[("field", field), ("item", "claude"), ("text", "rm -rf /")]).await;
        assert!(error.contains("only the Kartaro app changes this setting"), "{field}: {error}");
    }
    for (field, item, text) in [
        ("none", "", ""),
        ("celebrations", "", "yes"),
        ("code-font", "", "99"),
        ("cleanup-days", "", "1"),
        ("stop-grace", "", "0"),
        ("alert-delay", "", "0"),
        ("alert-on", "command", "off"),
        ("alert-kind", "command.question", "off"),
        ("alert-kind", "slack.none", "off"),
        // Kartaro runs the name of an agent as a program.
        ("show-agent", "/bin/sh", "on"),
        ("acp", "/bin/sh", "on"),
    ] {
        b.refused("/do/setting", &[("field", field), ("item", item), ("text", text)]).await;
    }
    b.refused("/do/agent-options", &[("agent", "/bin/sh"), ("model", "x")]).await;
    b.refused("/do/alert-test", &[("destination", "command")]).await;
    b.refused("/do/disconnect", &[("destination", "command")]).await;
    assert_eq!(std::fs::read_to_string(b.dir.join("config.toml")).unwrap(), text);

    // The commands show, with no control.
    let page = tab(&b, "agents").await;
    assert!(page.contains("<code>mine</code>") && page.contains("Change them in the Kartaro app."), "{page}");
    assert!(tab(&b, "integrations").await.contains("notify-me --secret-flag"));
    set(&b, "custom-models", "", "one, two").await;
    assert_eq!(config(&b).agent_defaults["mine"].models, ["one", "two"]);
}

#[tokio::test]
async fn the_cleanup_deletes_only_what_the_question_told() {
    let b = Bench::login("settings-clean").await;
    let ask = b.get("/layer/setting?field=clean-up&item=").await.text;
    assert!(ask.contains("Clean up old content?") && ask.contains("&quot;days&quot;:90"), "{ask}");
    set(&b, "cleanup-days", "", "30").await;
    assert!(b.refused("/do/clean-up", &[("days", "90")]).await.contains("changed"));
    let done = b.done("/do/clean-up", &[("days", "30")]).await;
    assert!(done["toast"].as_str().unwrap().starts_with("Deleted "), "{done}");
}

/// Telegram, Slack and ntfy on one port of this computer.
#[derive(Clone, Default)]
struct Fake {
    /// The first line, the headers and the body of each request.
    requests: Arc<Mutex<Vec<String>>>,
    /// The text of the message to the bot.
    message: Arc<Mutex<Option<String>>>,
    /// All the requests fail.
    broken: Arc<Mutex<bool>>,
}

impl Fake {
    fn start(&self) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let fake = self.clone();
        std::thread::spawn(move || listener.incoming().flatten().for_each(|stream| fake.answer(stream)));
        address
    }

    fn answer(&self, mut stream: TcpStream) {
        let (mut got, mut buffer) = (Vec::new(), [0; 4096]);
        let text = loop {
            let text = String::from_utf8_lossy(&got).into_owned();
            if let Some((head, body)) = text.split_once("\r\n\r\n") {
                let lower = head.to_lowercase();
                let length = lower.lines().find_map(|line| line.strip_prefix("content-length:")?.trim().parse().ok());
                if body.len() >= length.unwrap_or(0) {
                    break text;
                }
            }
            match stream.read(&mut buffer) {
                Ok(n) if n > 0 => got.extend_from_slice(&buffer[..n]),
                _ => return,
            }
        };
        let path = text.split(' ').nth(1).unwrap_or_default().to_string();
        self.requests.lock().unwrap().push(text);
        let ok = |result: Value| json!({ "ok": true, "result": result }).to_string();
        let body = match path.rsplit('/').next().unwrap_or_default().split('?').next().unwrap_or_default() {
            "getMe" => ok(json!({ "username": "kartarobot" })),
            "getUpdates" => ok(match self.message.lock().unwrap().take() {
                Some(text) => {
                    json!([{ "update_id": 1, "message": { "text": text, "chat": { "id": 5, "first_name": "Ana" } } }])
                }
                None => json!([]),
            }),
            "auth.test" => json!({ "ok": true, "team": "Acme" }).to_string(),
            "conversations.list" => {
                json!({ "ok": true, "channels": [{ "id": "C1", "name": "alerts", "is_private": false }] }).to_string()
            }
            // The path of the webhook.
            "hook" => "ok".into(),
            _ => ok(json!({ "message_id": 1 })),
        };
        let status = if *self.broken.lock().unwrap() { "500 Error" } else { "200 OK" };
        let head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
        let _ = stream.write_all(format!("{head}{body}").as_bytes());
    }

    fn asked(&self, part: &str) -> bool {
        self.requests.lock().unwrap().iter().any(|r| r.contains(part))
    }
}

/// A board whose alerts go to the fake services.
async fn with_services(name: &str) -> (Bench, Fake, String) {
    let mut b = Bench::login(name).await;
    let fake = Fake::default();
    let address = fake.start();
    let mut computer = computer(&b.dir, platform::posix_program("true"), Arc::new(Client::new));
    computer.services =
        Services { telegram: address.clone(), slack: address.clone(), webhooks: format!("{address}/services") };
    b.router = kartaro_web::router_with(&b.dir.join("kartaro.db"), &b.dir, TOKEN.into(), computer).unwrap();
    b.cookie = b.post(TOKEN, "http").await.header("set-cookie").split(';').next().unwrap().to_string();
    (b, fake, address)
}

/// Waits until the page of the integrations has `part`.
async fn shows(b: &Bench, part: &str) -> String {
    for _ in 0..200 {
        let page = tab(b, "integrations").await;
        if page.contains(part) {
            return page;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the page never shows {part}: {}", tab(b, "integrations").await);
}

#[tokio::test]
async fn a_bot_of_telegram_waits_for_the_message_of_the_human() {
    let (b, fake, _) = with_services("telegram").await;
    b.done("/do/telegram", &[("token", SECRET)]).await;
    let page = shows(&b, "https://t.me/kartarobot?start=").await;
    assert!(!page.contains(SECRET), "{page}");
    assert!(secrets::read(&b.dir).unwrap().get(Secret::TelegramToken).is_none());
    assert!(b.refused("/do/telegram", &[("token", SECRET)]).await.contains("already"));

    // The human stops, and connects again.
    b.done("/do/stop", &[("job", "telegram")]).await;
    shows(&b, "Connect a bot").await;
    b.done("/do/telegram", &[("token", SECRET)]).await;
    let page = shows(&b, "https://t.me/kartarobot?start=").await;
    let code = page.split("?start=").nth(1).unwrap().split('"').next().unwrap();
    *fake.message.lock().unwrap() = Some(format!("/start {code}"));
    let page = shows(&b, "/layer/disconnect?destination=telegram").await;
    assert!(page.contains("Ana") && !page.contains(SECRET), "{page}");
    assert_eq!(secrets::read(&b.dir).unwrap().get(Secret::TelegramToken), Some(SECRET));
    assert!(fake.asked("/sendMessage"));

    b.done("/do/alert-test", &[("destination", "telegram")]).await;
    set(&b, "alert-on", "telegram", "off").await;
    let ask = b.get("/layer/disconnect?destination=telegram").await.text;
    assert!(ask.contains("Disconnect Telegram?"), "{ask}");
    b.done("/do/disconnect", &[("destination", "telegram")]).await;
    assert!(secrets::read(&b.dir).unwrap().get(Secret::TelegramToken).is_none());
    assert!(b.refused("/do/alert-test", &[("destination", "telegram")]).await.contains("not connected"));
}

#[tokio::test]
async fn slack_connects_with_a_webhook_or_with_a_bot() {
    let (b, fake, address) = with_services("slack").await;
    let hook = format!("{address}/services/T1/hook");
    // A test that fails saves nothing, and another address gets no request.
    *fake.broken.lock().unwrap() = true;
    b.refused("/do/slack-webhook", &[("url", &hook)]).await;
    *fake.broken.lock().unwrap() = false;
    b.refused("/do/slack-webhook", &[("url", "http://127.0.0.1:9/services/T1/hook")]).await;
    assert!(secrets::read(&b.dir).unwrap().get(Secret::SlackWebhook).is_none());
    b.done("/do/slack-webhook", &[("url", &hook)]).await;
    let page = tab(&b, "integrations").await;
    assert!(page.contains("/layer/disconnect?destination=slack") && !page.contains("/T1/hook"), "{page}");

    // The bot needs its channel before the first way goes away.
    assert!(b.refused("/do/slack-channel", &[("channel", "C1")]).await.contains("token"));
    b.refused("/do/slack-token", &[("token", "")]).await;
    b.done("/do/slack-token", &[("token", "xoxb-secret")]).await;
    let page = tab(&b, "integrations").await;
    assert!(page.contains("Acme") && page.contains("#alerts") && !page.contains("xoxb-secret"), "{page}");
    b.done("/do/slack-cancel", &[]).await;
    assert!(!tab(&b, "integrations").await.contains("#alerts"));
    b.done("/do/slack-token", &[("token", "xoxb-secret")]).await;
    b.refused("/do/slack-channel", &[("channel", "C2")]).await;
    b.done("/do/slack-channel", &[("channel", "C1")]).await;
    let secrets = secrets::read(&b.dir).unwrap();
    assert_eq!((secrets.get(Secret::SlackBotToken), secrets.get(Secret::SlackWebhook)), (Some("xoxb-secret"), None));
    let page = tab(&b, "integrations").await;
    assert!(page.contains("#alerts") && page.contains("Change the channel") && !page.contains("xoxb-secret"), "{page}");
    // The saved token reads the channels again.
    b.done("/do/slack-token", &[("token", "")]).await;
    assert!(tab(&b, "integrations").await.contains("Select a channel"));
}

#[tokio::test]
async fn a_topic_of_ntfy_and_its_token_do_not_come_back() {
    let (b, fake, address) = with_services("ntfy").await;
    b.refused("/do/ntfy", &[("server", &address), ("topic", "a b"), ("token", "")]).await;
    b.done("/do/ntfy", &[("server", &address), ("topic", "my-topic"), ("token", "tk_secret")]).await;
    assert!(fake.asked("my-topic") && fake.asked("Bearer tk_secret"));
    let page = tab(&b, "integrations").await;
    assert!(!page.contains("my-topic") && !page.contains("tk_secret") && page.contains("no encryption"), "{page}");
    b.done("/do/disconnect", &[("destination", "ntfy")]).await;
    assert!(secrets::read(&b.dir).unwrap().get(Secret::NtfyToken).is_none());

    assert!(tab(&b, "integrations").await.contains("Not checked"));
    b.done("/do/git-logins", &[]).await;
    let page = tab(&b, "integrations").await;
    assert!(page.contains("ana") && page.contains("Copy login command"), "{page}");
}
