//! The autonomous mode: the authority of the coordinator, what wakes it and its new conversations.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use kartaro_core::config::{AgentCommands, Config};
use kartaro_core::*;
use serde_json::json;

/// The agent answers each prompt. The words of the prompt select a failure. The file `full` makes the
/// conversation almost full.
const AGENT: &str = r#"
dir="${0%/*}"
say() { printf '%s\n' "$1"; }
while IFS= read -r line; do
  id=${line#*\"id\":}; id=${id%%,*}
  case "$line" in
    *'"method":"initialize"'*) say "{\"id\":$id,\"result\":{\"protocolVersion\":1,\"agentCapabilities\":{\"loadSession\":true}}}" ;;
    *'"method":"session/new"'*) say "{\"id\":$id,\"result\":{\"sessionId\":\"talk\"}}" ;;
    *'"method":"session/load"'*) say "{\"id\":$id,\"result\":{}}" ;;
    *'"method":"session/prompt"'*)
      printf '%s\n' "$line" >> "$dir/prompts"
      used=5; [ -f "$dir/full" ] && used=80
      say "{\"method\":\"session/update\",\"params\":{\"update\":{\"sessionUpdate\":\"usage_update\",\"used\":$used,\"size\":100}}}"
      if [ -f "$dir/quota" ]; then say "{\"id\":$id,\"error\":{\"code\":-32603,\"message\":\"Your quota will reset after 2h.\"}}"
      elif [ -f "$dir/fail" ]; then say "{\"id\":$id,\"error\":{\"code\":-32603,\"message\":\"no credits\"}}"
      elif [ -f "$dir/die" ]; then exit 1
      else say "{\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}"; fi ;;
  esac
done
"#;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn agent() -> Actor {
    Actor::Agent("claude".into())
}

fn choice(agent: &str, model: &str, effort: &str) -> AgentChoice {
    AgentChoice { model: model.into(), effort: effort.into(), ..AgentChoice::of(agent) }
}

fn allowed(agent: &str, model: &str, effort: &str) -> AllowedModel {
    AllowedModel { agent: agent.into(), model: model.into(), effort: effort.into() }
}

fn draft(name: &str, choice: AgentChoice) -> MemberDraft {
    MemberDraft { name: name.into(), use_for: "code".into(), choice, ..Default::default() }
}

fn item(title: &str) -> PlanItem {
    PlanItem { title: title.into(), ..Default::default() }
}

fn denied<T: std::fmt::Debug>(result: Result<T, Error>, text: &str) {
    let error = result.unwrap_err().to_string();
    assert!(error.contains(text), "{error}");
}

struct Bench {
    dir: PathBuf,
    s: Service,
    d: dispatch::Dispatcher,
    config: Config,
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Bench {
    /// A project with a real repository. The mode is off.
    fn off(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("kartaro-coordinator-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("repo")).unwrap();
        let dir = platform::real_path(&dir).unwrap();
        let repo = dir.join("repo");
        git(&repo, &["init", "-q", "-b", "main"]);
        git(&repo, &["config", "user.email", "a@b.c"]);
        git(&repo, &["config", "user.name", "a"]);
        std::fs::write(repo.join("a"), "one\n").unwrap();
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-q", "-m", "a"]);
        std::fs::write(dir.join("agent.sh"), AGENT).unwrap();
        let acp = format!("/bin/sh {}", dir.join("agent.sh").display());
        let command = AgentCommands { acp, ..Default::default() };
        let agent_commands = ["claude", "codex", "gemini"].map(|bin| (bin.to_string(), command.clone())).into();
        let mut config = Config { agent_commands, ..Default::default() };
        // The program of the dispatcher is `true`: the alerts stay in the queue.
        config.alerts.command = "true".into();
        config::save(&dir, &config).unwrap();
        let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
        let remote = format!("path:{}", repo.display());
        s.create_project_with("api", "API", Some((&remote, Some(&repo))), &AutonomySetup::default()).unwrap();
        let d = dispatch::Dispatcher::new(dir.clone(), "true".into(), false, None);
        Self { dir, s, d, config }
    }

    fn setup() -> CoordinatorSetup {
        let settings = CoordinatorSettings {
            agent: AgentChoice::of("claude"),
            models: vec![
                allowed("claude", "sonnet", "low"),
                allowed("claude", "sonnet", "medium"),
                allowed("codex", "gpt", ""),
            ],
            ..Default::default()
        };
        let installed = vec!["claude".into(), "codex".into()];
        let autonomy = AutonomySetup { mode: Autonomy::Automatic, author: "claude".into(), installed };
        CoordinatorSetup { settings, autonomy, draft_reviewer: None, day_cost_cents: 0, day_tokens: 0 }
    }

    /// The mode is on, and the first conversation exists. Its process does not work yet.
    fn on(name: &str) -> (Self, i64) {
        let mut b = Self::off(name);
        b.s.enable_coordinator(&Actor::Human, "api", Self::setup()).unwrap();
        b.tick();
        let chat = b.chat();
        (b, chat)
    }

    fn tick(&mut self) {
        let errors = self.d.tick(&mut self.s, &self.config).errors;
        assert!(errors.is_empty(), "{errors:?}");
    }

    fn chat(&self) -> i64 {
        self.s.coordinator_chat("api").unwrap().unwrap()
    }

    fn change(&mut self, change: impl FnOnce(&mut CoordinatorSettings)) {
        let mut settings = self.s.project("api").unwrap().coordinator;
        change(&mut settings);
        self.s.set_coordinator(&Actor::Human, "api", settings).unwrap();
    }

    fn db(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.dir.join("kartaro.db")).unwrap()
    }

    /// The events do not wait for the others anymore.
    fn age_events(&self) {
        self.db().execute("UPDATE coordinator_inbox SET created_at = created_at - 60", []).unwrap();
    }

    fn status(&self) -> kartaro_core::CoordinatorStatus {
        self.s.coordinator_status("api").unwrap().unwrap()
    }

    /// The wait after a failure or a usage limit is over.
    fn end_wait(&self) {
        self.db().execute("UPDATE coordinator_state SET resume_at = 1 WHERE resume_at IS NOT NULL", []).unwrap();
    }

    /// The seconds until the next try.
    fn retry_wait(&self) -> i64 {
        self.status().retry_at.expect("a wait") - now()
    }

    fn process(&self, id: i64) -> std::thread::JoinHandle<()> {
        let dir = self.dir.clone();
        std::thread::spawn(move || {
            let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
            // A copy of the lock can stay for a moment in a process that another test starts.
            dispatch::exec_talk(&mut s, &dir, id).unwrap();
        })
    }

    fn wait(&self, what: &str, ready: impl Fn(&Self) -> bool) {
        let start = Instant::now();
        while !ready(self) {
            assert!(start.elapsed() < Duration::from_secs(20), "no {what}: {}", self.context(self.chat()));
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Waits for the end of the turn number `turns` of all the conversations.
    fn turns(&self, turns: i64) {
        self.wait("turn", |b| {
            let count: i64 = b.db().query_row("SELECT COUNT(*) FROM talk_spend", [], |r| r.get(0)).unwrap();
            let idle = b.s.session(b.chat()).is_ok_and(|s| !s.running || s.turn == "idle");
            count >= turns && idle
        });
    }

    fn end(&mut self, id: i64, process: std::thread::JoinHandle<()>) {
        if self.s.session(id).unwrap().running {
            self.s.send_acp(id, AcpRequestKind::Close, "").unwrap();
        }
        process.join().unwrap();
    }

    fn prompts(&self) -> String {
        std::fs::read_to_string(self.dir.join("prompts")).unwrap_or_default()
    }

    fn context(&self, id: i64) -> String {
        std::fs::read_to_string(acp::events_path(&self.dir, id)).unwrap_or_default()
    }

    fn flag(&self, name: &str) {
        std::fs::write(self.dir.join(name), "").unwrap();
    }

    fn card(&mut self, actor: &Actor) -> Task {
        self.s.create_task(actor, "api", NewTask { title: "card".into(), ..Default::default() }).unwrap()
    }

    /// A card of an agent that waits for an answer.
    fn question(&mut self) -> Task {
        let task = self.card(&Actor::Human);
        let to = |status| TaskUpdate { status: Some(status), ..Default::default() };
        self.s.update_task(&agent(), &task.reference, to(Status::Doing)).unwrap();
        let ask = Question { question: "Which color?".into(), ..Default::default() };
        self.s.ask_human("claude", &task.reference, &[ask]).unwrap();
        self.s.task(&task.reference).unwrap()
    }

    /// A draft of the coordinator with the verdict of its reviewer.
    fn plan(&mut self, chat: i64, verdict: Option<Verdict>) -> Plan {
        let plan = self.s.start_chat_plan(&agent(), chat, "goal").unwrap().id;
        self.s.propose_plan(&agent(), plan, None, &[item("one"), item("two")]).unwrap();
        if let Some(verdict) = verdict {
            self.review(plan, verdict);
        }
        self.s.plan(plan).unwrap()
    }

    fn review(&mut self, plan: i64, verdict: Verdict) {
        self.tick();
        self.s.review_plan(&Actor::Agent("codex".into()), plan, verdict, "text", &[]).unwrap();
    }

    fn approve(&mut self, chat: i64, plan: &Plan) -> Result<Vec<Task>, Error> {
        self.s.coordinator_approve_plan(&agent(), chat, plan.id, plan.revision, "it is good")
    }

    /// The titles of the alerts of the cards and the plans that go to the human.
    fn alerts(&mut self) -> Vec<String> {
        let settings = AlertSettings { config: self.config.clone(), ..Default::default() };
        self.s.collect_alerts(&settings).unwrap();
        self.s.pending_alerts().unwrap().into_iter().map(|a| a.alert.title).collect()
    }
}

#[test]
fn the_mode_starts_with_all_that_it_needs() {
    let mut b = Bench::off("start");
    denied(b.s.enable_coordinator(&agent(), "api", Bench::setup()), "only the human");
    let on = CoordinatorSettings { on: true, ..Bench::setup().settings };
    denied(b.s.set_coordinator(&Actor::Human, "api", on), "confirm the changes");
    let much = CoordinatorSetup { day_tokens: -1, ..Bench::setup() };
    denied(b.s.enable_coordinator(&Actor::Human, "api", much), "tokens for a day");
    let mut other = Bench::setup();
    other.settings.agent = AgentChoice::of("other");
    denied(b.s.enable_coordinator(&Actor::Human, "api", other), "no ACP command");
    assert!(b.s.coordinator_status("api").unwrap().is_none());
    assert!(b.s.coordinator_missing("api").unwrap().is_empty());

    let setup = CoordinatorSetup { day_cost_cents: 500, ..Bench::setup() };
    b.s.enable_coordinator(&Actor::Human, "api", setup).unwrap();
    let wf = b.s.workflow("api").unwrap();
    assert!(wf.auto_approve && wf.draft_review && wf.concurrency == Concurrency::Worktree);
    assert_eq!((wf.draft_review_rounds, wf.day_cost_cents), (3, 500));
    assert!(b.s.coordinator_missing("api").unwrap().is_empty());
    assert!(b.s.coordinator_status("api").unwrap().unwrap().starting);
    b.tick();
    let chat = b.chat();
    assert!(b.s.is_coordinator(chat).unwrap() && b.s.session(chat).unwrap().running);
    // The human changes the workflow later.
    let wf = Workflow { draft_review: false, ..b.s.workflow("api").unwrap() };
    b.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    assert_eq!(b.s.coordinator_missing("api").unwrap(), ["the review of the plan drafts"]);

    // A project with no folder cannot have a coordinator.
    b.s.create_project("web", "Web").unwrap();
    denied(b.s.enable_coordinator(&Actor::Human, "web", Bench::setup()), "linked folder with git");
}

#[test]
fn only_the_conversation_in_use_decides_and_only_while_the_mode_is_on() {
    let (mut b, chat) = Bench::on("authority");
    let plan = b.plan(chat, Some(Verdict::Approve));
    denied(b.approve(chat + 100, &plan), "not the coordinator");
    b.change(|s| s.on = false);
    assert!(!b.s.is_coordinator(chat).unwrap() && b.s.is_coordinator_chat(chat).unwrap());
    denied(b.approve(chat, &plan), "the autonomous mode is off");
    let task = b.question();
    denied(b.s.coordinator_answer(&agent(), chat, &task.reference, &[], "x"), "is off");
}

#[test]
fn a_draft_needs_the_reviewer() {
    let (mut b, chat) = Bench::on("draft");
    let plan = b.plan(chat, None);
    denied(b.approve(chat, &plan), "review");
    b.review(plan.id, Verdict::Changes);
    // The planner sends a new revision, and the old number is not valid.
    b.tick();
    b.s.revise_draft(&agent(), plan.id, &[], &[], Some("new")).unwrap();
    let new = b.s.plan(plan.id).unwrap();
    b.review(plan.id, Verdict::Approve);
    assert!(new.revision > plan.revision);
    denied(b.approve(chat, &plan), "read it again");
    denied(b.s.coordinator_approve_plan(&agent(), chat, plan.id, new.revision, " "), "cannot be empty");
    let tasks = b.approve(chat, &new).unwrap();
    assert!(tasks.iter().all(|t| t.status == Status::Todo) && tasks.len() == 2);
    let log = b.s.coordinator_decisions("api", 10).unwrap();
    assert_eq!((log[0].action.as_str(), log[0].reason.as_str()), ("approve_plan", "it is good"));
    // The coordinator is the author in the history, never the human.
    let author: String = b
        .db()
        .query_row("SELECT actor_kind FROM task_changes WHERE task_id = ?1 LIMIT 1", [tasks[0].id], |r| r.get(0))
        .unwrap_or_else(|_| "agent".into());
    assert_eq!(author, "agent");
}

#[test]
fn a_new_revision_of_an_approved_draft_goes_to_the_reviewer_again() {
    let (mut b, chat) = Bench::on("revision");
    let plan = b.plan(chat, Some(Verdict::Approve));
    let send = |b: &mut Bench| {
        b.s.propose_plan(&agent(), plan.id, Some("new"), &[item("one"), item("two")]).unwrap();
        b.s.plan(plan.id).unwrap()
    };
    let new = send(&mut b);
    assert!(b.s.draft_review_running(plan.id).unwrap());
    denied(b.approve(chat, &new), "review");
    b.review(plan.id, Verdict::Approve);
    assert!(event(&mut b, "plan_ready").unwrap().contains(&format!("revision {}", new.revision)));
    // The reviewer asks for changes in all the rounds: a new revision waits for the human.
    send(&mut b);
    for round in 1..=3 {
        b.review(plan.id, Verdict::Changes);
        if round < 3 {
            b.tick();
            b.s.revise_draft(&agent(), plan.id, &[], &[], Some("new")).unwrap();
        }
    }
    let last = send(&mut b);
    assert!(!b.s.draft_review_running(plan.id).unwrap());
    denied(b.approve(chat, &last), "the human decides");
}

#[test]
fn the_mode_resumes_a_paused_project() {
    let mut b = Bench::off("resume-paused");
    b.s.set_paused(&Actor::Human, "api", true).unwrap();
    b.s.enable_coordinator(&Actor::Human, "api", Bench::setup()).unwrap();
    assert!(!b.s.project("api").unwrap().paused);
}

#[test]
fn the_options_select_who_approves_a_plan() {
    let (mut b, chat) = Bench::on("plans");
    b.change(|s| s.plans = PlanApproval::Human);
    let plan = b.plan(chat, Some(Verdict::Approve));
    denied(b.approve(chat, &plan), "the human decides the plans");
    b.change(|s| s.plans = PlanApproval::Alone);
    let wf = Workflow { auto_approve: false, ..b.s.workflow("api").unwrap() };
    b.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    denied(b.approve(chat, &plan), "the automatic approval");
    let wf = Workflow { auto_approve: true, ..b.s.workflow("api").unwrap() };
    b.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    b.approve(chat, &plan).unwrap();
    // A plan of the human stays with the human.
    let other = b.s.start_plan(&Actor::Human, "api", "goal", AgentChoice::of("claude")).unwrap().id;
    b.s.propose_plan(&agent(), other, None, &[item("a")]).unwrap();
    let other = b.s.plan(other).unwrap();
    denied(b.approve(chat, &other), "not a plan of this conversation");
}

#[test]
fn the_coordinator_uses_only_the_permitted_members() {
    let (mut b, chat) = Bench::on("members");
    let act = |b: &mut Bench, change: MemberChange, question| {
        b.s.coordinator_member(&agent(), chat, &change, "needed", question)
    };
    denied(act(&mut b, MemberChange::Create(draft("Ana", choice("claude", "", ""))), None), "name a model");
    denied(act(&mut b, MemberChange::Create(draft("Ana", choice("claude", "opus", "low"))), None), "permitted models");
    denied(
        act(&mut b, MemberChange::Create(draft("Ana", choice("claude", "sonnet", "high"))), None),
        "the effort high",
    );
    let mut reserve = draft("Ana", choice("codex", "gpt", ""));
    reserve.reserve = choice("claude", "opus", "low");
    denied(act(&mut b, MemberChange::Create(reserve), None), "permitted models");
    let mut profile = choice("claude", "sonnet", "low");
    profile.profile = "big".into();
    assert!(act(&mut b, MemberChange::Create(draft("Ana", profile)), None).is_err());
    let good = draft("Ana", choice("claude", "sonnet", "low"));
    let MemberOutcome::Done(ana) = act(&mut b, MemberChange::Create(good.clone()), None).unwrap() else { panic!() };
    act(&mut b, MemberChange::Edit(ana, MemberDraft { use_for: "tests".into(), ..good.clone() }), None).unwrap();

    // The human can have a member with another model. The coordinator cannot use it or archive it.
    let human = b.s.create_member(&Actor::Human, "api", draft("Eva", choice("claude", "opus", ""))).unwrap();
    denied(act(&mut b, MemberChange::Archive(human), None), "the human made Eva");
    let plan = b.s.start_chat_plan(&agent(), chat, "goal").unwrap().id;
    b.s.propose_plan(&agent(), plan, None, &[PlanItem { member: Some(human), ..item("a") }]).unwrap();
    b.review(plan, Verdict::Approve);
    let plan = b.s.plan(plan).unwrap();
    denied(b.approve(chat, &plan), "member Eva");
    let text = b.s.plan_instructions(&plan).unwrap();
    assert!(text.contains("- Ana: tests") && !text.contains("- Eva"), "{text}");
    b.change(|s| s.team = TeamPolicy::Full);
    act(&mut b, MemberChange::Archive(human), None).unwrap();
    // The approval removes an archived member.
    b.approve(chat, &plan).unwrap();

    b.change(|s| s.team = TeamPolicy::Suggest);
    let change = MemberChange::Archive(ana);
    let MemberOutcome::Asked(id) = act(&mut b, change.clone(), None).unwrap() else { panic!() };
    denied(act(&mut b, change.clone(), Some(id)), "did not confirm");
    let yes = Answer { selected: vec!["Confirm".into()], ..Default::default() };
    b.s.answer_question(id, &[yes]).unwrap();
    // The answer is only for the change that the human saw, and only one time.
    denied(act(&mut b, MemberChange::Edit(ana, good), Some(id)), "did not confirm");
    act(&mut b, change, Some(id)).unwrap();
    denied(act(&mut b, MemberChange::Archive(ana), Some(id)), "did not confirm");

    // A member of another project.
    b.s.create_project("web", "Web").unwrap();
    let other = b.s.create_member(&Actor::Human, "web", draft("Bia", choice("claude", "sonnet", "low"))).unwrap();
    denied(act(&mut b, MemberChange::Archive(other), None), "another project");
}

#[test]
fn the_coordinator_answers_a_card_and_starts_it_again() {
    let (mut b, chat) = Bench::on("cards");
    let task = b.question();
    b.change(|s| s.questions = QuestionPolicy::Human);
    let blue = [Answer { other: Some("blue".into()), ..Default::default() }];
    denied(b.s.coordinator_answer(&agent(), chat, &task.reference, &blue, "the goal says it"), "the human decides");
    b.change(|s| s.questions = QuestionPolicy::Known);
    let done = b.s.coordinator_answer(&agent(), chat, &task.reference, &blue, "the goal says it").unwrap();
    assert_ne!(done.status, Status::AwaitingHuman);
    let comments = b.s.task_detail(&task.reference).unwrap().comment_list;
    assert_eq!(comments.last().unwrap().author, "claude");

    // Two new starts, then the human.
    let card = b.card(&Actor::Human);
    let to = TaskUpdate { status: Some(Status::Todo), ..Default::default() };
    b.s.update_task(&Actor::Human, &card.reference, to.clone()).unwrap();
    let steer = |b: &mut Bench, steer, member| {
        b.s.coordinator_steer(&agent(), chat, &card.reference, steer, ("try the other way", member))
    };
    denied(steer(&mut b, Steer::Stop, None), "no run that works");
    let ana = b.s.create_member(&Actor::Human, "api", draft("Ana", choice("claude", "sonnet", "low"))).unwrap();
    let eva = b.s.create_member(&Actor::Human, "api", draft("Eva", choice("claude", "opus", ""))).unwrap();
    denied(steer(&mut b, Steer::Retry, Some(eva)), "member Eva");
    let changed = steer(&mut b, Steer::Retry, Some(ana)).unwrap();
    assert_eq!(changed.agent.unwrap().member, Some(ana));
    steer(&mut b, Steer::Fresh, None).unwrap();
    denied(steer(&mut b, Steer::Retry, None), "the human decides now");
    // A move of the human gives new starts.
    let back = TaskUpdate { status: Some(Status::Backlog), ..Default::default() };
    b.s.update_task(&Actor::Human, &card.reference, back).unwrap();
    b.s.update_task(&Actor::Human, &card.reference, to).unwrap();
    steer(&mut b, Steer::Retry, None).unwrap();

    let human = NewTask { title: "human".into(), human: true, ..Default::default() };
    let human = b.s.create_task(&Actor::Human, "api", human).unwrap();
    let result = b.s.coordinator_steer(&agent(), chat, &human.reference, Steer::Retry, ("x", None));
    denied(result, "for humans only");
    b.s.create_project("web", "Web").unwrap();
    let web = b.s.create_task(&Actor::Human, "web", NewTask { title: "w".into(), ..Default::default() }).unwrap();
    let result = b.s.coordinator_steer(&agent(), chat, &web.reference, Steer::Retry, ("x", None));
    denied(result, "another project");
}

#[test]
fn a_running_card_stops() {
    let (mut b, chat) = Bench::on("stop");
    let card = b.card(&Actor::Human);
    let to = TaskUpdate { status: Some(Status::Todo), ..Default::default() };
    b.s.update_task(&Actor::Human, &card.reference, to).unwrap();
    b.tick();
    assert!(b.s.active_runs().unwrap().iter().any(|r| r.task_id == card.id));
    let steer =
        |b: &mut Bench, steer| b.s.coordinator_steer(&agent(), chat, &card.reference, steer, ("wrong way", None));
    denied(steer(&mut b, Steer::Retry), "stop it first");
    steer(&mut b, Steer::Stop).unwrap();
    assert!(b.s.active_runs().unwrap().iter().all(|r| r.task_id != card.id));
    steer(&mut b, Steer::Retry).unwrap();
    assert!(b.s.runs(card.id).unwrap().iter().any(|r| r.state.active()));
}

fn held(b: &Bench, table: &str, id: i64) -> bool {
    b.db().query_row(&format!("SELECT hold_merge FROM {table} WHERE id = ?1"), [id], |r| r.get(0)).unwrap()
}

#[test]
fn the_merge_into_the_base_waits_for_the_human() {
    let (mut b, chat) = Bench::on("merge");
    let loose = b.card(&agent());
    let of_human = b.card(&Actor::Human);
    let plan = b.plan(chat, Some(Verdict::Approve));
    b.approve(chat, &plan).unwrap();
    // The value stays when the mode goes off.
    b.change(|s| s.on = false);
    assert!(held(&b, "tasks", loose.id) && !held(&b, "tasks", of_human.id) && held(&b, "plans", plan.id));

    let mut setup = Bench::setup();
    setup.settings.auto_merge = true;
    b.s.enable_coordinator(&Actor::Human, "api", setup).unwrap();
    let free = b.card(&agent());
    assert!(!held(&b, "tasks", free.id));
}

#[test]
fn the_reviewer_decides_the_proposals_of_the_coordinator() {
    let (mut b, chat) = Bench::on("change");
    let plan = b.plan(chat, Some(Verdict::Approve));
    b.approve(chat, &plan).unwrap();
    let new = |title: &str| {
        let card: PlanChangeCard =
            serde_json::from_value(json!({"title": title, "description": "", "steps": [], "tags": [], "waits_on": []}))
                .unwrap();
        [PlanChangeOp::Create { card }]
    };
    let propose = |b: &mut Bench, title: &str| {
        b.s.propose_plan_change(&agent(), plan.id, None, "needed", &new(title)).unwrap().revision
    };
    let revision = propose(&mut b, "three");
    let decide =
        |b: &mut Bench, revision| b.s.coordinator_decide_change(&agent(), chat, (plan.id, revision), true, "good");
    denied(decide(&mut b, revision), "a reviewer decides");
    b.review(plan.id, Verdict::Changes);
    let change = b.s.plan_change(plan.id).unwrap().unwrap();
    assert_eq!(change.state, PlanChangeState::Refused);
    // The coordinator gets the answer one time.
    let process = b.process(chat);
    b.turns(1);
    for _ in 0..2 {
        b.tick();
        b.age_events();
    }
    b.tick();
    b.turns(2);
    b.tick();
    b.end(chat, process);
    let text = format!("proposal for plan {}, revision {revision}, is refused", plan.id);
    assert_eq!(b.prompts().matches(&text).count(), 1, "{}", b.prompts());
    let count = |b: &Bench| b.s.list_tasks(None, "", None).unwrap().len();
    let before = count(&b);
    propose(&mut b, "three");
    b.review(plan.id, Verdict::Approve);
    assert_eq!(count(&b), before + 1);

    // After three refused proposals, the next one waits for the human.
    for _ in 0..3 {
        propose(&mut b, "four");
        b.review(plan.id, Verdict::Changes);
    }
    let revision = propose(&mut b, "four");
    assert!(!b.s.draft_review_running(plan.id).unwrap());
    b.s.refuse_plan_change(&Actor::Human, plan.id, revision, "no").unwrap();

    b.change(|s| s.changes = ChangeApproval::Human);
    let revision = propose(&mut b, "five");
    denied(decide(&mut b, revision), "the human decides");
    b.change(|s| s.changes = ChangeApproval::All);
    decide(&mut b, revision).unwrap();
    assert_eq!(count(&b), before + 2);
}

#[test]
fn the_notes_have_an_owner_and_a_limit() {
    let (mut b, chat) = Bench::on("notes");
    let add = |text: &str| CoordinatorNoteChange::Add(text.into());
    b.s.change_coordinator_notes(&agent(), "api", Some(chat), &add("goal: colors")).unwrap();
    denied(b.s.change_coordinator_notes(&agent(), "api", None, &add("x")), "only the coordinator");
    assert!(b.s.change_coordinator_notes(&agent(), "api", Some(chat), &add(&"x".repeat(1001))).is_err());
    let note = b.s.coordinator_notes("api").unwrap().remove(0);
    let edit = CoordinatorNoteChange::Edit(note.id, "goal: shapes".into());
    b.s.change_coordinator_notes(&Actor::Human, "api", None, &edit).unwrap();
    let note = b.s.coordinator_notes("api").unwrap().remove(0);
    assert_eq!((note.body.as_str(), note.author.as_str()), ("goal: shapes", "human"));
    b.s.change_coordinator_notes(&Actor::Human, "api", None, &CoordinatorNoteChange::Delete(note.id)).unwrap();
    denied(b.s.change_coordinator_notes(&Actor::Human, "api", None, &edit), "no note");

    assert!(b.s.coordinator_project_note(&agent(), chat, "use tabs").unwrap());
    b.change(|s| s.write_memory = false);
    assert!(!b.s.coordinator_project_note(&agent(), chat, "use spaces").unwrap());
    assert_eq!(b.s.memory("api").unwrap().len(), 1);
    assert_eq!(b.s.pending_notes().unwrap().len(), 1);
}

#[test]
fn an_event_wakes_the_coordinator_one_time_and_then_goes_to_the_human() {
    let (mut b, chat) = Bench::on("wake");
    let process = b.process(chat);
    b.turns(1);
    assert!(b.alerts().is_empty());
    let task = b.question();
    b.question();
    assert!(b.s.held_events().unwrap().cards.contains(&task.id));
    b.tick();
    assert!(b.alerts().is_empty(), "the coordinator works on it");
    assert!(!b.prompts().contains("Which color?"), "the events wait for the others");
    b.age_events();
    b.tick();
    b.turns(2);
    let prompts = b.prompts();
    assert_eq!(prompts.lines().count(), 2, "one message for the two events");
    assert!(prompts.contains("<data>\\nWhich color?\\n</data>") && prompts.contains("[Kartaro] The board needs you"));

    // The turn ended and the question is still open.
    assert!(!b.s.held_events().unwrap().cards.contains(&task.id));
    let title = format!("{} asks you", task.reference);
    assert_eq!(b.alerts().iter().filter(|t| **t == title).count(), 1);
    b.tick();
    b.age_events();
    b.tick();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(b.prompts().lines().count(), 2, "an event wakes one time");
    b.end(chat, process);
}

#[test]
fn an_ended_conversation_starts_again_with_the_event() {
    let (mut b, chat) = Bench::on("resume");
    let process = b.process(chat);
    b.turns(1);
    b.end(chat, process);
    denied(b.s.delete_chat(&Actor::Human, chat), "the coordinator uses this conversation");
    b.question();
    b.tick();
    b.age_events();
    let start = Instant::now();
    while !b.s.session(chat).unwrap().running {
        assert!(start.elapsed() < Duration::from_secs(10));
        b.tick();
    }
    let process = b.process(chat);
    b.turns(2);
    assert!(b.prompts().contains("Which color?"));
    assert!(b.s.held_events().unwrap().cards.is_empty());
    b.end(chat, process);
}

#[test]
fn a_paused_project_and_a_spent_budget_wake_nothing() {
    let (mut b, chat) = Bench::on("pause");
    let process = b.process(chat);
    b.turns(1);
    b.s.set_paused(&Actor::Human, "api", true).unwrap();
    let task = b.question();
    b.tick();
    // The human gets the question at once.
    assert!(!b.s.held_events().unwrap().cards.contains(&task.id));
    b.s.set_paused(&Actor::Human, "api", false).unwrap();
    assert!(b.s.held_events().unwrap().cards.contains(&task.id));

    // A turn of today counts, also in a conversation of an older day.
    let db = b.db();
    db.execute("UPDATE agent_sessions SET created_at = created_at - 200000", []).unwrap();
    let wf = Workflow { day_cost_cents: 100, ..b.s.workflow("api").unwrap() };
    b.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    assert!(b.s.over_day_budget().unwrap().is_empty());
    db.execute("UPDATE talk_spend SET cost = 2.0", []).unwrap();
    assert!(b.s.over_day_budget().unwrap()["api"].contains("day budget"));
    let over = |b: &Bench| b.s.coordinator_status("api").unwrap().unwrap().over_budget;
    assert!(over(&b).unwrap().contains("day budget"));
    assert!(b.s.held_events().unwrap().cards.is_empty());
    // The conversation of today has its turns, and its total does not count again.
    db.execute("UPDATE talk_spend SET cost = 0.6", []).unwrap();
    db.execute("UPDATE agent_sessions SET created_at = created_at + 200000, cost = 0.6", []).unwrap();
    assert!(b.s.over_day_budget().unwrap().is_empty());
    assert_eq!(over(&b), None);
    b.end(chat, process);
}

#[test]
fn a_full_conversation_writes_its_notes_and_a_new_one_continues() {
    let (mut b, old) = Bench::on("full");
    let process = b.process(old);
    b.turns(1);
    b.s.send_acp(old, AcpRequestKind::Message, "make the colors").unwrap();
    b.turns(2);
    let note = CoordinatorNoteChange::Add("goal: the colors".into());
    b.s.change_coordinator_notes(&agent(), "api", Some(old), &note).unwrap();
    let plan = b.plan(old, None);
    b.flag("full");
    b.s.send_acp(old, AcpRequestKind::Message, "and the shapes").unwrap();
    b.turns(3);
    b.tick();
    b.turns(4);
    assert!(b.prompts().contains("almost full"));
    std::fs::remove_file(b.dir.join("full")).unwrap();
    // The old conversation closes, then the new one starts.
    let start = Instant::now();
    while b.chat() == old {
        assert!(start.elapsed() < Duration::from_secs(10));
        b.tick();
        std::thread::sleep(Duration::from_millis(50));
    }
    process.join().unwrap();
    let new = b.chat();
    assert_eq!(b.s.plan(plan.id).unwrap().chat, Some(new));
    denied(b.s.coordinator_project_note(&agent(), old, "x"), "not the coordinator");
    let process = b.process(new);
    b.turns(5);
    let context = b.context(new);
    for text in ["goal: the colors", "make the colors", "and the shapes", &format!("plan {} (ready)", plan.id)] {
        assert!(context.contains(text), "{text}: {context}");
    }
    assert!(!context.contains("almost full"));
    b.end(new, process);
}

#[test]
fn an_open_conversation_gets_the_changed_options_one_time() {
    let (mut b, chat) = Bench::on("options-news");
    let process = b.process(chat);
    b.turns(1);
    let news = |b: &Bench| b.context(chat).matches("the options of the project now").count();
    let send = |b: &mut Bench, turns| {
        b.s.send_acp(chat, AcpRequestKind::Message, "go on").unwrap();
        b.turns(turns);
    };
    // The first text has the options.
    send(&mut b, 2);
    assert_eq!(news(&b), 0);
    b.change(|s| s.auto_merge = true);
    send(&mut b, 3);
    assert_eq!(news(&b), 1);
    assert!(b.prompts().contains("merges into the base branch by itself"));
    send(&mut b, 4);
    assert_eq!(news(&b), 1);
    // A change that goes back is not news.
    b.change(|s| s.auto_merge = false);
    b.change(|s| s.auto_merge = true);
    send(&mut b, 5);
    assert_eq!(news(&b), 1);
    b.end(chat, process);
}

#[test]
fn a_first_turn_above_the_limit_starts_no_new_conversation() {
    let (mut b, chat) = Bench::on("small");
    b.flag("full");
    let process = b.process(chat);
    b.turns(1);
    b.tick();
    // The instructions fill the context: a new conversation would be full too, with no end.
    let step: String = b.db().query_row("SELECT step FROM coordinator_state", [], |r| r.get(0)).unwrap();
    assert_eq!((step.as_str(), b.chat()), ("", chat));
    assert!(!b.prompts().contains("almost full"));
    b.s.send_acp(chat, AcpRequestKind::Message, "make the colors").unwrap();
    b.turns(2);
    b.tick();
    b.turns(3);
    assert!(b.prompts().contains("almost full"));
    b.end(chat, process);
}

#[test]
fn four_failures_stop_the_coordinator_and_the_human_starts_it_again() {
    let (mut b, first) = Bench::on("fail");
    b.flag("fail");
    b.alerts();
    let mut chat = first;
    for (turn, wait) in [(1, 30), (2, 120), (3, 600)] {
        let process = b.process(chat);
        b.turns(turn);
        assert!((wait - 5..=wait).contains(&b.retry_wait()), "{}", b.retry_wait());
        b.tick();
        assert_eq!(b.chat(), chat, "nothing starts before the end of the wait");
        assert!(!b.status().starting && !b.status().stopped);
        b.end_wait();
        chat = successor(&mut b, chat);
        process.join().unwrap();
    }
    let process = b.process(chat);
    b.turns(4);
    b.tick();
    assert_eq!(b.chat(), chat);
    b.end(chat, process);
    assert!(b.status().stopped);
    let task = b.question();
    assert!(!b.s.held_events().unwrap().cards.contains(&task.id));
    let title = "The coordinator of api stopped".to_string();
    assert!(b.alerts().contains(&title));
    assert_eq!(b.status().pending.len(), 1);
    denied(b.s.renew_coordinator(&agent(), "api"), "only the human");
    b.s.renew_coordinator(&Actor::Human, "api").unwrap();
    b.tick();
    let new = b.chat();
    assert!(new != chat && !b.status().stopped);
    // The new conversation has the event that came while the coordinator was stopped.
    std::fs::remove_file(b.dir.join("fail")).unwrap();
    assert!(b.status().pending.is_empty());
    let process = b.process(new);
    b.turns(5);
    assert!(b.context(new).contains("Which color?"));
    b.end(new, process);
}

#[test]
fn a_kept_conversation_gets_the_event_again_after_a_failure() {
    let (mut b, chat) = Bench::on("keep");
    b.change(|s| s.keep_conversation = true);
    let process = b.process(chat);
    b.turns(1);
    let task = b.question();
    b.tick();
    b.age_events();
    b.flag("fail");
    b.tick();
    b.turns(2);
    assert!((25..=30).contains(&b.retry_wait()));
    assert_eq!(b.status().pending.len(), 1);
    // The wait is short, so the human gets no notification yet.
    assert!(b.s.held_events().unwrap().cards.contains(&task.id));
    b.tick();
    assert_eq!(b.prompts().matches("Which color?").count(), 1);

    for (turn, wait) in [(3, 120), (4, 600)] {
        b.end_wait();
        b.tick();
        b.turns(turn);
        assert!((wait - 5..=wait).contains(&b.retry_wait()));
    }
    b.end_wait();
    b.tick();
    b.turns(5);
    assert!(b.status().stopped);
    assert!(!b.s.held_events().unwrap().cards.contains(&task.id));

    std::fs::remove_file(b.dir.join("fail")).unwrap();
    denied(b.s.retry_coordinator(&agent(), "api"), "only the human");
    b.s.retry_coordinator(&Actor::Human, "api").unwrap();
    b.tick();
    b.turns(6);
    assert_eq!(b.chat(), chat);
    assert_eq!(b.prompts().matches("Which color?").count(), 5);
    assert!(b.prompts().contains("Continue the work"));
    assert!(!b.status().stopped && b.status().pending.is_empty());
    denied(b.s.retry_coordinator(&Actor::Human, "api"), "did not fail");
    b.end(chat, process);
}

#[test]
fn a_kept_conversation_starts_again_after_its_process_dies() {
    let (mut b, chat) = Bench::on("keep-die");
    b.change(|s| s.keep_conversation = true);
    let process = b.process(chat);
    b.turns(1);
    b.question();
    b.tick();
    b.age_events();
    b.flag("die");
    b.tick();
    process.join().unwrap();
    std::fs::remove_file(b.dir.join("die")).unwrap();
    // The end of the process is one failure.
    b.tick();
    assert!((25..=30).contains(&b.retry_wait()));
    // The agent is not installed: this try is the second failure, and it waits too.
    let config = b.config.clone();
    b.config.agent_commands.get_mut("claude").unwrap().acp = "kartaro-no-such-agent".into();
    b.end_wait();
    let _ = b.d.tick(&mut b.s, &b.config);
    if b.status().retry_at.is_none() {
        // The process starts and finds no agent.
        b.process(chat).join().unwrap();
    }
    assert!((115..=120).contains(&b.retry_wait()));
    b.config = config;
    b.end_wait();
    b.tick();
    assert_eq!(b.chat(), chat);
    assert!(b.status().pending.is_empty());
    let process = b.process(chat);
    b.turns(2);
    assert!(b.prompts().contains("Which color?"));
    assert!(b.status().retry_at.is_none());
    b.end(chat, process);
}

#[test]
fn a_kept_conversation_ignores_the_reserve_and_a_full_context() {
    let mut b = Bench::off("keep-limit");
    let mut setup = Bench::setup();
    setup.settings.agent = AgentChoice::of("gemini");
    setup.settings.reserve = choice("claude", "sonnet", "low");
    setup.settings.keep_conversation = true;
    b.s.enable_coordinator(&Actor::Human, "api", setup).unwrap();
    b.tick();
    let chat = b.chat();
    let process = b.process(chat);
    b.turns(1);
    b.flag("full");
    b.s.send_acp(chat, AcpRequestKind::Message, "one").unwrap();
    b.turns(2);
    b.tick();
    assert!(!b.prompts().contains("Update your notes now"));

    b.flag("quota");
    b.s.send_acp(chat, AcpRequestKind::Message, "two").unwrap();
    b.turns(3);
    let status = b.status();
    assert!(status.resume_at.is_some() && status.retry_at.is_none() && !status.starting);
    let task = b.question();
    assert!(!b.s.held_events().unwrap().cards.contains(&task.id));
    b.tick();
    std::fs::remove_file(b.dir.join("quota")).unwrap();
    b.end_wait();
    b.tick();
    b.turns(4);
    assert_eq!(b.chat(), chat);
    assert!(b.prompts().contains("Which color?"));
    b.end(chat, process);
}

#[test]
fn a_message_that_works_during_the_wait_keeps_the_conversation() {
    let (mut b, chat) = Bench::on("wait");
    let process = b.process(chat);
    b.turns(1);
    b.flag("fail");
    b.s.send_acp(chat, AcpRequestKind::Message, "one").unwrap();
    b.turns(2);
    assert!(b.status().retry_at.is_some());
    std::fs::remove_file(b.dir.join("fail")).unwrap();
    b.s.send_acp(chat, AcpRequestKind::Message, "two").unwrap();
    b.turns(3);
    assert!(b.status().retry_at.is_none());
    b.tick();
    assert_eq!(b.chat(), chat);
    assert!(!b.status().starting);
    b.end(chat, process);
}

#[test]
fn a_dead_process_gives_its_events_to_the_new_conversation() {
    let (mut b, first) = Bench::on("die");
    let process = b.process(first);
    b.turns(1);
    b.question();
    b.tick();
    b.age_events();
    b.flag("die");
    b.tick();
    process.join().unwrap();
    std::fs::remove_file(b.dir.join("die")).unwrap();
    b.tick();
    assert_eq!(b.chat(), first);
    b.end_wait();
    b.tick();
    let new = b.chat();
    assert_ne!(new, first);
    let process = b.process(new);
    b.turns(2);
    assert!(b.context(new).contains("Which color?"));
    // The new conversation had the event in its first turn.
    assert!(b.s.held_events().unwrap().cards.is_empty());
    b.end(new, process);
}

#[test]
fn the_button_asks_an_open_conversation_for_its_notes() {
    let (mut b, chat) = Bench::on("button");
    let process = b.process(chat);
    b.turns(1);
    b.s.renew_coordinator(&Actor::Human, "api").unwrap();
    b.tick();
    b.turns(2);
    assert!(b.prompts().contains("Update your notes now"));
    let start = Instant::now();
    while b.chat() == chat {
        assert!(start.elapsed() < Duration::from_secs(10));
        b.tick();
        std::thread::sleep(Duration::from_millis(50));
    }
    process.join().unwrap();
    b.change(|s| s.on = false);
    denied(b.s.renew_coordinator(&Actor::Human, "api"), "is off");
}

#[test]
fn a_conversation_that_cannot_start_is_a_failure() {
    let mut b = Bench::off("model");
    let mut setup = Bench::setup();
    // The agent does not have this model.
    setup.settings.agent = choice("claude", "opus", "");
    b.s.enable_coordinator(&Actor::Human, "api", setup).unwrap();
    for _ in 0..4 {
        b.tick();
        let chat = b.chat();
        b.process(chat).join().unwrap();
        b.end_wait();
    }
    b.tick();
    assert!(b.s.coordinator_status("api").unwrap().unwrap().stopped);
    assert!(b.prompts().is_empty());
}

/// Runs the dispatcher until the conversation `old` has a successor.
fn successor(b: &mut Bench, old: i64) -> i64 {
    let start = Instant::now();
    while b.chat() == old {
        assert!(start.elapsed() < Duration::from_secs(10), "no new conversation");
        b.tick();
        std::thread::sleep(Duration::from_millis(50));
    }
    b.chat()
}

#[test]
fn at_a_usage_limit_the_reserve_continues_and_then_the_coordinator_waits() {
    let mut b = Bench::off("reserve");
    let mut setup = Bench::setup();
    setup.settings.agent = AgentChoice::of("gemini");
    setup.settings.models.push(allowed("gemini", "flash", ""));
    // The shell agent offers no model, so the reserve has only the CLI name in the saved options.
    b.s.enable_coordinator(&Actor::Human, "api", setup).unwrap();
    b.db()
        .execute(
            "UPDATE projects SET coordinator = json_set(coordinator, '$.reserve', json('{\"agent\":\"gemini\"}'))",
            [],
        )
        .unwrap();
    b.tick();
    let first = b.chat();
    b.flag("quota");
    let process = b.process(first);
    b.turns(1);
    let second = successor(&mut b, first);
    process.join().unwrap();
    assert!(b.s.coordinator_status("api").unwrap().unwrap().resume_at.is_none());

    // The reserve is at its limit too: the coordinator waits, and the human gets the events.
    let process = b.process(second);
    b.turns(2);
    let status = b.s.coordinator_status("api").unwrap().unwrap();
    let wait = status.resume_at.unwrap() - now();
    assert!((7_000..7_400).contains(&wait), "{wait}");
    let task = b.question();
    assert!(!b.s.held_events().unwrap().cards.contains(&task.id));
    b.tick();
    assert_eq!(b.chat(), second);

    // After the reset, a new conversation of the main agent gets the event.
    std::fs::remove_file(b.dir.join("quota")).unwrap();
    b.db().execute("UPDATE coordinator_state SET resume_at = 1", []).unwrap();
    let third = successor(&mut b, second);
    process.join().unwrap();
    let process = b.process(third);
    b.turns(3);
    assert!(b.context(third).contains("Which color?"));
    assert!(b.s.coordinator_status("api").unwrap().unwrap().resume_at.is_none());
    b.end(third, process);
}

/// The keys and the texts of the events that wait for the coordinator.
fn events(b: &mut Bench) -> Vec<(String, String)> {
    b.tick();
    let db = b.db();
    let mut stmt = db.prepare("SELECT key, body FROM coordinator_inbox ORDER BY key").unwrap();
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    rows.map(Result::unwrap).collect()
}

fn event(b: &mut Bench, kind: &str) -> Option<String> {
    events(b).into_iter().find(|(key, _)| key.starts_with(&format!("{kind}:"))).map(|(_, text)| text)
}

#[test]
fn a_plan_wakes_the_coordinator_when_it_can_decide() {
    let (mut b, chat) = Bench::on("plan-events");
    let plan = b.plan(chat, Some(Verdict::Approve));
    assert!(event(&mut b, "plan_ready").unwrap().contains("The reviewer approved it."));
    let held = b.s.held_events().unwrap();
    assert!(held.plan(plan.id) && !held.plan(plan.id + 1));
    assert!(!b.alerts().iter().any(|t| t.to_lowercase().contains("plan")), "the coordinator has the draft");
    // The human decides the plans: the event goes away, and the human gets the alert.
    b.change(|s| s.plans = PlanApproval::Human);
    assert_eq!(event(&mut b, "plan_ready"), None);
    assert!(!b.s.held_events().unwrap().plan(plan.id));
    assert!(b.alerts().iter().any(|t| t.to_lowercase().contains("plan")));
    b.change(|s| s.plans = PlanApproval::Reviewed);
    let tasks = b.approve(chat, &plan).unwrap();

    // The proposal of another agent, from its card.
    let doing = TaskUpdate { status: Some(Status::Doing), ..Default::default() };
    b.s.update_task(&agent(), &tasks[0].reference, doing).unwrap();
    let card =
        serde_json::from_value(json!({"title": "three", "description": "", "steps": [], "tags": [], "waits_on": []}))
            .unwrap();
    let ops = [PlanChangeOp::Create { card }];
    let source = Some(tasks[0].reference.as_str());
    let change = b.s.propose_plan_change(&agent(), plan.id, source, "a card is missing", &ops).unwrap();
    let text = event(&mut b, "plan_change").unwrap();
    assert!(text.contains(&format!("revision {}", change.revision)) && text.contains("a card is missing"), "{text}");
    assert!(b.s.held_events().unwrap().plan_change(plan.id, change.revision));
    b.change(|s| s.changes = ChangeApproval::Human);
    assert_eq!(event(&mut b, "plan_change"), None);
    b.change(|s| s.changes = ChangeApproval::Others);
    b.s.coordinator_decide_change(&agent(), chat, (plan.id, change.revision), false, "not now").unwrap();
    assert_eq!(event(&mut b, "plan_change"), None);

    // All the cards are done.
    b.db().execute("UPDATE runs SET state = 'cancelled', ended_at = 1", []).unwrap();
    for task in &tasks {
        let done = TaskUpdate { status: Some(Status::Done), ..Default::default() };
        b.s.update_task(&Actor::Human, &task.reference, done).unwrap();
    }
    // The plan is not complete before its final review.
    let review = b.card(&Actor::Human).id;
    b.db()
        .execute("UPDATE tasks SET plan_id = ?1, plan_review = 1, status = 'review' WHERE id = ?2", [plan.id, review])
        .unwrap();
    assert_eq!(event(&mut b, "plan_done"), None);
    b.db().execute("UPDATE tasks SET status = 'done' WHERE id = ?1", [review]).unwrap();
    let text = event(&mut b, "plan_done").unwrap();
    assert!(text.contains("All the 2 cards") && text.contains("The human merges it"), "{text}");
}

#[test]
fn a_plan_of_an_old_conversation_goes_to_the_coordinator_in_use() {
    let (mut b, old) = Bench::on("old-plan");
    let process = b.process(old);
    b.turns(1);
    b.end(old, process);
    b.s.renew_coordinator(&Actor::Human, "api").unwrap();
    let new = successor(&mut b, old);
    // The human continues the old conversation.
    let open = "UPDATE agent_sessions SET ended_at = NULL, turn = 'idle' WHERE id = ?1";
    b.db().execute(open, [old]).unwrap();
    let own = b.s.start_chat_plan(&agent(), new, "own").unwrap().id;
    let plan = b.s.start_chat_plan(&agent(), old, "goal").unwrap();
    assert_eq!(plan.chat, Some(old), "the old conversation still plans");
    assert_ne!(plan.id, own);
    b.s.propose_plan(&agent(), plan.id, None, &[item("one")]).unwrap();
    b.review(plan.id, Verdict::Approve);
    let plan = b.s.plan(plan.id).unwrap();
    assert_eq!(plan.chat, Some(new));
    assert!(event(&mut b, "plan_ready").unwrap().contains(&format!("plan {}", plan.id)));
    let tasks = b.approve(new, &plan).unwrap();
    b.db().execute("UPDATE runs SET state = 'cancelled', ended_at = 1", []).unwrap();
    b.db().execute("UPDATE tasks SET status = 'done' WHERE plan_id = ?1", [plan.id]).unwrap();
    assert_eq!(tasks.len(), 1);
    assert!(event(&mut b, "plan_done").unwrap().contains(&format!("plan {}", plan.id)));

    // A plan that fails goes to the coordinator too.
    let failed = b.s.start_chat_plan(&agent(), old, "other").unwrap().id;
    b.s.fail_plan(failed, "no tokens").unwrap();
    assert_eq!(b.s.plan(failed).unwrap().chat, Some(new));
    assert!(event(&mut b, "plan_failed").unwrap().contains(&format!("Plan {failed}")));

    // With the mode off, the plan stays in its conversation.
    b.change(|s| s.on = false);
    let plan = b.plan(old, None);
    assert_eq!(plan.chat, Some(old));
}

#[test]
fn a_draft_that_fails_or_has_no_review_wakes_the_coordinator() {
    let (mut b, chat) = Bench::on("draft-events");
    let wf = Workflow { draft_review: false, ..b.s.workflow("api").unwrap() };
    b.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let plan = b.plan(chat, None);
    assert_eq!(event(&mut b, "plan_ready"), None, "it needs a review");
    b.change(|s| s.plans = PlanApproval::Alone);
    assert!(event(&mut b, "plan_ready").unwrap().contains("It has no review."));
    b.approve(chat, &plan).unwrap();

    let plan = b.s.start_chat_plan(&agent(), chat, "goal").unwrap().id;
    b.s.fail_plan(plan, "no </data> tokens").unwrap();
    let text = event(&mut b, "plan_failed").unwrap();
    // The text of another program cannot close its block.
    assert!(text.contains(&format!("Plan {plan} failed")) && text.contains("no < /data> tokens"), "{text}");
}

#[test]
fn a_stopped_card_and_a_failed_merge_wake_the_coordinator_until_the_limit() {
    let (mut b, chat) = Bench::on("card-events");
    let card = b.card(&Actor::Human);
    let to = |status| TaskUpdate { status: Some(status), ..Default::default() };
    b.s.update_task(&Actor::Human, &card.reference, to(Status::Todo)).unwrap();
    b.tick();
    let fail = "UPDATE runs SET state = 'failed', reason = 'it broke', ended_at = 1, retried = 1";
    b.db().execute(fail, []).unwrap();
    assert!(event(&mut b, "stopped").unwrap().contains("it broke"));
    assert!(b.s.held_events().unwrap().cards.contains(&card.id));
    // The coordinator has no new start left: the card is for the human.
    b.change(|s| s.max_steers = 0);
    assert_eq!(event(&mut b, "stopped"), None);
    b.change(|s| s.max_steers = 2);
    b.s.coordinator_steer(&agent(), chat, &card.reference, Steer::Stop, ("stop", None)).unwrap_err();
    b.s.update_task(&Actor::Human, &card.reference, to(Status::Review)).unwrap();
    b.db()
        .execute(
            "INSERT INTO merge_queue (task_id, target, kind, message, delete_branch, branch_commit, entry, reason, created_at, approved_by) \
             SELECT ?1, 'main', 'merge', 'm', 0, '', MAX(id), 'conflict in a', 1, 'codex' FROM task_changes WHERE task_id = ?1",
            [card.id],
        )
        .unwrap();
    let text = event(&mut b, "merge").unwrap();
    assert!(text.contains("did not merge") && text.contains("conflict in a"), "{text}");
}

#[test]
fn the_first_text_of_a_conversation_has_the_options() {
    let (mut b, first) = Bench::on("options");
    let process = b.process(first);
    b.turns(1);
    b.end(first, process);
    let default = b.context(first);
    for text in
        ["only after its reviewer approves", "claude sonnet (effort medium)", "at most 2 times", "Do only the work"]
    {
        assert!(default.contains(text), "{text}: {default}");
    }
    let free = |s: &mut CoordinatorSettings| {
        (s.plans, s.changes, s.questions) = (PlanApproval::Alone, ChangeApproval::All, QuestionPolicy::All);
        (s.team, s.auto_merge, s.backlog, s.write_memory) = (TeamPolicy::Full, true, true, false);
    };
    let human = |s: &mut CoordinatorSettings| {
        (s.plans, s.changes, s.questions) = (PlanApproval::Human, ChangeApproval::Human, QuestionPolicy::Human);
        (s.team, s.max_steers) = (TeamPolicy::Suggest, 0);
    };
    let mut old = first;
    let mut start = |b: &mut Bench, turn| {
        b.s.renew_coordinator(&Actor::Human, "api").unwrap();
        old = successor(b, old);
        let process = b.process(old);
        b.turns(turn);
        b.end(old, process);
        b.context(old)
    };
    b.change(free);
    let text = start(&mut b, 2);
    for line in [
        "No reviewer needs",
        "all the change proposals",
        "archive the members",
        "merges into the base branch by itself",
        "start cards of the Backlog",
    ] {
        assert!(text.contains(line), "{line}: {text}");
    }
    b.change(human);
    let text = start(&mut b, 3);
    for line in [
        "The human approves the plans",
        "The human decides the change",
        "The human answers",
        "You suggest a change",
        "The human starts the cards",
    ] {
        assert!(text.contains(line), "{line}: {text}");
    }
}
