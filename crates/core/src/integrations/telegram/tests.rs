use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::sync::{Mutex, mpsc};

use super::*;

const TOKEN: &str = "123:fake-token_x";

type Requests = Arc<Mutex<Vec<(String, serde_json::Value)>>>;

/// A local server. `answer` gets the method and the body of each request, and gives the status and the
/// body of the reply.
fn serve(answer: impl Fn(&str, &serde_json::Value) -> (u16, String) + Send + 'static) -> (Bot, Requests) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let requests = Requests::default();
    let seen = requests.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut got = Vec::new();
            let mut buffer = [0; 4096];
            let (path, body) = loop {
                let n = stream.read(&mut buffer).unwrap();
                got.extend_from_slice(&buffer[..n]);
                let text = String::from_utf8_lossy(&got);
                let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
                let path = head.split(' ').nth(1).unwrap().to_string();
                if let Ok(body) = serde_json::from_str::<serde_json::Value>(body) {
                    break (path, body);
                }
                assert!(n > 0, "a request with no body");
            };
            let method = path.strip_prefix(&format!("/bot{TOKEN}/")).unwrap().to_string();
            let (status, reply) = answer(&method, &body);
            seen.lock().unwrap().push((method, body));
            let head = format!("HTTP/1.1 {status} x\r\nContent-Length: {}\r\nConnection: close", reply.len());
            let _ = stream.write_all(format!("{head}\r\n\r\n{reply}").as_bytes());
        }
    });
    (Bot::with(Client::direct(), &base, TOKEN).unwrap(), requests)
}

fn ok(result: serde_json::Value) -> (u16, String) {
    (200, json!({ "ok": true, "result": result }).to_string())
}

fn start(update_id: i64, text: &str, chat: serde_json::Value) -> serde_json::Value {
    json!({ "update_id": update_id, "message": { "text": text, "chat": chat } })
}

/// A bot whose first `getUpdates` gives `updates(code)`, and the next ones nothing.
fn connect(updates: impl Fn() -> Vec<serde_json::Value> + Send + 'static) -> (Bot, Requests) {
    let calls = AtomicUsize::new(0);
    serve(move |method, _| match method {
        "getMe" => ok(json!({ "id": 1, "username": "KartaroBot" })),
        _ if calls.fetch_add(1, Ordering::Relaxed) == 0 => ok(updates().into()),
        _ => ok(json!([])),
    })
}

fn link(code: &str) -> Link {
    Link { bot: "KartaroBot".into(), code: code.into(), url: String::new() }
}

fn run(bot: &Bot, link: &Link, limit: Duration) -> Result<Chat, TelegramError> {
    bot.wait_chat_within(link, &AtomicBool::new(false), limit)
}

#[test]
fn the_link_has_the_name_of_the_bot_and_a_new_code() {
    let (bot, _) = connect(Vec::new);
    let first = bot.link().unwrap();
    assert_eq!(first.bot, "KartaroBot");
    assert_eq!(first.url, format!("https://t.me/KartaroBot?start={}", first.code));
    assert_eq!(first.code.len(), 32);
    assert_ne!(bot.link().unwrap().code, first.code);
}

#[test]
fn only_the_right_code_connects_a_chat() {
    let (bot, requests) = connect(|| {
        vec![
            start(7, "/start wrong", json!({ "id": 1, "first_name": "Eve" })),
            json!({ "update_id": 8 }),
            start(9, "/start@OtherBot abc", json!({ "id": 2, "title": "Other" })),
            start(10, "/start@kartarobot abc", json!({ "id": -100, "title": "Team" })),
        ]
    });
    let chat = run(&bot, &link("abc"), CONNECT_LIMIT).unwrap();
    assert_eq!(chat, Chat { id: "-100".into(), name: "Team".into() });
    let requests = requests.lock().unwrap();
    assert_eq!(requests.last().unwrap().1["offset"], 11);
}

#[test]
fn a_private_chat_has_the_name_of_the_person() {
    let (bot, _) =
        connect(|| vec![start(1, "/start abc", json!({ "id": 5, "first_name": "Ana", "last_name": "Lima" }))]);
    assert_eq!(run(&bot, &link("abc"), CONNECT_LIMIT).unwrap(), Chat { id: "5".into(), name: "Ana Lima".into() });
}

#[test]
fn a_wrong_code_ends_at_the_time_limit() {
    let (bot, _) = connect(|| vec![start(1, "/start wrong", json!({ "id": 1 }))]);
    let error = run(&bot, &link("abc"), Duration::from_millis(300)).unwrap_err();
    assert_eq!(error, TelegramError::NoMessage);
}

#[test]
fn the_caller_cancels_the_wait() {
    let (polled, poll) = mpsc::channel();
    let (bot, _) = serve(move |_, _| {
        let _ = polled.send(());
        ok(json!([]))
    });
    let cancel = AtomicBool::new(false);
    thread::scope(|scope| {
        let wait = scope.spawn(|| bot.wait_chat(&link("abc"), &cancel));
        poll.recv().unwrap();
        cancel.store(true, Ordering::Relaxed);
        assert_eq!(wait.join().unwrap().unwrap_err(), TelegramError::Canceled);
    });
}

#[test]
fn the_message_is_escaped_and_cut() {
    let (bot, requests) = serve(|_, _| ok(json!({ "message_id": 1 })));
    let alert = Alert {
        kind: AlertKind::Question,
        project: "api".into(),
        card: Some("api#12".into()),
        title: "a <b> & 🚀".into(),
        body: "x".repeat(2000),
    };
    bot.send_alert("-100", &alert).unwrap();
    bot.send_test("-100").unwrap();
    let requests = requests.lock().unwrap();
    let (method, body) = &requests[0];
    assert_eq!(
        (method.as_str(), &body["chat_id"], &body["parse_mode"]),
        ("sendMessage", &json!("-100"), &json!("HTML"))
    );
    // The title has 9 characters.
    let rest = "x".repeat(MAX_CHARS - 9);
    assert_eq!(body["text"], format!("<b>a &lt;b&gt; &amp; 🚀</b>\n{rest}\napi#12"));
    assert_eq!(requests[1].1["text"], format!("<b>{}</b>\n{}", notice::TEST_TITLE, notice::TEST_TEXT));
}

#[test]
fn each_error_is_clear_and_has_no_token() {
    let wait = Some(Duration::from_secs(120));
    let cases = [
        (401, "Unauthorized", json!(null), TelegramError::Token, false),
        (404, "Not Found", json!(null), TelegramError::Token, false),
        (403, "Forbidden: bot was blocked by the user", json!(null), TelegramError::Blocked, false),
        (400, "Bad Request: chat not found", json!(null), TelegramError::NoChat, false),
        (400, "group upgraded", json!({ "migrate_to_chat_id": -1001 }), TelegramError::NoChat, false),
        (400, "Bad Request: other", json!(null), TelegramError::Refused, false),
        (409, "Conflict", json!(null), TelegramError::Conflict, true),
        (429, "Too Many Requests", json!({ "retry_after": 120 }), TelegramError::TooMany(wait), true),
        (502, "Bad Gateway", json!(null), TelegramError::Server(502), true),
        (200, "no result", json!(null), TelegramError::Reply, true),
    ];
    for (status, description, parameters, expected, again) in cases {
        let body = json!({ "ok": false, "description": format!("{description} {TOKEN}"), "parameters": parameters });
        let (bot, _) = serve(move |_, _| (status, body.to_string()));
        let error = bot.send_test("1").unwrap_err();
        assert_eq!(error, expected, "{status} {description}");
        assert_eq!(error.can_try_again(), again, "{status}");
        assert_eq!(error.wait(), if status == 429 { wait } else { None });
        let text = format!("{error} {error:?}");
        assert!(!text.contains(TOKEN) && !text.contains("127.0.0.1"), "{text}");
        assert_eq!(bot.link().unwrap_err(), expected);
    }
}

#[test]
fn no_server_and_a_wrong_token_give_an_error_with_no_token() {
    let free = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let bot = Bot::with(Client::direct(), &format!("http://{free}"), TOKEN).unwrap();
    let error = bot.send_test("1").unwrap_err();
    assert_eq!(error, TelegramError::Http(HttpError::NoConnection));
    assert!(!format!("{error} {error:?}").contains(TOKEN));
    for token in ["", "a/b", "a?b", "a b"] {
        assert_eq!(Bot::new(API, token).err(), Some(TelegramError::Token), "{token}");
    }
}
