//! The ACP conversations (P-80), with a small agent in a shell script.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use kartaro_core::config::{self, RunMode};
use kartaro_core::{
    AcpRequestKind, Actor, AgentChoice, AgentSession, NewTask, RunState, Service, SessionOwner, acp, dispatch,
};

/// The agent. The text of the prompt selects what it does. Kartaro writes the ID first in a request.
const AGENT: &str = r#"
say() { printf '%s\n' "$1"; }
chunk() { say "{\"method\":\"session/update\",\"params\":{\"update\":{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{\"type\":\"text\",\"text\":\"$1\"}}}}"; }
end() { say "{\"id\":$1,\"result\":{\"stopReason\":\"$2\"}}"; }
say 'this is not JSON'
while IFS= read -r line; do
  id=${line#*\"id\":}; id=${id%%,*}
  case "$line" in
    *'"method":"initialize"'*) say "{\"id\":$id,\"result\":{\"protocolVersion\":1,\"agentCapabilities\":{\"loadSession\":true}}}" ;;
    *'"method":"session/new"'*) say "{\"id\":$id,\"result\":{\"sessionId\":\"talk-1\",\"configOptions\":[{\"id\":\"m\",\"category\":\"model\",\"currentValue\":\"a\"}]}}" ;;
    *'"method":"session/load"'*) chunk 'an old message'; say "{\"id\":$id,\"result\":{}}" ;;
    *'"method":"session/set_config_option"'*'"value":"b"'*) say "{\"id\":$id,\"result\":{\"configOptions\":[]}}" ;;
    *'"method":"session/set_config_option"'*) say "{\"id\":$id,\"error\":{\"code\":-32602,\"message\":\"no such model\"}}" ;;
    *'"method":"session/cancel"'*) end "$turn" cancelled ;;
    *'"method":"session/prompt"'*)
      turn=$id
      case "$line" in
        *ask*) say '{"id":"p1","method":"session/request_permission","params":{"toolCall":{"title":"touch x"},"options":[{"optionId":"yes","name":"Allow","kind":"allow_once"},{"optionId":"no","name":"Deny","kind":"reject_once"}]}}' ;;
        *slow*) ;;
        *boom*) say "{\"id\":$id,\"error\":{\"code\":-32603,\"message\":\"no credits\"}}" ;;
        *die*) exit 1 ;;
        *) say '{"id":"f1","method":"fs/read_text_file","params":{}}'
           chunk hello
           say '{"method":"session/update","params":{"update":{"sessionUpdate":"usage_update","used":5,"size":9,"cost":{"amount":0.5,"currency":"USD"}}}}'
           end "$id" end_turn ;;
      esac ;;
    *'"optionId":'*) option=${line#*\"optionId\":\"}; chunk "option ${option%%\"*}"; end "$turn" end_turn ;;
  esac
done
"#;

struct Board {
    dir: PathBuf,
    svc: Service,
    config: config::Config,
}

impl Board {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("kartaro-acp-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let agent = dir.join("agent.sh");
        std::fs::write(&agent, AGENT).unwrap();
        let mut config = config::Config::default();
        let command = config::AgentCommands { acp: format!("/bin/sh {}", agent.display()), ..Default::default() };
        config.agent_commands.insert("fake".into(), command);
        let mut svc = Service::open(&dir.join("kartaro.db")).unwrap();
        svc.create_project("api", "API").unwrap();
        svc.create_task(&Actor::Human, "api", NewTask { title: "a".into(), ..Default::default() }).unwrap();
        Self { dir, svc, config }
    }

    fn start(&mut self, choice: &AgentChoice, prompt: &str, resume: bool) -> Result<i64, kartaro_core::Error> {
        let owner = SessionOwner::Task(self.svc.task("api#1").unwrap().id);
        let exe = Path::new("true");
        dispatch::start_talk(&mut self.svc, &self.dir, exe, &self.config, owner, choice, &self.dir, prompt, resume)
    }

    /// Starts a conversation and its process, in a thread.
    fn talk(&mut self, prompt: &str, resume: bool) -> (i64, JoinHandle<()>) {
        let id = self.start(&AgentChoice::of("fake"), prompt, resume).unwrap();
        (id, self.exec(id))
    }

    fn exec(&self, id: i64) -> JoinHandle<()> {
        let dir = self.dir.clone();
        std::thread::spawn(move || {
            let mut svc = Service::open(&dir.join("kartaro.db")).unwrap();
            dispatch::exec_talk(&mut svc, &dir, id).unwrap();
        })
    }

    fn events(&self, id: i64) -> String {
        std::fs::read_to_string(acp::events_path(&self.dir, id)).unwrap_or_default()
    }

    fn wait(&self, id: i64, what: &str, ready: impl Fn(&Self, &AgentSession) -> bool) {
        let start = Instant::now();
        while !ready(self, &self.svc.session(id).unwrap()) {
            assert!(start.elapsed() < Duration::from_secs(20), "no {what}: {}", self.events(id));
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn wait_text(&self, id: i64, text: &str) {
        self.wait(id, text, |b, _| b.events(id).contains(text));
    }

    fn close(&mut self, id: i64, process: JoinHandle<()>) {
        self.svc.send_acp(id, AcpRequestKind::Close, "").unwrap();
        process.join().unwrap();
        assert!(!self.svc.session(id).unwrap().running);
        assert!(self.svc.acp_requests(id).unwrap().is_empty());
    }
}

impl Drop for Board {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_conversation_takes_messages_and_continues() {
    let mut b = Board::new("messages");
    let (id, process) = b.talk("first", false);
    b.wait(id, "end of the turn", |_, s| s.turn == "idle");
    let s = b.svc.session(id).unwrap();
    assert!(s.acp && s.running && s.session == "talk-1");
    assert_eq!(b.svc.open_talks().unwrap().len(), 1);
    b.wait_text(id, "hello");

    assert!(b.svc.send_acp(id, AcpRequestKind::Message, "  ").is_err());
    assert!(b.svc.send_acp(id, AcpRequestKind::Permission, "x").is_err());
    b.svc.send_acp(id, AcpRequestKind::Message, "second").unwrap();
    b.wait_text(id, "\"text\":\"second\"");
    b.close(id, process);
    assert!(b.svc.send_acp(id, AcpRequestKind::Message, "late").is_err());
    assert!(b.svc.open_talks().unwrap().is_empty());

    // The old messages that the agent sends again are not new events.
    let (id, process) = b.talk("", true);
    b.wait(id, "idle conversation", |_, s| s.turn == "idle");
    assert!(!b.events(id).contains("an old message"));
    b.close(id, process);
}

#[test]
fn the_first_answer_to_a_permission_counts() {
    let mut b = Board::new("permission");
    let (id, process) = b.talk("ask me", false);
    b.wait(id, "permission", |b, _| !b.svc.acp_requests(id).unwrap().is_empty());
    let request = b.svc.acp_requests(id).unwrap().remove(0);
    assert_eq!(acp::permissions(std::slice::from_ref(&request)).count(), 1);
    assert!(request.body.contains("touch x"));
    assert!(b.svc.answer_permission(request.id, "maybe").is_err());
    b.svc.answer_permission(request.id, "no").unwrap();
    assert!(b.svc.answer_permission(request.id, "yes").is_err());
    b.wait_text(id, "option no");
    b.close(id, process);
}

#[test]
fn skip_permissions_permits_one_time() {
    let mut b = Board::new("skip");
    b.config.skip_permissions.push("fake".into());
    let (id, process) = b.talk("ask me", false);
    b.wait_text(id, "option yes");
    b.close(id, process);
}

#[test]
fn the_human_stops_a_turn() {
    let mut b = Board::new("cancel");
    let (id, process) = b.talk("slow", false);
    b.wait_text(id, "slow");
    b.svc.send_acp(id, AcpRequestKind::Cancel, "").unwrap();
    b.wait_text(id, "cancelled");
    // An open permission request ends with the turn.
    b.svc.send_acp(id, AcpRequestKind::Message, "ask").unwrap();
    b.wait(id, "permission", |b, _| {
        b.svc.acp_requests(id).unwrap().iter().any(|r| r.kind == AcpRequestKind::Permission)
    });
    b.svc.send_acp(id, AcpRequestKind::Cancel, "").unwrap();
    b.wait(id, "end of the turn", |b, s| s.turn == "idle" && b.svc.acp_requests(id).unwrap().is_empty());
    // Close also stops a turn.
    b.svc.send_acp(id, AcpRequestKind::Message, "slow again").unwrap();
    b.wait_text(id, "slow again");
    b.close(id, process);
}

#[test]
fn an_error_keeps_the_conversation_and_a_dead_agent_ends_it() {
    let mut b = Board::new("errors");
    let (id, process) = b.talk("boom", false);
    b.wait_text(id, "no credits");
    b.wait(id, "end of the turn", |_, s| s.turn == "idle");
    b.svc.send_acp(id, AcpRequestKind::Message, "die").unwrap();
    process.join().unwrap();
    assert!(b.events(id).contains("the agent process stopped"));
    assert!(!b.svc.session(id).unwrap().running);
}

#[test]
fn the_model_goes_to_the_agent() {
    let mut b = Board::new("model");
    let choice = |model: &str| AgentChoice { model: model.into(), ..AgentChoice::of("fake") };
    let id = b.start(&choice("b"), "hi", false).unwrap();
    let process = b.exec(id);
    b.wait_text(id, "hello");
    b.close(id, process);

    let id = b.start(&choice("c"), "hi", false).unwrap();
    b.exec(id).join().unwrap();
    assert!(b.events(id).contains("the agent cannot take the model c: no such model"), "{}", b.events(id));

    let effort = AgentChoice { effort: "high".into(), ..AgentChoice::of("fake") };
    let id = b.start(&effort, "hi", false).unwrap();
    b.exec(id).join().unwrap();
    assert!(b.events(id).contains("cannot take the effort high"), "{}", b.events(id));
}

#[test]
fn a_start_needs_a_command_and_its_program() {
    let mut b = Board::new("start");
    let error = b.start(&AgentChoice::of("other"), "hi", false).unwrap_err().to_string();
    assert!(error.contains("no ACP command"), "{error}");
    let profile = AgentChoice { profile: "p".into(), ..AgentChoice::of("fake") };
    assert!(b.start(&profile, "hi", false).unwrap_err().to_string().contains("agent profile"));
    let missing = config::AgentCommands { acp: "kartaro-no-such-program".into(), ..Default::default() };
    b.config.agent_commands.insert("codex".into(), missing);
    let error = b.start(&AgentChoice::of("codex"), "hi", false).unwrap_err().to_string();
    assert!(error.contains("npm install -g @agentclientprotocol/codex-acp"), "{error}");
}

/// Puts a run of the workflow in ACP mode in the queue and starts it.
fn start_run(b: &mut Board, prompt: &str) -> i64 {
    use kartaro_core::{Rule, Workflow};
    let dir = b.dir.clone();
    b.svc.link_repo("api", "path:/nowhere", Some(&dir)).unwrap();
    let work = Rule { enabled: true, mode: Some(RunMode::Acp), prompt: prompt.into(), choice: AgentChoice::of("fake") };
    b.svc.set_workflow(&Actor::Human, "api", Workflow { work, ..Default::default() }).unwrap();
    let step = dispatch::Dispatcher::new(dir, "true".into(), false, None).tick(&mut b.svc, &b.config);
    assert!(step.errors.is_empty(), "{:?}", step.errors);
    step.started[0].0.id
}

fn exec_run(b: &Board, id: i64) -> JoinHandle<()> {
    let dir = b.dir.clone();
    std::thread::spawn(move || {
        let mut svc = Service::open(&dir.join("kartaro.db")).unwrap();
        dispatch::exec(&mut svc, &dir, id).unwrap();
    })
}

#[test]
fn a_run_waits_for_a_message_and_fails_when_the_human_closes_it() {
    let mut b = Board::new("run");
    let run = start_run(&mut b, "do it");
    let process = exec_run(&b, run);
    let id = b.svc.last_session(SessionOwner::Run(run)).unwrap().unwrap().id;
    b.wait(id, "end of the turn", |_, s| s.turn == "idle");
    assert!(b.svc.run(run).unwrap().state.active());
    b.close(id, process);
    let ended = b.svc.run(run).unwrap();
    assert_eq!(ended.state, RunState::Failed);
    assert!(ended.reason.contains("did not finish the card"), "{}", ended.reason);
}

#[test]
fn an_error_of_the_agent_fails_the_run() {
    let mut b = Board::new("run-error");
    let run = start_run(&mut b, "boom");
    exec_run(&b, run).join().unwrap();
    let ended = b.svc.run(run).unwrap();
    assert_eq!((ended.state, ended.reason.as_str()), (RunState::Failed, "no credits"));
}

#[test]
fn a_schedule_ends_with_its_first_turn() {
    use kartaro_core::{ScheduleAction, ScheduleDraft, ScheduleState, Timing};
    for (prompt, state) in [("hi", ScheduleState::Done), ("boom", ScheduleState::Failed)] {
        let mut b = Board::new(&format!("schedule-{prompt}"));
        let dir = b.dir.clone();
        b.svc.link_repo("api", "path:/nowhere", Some(&dir)).unwrap();
        let action =
            ScheduleAction::Agent { choice: AgentChoice::of("fake"), prompt: prompt.into(), mode: Some(RunMode::Acp) };
        let timing = Timing::Every { hours: 1, start: 0 };
        let draft = ScheduleDraft { name: "s".into(), action, timing, catch_up: false, overlap: false };
        let zone = jiff::tz::TimeZone::UTC;
        let schedule = b.svc.save_schedule(&Actor::Human, "api", None, draft, &zone).unwrap();
        b.svc.run_schedule_now(&Actor::Human, schedule.id).unwrap();
        let step = dispatch::Dispatcher::new(dir.clone(), "true".into(), false, None).tick(&mut b.svc, &b.config);
        assert!(step.errors.is_empty(), "{:?}", step.errors);
        let run = b.svc.schedule_runs(schedule.id).unwrap().remove(0);
        dispatch::exec_schedule(&mut b.svc, &dir, run.id).unwrap();
        assert_eq!(b.svc.schedule_runs(schedule.id).unwrap()[0].state, state);
    }
}

#[test]
fn a_stopped_run_stops_its_agent() {
    let mut b = Board::new("run-stop");
    let run = start_run(&mut b, "slow");
    let process = exec_run(&b, run);
    let id = b.svc.last_session(SessionOwner::Run(run)).unwrap().unwrap().id;
    b.wait_text(id, "slow");
    b.svc.cancel_run(&Actor::Human, run).unwrap();
    process.join().unwrap();
    assert_eq!(b.svc.run(run).unwrap().state, RunState::Cancelled);
    assert!(!b.svc.session(id).unwrap().running);
}

/// With no board and no `kartaro work`, nothing writes the state of the run. Its process must see the end.
#[test]
fn a_complete_card_finishes_the_run_without_a_dispatcher() {
    use kartaro_core::{Status, TaskUpdate};
    let mut b = Board::new("run-done");
    let run = start_run(&mut b, "hi");
    let process = exec_run(&b, run);
    let id = b.svc.last_session(SessionOwner::Run(run)).unwrap().unwrap().id;
    b.wait(id, "end of the turn", |_, s| s.turn == "idle");
    assert!(!b.svc.run_finished(run).unwrap());
    b.svc.update_task(&Actor::Human, "api#1", TaskUpdate { status: Some(Status::Done), ..Default::default() }).unwrap();
    assert!(b.svc.run(run).unwrap().state.active());
    assert!(b.svc.run_finished(run).unwrap());
    b.close(id, process);
    assert_eq!(b.svc.run(run).unwrap().state, RunState::Done);
    assert!(b.svc.run_finished(run).unwrap());
}

#[test]
fn a_plan_fails_with_its_conversation() {
    let mut b = Board::new("plan");
    let dir = b.dir.clone();
    b.svc.link_repo("api", "path:/nowhere", Some(&dir)).unwrap();
    for (prompt, reason) in [("hi", "the agent ended"), ("die", "the agent process stopped")] {
        let plan = b.svc.start_plan(&Actor::Human, "api", "goal", AgentChoice::of("fake")).unwrap();
        let (owner, choice) = (SessionOwner::Plan(plan.id), AgentChoice::of("fake"));
        let exe = Path::new("true");
        let id = dispatch::start_talk(&mut b.svc, &dir, exe, &b.config, owner, &choice, &dir, prompt, false).unwrap();
        let process = b.exec(id);
        if prompt == "hi" {
            b.wait(id, "end of the turn", |_, s| s.turn == "idle");
            b.close(id, process);
        } else {
            process.join().unwrap();
        }
        let plan = b.svc.plan(plan.id).unwrap();
        assert_eq!((plan.state, plan.reason.as_str()), (kartaro_core::PlanState::Failed, reason));
    }
}

#[test]
fn messages_wait_for_the_turn_and_a_process_starts_one_time() {
    let mut b = Board::new("queue");
    let (id, process) = b.talk("slow", false);
    b.wait_text(id, "slow");
    b.svc.send_acp(id, AcpRequestKind::Message, "one").unwrap();
    b.svc.send_acp(id, AcpRequestKind::Message, "two").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(!b.events(id).contains("\"one\""));
    b.svc.send_acp(id, AcpRequestKind::Cancel, "").unwrap();
    b.wait_text(id, "\"two\"");
    let events = b.events(id);
    assert!(events.find("\"one\"").unwrap() < events.find("\"two\"").unwrap());
    b.close(id, process);
    let error = dispatch::exec_talk(&mut b.svc, &b.dir, id).unwrap_err().to_string();
    assert!(error.contains("ended"), "{error}");

    let owner = SessionOwner::Task(b.svc.task("api#1").unwrap().id);
    let exe = Path::new("/no/such/kartaro");
    let choice = AgentChoice::of("fake");
    let start = dispatch::start_talk(&mut b.svc, &b.dir, exe, &b.config, owner, &choice, &b.dir, "hi", false);
    assert!(start.unwrap_err().to_string().contains("cannot start the agent"));
    assert!(b.svc.open_talks().unwrap().is_empty());
}
