use std::net::TcpListener;

use super::*;
use crate::alert::{MAX_CHARS, notice};
use crate::config::AlertKind;
use crate::integrations::server::{self, Request, Requests};

const TOKEN: &str = "xoxb-fake-token";
const HOOK: &str = "/services/T0/B0/fake-secret";

fn serve(answer: impl Fn(&Request) -> (u16, String) + Send + 'static) -> (String, Requests) {
    server::serve(move |request| {
        let (status, body) = answer(request);
        let headers = if status == 429 { "Retry-After: 120\r\n" } else { "" };
        (status, headers.into(), body)
    })
}

fn bot(base: &str) -> Bot {
    Bot::with(Client::direct(), base, TOKEN).unwrap()
}

fn webhook(base: &str) -> Webhook {
    Webhook::with(Client::direct(), base, &format!("{base}{HOOK}")).unwrap()
}

fn alert(title: &str, body: &str) -> Alert {
    Alert {
        kind: AlertKind::Question,
        project: "api".into(),
        card: Some("api#12".into()),
        title: title.into(),
        body: body.into(),
    }
}

fn no_secret(error: &SlackError) {
    let text = format!("{error} {error:?}");
    for secret in [TOKEN, "fake-secret", "127.0.0.1"] {
        assert!(!text.contains(secret), "{text}");
    }
}

#[test]
fn the_two_ways_send_the_same_message() {
    let (base, requests) = serve(|r| (200, if r.path == HOOK { "ok".into() } else { r#"{"ok":true}"#.into() }));
    let alert = alert("<!channel> & @here", "a <@U1> b");
    webhook(&base).send_alert(&alert).unwrap();
    bot(&base).send_alert("C1", &alert).unwrap();
    let requests = requests.lock().unwrap();
    let mut posted = requests[1].json();
    assert_eq!(requests[1].path, "/chat.postMessage");
    assert!(requests[1].head.contains("authorization: bearer xoxb-fake-token"));
    assert_eq!(posted.as_object_mut().unwrap().remove("channel"), Some(json!("C1")));
    assert_eq!(posted, requests[0].json());
    let title = "&lt;!channel&gt; &amp; @here";
    assert_eq!(posted["text"], format!("{title}\na &lt;@U1&gt; b\napi#12"));
    let blocks = &posted["blocks"];
    assert_eq!(blocks[0]["text"], json!({ "type": "mrkdwn", "text": format!("*{title}*"), "verbatim": true }));
    assert_eq!(blocks[1]["text"]["text"], "a &lt;@U1&gt; b");
    assert_eq!(blocks[2]["elements"][0]["text"], "api#12");
    assert!(!requests[0].body.contains("<!") && !requests[0].body.contains("<@"));
}

#[test]
fn a_long_text_stays_in_the_limit_of_a_block() {
    let text = message(&alert("t", &"&".repeat(MAX_CHARS)));
    let body = text["blocks"][1]["text"]["text"].as_str().unwrap();
    assert_eq!(body, "&amp;".repeat(MAX_BLOCK_CHARS / 5));
}

#[test]
fn the_test_send_has_no_footer() {
    let (base, requests) = serve(|r| (200, if r.path == HOOK { "ok".into() } else { r#"{"ok":true}"#.into() }));
    webhook(&base).send_test().unwrap();
    bot(&base).send_test("C1").unwrap();
    for request in requests.lock().unwrap().iter() {
        assert_eq!(request.json()["text"], format!("{}\n{}", notice::TEST_TITLE, notice::TEST_TEXT));
        assert_eq!(request.json()["blocks"].as_array().unwrap().len(), 2);
    }
}

fn page(names: &[(&str, bool)], cursor: &str) -> (u16, String) {
    let channels: Vec<Value> =
        names.iter().map(|(name, private)| json!({ "id": name, "name": name, "is_private": private })).collect();
    let body = json!({ "ok": true, "channels": channels, "response_metadata": { "next_cursor": cursor } });
    (200, body.to_string())
}

#[test]
fn the_channels_come_from_all_the_pages() {
    let (base, requests) = serve(|r| match r.path.contains("cursor=") {
        false => page(&[("zeta", false)], "a=b"),
        true => page(&[("alpha", true)], ""),
    });
    let channels = bot(&base).channels().unwrap();
    let got: Vec<_> = channels.iter().map(|c| (c.name.as_str(), c.private)).collect();
    assert_eq!(got, [("alpha", true), ("zeta", false)]);
    let requests = requests.lock().unwrap();
    assert_eq!(requests[0].method, "GET");
    assert!(requests[0].path.contains("types=public_channel,private_channel"));
    assert!(requests[1].path.ends_with("&cursor=a%3Db"));
}

#[test]
fn without_the_scope_of_private_channels_only_the_public_ones_come() {
    let (base, _) = serve(|r| match r.path.contains("private_channel") {
        true => (200, r#"{"ok":false,"error":"missing_scope","needed":"groups:read"}"#.into()),
        false => page(&[("general", false)], ""),
    });
    assert_eq!(bot(&base).channels().unwrap().len(), 1);
}

#[test]
fn the_pages_have_a_limit() {
    let (base, requests) = serve(|_| page(&[("a", false)], "more"));
    assert_eq!(bot(&base).channels().unwrap().len(), MAX_PAGES);
    assert_eq!(requests.lock().unwrap().len(), MAX_PAGES);
}

#[test]
fn the_token_check_gives_the_workspace() {
    let (base, requests) = serve(|_| (200, r#"{"ok":true,"team":"Acme"}"#.into()));
    assert_eq!(bot(&base).workspace().unwrap(), "Acme");
    assert_eq!(requests.lock().unwrap()[0].path, "/auth.test");
}

#[test]
fn each_error_of_the_bot_is_clear_and_has_no_token() {
    use SlackError::*;
    let cases = [
        (200, "invalid_auth", Token),
        (200, "token_revoked", Token),
        (200, "missing_scope", Scope("chat:write".into())),
        (200, "not_in_channel", NotInChannel),
        (200, "is_archived", NoChannel),
        (200, "channel_not_found", NoChannel),
        (200, "restricted_action", Refused),
        (200, "ratelimited", TooMany(None)),
        (200, "internal_error", Server(200)),
        (429, "ratelimited", TooMany(Some(Duration::from_secs(120)))),
        (502, "", Server(502)),
        (200, "", Reply),
    ];
    for (status, code, expected) in cases {
        let body = match code {
            "" => format!("<html>{TOKEN}"),
            code => json!({ "ok": false, "error": code, "needed": TOKEN }).to_string(),
        };
        let (base, _) = serve(move |_| (status, body.clone()));
        let error = bot(&base).send_test("C1").unwrap_err();
        assert_eq!(error, expected, "{status} {code}");
        let again = matches!(expected, TooMany(_) | Server(_) | Reply);
        assert_eq!(error.can_try_again(), again, "{code}");
        assert_eq!(error.wait(), if status == 429 { Some(Duration::from_secs(120)) } else { None });
        no_secret(&error);
    }
    let (base, _) = serve(|_| (200, r#"{"ok":false,"error":"missing_scope","needed":"groups:read"}"#.into()));
    let error = bot(&base).workspace().unwrap_err();
    assert_eq!(error.to_string(), "the Slack token does not have the scope groups:read");
}

#[test]
fn each_error_of_the_webhook_is_clear_and_has_no_url() {
    use SlackError::*;
    let cases = [
        (404, "no_service", Removed),
        (410, "channel_is_archived", NoChannel),
        (403, "invalid_token", Token),
        (404, "other", Removed),
        (403, "action_prohibited", Refused),
        (400, "invalid_payload", Refused),
        (429, "rate_limited", TooMany(Some(Duration::from_secs(120)))),
        (500, "rollup_error", Server(500)),
        (200, r#"{"ok":false,"error":"channel_not_found"}"#, NoChannel),
        (200, "what", Reply),
    ];
    for (status, body, expected) in cases {
        let (base, _) = serve(move |_| (status, body.into()));
        let error = webhook(&base).send_test().unwrap_err();
        assert_eq!(error, expected, "{status} {body}");
        no_secret(&error);
    }
}

#[test]
fn no_server_gives_an_error_with_no_secret() {
    let base = format!("http://{}", TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap());
    for error in [webhook(&base).send_test().unwrap_err(), bot(&base).send_test("C1").unwrap_err()] {
        assert_eq!(error, SlackError::Http(HttpError::NoConnection));
        no_secret(&error);
    }
}

#[test]
fn only_a_slack_address_is_saved() {
    let dir = std::env::temp_dir().join(format!("kartaro-slack-{}", std::process::id()));
    for url in [
        "",
        "http://hooks.slack.com/services/x",
        "https://hooks.slack.com.example.com/x",
        "https://hooks.slack.com@example.com/x",
        "https://hooks.slack.com/",
        "https://hooks.slack.com/a b",
    ] {
        let error = save_webhook(&dir, url).unwrap_err().to_string();
        assert!(error.contains("not a Slack webhook") && !error.contains("example"), "{error}");
    }
    assert!(!dir.exists());
    let url = "https://hooks.slack.com/services/T0/B0/x";
    save_webhook(&dir, url).unwrap();
    assert_eq!(secrets::read(&dir).unwrap().get(Secret::SlackWebhook), Some(url));
    for token in ["", "a b", "a\nb"] {
        assert_eq!(Bot::new(API, token).err(), Some(SlackError::Token));
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
