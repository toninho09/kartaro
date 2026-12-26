//! The external alerts from end to end: `kartaro work` with no board sends to two destinations, ntfy with
//! a local HTTP server and a custom command that writes a file.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kartaro_core::config::{self, AlertKind, AlertWhen, Config, RunMode};
use kartaro_core::secrets::{self, Secret};
use kartaro_core::{
    AcpRequestKind, Actor, AgentChoice, AlertSettings, Concurrency, Rule, RunState, Service, SessionOwner, Workflow,
};

/// The headless agent. The prompt selects what it does.
const HEADLESS_AGENT: &str = r#"#!/bin/sh
call() {
  { printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"fake","version":"1"}}}' \
    '{"jsonrpc":"2.0","method":"notifications/initialized"}' \
    "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{\"name\":\"$1\",\"arguments\":$2}}"; sleep 2; } | "$KARTARO_BIN" mcp
}
case "$1" in
  Question*)
    call update_task '{"id":"api#1","status":"doing"}'
    call ask_human '{"id":"api#1","questions":[{"question":"Which database?"}],"timeout_s":1}' ;;
  Review*)
    call update_task '{"id":"api#2","status":"doing"}'
    call update_task '{"id":"api#2","status":"review","code":{"none":true}}' ;;
  *) exit 1 ;;
esac
"#;

/// The ACP agent. It asks for one permission and waits for the answer.
const ACP_AGENT: &str = r#"
say() { printf '%s\n' "$1"; }
while IFS= read -r line; do
  id=${line#*\"id\":}; id=${id%%,*}
  case "$line" in
    *'"method":"initialize"'*) say "{\"id\":$id,\"result\":{\"protocolVersion\":1,\"agentCapabilities\":{}}}" ;;
    *'"method":"session/new"'*) say "{\"id\":$id,\"result\":{\"sessionId\":\"talk-1\"}}" ;;
    *'"method":"session/prompt"'*) say '{"id":"p1","method":"session/request_permission","params":{"toolCall":{"title":"touch x"},"options":[{"optionId":"no","name":"Deny","kind":"reject_once"}]}}' ;;
  esac
done
"#;

/// A request that the local server got: the path and the body.
type Requests = Arc<Mutex<Vec<(String, String)>>>;

/// A minimal HTTP server on a free port. It answers `200` to each request.
fn server() -> (String, Requests) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let requests = Requests::default();
    let received = requests.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut reader = BufReader::new(stream.unwrap());
            let (mut first, mut line, mut length) = (String::new(), String::new(), 0);
            reader.read_line(&mut first).unwrap();
            while reader.read_line(&mut line).unwrap() > 2 {
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                line.clear();
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let path = first.split_whitespace().nth(1).unwrap_or_default().to_string();
            received.lock().unwrap().push((path, String::from_utf8(body).unwrap()));
            let reply = b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            reader.get_mut().write_all(reply).unwrap();
        }
    });
    (url, requests)
}

/// Writes one line for each send. It fails for a question.
const COMMAND: &str =
    r#"echo "$KARTARO_ALERT_KIND $KARTARO_ALERT_CARD" >> sent; [ "$KARTARO_ALERT_KIND" != question ]"#;

/// The data folder and `kartaro work`. The drop stops the processes, also after a failed assert.
struct Board {
    dir: PathBuf,
    work: Option<Child>,
}

impl Drop for Board {
    fn drop(&mut self) {
        if let Some(work) = &mut self.work {
            let _ = work.kill();
            let _ = work.wait();
        }
        // The process of the conversation does not stop with `work`.
        if let Ok(mut svc) = Service::open(&self.dir.join("kartaro.db")) {
            let talks: Vec<_> = (1..=4)
                .filter_map(|n| svc.task_detail(&format!("api#{n}")).ok())
                .flat_map(|t| t.runs)
                .filter_map(|run| svc.last_session(SessionOwner::Run(run.id)).ok().flatten())
                .filter(|s| s.running)
                .map(|s| s.id)
                .collect();
            for id in talks {
                let _ = svc.send_acp(id, AcpRequestKind::Close, "");
                wait_for(|| !svc.session(id).is_ok_and(|s| s.running));
            }
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// `false` after 40 seconds with no success.
fn wait_for(mut done: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while !done() {
        if start.elapsed() > Duration::from_secs(40) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    true
}

fn kartaro(dir: &Path, cwd: &Path, args: &[&str]) {
    let out = Command::new(env!("CARGO_BIN_EXE_kartaro"))
        .args(args)
        .env("KARTARO_HOME", dir)
        .current_dir(cwd)
        .output()
        .unwrap();
    assert!(out.status.success(), "kartaro {args:?} failed: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn work_with_no_board_sends_each_alert_to_each_destination_one_time() {
    let dir = std::env::temp_dir().join(format!("kartaro-cli-alerts-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let repo = dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let mut board = Board { dir: dir.clone(), work: None };

    let (url, requests) = server();
    let headless = dir.join("headless.sh");
    std::fs::write(&headless, HEADLESS_AGENT).unwrap();
    kartaro_core::platform::make_executable(&headless).unwrap();
    let acp = dir.join("acp.sh");
    std::fs::write(&acp, ACP_AGENT).unwrap();
    let mut config = Config::default();
    let agent = config::AgentCommands {
        headless: format!("{} {{prompt}}", headless.display()),
        acp: format!("/bin/sh {}", acp.display()),
        ..Default::default()
    };
    config.agent_commands.insert("fake".into(), agent);
    config.alerts.command = COMMAND.into();
    config.alerts.when = AlertWhen::BoardClosed;
    config.alerts.muted = vec![AlertKind::AgentFailed];
    config.integrations.ntfy.enabled = true;
    config.integrations.ntfy.server = url;
    config.integrations.ntfy.muted = vec![AlertKind::AgentFailed];
    secrets::set(&dir, Secret::NtfyTopic, "kartaro-test").unwrap();
    config::save(&dir, &config).unwrap();

    kartaro(&dir, &repo, &["project", "add", "api"]);
    let mut svc = Service::open(&dir.join("kartaro.db")).unwrap();
    // The first collect only marks the present state. Do it before the first event, so no event is lost.
    svc.collect_alerts(&AlertSettings { config: config.clone(), ..Default::default() }).unwrap();

    let work = Command::new(env!("CARGO_BIN_EXE_kartaro"))
        .args(["work", "-p", "api"])
        .env("KARTARO_HOME", &dir)
        .env("KARTARO_BIN", env!("CARGO_BIN_EXE_kartaro"))
        .env("NO_PROXY", "127.0.0.1")
        .env("no_proxy", "127.0.0.1")
        .env_remove("KARTARO_TALK")
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    board.work = Some(work);

    // Adds the next card, for an agent that does what `prompt` says.
    let mut card = |mode, prompt: &str| {
        let work = Rule { enabled: true, mode: Some(mode), choice: AgentChoice::of("fake"), prompt: prompt.into() };
        // The run of the open question stays, so the next cards must not wait for it.
        let workflow = Workflow { work, concurrency: Concurrency::Parallel, max_parallel: 4, ..Default::default() };
        svc.set_workflow(&Actor::Human, "api", workflow).unwrap();
        kartaro(&dir, &repo, &["add", &format!("{prompt} card"), "-p", "api"]);
    };
    let count = || requests.lock().unwrap().len();
    let sent = || std::fs::read_to_string(dir.join("sent")).unwrap_or_default();
    let lines = || sent().lines().count();
    let run_failed = |r: &str| {
        let svc = Service::open(&dir.join("kartaro.db")).unwrap();
        svc.task_detail(r).unwrap().runs.iter().any(|run| run.state == RunState::Failed)
    };

    card(RunMode::Headless, "Question");
    assert!(wait_for(|| count() == 1 && lines() == 1), "no alert of the question: {}", sent());
    // The command failed. Its next attempt comes now and not after a minute. Wait for the result first.
    let db = rusqlite::Connection::open(dir.join("kartaro.db")).unwrap();
    db.busy_timeout(Duration::from_secs(5)).unwrap();
    let retry = "UPDATE alert_deliveries SET next_try_at = 0 WHERE destination = 'command' AND attempts = 1 \
                 AND error != ''";
    assert!(wait_for(|| db.execute(retry, []).unwrap() == 1), "the command has no failed attempt");
    assert!(wait_for(|| lines() == 2), "no second attempt of the command: {}", sent());
    card(RunMode::Headless, "Review");
    assert!(wait_for(|| count() == 2 && lines() == 3), "no alert of the review: {}", sent());
    // This event is off. It comes before the permission, so its alert would come first.
    card(RunMode::Headless, "Fail");
    assert!(wait_for(|| run_failed("api#3")), "the agent did not fail");
    card(RunMode::Acp, "Permission: ask");
    assert!(wait_for(|| count() == 3 && lines() == 4), "no alert of the permission: {}", sent());
    // Some more steps of `work` must not send an alert again.
    std::thread::sleep(Duration::from_secs(3));

    assert_eq!(sent(), "question api#1\nquestion api#1\nreview api#2\nagent_waiting api#4\n");
    let requests = requests.lock().unwrap();
    let messages: Vec<serde_json::Value> =
        requests.iter().map(|(_, body)| serde_json::from_str(body).unwrap()).collect();
    assert!(requests.iter().all(|(path, _)| path == "/"), "{requests:?}");
    assert!(messages.iter().all(|m| m["topic"] == "kartaro-test"), "{messages:?}");
    let titles: Vec<_> = messages.iter().map(|m| m["title"].as_str().unwrap()).collect();
    assert_eq!(titles, ["api#1 asks you", "api#2 is ready for review", "fake api#4"]);
}
