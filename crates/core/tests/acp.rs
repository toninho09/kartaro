//! The ACP conversations (P-80), with a small agent in a shell script.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use kartaro_core::config::{self, RunMode};
use kartaro_core::{
    AcpRequest, AcpRequestKind, Actor, AgentChoice, AgentSession, AlertSettings, Answer, Concurrency, CostKind,
    DraftReviewState, MemberDraft, NewTask, PlanItem, PlanState, Question, QuestionOption, Rule, RunState, Service,
    SessionOwner, Status, TalkAnswer, TalkQuestion, TaskUpdate, Verdict, Workflow, acp, dispatch,
};
use serde_json::json;

/// The agent. The text of the prompt selects what it does. Kartaro writes the ID first in a request.
const AGENT: &str = r#"
say() { printf '%s\n' "$1"; }
chunk() { say "{\"method\":\"session/update\",\"params\":{\"update\":{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{\"type\":\"text\",\"text\":\"$1\"}}}}"; }
end() { say "{\"id\":$1,\"result\":{\"stopReason\":\"$2\"}}"; }
models='"configOptions":[{"id":"m","category":"model","currentValue":"a","options":[{"value":"a"},{"value":"b"},{"value":"d"},{"value":"full"}]}]'
commands() { [ -f "${0%/*}/commands" ] && say '{"method":"session/update","params":{"update":{"sessionUpdate":"available_commands_update","availableCommands":[{"name":"compact","description":"d"}]}}}'; }
say 'this is not JSON'
while IFS= read -r line; do
  id=${line#*\"id\":}; id=${id%%,*}
  case "$line" in *'"method":"session/new"'*|*'"method":"session/load"'*) commands ;; esac
  case "$line" in *'"method":"session/prompt"'*) printf '%s\n' "$line" >> "${0%/*}/prompts" ;; esac
  case "$line" in *'"method":"session/set_config_option"'*) printf '%s\n' "$line" >> "${0%/*}/config" ;; esac
  case "$line" in *'"method":"session/prompt"'*) echo "${KARTARO_MEMBER-none}" >> "${0%/*}/member" ;; esac
  # The words of the context of a member must not select an action.
  case "$line" in *'You are Ana'*) line="${line%%You are Ana*}${line#*before your memory.}" ;; esac
  case "$line" in
    *'"method":"initialize"'*) printf '%s\n' "$line" >> "${0%/*}/initialize"; say "{\"id\":$id,\"result\":{\"protocolVersion\":1,\"agentCapabilities\":{\"loadSession\":true}}}" ;;
    *'"method":"session/new"'*'"--talk"'*) talk=${line#*\"--talk\",\"}; talk=${talk%%\"*}; say "{\"id\":$id,\"result\":{\"sessionId\":\"talk-1\",$models}}" ;;
    *'"method":"session/load"'*'"--talk"'*) talk=${line#*\"--talk\",\"}; talk=${talk%%\"*}; chunk 'an old message'; o=; [ -f "${0%/*}/load-model" ] && o="\"configOptions\":[{\"id\":\"m\",\"category\":\"model\",\"currentValue\":\"z\"}]"; say "{\"id\":$id,\"result\":{$o}}" ;;
    *'"method":"session/new"'*) say "{\"id\":$id,\"result\":{\"sessionId\":\"talk-1\",$models}}" ;;
    *'"method":"session/load"'*) chunk 'an old message'; say "{\"id\":$id,\"result\":{}}" ;;
    *'"method":"session/set_config_option"'*'"value":"full"'*) say "{\"id\":$id,\"result\":{\"configOptions\":[{\"id\":\"m\",\"category\":\"model\",\"currentValue\":\"full-1\"},{\"id\":\"e\",\"category\":\"thought_level\",\"currentValue\":\"low\"}]}}" ;;
    *'"method":"session/set_config_option"'*'"value":"high"'*) say "{\"id\":$id,\"result\":{\"configOptions\":[{\"id\":\"e\",\"category\":\"thought_level\",\"currentValue\":\"high\"}]}}" ;;
    *'"method":"session/set_config_option"'*'"value":"b"'*) say "{\"id\":$id,\"result\":{\"configOptions\":[]}}" ;;
    *'"method":"session/set_config_option"'*) say "{\"id\":$id,\"error\":{\"code\":-32602,\"message\":\"no such model\"}}" ;;
    *'"method":"session/cancel"'*) end "$turn" cancelled ;;
    *'"method":"session/prompt"'*)
      turn=$id
      case "$line" in
        # Before `ask`: the text about questions has this word.
        *compact*|*'is wrong'*) end "$id" end_turn ;;
        *ask*) say '{"id":"p1","method":"session/request_permission","params":{"toolCall":{"title":"touch x"},"options":[{"optionId":"yes","name":"Allow","kind":"allow_once"},{"optionId":"no","name":"Deny","kind":"reject_once"}]}}' ;;
        *pick*) say '{"id":"c1","method":"session/request_permission","params":{"toolCall":{"title":"Color: Which?"},"options":[{"optionId":"option_0","name":"Red","kind":"allow_once"},{"optionId":"option_1","name":"Blue","kind":"allow_once"}]}}' ;;
        *odd*) say '{"id":"e2","method":"elicitation/create","params":{"mode":"form","message":"How many?","requestedSchema":{"properties":{"n":{"type":"integer"}}}}}' ;;
        *form*) say '{"id":"e1","method":"elicitation/create","params":{"mode":"form","message":"Which color?","requestedSchema":{"properties":{"q0":{"type":"string","title":"Color","oneOf":[{"const":"r","title":"Red"},{"const":"b","title":"Blue"}]},"q0_custom":{"type":"string","title":"Other"}}}}}' ;;
        *back*) say '{"id":"e3","method":"elicitation/create","params":{"mode":"form","message":"Which color?","requestedSchema":{"properties":{"q0":{"type":"boolean","title":"Sure?"}}}}}'
           say '{"method":"$/cancel_request","params":{"requestId":"e3"}}' ;;
        *which*) chunk "server of $talk"; end "$id" end_turn ;;
        *own*) say '{"id":"p2","method":"session/request_permission","params":{"toolCall":{"title":"MCP Tool","rawInput":{"ServerName":"kartaro-chat"}},"options":[{"optionId":"allow","name":"Allow","kind":"allow_once"},{"optionId":"deny","name":"Deny","kind":"reject_once"}]}}' ;;
        *slow*) ;;
        *boom*) say "{\"id\":$id,\"error\":{\"code\":-32603,\"message\":\"no credits\"}}" ;;
        *die*) exit 1 ;;
        *) say '{"id":"f1","method":"fs/read_text_file","params":{}}'
           chunk hello
           say '{"method":"session/update","params":{"update":{"sessionUpdate":"usage_update","used":5,"size":9,"cost":{"amount":0.5,"currency":"USD"}}}}'
           end "$id" end_turn ;;
      esac ;;
    *'"content":{"q0":"b","q0_custom":"dark"}'*) chunk 'got both'; end "$turn" end_turn ;;
    *'"action":"decline"'*) chunk 'got decline'; end "$turn" end_turn ;;
    *'"action":"cancel"'*'"e3"'*|*'"e3"'*'"action":"cancel"'*) chunk 'got withdraw'; end "$turn" end_turn ;;
    *'"action":"cancel"'*) chunk 'got cancel' ;;
    *'"error":'*'type integer'*) chunk 'got error'; end "$turn" end_turn ;;
    *'"optionId":'*) option=${line#*\"optionId\":\"}; chunk "option ${option%%\"*}"; end "$turn" end_turn ;;
  esac
done
"#;

const SHORT_IDLE: Duration = Duration::from_millis(300);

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
        // Claude asks with a form, `fake` with the MCP server.
        config.agent_commands.insert("claude".into(), command.clone());
        config.agent_commands.insert("pi".into(), command.clone());
        config.agent_commands.insert("cursor-agent".into(), command.clone());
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
        self.talk_with("fake", prompt, resume)
    }

    fn talk_with(&mut self, agent: &str, prompt: &str, resume: bool) -> (i64, JoinHandle<()>) {
        let id = self.start(&AgentChoice::of(agent), prompt, resume).unwrap();
        (id, self.exec(id))
    }

    fn exec(&self, id: i64) -> JoinHandle<()> {
        let dir = self.dir.clone();
        std::thread::spawn(move || {
            let mut svc = Service::open(&dir.join("kartaro.db")).unwrap();
            dispatch::exec_talk(&mut svc, &dir, id).unwrap();
        })
    }

    /// Like `exec`, with a short time for the idle close.
    fn exec_idle(&self, id: i64) -> JoinHandle<()> {
        let dir = self.dir.clone();
        std::thread::spawn(move || {
            let mut svc = Service::open(&dir.join("kartaro.db")).unwrap();
            dispatch::exec_talk_with(&mut svc, &dir, id, SHORT_IDLE).unwrap();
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

    /// Waits for the next question of the agent.
    fn question(&self, id: i64) -> AcpRequest {
        let open = |b: &Self| {
            b.svc.acp_requests(id).unwrap().into_iter().find(|r| acp::questions(std::slice::from_ref(r)).count() == 1)
        };
        self.wait(id, "question", |b, _| open(b).is_some());
        open(self).unwrap()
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

    let id = b.start(&choice("d"), "hi", false).unwrap();
    b.exec(id).join().unwrap();
    assert!(b.events(id).contains("the agent cannot take the model d: no such model"), "{}", b.events(id));

    // The list of the agent does not have the model. Kartaro does not send it.
    let id = b.start(&choice("c"), "hi", false).unwrap();
    b.exec(id).join().unwrap();
    assert!(b.events(id).contains("the agent cannot take the model c: its list has a, b, d, full"), "{}", b.events(id));
    let config = std::fs::read_to_string(b.dir.join("config")).unwrap();
    assert!(!config.contains("\"value\":\"c\""), "{config}");

    let effort = AgentChoice { effort: "high".into(), ..AgentChoice::of("fake") };
    let id = b.start(&effort, "hi", false).unwrap();
    b.exec(id).join().unwrap();
    assert!(b.events(id).contains("cannot take the effort high"), "{}", b.events(id));
}

#[test]
fn cursor_gets_the_names_of_the_models_and_a_separate_effort() {
    let mut b = Board::new("picker");
    let initialize = |b: &Board| std::fs::read_to_string(b.dir.join("initialize")).unwrap();

    let (id, process) = b.talk_with("cursor-agent", "hi", false);
    b.wait_text(id, "hello");
    b.close(id, process);
    assert!(initialize(&b).contains("\"_meta\":{\"parameterizedModelPicker\":true}"), "{}", initialize(&b));

    let (id, process) = b.talk_with("fake", "hi", false);
    b.wait_text(id, "hello");
    b.close(id, process);
    let last = initialize(&b).lines().last().unwrap().to_string();
    assert!(!last.contains("parameterizedModelPicker"), "{last}");
}

/// The `setup` events of a conversation.
fn setups(b: &Board, id: i64) -> Vec<serde_json::Value> {
    let events = b.events(id);
    let events = events.lines().filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok());
    let setups = events.filter(|e| e["kind"] == "setup");
    // Without the time of the event.
    setups.filter_map(|mut e| e.as_object_mut()?.remove("at").map(|_| e)).collect()
}

#[test]
fn each_start_saves_the_model_and_the_effort_in_use() {
    let mut b = Board::new("setup");
    let mut setup = |model: &str, effort: &str| {
        let choice = AgentChoice { model: model.into(), effort: effort.into(), ..AgentChoice::of("fake") };
        let id = b.start(&choice, "hi", false).unwrap();
        let process = b.exec(id);
        b.wait_text(id, "hello");
        b.close(id, process);
        setups(&b, id)
    };
    // The values of the agent. It has no effort option.
    assert_eq!(setup("", ""), [json!({"kind": "setup", "model": "a"})]);
    assert_eq!(setup("full", ""), [json!({"kind": "setup", "model": "full-1", "effort": "low"})]);
    // The answer has no list: the applied value stays.
    assert_eq!(setup("b", ""), [json!({"kind": "setup", "model": "b"})]);
    // The last answer has no model option: the chosen model.
    assert_eq!(setup("full", "high"), [json!({"kind": "setup", "model": "full", "effort": "high"})]);

    let (id, process) = b.talk("first", false);
    b.wait_text(id, "hello");
    b.close(id, process);
    // `session/load` of this agent has the options only with this file.
    std::fs::write(b.dir.join("load-model"), "").unwrap();
    let (next, process) = b.talk("", true);
    b.wait_text(next, "\"setup\"");
    b.close(next, process);
    assert_eq!(setups(&b, next).last(), Some(&json!({"kind": "setup", "model": "z"})));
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
fn the_conversation_tells_when_the_worktree_setup_runs() {
    let mut b = Board::new("run-setup");
    let repo = b.dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    for args in [&["init", "-q", "-b", "main"][..], &["commit", "-q", "--allow-empty", "-m", "one"]] {
        let identity = ["-c", "user.email=a@b.c", "-c", "user.name=a"];
        let done = std::process::Command::new("git").arg("-C").arg(&repo).args(identity).args(args).status();
        assert!(done.unwrap().success(), "git {args:?}");
    }
    b.svc.link_repo("api", &format!("path:{}", repo.display()), Some(&repo)).unwrap();
    b.svc.set_setup(&Actor::Human, "api", "exit 0", 60).unwrap();
    let work = Rule { enabled: true, mode: Some(RunMode::Acp), prompt: "boom".into(), choice: AgentChoice::of("fake") };
    let workflow = Workflow { work, concurrency: Concurrency::Worktree, ..Default::default() };
    b.svc.set_workflow(&Actor::Human, "api", workflow).unwrap();
    let mut dispatcher = dispatch::Dispatcher::new(b.dir.clone(), "true".into(), false, None);
    let run = dispatcher.tick(&mut b.svc, &b.config).started[0].0.id;
    exec_run(&b, run).join().unwrap();
    let id = b.svc.last_session(SessionOwner::Run(run)).unwrap().unwrap().id;
    let events = b.events(id);
    let at = |text: &str| events.find(text).unwrap_or_else(|| panic!("no {text}: {events}"));
    assert!(at(r#""on":true"#) < at(r#""on":false"#), "{events}");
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

fn answer(selected: &[&str], other: Option<&str>) -> Answer {
    Answer { selected: selected.iter().map(|s| s.to_string()).collect(), other: other.map(str::to_string) }
}

#[test]
fn a_form_is_a_question_and_the_first_answer_counts() {
    let mut b = Board::new("form");
    // "Skip permissions" does not answer it.
    b.config.skip_permissions.push("claude".into());
    let (id, process) = b.talk_with("claude", "form", false);
    let r = b.question(id);
    let ask = r.question().unwrap();
    assert_eq!((ask.questions[0].header.as_str(), ask.questions[0].question.as_str()), ("Color", "Which color?"));
    assert!(r.waits() && ask.other == [true]);
    assert!(b.svc.send_acp(id, AcpRequestKind::Question, "x").is_err());
    assert!(b.svc.answer_question(r.id, &[answer(&["Green"], None)]).is_err());
    assert!(b.svc.answer_question(r.id, &[]).is_err());
    b.svc.answer_question(r.id, &[answer(&["Blue"], Some("dark"))]).unwrap();
    assert!(b.svc.decline_question(r.id).is_err());
    b.wait_text(id, "got both");
    assert!(b.events(id).contains(r#""kind":"question","state":"answered""#), "{}", b.events(id));

    b.svc.send_acp(id, AcpRequestKind::Message, "form").unwrap();
    let r = b.question(id);
    b.svc.decline_question(r.id).unwrap();
    b.wait_text(id, "got decline");
    assert!(b.events(id).contains(r#""state":"declined""#));

    b.svc.send_acp(id, AcpRequestKind::Message, "form").unwrap();
    let r = b.question(id);
    b.svc.send_acp(id, AcpRequestKind::Cancel, "").unwrap();
    b.wait_text(id, "got cancel");
    b.wait(id, "end of the turn", |_, s| s.turn == "idle");
    assert!(b.svc.answer_question(r.id, &[answer(&["Red"], None)]).is_err());
    assert!(b.events(id).contains(r#""state":"cancelled""#));
    b.close(id, process);
}

#[test]
fn a_form_can_be_wrong_or_go_away() {
    let mut b = Board::new("odd-form");
    let (id, process) = b.talk_with("claude", "odd", false);
    b.wait_text(id, "got error");
    b.svc.send_acp(id, AcpRequestKind::Message, "back").unwrap();
    b.wait_text(id, "got withdraw");
    b.close(id, process);
}

#[test]
fn skip_permissions_does_not_answer_a_question() {
    let mut b = Board::new("pick");
    b.config.skip_permissions.push("fake".into());
    let (id, process) = b.talk("pick", false);
    let r = b.question(id);
    assert_eq!(r.question().unwrap().other, [false]);
    assert!(b.svc.answer_question(r.id, &[answer(&[], Some("Green"))]).is_err());
    b.svc.answer_question(r.id, &[answer(&["Blue"], None)]).unwrap();
    b.wait_text(id, "option option_1");
    b.close(id, process);
}

#[test]
fn the_question_server_is_in_a_new_and_in_an_old_conversation() {
    let mut b = Board::new("server");
    let (id, process) = b.talk("which", false);
    b.wait_text(id, &format!("server of {id}"));
    // The question itself comes to the human, not the permission to ask it.
    b.svc.send_acp(id, AcpRequestKind::Message, "own").unwrap();
    b.wait_text(id, "option allow");
    b.close(id, process);
    let (id, process) = b.talk("which", true);
    b.wait_text(id, &format!("server of {id}"));
    b.close(id, process);
    // Claude has the form.
    let (id, process) = b.talk_with("claude", "which", false);
    b.wait_text(id, "server of ");
    assert!(!b.events(id).contains(&format!("server of {id}")));
    b.close(id, process);
}

#[test]
fn the_question_tool_waits_for_the_human() {
    let mut b = Board::new("tool");
    let (id, process) = b.talk("slow", false);
    b.wait_text(id, "slow");
    let option = |label: &str| QuestionOption { label: label.into(), description: String::new() };
    let question =
        Question { question: "Which?".into(), options: vec![option("A"), option("B")], ..Default::default() };
    let ask = TalkQuestion::new(vec![question.clone()]);
    let now = Some(Duration::ZERO);
    assert!(b.svc.ask_question(id, &TalkQuestion::default()).is_err());
    let twice = Question { options: vec![option("A"), option("A")], ..question.clone() };
    assert!(b.svc.ask_question(id, &TalkQuestion::new(vec![twice])).is_err());

    let q = b.svc.ask_question(id, &ask).unwrap();
    assert_eq!(b.svc.wait_for_answer(id, q, now).unwrap(), TalkAnswer::Timeout);
    assert!(b.svc.wait_for_answer(id + 1, q, now).is_err(), "a question of another conversation");
    b.svc.answer_question(q, &[answer(&["B"], None)]).unwrap();
    b.wait_text(id, r#""state":"answered""#);
    // The answer stays for a tool that reads it late.
    let end = b.svc.wait_for_answer(id, q, now).unwrap();
    assert_eq!(end, TalkAnswer::Answered(vec![question], vec![answer(&["B"], None)]));

    let q = b.svc.ask_question(id, &ask).unwrap();
    b.svc.decline_question(q).unwrap();
    assert_eq!(b.svc.wait_for_answer(id, q, None).unwrap(), TalkAnswer::Declined);
    let q = b.svc.ask_question(id, &ask).unwrap();
    b.close(id, process);
    assert_eq!(b.svc.wait_for_answer(id, q, None).unwrap(), TalkAnswer::Cancelled);
    assert!(b.svc.ask_question(id, &ask).is_err());
}

#[test]
fn only_pi_gets_the_name_of_the_question_tool() {
    for (agent, named) in [("pi", true), ("fake", false)] {
        let mut b = Board::new(&format!("hint-{agent}"));
        let (id, process) = b.talk_with(agent, "hello", false);
        // The test agent finds "ask" in the text about the tool, and then asks for a permission.
        b.wait(id, "answer", |b, s| s.turn == "idle" || !b.svc.acp_requests(id).unwrap().is_empty());
        assert_eq!(!b.svc.acp_requests(id).unwrap().is_empty(), named, "{agent}");
        // The human sees only the message.
        let events = b.events(id);
        assert!(events.contains(r#""kind":"user","text":"hello""#) && !events.contains("ask_in_chat"), "{events}");
        b.close(id, process);
    }
}

impl Board {
    fn start_chat(&mut self, choice: &AgentChoice, text: &str) -> Result<i64, kartaro_core::Error> {
        let exe = Path::new("true");
        dispatch::start_chat(&mut self.svc, &self.dir, exe, &self.config, "api", choice, &self.dir, false, text)
    }

    fn chat(&mut self, text: &str) -> (i64, JoinHandle<()>) {
        let id = self.start_chat(&AgentChoice::of("fake"), text).unwrap();
        (id, self.exec(id))
    }

    fn continue_chat(&mut self, id: i64, text: &str) -> Result<(), kartaro_core::Error> {
        dispatch::continue_chat(&mut self.svc, &self.dir, Path::new("true"), &self.config, id, text)
    }

    /// Like `continue_chat`. A process that another test starts now can have a copy of the lock for a moment.
    fn restart_chat(&mut self, id: i64, text: &str) {
        let end = Instant::now() + Duration::from_secs(10);
        while let Err(e) = self.continue_chat(id, text) {
            assert!(e.to_string().contains("still stops") && Instant::now() < end, "{e}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn chat_ids(&self) -> Vec<i64> {
        self.svc.chats("api").unwrap().iter().map(|s| s.id).collect()
    }

    /// The names of the files of the conversation `id`.
    fn files(&self, id: i64) -> Vec<String> {
        let names = std::fs::read_dir(self.dir.join("runs")).unwrap();
        let names = names.map(|e| e.unwrap().file_name().into_string().unwrap());
        names.filter(|n| n.starts_with(&format!("acp-{id}."))).collect()
    }
}

#[test]
fn a_chat_needs_no_card_and_continues_with_its_history() {
    let mut b = Board::new("chat");
    let choice = AgentChoice { model: "b".into(), ..AgentChoice::of("fake") };
    let id = b.start_chat(&choice, " first line \nmore").unwrap();
    let process = b.exec(id);
    b.wait_text(id, "hello");
    b.wait(id, "end of the turn", |_, s| s.turn == "idle");
    let s = b.svc.session(id).unwrap();
    assert_eq!((s.owner, s.project.as_str(), s.title.as_str()), (SessionOwner::Chat(id), "api", "first line"));
    assert!(s.acp && s.running);
    // The agent gets only the text of the human.
    assert!(b.events(id).contains(r#""text":"first line \nmore""#), "{}", b.events(id));
    assert!(b.continue_chat(id, "too early").unwrap_err().to_string().contains("open already"));
    b.close(id, process);

    assert!(b.continue_chat(id, "  ").is_err());
    // The process of the last start still holds its lock.
    let lock = std::fs::File::open(b.dir.join(format!("runs/acp-{id}.lock"))).unwrap();
    lock.lock().unwrap();
    assert!(b.continue_chat(id, "again").unwrap_err().to_string().contains("still stops"));
    // Not only `drop`: a process that another test starts now can have a copy of the file for a moment.
    lock.unlock().unwrap();
    b.restart_chat(id, "again");
    let job = std::fs::read_to_string(b.dir.join(format!("runs/acp-{id}.json"))).unwrap();
    assert!(job.contains(r#""model":"b""#), "{job}");
    // The message goes to the same conversation. This agent has no model after `session/load`.
    b.exec(id).join().unwrap();
    assert!(b.events(id).contains("first line"));
    assert_eq!(b.chat_ids(), [id]);
}

#[test]
fn a_chat_can_get_the_instructions_and_the_memory_one_time() {
    let mut b = Board::new("chat-context");
    let (exe, choice) = (Path::new("true"), AgentChoice::of("fake"));
    // A project with no instructions and no memory adds nothing.
    let id = dispatch::start_chat(&mut b.svc, &b.dir, exe, &b.config, "api", &choice, &b.dir, true, "zero").unwrap();
    let job = |b: &Board, id: i64| std::fs::read_to_string(b.dir.join(format!("runs/acp-{id}.json"))).unwrap();
    assert!(job(&b, id).contains(r#""context":"""#));

    b.svc.set_project_instructions(&Actor::Human, "api", "Say which file.").unwrap();
    b.svc.add_note(&Actor::Human, "api", "No new crates").unwrap();
    b.svc.add_note(&Actor::Agent("fake".into()), "api", "A suggestion").unwrap();
    let id = dispatch::start_chat(&mut b.svc, &b.dir, exe, &b.config, "api", &choice, &b.dir, true, "one").unwrap();
    let process = b.exec(id);
    // The test agent finds "which" in the instructions.
    b.wait_text(id, "server of");
    b.wait(id, "end of the turn", |_, s| s.turn == "idle");
    let events = b.events(id);
    let context = events.lines().find(|l| l.contains(r#""kind":"context""#)).unwrap();
    assert!(context.contains("Instructions of the project:\\nSay which file.\\n\\nmemory of api"), "{context}");
    assert!(context.contains("- No new crates") && !context.contains("A suggestion"), "{context}");
    // The message of the human stays as it is.
    assert!(events.contains(r#""kind":"user","text":"one""#), "{events}");
    b.close(id, process);

    // The agent has the context already.
    b.restart_chat(id, "two");
    assert!(job(&b, id).contains(r#""context":"""#));
    let process = b.exec(id);
    b.wait_text(id, "\"two\"");
    b.wait(id, "end of the turn", |_, s| s.turn == "idle");
    b.close(id, process);
    assert_eq!(b.events(id).matches(r#""kind":"context""#).count(), 1);
}

#[test]
fn a_chat_continues_in_the_same_conversation() {
    let mut b = Board::new("chat-again");
    let (id, process) = b.chat("one");
    b.wait(id, "end of the turn", |_, s| s.turn == "idle");
    b.close(id, process);
    // Without the job, the agent starts with its defaults.
    std::fs::remove_file(b.dir.join(format!("runs/acp-{id}.json"))).unwrap();
    b.restart_chat(id, "two");
    let process = b.exec(id);
    b.wait_text(id, r#""text":"two""#);
    b.wait(id, "end of the turn", |_, s| s.turn == "idle" && s.session == "talk-1");
    assert!(b.events(id).contains(r#""text":"one""#) && !b.events(id).contains("an old message"));
    b.close(id, process);
}

#[test]
fn two_chats_stay_open_together() {
    let mut b = Board::new("chats");
    let (first, one) = b.chat("one");
    let (second, two) = b.chat("two");
    for id in [first, second] {
        b.wait(id, "end of the turn", |_, s| s.turn == "idle");
    }
    b.svc.send_acp(first, AcpRequestKind::Message, "more").unwrap();
    b.wait_text(first, r#""text":"more""#);
    assert_eq!(b.chat_ids(), [second, first]);
    b.close(first, one);
    assert!(b.svc.session(second).unwrap().running);
    b.close(second, two);
}

#[test]
fn a_new_start_does_not_change_the_order_of_the_chats() {
    let mut b = Board::new("chat-order");
    let (old, one) = b.chat("one");
    let (new, two) = b.chat("two");
    for id in [old, new] {
        b.wait(id, "end of the turn", |_, s| s.turn == "idle");
    }
    b.close(old, one);
    b.close(new, two);
    // The times have a step of 1 second.
    let db = rusqlite::Connection::open(b.dir.join("kartaro.db")).unwrap();
    db.execute("UPDATE agent_sessions SET created_at = created_at - 60 WHERE id = ?1", [old]).unwrap();
    db.execute("UPDATE agent_sessions SET started_at = started_at - 30 WHERE id = ?1", [new]).unwrap();
    b.restart_chat(old, "again");
    let process = b.exec(old);
    b.wait_text(old, r#""text":"again""#);
    assert_eq!(b.chat_ids(), [new, old]);
    b.close(old, process);
}

#[test]
fn a_chat_that_cannot_start_leaves_no_conversation() {
    let mut b = Board::new("chat-start");
    let error = b.start_chat(&AgentChoice::of("other"), "hi").unwrap_err().to_string();
    assert!(error.contains("no ACP command"), "{error}");
    assert!(b.start_chat(&AgentChoice::of("fake"), " ").is_err());
    assert!(b.start_chat(&AgentChoice::of("fake"), &"x".repeat(17 * 1024)).is_err());
    assert!(b.chat_ids().is_empty());

    // An agent that failed before it gave an ID starts a new conversation in the same row.
    let bad = AgentChoice { effort: "high".into(), ..AgentChoice::of("fake") };
    let exe = Path::new("/no/such/kartaro");
    let failed = dispatch::start_chat(&mut b.svc, &b.dir, exe, &b.config, "api", &bad, &b.dir, false, "hi");
    assert!(failed.unwrap_err().to_string().contains("cannot start the agent"));
    let chats = b.svc.chats("api").unwrap();
    assert!(!chats[0].running && chats[0].session.is_empty());
    let id = chats[0].id;
    std::fs::remove_file(b.dir.join(format!("runs/acp-{id}.json"))).unwrap();
    b.restart_chat(id, "again");
    let process = b.exec(id);
    b.wait_text(id, "hello");
    b.close(id, process);

    // The files of the process cannot be written.
    std::fs::remove_dir_all(b.dir.join("runs")).unwrap();
    std::fs::write(b.dir.join("runs"), "").unwrap();
    assert!(b.continue_chat(id, "again").is_err());
    assert!(!b.svc.session(id).unwrap().running);
}

#[cfg(unix)]
#[test]
fn a_chat_shows_the_error_of_a_process_that_failed() {
    use std::os::unix::fs::PermissionsExt;
    let mut b = Board::new("chat-failed");
    let exe = b.dir.join("old-kartaro.sh");
    std::fs::write(&exe, "#!/bin/sh\necho 'Error: the database is newer' >&2\nexit 1\n").unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    let choice = AgentChoice::of("fake");
    let id = dispatch::start_chat(&mut b.svc, &b.dir, &exe, &b.config, "api", &choice, &b.dir, false, "hi").unwrap();
    b.wait_text(id, "The process of the agent failed: the database is newer");
    b.wait_text(id, r#""kind":"end""#);
}

#[test]
fn the_human_deletes_a_chat_and_its_cost_stays() {
    let mut b = Board::new("chat-delete");
    let (id, process) = b.chat("one");
    b.wait(id, "end of the turn", |_, s| s.turn == "idle");
    assert!(b.svc.delete_chat(&Actor::Human, id).unwrap_err().to_string().contains("end it first"));
    b.close(id, process);
    assert!(b.svc.delete_chat(&Actor::Agent("fake".into()), id).is_err());
    assert!(!b.files(id).is_empty());
    b.svc.delete_chat(&Actor::Human, id).unwrap();
    assert!(b.files(id).is_empty() && b.chat_ids().is_empty());
    assert!(b.svc.delete_chat(&Actor::Human, id).is_err());
    assert!(b.continue_chat(id, "again").is_err());
    let costs = b.svc.project_costs("api", None, &jiff::tz::TimeZone::UTC).unwrap();
    assert_eq!(costs.kinds.len(), 1);
    assert_eq!((costs.kinds[0].0, costs.kinds[0].1.cost), (CostKind::Chat, Some(0.5)));

    // The conversation of a card is not a chat.
    let (id, process) = b.talk("card", false);
    b.wait(id, "end of the turn", |_, s| s.turn == "idle");
    b.close(id, process);
    assert!(b.svc.delete_chat(&Actor::Human, id).is_err());
}

#[test]
fn a_chat_ends_with_its_project() {
    let mut b = Board::new("chat-project");
    let id = b.start_chat(&AgentChoice::of("fake"), "one").unwrap();
    let dir = b.dir.clone();
    let process = std::thread::spawn(move || {
        let mut svc = Service::open(&dir.join("kartaro.db")).unwrap();
        // The row is gone, so the process cannot save its end.
        dispatch::exec_talk(&mut svc, &dir, id).is_err()
    });
    b.wait(id, "end of the turn", |_, s| s.turn == "idle");
    b.svc.delete_project(&Actor::Human, "api", true).unwrap();
    assert!(process.join().unwrap());
}

#[test]
fn the_dispatcher_ends_a_chat_whose_process_died() {
    let mut b = Board::new("chat-dead");
    // `true` ends at once, so no process has the lock of the conversation.
    let id = b.start_chat(&AgentChoice::of("fake"), "one").unwrap();
    let tick = |b: &mut Board| {
        dispatch::Dispatcher::new(b.dir.clone(), "true".into(), false, None).tick(&mut b.svc, &b.config);
    };
    tick(&mut b);
    assert!(b.svc.session(id).unwrap().running, "a new process needs a moment");
    let db = rusqlite::Connection::open(b.dir.join("kartaro.db")).unwrap();
    db.execute("UPDATE agent_sessions SET started_at = started_at - 60", []).unwrap();
    tick(&mut b);
    assert!(!b.svc.session(id).unwrap().running);
    assert_eq!(b.chat_ids(), [id]);
}

/// Waits until the turn of the conversation ends.
fn idle(b: &Board, id: i64) {
    b.wait(id, "end of the turn", |_, s| s.turn == "idle");
}

#[test]
fn a_chat_starts_one_plan_at_a_time() {
    let mut b = Board::new("chat-plan");
    let agent = Actor::agent("fake").unwrap();
    let (id, process) = b.chat("hi");
    idle(&b, id);
    assert!(b.svc.start_chat_plan(&agent, id, "  ").is_err());
    let plan = b.svc.start_chat_plan(&agent, id, " Goal ").unwrap();
    assert_eq!((plan.chat, plan.goal.as_str(), plan.project.as_str()), (Some(id), "Goal", "api"));
    assert_eq!((plan.choice.agent.as_str(), plan.state), ("fake", PlanState::Planning));
    let text = b.svc.plan_instructions(&plan).unwrap();
    assert!(text.contains("Goal") && text.contains(&format!("propose_plan with plan {}", plan.id)), "{text}");

    // A second call before the draft gives the same plan.
    let again = b.svc.start_chat_plan(&agent, id, "Better goal").unwrap();
    assert_eq!((again.id, again.goal.as_str()), (plan.id, "Better goal"));
    let items = [PlanItem { title: "one".into(), ..Default::default() }];
    b.svc.propose_plan(&agent, plan.id, None, &items).unwrap();
    let error = b.svc.start_chat_plan(&agent, id, "Goal").unwrap_err().to_string();
    assert!(error.contains(&format!("call propose_plan with plan {}", plan.id)), "{error}");

    // The approval does not end the conversation, and the conversation can then start a new plan.
    b.svc.approve_plan(&Actor::Human, plan.id, "", &items, Status::Todo, false).unwrap();
    assert!(b.svc.session(id).unwrap().running);
    // The agent learns the decision with the next message, one time.
    b.svc.send_acp(id, AcpRequestKind::Message, "go on").unwrap();
    b.wait_text(id, &format!("the human approved plan {} and created api#2.", plan.id));
    idle(&b, id);
    b.svc.send_acp(id, AcpRequestKind::Message, "and more").unwrap();
    b.wait_text(id, "and more");
    idle(&b, id);
    assert_eq!(b.events(id).matches("the human approved").count(), 1);
    let second = b.svc.start_chat_plan(&agent, id, "Second").unwrap();
    assert_ne!(second.id, plan.id);
    b.svc.discard_plan(&Actor::Human, second.id).unwrap();
    b.svc.send_acp(id, AcpRequestKind::Message, "next").unwrap();
    b.wait_text(id, &format!("the human discarded plan {}.", second.id));
    idle(&b, id);
    assert_ne!(b.svc.start_chat_plan(&agent, id, "Third").unwrap().id, second.id);
    b.close(id, process);
    assert!(b.svc.start_chat_plan(&agent, id, "Late").is_err(), "the conversation ended");
}

#[test]
fn the_end_of_a_chat_fails_only_a_plan_with_no_draft() {
    let mut b = Board::new("chat-plan-end");
    let agent = Actor::agent("fake").unwrap();
    let (id, process) = b.chat("hi");
    let (other, other_process) = b.chat("hi");
    idle(&b, id);
    idle(&b, other);
    let empty = b.svc.start_chat_plan(&agent, id, "Empty").unwrap().id;
    let ready = b.svc.start_chat_plan(&agent, other, "Ready").unwrap().id;
    let items = [PlanItem { title: "one".into(), ..Default::default() }];
    b.svc.propose_plan(&agent, ready, None, &items).unwrap();
    b.close(id, process);
    b.close(other, other_process);
    let plan = b.svc.plan(empty).unwrap();
    assert_eq!(plan.state, PlanState::Failed);
    assert!(plan.reason.contains("conversation ended") && plan.can_continue, "{}", plan.reason);
    assert_eq!(b.svc.plan(ready).unwrap().state, PlanState::Ready);

    // The conversation starts again and continues the same plan.
    b.restart_chat(id, "slow");
    assert_eq!(b.svc.start_chat_plan(&agent, id, "Empty").unwrap().id, empty);
    let process = b.exec(id);
    b.wait_text(id, "slow");
    b.close(id, process);

    b.svc.delete_chat(&Actor::Human, other).unwrap();
    let plan = b.svc.plan(ready).unwrap();
    assert_eq!((plan.chat, plan.can_continue, plan.state), (None, false, PlanState::Ready));
}

#[test]
fn a_plan_of_a_chat_keeps_its_model() {
    let mut b = Board::new("chat-plan-model");
    let choice = AgentChoice { model: "b".into(), ..AgentChoice::of("fake") };
    let id = b.start_chat(&choice, "hi").unwrap();
    let plan = b.svc.start_chat_plan(&Actor::agent("fake").unwrap(), id, "Goal").unwrap();
    assert_eq!(plan.choice, choice);
}

#[test]
fn only_the_agent_of_a_chat_starts_a_plan() {
    let mut b = Board::new("chat-plan-owner");
    // Claude asks with a form, so it gets the server only for the plan.
    let id = b.start_chat(&AgentChoice::of("claude"), "which").unwrap();
    let tools = kartaro_core::acp::TalkTools::of(&b.svc.session(id).unwrap());
    assert_eq!((tools.questions, tools.plan), (false, true));
    let process = b.exec(id);
    b.wait_text(id, &format!("server of {id}"));
    b.close(id, process);

    let (card, process) = b.talk("slow", false);
    b.wait_text(card, "slow");
    let tools = kartaro_core::acp::TalkTools::of(&b.svc.session(card).unwrap());
    assert_eq!((tools.questions, tools.plan), (true, false));
    assert!(b.svc.start_chat_plan(&Actor::agent("fake").unwrap(), card, "Goal").is_err());
    b.close(card, process);
}

fn alerts_on() -> AlertSettings {
    let mut settings = AlertSettings::default();
    settings.config.alerts.command = "true".into();
    settings
}

/// Collects and gives the key, the title and the text of each alert of a conversation.
fn talk_alerts(b: &mut Board) -> Vec<(String, String, String)> {
    b.svc.collect_alerts(&alerts_on()).unwrap();
    let pending = b.svc.pending_alerts().unwrap().into_iter();
    let talks = pending.filter(|a| a.alert.kind == config::AlertKind::AgentWaiting);
    talks.map(|a| (a.key, a.alert.title, a.alert.body)).collect()
}

fn current(b: &Board, key: &str) -> bool {
    let queued = b.svc.pending_alerts().unwrap().into_iter().find(|a| a.key == key).unwrap();
    b.svc.alert_is_current(&queued).unwrap()
}

#[test]
fn a_permission_a_question_and_a_wait_send_alerts() {
    let mut b = Board::new("alerts");
    assert!(talk_alerts(&mut b).is_empty());
    let (id, process) = b.talk_with("claude", "ask me", false);
    b.wait(id, "permission", |b, _| !b.svc.acp_requests(id).unwrap().is_empty());
    let alerts = talk_alerts(&mut b);
    assert_eq!(alerts.len(), 1);
    assert_eq!((alerts[0].1.as_str(), alerts[0].2.as_str()), ("claude api#1", "Waits for your permission: touch x"));
    assert!(current(&b, &alerts[0].0));

    // The answer comes before the send.
    let request = b.svc.acp_requests(id).unwrap().remove(0);
    b.svc.answer_permission(request.id, "no").unwrap();
    assert!(!current(&b, &alerts[0].0));
    b.wait(id, "end of the turn", |_, s| s.turn == "idle");
    let alerts = talk_alerts(&mut b);
    assert_eq!((alerts.len(), alerts[1].2.as_str()), (2, "Waits for your message"));
    let first = alerts[1].0.clone();
    assert!(current(&b, &first));

    // The next wait is a new alert.
    b.svc.send_acp(id, AcpRequestKind::Message, "form").unwrap();
    let question = b.question(id);
    let alerts = talk_alerts(&mut b);
    assert_eq!((alerts.len(), alerts[2].2.as_str()), (3, "Which color?"));
    assert!(!current(&b, &first));
    b.svc.decline_question(question.id).unwrap();
    b.wait_text(id, "got decline");
    b.wait(id, "end of the turn", |_, s| s.turn == "idle");
    let alerts = talk_alerts(&mut b);
    assert_eq!(alerts.len(), 4);
    assert_ne!(alerts[3].0, first);
    b.close(id, process);
    assert!(!current(&b, &alerts[3].0));
}

#[test]
fn a_chat_and_a_card_with_its_own_alert_send_nothing() {
    let mut b = Board::new("alerts-quiet");
    assert!(talk_alerts(&mut b).is_empty());
    let (chat, chat_process) = b.chat("ask me");
    b.wait(chat, "permission", |b, _| !b.svc.acp_requests(chat).unwrap().is_empty());
    assert!(talk_alerts(&mut b).is_empty());

    let project = b.svc.task("api#1").unwrap().project_id;
    b.svc.next_task("claude-code", project, "").unwrap().unwrap();
    let question = Question { header: "Auth".into(), question: "Which one?".into(), ..Default::default() };
    b.svc.ask_human("claude-code", "api#1", &[question]).unwrap();
    let (id, process) = b.talk("ask me", false);
    b.wait(id, "permission", |b, _| !b.svc.acp_requests(id).unwrap().is_empty());
    assert!(talk_alerts(&mut b).is_empty());
    let pending = b.svc.pending_alerts().unwrap();
    assert_eq!(pending.iter().map(|a| a.alert.kind).collect::<Vec<_>>(), [config::AlertKind::Question]);
    b.close(chat, chat_process);
    b.close(id, process);
}

#[test]
fn the_end_of_an_answer_of_a_chat_is_unread_until_the_human_sees_it() {
    let mut b = Board::new("chat-unread");
    let (id, process) = b.chat("one");
    b.wait(id, "unread answer", |_, s| s.turn == "idle" && s.unread);
    b.svc.mark_chat_seen(id).unwrap();
    assert!(!b.svc.session(id).unwrap().unread);
    let seq = b.svc.last_seq().unwrap();
    b.svc.mark_chat_seen(id).unwrap();
    assert_eq!(b.svc.last_seq().unwrap(), seq);
    // The end of an idle conversation adds nothing.
    b.close(id, process);
    assert!(!b.svc.session(id).unwrap().unread);

    // The process ends during an answer.
    b.restart_chat(id, "die");
    b.exec(id).join().unwrap();
    let s = b.svc.session(id).unwrap();
    assert!(!s.running && s.unread, "{}", b.events(id));

    // A conversation of a card is never unread.
    let (card, process) = b.talk("hi", false);
    b.wait(card, "end of the turn", |_, s| s.turn == "idle");
    assert!(!b.svc.session(card).unwrap().unread);
    b.close(card, process);
}

#[test]
fn only_the_human_pins_a_chat_and_the_order_stays() {
    let mut b = Board::new("chat-pin");
    let (old, one) = b.chat("one");
    let (new, two) = b.chat("two");
    for id in [old, new] {
        b.wait(id, "end of the turn", |_, s| s.turn == "idle");
    }
    b.svc.pin_chat(&Actor::Human, old, true).unwrap();
    assert!(b.svc.session(old).unwrap().pinned && !b.svc.session(new).unwrap().pinned);
    assert_eq!(b.chat_ids(), [new, old]);
    let error = b.svc.pin_chat(&Actor::Agent("fake".into()), old, false).unwrap_err();
    assert!(matches!(error, kartaro_core::Error::Forbidden(_)), "{error}");
    b.close(old, one);
    b.restart_chat(old, "again");
    let process = b.exec(old);
    b.wait_text(old, r#""text":"again""#);
    assert!(b.svc.session(old).unwrap().pinned);
    b.svc.pin_chat(&Actor::Human, old, false).unwrap();
    assert!(!b.svc.session(old).unwrap().pinned);
    b.close(old, process);
    b.close(new, two);

    b.svc.delete_chat(&Actor::Human, new).unwrap();
    let (card, process) = b.talk("card", false);
    b.wait(card, "end of the turn", |_, s| s.turn == "idle");
    b.close(card, process);
    for id in [new, card, 999] {
        let error = b.svc.pin_chat(&Actor::Human, id, true).unwrap_err();
        assert!(matches!(error, kartaro_core::Error::NotFound(_)), "{error}");
    }
}

/// Fails when the process of `id` closes in some times of `SHORT_IDLE`.
fn stays_open(b: &Board, id: i64) {
    std::thread::sleep(SHORT_IDLE * 4);
    assert!(b.svc.session(id).unwrap().running, "{}", b.events(id));
}

#[test]
fn an_idle_chat_closes_and_a_message_continues_it() {
    let mut b = Board::new("chat-idle");
    let id = b.start_chat(&AgentChoice::of("fake"), "one").unwrap();
    b.exec_idle(id).join().unwrap();
    let s = b.svc.session(id).unwrap();
    // The answer stays unread, and the close adds no error.
    assert!(!s.running && s.unread && s.session == "talk-1", "{}", b.events(id));
    assert!(!b.events(id).contains(r#""kind":"error""#), "{}", b.events(id));

    b.svc.mark_chat_seen(id).unwrap();
    b.restart_chat(id, "two");
    b.exec_idle(id).join().unwrap();
    assert!(b.events(id).contains(r#""text":"two""#));
    assert_eq!(b.svc.session(id).unwrap().session, "talk-1");
}

#[test]
fn a_chat_stays_open_during_a_turn_and_with_an_open_plan() {
    let mut b = Board::new("chat-busy");
    let id = b.start_chat(&AgentChoice::of("fake"), "slow").unwrap();
    let process = b.exec_idle(id);
    b.wait_text(id, "slow");
    stays_open(&b, id);

    // The plan starts during the turn, so the conversation is never idle without it.
    let agent = Actor::agent("fake").unwrap();
    let plan = b.svc.start_chat_plan(&agent, id, "Goal").unwrap();
    b.svc.send_acp(id, AcpRequestKind::Cancel, "").unwrap();
    idle(&b, id);
    stays_open(&b, id);
    let items = [PlanItem { title: "one".into(), ..Default::default() }];
    b.svc.propose_plan(&agent, plan.id, None, &items).unwrap();
    stays_open(&b, id);
    b.svc.discard_plan(&Actor::Human, plan.id).unwrap();
    process.join().unwrap();
    assert!(!b.svc.session(id).unwrap().running);
}

#[test]
fn a_chat_that_cannot_continue_and_a_card_stay_open() {
    let mut b = Board::new("chat-no-resume");
    let agent = b.dir.join("no-resume.sh");
    std::fs::write(&agent, AGENT.replace(r#"\"loadSession\":true"#, r#"\"loadSession\":false"#)).unwrap();
    let command = config::AgentCommands { acp: format!("/bin/sh {}", agent.display()), ..Default::default() };
    b.config.agent_commands.insert("codex".into(), command);
    let id = b.start_chat(&AgentChoice::of("codex"), "one").unwrap();
    let process = b.exec_idle(id);
    idle(&b, id);
    stays_open(&b, id);
    b.close(id, process);

    let id = b.start(&AgentChoice::of("fake"), "hi", false).unwrap();
    let process = b.exec_idle(id);
    b.wait(id, "end of the turn", |_, s| s.turn == "idle");
    stays_open(&b, id);
    b.close(id, process);
}

#[test]
fn a_message_at_the_close_is_not_lost() {
    let mut b = Board::new("chat-close-race");
    // No process: the test takes its place.
    let id = b.start_chat(&AgentChoice::of("fake"), "one").unwrap();
    let db = rusqlite::Connection::open(b.dir.join("kartaro.db")).unwrap();
    db.execute("UPDATE agent_sessions SET session = 'talk-1', turn = 'idle' WHERE id = ?1", [id]).unwrap();
    // A message that comes first keeps the conversation open.
    b.svc.send_acp(id, AcpRequestKind::Message, "first").unwrap();
    assert!(!b.svc.close_idle_chat(id).unwrap());
    db.execute("UPDATE acp_requests SET state = 'done'", []).unwrap();
    assert!(b.svc.close_idle_chat(id).unwrap());
    // A message that comes after it gets an error.
    let error = b.svc.send_acp(id, AcpRequestKind::Message, "late").unwrap_err().to_string();
    assert!(error.contains("send the message again"), "{error}");
}

impl Board {
    /// Sends `text` and gives the prompt that the agent got for it.
    fn prompt(&mut self, id: i64, text: &str) -> String {
        self.svc.send_acp(id, AcpRequestKind::Message, text).unwrap();
        self.got(id, text)
    }

    /// The prompt with `text`, when its turn ended.
    fn got(&self, id: i64, text: &str) -> String {
        let quoted = json!(text).to_string();
        self.wait_text(id, &format!(r#""kind":"user","text":{quoted}"#));
        idle(self, id);
        let prompts = std::fs::read_to_string(self.dir.join("prompts")).unwrap();
        prompts.lines().rfind(|l| l.contains(quoted.trim_matches('"'))).unwrap().to_string()
    }

    /// From now on, the agent sends its list of commands at its start, or not.
    fn commands(&self, send: bool) {
        let file = self.dir.join("commands");
        if send { std::fs::write(file, "") } else { std::fs::remove_file(file) }.unwrap();
    }
}

/// The prompt has only the text of the human.
fn alone(prompt: &str, text: &str) -> bool {
    prompt.contains(&format!(r#""prompt":[{{"text":"{text}","type":"text"}}]"#))
        || prompt.contains(&format!(r#""prompt":[{{"type":"text","text":"{text}"}}]"#))
}

#[test]
fn a_command_goes_alone_and_the_next_message_has_the_rest() {
    let mut b = Board::new("command");
    b.commands(true);
    b.svc.set_project_instructions(&Actor::Human, "api", "Keep it short.").unwrap();
    let (exe, pi) = (Path::new("true"), AgentChoice::of("pi"));
    let id = dispatch::start_chat(&mut b.svc, &b.dir, exe, &b.config, "api", &pi, &b.dir, true, "/compact").unwrap();
    let process = b.exec(id);
    let first = b.got(id, "/compact");
    assert!(alone(&first, "/compact"), "{first}");

    // The news also wait. They stay unread.
    let agent = Actor::agent("pi").unwrap();
    let plan = b.svc.start_chat_plan(&agent, id, "Goal").unwrap();
    b.svc.discard_plan(&Actor::Human, plan.id).unwrap();
    let second = b.prompt(id, "/compact now");
    assert!(alone(&second, "/compact now"), "{second}");

    // A path is not a command.
    let normal = b.prompt(id, "/home/x is wrong");
    for part in ["Keep it short.", "the human discarded plan", "ask_in_chat"] {
        assert!(normal.contains(part), "{part}: {normal}");
    }
    b.close(id, process);
}

#[test]
fn the_list_of_commands_comes_from_session_load_or_from_the_events() {
    let mut b = Board::new("command-load");
    // With no list, each message is normal.
    let id = b.start_chat(&AgentChoice::of("pi"), "/compact").unwrap();
    let process = b.exec(id);
    let prompt = b.got(id, "/compact");
    assert!(prompt.contains("ask_in_chat"), "{prompt}");
    b.close(id, process);

    // `session/load` sends the list. The old messages do not come again.
    b.commands(true);
    b.restart_chat(id, "/compact two");
    let process = b.exec(id);
    let prompt = b.got(id, "/compact two");
    assert!(alone(&prompt, "/compact two"), "{prompt}");
    assert!(!b.events(id).contains("an old message"));
    b.close(id, process);

    // This process gets no list: it uses the one in the events.
    b.commands(false);
    b.restart_chat(id, "/compact three");
    let process = b.exec(id);
    let prompt = b.got(id, "/compact three");
    assert!(alone(&prompt, "/compact three"), "{prompt}");
    b.close(id, process);
}

#[test]
fn a_mention_goes_as_a_link_after_the_text() {
    let mut b = Board::new("mention");
    b.commands(true);
    std::fs::write(b.dir.join("notes.md"), "a").unwrap();
    std::fs::write(b.dir.join("my file.md"), "a").unwrap();
    let (id, process) = b.chat("hello");
    idle(&b, id);
    let blocks = |prompt: &str| {
        let message: serde_json::Value = serde_json::from_str(prompt).unwrap();
        message["params"]["prompt"].as_array().unwrap().clone()
    };

    let text = "See @notes.md, @notes.md @none.md @../x @\"my file.md\"";
    let got = blocks(&b.prompt(id, text));
    assert_eq!(got[0], json!({"type": "text", "text": text}));
    let names: Vec<_> = got[1..].iter().map(|l| (l["type"].as_str(), l["name"].as_str())).collect();
    assert_eq!(names, [(Some("resource_link"), Some("notes.md")), (Some("resource_link"), Some("my file.md"))]);
    let uri = got[2]["uri"].as_str().unwrap();
    assert!(uri.starts_with("file:///") && uri.ends_with("/my%20file.md"), "{uri}");

    assert_eq!(blocks(&b.prompt(id, "/compact @notes.md")).len(), 1);
    b.close(id, process);
}

const GUIDELINE: &str = "Write small functions.";

/// A member of `api` with the CLI `agent`, with one note.
fn member(b: &mut Board, agent: &str) -> i64 {
    let choice = AgentChoice::of(agent);
    let draft = MemberDraft { name: "Ana".into(), choice, guideline: GUIDELINE.into(), ..Default::default() };
    let id = b.svc.create_member(&Actor::Human, "api", draft).unwrap();
    b.svc.add_member_note(&Actor::Human, id, "Tests are slow.").unwrap();
    id
}

fn of(member: i64, agent: &str) -> AgentChoice {
    AgentChoice { member: Some(member), ..AgentChoice::of(agent) }
}

impl Board {
    /// The `KARTARO_MEMBER` of each prompt, and the prompts.
    fn seen(&self) -> (String, String) {
        let read = |name: &str| std::fs::read_to_string(self.dir.join(name)).unwrap_or_default();
        (read("member"), read("prompts"))
    }
}

fn has_context(text: &str) -> usize {
    text.matches("You are Ana, a member of the team").count()
}

#[test]
fn only_a_new_conversation_gets_the_context_of_the_member() {
    let mut b = Board::new("member-talk");
    let ana = member(&mut b, "fake");
    let id = b.start(&of(ana, "fake"), "hi", false).unwrap();
    let process = b.exec(id);
    b.wait(id, "end of the turn", |_, s| s.turn == "idle");
    b.close(id, process);
    assert_eq!(b.svc.session(id).unwrap().member, Some(ana));
    let (env, prompts) = b.seen();
    assert_eq!((env, has_context(&prompts)), (format!("{ana}\n"), 1));
    for text in [GUIDELINE, "Tests are slow.", "About your memory"] {
        assert!(prompts.contains(text), "{text}: {prompts}");
    }

    // The choice of the start again has no member: the conversation keeps its own.
    let id = b.start(&AgentChoice::of("fake"), "again", true).unwrap();
    let process = b.exec(id);
    b.wait(id, "end of the turn", |_, s| s.turn == "idle");
    b.close(id, process);
    let (env, prompts) = b.seen();
    assert_eq!((env, has_context(&prompts)), (format!("{ana}\n{ana}\n"), 1));
}

#[test]
fn a_conversation_with_no_member_is_as_before() {
    let mut b = Board::new("member-none");
    member(&mut b, "fake");
    let (id, process) = b.talk("hi", false);
    b.wait(id, "end of the turn", |_, s| s.turn == "idle");
    b.close(id, process);
    let (env, prompts) = b.seen();
    assert_eq!((env.as_str(), has_context(&prompts)), ("none\n", 0));
    assert!(prompts.contains(r#""text":"hi"}]"#), "{prompts}");
}

#[test]
fn a_chat_gets_the_context_of_the_member_without_the_project_context() {
    let mut b = Board::new("member-chat");
    let ana = member(&mut b, "fake");
    let id = b.start_chat(&of(ana, "fake"), "hello").unwrap();
    let process = b.exec(id);
    b.wait(id, "end of the turn", |_, s| s.turn == "idle");
    b.close(id, process);
    b.restart_chat(id, "more");
    let process = b.exec(id);
    b.wait(id, "end of the turn", |_, s| s.turn == "idle");
    b.close(id, process);
    let (env, prompts) = b.seen();
    assert_eq!((env, has_context(&prompts)), (format!("{ana}\n{ana}\n"), 1));
}

/// A workflow run of `api#1` in the mode `mode`, with the member on the rule `work`. The fake CLI writes its
/// variable and its prompt in files.
fn member_run(mode: RunMode) {
    let mut b = Board::new(&format!("member-run-{}", mode.as_str()));
    let ana = member(&mut b, "claude");
    let dir = b.dir.clone();
    let cli = dir.join("cli.sh");
    let script = "d=${0%/*}\necho \"${KARTARO_MEMBER-none}\" >> \"$d/member\"\necho \"${KARTARO_TOOLS-none}\" >> \"$d/tools\"\nprintf '%s' \"$1\" >> \"$d/prompts\"\n";
    std::fs::write(&cli, script).unwrap();
    let command = format!("/bin/sh {} {{prompt}}", cli.display());
    let commands = config::AgentCommands {
        headless: command.clone(),
        terminal: command,
        ..b.config.agent_commands["fake"].clone()
    };
    b.config.agent_commands.insert("claude".into(), commands);
    b.svc.link_repo("api", "path:/nowhere", Some(&dir)).unwrap();
    let work = Rule { enabled: true, mode: Some(mode), prompt: "do it".into(), choice: of(ana, "claude") };
    b.svc.set_workflow(&Actor::Human, "api", Workflow { work, ..Default::default() }).unwrap();
    let step = dispatch::Dispatcher::new(dir.clone(), "true".into(), true, None).tick(&mut b.svc, &b.config);
    assert!(step.errors.is_empty(), "{:?}", step.errors);
    let run = step.started[0].0.id;
    let script = std::fs::read_dir(dir.join("runs"))
        .unwrap()
        .map(|f| f.unwrap().path())
        .find(|f| f.extension().is_some_and(|e| e == "sh"))
        .unwrap();
    // The script removes the variable of the process that starts it.
    assert!(Command::new("/bin/sh").arg(script).env("KARTARO_MEMBER", "99").status().unwrap().success());
    let (env, prompts) = b.seen();
    assert_eq!((env, has_context(&prompts)), (format!("{ana}\n"), 1), "{prompts}");
    assert!(prompts.ends_with("do it"), "{prompts}");
    assert_eq!(std::fs::read_to_string(dir.join("tools")).unwrap(), "work\n");
    assert_eq!(b.svc.last_session(SessionOwner::Run(run)).unwrap().unwrap().member, Some(ana));
}

#[test]
fn a_terminal_run_gets_the_member() {
    member_run(RunMode::Terminal);
    member_run(RunMode::Kartaro);
}

#[test]
fn a_headless_run_gets_the_member() {
    member_run(RunMode::Headless);
}

#[test]
fn an_acp_run_and_a_schedule_get_the_member() {
    use kartaro_core::{ScheduleAction, ScheduleDraft, Timing};
    let mut b = Board::new("member-acp-run");
    let ana = member(&mut b, "fake");
    let run = start_run(&mut b, "die");
    b.svc.end_run(run, "").unwrap();
    let dir = b.dir.clone();
    let action = ScheduleAction::Agent { choice: of(ana, "fake"), prompt: "boom".into(), mode: Some(RunMode::Acp) };
    let timing = Timing::Every { hours: 1, start: 0 };
    let draft = ScheduleDraft { name: "s".into(), action, timing, catch_up: false, overlap: false };
    let zone = jiff::tz::TimeZone::UTC;
    let schedule = b.svc.save_schedule(&Actor::Human, "api", None, draft, &zone).unwrap();
    b.svc.run_schedule_now(&Actor::Human, schedule.id).unwrap();
    b.svc.set_workflow(&Actor::Human, "api", Workflow::default()).unwrap();
    let step = dispatch::Dispatcher::new(dir.clone(), "true".into(), false, None).tick(&mut b.svc, &b.config);
    assert!(step.errors.is_empty(), "{:?}", step.errors);
    let scheduled = b.svc.schedule_runs(schedule.id).unwrap().remove(0);
    dispatch::exec_schedule(&mut b.svc, &dir, scheduled.id).unwrap();
    let (env, prompts) = b.seen();
    assert_eq!((env, has_context(&prompts)), (format!("{ana}\n"), 1), "{prompts}");

    let work = Rule { enabled: true, mode: Some(RunMode::Acp), prompt: "boom".into(), choice: of(ana, "fake") };
    b.svc.set_workflow(&Actor::Human, "api", Workflow { work, ..Default::default() }).unwrap();
    b.svc.create_task(&Actor::Human, "api", NewTask { title: "b".into(), ..Default::default() }).unwrap();
    let step = dispatch::Dispatcher::new(dir.clone(), "true".into(), false, None).tick(&mut b.svc, &b.config);
    assert!(step.errors.is_empty(), "{:?}", step.errors);
    exec_run(&b, step.started[0].0.id).join().unwrap();
    let (env, prompts) = b.seen();
    assert_eq!((env, has_context(&prompts)), (format!("{ana}\n{ana}\n"), 2), "{prompts}");
}

#[test]
fn a_command_gets_the_context_of_the_member_after_it_one_time() {
    let mut b = Board::new("member-command");
    let ana = member(&mut b, "fake");
    // The agent announces the command `compact`.
    std::fs::write(b.dir.join("commands"), "").unwrap();
    let dir = b.dir.clone();
    b.svc.link_repo("api", "path:/nowhere", Some(&dir)).unwrap();
    let work = Rule { enabled: true, mode: Some(RunMode::Acp), prompt: "/compact".into(), choice: of(ana, "fake") };
    b.svc.set_workflow(&Actor::Human, "api", Workflow { work, ..Default::default() }).unwrap();
    let step = dispatch::Dispatcher::new(dir, "true".into(), false, None).tick(&mut b.svc, &b.config);
    assert!(step.errors.is_empty(), "{:?}", step.errors);
    let run = step.started[0].0.id;
    let process = exec_run(&b, run);
    let id = b.svc.last_session(SessionOwner::Run(run)).unwrap().unwrap().id;
    b.wait(id, "end of the turn", |_, s| s.turn == "idle");
    b.close(id, process);
    let (_, prompts) = b.seen();
    assert_eq!(has_context(&prompts), 1, "{prompts}");
    assert!(prompts.contains(r#""text":"/compact\n\nYou are Ana"#), "{prompts}");

    // A conversation that starts with a command does not get the context again.
    let id = b.start_chat(&of(ana, "fake"), "/compact").unwrap();
    let process = b.exec(id);
    b.wait(id, "end of the turn", |_, s| s.turn == "idle");
    b.svc.send_acp(id, AcpRequestKind::Message, "hello").unwrap();
    b.wait_text(id, "hello");
    b.wait(id, "end of the turn", |_, s| s.turn == "idle");
    b.close(id, process);
    assert_eq!(has_context(&b.seen().1), 2, "{}", b.seen().1);
}

#[test]
fn run_agent_of_a_card_with_a_member_uses_the_member_for_its_cli() {
    let mut b = Board::new("member-run-agent");
    let ana = member(&mut b, "fake");
    let task = b.svc.task("api#1").unwrap().id;
    assert_eq!(b.svc.run_agent_choice(task, "fake").unwrap(), AgentChoice::of("fake"));
    let up = TaskUpdate { agent: Some(Some(of(ana, "fake"))), ..Default::default() };
    b.svc.update_task(&Actor::Human, "api#1", up).unwrap();
    assert_eq!(b.svc.run_agent_choice(task, "fake").unwrap(), of(ana, "fake"));
    assert_eq!(b.svc.run_agent_choice(task, "pi").unwrap(), AgentChoice::of("pi"));
    assert_eq!(b.svc.member_prompt(Some(ana), "go").unwrap().lines().last(), Some("go"));
    assert!(b.svc.member_prompt(Some(ana), "/review").unwrap().starts_with("/review\n\n"));
    b.svc.archive_member(&Actor::Human, ana).unwrap();
    assert_eq!(b.svc.member_prompt(Some(ana), "go").unwrap(), "go");
}

#[test]
fn a_member_that_plans_gets_its_context() {
    let mut b = Board::new("member-plan");
    let ana = member(&mut b, "claude");
    let choice = AgentChoice { member: Some(ana), ..Default::default() };
    let plan = b.svc.start_plan(&Actor::Human, "api", "goal", choice).unwrap();
    let owner = SessionOwner::Plan(plan.id);
    let (dir, exe) = (b.dir.clone(), Path::new("true"));
    let id = dispatch::start_talk(&mut b.svc, &dir, exe, &b.config, owner, &plan.choice, &dir, "hi", false).unwrap();
    let process = b.exec(id);
    b.wait(id, "end of the turn", |_, s| s.turn == "idle");
    b.close(id, process);
    let (env, prompts) = b.seen();
    assert_eq!((env, has_context(&prompts)), (format!("{ana}\n"), 1));
    // A plan of this conversation gets the member.
    let chat = b.start_chat(&of(ana, "fake"), "hello").unwrap();
    assert_eq!(b.svc.start_chat_plan(&Actor::Human, chat, "goal").unwrap().choice.member, Some(ana));
}

/// A board with the review of the drafts on, and one step of the dispatcher.
fn review_board(name: &str) -> Board {
    let mut b = Board::new(name);
    let dir = b.dir.clone();
    b.svc.link_repo("api", "path:/nowhere", Some(&dir)).unwrap();
    let mut wf = b.svc.workflow("api").unwrap();
    wf.draft_review = true;
    wf.draft_review_rounds = 3;
    b.svc.set_workflow(&Actor::Human, "api", wf).unwrap();
    b
}

fn step(b: &mut Board) {
    let tick = dispatch::Dispatcher::new(b.dir.clone(), "true".into(), false, None).tick(&mut b.svc, &b.config);
    assert!(tick.errors.is_empty(), "{:?}", tick.errors);
}

fn draft(b: &mut Board, plan: i64) {
    let items = [PlanItem { title: "a".into(), ..Default::default() }];
    b.svc.propose_plan(&Actor::Agent("fake".into()), plan, None, &items).unwrap();
}

#[test]
fn a_reviewer_in_acp_does_one_turn_and_needs_a_verdict() {
    let mut b = review_board("review-turn");
    // The words of the goal make the fake agent end its turn.
    let plan = b.svc.start_plan(&Actor::Human, "api", "it is wrong", AgentChoice::of("fake")).unwrap().id;
    draft(&mut b, plan);
    step(&mut b);
    let s = b.svc.last_session(SessionOwner::DraftReview(plan)).unwrap();
    let s = s.unwrap_or_else(|| panic!("{:?}", b.svc.draft_reviews(plan)));
    assert!(s.acp);
    b.exec(s.id).join().unwrap();
    let last = b.svc.draft_reviews(plan).unwrap().pop().unwrap();
    assert_eq!(last.state, DraftReviewState::Failed, "{}", last.error);
}

#[test]
fn an_idle_planner_closes_and_starts_again_with_the_review() {
    let mut b = Board::new("review-idle");
    let dir = b.dir.clone();
    b.svc.link_repo("api", "path:/nowhere", Some(&dir)).unwrap();
    let agent = Actor::Agent("fake".into());
    let plan = b.svc.start_plan(&Actor::Human, "api", "goal", AgentChoice::of("fake")).unwrap();
    let (owner, exe) = (SessionOwner::Plan(plan.id), Path::new("true"));
    let id = dispatch::start_talk(&mut b.svc, &dir, exe, &b.config, owner, &plan.choice, &dir, "hi", false).unwrap();
    let process = b.exec(id);
    b.wait(id, "end of the turn", |_, s| s.turn == "idle");
    draft(&mut b, plan.id);

    b.svc.request_draft_review(&Actor::Human, plan.id, None).unwrap();
    step(&mut b);
    b.svc.review_plan(&agent, plan.id, Verdict::Changes, "Split it", &[]).unwrap();
    step(&mut b);
    process.join().unwrap();
    assert!(!b.svc.session(id).unwrap().running);
    // The round waits 5 seconds after a planner that did not end.
    let end = std::time::Instant::now() + Duration::from_secs(20);
    while b.svc.draft_reviews(plan.id).unwrap().pop().unwrap().state != DraftReviewState::Revising {
        assert!(std::time::Instant::now() < end, "{:?}", b.svc.draft_reviews(plan.id));
        std::thread::sleep(Duration::from_millis(200));
        step(&mut b);
    }
    assert!(b.svc.last_session(owner).unwrap().unwrap().running);
}

#[test]
fn a_plan_of_a_conversation_gets_the_review_in_the_conversation() {
    let mut b = review_board("review-chat");
    let agent = Actor::Agent("fake".into());
    let chat = b.start_chat(&AgentChoice::of("fake"), "hi").unwrap();
    let process = b.exec(chat);
    b.wait(chat, "end of the turn", |_, s| s.turn == "idle");
    let plan = b.svc.start_chat_plan(&agent, chat, "goal").unwrap().id;
    draft(&mut b, plan);

    step(&mut b);
    b.svc.review_plan(&agent, plan, Verdict::Changes, "Split it", &[]).unwrap();
    step(&mut b);
    b.wait_text(chat, "revise_draft");
    b.svc.revise_draft(&agent, plan, &[], &[], None).unwrap();

    // With a closed conversation, the request starts it again.
    step(&mut b);
    b.close(chat, process);
    b.svc.review_plan(&agent, plan, Verdict::Changes, "Again", &[]).unwrap();
    step(&mut b);
    assert!(b.svc.session(chat).unwrap().running);
    let last = b.svc.draft_reviews(plan).unwrap().pop().unwrap();
    assert_eq!(last.state, DraftReviewState::Revising);
}
