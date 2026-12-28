//! The web server from its requests: the login, the pages, the changes that come at once.

// Clippy allows `unwrap` in a test, but not in the helper functions of this file.
#![allow(clippy::unwrap_used)]

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request, StatusCode};
use kartaro_app::clis::AgentCli;
use kartaro_app::integrations::Services;
use kartaro_core::connect::{self, ConnectState};
use kartaro_core::forge::{CliLogin, Client, ForgeKind};
use kartaro_core::secrets::{self, Secret};
use kartaro_core::*;
use kartaro_web::{ClientOf, Computer};
use tokio_stream::StreamExt;
use tower::ServiceExt;

mod agents;
mod board;
mod card;
mod code;
#[cfg(unix)]
mod git;
mod news;
mod plans;
mod project_settings;
mod schedules;
mod settings;
mod setup;
mod writes;

const TOKEN: &str = "the-token";
const SCRIPT: &str = "<script>alert(1)</script>";

struct Bench {
    dir: PathBuf,
    s: Service,
    router: Router,
    cookie: String,
}

/// A computer with the CLI of Claude and no Codex. Its home folder is in the folder of the test. A connection writes
/// a file there, because the real one changes the settings of the user.
fn computer(dir: &Path, exe: PathBuf, client: ClientOf) -> Computer {
    let home = dir.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let done = dir.join("connected");
    let written = done.clone();
    let find = move || {
        let targets = connect::targets("kartaro").into_iter().filter(|t| ["claude", "codex"].contains(&t.bin));
        let row = |target: connect::ConnectTarget| {
            let path = (target.bin == "claude").then(|| PathBuf::from("/opt/bin/claude"));
            let is_done = path.is_some() && done.exists();
            let state = if is_done { ConnectState::Connected } else { ConnectState::NotConnected };
            AgentCli { target, path, state }
        };
        targets.map(row).collect()
    };
    let connect = move |cli: &AgentCli| std::fs::write(&written, cli.target.bin).map_err(|e| e.to_string());
    // Nobody listens there: a test never asks the real services.
    let nowhere = || "http://127.0.0.1:9".to_string();
    let services = Services { telegram: nowhere(), slack: nowhere(), webhooks: nowhere() };
    let login = |kind| match kind {
        ForgeKind::GitHub => CliLogin::LoggedIn(vec![("ana".into(), "github.com".into())]),
        ForgeKind::GitLab => CliLogin::NotInstalled,
    };
    Computer {
        exe,
        user_home: Some(home),
        client,
        clis: Arc::new(find),
        connect: Arc::new(connect),
        services,
        login: Arc::new(login),
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    text: String,
}

impl Reply {
    fn header(&self, name: &str) -> &str {
        self.headers.get(name).map_or("", |value| value.to_str().unwrap())
    }
}

impl Bench {
    /// A project with one card, and a browser with no login.
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("kartaro-web-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("kartaro.db");
        let mut s = Service::open(&db).unwrap();
        s.create_project("api", "The API").unwrap();
        let step = |text: &str, done| Step { text: text.into(), done };
        let card = NewTask {
            title: format!("Login {SCRIPT}"),
            description: format!("Text {SCRIPT}"),
            tags: vec![format!("t{}", "<b>")],
            priority: Some(1),
            steps: vec![step("First", true), step(SCRIPT, false)],
            ..Default::default()
        };
        s.create_task(&Actor::Human, "api", card).unwrap();
        let computer = computer(&dir, platform::posix_program("true"), Arc::new(Client::new));
        let router = kartaro_web::router_with(&db, &dir, TOKEN.into(), computer).unwrap();
        Self { dir, s, router, cookie: String::new() }
    }

    async fn login(name: &str) -> Self {
        let mut b = Self::new(name);
        let reply = b.post(TOKEN, "http").await;
        b.cookie = reply.header("set-cookie").split(';').next().unwrap().to_string();
        b
    }

    fn card(&mut self, title: &str) {
        let card = NewTask { title: title.into(), ..Default::default() };
        self.s.create_task(&Actor::Human, "api", card).unwrap();
    }

    async fn send(&self, request: Request<Body>) -> Reply {
        let response = self.router.clone().oneshot(request).await.unwrap();
        let (status, headers) = (response.status(), response.headers().clone());
        let text = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        Reply { status, headers, text: String::from_utf8_lossy(&text).into_owned() }
    }

    fn request(&self, path: &str) -> Request<Body> {
        Request::get(path).header("cookie", &self.cookie).body(Body::empty()).unwrap()
    }

    async fn get(&self, path: &str) -> Reply {
        self.send(self.request(path)).await
    }

    fn sql(&self, sql: &str) {
        rusqlite::Connection::open(self.dir.join("kartaro.db")).unwrap().execute_batch(sql).unwrap();
    }

    /// Sends the values of a write from a page of `origin`.
    async fn act_from(&self, origin: Option<&str>, path: &str, values: &[(&str, &str)]) -> Reply {
        let mut request = Request::post(path)
            .header("cookie", &self.cookie)
            .header("content-type", "application/x-www-form-urlencoded")
            .header("host", "localhost:4780");
        if let Some(origin) = origin {
            request = request.header("origin", origin);
        }
        let body = serde_urlencoded::to_string(values).unwrap();
        self.send(request.body(Body::from(body)).unwrap()).await
    }

    async fn act(&self, path: &str, values: &[(&str, &str)]) -> Reply {
        self.act_from(Some("http://localhost:4780"), path, values).await
    }

    /// A write that must work.
    async fn done(&self, path: &str, values: &[(&str, &str)]) -> serde_json::Value {
        let reply = self.act(path, values).await;
        assert_eq!(reply.status, StatusCode::OK, "{path} {values:?}: {}", reply.text);
        serde_json::from_str(&reply.text).unwrap()
    }

    /// The error of a write that must not work.
    async fn refused(&self, path: &str, values: &[(&str, &str)]) -> String {
        let reply = self.act(path, values).await;
        assert!(reply.status.is_client_error(), "{path} {values:?}: {} {}", reply.status, reply.text);
        let value: serde_json::Value = serde_json::from_str(&reply.text).unwrap();
        value["error"].as_str().unwrap().to_string()
    }

    async fn post(&self, token: &str, proto: &str) -> Reply {
        let request = Request::post("/login")
            .header("content-type", "application/x-www-form-urlencoded")
            .header("host", "localhost")
            .header("origin", "http://localhost")
            .header("x-forwarded-proto", proto);
        self.send(request.body(Body::from(format!("token={token}"))).unwrap()).await
    }
}

#[tokio::test]
async fn nothing_shows_without_the_login() {
    let mut b = Bench::new("no-login");
    for cookie in ["", "kartaro_session=", "kartaro_session=the-token", "other=1; kartaro_session=0"] {
        b.cookie = cookie.into();
        for path in ["/", "/p/api", "/p/api/1", "/p/none", "/events", "/none"] {
            let reply = b.get(path).await;
            assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{path}");
            assert!(reply.text.contains("name=\"token\"") && !reply.text.contains("API"), "{path}");
            // A page that is open loads again and shows the login.
            assert_eq!(reply.header("hx-refresh"), "true");
        }
    }
    for token in ["", "wrong", "the-toke", "the-token-2"] {
        let reply = b.post(token, "http").await;
        assert_eq!((reply.status, reply.header("set-cookie")), (StatusCode::UNAUTHORIZED, ""), "{token}");
        assert!(reply.text.contains("This token is not correct."));
    }
}

#[tokio::test]
async fn the_login_gives_a_cookie_without_the_token() {
    let b = Bench::login("login").await;
    let reply = b.post(TOKEN, "http").await;
    assert_eq!((reply.status, reply.header("location")), (StatusCode::SEE_OTHER, "/"));
    let cookie = reply.header("set-cookie");
    assert!(cookie.contains("; HttpOnly; SameSite=Strict; Max-Age=2592000"), "{cookie}");
    assert!(!cookie.contains(TOKEN) && !cookie.contains("Secure"), "{cookie}");
    assert_ne!(cookie.split(';').next().unwrap(), b.cookie);
    // The tunnel has the TLS.
    assert!(b.post(TOKEN, "https").await.header("set-cookie").ends_with("; Secure"));
    assert_eq!(b.get("/").await.status, StatusCode::OK);
}

#[tokio::test]
async fn each_reply_has_the_headers_of_the_security() {
    let b = Bench::login("headers").await;
    for path in ["/", "/p/api", "/p/none", "/assets/htmx.js", "/assets/none"] {
        let reply = b.get(path).await;
        let policy = reply.header("content-security-policy");
        assert!(policy.contains("default-src 'none'") && policy.contains("script-src 'self'"), "{path}: {policy}");
        assert!(!policy.contains("unsafe"), "{path}: {policy}");
        assert_eq!(reply.header("x-content-type-options"), "nosniff");
    }
    assert_eq!(b.get("/p/api").await.header("cache-control"), "no-store");
    let script = "text/javascript";
    for (file, kind) in [
        ("htmx.js", script),
        ("sse.js", script),
        ("morph.js", script),
        ("app.js", script),
        ("style.css", "text/css"),
        ("theme.css", "text/css"),
        ("icons.svg", "image/svg+xml"),
    ] {
        let reply = b.get(&format!("/assets/{file}")).await;
        assert_eq!((reply.status, reply.header("content-type")), (StatusCode::OK, kind));
    }
    let icon = b.router.clone().oneshot(b.request("/assets/icon.png")).await.unwrap();
    assert_eq!(icon.headers()["content-type"], "image/png");
}

#[tokio::test]
async fn the_pages_show_the_board_and_write_nothing() {
    let mut b = Bench::login("pages").await;
    b.card("Second");
    let agent = Actor::agent("claude").unwrap();
    b.s.add_log(&agent, "api#1", SCRIPT).unwrap();
    let up = TaskUpdate { status: Some(Status::Doing), comment: Some(format!("Note {SCRIPT}")), ..Default::default() };
    b.s.update_task(&agent, "api#1", up).unwrap();
    let question = Question { question: "Which color?".into(), ..Default::default() };
    b.s.ask_human("claude", "api#1", &[question]).unwrap();
    // It changes when another connection writes.
    let version = b.s.data_version().unwrap();
    let project = b.s.project("api").unwrap().id;
    let unread = b.s.unread(project).unwrap();
    assert_eq!(unread.len(), 1);

    let home = b.get("/").await.text;
    assert!(home.contains("The API") && home.contains("2 open cards") && home.contains("Waiting for me"), "{home}");
    // The policy of the page forbids them.
    assert!(!home.contains("style=") && !home.contains("onclick"), "{home}");
    let board = b.get("/p/api").await.text;
    assert!(board.contains("Second") && board.contains("Awaiting human") && board.contains("/p/api/1"), "{board}");
    assert!(board.contains("Priority P1") && board.contains("t&lt;b&gt;"), "{board}");
    assert!(board.contains("Changed by an agent") && !board.contains("<dialog"), "{board}");
    let card = b.get("/p/api/1").await.text;
    // The board is behind the dialog of the card.
    for text in ["Login", "Text", "First", "Note", "Which color?", "logged", "claude", "<dialog", "Second"] {
        assert!(card.contains(text), "{text}: {card}");
    }
    // The title of the page, the title on the board, the name and the title of the dialog, the description in its
    // field and as Markdown, the step with the values of its two buttons, the comment and the log line.
    assert_eq!(card.matches("&lt;script&gt;alert(1)&lt;/script&gt;").count(), 12, "{card}");
    assert!(!card.contains(SCRIPT) && !board.contains(SCRIPT));

    assert_eq!(b.get("/p/none").await.status, StatusCode::NOT_FOUND);
    assert_eq!(b.get("/p/api/99").await.status, StatusCode::NOT_FOUND);
    assert_eq!(b.get("/none").await.status, StatusCode::NOT_FOUND);
    assert_eq!(b.get("/p/api/x").await.status, StatusCode::BAD_REQUEST);
    assert_eq!(b.s.data_version().unwrap(), version);
    assert_eq!(b.s.unread(project).unwrap(), unread);
}

#[tokio::test]
async fn the_filter_and_the_columns_of_the_config() {
    let mut b = Bench::login("filter").await;
    b.card("Second");
    let board = b.get("/p/api?q=Second").await.text;
    assert!(board.contains("/p/api/2") && !board.contains("/p/api/1") && board.contains("value=\"Second\""), "{board}");
    // The user can correct a filter with an error.
    let wrong = b.get("/p/api?q=status:none%22%3E").await;
    assert_eq!(wrong.status, StatusCode::OK);
    assert!(
        wrong.text.contains("role=\"alert\"") && wrong.text.contains("value=\"status:none&quot;&gt;\""),
        "{}",
        wrong.text
    );

    for i in 0..12 {
        b.card(&format!("Old {i}"));
        let up = TaskUpdate { status: Some(Status::Archived), ..Default::default() };
        b.s.update_task(&Actor::Human, &format!("api#{}", i + 3), up).unwrap();
    }
    // Archived is a strip until the human opens it.
    assert!(!b.get("/p/api").await.text.contains("The last 10 archived cards."));
    let open = b.get("/p/api?columns=archived").await.text;
    assert!(open.contains("The last 10 archived cards.") && open.contains("Collapse column"), "{open}");
    let found = b.get("/p/api?columns=archived&archive=old+1").await.text;
    assert!(found.contains("3 of 12 archived cards match."), "{found}");
    std::fs::write(b.dir.join("config.toml"), "[gui.columns]\napi = [\"todo\"]\n").unwrap();
    let board = b.get("/p/api").await.text;
    assert!(board.contains("col-todo") && !board.contains("col-review"), "{board}");
}

#[tokio::test]
async fn a_change_comes_at_once() {
    let mut b = Bench::login("events").await;
    let response = b.router.clone().oneshot(b.request("/events")).await.unwrap();
    assert_eq!(response.headers()["content-type"], "text/event-stream");
    let mut events = response.into_body().into_data_stream();
    let mut next = async || {
        // The server looks at the config each 5 seconds.
        let part = tokio::time::timeout(Duration::from_secs(10), events.next()).await.unwrap().unwrap().unwrap();
        String::from_utf8(part.to_vec()).unwrap()
    };
    let first = next().await;
    assert!(first.starts_with("event: change\ndata: "), "{first}");
    b.card("Second");
    let second = next().await;
    assert!(second.starts_with("event: change\ndata: ") && second != first, "{second}");
    std::fs::write(b.dir.join("config.toml"), "[gui]\npinned = [\"api\"]\n").unwrap();
    let third = next().await;
    assert!(third.starts_with("event: change\ndata: ") && third != second, "{third}");
}

#[test]
fn the_server_makes_its_token_one_time() {
    let dir = std::env::temp_dir().join(format!("kartaro-web-token-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (token, new) = kartaro_web::token(&dir).unwrap();
    assert!(new && token.len() == 64 && token.chars().all(|c| c.is_ascii_hexdigit()), "{token}");
    assert_eq!(kartaro_web::token(&dir).unwrap(), (token.clone(), false));
    assert_eq!(secrets::read(&dir).unwrap().get(Secret::WebToken), Some(token.as_str()));

    // The real server: only this computer can connect.
    let (sender, receiver) = std::sync::mpsc::channel();
    let home = dir.clone();
    std::thread::spawn(move || {
        kartaro_web::serve(&home.join("kartaro.db"), &home, 0, |at| sender.send(at).unwrap()).unwrap();
    });
    let at = receiver.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(at.ip().is_loopback());
    let mut stream = TcpStream::connect(at).unwrap();
    stream.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).unwrap();
    assert!(reply.starts_with("HTTP/1.1 401"), "{reply}");
    let error = kartaro_web::serve(&dir.join("kartaro.db"), &dir, at.port(), |_| ()).unwrap_err().to_string();
    assert!(error.contains(&at.port().to_string()), "{error}");
    // The server still has the database open, and Windows does not delete such a file.
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn only_a_page_of_this_server_can_write() {
    let b = Bench::login("origin").await;
    let post = |host: &str, origin: Option<&str>| {
        let mut request = Request::post("/login")
            .header("content-type", "application/x-www-form-urlencoded")
            .header("cookie", &b.cookie)
            .header("host", host);
        if let Some(origin) = origin {
            request = request.header("origin", origin);
        }
        b.send(request.body(Body::from(format!("token={TOKEN}"))).unwrap())
    };
    let host = "kartaro.localhost:4780";
    for origin in ["http://kartaro.localhost:4780", "https://KARTARO.localhost:4780"] {
        assert_eq!(post(host, Some(origin)).await.status, StatusCode::SEE_OTHER, "{origin}");
    }
    // Another port is the same site for a cookie. An agent can open a server there.
    let others = ["http://kartaro.localhost:3000", "http://kartaro.localhost", "http://evil.test", "null", ""];
    for origin in others.map(Some).into_iter().chain([None]) {
        let reply = post(host, origin).await;
        assert_eq!((reply.status, reply.header("set-cookie")), (StatusCode::FORBIDDEN, ""), "{origin:?}");
    }
}

#[tokio::test]
async fn a_column_shows_its_cards_in_parts() {
    let mut b = Bench::login("parts").await;
    for i in 0..60 {
        b.card(&format!("Card {i}"));
    }
    let count = |text: &str| text.matches("class=\"cover\"").count();
    let first = b.get("/p/api").await.text;
    assert_eq!(count(&first), 50);
    assert!(first.contains("/p/api?cards=100") && first.contains("Show more (11)"), "{first}");
    let all = b.get("/p/api?cards=100").await.text;
    assert_eq!(count(&all), 61);
    assert!(!all.contains("Show more"));
}
