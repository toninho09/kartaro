//! The notifications and the sounds of a change of the board.

// Clippy allows `unwrap` in a test, but not in the helper functions of this file.
#![allow(clippy::unwrap_used)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use kartaro_app::notices::{Notice, Notices, SoundEvent};
use kartaro_app::runs::Runs;
use kartaro_core::config::{Config, GuiConfig, NotificationKind, RunMode};
use kartaro_core::conflicts::Conflict;
use kartaro_core::schedule::local_zone;
use kartaro_core::*;

struct Bench {
    dir: PathBuf,
    s: Service,
    gui: GuiConfig,
    n: Notices,
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Bench {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("kartaro-notices-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
        s.create_project("api", "API").unwrap();
        s.link_repo("api", "path:/nowhere", Some(Path::new("/"))).unwrap();
        let n = Notices::new(&s);
        Self { dir, s, gui: GuiConfig::default(), n }
    }

    fn sql(&self, sql: &str) {
        rusqlite::Connection::open(self.dir.join("kartaro.db")).unwrap().execute_batch(sql).unwrap();
    }

    fn card(&mut self, title: &str) -> Task {
        self.s.create_task(&Actor::Human, "api", NewTask { title: title.into(), ..Default::default() }).unwrap()
    }

    fn mv(&mut self, actor: &Actor, reference: &str, status: Status) {
        let code = (status == Status::Review).then_some(CodeChange::None);
        self.s.update_task(actor, reference, TaskUpdate { status: Some(status), code, ..Default::default() }).unwrap();
    }

    /// Claims a run of the first card that is ready.
    fn run(&mut self) -> Run {
        let rule = Rule { enabled: true, mode: Some(RunMode::Headless), ..Default::default() };
        self.s.set_workflow(&Actor::Human, "api", Workflow { work: rule, ..Default::default() }).unwrap();
        let c = self.s.run_candidates("api").unwrap().into_iter().find(|c| c.blocked.is_none()).unwrap();
        let run = self.s.claim_run(&c, &Config::default()).unwrap().unwrap();
        self.s.begin_run(run.id).unwrap();
        run
    }

    fn runs(&self) -> Runs {
        let mut runs = Runs::default();
        assert!(runs.read(&self.s));
        runs
    }

    fn mute(&mut self, kind: NotificationKind) {
        self.gui.muted_notifications.push(kind);
    }
}

fn agent() -> Actor {
    Actor::Agent("claude".into())
}

fn notice(title: &str, body: &str) -> Vec<Notice> {
    vec![Notice { title: title.into(), body: body.into() }]
}

#[test]
fn a_card_that_waits_for_the_human_gives_a_notice_and_a_sound() {
    let mut b = Bench::new("events");
    b.card("Login");
    b.card("Tokens");
    let project = b.s.project("api").unwrap().id;
    b.s.next_task("claude", project, "").unwrap();
    b.s.next_task("claude", project, "").unwrap();
    assert!(b.n.events(&b.s, &b.gui).unwrap().is_empty());
    b.n.reset_sounds(&b.s, 10);

    let question = Question { question: "Which color?".into(), ..Default::default() };
    b.s.ask_human("claude", "api#1", &[question]).unwrap();
    let found = b.n.events(&b.s, &b.gui).unwrap();
    assert_eq!((found.len(), found[0].body.as_str()), (1, "Which color?"));
    assert!(found[0].title.contains("api#1"), "{}", found[0].title);
    assert_eq!(b.n.sounds(&b.s, 11), [SoundEvent::Question]);
    assert!(b.n.events(&b.s, &b.gui).unwrap().is_empty() && b.n.sounds(&b.s, 12).is_empty());

    b.mv(&agent(), "api#2", Status::Review);
    let found = b.n.events(&b.s, &b.gui).unwrap();
    assert_eq!((found.len(), found[0].body.as_str()), (1, "Tokens"));
    assert_eq!(b.n.sounds(&b.s, 13), [SoundEvent::Review]);

    // The human moves the cards: no notice and no sound.
    b.mv(&Actor::Human, "api#2", Status::Doing);
    b.mv(&Actor::Human, "api#2", Status::Review);
    assert!(b.n.events(&b.s, &b.gui).unwrap().is_empty() && b.n.sounds(&b.s, 14).is_empty());

    b.gui.notifications = false;
    b.mv(&Actor::Human, "api#2", Status::Doing);
    b.mv(&agent(), "api#2", Status::Review);
    assert!(b.n.events(&b.s, &b.gui).unwrap().is_empty());
}

#[test]
fn a_lease_that_expires_sounds_one_time() {
    let mut b = Bench::new("lease");
    b.card("Login");
    assert!(b.n.sounds(&b.s, 5).is_empty(), "the first look has nothing to compare");
    b.s.next_task("claude", b.s.project("api").unwrap().id, "").unwrap();
    let lease = b.s.task("api#1").unwrap().lease_at.unwrap();
    b.n.reset_sounds(&b.s, lease);
    assert!(b.n.lease_sounds(lease).is_empty() && b.n.lease_sounds(lease + 1).is_empty());
    assert_eq!(b.n.lease_sounds(lease + LEASE_SECS + 1), [SoundEvent::Lease]);
    assert!(b.n.lease_sounds(lease + LEASE_SECS + 2).is_empty());
}

#[test]
fn a_merge_that_failed_gives_a_notice() {
    let mut b = Bench::new("merge");
    let id = b.card("Login").id;
    b.sql(&format!(
        "INSERT INTO events (kind, project_id, task_id, created_at) VALUES ('merge.failed', 1, {id}, 0), \
         ('plan.merge_failed', 1, NULL, 0)"
    ));
    let found = b.n.events(&b.s, &b.gui).unwrap();
    assert_eq!(found.len(), 2);
    assert!(found[0].title.contains("api#1") && found[0].body == "Login", "{found:?}");
    assert_eq!(found[1].title, "A plan did not merge");
    // The old events are gone: the next look starts at the last one.
    b.sql("DELETE FROM events; INSERT INTO events (seq, kind, created_at) VALUES (900, 'merge.failed', 0)");
    assert!(b.n.events(&b.s, &b.gui).unwrap().is_empty());
    assert!(b.n.events(&b.s, &b.gui).unwrap().is_empty());
}

#[test]
fn a_run_that_fails_is_quiet_or_waits_for_its_limit_gives_a_notice() {
    let mut b = Bench::new("runs");
    b.card("Login");
    let run = b.run();
    assert!(b.n.runs(&b.gui, &b.runs(), 0).is_empty());

    let quiet = HashMap::from([(run.id, 0)]);
    assert_eq!(b.n.quiet(&b.gui, &b.runs(), &quiet, 1200), notice("claude is quiet on api#1", "No activity for 20m"));
    assert!(b.n.quiet(&b.gui, &b.runs(), &quiet, 1300).is_empty());
    assert!(b.n.quiet(&b.gui, &b.runs(), &HashMap::new(), 1300).is_empty());
    b.mute(NotificationKind::AgentQuiet);
    assert!(b.n.quiet(&b.gui, &b.runs(), &quiet, 1400).is_empty());

    b.s.end_run(run.id, "exit 1").unwrap();
    let found = b.n.runs(&b.gui, &b.runs(), 0);
    assert_eq!((found.len(), found[0].body.as_str()), (1, "exit 1"));
    assert!(b.n.runs(&b.gui, &b.runs(), 0).is_empty());

    b.sql("UPDATE runs SET state = 'queued', reason = 'claude: limit until 15:00', resume_at = 100");
    assert_eq!(b.n.runs(&b.gui, &b.runs(), 50), notice("An agent is at its usage limit", "claude: limit until 15:00"));
    assert!(b.n.runs(&b.gui, &b.runs(), 200).is_empty());
}

#[test]
fn a_stopped_card_of_an_automatic_project_gives_a_notice() {
    let mut b = Bench::new("stalled");
    b.card("Login");
    let run = b.run();
    let wf = b.s.workflow("api").unwrap();
    b.s.set_workflow(&Actor::Human, "api", Workflow { auto_approve: true, ..wf }).unwrap();
    assert!(b.n.stalled(&b.s, &b.gui).is_empty());
    b.s.end_run(run.id, "exit 1").unwrap();
    let found = b.n.stalled(&b.s, &b.gui);
    assert_eq!(found.len(), 1);
    assert!(found[0].title.contains("api#1") && found[0].body.contains("exit 1"), "{found:?}");
    assert!(b.n.stalled(&b.s, &b.gui).is_empty());
}

#[test]
fn a_project_with_no_work_gives_a_notice_after_some_time() {
    let mut b = Bench::new("idle");
    b.card("Login");
    let run = b.run();
    let projects = b.s.list_projects().unwrap();
    assert!(b.n.progress(&b.s, &b.gui, &projects, 0).is_empty());
    b.mv(&agent(), "api#1", Status::Review);
    b.s.end_run(run.id, "").unwrap();
    assert!(b.n.progress(&b.s, &b.gui, &projects, 10).is_empty());
    assert!(b.n.idle(&b.s, &b.gui, &projects, 39).is_empty());
    let text = notice("The agents of api have no work", "1 card waits for you");
    assert_eq!(b.n.idle(&b.s, &b.gui, &projects, 40), text);
    assert!(b.n.idle(&b.s, &b.gui, &projects, 99).is_empty());
}

#[test]
fn a_plan_gives_a_notice_for_its_draft_its_failure_and_its_end() {
    let mut b = Bench::new("plans");
    let start = |b: &mut Bench| b.s.start_plan(&Actor::Human, "api", "Login", AgentChoice::of("claude")).unwrap().id;
    let look = |b: &mut Bench| b.n.plans(&b.gui, &b.s.open_plans().unwrap());
    let (one, two) = (start(&mut b), start(&mut b));
    assert!(look(&mut b).is_empty());
    let items = [PlanItem { title: "Tokens".into(), ..Default::default() }];
    b.s.propose_plan(&agent(), one, None, &items).unwrap();
    assert_eq!(look(&mut b).len(), 1);
    b.s.fail_plan(two, "the terminal closed").unwrap();
    let found = look(&mut b);
    assert_eq!((found.len(), found[0].body.as_str()), (1, "the terminal closed"));
    assert!(look(&mut b).is_empty());

    let projects = b.s.list_projects().unwrap();
    assert!(b.n.progress(&b.s, &b.gui, &projects, 0).is_empty());
    b.sql(&format!("UPDATE plans SET state = 'approved' WHERE id = {one}"));
    let card = b.card("Tokens").id;
    b.sql(&format!("UPDATE tasks SET plan_id = {one}, status = 'done' WHERE id = {card}"));
    let done = notice(&format!("Plan #{one} of api is complete"), "1 card: Login");
    assert_eq!(b.n.progress(&b.s, &b.gui, &projects, 0), done);
}

#[test]
fn a_project_over_its_budget_gives_a_notice() {
    let mut b = Bench::new("budget");
    let card = b.card("Login").id;
    let projects = b.s.list_projects().unwrap();
    b.s.set_workflow(&Actor::Human, "api", Workflow { day_tokens: 100, ..Default::default() }).unwrap();
    assert!(b.n.progress(&b.s, &b.gui, &projects, 0).is_empty());
    b.sql(&format!(
        "INSERT INTO agent_sessions (project_id, kind, task_id, agent, session, folder, created_at, started_at, \
         ended_at, input, output, cost) VALUES (1, 'task', {card}, 'claude', '', '/', {0}, {0}, {0}, 2000, 0, 0)",
        now()
    ));
    let found = b.n.progress(&b.s, &b.gui, &projects, 0);
    assert_eq!((found.len(), found[0].body.as_str()), (1, "day budget (2.0k/100 tokens)"));
    assert!(b.n.progress(&b.s, &b.gui, &projects, 0).is_empty());
}

#[test]
fn a_new_pair_of_cards_in_conflict_gives_one_notice() {
    let mut b = Bench::new("conflicts");
    let (one, two) = (b.card("Login").id, b.card("Tokens").id);
    let with = |r: &str| vec![Conflict { reference: r.into(), files: vec!["a.rs".into()], real: false }];
    let conflicts = HashMap::from([(one, with("api#2")), (two, with("api#1"))]);
    assert!(b.n.conflicts(&b.s, &b.gui, &HashMap::new()).is_empty());
    let text = notice("api#1 and api#2", "Changes the same files as api#2: a.rs");
    assert_eq!(b.n.conflicts(&b.s, &b.gui, &conflicts), text);
    assert!(b.n.conflicts(&b.s, &b.gui, &HashMap::new()).is_empty());
    assert!(b.n.conflicts(&b.s, &b.gui, &conflicts).is_empty(), "the pair came back");
}

#[test]
fn a_schedule_gives_a_notice_for_its_failure_and_its_end() {
    let mut b = Bench::new("schedules");
    let draft = ScheduleDraft {
        name: "Hourly".into(),
        action: ScheduleAction::Agent { choice: AgentChoice::of("claude"), prompt: "Look".into(), mode: None },
        timing: Timing::Every { hours: 1, start: 0 },
        catch_up: false,
        overlap: false,
    };
    let at = b.s.save_schedule(&Actor::Human, "api", None, draft, &local_zone()).unwrap().next_at.unwrap();
    b.s.fire_due(at, &local_zone(), None).unwrap();
    let look = |b: &mut Bench| {
        let runs = b.s.open_schedule_runs().unwrap();
        b.n.schedules(&b.s, &b.gui, &runs, |r| r.choice.agent.to_uppercase())
    };
    b.sql("UPDATE schedule_runs SET state = 'running'");
    assert!(look(&mut b).is_empty());
    b.sql("UPDATE schedule_runs SET state = 'failed', reason = 'exit 1'");
    let found = look(&mut b);
    assert_eq!((found.len(), found[0].body.as_str()), (1, "exit 1"));
    b.sql("UPDATE schedule_runs SET state = 'running'");
    assert!(look(&mut b).is_empty());
    b.sql("UPDATE schedule_runs SET state = 'done'");
    assert_eq!(look(&mut b), notice("The schedule Hourly finished", "CLAUDE in api"));
    assert!(look(&mut b).is_empty());
}

#[test]
fn a_request_with_a_new_problem_gives_a_notice() {
    let mut b = Bench::new("requests");
    let id = b.card("Login").id;
    b.sql(&format!(
        "INSERT INTO requests (project_id, task_id, host, path, number, url, branch, remote, remote_branch, target, \
         pushed, squash, created_at) VALUES (1, {id}, 'x', 'a/b', 5, 'https://x/5', 'b', 'origin', 'b', 'main', '', 0, 0)"
    ));
    let look = |b: &mut Bench| b.n.requests(&b.gui, b.s.requests().unwrap().values());
    assert!(look(&mut b).is_empty());
    b.sql("UPDATE requests SET ci = 'failed', problems = 'ci:abc'");
    let found = look(&mut b);
    assert_eq!((found.len(), found[0].title.as_str()), (1, "api#1"));
    assert!(found[0].body.starts_with("https://x/5: "), "{found:?}");
    assert!(look(&mut b).is_empty());
    b.sql("UPDATE requests SET state = 'closed'");
    assert_eq!(look(&mut b).len(), 1);
}
