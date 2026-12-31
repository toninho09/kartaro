//! The presets of a project and the automatic approval (P-84), with real git repositories.

// Clippy allows `unwrap` in a test, but not in the helper functions of this file.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::process::Command;

use kartaro_core::config::{AgentCommands, Config, RunMode};
use kartaro_core::*;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn commit(dir: &Path, file: &str, text: &str) -> String {
    std::fs::write(dir.join(file), text).unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", file]);
    git(dir, &["rev-parse", "HEAD"])
}

fn setup(mode: Autonomy) -> AutonomySetup {
    AutonomySetup { mode, author: "claude".into(), installed: vec!["claude".into(), "codex".into()] }
}

/// A member talks through ACP, and the dispatcher looks for the ACP program first. The path of `true`
/// lets the tests pass on a computer with no agent CLI.
fn config() -> Config {
    let acp = platform::posix_program("true").display().to_string();
    let command = AgentCommands { acp, ..Default::default() };
    let agent_commands = ["claude", "codex"].map(|bin| (bin.to_string(), command.clone())).into();
    Config { agent_commands, ..Default::default() }
}

/// The dispatcher starts `true` in place of an agent. The test does the work of the agents.
struct Bench {
    dir: PathBuf,
    repo: PathBuf,
    s: Service,
    d: dispatch::Dispatcher,
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Bench {
    fn new(name: &str, mode: Autonomy) -> Self {
        let dir = std::env::temp_dir().join(format!("kartaro-autonomy-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("repo")).unwrap();
        let dir = platform::real_path(&dir).unwrap();
        let repo = dir.join("repo");
        git(&repo, &["init", "-q", "-b", "main"]);
        git(&repo, &["config", "user.email", "a@b.c"]);
        git(&repo, &["config", "user.name", "a"]);
        git(&repo, &["config", "core.autocrlf", "false"]);
        commit(&repo, "a", "one\n");
        let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
        let remote = format!("path:{}", repo.display());
        s.create_project_with("api", "API", Some((&remote, Some(&repo))), &setup(mode)).unwrap();
        let mut wf = s.workflow("api").unwrap();
        for kind in RuleKind::ALL {
            wf.rule_mut(kind).mode = Some(RunMode::Headless);
        }
        s.set_workflow(&Actor::Human, "api", wf).unwrap();
        let d = dispatch::Dispatcher::new(dir.clone(), platform::posix_program("true"), true, None);
        Self { dir, repo, s, d }
    }

    fn card(&mut self, title: &str) -> String {
        let new = NewTask { title: title.into(), ..Default::default() };
        self.s.create_task(&Actor::Human, "api", new).unwrap().reference
    }

    fn tick(&mut self) {
        let errors = self.d.tick(&mut self.s, &config()).errors;
        assert!(errors.is_empty(), "{errors:?}");
    }

    fn status(&self, r: &str) -> Status {
        self.s.task(r).unwrap().status
    }

    fn last_run(&self, r: &str) -> Run {
        self.s.runs(self.s.task(r).unwrap().id).unwrap().remove(0)
    }

    /// The author commits `file` and sends the card to review.
    fn work(&mut self, r: &str, file: &str, text: &str) -> PathBuf {
        self.tick();
        let run = self.last_run(r);
        assert!(run.rule != RuleKind::Review && run.state.active(), "{run:?}");
        let folder = PathBuf::from(run.folder.unwrap());
        let sha = commit(&folder, file, text);
        let agent = Actor::Agent("claude".into());
        let to = |status| TaskUpdate { status: Some(status), ..Default::default() };
        self.s.update_task(&agent, r, to(Status::Doing)).unwrap();
        let snap = repo::snapshot(&folder, &CodeSpec::Commits(vec![sha])).unwrap();
        let up = TaskUpdate { code: Some(CodeChange::Round(snap)), check: Some(1), ..to(Status::Review) };
        self.s.update_task(&agent, r, up).unwrap();
        self.s.settle_runs(|_| false).unwrap();
        folder
    }

    fn verdict(&mut self, r: &str, verdict: Verdict) {
        self.tick();
        self.s.review_task(&Actor::Agent("codex".into()), r, verdict, "text", None, &[]).unwrap();
        self.s.settle_runs(|_| false).unwrap();
    }

    fn merge(&mut self) {
        self.tick();
        dispatch::exec_merges(&mut self.s, &self.dir, "api").unwrap();
    }

    /// Sets the merge options of the project (P-d20261231-2).
    fn merge_options(&mut self, kind: merge::MergeKind, delete: bool) {
        let mut wf = self.s.workflow("api").unwrap();
        (wf.merge_kind, wf.delete_branch) = (kind, delete);
        self.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    }

    /// All rules are headless and use claude.
    fn headless_claude(&mut self) {
        let mut wf = self.s.workflow("api").unwrap();
        for kind in RuleKind::ALL {
            let rule = wf.rule_mut(kind);
            rule.choice = AgentChoice::of("claude");
            rule.mode = Some(RunMode::Headless);
        }
        self.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    }

    /// Saves an ended conversation that the headless run can continue.
    fn conversation(&mut self, run: &Run) -> String {
        let folder = self.dir.join("sessions");
        std::fs::create_dir_all(folder.join("projects/-api")).unwrap();
        let owner = SessionOwner::Run(run.id);
        session::prepare(&mut self.s, owner, "claude", "claude {prompt}", RunMode::Headless, &folder, false, None)
            .unwrap();
        let open = self.s.last_session(owner).unwrap().unwrap();
        std::fs::write(folder.join(format!("projects/-api/{}.jsonl", open.session)), "").unwrap();
        let mut stores = session::Stores::from_env();
        stores.claude = folder.join("projects");
        session::finish(&mut self.s, &stores, &open, None).unwrap();
        open.session
    }
}

#[test]
fn a_project_starts_with_its_preset() {
    let mut s = Service::open_in_memory().unwrap();
    for mode in Autonomy::ALL {
        let (p, link) = s.create_project_with(mode.as_str(), "", None, &setup(mode)).unwrap();
        assert_eq!((s.autonomy(&p.key).unwrap(), link.as_str()), (Some(mode), ""));
    }
    s.create_project("old", "").unwrap();
    assert_eq!(s.workflow("old").unwrap(), Workflow::default());
    // A failed link creates no project.
    assert!(s.create_project_with("bad", "", Some((" ", None)), &setup(Autonomy::Automatic)).is_err());
    assert!(s.project("bad").is_err());

    // A change of the preset: only the human, and the author cannot skip the review.
    s.set_agents_can_finish("old", true).unwrap();
    let agent = Actor::Agent("claude".into());
    assert!(s.set_autonomy(&agent, "old", &setup(Autonomy::Automatic)).is_err());
    s.set_autonomy(&Actor::Human, "old", &setup(Autonomy::Automatic)).unwrap();
    assert!(!s.project("old").unwrap().agents_can_finish);
    assert_eq!(s.autonomy("old").unwrap(), Some(Autonomy::Automatic));
    s.set_agents_can_finish("old", true).unwrap();
    assert_eq!(s.autonomy("old").unwrap(), None);
    s.set_autonomy(&Actor::Human, "old", &setup(Autonomy::Off)).unwrap();
    assert!(s.project("old").unwrap().agents_can_finish);
}

#[test]
fn a_folder_with_no_git_has_no_worktrees() {
    let dir = std::env::temp_dir().join(format!("kartaro-autonomy-plain-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = Service::open_in_memory().unwrap();
    s.create_project_with("api", "", Some(("path:x", Some(&dir))), &setup(Autonomy::Assisted)).unwrap();
    assert_eq!(s.workflow("api").unwrap().concurrency, Concurrency::Sequential);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_approval_merges_the_card() {
    let mut b = Bench::new("merge", Autonomy::Automatic);
    let r = b.card("a");
    b.work(&r, "f", "x\n");
    b.verdict(&r, Verdict::Changes);
    assert_eq!(b.status(&r), Status::Todo);
    b.work(&r, "f", "y\n");
    b.verdict(&r, Verdict::Approve);
    assert_eq!(b.status(&r), Status::Review);
    b.merge();
    assert_eq!(b.status(&r), Status::Done);
    assert_eq!(std::fs::read_to_string(b.repo.join("f")).unwrap(), "y\n");
    let changes = b.s.task_detail(&r).unwrap().changes;
    let done = changes.iter().find(|c| c.new_value == "done").unwrap();
    assert_eq!(done.actor_name, "codex");
    let digest = b.s.digest(now() - 60, now() + 60).unwrap();
    assert_eq!(digest.finished.len(), 1);
}

#[test]
fn a_failed_headless_reviewer_retries_in_its_conversation_and_gives_one_verdict() {
    let mut b = Bench::new("retry-review", Autonomy::Automatic);
    b.headless_claude();
    let r = b.card("a");
    b.work(&r, "f", "x\n");
    let c = b.s.run_candidates("api").unwrap().into_iter().find(|c| c.blocked.is_none()).unwrap();
    assert_eq!(c.rule, RuleKind::Review);
    let failed = b.s.claim_run(&c, &config()).unwrap().unwrap();
    assert!(b.s.begin_run(failed.id).unwrap());
    let session = b.conversation(&failed);
    b.s.end_run(failed.id, "the agent ended (exit 3) and did not finish the card").unwrap();
    let queued = b.s.run(failed.id).unwrap();
    assert_eq!(
        (queued.state, queued.reason.as_str(), queued.can_continue),
        (RunState::Queued, "the agent stopped; one automatic retry", true)
    );
    let c = b.s.run_candidates("api").unwrap().into_iter().find(|c| c.reference == r).unwrap();
    assert_eq!((c.resume, c.blocked.as_deref()), (Some(failed.id), None));
    let again = b.s.claim_run(&c, &config()).unwrap().unwrap();
    assert_eq!((again.id, again.reviewer, again.rule), (failed.id, 0, RuleKind::Review));
    assert!(b.s.begin_run(again.id).unwrap());
    assert_eq!(b.s.last_session(SessionOwner::Run(again.id)).unwrap().unwrap().session, session);
    b.s.review_task(&Actor::Agent("codex".into()), &r, Verdict::Approve, "text", None, &[]).unwrap();
    b.s.end_run(again.id, "exit 0").unwrap();
    assert_eq!(b.s.run(again.id).unwrap().state, RunState::Done);
    assert_eq!(
        b.s.runs(b.s.task(&r).unwrap().id).unwrap().iter().filter(|r| r.verdict == Some(Verdict::Approve)).count(),
        1
    );
    b.merge();
    assert_eq!(b.status(&r), Status::Done);
}

#[test]
fn a_budget_blocks_the_automatic_retry_of_a_headless_run() {
    let mut b = Bench::new("retry-budget", Autonomy::Automatic);
    b.headless_claude();
    let r = b.card("a");
    let c = b.s.run_candidates("api").unwrap().into_iter().find(|c| c.blocked.is_none()).unwrap();
    let run = b.s.claim_run(&c, &config()).unwrap().unwrap();
    assert!(b.s.begin_run(run.id).unwrap());
    b.conversation(&run);
    let conn = rusqlite::Connection::open(b.dir.join("kartaro.db")).unwrap();
    conn.execute("UPDATE agent_sessions SET cost = 5.10 WHERE run_id = ?1", [run.id]).unwrap();
    let mut wf = b.s.workflow("api").unwrap();
    wf.card_cost_cents = 500;
    b.s.set_workflow(&Actor::Human, "api", wf.clone()).unwrap();
    b.s.end_run(run.id, "the agent ended (exit 3) and did not finish the card").unwrap();
    assert_eq!(b.s.run(run.id).unwrap().state, RunState::Queued);
    let blocked =
        |b: &Bench| b.s.run_candidates("api").unwrap().into_iter().find(|c| c.reference == r).unwrap().blocked;
    assert_eq!(blocked(&b).as_deref(), Some("card budget ($5.10/$5.00); move the card to start again"));
    b.tick();
    assert_eq!(b.s.run(run.id).unwrap().state, RunState::Queued);
    assert_eq!(b.s.runs(b.s.task(&r).unwrap().id).unwrap().len(), 1);

    wf.card_cost_cents = 0;
    b.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    assert_eq!(blocked(&b), None);
    assert_eq!(b.s.run_candidates("api").unwrap()[0].resume, Some(run.id));
    b.tick();
    let started = b.s.run(run.id).unwrap();
    assert_eq!((started.id, started.state), (run.id, RunState::Starting));
    assert_eq!(b.s.runs(b.s.task(&r).unwrap().id).unwrap().len(), 1);
}

#[test]
fn the_human_approves_in_an_assisted_project() {
    let mut b = Bench::new("assisted", Autonomy::Assisted);
    let r = b.card("a");
    b.work(&r, "f", "x\n");
    b.verdict(&r, Verdict::Approve);
    b.merge();
    assert_eq!(b.status(&r), Status::Review);
    assert!(b.s.stalled_cards().unwrap().is_empty() && !b.s.auto_approves("api").unwrap());
    // An approval from before the change of the preset waits for the human.
    b.s.set_autonomy(&Actor::Human, "api", &setup(Autonomy::Automatic)).unwrap();
    b.merge();
    assert_eq!(b.status(&r), Status::Review);
    assert!(b.s.merge_queue().unwrap().is_empty());
}

#[test]
fn a_card_merges_after_the_approval_of_all_reviewers() {
    for mode in [Autonomy::Assisted, Autonomy::Automatic] {
        let mut b = Bench::new(&format!("reviewers-{}", mode.as_str()), mode);
        let mut wf = b.s.workflow("api").unwrap();
        wf.extra_reviewers =
            vec![Reviewer { name: "docs".into(), mode: Some(RunMode::Headless), ..Default::default() }];
        b.s.set_workflow(&Actor::Human, "api", wf).unwrap();
        let r = b.card("a");
        b.work(&r, "f", "x\n");
        b.verdict(&r, Verdict::Approve);
        // One approval of two: no merge.
        b.merge();
        assert_eq!(b.status(&r), Status::Review);
        assert!(b.s.agent_approvals().unwrap().is_empty() && b.s.stalled_cards().unwrap().is_empty());
        b.verdict(&r, Verdict::Approve);
        b.merge();
        let done = mode == Autonomy::Automatic;
        assert_eq!(b.status(&r), if done { Status::Done } else { Status::Review });
    }
}

#[test]
fn the_reviewers_of_the_card_decide_the_merge() {
    let mut b = Bench::new("card-reviewers", Autonomy::Automatic);
    let draft = MemberDraft { name: "Ana".into(), choice: AgentChoice::of("codex"), ..Default::default() };
    let ana = b.s.create_member(&Actor::Human, "api", draft).unwrap();
    let mut card = |title: &str, project: Vec<i64>, members: Vec<i64>| {
        let reviewers = Some(CardReviewers { project: Some(project), members });
        let new = NewTask { title: title.into(), reviewers, ..Default::default() };
        b.s.create_task(&Actor::Human, "api", new).unwrap().reference
    };
    let (two, nobody) = (card("two", vec![0], vec![ana]), card("nobody", vec![], vec![]));
    b.work(&two, "f", "x\n");
    b.verdict(&two, Verdict::Approve);
    // One approval of two: no merge.
    b.merge();
    assert_eq!(b.status(&two), Status::Review);
    b.verdict(&two, Verdict::Approve);
    b.merge();
    assert_eq!(b.status(&two), Status::Done);

    b.work(&nobody, "g", "y\n");
    b.merge();
    assert_eq!(b.status(&nobody), Status::Review);
    assert!(b.last_run(&nobody).rule != RuleKind::Review);
}

#[test]
fn an_approval_after_a_removal_waits_for_the_human() {
    let mut b = Bench::new("removal", Autonomy::Automatic);
    let mut wf = b.s.workflow("api").unwrap();
    wf.extra_reviewers = vec![Reviewer { name: "docs".into(), mode: Some(RunMode::Headless), ..Default::default() }];
    b.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let r = b.card("a");
    b.work(&r, "f", "x\n");
    b.verdict(&r, Verdict::Approve);
    assert!(b.s.stalled_cards().unwrap().is_empty());
    let mut wf = b.s.workflow("api").unwrap();
    wf.extra_reviewers.clear();
    b.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    b.merge();
    assert_eq!(b.status(&r), Status::Review);
    let id = b.s.task(&r).unwrap().id;
    assert_eq!(b.s.stalled_cards().unwrap()[&id], "approved; the card waits for your approval");
}

#[test]
fn a_card_with_no_branch_goes_to_done() {
    let mut b = Bench::new("folder", Autonomy::Automatic);
    let mut wf = b.s.workflow("api").unwrap();
    wf.concurrency = Concurrency::Sequential;
    b.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let r = b.card("a");
    assert_eq!(b.work(&r, "f", "x\n"), b.repo);
    b.verdict(&r, Verdict::Approve);
    b.tick();
    assert_eq!(b.status(&r), Status::Done);
}

#[test]
fn a_second_approval_of_the_same_stay_in_review_still_merges() {
    let mut b = Bench::new("twice", Autonomy::Automatic);
    let r = b.card("a");
    b.work(&r, "f", "x\n");
    b.verdict(&r, Verdict::Approve);
    // The human asks for another review before Kartaro uses the first approval.
    b.s.send_to_agent(&Actor::Human, &r, RuleKind::Review, &config()).unwrap();
    b.verdict(&r, Verdict::Approve);
    let runs = b.s.runs(b.s.task(&r).unwrap().id).unwrap();
    assert_eq!(runs.iter().filter(|run| run.verdict == Some(Verdict::Approve)).count(), 2);
    b.merge();
    assert_eq!(b.status(&r), Status::Done);
    assert_eq!(std::fs::read_to_string(b.repo.join("f")).unwrap(), "x\n");
}

#[test]
fn code_after_the_review_does_not_merge() {
    let mut b = Bench::new("late", Autonomy::Automatic);
    let r = b.card("a");
    let folder = b.work(&r, "f", "x\n");
    b.verdict(&r, Verdict::Approve);
    commit(&folder, "late", "x\n");
    b.merge();
    assert_eq!(b.status(&r), Status::Review);
    assert!(!b.repo.join("f").exists());
    let q = b.s.merge_queue().unwrap().remove(0);
    assert!(q.reason.contains("changed after the approval"), "{}", q.reason);
    // The human takes the card out of the queue, and it does not come back.
    b.s.unqueue_merge(&Actor::Human, &r).unwrap();
    b.merge();
    assert!(b.s.merge_queue().unwrap().is_empty());
}

#[test]
fn a_reviewer_that_never_approves_stops_the_card() {
    let mut b = Bench::new("rounds", Autonomy::Automatic);
    let r = b.card("a");
    for i in 0..4 {
        assert!(b.s.stalled_cards().unwrap().is_empty());
        b.work(&r, "f", &format!("{i}\n"));
        b.verdict(&r, Verdict::Changes);
    }
    b.merge();
    assert_eq!(b.status(&r), Status::Review);
    let stalled = b.s.stalled_cards().unwrap();
    assert_eq!(stalled.values().collect::<Vec<_>>(), ["the reviewer still asks for changes"]);
}

#[test]
fn a_check_that_always_fails_has_an_end() {
    let mut b = Bench::new("check", Autonomy::Automatic);
    // The merged code always fails: the target has a commit that the branch does not have.
    b.s.set_check(
        &Actor::Human,
        "api",
        &[kartaro_core::CheckItem { command: ("exit 3").to_string(), timeout_s: 20 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    let r = b.card("a");
    let mut merges = 0;
    while b.s.stalled_cards().unwrap().is_empty() {
        b.work(&r, "f", &format!("{merges}\n"));
        b.verdict(&r, Verdict::Approve);
        commit(&b.repo, "base", &format!("{merges}\n"));
        b.merge();
        assert_eq!(b.status(&r), Status::Todo);
        merges += 1;
        assert!(merges < 20, "the limit of the card did not stop it");
    }
    assert_eq!(merges, 6);
    let reason = b.s.stalled_cards().unwrap().into_values().next().unwrap();
    assert!(reason.starts_with("run limit (12/12)"), "{reason}");
    b.tick();
    assert!(!b.last_run(&r).state.active());
}

#[test]
fn a_merge_that_passes_the_time_limit_runs_the_check_again() {
    let mut b = Bench::new("check-again", Autonomy::Automatic);
    // The command is slow only the first time that it runs.
    let ran = b.dir.join("ran");
    let check = format!("test -f '{}' || {{ touch '{}'; sleep 30; }}", ran.display(), ran.display());
    b.s.set_check(
        &Actor::Human,
        "api",
        &[kartaro_core::CheckItem { command: check, timeout_s: 1 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    let r = b.card("a");
    approve(&mut b, &r, "f", "x\n");
}

#[test]
fn a_plan_merge_that_passes_the_time_limit_twice_adds_a_card() {
    let mut b = Bench::new("plan-twice", Autonomy::Automatic);
    b.s.set_check(
        &Actor::Human,
        "api",
        &[kartaro_core::CheckItem { command: ("sleep 30").to_string(), timeout_s: 1 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    plan(&mut b);
    approve(&mut b, "api#1", "f1", "x\n");
    commit(&b.repo, "base", "x\n");
    b.work("api#2", "f2", "x\n");
    b.verdict("api#2", Verdict::Approve);
    b.merge();
    // The plan does not merge. The new card has the report of the two runs.
    assert!(!b.repo.join("f1").exists());
    let fix = b.s.task("api#3").unwrap();
    assert_eq!(fix.title, "Fix the merge into main");
    assert!(fix.description.contains("passed the time limit two times"), "{}", fix.description);
}

/// The check command of the tests of the two runs: it makes `ran` in `dir`, then it sleeps.
fn slow_check(dir: &Path) -> String {
    format!("touch '{}'; sleep 30", dir.join("ran").display())
}

/// Writes a hook that stops the first checkout after the check command made `ran`: the return to the
/// branch at the end of the first run of the check. The hook goes on when `go` exists. The hook counts
/// its calls in `checkouts`.
fn hook_after_the_first_run(b: &Bench) {
    use std::os::unix::fs::PermissionsExt;
    let hook = format!(
        "#!/bin/sh\nn=$(( $(cat '{d}/checkouts' 2>/dev/null || echo 0) + 1 ))\necho $n > '{d}/checkouts'\n\
         if [ -f '{d}/ran' ] && [ ! -f '{d}/go' ]; then\n  touch '{d}/waiting'\n  i=0\n  \
         while [ ! -f '{d}/go' ] && [ $i -lt 200 ]; do sleep 0.1; i=$((i + 1)); done\nfi\n",
        d = b.dir.display()
    );
    let path = b.repo.join(".git/hooks/post-checkout");
    std::fs::write(&path, hook).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Runs the merges of the queue of `dir` in a thread. When the hook stops at the end of the first run
/// of the check, `act` runs. Then the hook goes on.
fn during_the_first_run(dir: &Path, act: impl FnOnce()) {
    let waiting = dir.join("waiting");
    std::thread::scope(|scope| {
        let home = dir.to_path_buf();
        let work = scope.spawn(move || {
            let mut s = Service::open(&home.join("kartaro.db")).unwrap();
            dispatch::exec_merges(&mut s, &home, "api").unwrap();
        });
        while !waiting.exists() && !work.is_finished() {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(!work.is_finished(), "the hook did not stop the first run");
        act();
        std::fs::write(dir.join("go"), "").unwrap();
        work.join().unwrap();
    });
}

/// The checkouts that the hook saw when the second run of the check did not start: one for the
/// worktree of the author, then the checkout of the first run and its return to the branch.
const FIRST_RUN_CHECKOUTS: &str = "3";

/// Makes `api#1` with the check `check`, approves it and puts it in the merge queue. The target has a
/// new commit, so the merge runs its own check in the worktree of the card.
fn queued_card(b: &mut Bench, check: &str) -> (String, PathBuf) {
    b.s.set_check(
        &Actor::Human,
        "api",
        &[kartaro_core::CheckItem { command: (check).to_string(), timeout_s: 1 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    let r = b.card("a");
    let folder = b.work(&r, "f", "x\n");
    b.verdict(&r, Verdict::Approve);
    commit(&b.repo, "base", "x\n");
    b.tick();
    (r, folder)
}

/// The human moves the card between the two runs of the check of a merge that passed the time limit.
/// The second run does not start. The card gets no comment and no failed check.
#[test]
#[cfg_attr(windows, ignore = "the test uses a git hook with a shell")]
fn a_move_between_the_two_runs_stops_the_check() {
    let mut b = Bench::new("move-between", Autonomy::Automatic);
    hook_after_the_first_run(&b);
    let check = slow_check(&b.dir);
    let (r, _) = queued_card(&mut b, &check);
    during_the_first_run(&b.dir, || {
        let to = TaskUpdate { status: Some(Status::Todo), ..Default::default() };
        b.s.update_task(&Actor::Human, &r, to).unwrap();
    });
    let d = b.s.task_detail(&r).unwrap();
    assert_eq!((d.task.status, d.task.check), (Status::Todo, None));
    // The only comment is the one of the reviewer: the check adds nothing.
    assert!(
        d.comment_list.iter().all(|c| !c.body.contains("check timed out")),
        "{:?}",
        d.comment_list.iter().map(|c| &c.body).collect::<Vec<_>>()
    );
    assert!(d.logs.is_empty());
    let checkouts = std::fs::read_to_string(b.dir.join("checkouts")).unwrap();
    assert_eq!(checkouts.trim(), FIRST_RUN_CHECKOUTS);
}

/// The branch gets a new commit between the two runs of the check of a merge that passed the time
/// limit. The second run does not start. The card stays in `review` with the reason of the new commit.
#[test]
#[cfg_attr(windows, ignore = "the test uses a git hook with a shell")]
fn a_new_commit_between_the_two_runs_keeps_the_reason() {
    let mut b = Bench::new("late-between", Autonomy::Automatic);
    hook_after_the_first_run(&b);
    let check = slow_check(&b.dir);
    let (r, folder) = queued_card(&mut b, &check);
    during_the_first_run(&b.dir, || {
        commit(&folder, "late", "y\n");
    });
    assert_eq!(b.status(&r), Status::Review);
    let q = b.s.merge_queue().unwrap().remove(0);
    assert_eq!(q.reason, "kartaro/api-1 changed after the approval; approve the card again");
    let checkouts = std::fs::read_to_string(b.dir.join("checkouts")).unwrap();
    assert_eq!(checkouts.trim(), FIRST_RUN_CHECKOUTS);
}

/// A plan with one agent and the cards `api#1` and `api#2`.
fn plan(b: &mut Bench) -> i64 {
    let id = b.s.start_plan(&Actor::Human, "api", "goal\nmore", AgentChoice::of("claude")).unwrap().id;
    let items = ["a", "b"].map(|t| PlanItem { title: t.into(), ..Default::default() });
    b.s.propose_plan(&Actor::Agent("claude".into()), id, None, &items).unwrap();
    b.s.approve_plan(&Actor::Human, id, "", &items, Status::Todo, true).unwrap();
    id
}

fn approve(b: &mut Bench, r: &str, file: &str, text: &str) {
    b.work(r, file, text);
    b.verdict(r, Verdict::Approve);
    b.merge();
    assert_eq!(b.status(r), Status::Done);
}

fn progress(b: &Bench) -> PlanProgress {
    let project = b.s.project("api").unwrap().id;
    b.s.project_plans(project).unwrap().remove(0)
}

/// A plan `api#1` → `api#2` in Ready, with the target `target`.
fn plan_to(b: &mut Bench, target: &str) -> (i64, [PlanItem; 2]) {
    let id = b.s.start_plan(&Actor::Human, "api", "goal", AgentChoice::of("claude")).unwrap().id;
    let items = ["a", "b"].map(|t| PlanItem { title: t.into(), ..Default::default() });
    b.s.propose_plan(&Actor::Agent("claude".into()), id, None, &items).unwrap();
    b.s.set_plan_target(&Actor::Human, id, target).unwrap();
    (id, items)
}

#[test]
fn a_plan_starts_at_its_target_and_merges_into_it() {
    for same_agent in [true, false] {
        let mut b = Bench::new(&format!("plan-target-{same_agent}"), Autonomy::Automatic);
        // The target has a commit that the base does not have.
        git(&b.repo, &["checkout", "-q", "-b", "dev"]);
        commit(&b.repo, "only-dev", "x\n");
        git(&b.repo, &["checkout", "-q", "main"]);
        let main = git(&b.repo, &["rev-parse", "main"]);
        let (id, items) = plan_to(&mut b, "dev");
        b.s.approve_plan(&Actor::Human, id, "", &items, Status::Todo, same_agent).unwrap();

        let folder = b.work("api#1", "f1", "x\n");
        assert!(folder.join("only-dev").exists(), "the plan does not start at its target");
        b.verdict("api#1", Verdict::Approve);
        b.merge();
        approve(&mut b, "api#2", "f2", "x\n");
        // With many agents, the final review of the plan is one more card (P-154).
        if b.s.task("api#3").is_ok() {
            b.verdict("api#3", Verdict::Approve);
        }
        for _ in 0..3 {
            b.merge();
        }
        assert_eq!(git(&b.repo, &["rev-parse", "main"]), main, "the base changed");
        let files = git(&b.repo, &["ls-tree", "--name-only", "dev"]);
        assert!(["f1", "f2", "only-dev"].iter().all(|f| files.lines().any(|l| l == *f)), "{files}");
        // The next merge dialog of the project does not start at the target of this plan.
        assert_ne!(b.s.merge_prefs("api").unwrap().target, "dev");
    }
}

#[test]
fn the_approval_makes_a_new_target_at_the_base() {
    let mut b = Bench::new("plan-new-target", Autonomy::Automatic);
    let (id, items) = plan_to(&mut b, " feat/new ");
    assert_eq!(b.s.plan(id).unwrap().target_branch, "feat/new");
    assert!(merge::branch_commit(&b.repo, "feat/new").is_none(), "the draft makes no branch");
    for bad in ["kartaro/api-1", "a b", "-x", "a..b"] {
        assert!(b.s.set_plan_target(&Actor::Human, id, bad).is_err(), "{bad}");
    }
    let agent = Actor::Agent("claude".into());
    assert!(matches!(b.s.set_plan_target(&agent, id, "dev"), Err(Error::Forbidden(_))));
    b.s.approve_plan(&Actor::Human, id, "", &items, Status::Todo, true).unwrap();
    assert_eq!(merge::branch_commit(&b.repo, "feat/new"), merge::branch_commit(&b.repo, "main"));
    assert!(b.s.set_plan_target(&Actor::Human, id, "").is_err(), "the plan is approved");
}

#[test]
fn a_target_that_git_refuses_keeps_the_draft_and_no_worktrees_remove_it() {
    let mut b = Bench::new("plan-target-errors", Autonomy::Automatic);
    git(&b.repo, &["branch", "feat"]);
    // Git cannot make `feat/x` when the branch `feat` exists.
    let (id, items) = plan_to(&mut b, "feat/x");
    assert!(b.s.approve_plan(&Actor::Human, id, "", &items, Status::Todo, true).is_err());
    assert_eq!(b.s.plan(id).unwrap().state, PlanState::Ready);
    assert!(b.s.list_tasks(None, "", None).unwrap().is_empty());

    let mut wf = b.s.workflow("api").unwrap();
    wf.concurrency = Concurrency::Sequential;
    b.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    assert!(b.s.set_plan_target(&Actor::Human, id, "feat").is_err());
    b.s.approve_plan(&Actor::Human, id, "", &items, Status::Todo, true).unwrap();
    assert_eq!(b.s.plan(id).unwrap().target_branch, "");
}

#[test]
fn a_plan_merges_when_its_last_card_is_done() {
    let mut b = Bench::new("plan", Autonomy::Automatic);
    let id = plan(&mut b);
    approve(&mut b, "api#1", "f1", "x\n");
    assert!(!b.repo.join("f1").exists());
    approve(&mut b, "api#2", "f2", "x\n");
    assert!(b.repo.join("f1").exists() && b.repo.join("f2").exists());
    assert_eq!(git(&b.repo, &["log", "-1", "--format=%s"]), format!("goal (plan {id})"));
    let p = progress(&b);
    assert!(p.merge.is_none() && p.merge_stopped.is_empty());
    // The two cards have one merge: a revert of one card removes the code of the other.
    let e = b.s.can_revert("api#1").unwrap_err().to_string();
    assert_eq!(e, "the merge of api#1 also has other cards of its plan; revert the plan");
}

#[test]
fn a_plan_that_does_not_merge_stops_after_three_cards() {
    let mut b = Bench::new("plan-fix", Autonomy::Automatic);
    // The output is larger than the description of a card can be.
    let check = "i=0; while [ $i -lt 700 ]; do printf '──────────'; i=$((i+1)); done; exit 3";
    b.s.set_check(
        &Actor::Human,
        "api",
        &[kartaro_core::CheckItem { command: (check).to_string(), timeout_s: 20 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    let id = plan(&mut b);
    approve(&mut b, "api#1", "f1", "x\n");
    commit(&b.repo, "base", "x\n");
    for i in 2..=5 {
        assert_eq!(progress(&b).merge_stopped, "");
        approve(&mut b, &format!("api#{i}"), &format!("f{i}"), "x\n");
    }
    assert!(b.s.task("api#6").is_err());
    let p = progress(&b);
    assert!(p.merge_stopped.ends_with("3 cards did not fix it"), "{}", p.merge_stopped);
    assert!(p.merge.is_some());
    // A card of the human starts the count again.
    b.s.set_check(
        &Actor::Human,
        "api",
        &[kartaro_core::CheckItem { command: ("").to_string(), timeout_s: 20 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    b.s.add_plan_card(&Actor::Human, id, "Mine", "").unwrap();
    assert_eq!(progress(&b).merge_stopped, "");
    approve(&mut b, "api#6", "f6", "x\n");
    assert!(b.repo.join("f6").exists());
}

#[test]
fn a_plan_with_late_code_stops() {
    let mut b = Bench::new("plan-late", Autonomy::Automatic);
    plan(&mut b);
    approve(&mut b, "api#1", "f1", "x\n");
    let folder = b.work("api#2", "f2", "x\n");
    b.verdict("api#2", Verdict::Approve);
    commit(&folder, "late", "x\n");
    b.merge();
    assert!(progress(&b).merge_stopped.contains("merge the plan again"));
    assert!(!b.repo.join("f1").exists());
}

#[test]
fn an_approval_does_not_come_back_with_the_preset() {
    let mut b = Bench::new("again", Autonomy::Automatic);
    let r = b.card("a");
    b.work(&r, "f", "x\n");
    b.verdict(&r, Verdict::Approve);
    // The dispatcher did not see the approval before the human changed the preset.
    b.s.set_autonomy(&Actor::Human, "api", &setup(Autonomy::Assisted)).unwrap();
    b.s.set_autonomy(&Actor::Human, "api", &setup(Autonomy::Automatic)).unwrap();
    b.merge();
    assert_eq!(b.status(&r), Status::Review);
    assert!(b.s.merge_queue().unwrap().is_empty());
}

#[test]
fn an_archived_plan_does_not_merge_by_itself() {
    let mut b = Bench::new("plan-archive", Autonomy::Automatic);
    let id = plan(&mut b);
    approve(&mut b, "api#1", "f1", "x\n");
    b.work("api#2", "f2", "x\n");
    b.verdict("api#2", Verdict::Approve);
    // The plan is in the queue when the human archives it.
    b.tick();
    assert_eq!(b.status("api#2"), Status::Done);
    b.s.archive_plan(&Actor::Human, id).unwrap();
    b.merge();
    assert!(!b.repo.join("f1").exists());
    // The plan comes back, but the human merges it.
    b.s.unarchive_plan(&Actor::Human, id).unwrap();
    b.merge();
    assert!(!b.repo.join("f1").exists());
    assert!(b.s.can_merge_plan(id).is_ok());
}

#[test]
fn a_sent_card_that_waits_does_not_hold_its_plan() {
    let mut b = Bench::new("plan-send", Autonomy::Automatic);
    let id = b.s.start_plan(&Actor::Human, "api", "goal", AgentChoice::of("claude")).unwrap().id;
    let items = [("a", vec![]), ("b", vec![1])].map(|(t, waits_on)| PlanItem {
        title: t.into(),
        waits_on,
        ..Default::default()
    });
    b.s.propose_plan(&Actor::Agent("claude".into()), id, None, &items).unwrap();
    b.s.approve_plan(&Actor::Human, id, "", &items, Status::Todo, true).unwrap();
    assert!(b.s.task("api#2").unwrap().waiting);
    b.s.send_to_agent(&Actor::Human, "api#2", RuleKind::Work, &Config::default()).unwrap();
    b.tick();
    assert!(b.last_run("api#1").state.active());
    assert_eq!(b.last_run("api#2").state, RunState::Queued);
}

#[test]
fn a_queued_approval_of_the_agent_ends_with_the_preset() {
    let mut b = Bench::new("queued", Autonomy::Automatic);
    let (mine, r) = (b.card("mine"), b.card("a"));
    b.work(&r, "f", "x\n");
    b.verdict(&r, Verdict::Approve);
    b.tick();
    assert_eq!(b.s.merge_queue().unwrap().len(), 1);
    // The human approves another card.
    b.work(&mine, "g", "x\n");
    let branch = format!("kartaro/{}", mine.replace('#', "-"));
    let order = MergeOrder {
        target: "main".into(),
        kind: merge::MergeKind::Merge,
        message: "mine".into(),
        delete_branch: false,
        branch_commit: git(&b.repo, &["rev-parse", &branch]),
    };
    b.s.queue_merge(&Actor::Human, &mine, &order).unwrap();
    b.s.set_autonomy(&Actor::Human, "api", &setup(Autonomy::Off)).unwrap();
    dispatch::exec_merges(&mut b.s, &b.dir, "api").unwrap();
    assert_eq!((b.status(&mine), b.status(&r)), (Status::Done, Status::Review));
    assert!(!b.repo.join("f").exists() && b.repo.join("g").exists());
}

#[test]
fn a_queued_plan_ends_with_the_preset() {
    let mut b = Bench::new("queued-plan", Autonomy::Automatic);
    let id = plan(&mut b);
    approve(&mut b, "api#1", "f1", "x\n");
    b.work("api#2", "f2", "x\n");
    b.verdict("api#2", Verdict::Approve);
    b.tick();
    b.s.set_autonomy(&Actor::Human, "api", &setup(Autonomy::Off)).unwrap();
    b.merge();
    assert!(!b.repo.join("f1").exists() && b.s.can_merge_plan(id).is_ok());
}

#[test]
fn parallel_approvals_approve_the_card_in_any_order() {
    let mut b = Bench::new("parallel", Autonomy::Automatic);
    let mut wf = b.s.workflow("api").unwrap();
    wf.concurrency = Concurrency::Parallel;
    wf.max_parallel = 2;
    wf.review_order = ReviewOrder::Parallel;
    wf.extra_reviewers = vec![Reviewer {
        name: "second".into(),
        choice: AgentChoice::of("codex"),
        mode: wf.review.mode,
        ..Default::default()
    }];
    b.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let r = b.card("a");
    b.work(&r, "b", "two\n");
    b.tick();
    let runs = b.s.active_runs().unwrap();
    assert_eq!(runs.len(), 2);
    for run in runs.iter().rev() {
        assert_eq!(b.status(&r), Status::Review);
        b.s.review_task(&Actor::Agent("codex".into()), &r, Verdict::Approve, "ok", Some(run.id), &[]).unwrap();
        b.s.settle_runs(|_| false).unwrap();
    }
    b.merge();
    assert_eq!(b.status(&r), Status::Done);
}

#[test]
fn a_card_that_goes_back_to_the_author_is_not_stalled_by_a_failed_reviewer() {
    let mut b = Bench::new("parallel-failed", Autonomy::Automatic);
    let mut wf = b.s.workflow("api").unwrap();
    wf.concurrency = Concurrency::Parallel;
    wf.max_parallel = 2;
    wf.review_order = ReviewOrder::Parallel;
    wf.extra_reviewers = vec![Reviewer {
        name: "second".into(),
        choice: AgentChoice::of("codex"),
        mode: wf.review.mode,
        ..Default::default()
    }];
    b.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let r = b.card("a");
    b.work(&r, "b", "two\n");
    b.tick();
    let runs = b.s.active_runs().unwrap();
    b.s.end_run(runs[1].id, "exit 1").unwrap();
    b.s.review_task(&Actor::Agent("codex".into()), &r, Verdict::Changes, "fix", Some(runs[0].id), &[]).unwrap();
    assert_eq!(b.status(&r), Status::Todo);
    assert!(b.s.stalled_cards().unwrap().is_empty());
}

// The whole path of the reviewers of a card, from the draft of a plan to the merge (P-142 to P-144).

/// The reviewers "Reviewer" (0), "Security" (1) and "Docs" (2) of the project, and the members Ana and Bia.
fn team_of_reviewers(b: &mut Bench, order: ReviewOrder) -> (i64, i64) {
    let mut wf = b.s.workflow("api").unwrap();
    let headless = |name: &str| Reviewer { name: name.into(), mode: Some(RunMode::Headless), ..Default::default() };
    wf.extra_reviewers = vec![headless("Security"), headless("Docs")];
    wf.review_order = order;
    // The preset has worktrees: each card has its own branch, so it goes through the merge queue.
    assert_eq!(wf.concurrency, Concurrency::Worktree);
    wf.max_parallel = 3;
    b.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let mut member = |name: &str| {
        let draft = MemberDraft { name: name.into(), choice: AgentChoice::of("codex"), ..Default::default() };
        b.s.create_member(&Actor::Human, "api", draft).unwrap()
    };
    (member("Ana"), member("Bia"))
}

/// The agent proposes one card for each list of names, the human changes the choice of the first card in the
/// draft and approves. The cards are in `backlog`: the test starts one at a time.
fn planned(b: &mut Bench, names: &[Option<&[&str]>], human: CardReviewers) -> Vec<String> {
    let plan = b.s.start_plan(&Actor::Human, "api", "goal", AgentChoice::of("claude")).unwrap().id;
    let items: Vec<PlanItem> = names
        .iter()
        .enumerate()
        .map(|(i, names)| {
            let names = names.map(|n| n.iter().map(ToString::to_string).collect::<Vec<_>>());
            let reviewers = names.map(|n| b.s.plan_reviewers(plan, &n).unwrap());
            PlanItem { title: format!("card {i}"), reviewers, ..Default::default() }
        })
        .collect();
    let ready = b.s.propose_plan(&Actor::Agent("claude".into()), plan, None, &items).unwrap();
    let mut draft = ready.draft();
    draft.items[0].item.reviewers = Some(human);
    let saved = b.s.save_draft(&Actor::Human, plan, Some(&draft)).unwrap();
    let chosen = saved.draft().selected();
    let cards = b.s.approve_plan(&Actor::Human, plan, "", &chosen, Status::Backlog, false).unwrap();
    cards.into_iter().map(|t| t.reference).collect()
}

fn start(b: &mut Bench, r: &str) {
    let up = TaskUpdate { status: Some(Status::Todo), ..Default::default() };
    b.s.update_task(&Actor::Human, r, up).unwrap();
}

fn reviews_at_work(b: &mut Bench, r: &str) -> Vec<Run> {
    b.tick();
    let mut runs = b.s.active_runs().unwrap();
    runs.retain(|run| run.reference == r && run.rule == RuleKind::Review);
    runs.sort_by_key(|run| run.id);
    runs
}

/// One review round: the reviewer `changes` asks for changes, all others approve. Gives the reviewers that
/// ran, in the order of their start.
fn round_of_reviews(b: &mut Bench, r: &str, changes: Option<i64>) -> Vec<i64> {
    let mut ran = Vec::new();
    loop {
        let runs = reviews_at_work(b, r);
        if runs.is_empty() {
            return ran;
        }
        for run in runs {
            let verdict = if changes == Some(run.reviewer) { Verdict::Changes } else { Verdict::Approve };
            let agent = Actor::Agent("codex".into());
            b.s.review_task(&agent, r, verdict, "text", Some(run.id), &[]).unwrap();
            ran.push(run.reviewer);
        }
        b.s.settle_runs(|_| false).unwrap();
    }
}

#[test]
fn a_planned_card_goes_from_the_draft_to_the_merge_with_its_reviewers() {
    for order in [ReviewOrder::Sequence, ReviewOrder::Parallel] {
        let mut b = Bench::new(&format!("e2e-{order:?}"), Autonomy::Automatic);
        let (ana, bia) = team_of_reviewers(&mut b, order);
        let human = CardReviewers { project: Some(vec![1]), members: vec![bia, ana] };
        let names: [Option<&[&str]>; 3] = [Some(&["Reviewer"]), None, Some(&[])];
        let cards = planned(&mut b, &names, human.clone());
        let [chosen, follows, nobody] = <[String; 3]>::try_from(cards).unwrap();
        assert_eq!(b.s.task(&chosen).unwrap().reviewers, Some(human));
        let expected = [1, -bia, -ana];

        start(&mut b, &chosen);
        b.work(&chosen, "f", "one\n");
        if order == ReviewOrder::Parallel {
            let at_once: Vec<i64> = reviews_at_work(&mut b, &chosen).iter().map(|r| r.reviewer).collect();
            assert_eq!(at_once, expected);
        }
        // In sequence, a `changes` of the second reviewer stops the round.
        let first = round_of_reviews(&mut b, &chosen, Some(-bia));
        let ran = if order == ReviewOrder::Sequence { &expected[..2] } else { &expected[..] };
        assert_eq!(first, ran, "{order:?}");
        assert_eq!(b.status(&chosen), Status::Todo);
        b.merge();
        assert!(b.s.merge_queue().unwrap().is_empty());

        // The author corrects the code, and the new round has all the reviewers again.
        b.work(&chosen, "f", "two\n");
        assert_eq!(round_of_reviews(&mut b, &chosen, None), expected, "{order:?}");
        b.tick();
        assert_eq!(b.s.merge_queue().unwrap().len(), 1, "{order:?}");
        b.merge();
        assert_eq!(b.status(&chosen), Status::Done, "{order:?}");

        // A card of the same plan with no choice follows the project.
        start(&mut b, &follows);
        b.work(&follows, "g", "x\n");
        assert_eq!(round_of_reviews(&mut b, &follows, None), [0, 1, 2], "{order:?}");
        b.merge();
        assert_eq!(b.status(&follows), Status::Done);

        // A card with no reviewer never merges by itself, so the plan does not merge either.
        start(&mut b, &nobody);
        b.work(&nobody, "h", "x\n");
        assert_eq!(round_of_reviews(&mut b, &nobody, None), Vec::<i64>::new());
        b.merge();
        b.merge();
        assert_eq!(b.status(&nobody), Status::Review);
        assert!(b.s.merge_queue().unwrap().is_empty());
        let id = b.s.task(&nobody).unwrap().id;
        assert_eq!(b.s.stalled_cards().unwrap()[&id], "no reviewer; the card waits for your approval");
        // Each card of the plan merges into the plan branch. The plan does not merge until all its cards finish.
        let plan = b.s.task(&nobody).unwrap().plan.unwrap();
        let plan_branch = format!("kartaro/api-plan{plan}");
        let files = git(&b.repo, &["ls-tree", "--name-only", &plan_branch]);
        assert!(files.lines().any(|line| line == "f") && files.lines().any(|line| line == "g"));
        assert!(!files.lines().any(|line| line == "h"));
        assert!(!b.repo.join("f").exists() && !b.repo.join("g").exists() && !b.repo.join("h").exists());
    }
}

#[test]
fn with_the_step_reviewer_off_only_the_chosen_card_merges_by_itself() {
    let mut b = Bench::new("e2e-step-off", Autonomy::Automatic);
    let (ana, _) = team_of_reviewers(&mut b, ReviewOrder::Sequence);
    let mut wf = b.s.workflow("api").unwrap();
    wf.review.enabled = false;
    b.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let human = CardReviewers { project: Some(vec![2]), members: vec![ana] };
    let cards = planned(&mut b, &[None, None], human);
    let [chosen, follows] = <[String; 2]>::try_from(cards).unwrap();

    start(&mut b, &chosen);
    b.work(&chosen, "f", "one\n");
    assert_eq!(round_of_reviews(&mut b, &chosen, Some(2)), [2]);
    assert_eq!(b.status(&chosen), Status::Todo);
    b.work(&chosen, "f", "two\n");
    assert_eq!(round_of_reviews(&mut b, &chosen, None), [2, -ana]);
    b.merge();
    assert_eq!(b.status(&chosen), Status::Done);

    start(&mut b, &follows);
    b.work(&follows, "g", "x\n");
    assert_eq!(round_of_reviews(&mut b, &follows, None), Vec::<i64>::new());
    b.merge();
    assert_eq!(b.status(&follows), Status::Review);
    assert!(b.s.merge_queue().unwrap().is_empty());
}

#[test]
fn with_the_step_changes_off_a_planned_card_waits_in_review() {
    let mut b = Bench::new("e2e-changes-off", Autonomy::Automatic);
    let (ana, _) = team_of_reviewers(&mut b, ReviewOrder::Sequence);
    let mut wf = b.s.workflow("api").unwrap();
    wf.changes.enabled = false;
    b.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let human = CardReviewers { project: Some(vec![1]), members: vec![ana] };
    let r = planned(&mut b, &[None], human).remove(0);

    start(&mut b, &r);
    b.work(&r, "f", "x\n");
    assert_eq!(round_of_reviews(&mut b, &r, Some(1)), [1]);
    b.merge();
    assert_eq!(b.status(&r), Status::Review);
    assert!(b.s.merge_queue().unwrap().is_empty());
    assert!(b.last_run(&r).rule == RuleKind::Review, "an author started again");
    let id = b.s.task(&r).unwrap().id;
    assert_eq!(b.s.stalled_cards().unwrap()[&id], "the reviewer still asks for changes");
}

#[test]
fn an_automatic_project_merges_the_cards_of_a_plan_into_the_plan_branch() {
    let mut b = Bench::new("plan-shared", Autonomy::Automatic);
    let id = b.s.start_plan(&Actor::Human, "api", "goal", AgentChoice::of("claude")).unwrap().id;
    let items = [
        PlanItem { title: "a".into(), ..Default::default() },
        PlanItem { title: "b".into(), waits_on: vec![1], ..Default::default() },
    ];
    b.s.propose_plan(&Actor::Agent("claude".into()), id, None, &items).unwrap();
    b.s.approve_plan(&Actor::Human, id, "", &items, Status::Todo, false).unwrap();
    rusqlite::Connection::open(b.dir.join("kartaro.db"))
        .unwrap()
        .execute(r#"UPDATE plans SET reviewers = '{"project":[],"members":[]}' WHERE id = ?1"#, [id])
        .unwrap();
    let plan_branch = format!("kartaro/api-plan{id}");
    let approve = |b: &mut Bench, r: &str, file: &str| {
        b.work(r, file, "x\n");
        b.verdict(r, Verdict::Approve);
        b.merge();
        assert_eq!(b.status(r), Status::Done);
    };
    approve(&mut b, "api#1", "f1");
    assert!(merge::branch_commit(&b.repo, "kartaro/api-1").is_some());
    assert!(merge::branch_commit(&b.repo, &plan_branch).is_some());
    assert!(!b.repo.join("f1").exists());
    let last = b.s.last_merge("api", 1).unwrap().unwrap();
    assert_eq!(last.target, plan_branch);
    assert!(git(&b.repo, &["show", &format!("{plan_branch}:f1")]).contains('x'));
    approve(&mut b, "api#2", "f2");
    assert!(git(&b.repo, &["show", &format!("{plan_branch}:f2")]).contains('x'));
    assert!(!b.repo.join("f1").exists() && !b.repo.join("f2").exists());
    let prefs = b.s.merge_prefs("api").unwrap();
    assert_ne!(prefs.target, plan_branch);
    // The plan merges into the base branch with the method of the project, and keeps its branch.
    b.merge_options(merge::MergeKind::Squash, false);
    b.merge();
    assert_eq!(git(&b.repo, &["log", "-1", "--format=%P", "main"]).split(' ').count(), 1);
    b.tick();
    assert!(merge::branch_commit(&b.repo, &plan_branch).is_some());
    assert_eq!(std::fs::read_to_string(b.repo.join("f1")).unwrap(), "x\n");
    assert_eq!(std::fs::read_to_string(b.repo.join("f2")).unwrap(), "x\n");
    for n in [1, 2] {
        assert_eq!(b.s.last_merge("api", n).unwrap().unwrap().target, "main");
    }
}

#[test]
fn a_conflict_of_a_shared_plan_creates_a_card_that_merges_the_base() {
    let mut b = Bench::new("plan-shared-conflict", Autonomy::Automatic);
    let id = b.s.start_plan(&Actor::Human, "api", "goal", AgentChoice::of("claude")).unwrap().id;
    let items = [PlanItem { title: "a".into(), ..Default::default() }];
    b.s.propose_plan(&Actor::Agent("claude".into()), id, None, &items).unwrap();
    b.s.approve_plan(&Actor::Human, id, "", &items, Status::Todo, false).unwrap();
    rusqlite::Connection::open(b.dir.join("kartaro.db"))
        .unwrap()
        .execute(r#"UPDATE plans SET reviewers = '{"project":[],"members":[]}' WHERE id = ?1"#, [id])
        .unwrap();
    b.work("api#1", "f", "from card\n");
    b.verdict("api#1", Verdict::Approve);
    b.merge();
    assert_eq!(b.status("api#1"), Status::Done);
    assert!(!b.repo.join("f").exists());
    // The base branch changes the same file before the plan merges.
    commit(&b.repo, "f", "from main\n");
    b.merge();
    let detail = b.s.task_detail("api#2").unwrap();
    assert_eq!(detail.task.title, "Fix the merge into main");
    let text = &detail.task.description;
    assert!(text.contains("Merge `main` into the branch `kartaro/api-2`"), "{text}");
    assert_eq!(detail.task.status, Status::Todo);

    // The agent of the fix card merges the base branch into its card branch and resolves the conflict.
    b.tick();
    let run = b.last_run("api#2");
    let folder = PathBuf::from(run.folder.unwrap());
    let out = Command::new("git").arg("-C").arg(&folder).args(["merge", "--no-edit", "main"]).output().unwrap();
    assert!(!out.status.success(), "the merge has no conflict");
    std::fs::write(folder.join("f"), "both\n").unwrap();
    git(&folder, &["add", "-A"]);
    git(&folder, &["commit", "-q", "-m", "fix"]);
    let sha = git(&folder, &["rev-parse", "HEAD"]);
    let agent = Actor::Agent("claude".into());
    let to = |status| TaskUpdate { status: Some(status), ..Default::default() };
    b.s.update_task(&agent, "api#2", to(Status::Doing)).unwrap();
    let snap = repo::snapshot(&folder, &CodeSpec::Commits(vec![sha])).unwrap();
    let up = TaskUpdate { code: Some(CodeChange::Round(snap)), check: Some(1), ..to(Status::Review) };
    b.s.update_task(&agent, "api#2", up).unwrap();
    b.s.settle_runs(|_| false).unwrap();
    b.verdict("api#2", Verdict::Approve);
    b.merge();
    assert_eq!(b.status("api#2"), Status::Done);
    assert_eq!(b.s.last_merge("api", 2).unwrap().unwrap().target, format!("kartaro/api-plan{id}"));
    b.merge();
    assert_eq!(std::fs::read_to_string(b.repo.join("f")).unwrap(), "both\n");
    assert_eq!(b.s.last_merge("api", 2).unwrap().unwrap().target, "main");
}

#[test]
fn the_plan_reviews_its_whole_code_before_the_merge() {
    let mut b = Bench::new("plan-review", Autonomy::Automatic);
    let mut wf = b.s.workflow("api").unwrap();
    wf.base_branch = "main".into();
    wf.auto_approve = true;
    wf.changes.enabled = true;
    wf.review_rounds = 2;
    b.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let id = b.s.start_plan(&Actor::Human, "api", "goal", AgentChoice::of("claude")).unwrap().id;
    let it = PlanItem { title: "a".into(), ..Default::default() };
    b.s.propose_plan(&Actor::Agent("claude".into()), id, Some("Use cookies"), std::slice::from_ref(&it)).unwrap();
    b.s.approve_plan(&Actor::Human, id, "Use cookies", &[it], Status::Todo, false).unwrap();
    let choice = b.s.plan_reviewers(id, &["Reviewer".into()]).unwrap();
    b.s.set_plan_reviewers(&Actor::Human, id, Some(&choice)).unwrap();
    assert_eq!(b.s.plan(id).unwrap().reviewers, Some(choice));
    assert_eq!(b.s.plan_review_state(id).unwrap(), PlanReviewState::NoReview);

    let r = "api#1";
    b.work(r, "f", "x\n");
    b.verdict(r, Verdict::Approve);
    b.merge();
    assert_eq!(b.status(r), Status::Done);
    assert_eq!(b.s.plan_review_state(id).unwrap(), PlanReviewState::InProgress);
    let card = b.s.task("api#2").unwrap();
    assert_eq!(card.title, "Review the plan");
    assert!(card.plan_review && card.status == Status::Review);
    assert_eq!(b.s.shared_plan_branch_of(&card.reference).unwrap(), None);
    let err = b.s.queue_plan_card(&Actor::Human, &card.reference, "abc").unwrap_err().to_string();
    assert!(err.contains("not a card of a plan with one branch"), "{err}");
    let run = {
        b.tick();
        let runs = b.s.active_runs().unwrap();
        runs.into_iter().find(|run| run.reference == "api#2" && run.rule == RuleKind::Review).unwrap()
    };
    let moves = b.s.run_moves(&run).unwrap();
    assert!(moves.contains("whole plan"), "{moves}");
    assert!(moves.contains("goal") && moves.contains("Use cookies"), "{moves}");
    // The automatic merge of the plan waits for the approval of the review.
    for _ in 0..4 {
        b.tick();
        b.merge();
    }
    assert!(!b.repo.join("f").exists());
    b.s.review_task(&Actor::Agent("codex".into()), "api#2", Verdict::Approve, "ok", Some(run.id), &[]).unwrap();
    b.s.settle_runs(|_| false).unwrap();
    assert_eq!(b.status("api#2"), Status::Done);
    assert_eq!(b.s.plan_review_state(id).unwrap(), PlanReviewState::Approved);
    for _ in 0..4 {
        b.tick();
        b.merge();
    }
    assert_eq!(std::fs::read_to_string(b.repo.join("f")).unwrap(), "x\n");
    assert_eq!(b.status("api#1"), Status::Done);
    assert_eq!(b.status("api#2"), Status::Done);
}

#[test]
fn a_plan_with_parallel_cards_runs_the_whole_git_flow() {
    let mut b = Bench::new("plan-full-flow", Autonomy::Automatic);
    let mut wf = b.s.workflow("api").unwrap();
    wf.base_branch = "main".into();
    wf.auto_approve = true;
    wf.changes.enabled = true;
    wf.review_rounds = 3;
    b.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let base = git(&b.repo, &["rev-parse", "main"]);
    let id = b.s.start_plan(&Actor::Human, "api", "goal", AgentChoice::of("claude")).unwrap().id;
    let items = [
        PlanItem { title: "one".into(), ..Default::default() },
        PlanItem { title: "two".into(), ..Default::default() },
        PlanItem { title: "three".into(), waits_on: vec![1, 2], ..Default::default() },
    ];
    b.s.propose_plan(&Actor::Agent("claude".into()), id, None, &items).unwrap();
    b.s.approve_plan(&Actor::Human, id, "", &items, Status::Todo, false).unwrap();
    let choice = b.s.plan_reviewers(id, &["Reviewer".into()]).unwrap();
    b.s.set_plan_reviewers(&Actor::Human, id, Some(&choice)).unwrap();
    let plan_branch = format!("kartaro/api-plan{id}");

    // Two cards start together. The dependent card waits for both of them.
    b.work("api#1", "one", "one\n");
    let active: Vec<String> = b.s.active_runs().unwrap().into_iter().map(|r| r.reference).collect();
    assert!(active.iter().any(|r| r == "api#2"), "the second card is not active: {active:?}");
    assert!(!active.iter().any(|r| r == "api#3"), "the dependent card starts early");
    b.verdict("api#1", Verdict::Approve);
    b.merge();
    assert_eq!(b.status("api#1"), Status::Done);
    assert_eq!(b.status("api#2"), Status::Todo);

    b.work("api#2", "two", "two\n");
    b.verdict("api#2", Verdict::Approve);
    b.merge();
    assert_eq!(b.status("api#2"), Status::Done);

    b.work("api#3", "three", "three\n");
    b.verdict("api#3", Verdict::Approve);
    b.merge();
    assert_eq!(b.status("api#3"), Status::Done);
    // The base does not change while the plan is open.
    assert_eq!(git(&b.repo, &["rev-parse", "main"]), base);
    for file in ["one", "two", "three"] {
        assert!(!b.repo.join(file).exists(), "{file} is in the base during the plan");
        assert!(git(&b.repo, &["show", &format!("{plan_branch}:{file}")]).contains(file));
    }
    assert_eq!(b.s.plan_review_state(id).unwrap(), PlanReviewState::InProgress);

    // The reviewer asks for changes. The correction merges into the plan branch, and the review starts again.
    let review = review_card_of(&b, id).unwrap();
    let review_ref = review.reference;
    b.tick();
    let run =
        b.s.active_runs()
            .unwrap()
            .into_iter()
            .find(|r| r.reference == review_ref && r.rule == RuleKind::Review)
            .unwrap();
    b.s.review_task(&Actor::Agent("codex".into()), &review_ref, Verdict::Changes, "fix the files", Some(run.id), &[])
        .unwrap();
    b.s.settle_runs(|_| false).unwrap();
    assert_eq!(b.s.plan_review_state(id).unwrap(), PlanReviewState::ChangesRequested);
    let fix =
        b.s.list_tasks(None, "", None)
            .unwrap()
            .into_iter()
            .find(|t| t.plan == Some(id) && t.title.contains("Fix"))
            .unwrap();
    let fix_ref = fix.reference.clone();
    assert!(fix.title.contains("Fix") && fix.description.contains("fix the files"));

    b.work(&fix_ref, "fixed", "fixed\n");
    b.verdict(&fix_ref, Verdict::Approve);
    b.merge();
    assert_eq!(b.s.plan_review_state(id).unwrap(), PlanReviewState::InProgress);
    b.tick();
    let next =
        b.s.active_runs()
            .unwrap()
            .into_iter()
            .find(|r| r.reference == review_ref && r.rule == RuleKind::Review)
            .unwrap();
    assert_ne!(next.id, run.id);

    // The reviewer approves the plan. The plan merge brings all code to the base.
    b.s.review_task(&Actor::Agent("codex".into()), &review_ref, Verdict::Approve, "ok", Some(next.id), &[]).unwrap();
    b.s.settle_runs(|_| false).unwrap();
    assert_eq!(b.s.plan_review_state(id).unwrap(), PlanReviewState::Approved);
    for _ in 0..4 {
        b.tick();
        b.merge();
    }
    assert_ne!(git(&b.repo, &["rev-parse", "main"]), base);
    for file in ["one", "two", "three", "fixed"] {
        assert!(b.repo.join(file).exists(), "{file} is not in the base");
    }
    assert_eq!(b.status("api#1"), Status::Done);
    assert_eq!(b.status("api#2"), Status::Done);
    assert_eq!(b.status("api#3"), Status::Done);
    assert_eq!(b.status(&fix_ref), Status::Done);
    assert_eq!(b.status(&review_ref), Status::Done);

    // The branches and the worktrees are clean.
    let mut branches = vec![plan_branch];
    for reference in ["api#1", "api#2", "api#3", fix_ref.as_str()] {
        let number = b.s.task(reference).unwrap().number;
        branches.push(format!("kartaro/api-{number}"));
    }
    for branch in branches {
        assert!(merge::branch_commit(&b.repo, &branch).is_none(), "the branch {branch} stays");
    }
    let root = b.dir.join("worktrees");
    if root.exists() {
        assert!(std::fs::read_dir(&root).unwrap().next().is_none(), "the worktrees stay in {}", root.display());
    }
}

#[test]
fn a_plan_review_request_creates_a_correction_card_and_another_round() {
    let mut b = Bench::new("plan-review-changes", Autonomy::Automatic);
    let mut wf = b.s.workflow("api").unwrap();
    wf.base_branch = "main".into();
    wf.changes.enabled = true;
    wf.review_rounds = 1;
    b.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let id = b.s.start_plan(&Actor::Human, "api", "goal", AgentChoice::of("claude")).unwrap().id;
    let it = PlanItem { title: "a".into(), ..Default::default() };
    b.s.propose_plan(&Actor::Agent("claude".into()), id, None, std::slice::from_ref(&it)).unwrap();
    b.s.approve_plan(&Actor::Human, id, "", &[it], Status::Todo, false).unwrap();
    let choice = b.s.plan_reviewers(id, &["Reviewer".into()]).unwrap();
    b.s.set_plan_reviewers(&Actor::Human, id, Some(&choice)).unwrap();
    b.work("api#1", "f", "x\n");
    b.verdict("api#1", Verdict::Approve);
    b.merge();
    b.tick();
    let run = b.s.active_runs().unwrap().into_iter().find(|r| r.reference == "api#2").unwrap();
    b.s.review_task(&Actor::Agent("codex".into()), "api#2", Verdict::Changes, "fix the file", Some(run.id), &[])
        .unwrap();
    b.s.settle_runs(|_| false).unwrap();
    let first = b.s.run(run.id).unwrap();
    assert_ne!(first.state, kartaro_core::RunState::Cancelled);
    assert_ne!(first.reason, "the plan changed");
    assert_eq!(b.status("api#2"), Status::Todo);
    assert_eq!(b.s.plan_review_state(id).unwrap(), PlanReviewState::ChangesRequested);
    let fix = b.s.task("api#3").unwrap();
    assert!(fix.title.contains("Fix") && fix.description.contains("fix the file"));
    assert!(fix.status == Status::Todo && fix.plan == Some(id));
    assert!(b.s.task("api#2").unwrap().waiting);

    // The correction enters the plan branch: the review starts again with all reviewers.
    b.work("api#3", "f", "y\n");
    b.verdict("api#3", Verdict::Approve);
    b.merge();
    assert_eq!(b.s.plan_review_state(id).unwrap(), PlanReviewState::InProgress);
    b.tick();
    let second = b.s.active_runs().unwrap().into_iter().find(|r| r.reference == "api#2").unwrap();
    assert_ne!(second.id, run.id);
    b.s.review_task(&Actor::Agent("codex".into()), "api#2", Verdict::Changes, "again", Some(second.id), &[]).unwrap();
    b.s.settle_runs(|_| false).unwrap();
    // The round limit is reached: the plan waits for the human and makes no new correction card.
    assert_eq!(b.status("api#2"), Status::Review);
    assert_eq!(b.s.plan_review_state(id).unwrap(), PlanReviewState::ChangesRequested);
    assert_eq!(b.s.list_tasks(None, "", None).unwrap().len(), 3);

    // The human merges without the approval of the review.
    let branch = b.s.can_merge_plan(id).unwrap();
    let merged = merge::merge(&b.repo, &branch.branch, "main", merge::MergeKind::Merge, "The plan").unwrap();
    b.s.finish_plan_merge(&Actor::Human, id, &merged, true).unwrap();
    assert_eq!(b.status("api#2"), Status::Done);
    assert_eq!(b.s.plan_review_state(id).unwrap(), PlanReviewState::Approved);
}

fn shared_bench_plan(b: &mut Bench, set: Option<Option<Vec<String>>>, item_reviewers: Option<CardReviewers>) -> i64 {
    let id = b.s.start_plan(&Actor::Human, "api", "goal", AgentChoice::of("claude")).unwrap().id;
    let it = PlanItem { title: "a".into(), reviewers: item_reviewers, ..Default::default() };
    b.s.propose_plan(&Actor::Agent("claude".into()), id, None, std::slice::from_ref(&it)).unwrap();
    b.s.approve_plan(&Actor::Human, id, "", &[it], Status::Todo, false).unwrap();
    if let Some(names) = set {
        let choice = names.map(|names| b.s.plan_reviewers(id, &names).unwrap());
        b.s.set_plan_reviewers(&Actor::Human, id, choice.as_ref()).unwrap();
    }
    id
}

fn review_card_of(b: &Bench, plan: i64) -> Option<Task> {
    b.s.list_tasks(None, "", None).unwrap().into_iter().find(|t| t.plan == Some(plan) && t.plan_review)
}

fn explicit_item() -> Option<CardReviewers> {
    Some(CardReviewers { project: Some(vec![0]), members: Vec::new() })
}

#[test]
fn the_plan_review_follows_the_project_and_the_explicit_choice() {
    let mut b = Bench::new("plan-review-values", Autonomy::Automatic);
    let mut wf = b.s.workflow("api").unwrap();
    wf.base_branch = "main".into();
    wf.review.enabled = false;
    b.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let item = explicit_item();

    // The step is off and the plan follows the project: no review.
    let off = shared_bench_plan(&mut b, None, item.clone());
    b.work("api#1", "file1", "a\n");
    b.verdict("api#1", Verdict::Approve);
    b.merge();
    assert!(review_card_of(&b, off).is_none());
    assert_eq!(b.s.plan_review_state(off).unwrap(), PlanReviewState::NoReview);

    // An explicit choice reviews even with the step off.
    // The step is on and the choice is empty: no review.
    let mut wf = b.s.workflow("api").unwrap();
    wf.review.enabled = true;
    b.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let empty = shared_bench_plan(&mut b, Some(Some(Vec::new())), item.clone());
    let created = b.s.list_tasks(None, "", None).unwrap().into_iter().find(|t| t.plan == Some(empty) && !t.plan_review);
    let created = created.unwrap();
    b.work(&created.reference, "file2", "c\n");
    b.verdict(&created.reference, Verdict::Approve);
    b.merge();
    assert!(review_card_of(&b, empty).is_none());
    assert_eq!(b.s.plan_review_state(empty).unwrap(), PlanReviewState::NoReview);

    // An explicit choice reviews even with the step off.
    let mut wf = b.s.workflow("api").unwrap();
    wf.review.enabled = false;
    b.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let on = shared_bench_plan(&mut b, Some(Some(vec!["Reviewer".into()])), item.clone());
    let created = b.s.list_tasks(None, "", None).unwrap().into_iter().find(|t| t.plan == Some(on) && !t.plan_review);
    let created = created.unwrap();
    b.work(&created.reference, "file3", "d\n");
    b.verdict(&created.reference, Verdict::Approve);
    b.merge();
    let card = review_card_of(&b, on).unwrap();
    assert_eq!(card.status, Status::Review);
    assert_eq!(b.s.plan_review_state(on).unwrap(), PlanReviewState::InProgress);

    // The step is on and the plan follows the project: review.
    let mut wf = b.s.workflow("api").unwrap();
    wf.review.enabled = true;
    b.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let follow = shared_bench_plan(&mut b, None, item);
    let created =
        b.s.list_tasks(None, "", None).unwrap().into_iter().find(|t| t.plan == Some(follow) && !t.plan_review);
    let created = created.unwrap();
    b.work(&created.reference, "file4", "e\n");
    b.verdict(&created.reference, Verdict::Approve);
    b.merge();
    assert_eq!(review_card_of(&b, follow).unwrap().status, Status::Review);
    assert_eq!(b.s.plan_review_state(follow).unwrap(), PlanReviewState::InProgress);
}

#[test]
fn a_plan_change_stops_the_review_and_late_verdicts_fail() {
    let mut b = Bench::new("plan-review-change", Autonomy::Automatic);
    let mut wf = b.s.workflow("api").unwrap();
    wf.base_branch = "main".into();
    wf.changes.enabled = true;
    wf.review_rounds = 2;
    b.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let id = shared_bench_plan(&mut b, Some(Some(vec!["Reviewer".into()])), explicit_item());
    b.work("api#1", "f", "x\n");
    b.verdict("api#1", Verdict::Approve);
    b.merge();
    b.tick();
    let run = b.s.active_runs().unwrap().into_iter().find(|r| r.reference == "api#2").unwrap();

    // A card is added during the review: the run stops and a late verdict fails.
    b.s.add_plan_card(&Actor::Human, id, "extra", "").unwrap();
    assert_eq!(b.s.run(run.id).unwrap().state, kartaro_core::RunState::Cancelled);
    assert_eq!(b.s.task("api#2").unwrap().status, Status::Todo);
    assert_eq!(b.s.plan_review_state(id).unwrap(), PlanReviewState::NoReview);
    assert!(
        b.s.review_task(&Actor::Agent("codex".into()), "api#2", Verdict::Approve, "late", Some(run.id), &[]).is_err()
    );
    assert_eq!(b.s.task("api#2").unwrap().status, Status::Todo);

    // The added card finishes: the review starts again and the stop spent no round.
    b.work("api#3", "f", "y\n");
    b.verdict("api#3", Verdict::Approve);
    b.merge();
    b.tick();
    let run = b.s.active_runs().unwrap().into_iter().find(|r| r.reference == "api#2").unwrap();
    b.s.review_task(&Actor::Agent("codex".into()), "api#2", Verdict::Changes, "fix", Some(run.id), &[]).unwrap();
    b.s.settle_runs(|_| false).unwrap();
    let fix =
        b.s.list_tasks(None, "", None)
            .unwrap()
            .into_iter()
            .find(|t| t.plan == Some(id) && t.title.contains("Fix"))
            .unwrap();
    assert_eq!(fix.status, Status::Todo);
    assert!(b.s.task("api#2").unwrap().waiting);

    // The correction enters the plan branch and the review starts again.
    b.work(&fix.reference, "f", "z\n");
    b.verdict(&fix.reference, Verdict::Approve);
    b.merge();
    b.tick();
    let run = b.s.active_runs().unwrap().into_iter().find(|r| r.reference == "api#2").unwrap();

    // A card is reopened during the review: the run stops and a late verdict fails.
    b.s.update_task(&Actor::Human, "api#1", TaskUpdate { status: Some(Status::Todo), ..Default::default() }).unwrap();
    assert_eq!(b.s.run(run.id).unwrap().state, kartaro_core::RunState::Cancelled);
    assert_eq!(b.s.task("api#2").unwrap().status, Status::Todo);
    assert!(b.s.review_task(&Actor::Agent("codex".into()), "api#2", Verdict::Approve, "late", None, &[]).is_err());

    // The reopened card is done again: the review starts again and the stop spent no round.
    b.s.update_task(&Actor::Human, "api#1", TaskUpdate { status: Some(Status::Done), ..Default::default() }).unwrap();
    b.tick();
    let run = b.s.active_runs().unwrap().into_iter().find(|r| r.reference == "api#2").unwrap();
    b.s.review_task(&Actor::Agent("codex".into()), "api#2", Verdict::Changes, "reopened fix", Some(run.id), &[])
        .unwrap();
    b.s.settle_runs(|_| false).unwrap();
    let second =
        b.s.list_tasks(None, "", None)
            .unwrap()
            .into_iter()
            .filter(|t| t.plan == Some(id) && t.title.contains("Fix"))
            .count();
    assert_eq!(second, 2);
}

#[test]
fn a_reverted_card_stops_the_review_without_spending_a_round() {
    let mut b = Bench::new("plan-review-revert", Autonomy::Automatic);
    let mut wf = b.s.workflow("api").unwrap();
    wf.base_branch = "main".into();
    wf.changes.enabled = true;
    wf.review_rounds = 1;
    b.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let id = shared_bench_plan(&mut b, Some(Some(vec!["Reviewer".into()])), explicit_item());
    b.work("api#1", "f", "x\n");
    b.verdict("api#1", Verdict::Approve);
    b.merge();
    b.tick();
    let run = b.s.active_runs().unwrap().into_iter().find(|r| r.reference == "api#2").unwrap();

    // Revert the card merge in the plan branch during the review.
    let card = b.s.can_revert("api#1").unwrap();
    let commits = [card.commit.clone()];
    let message = revert::message("a", "api#1", &commits);
    let done = revert::revert(&b.repo, &commits, &card.target, &message).unwrap();
    b.s.finish_revert(&Actor::Human, "api#1", card.merge_id, &done, None).unwrap();
    assert_eq!(b.s.run(run.id).unwrap().state, kartaro_core::RunState::Cancelled);
    assert_eq!(b.s.task("api#2").unwrap().status, Status::Todo);
    assert_eq!(b.status("api#1"), Status::Backlog);

    // The card works again and enters the plan branch: the review restarts and spends its first round now.
    b.s.update_task(&Actor::Human, "api#1", TaskUpdate { status: Some(Status::Todo), ..Default::default() }).unwrap();
    b.work("api#1", "f", "z\n");
    b.verdict("api#1", Verdict::Approve);
    b.merge();
    b.tick();
    let run = b.s.active_runs().unwrap().into_iter().find(|r| r.reference == "api#2").unwrap();
    b.s.review_task(&Actor::Agent("codex".into()), "api#2", Verdict::Changes, "reverted fix", Some(run.id), &[])
        .unwrap();
    b.s.settle_runs(|_| false).unwrap();
    let fix =
        b.s.list_tasks(None, "", None)
            .unwrap()
            .into_iter()
            .find(|t| t.plan == Some(id) && t.title.contains("Fix"))
            .unwrap();
    assert_eq!(fix.status, Status::Todo);
}

#[test]
fn a_failed_plan_review_run_gives_the_failed_state() {
    let mut b = Bench::new("plan-review-failed", Autonomy::Automatic);
    let mut wf = b.s.workflow("api").unwrap();
    wf.base_branch = "main".into();
    wf.changes.enabled = true;
    b.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let id = shared_bench_plan(&mut b, Some(Some(vec!["Reviewer".into()])), explicit_item());
    b.work("api#1", "f", "x\n");
    b.verdict("api#1", Verdict::Approve);
    b.merge();
    b.tick();
    let run = b.s.active_runs().unwrap().into_iter().find(|r| r.reference == "api#2").unwrap();
    b.s.end_run(run.id, "exit 1").unwrap();
    b.s.settle_runs(|_| false).unwrap();
    assert_eq!(b.s.run(run.id).unwrap().state, kartaro_core::RunState::Failed);
    assert_eq!(b.s.plan_review_state(id).unwrap(), PlanReviewState::Failed);
}

#[test]
fn the_human_merge_finishes_the_plan_review_and_stops_its_run() {
    let mut b = Bench::new("plan-review-human-merge", Autonomy::Automatic);
    let mut wf = b.s.workflow("api").unwrap();
    wf.base_branch = "main".into();
    b.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let id = shared_bench_plan(&mut b, Some(Some(vec!["Reviewer".into()])), explicit_item());
    b.work("api#1", "f", "x\n");
    b.verdict("api#1", Verdict::Approve);
    b.merge();
    b.tick();
    let run = b.s.active_runs().unwrap().into_iter().find(|r| r.reference == "api#2").unwrap();
    let branch = b.s.can_merge_plan(id).unwrap();
    let merged = merge::merge(&b.repo, &branch.branch, "main", merge::MergeKind::Merge, "The plan").unwrap();
    b.s.finish_plan_merge(&Actor::Human, id, &merged, true).unwrap();
    assert_eq!(b.status("api#2"), Status::Done);
    assert_eq!(b.s.run(run.id).unwrap().state, kartaro_core::RunState::Cancelled);
    assert_eq!(b.s.run(run.id).unwrap().reason, "the plan merged");

    // A revert of the plan resets the review card to todo with no review.
    let plan_revert = b.s.can_revert_plan(id).unwrap();
    let message = revert::message("a", &format!("plan {id}"), &plan_revert.commits);
    let reverted = revert::revert(&b.repo, &plan_revert.commits, &plan_revert.target, &message).unwrap();
    b.s.finish_plan_revert(&Actor::Human, id, &plan_revert.merge_ids, &reverted, None).unwrap();
    assert_eq!(b.status("api#2"), Status::Todo);
    assert_eq!(b.s.plan_review_state(id).unwrap(), PlanReviewState::NoReview);
}

#[test]
fn a_new_card_after_the_approval_starts_a_new_review() {
    let mut b = Bench::new("plan-review-new-card", Autonomy::Automatic);
    let mut wf = b.s.workflow("api").unwrap();
    wf.base_branch = "main".into();
    b.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let id = shared_bench_plan(&mut b, Some(Some(vec!["Reviewer".into()])), explicit_item());
    b.work("api#1", "f", "x\n");
    b.verdict("api#1", Verdict::Approve);
    b.merge();
    b.tick();
    let old = b.s.active_runs().unwrap().into_iter().find(|r| r.reference == "api#2").unwrap();
    b.s.review_task(&Actor::Agent("codex".into()), "api#2", Verdict::Approve, "ok", Some(old.id), &[]).unwrap();
    b.s.settle_runs(|_| false).unwrap();
    assert_eq!(b.s.plan_review_state(id).unwrap(), PlanReviewState::Approved);

    // A new card invalidates the approval and stops the automatic merge.
    b.s.add_plan_card(&Actor::Human, id, "extra", "").unwrap();
    assert_eq!(b.status("api#2"), Status::Todo);
    assert_eq!(b.s.plan_review_state(id).unwrap(), PlanReviewState::NoReview);
    b.tick();
    b.merge();
    assert!(!b.repo.join("f").exists());
    assert_eq!(b.status("api#3"), Status::Todo);

    // The new card finishes: a new review round starts.
    b.work("api#3", "g", "y\n");
    b.verdict("api#3", Verdict::Approve);
    b.merge();
    b.tick();
    assert_eq!(b.status("api#2"), Status::Review);
    let new = b.s.active_runs().unwrap().into_iter().find(|r| r.reference == "api#2").unwrap();
    assert_ne!(new.id, old.id);
    assert_eq!(b.s.plan_review_state(id).unwrap(), PlanReviewState::InProgress);
}

/// The automatic merge of a card uses the options of the project (P-d20261231-2).
#[test]
fn an_automatic_merge_uses_the_method_and_the_deletion_of_the_project() {
    for (name, kind, delete, parents) in
        [("options-on", merge::MergeKind::Merge, true, 2), ("options-off", merge::MergeKind::Squash, false, 1)]
    {
        let mut b = Bench::new(name, Autonomy::Automatic);
        b.merge_options(kind, delete);
        let card = b.card("a");
        b.work(&card, "f", "x\n");
        b.verdict(&card, Verdict::Approve);
        b.merge();
        assert_eq!(b.status(&card), Status::Done);
        assert_eq!(git(&b.repo, &["log", "-1", "--format=%P", "main"]).split(' ').count(), parents);
        b.tick();
        assert_eq!(merge::branch_commit(&b.repo, "kartaro/api-1").is_none(), delete);
    }
}

/// A merge card in an automatic project merges into its own target, not into the base branch, and always
/// with a merge commit (P-d20261231).
#[test]
fn an_automatic_merge_card_merges_into_its_target() {
    let mut b = Bench::new("merge-card", Autonomy::Automatic);
    b.merge_options(merge::MergeKind::Squash, true);
    git(&b.repo, &["branch", "dev"]);
    git(&b.repo, &["checkout", "-q", "-b", "feat"]);
    commit(&b.repo, "f", "x\n");
    git(&b.repo, &["checkout", "-q", "main"]);
    // The base branch has a conflict with the source. The target has none, so the review starts.
    commit(&b.repo, "f", "main\n");
    let card = b.s.create_merge_card(&Actor::Human, "api", "feat", "dev", true).unwrap().reference;
    b.tick();
    let folder = PathBuf::from(b.last_run(&card).folder.unwrap());
    git(&folder, &["merge", "-q", "--no-ff", "-m", "merge", "feat"]);
    b.work(&card, "g", "y\n");
    b.verdict(&card, Verdict::Approve);
    b.merge();
    assert_eq!(b.status(&card), Status::Done);
    assert_eq!(b.s.last_merge("api", 1).unwrap().unwrap().target, "dev");
    assert_eq!(git(&b.repo, &["log", "-1", "--format=%P", "dev"]).split(' ').count(), 2);
    assert_eq!(git(&b.repo, &["show", "dev:f"]), "x");
    assert!(merge::branch_commit(&b.repo, "feat").is_none());
}
