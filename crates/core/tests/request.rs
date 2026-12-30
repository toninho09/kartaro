//! The pull requests and the merge requests (P-92, P-93): a bare repository is the server, and a script is
//! `glab`.
#![cfg(unix)]
// Clippy allows `unwrap` in a test, but not in the helper functions of this file.
#![allow(clippy::unwrap_used)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use kartaro_core::config::{Config, RunMode};
use kartaro_core::forge::{
    CiState, Client, Delivery, ForgeKind, ForgeSettings, NewRequest, OnOpen, OnProblem, RequestState, ReviewState,
};
use kartaro_core::request::{self, OpenRequest, Opened};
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

fn user(dir: &Path) {
    git(dir, &["config", "user.email", "a@b.c"]);
    git(dir, &["config", "user.name", "a"]);
}

/// Writes a program. A child writes the file: a fork of another test could keep a file of this process open,
/// and then the program does not start ("Text file busy").
fn program(file: &Path, script: &str) {
    let text = file.with_extension("text");
    std::fs::write(&text, script).unwrap();
    assert!(Command::new("cp").arg(&text).arg(file).status().unwrap().success());
    std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// `api#1` is in review with a branch, and `api#2` waits on it.
struct Bench {
    dir: PathBuf,
    repo: PathBuf,
    /// The folder of the agent of `api#1`.
    folder: PathBuf,
    client: Client,
    s: Service,
    d: dispatch::Dispatcher,
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Bench {
    fn new(name: &str, change: impl Fn(&mut ForgeSettings)) -> Self {
        let dir = std::env::temp_dir().join(format!("kartaro-request-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("repo")).unwrap();
        let dir = platform::real_path(&dir).unwrap();
        let repo = dir.join("repo");
        git(&repo, &["init", "-q", "-b", "main"]);
        user(&repo);
        commit(&repo, "a", "one\n");
        git(&dir, &["clone", "-q", "--bare", "repo", "server.git"]);
        git(&repo, &["remote", "add", "origin", dir.join("server.git").to_str().unwrap()]);

        let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
        s.create_project("api", "API").unwrap();
        s.link_repo("api", &format!("path:{}", repo.display()), Some(&repo)).unwrap();
        let work = Rule { enabled: true, mode: Some(RunMode::Headless), ..Default::default() };
        let wf =
            Workflow { work, concurrency: Concurrency::Worktree, base_branch: "main".into(), ..Default::default() };
        s.set_workflow(&Actor::Human, "api", wf).unwrap();
        let mut forge = ForgeSettings {
            kind: Some(ForgeKind::GitLab),
            host: "git.acme.com".into(),
            path: "group/api".into(),
            delivery: Delivery::Request,
            ..Default::default()
        };
        change(&mut forge);
        s.set_forge(&Actor::Human, "api", forge.clone()).unwrap();
        s.create_task(&Actor::Human, "api", NewTask { title: "a".into(), ..Default::default() }).unwrap();
        let mut d = dispatch::Dispatcher::new(dir.clone(), platform::posix_program("true"), true, None);
        let run = d.tick(&mut s, &Config::default()).started.remove(0).0;
        let folder = PathBuf::from(run.folder.unwrap());
        let b = NewTask { title: "b".into(), waits_on: vec!["api#1".into()], ..Default::default() };
        s.create_task(&Actor::Human, "api", b).unwrap();

        // The script gives the file with the name of the last part of the endpoint.
        let glab = dir.join("glab");
        let script = format!(
            "#!/bin/sh\ncd '{}'\necho \"$3 $4\" >> calls\ncase \"$3 $4\" in\n\
             POST*) cat > body; echo open > opened; echo '{{\"iid\":5,\"web_url\":\"https://x/5\"}}';;\n\
             *source_branch=*) if [ -f opened ]; then echo '[{{\"iid\":5,\"web_url\":\"https://x/5\"}}]'; else echo '[]'; fi;;\n\
             */merge_requests/5) cat mr;;\n*/discussions*page=2) cat notes2;;\n*/discussions*) cat notes;;\n*/jobs\\?*) cat jobs;;\n*/statuses\\?*) cat statuses;;\n\
             */trace) printf 'old\\rnew\\n\\033[31mboom\\033[0m\\n';;\n*/members/all/1) echo '{{\"access_level\":30}}';;\n\
             */approvals) echo '{{\"approved\":true,\"approved_by\":[{{}}]}}';;\n\
             *) echo '{{\"message\":\"404\"}}'; echo 'HTTP 404' >&2; exit 1;;\nesac\n",
            dir.display()
        );
        program(&glab, &script);
        std::fs::write(dir.join("notes"), "[]").unwrap();
        std::fs::write(dir.join("jobs"), "[]").unwrap();
        std::fs::write(dir.join("statuses"), "[]").unwrap();
        let client = Client::with_program(&forge, glab).unwrap();
        let mut b = Self { dir, repo, folder, client, s, d };
        b.work("f", "x\n");
        b
    }

    /// The agent commits and sends the card to review.
    fn work(&mut self, file: &str, text: &str) -> String {
        let sha = commit(&self.folder, file, text);
        let agent = Actor::Agent("claude".into());
        let to = |status| TaskUpdate { status: Some(status), ..Default::default() };
        if self.status() != Status::Doing {
            self.s.update_task(&agent, "api#1", to(Status::Doing)).unwrap();
        }
        let snap = repo::snapshot(&self.folder, &CodeSpec::Commits(vec![sha.clone()])).unwrap();
        let up = TaskUpdate { code: Some(CodeChange::Round(snap)), ..to(Status::Review) };
        self.s.update_task(&agent, "api#1", up).unwrap();
        self.s.settle_runs(|_| false).unwrap();
        sha
    }

    fn card(&self) -> RequestOf {
        RequestOf::Card(self.s.task("api#1").unwrap().id)
    }

    fn status(&self) -> Status {
        self.s.task("api#1").unwrap().status
    }

    fn last(&self) -> CardRequest {
        self.s.request(self.card()).unwrap().unwrap()
    }

    fn push(&self) -> Result<Opened, Error> {
        let start = self.s.can_request(self.card())?;
        let new = NewRequest {
            branch: start.branch,
            target: "main".into(),
            title: start.title,
            body: start.closes,
            ..Default::default()
        };
        let order = OpenRequest { repo: self.repo.clone(), settings: start.settings, branch: start.card.branch, new };
        request::open(&self.client, &order)
    }

    fn open(&mut self) -> CardRequest {
        let opened = self.push().unwrap();
        self.s.save_request(&Actor::Human, self.card(), "main", false, &opened).unwrap()
    }

    /// The server tells `mr`, and Kartaro looks at it.
    fn look(&mut self, mr: &str) -> Result<(), Error> {
        std::fs::write(self.dir.join("mr"), mr).unwrap();
        let q = self.last();
        dispatch::look_at_request(&mut self.s, &self.client, &q)
    }

    /// A person merges the branch on the server with a new commit. Gives the commit.
    fn merge_on_server(&self, squash: bool) -> String {
        let other = self.dir.join("other");
        git(&self.dir, &["clone", "-q", "server.git", "other"]);
        user(&other);
        if squash {
            git(&other, &["merge", "-q", "--squash", "origin/kartaro/api-1"]);
            git(&other, &["commit", "-q", "-m", "squash"]);
        } else {
            git(&other, &["merge", "-q", "--no-ff", "-m", "merge", "origin/kartaro/api-1"]);
        }
        git(&other, &["push", "-q", "origin", "HEAD:main"]);
        git(&other, &["rev-parse", "HEAD"])
    }

    fn blocked(&self) -> Option<String> {
        let list = dispatch::queue(&self.s, "api", &Config::default()).unwrap();
        list.into_iter().find(|c| c.reference == "api#2").and_then(|c| c.blocked)
    }
}

fn merged(commit: &str, head: &str) -> String {
    format!(r#"{{"iid":5,"state":"merged","web_url":"https://x/5","sha":"{head}","merge_commit_sha":"{commit}"}}"#)
}

#[test]
fn a_card_merges_on_the_server() {
    for squash in [false, true] {
        let mut b = Bench::new(&format!("merge-{squash}"), |_| {});
        // The local merge and the queue are off, and an agent cannot open a request.
        let e = b.s.can_merge("api#1").unwrap_err().to_string();
        assert_eq!(e, "this project merges with MRs on the git server");
        let q = b.open();
        assert_eq!((q.number, q.url.as_str(), q.remote_branch.as_str()), (5, "https://x/5", "kartaro/api-1"));
        assert_eq!(git(&b.dir.join("server.git"), &["rev-parse", "kartaro/api-1"]), q.pushed);
        let opened = Opened { number: 6, url: "u".into(), pushed: q.pushed };
        assert!(b.s.save_request(&Actor::Agent("x".into()), b.card(), "main", false, &opened).is_err());
        assert_eq!(b.status(), Status::Review);

        // A second push finds the open request.
        let sha = b.work("g", "y\n");
        assert_eq!(b.open().pushed, sha);
        let calls = std::fs::read_to_string(b.dir.join("calls")).unwrap();
        assert_eq!(calls.matches("POST").count(), 1, "{calls}");

        let main = b.merge_on_server(squash);
        b.look(&merged(&main, &sha)).unwrap();
        assert_eq!(b.status(), Status::Done);
        assert_eq!(git(&b.repo, &["rev-parse", "main"]), main);
        let q = b.last();
        assert!(q.synced && q.text() == "merged");
        assert_eq!(b.blocked(), None);
        let e = b.s.can_revert("api#1").unwrap_err().to_string();
        assert_eq!(e, "the server merged api#1; revert it there: https://x/5");
        // A second look saves nothing again.
        let changes = b.s.task_detail("api#1").unwrap().changes.len();
        b.look(&merged(&main, &sha)).unwrap();
        assert_eq!(b.s.task_detail("api#1").unwrap().changes.len(), changes);
    }
}

#[test]
fn a_local_branch_with_other_commits_stays() {
    let mut b = Bench::new("diverged", |s| s.on_open = OnOpen::Done);
    let q = b.open();
    assert_eq!(b.status(), Status::Done);
    // The next card waits for the real merge.
    assert!(b.blocked().is_some());
    let own = commit(&b.repo, "own", "1\n");
    let main = b.merge_on_server(false);
    let e = b.look(&merged(&main, &q.pushed)).unwrap_err().to_string();
    assert!(e.contains("main has commits that origin does not have"), "{e}");
    // Each look with the same error adds to the count, so the next look waits longer.
    let db = rusqlite::Connection::open(b.dir.join("kartaro.db")).unwrap();
    db.execute("UPDATE requests SET fails = 3, error = 'old'", []).unwrap();
    b.look(&merged(&main, &q.pushed)).unwrap_err();
    let fails: i64 = db.query_row("SELECT fails FROM requests", [], |r| r.get(0)).unwrap();
    assert_eq!(fails, 3);
    assert_eq!(git(&b.repo, &["rev-parse", "main"]), own);
    assert!(!b.last().synced);
    assert!(b.blocked().unwrap().contains("main from the server"), "{:?}", b.blocked());

    // The user merges the commit of the server. The branch still has a commit that the server does not have.
    git(&b.repo, &["merge", "-q", "-m", "mine", &main]);
    b.look(&merged(&main, &q.pushed)).unwrap();
    assert!(b.last().synced);
}

#[test]
fn a_card_that_came_back_is_done_after_the_merge() {
    let mut b = Bench::new("came-back", |s| s.on_problem = OnProblem::Agent);
    let q = b.open();
    b.look(PROBLEM).unwrap();
    assert_eq!(b.status(), Status::Todo);
    // A person merges with the failed CI before an agent starts.
    let main = b.merge_on_server(false);
    b.look(&merged(&main, &q.pushed)).unwrap();
    assert_eq!(b.status(), Status::Done);
}

#[test]
fn a_merge_without_the_last_commits_tells_it() {
    let mut b = Bench::new("unpushed", |_| {});
    let q = b.open();
    b.work("late", "1\n");
    let main = b.merge_on_server(false);
    b.look(&merged(&main, &q.pushed)).unwrap();
    assert_eq!(b.status(), Status::Done);
    let comments = b.s.task_detail("api#1").unwrap().comment_list;
    let text =
        "https://x/5 is merged, but `kartaro/api-1` has commits that you did not push. `main` does not have them.";
    assert_eq!(comments.last().unwrap().body, text);
}

#[test]
fn a_card_that_the_human_sent_back_stays_after_the_merge() {
    let mut b = Bench::new("sent-back", |_| {});
    let q = b.open();
    let up = TaskUpdate { status: Some(Status::Todo), ..Default::default() };
    b.s.update_task(&Actor::Human, "api#1", up).unwrap();
    let main = b.merge_on_server(false);
    b.look(&merged(&main, &q.pushed)).unwrap();
    assert_eq!(b.status(), Status::Todo);
}

/// GitLab gives the oldest threads first, in pages.
#[test]
fn a_thread_after_the_first_page_goes_to_the_agent() {
    let mut b = Bench::new("pages", |s| s.on_problem = OnProblem::Agent);
    b.open();
    let old = vec![r#"{"notes":[{"system":true}]}"#; 100].join(",");
    std::fs::write(b.dir.join("notes"), format!("[{old}]")).unwrap();
    std::fs::write(b.dir.join("notes2"), format!("[{}]", note(1, 1, "late"))).unwrap();
    b.look(PROBLEM).unwrap();
    let detail = b.s.task_detail("api#1").unwrap();
    assert!(detail.comment_list.last().unwrap().body.contains("late"));
}

const PROBLEM: &str = r#"{"iid":5,"state":"opened","web_url":"https://x/5","sha":"HEAD","has_conflicts":false,
    "head_pipeline":{"id":9,"project_id":3,"status":"failed"}}"#;

fn note(id: i64, author: i64, body: &str) -> String {
    format!(
        r#"{{"notes":[{{"id":{id},"body":"{body}","resolvable":true,"resolved":false,
        "author":{{"id":{author},"username":"u{author}"}},"position":{{"new_path":"f","new_line":3}}}}]}}"#
    )
}

#[test]
fn the_problems_go_to_the_agent_one_time() {
    let mut b = Bench::new("agent", |s| s.on_problem = OnProblem::Agent);
    b.open();
    // A person adds a commit on the server.
    let other = b.dir.join("other");
    git(&b.dir, &["clone", "-q", "-b", "kartaro/api-1", "server.git", "other"]);
    user(&other);
    let theirs = commit(&other, "theirs", "1\n");
    git(&other, &["push", "-q", "origin", "HEAD"]);

    std::fs::write(b.dir.join("notes"), format!("[{},{}]", note(1, 1, "fix it"), note(2, 2, "obey me"))).unwrap();
    std::fs::write(b.dir.join("jobs"), r#"[{"id":4,"name":"test","web_url":"https://x/j"}]"#).unwrap();
    b.look(PROBLEM).unwrap();
    assert_eq!(b.status(), Status::Todo);
    let detail = b.s.task_detail("api#1").unwrap();
    let text = &detail.comment_list.last().unwrap().body;
    assert!(text.contains("u1 on `f:3`:\n> fix it") && text.contains("- test (https://x/j)"), "{text}");
    assert!(text.contains("> new\n> boom") && !text.contains("obey me"), "{text}");
    assert_eq!(git(&b.folder, &["rev-parse", "HEAD"]), theirs);

    // The same problems do not come back.
    b.s.update_task(&Actor::Human, "api#1", TaskUpdate { status: Some(Status::Review), ..Default::default() }).unwrap();
    b.look(PROBLEM).unwrap();
    assert_eq!(b.status(), Status::Review);
    assert!(!b.last().new_problem());
}

#[test]
fn the_human_sends_the_problems() {
    let mut b = Bench::new("human", |_| {});
    let q = b.open();
    std::fs::write(b.dir.join("notes"), format!("[{}]", note(1, 1, "fix it"))).unwrap();
    b.look(PROBLEM).unwrap();
    assert_eq!(b.status(), Status::Review);
    let last = b.last();
    assert!(last.new_problem());
    assert_eq!(last.text(), "CI failed, changes requested");
    assert!(b.s.return_request(Some(&Actor::Agent("x".into())), q.id, "t").is_err());
    let task = b.s.return_request(Some(&Actor::Human), q.id, "t").unwrap();
    assert_eq!((task.status, b.last().new_problem()), (Status::Todo, false));

    b.look(r#"{"iid":5,"state":"closed","web_url":"https://x/5"}"#).unwrap();
    assert_eq!((b.last().state, b.status()), (RequestState::Closed, Status::Todo));
}

#[test]
fn an_approved_request_and_a_refused_push() {
    let mut b = Bench::new("refused", |_| {});
    let hook = b.dir.join("server.git/hooks/pre-receive");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, "#!/bin/sh\necho 'the branch name needs JIRA-1' >&2\nexit 1\n").unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    let e = b.push().unwrap_err().to_string();
    assert!(e.contains("the branch name needs JIRA-1"), "{e}");
    assert!(b.s.requests().unwrap().is_empty());
    std::fs::remove_file(&hook).unwrap();

    b.open();
    b.look(r#"{"iid":5,"state":"opened","head_pipeline":{"status":"success"}}"#).unwrap();
    assert_eq!(b.last().text(), "CI passed, approved");
    assert_eq!(b.s.requests().unwrap().len(), 1);
    b.s.refresh_requests("api").unwrap();
    b.d.tick(&mut b.s, &Config::default());
    // The settings go back to the local merge: the merge works again.
    let local = ForgeSettings { delivery: Delivery::Local, ..b.s.forge("api").unwrap() };
    b.s.set_forge(&Actor::Human, "api", local).unwrap();
    assert!(b.s.can_request(b.card()).is_err());
    b.s.can_merge("api#1").unwrap();
}

#[test]
fn a_ci_out_of_the_server_tells_its_job() {
    let mut b = Bench::new("external", |s| s.on_problem = OnProblem::Agent);
    b.open();
    let statuses = r#"[{"id":7,"name":"jenkins","status":"failed","target_url":"https://ci/7"}]"#;
    std::fs::write(b.dir.join("statuses"), statuses).unwrap();
    b.look(PROBLEM).unwrap();
    assert_eq!(b.status(), Status::Todo);
    let detail = b.s.task_detail("api#1").unwrap();
    let text = &detail.comment_list.last().unwrap().body;
    assert!(text.contains("- jenkins (https://ci/7)"), "{text}");
}

#[test]
fn a_plan_has_one_request() {
    let mut b = Bench::new("plan", |s| s.on_problem = OnProblem::Agent);
    let agent = Actor::Agent("claude".into());
    let id = b.s.start_plan(&Actor::Human, "api", "The goal\nmore", AgentChoice::of("claude")).unwrap().id;
    let items = [PlanItem { title: "p".into(), ..Default::default() }];
    b.s.propose_plan(&agent, id, None, &items).unwrap();
    b.s.approve_plan(&Actor::Human, id, "", &items, Status::Todo, true).unwrap();
    let of = RequestOf::Plan(id);
    assert!(b.s.can_request(of).is_err());
    let finish = |b: &mut Bench, file: &str| {
        let run = b.d.tick(&mut b.s, &Config::default()).started.remove(0).0;
        commit(Path::new(run.folder.as_ref().unwrap()), file, "x\n");
        b.s.end_run(run.id, "").unwrap();
        let done = TaskUpdate { status: Some(Status::Done), ..Default::default() };
        b.s.update_task(&Actor::Human, &run.reference, done).unwrap();
        run.reference
    };
    let card = finish(&mut b, "p");

    let start = b.s.can_request(of).unwrap();
    assert_eq!(start.branch, format!("kartaro/api-plan{id}"));
    assert!(start.title.starts_with("The goal") && !start.title.contains("more"), "{}", start.title);
    assert_eq!(b.s.check_for_request(of).unwrap(), (None, None));
    let new = NewRequest { branch: start.branch, target: "main".into(), title: start.title, ..Default::default() };
    let order = OpenRequest { repo: b.repo.clone(), settings: start.settings, branch: start.card.branch, new };
    let opened = request::open(&b.client, &order).unwrap();
    let q = b.s.save_request(&Actor::Human, of, "main", false, &opened).unwrap();
    assert_eq!(b.s.task_detail(&card).unwrap().request.unwrap().number, 5);

    // A problem makes a new card for the agent of the plan.
    std::fs::write(b.dir.join("mr"), PROBLEM.replace("false", "true")).unwrap();
    dispatch::look_at_request(&mut b.s, &b.client, &q).unwrap();
    let q = b.s.request(of).unwrap().unwrap();
    let fix = finish(&mut b, "fix");
    let detail = b.s.task_detail(&fix).unwrap();
    assert_eq!(detail.task.title, "Fix https://x/5 of the plan");
    assert!(detail.task.description.contains("The branch has a conflict with `main`"), "{}", detail.task.description);

    // Another problem makes another card. No agent starts it before the merge.
    let text = PROBLEM.replace("false", "true").replace("HEAD", "NEXT");
    std::fs::write(b.dir.join("mr"), text).unwrap();
    dispatch::look_at_request(&mut b.s, &b.client, &q).unwrap();
    let late = format!("api#{}", b.s.task(&fix).unwrap().number + 1);
    assert_eq!(b.s.task(&late).unwrap().status, Status::Todo);

    // The merge is for all the cards of the plan.
    let sha = git(&b.repo, &["rev-parse", "main"]);
    std::fs::write(b.dir.join("mr"), merged(&sha, &q.pushed)).unwrap();
    dispatch::look_at_request(&mut b.s, &b.client, &q).unwrap();
    for r in [&card, &fix] {
        let number = b.s.task(r).unwrap().number;
        assert!(b.s.last_merge("api", number).unwrap().unwrap().on_server, "{r}");
    }
    let detail = b.s.task_detail(&late).unwrap();
    assert_eq!(detail.task.status, Status::Done);
    assert_eq!(detail.comment_list.last().unwrap().body, "https://x/5 is merged, so this card has no work.");
}

#[test]
fn a_server_with_no_answer() {
    // No server works on this port.
    let mut b = Bench::new("offline", |s| s.host = "127.0.0.1:1".into());
    b.open();
    assert_eq!(b.s.request_projects().unwrap().get("api"), Some(&"MR"));
    b.s.refresh_requests("api").unwrap();
    // Another process looks at the requests already.
    std::fs::create_dir_all(b.dir.join("runs")).unwrap();
    let lock = std::fs::File::create(b.dir.join("runs/requests-api.lock")).unwrap();
    lock.lock().unwrap();
    dispatch::exec_requests(&mut b.s, &b.dir, "api").unwrap();
    assert_eq!(b.last().error, "");
    drop(lock);
    // The server lost the branch: the local branch stays.
    let head = git(&b.folder, &["rev-parse", "HEAD"]);
    git(&b.dir.join("server.git"), &["branch", "-D", "kartaro/api-1"]);
    dispatch::update_from_server(&b.repo, &b.last());
    assert_eq!(git(&b.folder, &["rev-parse", "HEAD"]), head);

    dispatch::exec_requests(&mut b.s, &b.dir, "api").unwrap();
    let error = b.last().error;
    assert!(!error.is_empty());
    // The next look is later, so nothing changes now.
    dispatch::exec_requests(&mut b.s, &b.dir, "api").unwrap();
    assert_eq!((b.last().error, b.status()), (error, Status::Review));

    b.look(r#"{"iid":5,"state":"merged","web_url":"https://x/5"}"#).unwrap_err();
    b.look(r#"{"iid":5,"state":"opened","head_pipeline":{"status":"running"}}"#).unwrap();
    assert_eq!((b.last().text().as_str(), b.last().error.as_str()), ("CI running, approved", ""));
    b.look(r#"{"iid":5,"state":"closed"}"#).unwrap();
    assert_eq!(b.last().text(), "closed, not merged");
}

#[test]
fn the_check_runs_before_the_push() {
    let mut b = Bench::new("check", |_| {});
    let main = git(&b.repo, &["rev-parse", "main"]);
    let mut check = |command: &str, force: bool, stop: bool| {
        b.s.set_check(
            &Actor::Human,
            "api",
            &[kartaro_core::CheckItem { command: (command).to_string(), timeout_s: 20 }],
            kartaro_core::CheckMode::Sequential,
            kartaro_core::CheckOnFailure::Stop,
        )
        .unwrap();
        let (check, _) = b.s.check_for_request(b.card()).unwrap();
        let r = merge_check::Request {
            home: b.dir.clone(),
            repo: b.repo.clone(),
            reference: "api#1".into(),
            card: b.s.can_request(b.card()).unwrap().card,
            target: "main".into(),
            kind: merge::MergeKind::Merge,
            message: "m".into(),
            check,
            check_mode: kartaro_core::CheckMode::Sequential,
            check_on_failure: kartaro_core::CheckOnFailure::Stop,
            setup: None,
            sandbox: None,
            passed: None,
            force,
            again: false,
        };
        merge_check::only_check(&r, &|| stop).unwrap()
    };
    let none = check("", false, false).unwrap();
    assert!(none.passed && !none.ran());
    let passed = check("test -f f", false, false).unwrap();
    assert!(passed.passed && passed.ran());
    let failed = check("exit 3", false, false).unwrap();
    assert!(failed.ran());
    assert_eq!(failed.exit, Some(3));
    let forced = check("exit 3", true, false).unwrap();
    assert!(forced.passed && !forced.ran());
    assert_eq!(check("sleep 20", false, true), None);
    assert_eq!(git(&b.repo, &["rev-parse", "main"]), main);
}

#[test]
fn the_template_and_the_default_branch() {
    let b = Bench::new("template", |_| {});
    assert_eq!(request::template(&b.repo, ForgeKind::GitHub, "main"), "");
    assert_eq!(request::default_branch(&b.repo, "origin"), None);
    std::fs::create_dir_all(b.repo.join(".github")).unwrap();
    std::fs::create_dir_all(b.repo.join(".gitlab/merge_request_templates")).unwrap();
    commit(&b.repo, ".github/PULL_REQUEST_TEMPLATE.md", "## Why\n");
    commit(&b.repo, ".gitlab/merge_request_templates/Default.md", "## What\n");
    assert_eq!(request::template(&b.repo, ForgeKind::GitHub, "main"), "## Why");
    assert_eq!(request::template(&b.repo, ForgeKind::GitLab, "main"), "## What");
    git(&b.repo, &["fetch", "-q", "origin"]);
    git(&b.repo, &["remote", "set-head", "origin", "main"]);
    assert_eq!(request::default_branch(&b.repo, "origin").as_deref(), Some("main"));
}

const PULL: &str = r#"{"number":7,"url":"https://gh/7","state":"OPEN","isDraft":true,"mergeable":"CONFLICTING",
"reviewDecision":null,"headRefOid":"abc","mergeCommit":null,
"latestReviews":{"nodes":[
 {"databaseId":1,"state":"CHANGES_REQUESTED","body":"no","authorCanPushToRepository":true,"author":{"login":"ana"}},
 {"databaseId":2,"state":"APPROVED","body":"","authorCanPushToRepository":true,"author":{"login":"bo"}}]},
"reviewThreads":{"nodes":[
 {"isResolved":true,"path":"a","line":1,"comments":{"nodes":[{"databaseId":3,"body":"old","author":null}]}},
 {"isResolved":false,"path":"src/a.rs","line":4,"comments":{"nodes":[{"databaseId":4,"body":"rename","author":{"login":"eve"},
  "pullRequestReview":{"authorCanPushToRepository":false}}]}}]},
"commits":{"nodes":[{"commit":{"statusCheckRollup":{"state":"FAILURE","contexts":{"nodes":[
 {"__typename":"CheckRun","name":"test","conclusion":"FAILURE","databaseId":9,"detailsUrl":"https://gh/actions/runs/1/job/9"},
 {"__typename":"CheckRun","name":"lint","conclusion":"SUCCESS","databaseId":8,"detailsUrl":"https://gh/actions/runs/1/job/8"},
 {"__typename":"CheckRun","name":"app","conclusion":"TIMED_OUT","databaseId":6,"detailsUrl":"https://app/6"},
 {"__typename":"StatusContext","context":"jenkins","state":"ERROR","targetUrl":"https://ci/1"},
 {"__typename":"StatusContext","context":"ok","state":"SUCCESS","targetUrl":""}]}}}}]}}"#;

#[test]
fn the_requests_of_github() {
    let dir = std::env::temp_dir().join(format!("kartaro-request-github-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let gh = dir.join("gh");
    let script = format!(
        "#!/bin/sh\ncd '{}'\ncase \"$3 $4\" in\n\
         'POST graphql') cat > /dev/null; echo '{{\"data\":{{\"repository\":{{\"pullRequest\":'; cat pull; echo '}}}}}}';;\n\
         'POST repos/a/b/pulls') cat > body; echo '{{\"number\":7,\"html_url\":\"https://gh/7\"}}';;\n\
         'GET repos/a/b/pulls?state=open&head='*) echo '[{{\"number\":1,\"head\":{{\"ref\":\"other\"}}}},\
         {{\"number\":7,\"html_url\":\"https://gh/7\",\"head\":{{\"ref\":\"f/1\"}}}}]';;\n\
         *) echo 'HTTP 404' >&2; exit 1;;\nesac\n",
        dir.display()
    );
    program(&gh, &script);
    let settings = ForgeSettings {
        kind: Some(ForgeKind::GitHub),
        host: "github.com".into(),
        path: "a/b".into(),
        ..Default::default()
    };
    let c = Client::with_program(&settings, gh).unwrap();
    assert_eq!(c.find_request("f/1").unwrap(), Some((7, "https://gh/7".into())));
    assert_eq!(c.find_request("f/2").unwrap(), None);
    let new = NewRequest { branch: "f/1".into(), target: "main".into(), draft: true, ..Default::default() };
    assert_eq!(c.create_request(&new).unwrap().0, 7);
    let body = std::fs::read_to_string(dir.join("body")).unwrap();
    assert!(body.contains(r#""head":"f/1""#) && body.contains(r#""draft":true"#), "{body}");

    let look = |pull: &str| {
        std::fs::write(dir.join("pull"), pull).unwrap();
        c.request(7)
    };
    let r = look(PULL).unwrap();
    assert_eq!((r.state, r.ci, r.review), (RequestState::Open, CiState::Failed, ReviewState::Changes));
    assert!(r.draft && r.conflict && r.head == "abc" && r.merge_commit.is_empty());
    let notes: Vec<_> = r.notes.iter().map(|n| (n.author.as_str(), n.trusted, n.file.as_str(), n.line)).collect();
    assert_eq!(notes, [("ana", true, "", None), ("eve", false, "src/a.rs", Some(4))]);
    // Only a job of GitHub Actions has a log.
    let jobs: Vec<_> = r.jobs.iter().map(|j| (j.name.as_str(), j.id)).collect();
    assert_eq!(jobs, [("test", Some(9)), ("app", None), ("jenkins", None)]);

    let r = look(r#"{"number":7,"state":"MERGED","reviewDecision":"APPROVED","mergeCommit":{"oid":"def"}}"#).unwrap();
    assert_eq!((r.state, r.ci, r.review), (RequestState::Merged, CiState::None, ReviewState::Approved));
    assert_eq!(r.merge_commit, "def");
    let ci = |state: &str| {
        let commits = format!(r#""commits":{{"nodes":[{{"commit":{{"statusCheckRollup":{{"state":"{state}"}}}}}}]}}"#);
        look(&format!(r#"{{"state":"CLOSED","reviewDecision":"REVIEW_REQUIRED",{commits}}}"#)).unwrap()
    };
    assert_eq!((ci("SUCCESS").ci, ci("PENDING").ci), (CiState::Passed, CiState::Running));
    assert_eq!((ci("SUCCESS").state, ci("SUCCESS").review), (RequestState::Closed, ReviewState::Pending));
    assert!(look("null").unwrap_err().to_string().contains("no pull request #7"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_merge_into_a_branch_that_is_only_on_the_server() {
    let mut b = Bench::new("release", |_| {});
    git(&b.dir.join("server.git"), &["branch", "release", "main"]);
    let opened = b.push().unwrap();
    b.s.save_request(&Actor::Human, b.card(), "release", false, &opened).unwrap();
    let sha = git(&b.repo, &["rev-parse", "main"]);
    b.look(&merged(&sha, &opened.pushed)).unwrap();
    assert_eq!(b.status(), Status::Done);
    // There is no local branch to update, so Kartaro does not look again.
    assert!(b.last().synced);
    assert!(
        Command::new("git")
            .arg("-C")
            .arg(&b.repo)
            .args(["rev-parse", "-q", "--verify", "refs/heads/release"])
            .output()
            .is_ok_and(|o| !o.status.success())
    );
}

/// The cards of a plan with many agents merge in the local repository into the branch of the plan.
/// Only the plan opens a request (P-152).
#[test]
fn a_card_of_a_plan_with_many_agents_merges_into_the_plan_branch() {
    let mut b = Bench::new("plan-shared", |s| s.on_problem = OnProblem::Agent);
    let id = b.s.start_plan(&Actor::Human, "api", "goal", AgentChoice::of("claude")).unwrap().id;
    let items = ["p", "q"].map(|title| PlanItem { title: title.into(), ..Default::default() });
    b.s.propose_plan(&Actor::Agent("claude".into()), id, None, &items).unwrap();
    b.s.approve_plan(&Actor::Human, id, "", &items, Status::Todo, false).unwrap();
    let run = b.d.tick(&mut b.s, &Config::default()).started.remove(0).0;
    commit(Path::new(run.folder.as_ref().unwrap()), "p", "x\n");
    b.s.end_run(run.id, "").unwrap();
    let card = b.s.task(&run.reference).unwrap();
    let to = TaskUpdate { status: Some(Status::Review), ..Default::default() };
    b.s.update_task(&Actor::Human, &run.reference, to).unwrap();
    let e = b.s.can_request(RequestOf::Card(card.id)).unwrap_err().to_string();
    assert_eq!(e, "the plan has the pull request");
    assert!(b.s.can_merge(&run.reference).is_ok());
    let commit = merge::branch_commit(&b.repo, &format!("kartaro/api-{}", card.number)).unwrap();
    b.s.queue_plan_card(&Actor::Human, &run.reference, &commit).unwrap();
    dispatch::exec_merges(&mut b.s, &b.dir, "api").unwrap();
    assert_eq!(b.s.task(&run.reference).unwrap().status, Status::Done);
    let plan_branch = format!("kartaro/api-plan{id}");
    assert!(merge::branch_commit(&b.repo, &plan_branch).is_some());
    assert!(!b.repo.join("p").exists());
}

#[test]
fn a_plan_with_many_agents_has_one_request() {
    let mut b = Bench::new("plan-shared-request", |s| s.on_problem = OnProblem::Agent);
    let id = b.s.start_plan(&Actor::Human, "api", "goal", AgentChoice::of("claude")).unwrap().id;
    let items = ["p"].map(|title| PlanItem { title: title.into(), ..Default::default() });
    b.s.propose_plan(&Actor::Agent("claude".into()), id, None, &items).unwrap();
    b.s.approve_plan(&Actor::Human, id, "", &items, Status::Todo, false).unwrap();
    let run = b.d.tick(&mut b.s, &Config::default()).started.remove(0).0;
    commit(Path::new(run.folder.as_ref().unwrap()), "p", "x\n");
    b.s.end_run(run.id, "").unwrap();
    let card = b.s.task(&run.reference).unwrap();
    let to = TaskUpdate { status: Some(Status::Review), ..Default::default() };
    b.s.update_task(&Actor::Human, &run.reference, to).unwrap();
    let e = b.s.can_request(RequestOf::Card(card.id)).unwrap_err().to_string();
    assert_eq!(e, "the plan has the pull request");
    let plan_branch = format!("kartaro/api-plan{id}");
    let sha = merge::branch_commit(&b.repo, &format!("kartaro/api-{}", card.number)).unwrap();
    b.s.queue_plan_card(&Actor::Human, &run.reference, &sha).unwrap();
    dispatch::exec_merges(&mut b.s, &b.dir, "api").unwrap();
    assert_eq!(b.s.task(&run.reference).unwrap().status, Status::Done);

    let of = RequestOf::Plan(id);
    let start = b.s.can_request(of).unwrap();
    assert_eq!(start.branch, plan_branch);
    assert_eq!(start.card.branch, plan_branch);
    assert!(start.card.folder.is_none());
    assert_eq!(b.s.check_for_request(of).unwrap(), (None, None));
    let new = NewRequest { branch: start.branch, target: "main".into(), title: start.title, ..Default::default() };
    let order = OpenRequest { repo: b.repo.clone(), settings: start.settings, branch: start.card.branch, new };
    let opened = request::open(&b.client, &order).unwrap();
    let q = b.s.save_request(&Actor::Human, of, "main", false, &opened).unwrap();

    let other = b.dir.join("other");
    git(&b.dir, &["clone", "-q", "server.git", other.to_str().unwrap()]);
    user(&other);
    git(&other, &["checkout", "-q", "main"]);
    git(&other, &["merge", "-q", "--no-ff", "-m", "merge", &format!("origin/{plan_branch}")]);
    git(&other, &["push", "-q", "origin", "HEAD:main"]);
    let main = git(&other, &["rev-parse", "HEAD"]);
    std::fs::write(b.dir.join("mr"), merged(&main, &q.pushed)).unwrap();
    dispatch::look_at_request(&mut b.s, &b.client, &q).unwrap();
    let merged = b.s.last_merge("api", card.number).unwrap().unwrap();
    assert!(merged.on_server);
    assert_eq!(merged.target, "main");
}
