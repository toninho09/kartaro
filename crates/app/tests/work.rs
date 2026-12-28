//! The view "Agents" and the state of a conversation, with a board in a file.

// Clippy allows `unwrap` in a test, but not in the helper functions of this file.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use kartaro_app::marks::Names;
use kartaro_app::runs::Runs;
use kartaro_app::talks::{Talk, TalkState};
use kartaro_app::work::*;
use kartaro_app::worker::Flow;
use kartaro_core::config::Config;
use kartaro_core::*;

struct Board {
    dir: PathBuf,
    s: Service,
    flow: Flow,
    runs: Runs,
    schedules: ScheduleRuns,
    data: AgentsData,
}

impl Board {
    /// The project `api` with 6 cards in To do, and `web` with one card.
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("kartaro-work-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("runs")).unwrap();
        let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
        for (key, cards) in [("api", 6), ("web", 1)] {
            s.create_project(key, key).unwrap();
            for n in 1..=cards {
                let card = NewTask { title: format!("{key} card {n}"), ..Default::default() };
                s.create_task(&Actor::Human, key, card).unwrap();
            }
        }
        let (flow, runs, schedules, data) = Default::default();
        Self { dir, s, flow, runs, schedules, data }
    }

    fn sql(&self, sql: &str) {
        kartaro_core::db::open(&self.dir.join("kartaro.db")).unwrap().execute_batch(sql).unwrap();
    }

    /// A run of the card `task` that started 2 minutes ago.
    fn run(&self, task: i64, rule: &str, mode: &str, state: &str, more: &str) {
        let at = now() - 120;
        let ended =
            if matches!(state, "failed" | "done" | "cancelled") { (at + 60).to_string() } else { "NULL".into() };
        self.sql(&format!(
            "INSERT INTO runs (task_id, rule, entry, agent, mode, prompt, state, created_at, started_at, ended_at) \
             VALUES ({task}, '{rule}', 0, 'claude', '{mode}', '', '{state}', {at}, {at}, {ended}); {more}"
        ));
    }

    /// A conversation. `owner` is a column and its value.
    fn talk(&self, owner: (&str, i64), turn: &str) {
        let (column, id) = owner;
        let at = now() - 60;
        self.sql(&format!(
            "INSERT INTO agent_sessions (project_id, kind, {column}, agent, session, folder, created_at, started_at, \
             acp, turn, title) VALUES (1, 'task', {id}, 'claude', 's', '/', {at}, {at}, 1, '{turn}', 'A question')"
        ));
    }

    fn read(&mut self, project: Option<(i64, &str)>) {
        assert!(self.runs.read(&self.s) && self.schedules.read(&self.s));
        self.data.read(&self.s, &self.runs, &self.flow, project, 0, now());
    }

    fn look<'a>(&'a self, config: &'a Config, talks: &'a [Talk], project: Option<&'a str>) -> Look<'a> {
        Look {
            names: Names { config, members: &[] },
            runs: &self.runs,
            flow: &self.flow,
            schedules: &self.schedules,
            talks: talks.iter().collect(),
            terminals: Vec::new(),
            project,
            home: &self.dir,
            now: now(),
        }
    }

    fn talks(&self) -> Vec<Talk> {
        let read = |session: AgentSession| {
            let mut talk = Talk::new(session.clone());
            talk.read(&self.s, session, false);
            talk
        };
        self.s.open_talks().unwrap().into_iter().map(read).collect()
    }
}

impl Drop for Board {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn ids(rows: &[Row]) -> Vec<&str> {
    rows.iter().map(|r| r.id.as_str()).collect()
}

#[test]
fn each_agent_is_in_the_section_of_its_state() {
    let mut b = Board::new("sections");
    b.run(1, "work", "headless", "running", "UPDATE tasks SET status = 'doing', owner = 'claude' WHERE id = 1");
    b.run(2, "work", "acp", "failed", "UPDATE runs SET reason = 'no login' WHERE id = 2");
    b.run(3, "work", "acp", "running", "");
    b.run(7, "review", "headless", "running", "");
    // An agent that Kartaro did not start.
    b.sql(&format!("UPDATE tasks SET status = 'doing', owner = 'codex', lease_at = {} WHERE id = 4", now() - 5));
    b.flow.queue = vec![5, 6];
    b.flow.waiting = [(5, "WIP limit (1/1)".to_string()), (6, "Its turn comes".to_string())].into();
    b.flow.next = [5].into();
    std::fs::write(b.dir.join("runs/run-1.log"), "first\nthe last line\n").unwrap();
    // The conversation of the run 3 asks for a permission.
    b.talk(("run_id", 3), "working");
    b.sql("INSERT INTO acp_requests (session_id, kind, body, created_at) VALUES (1, 'permission', '{}', 1)");
    b.read(None);

    let (config, talks) = (Config::default(), b.talks());
    let output = Output::read(&b.dir, &[1, 7]);
    let look = b.look(&config, &talks, None);
    let all = look.sections(&b.data, &output);
    assert_eq!(ids(&all.attention), ["agent-run-3", "agent-run-2"]);
    assert_eq!(ids(&all.working), ["agent-run-4", "agent-run-1", "agent-task-4"]);
    assert_eq!(ids(&all.queue), ["agent-queue-5", "agent-queue-6"]);
    assert!(all.recent.is_empty() && !all.is_empty());
    // The runs 1, 3 and 4 work, and the card of the other agent. The run 2 failed.
    assert_eq!(look.count(&b.data), (4, true));

    let failed = &all.attention[1];
    assert_eq!((failed.detail.as_deref(), failed.danger, failed.time.as_str()), (Some("no login"), true, "1m ago"));
    assert_eq!(failed.title, "api card 2");
    let run = &all.working[1];
    assert_eq!((run.detail.as_deref(), run.label.as_str(), run.time.as_str()), (Some("the last line"), "work", "2m"));
    let labels: Vec<_> = run.actions.iter().map(Action::label).collect();
    assert_eq!(labels, ["Log", "Stop"]);
    assert_eq!((all.queue[0].label.as_str(), all.queue[1].label.as_str()), ("next", ""));
    assert_eq!(all.queue[0].detail.as_deref(), Some("WIP limit (1/1)"));

    // A project shows only its own agents.
    b.read(Some((2, "web")));
    let look = b.look(&config, &talks, Some("web"));
    let all = look.sections(&b.data, &output);
    assert_eq!(ids(&all.working), ["agent-run-4"]);
    assert!(all.attention.is_empty() && all.queue.is_empty());
    assert_eq!(look.count(&b.data), (1, false));
}

#[test]
fn an_ended_run_goes_to_recent_and_a_finished_card_ends_its_agent() {
    let mut b = Board::new("recent");
    b.run(1, "work", "headless", "done", "UPDATE runs SET verdict = NULL");
    b.run(1, "work", "headless", "running", "UPDATE tasks SET status = 'review' WHERE id = 1");
    b.read(None);
    let config = Config::default();
    let all = b.look(&config, &[], None).sections(&b.data, &Output::default());
    assert_eq!((ids(&all.recent), ids(&all.working)), (vec!["agent-run-1"], vec!["agent-run-2"]));
    assert_eq!(all.working[0].label, "work: finishing");
    // An old run cannot start again from here.
    assert!(all.recent[0].actions.is_empty());
    assert_eq!(all.recent[0].time, "1m ago");
}

#[test]
fn the_agents_of_the_schedules_and_the_terminals_have_their_rows() {
    let mut b = Board::new("schedules");
    let at = now() - 60;
    b.sql(&format!(
        "INSERT INTO schedules (project_id, name, action, timing, catch_up, overlap, created_at, updated_at) \
         SELECT 1, 'Night ' || column1, '{{}}', '{{}}', 0, 0, 1, 1 FROM (VALUES (1), (2), (3)); \
         INSERT INTO schedule_runs (schedule_id, due_at, state, reason, agent, created_at, started_at, mode) VALUES \
         (1, 1, 'running', '', 'claude', {at}, {at}, 'acp'), (2, 1, 'queued', '', 'claude', {at}, NULL, 'headless'), \
         (3, 1, 'failed', 'no folder', 'claude', {at}, {at}, 'headless')"
    ));
    b.read(None);
    let config = Config::default();
    let mut look = b.look(&config, &[], None);
    let terminal = |id, reference: Option<&str>, state| TerminalAgent {
        id,
        running: true,
        state,
        agent: "claude".into(),
        member: None,
        reference: reference.map(String::from),
        title: "A card".into(),
        project: "api".into(),
        line: Some("typed".into()),
    };
    look.terminals = vec![terminal(1, Some("api#2"), TalkState::Working), terminal(2, None, TalkState::Waits)];
    let all = look.sections(&b.data, &Output::default());
    assert_eq!(ids(&all.attention), ["agent-schedule-3", "agent-terminal-2"]);
    assert_eq!(ids(&all.working), ["agent-schedule-1", "agent-terminal-1"]);
    assert_eq!(ids(&all.queue), ["agent-schedule-2"]);
    assert_eq!(all.attention[0].actions, [Action::ScheduleLog(3), Action::RunSchedule(3)]);
    assert_eq!(all.working[0].actions, [Action::TalkOf(SessionOwner::Schedule(1)), Action::StopSchedule(1)]);
    assert_eq!(all.working[1].detail.as_deref(), Some("typed"));
    assert_eq!(look.count(&b.data), (4, true));
}

#[test]
fn a_run_offers_only_what_it_can_do() {
    let b = Board::new("actions");
    b.run(1, "work", "headless", "failed", "");
    b.run(2, "work", "headless", "queued", "UPDATE runs SET resume_at = 9 WHERE id = 2");
    let actions = |id, latest| run_actions(&b.dir, &b.s.run(id).unwrap(), latest);
    assert_eq!(actions(1, true), [Action::Restart(1, false)]);
    assert!(actions(1, false).is_empty());
    assert_eq!(actions(2, true), [Action::StartNow(2), Action::StopRun(2)]);
    let labels = [Action::Restart(1, false), Action::Restart(1, true), Action::Continue(1), Action::StartNow(1)];
    assert_eq!(labels.map(|a| a.label()), ["Try again", "Start over", "Continue", "Start now"]);
    assert!(Action::StartNow(1).tip().is_some() && Action::StopRun(1).tip().is_none());
    assert!(Action::RunLog(1).quiet() && !Action::StopRun(1).quiet());
}

#[test]
fn the_mark_of_a_card_tells_the_run_or_the_reason_to_wait() {
    let mut b = Board::new("mark");
    b.run(1, "work", "headless", "running", "");
    b.flow.waiting = [(2, "WIP limit (1/1)".to_string())].into();
    b.read(None);
    let config = Config::default();
    let names = Names { config: &config, members: &[] };
    let text = |b: &Board, task| card_mark(&names, &b.runs, &b.flow, task, 1_300).map(|m| m.text);
    assert_eq!(text(&b, 1).as_deref(), Some("Workflow: work by claude: running"));
    assert_eq!(text(&b, 2).as_deref(), Some("Workflow: WIP limit (1/1)"));
    assert_eq!(text(&b, 3), None);
    b.flow.quiet = [(1, 100)].into();
    assert_eq!(text(&b, 1).as_deref(), Some("Workflow: work by claude: running, no activity for 20m"));
}

#[test]
fn a_conversation_tells_what_it_waits_for() {
    let b = Board::new("talk");
    b.sql("UPDATE tasks SET status = 'doing', owner = 'claude' WHERE id = 1");
    b.talk(("task_id", 1), "working");
    let session = || b.s.session(1).unwrap();
    let mut talk = Talk::new(session());
    assert_eq!(talk.read(&b.s, session(), false), None);
    assert_eq!((talk.state(), talk.state_text()), (TalkState::Working, "Working"));
    assert_eq!((talk.reference.as_deref(), talk.project.as_deref()), (Some("api#1"), Some("api")));
    assert!(!talk.is_chat() && talk.plan().is_none());

    // The turn ends and the card is not finished.
    b.sql("UPDATE agent_sessions SET turn = 'idle'");
    let notice = talk.read(&b.s, session(), true).unwrap();
    assert_eq!((talk.state(), notice.body.as_str()), (TalkState::Waits, talk.state_text()));
    // The same state gives no second notification.
    assert_eq!(talk.read(&b.s, session(), false), None);

    // The answer of a question of the card comes after the end of the turn.
    b.sql("UPDATE tasks SET status = 'awaiting_human' WHERE id = 1");
    talk.read(&b.s, session(), false);
    b.sql("UPDATE tasks SET status = 'doing' WHERE id = 1");
    talk.read(&b.s, session(), false);
    assert_eq!(talk.state_text(), "Your answer came late. Send a message to continue");

    b.sql("INSERT INTO acp_requests (session_id, kind, body, created_at) VALUES (1, 'question', '{}', 1)");
    talk.read(&b.s, session(), false);
    assert_eq!((talk.state(), talk.state_text()), (TalkState::Asks, "Asks a question"));
    b.sql("UPDATE agent_sessions SET ended_at = 1");
    talk.read(&b.s, session(), false);
    assert_eq!((talk.state(), talk.state_text()), (TalkState::Ended, "The conversation ended"));
}

#[test]
fn the_answer_in_a_chat_that_does_not_show_gives_a_notification() {
    let b = Board::new("chat");
    b.sql(
        "INSERT INTO agent_sessions (project_id, kind, agent, session, folder, created_at, started_at, acp, turn, title) \
         VALUES (1, 'chat', 'claude', 's', '/', 1, 1, 1, 'working', 'How does it work?')",
    );
    let session = || b.s.session(1).unwrap();
    for (visible, expected) in [(false, Some("The agent answered")), (true, None)] {
        b.sql("UPDATE agent_sessions SET turn = 'working'");
        let mut talk = Talk::new(session());
        talk.read(&b.s, session(), false);
        b.sql("UPDATE agent_sessions SET turn = 'idle'");
        let notice = talk.read(&b.s, session(), visible);
        assert_eq!(notice.as_ref().map(|n| n.body.as_str()), expected);
        assert!(notice.is_none_or(|n| n.title == "How does it work?") && talk.is_chat());
        assert_eq!((talk.state(), talk.state_text()), (TalkState::Idle, "Idle"));
    }
}

#[test]
fn the_usage_tells_the_cards_and_the_time() {
    let used = |cards, returned| AgentUsage { agent: "claude".into(), cards, returned, spent: Spent::default() };
    assert_eq!(usage_text(&used(1, 0)).split(" · ").next(), Some("1 card"));
    assert!(usage_text(&used(3, 2)).starts_with("3 cards · 2 back from review"));
}

#[test]
fn the_other_conversations_and_cards_have_their_rows() {
    let mut b = Board::new("others");
    b.talk(("task_id", 1), "idle");
    b.sql(
        "INSERT INTO agent_sessions (project_id, kind, agent, session, folder, created_at, started_at, acp, turn, title) \
         VALUES (1, 'chat', 'claude', 's', '/', 1, 1, 1, 'working', 'How does it work?'); \
         INSERT INTO acp_requests (session_id, kind, body, created_at) VALUES (1, 'permission', '{}', 1)",
    );
    // The time of the agent of the card 3 ended.
    b.sql("UPDATE tasks SET status = 'doing', owner = 'codex', lease_at = 5 WHERE id = 3");
    b.run(4, "review", "headless", "waiting", "UPDATE runs SET verdict = 'changes' WHERE id = 1");
    b.read(None);
    let (config, talks) = (Config::default(), b.talks());
    let all = b.look(&config, &talks, None).sections(&b.data, &Output::default());
    assert_eq!(ids(&all.attention), ["agent-run-1", "agent-talk-1"]);
    assert_eq!(all.attention[0].actions[0], Action::Answer("api#4".into()));
    assert_eq!(all.attention[0].label, "review: changes");
    let (card, chat, external) = (&all.attention[1], &all.working[0], &all.working[1]);
    assert_eq!((card.reference.as_deref(), card.icon), (Some("api#1"), RowIcon::State(TalkState::Asks)));
    assert_eq!((chat.title.as_str(), chat.detail.as_deref()), ("How does it work?", Some("Working")));
    assert_eq!(chat.actions, [Action::Talk(2)]);
    assert_eq!(external.id, "agent-task-3");
    assert!(external.detail.as_ref().is_some_and(|text| text.starts_with("No signal for ")), "{external:?}");
    // Another project does not show them.
    b.read(Some((2, "web")));
    assert!(b.look(&config, &talks, Some("web")).sections(&b.data, &Output::default()).is_empty());
}

#[test]
fn each_state_and_action_has_its_text() {
    let icon = |state| schedule_icon(state).0;
    let states = [ScheduleState::Queued, ScheduleState::Running, ScheduleState::Done, ScheduleState::Failed];
    let icons = states.map(icon);
    assert!(icons.iter().enumerate().all(|(i, one)| !icons[..i].contains(one)), "{icons:?}");
    assert_eq!((icon(ScheduleState::Skipped), icon(ScheduleState::Starting)), ("circle-dashed", icons[1]));
    assert_ne!(icon(ScheduleState::Cancelled), icons[2]);
    let actions = [
        (Action::Answer("api#1".into()), "Answer"),
        (Action::Terminal(1), "Terminal"),
        (Action::Talk(1), "Conversation"),
        (Action::ScheduleLog(1), "Log"),
        (Action::ProcessLog(1), "Log"),
        (Action::StopProcess(1), "Stop"),
        (Action::RunSchedule(1), "Run again"),
    ];
    for (action, label) in actions {
        assert_eq!(action.label(), label);
        assert_eq!(action.tip(), None);
    }
    assert!(Action::Continue(1).tip().is_some_and(|tip| tip != Action::Restart(1, true).tip().unwrap()));
    let b = Board::new("continue");
    b.run(1, "work", "acp", "cancelled", "");
    let mut run = b.s.run(1).unwrap();
    run.can_continue = true;
    let talk = Action::TalkOf(SessionOwner::Run(1));
    assert_eq!(run_actions(&b.dir, &run, true), [talk, Action::Continue(1), Action::Restart(1, true)]);
}

/// "Run agent" in the background, with a script as the agent.
#[cfg(unix)]
#[test]
fn a_process_in_the_background_shows_its_last_line() {
    use kartaro_app::agents::{Launcher, RunTarget, Started};
    let mut b = Board::new("process");
    let script = b.dir.join("agent.sh");
    std::fs::write(&script, "echo 'It works'\nsleep 30\n:\n").unwrap();
    let command = format!("headless = '/bin/sh {} {{prompt}}'", script.display());
    std::fs::write(b.dir.join("config.toml"), format!("custom_agent = \"fake\"\n[agent_commands.fake]\n{command}\n"))
        .unwrap();
    let config = config::read(&b.dir).unwrap();
    let dir = b.dir.clone();
    b.s.link_repo("api", "path:/nowhere", Some(&dir)).unwrap();
    let launcher = Launcher { home: dir, exe: "/nowhere/kartaro".into(), config: &config };
    let started = launcher.run(&mut b.s, RunTarget::Task("api#2"), "fake", config::RunMode::Headless).unwrap();
    assert!(matches!(started, Started::Background));
    b.read(None);
    let mut output = Output::default();
    for _ in 0..200 {
        output = Output::read(&b.dir, &[]);
        if !output.lines.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let all = b.look(&config, &[], None).sections(&b.data, &output);
    let row = &all.working[0];
    assert_eq!((row.label.as_str(), row.reference.as_deref()), ("headless", Some("api#2")));
    assert_eq!(row.detail.as_deref(), Some("It works"));
    let pid = output.headless[0].pid;
    assert_eq!(row.actions, [Action::ProcessLog(pid), Action::StopProcess(pid)]);
    output.headless[0].stop(std::time::Duration::from_secs(5));
    assert!(Output::read(&b.dir, &[]).headless.is_empty());
}
