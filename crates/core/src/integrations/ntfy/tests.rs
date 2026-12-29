use super::*;
use crate::alert::notice;
use crate::integrations::server::{self, Requests};

const TOPIC: &str = "kartaro-fake-secret-topic";
const TOKEN: &str = "tk_fake_token";

fn serve(status: u16) -> (String, Requests) {
    server::serve(move |_| {
        let headers = if status == 429 { "Retry-After: 120\r\n" } else { "" };
        (status, headers.into(), format!("{{\"error\":\"{TOPIC} {TOKEN}\"}}"))
    })
}

fn ntfy(server: &str, token: Option<&str>) -> Ntfy {
    Ntfy::with(Client::direct(), server, TOPIC, token).unwrap()
}

fn alert(kind: AlertKind) -> Alert {
    Alert {
        kind,
        project: "api".into(),
        card: Some("api#12".into()),
        title: "Revisão pronta 🚀".into(),
        body: "Ação: é agora?".into(),
    }
}

#[test]
fn the_message_goes_to_the_root_with_the_token() {
    let (base, requests) = serve(200);
    ntfy(&format!("{base}/"), Some(TOKEN)).send_alert(&alert(AlertKind::Question)).unwrap();
    ntfy(&base, Some("  ")).send_test().unwrap();
    let requests = requests.lock().unwrap();
    assert_eq!((requests[0].method.as_str(), requests[0].path.as_str()), ("POST", "/"));
    assert!(requests[0].head.contains("authorization: bearer tk_fake_token"));
    let text = "Ação: é agora?\napi#12";
    let sent = json!({ "topic": TOPIC, "title": "Revisão pronta 🚀", "message": text, "priority": 4,
        "tags": ["question"] });
    assert_eq!(requests[0].json(), sent);
    assert!(!requests[1].head.contains("authorization"));
    assert_eq!(requests[1].json()["title"], notice::TEST_TITLE);
    assert_eq!(requests[1].json()["message"], notice::TEST_TEXT);
}

#[test]
fn review_and_plan_proposals_have_the_default_priority() {
    for kind in AlertKind::ALL {
        let default = matches!(kind, AlertKind::Review | AlertKind::PlanReady | AlertKind::PlanChange);
        assert_eq!(message(TOPIC, &alert(kind))["priority"], if default { 3 } else { 4 }, "{kind:?}");
    }
}

#[test]
fn the_errors_have_no_secret() {
    let cases = [
        (401, NtfyError::Token, false),
        (403, NtfyError::Forbidden, false),
        (404, NtfyError::Refused(404), false),
        (301, NtfyError::Refused(301), false),
        (429, NtfyError::TooMany(Some(Duration::from_secs(120))), true),
        (502, NtfyError::Server(502), true),
    ];
    let mut errors: Vec<_> = cases
        .into_iter()
        .map(|(status, expected, again)| {
            let (base, _) = serve(status);
            let error = ntfy(&base, Some(TOKEN)).send_test().unwrap_err();
            assert_eq!((&error, error.can_try_again()), (&expected, again));
            assert_eq!(error.wait(), (status == 429).then_some(Duration::from_secs(120)));
            error
        })
        .collect();
    // A port with no server, and a host that does not exist.
    for server in ["http://127.0.0.1:1", "http://kartaro.invalid"] {
        let error = ntfy(server, Some(TOKEN)).send_test().unwrap_err();
        assert_eq!(error, NtfyError::NotFound);
        errors.push(error);
    }
    for error in errors {
        let text = format!("{error} {error:?}");
        for secret in [TOPIC, TOKEN, "127.0.0.1"] {
            assert!(!text.contains(secret), "{text}");
        }
    }
}

#[test]
fn the_server_the_topic_and_the_token_are_checked() {
    fn new(server: &str, topic: &str, token: Option<&str>) -> Option<NtfyError> {
        Ntfy::new(server, topic, token).err()
    }
    assert_eq!(new("https://ntfy.sh", "a_B-1", None), None);
    assert_eq!(new("http://nas.local:8080/", &"a".repeat(64), None), None);
    for server in ["", "ntfy.sh", "https://", "ftp://x", "https://a b"] {
        assert_eq!(new(server, "t", None), Some(NtfyError::Address), "{server}");
    }
    for topic in ["", "a b", "a/b", "ção", &"a".repeat(65)] {
        assert_eq!(new("https://ntfy.sh", topic, None), Some(NtfyError::Topic), "{topic}");
    }
    assert_eq!(new("https://ntfy.sh", "t", Some("a\nb")), Some(NtfyError::Token));
}

#[test]
fn a_random_topic_is_long_and_valid() {
    let (first, second) = (random_topic().unwrap(), random_topic().unwrap());
    assert_ne!(first, second);
    assert!(first.strip_prefix("kartaro-").is_some_and(|rest| rest.len() >= 20));
    check_topic(&first).unwrap();
}
