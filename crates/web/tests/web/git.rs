//! The git work of the human, with real repositories. A bare repository is the git server, and a script is `glab`.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use axum::body::BodyDataStream;
use kartaro_core::config::{Config, RunMode};
use kartaro_core::dispatch::Dispatcher;
use kartaro_core::forge::{Client, Delivery, ForgeKind, ForgeSettings};
use serde_json::Value;

use super::*;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn commit(dir: &Path, file: &str, text: &str) {
    std::fs::write(dir.join(file), text).unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", file]);
}

/// The project `api` with a repository on the branch `main`, which has the file `a`. `api#1` is in Todo.
async fn bench(name: &str) -> (Bench, PathBuf) {
    let mut b = Bench::login(name).await;
    let up = TaskUpdate {
        title: Some("Title".into()),
        description: Some("The description".into()),
        status: Some(Status::Todo),
        ..Default::default()
    };
    b.s.update_task(&Actor::Human, "api#1", up).unwrap();
    let repo = b.dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let repo = platform::real_path(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.email", "a@b.c"]);
    git(&repo, &["config", "user.name", "a"]);
    git(&repo, &["config", "commit.gpgsign", "false"]);
    commit(&repo, "a", "one\n");
    b.s.link_repo("api", &format!("path:{}", repo.display()), Some(&repo)).unwrap();
    let work = Rule { enabled: true, mode: Some(RunMode::Headless), ..Default::default() };
    let wf = Workflow { work, concurrency: Concurrency::Worktree, base_branch: "main".into(), ..Default::default() };
    b.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    (b, repo)
}

/// The agent of the workflow works on the next card, and commits `text` in `file` of its worktree. Gives the worktree.
fn work(b: &mut Bench, file: &str, text: &str, end: Status) -> PathBuf {
    let mut d = Dispatcher::new(b.dir.clone(), platform::posix_program("true"), true, None);
    let run = d.tick(&mut b.s, &Config::default()).started.remove(0).0;
    let folder = PathBuf::from(run.folder.unwrap());
    commit(&folder, file, text);
    b.s.end_run(run.id, "").unwrap();
    b.s.update_task(&Actor::Human, &run.reference, TaskUpdate { status: Some(end), ..Default::default() }).unwrap();
    folder
}

/// The dispatcher removes the worktrees of the work that is merged.
fn close_worktrees(b: &mut Bench) {
    let mut d = Dispatcher::new(b.dir.clone(), platform::posix_program("true"), true, None);
    assert!(d.tick(&mut b.s, &Config::default()).started.is_empty());
}

fn todo(b: &mut Bench, title: &str) {
    let new = NewTask { title: title.into(), status: Some(Status::Todo), ..Default::default() };
    b.s.create_task(&Actor::Human, "api", new).unwrap();
}

/// The messages for an open page.
struct News(BodyDataStream);

impl News {
    async fn new(b: &Bench) -> Self {
        let response = b.router.clone().oneshot(b.request("/events")).await.unwrap();
        Self(response.into_body().into_data_stream())
    }

    /// The end of the next long work.
    async fn next(&mut self) -> Value {
        loop {
            let part = tokio::time::timeout(Duration::from_secs(20), self.0.next()).await.unwrap().unwrap().unwrap();
            let text = String::from_utf8(part.to_vec()).unwrap();
            if let Some((_, data)) = text.split_once("event: reply\ndata: ") {
                return serde_json::from_str(data.lines().next().unwrap()).unwrap();
            }
        }
    }
}

/// The value of a field of a dialog.
fn field(page: &str, name: &str) -> String {
    let (_, rest) = page.split_once(&format!("name=\"{name}\" value=\"")).unwrap_or_else(|| panic!("{name}: {page}"));
    rest.split('"').next().unwrap().to_string()
}

const CARD: (&str, &str) = ("card", "api#1");
const MAIN: (&str, &str) = ("target", "main");

/// The values of the merge dialog of `api#1`, for the code that the dialog shows now.
async fn choice(b: &Bench) -> String {
    field(&b.get("/layer/merge?card=api%231").await.text, "commit")
}

fn merge<'a>(commit: &'a str, action: &'a str) -> Vec<(&'a str, &'a str)> {
    let texts = [("kind", "merge"), ("message", "The merge"), ("delete_branch", "true")];
    [CARD, MAIN, ("commit", commit), ("action", action)].into_iter().chain(texts).collect()
}

#[tokio::test]
async fn a_card_merges_and_the_pages_get_the_end() {
    let (mut b, repo) = bench("git-merge").await;
    let folder = work(&mut b, "f", "x\n", Status::Review);
    let page = b.get("/p/api?view=review").await.text;
    assert!(page.contains("Approve and merge…") && page.contains("data-can-queue"), "{page}");
    assert!(b.get("/p/api/1").await.text.contains("Approve and merge…"));
    // The approval needs the choices of the merge.
    let layer = b.done("/do/approve", &[CARD]).await["layer"].as_str().unwrap().to_string();
    assert_eq!(layer, "/layer/merge?card=api%231");
    let page = b.get(&layer).await.text;
    for text in ["kartaro/api-1", "No conflict. 1 commit, 1 file", "Title (api#1)", "Approve without merge", "Squash"] {
        assert!(page.contains(text), "{text}: {page}");
    }
    assert!(!page.contains("data-busy") && !page.contains("Merge anyway"), "{page}");

    // The page is older than the branch: the human did not see the new code.
    let old = field(&page, "commit");
    commit(&folder, "g", "y\n");
    for action in ["merge", "force"] {
        let error = b.refused("/do/merge", &merge(&old, action)).await;
        assert!(error.contains("has other commits now"), "{error}");
    }
    let new = choice(&b).await;
    assert_eq!(new, git(&repo, &["rev-parse", "kartaro/api-1"]));
    for (name, value) in [("target", "none"), ("kind", "rebase"), ("message", " "), ("action", "x")] {
        let mut values = merge(&new, "merge");
        values.iter_mut().filter(|(own, _)| *own == name).for_each(|(_, own)| *own = value);
        if name != "message" {
            b.refused("/do/merge", &values).await;
        }
    }

    std::fs::write(b.dir.join("config.toml"), "[gui]\ncelebrations = true\n").unwrap();
    let mut news = News::new(&b).await;
    let cookie = b.post(TOKEN, "http").await.header("set-cookie").split(';').next().unwrap().to_string();
    let own = std::mem::replace(&mut b.cookie, cookie);
    let mut other = News::new(&b).await;
    b.cookie = own;
    assert_eq!(b.done("/do/merge", &merge(&new, "merge")).await["stay"], true);
    let end = news.next().await;
    let expected = serde_json::json!({
        "toast": "Merged api#1 into main", "close": "api#1", "job": "merge api#1", "done": true, "celebrate": true
    });
    assert_eq!(end, expected);
    // The message is for the human who merged. The other pages only close the dialog.
    assert_eq!(other.next().await, serde_json::json!({ "job": "merge api#1", "done": true }));
    assert_eq!(b.s.task("api#1").unwrap().status, Status::Done);
    assert_eq!(git(&repo, &["log", "-1", "--format=%s", "main"]), "The merge");
    assert!(repo.join("g").exists());

    let error = b.refused("/do/merge", &merge(&new, "merge")).await;
    assert!(error.contains("has no branch in Review now"), "{error}");
    assert_eq!(b.get(&layer).await.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn a_check_fails_stops_and_the_human_can_force_the_merge() {
    let (mut b, repo) = bench("git-check").await;
    work(&mut b, "f", "x\n", Status::Review);
    b.s.set_check(&Actor::Human, "api", "echo broken; exit 3", 20).unwrap();
    let main = git(&repo, &["rev-parse", "main"]);
    let mut news = News::new(&b).await;
    let commit = choice(&b).await;
    b.done("/do/merge", &merge(&commit, "merge")).await;
    let end = news.next().await;
    assert!(end["failed"].as_str().unwrap().starts_with("api#1 did not merge: "), "{end}");
    assert!(end.get("done").is_none(), "{end}");
    let page = b.get("/layer/merge?card=api%231").await.text;
    for text in ["The merged code fails", "broken", "Merge anyway", "Ask the agent to fix"] {
        assert!(page.contains(text), "{text}: {page}");
    }
    assert!(!page.contains("Add to queue"), "{page}");

    // A check that works: the dialog shows it, and the same merge cannot start two times.
    b.s.set_check(&Actor::Human, "api", "sleep 20", 30).unwrap();
    b.done("/do/merge", &merge(&commit, "merge")).await;
    let page = b.get("/layer/merge?card=api%231").await.text;
    for text in ["data-busy", "data-seconds", "Stop the check", "Checking…", "You can close this dialog"] {
        assert!(page.contains(text), "{text}: {page}");
    }
    assert!(!page.contains("The merged code fails"), "{page}");
    assert!(b.refused("/do/merge", &merge(&commit, "merge")).await.contains("works on it already"));
    b.done("/do/stop", &[("job", "merge api#1")]).await;
    assert_eq!(news.next().await["toast"], "Stopped the check. api#1 did not merge.");
    assert!(b.refused("/do/stop", &[("job", "merge api#1")]).await.contains("ended already"));
    assert_eq!(git(&repo, &["rev-parse", "main"]), main);

    b.s.set_check(&Actor::Human, "api", "exit 3", 20).unwrap();
    b.done("/do/merge", &merge(&commit, "force")).await;
    assert_eq!(news.next().await["done"], true);
    assert_ne!(git(&repo, &["rev-parse", "main"]), main);
}

#[tokio::test]
async fn the_agent_gets_a_conflict_and_a_failed_check() {
    let (mut b, repo) = bench("git-conflict").await;
    work(&mut b, "a", "two\n", Status::Review);
    let error = b.refused("/do/merge", &merge("", "fix")).await;
    assert!(error.contains("has no problem to fix now"), "{error}");
    commit(&repo, "a", "three\n");
    let page = b.get("/layer/merge?card=api%231").await.text;
    assert!(page.contains("Conflict with main in 1 file") && page.contains("Ask the agent to fix"), "{page}");
    assert!(!page.contains("Approve and merge</button>") && !page.contains("Add to queue"), "{page}");
    b.done("/do/merge", &merge("", "fix")).await;
    let d = b.s.task_detail("api#1").unwrap();
    assert_eq!(d.task.status, Status::Todo);
    assert!(d.comment_list.iter().any(|c| c.body.contains("conflict") && c.body.contains('a')), "{:?}", d.comment_list);
}

#[tokio::test]
async fn the_queue_takes_the_cards_with_the_code_that_the_human_saw() {
    let (mut b, _) = bench("git-queue").await;
    work(&mut b, "f", "x\n", Status::Review);
    todo(&mut b, "Two");
    let folder = work(&mut b, "g", "y\n", Status::Review);
    todo(&mut b, "Three");

    // One card, from its dialog.
    let commit_1 = choice(&b).await;
    let reply = b.done("/do/merge", &merge(&commit_1, "queue")).await;
    assert_eq!(reply["toast"], "Added api#1 to the merge queue");
    let page = b.get("/p/api/1").await.text;
    assert!(page.contains("Remove from queue") && page.contains("Merge queue: number 1, into main"), "{page}");
    b.done("/do/unqueue", &[CARD]).await;
    assert!(b.s.merge_queue().unwrap().is_empty());

    // The selected cards. A card with no branch stays out.
    let page = b.get("/layer/queue?cards=api%232,api%231,api%233").await.text;
    for text in ["1 card not in Review with a branch: left out", "Approve and merge 2 cards", "Delete the branches"] {
        assert!(page.contains(text), "{text}: {page}");
    }
    assert!(!page.contains("data-live"), "{page}");
    let orders = field(&page, "orders");
    assert!(orders.starts_with(&format!("api#1={commit_1},api#2=")), "{orders}");
    commit(&folder, "h", "z\n");
    let values = [("orders", orders.as_str()), MAIN, ("kind", "squash")];
    assert_eq!(b.done("/do/queue", &values).await["toast"], "Added 2 cards to the merge queue");
    let queue = b.s.merge_queue().unwrap();
    assert_eq!(queue.iter().map(|q| q.reference.as_str()).collect::<Vec<_>>(), ["api#1", "api#2"]);

    // The dialog keeps the cards with an error.
    let values = [("orders", "api#1=x,api#3=y"), MAIN, ("kind", "merge")];
    let reply = b.done("/do/queue", &values).await;
    assert_eq!((&reply["stay"], &reply["layer"]), (&true.into(), &"/layer/queue?cards=api%233&target=main".into()));
    assert!(reply["error"].as_str().is_some_and(|e| !e.is_empty()), "{reply}");
    b.refused("/do/queue", &[("orders", "api#3=y"), MAIN, ("kind", "merge")]).await;
    assert_eq!(b.get("/layer/queue?cards=api%233").await.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn a_merge_reverts() {
    let (mut b, repo) = bench("git-revert").await;
    work(&mut b, "f", "x\n", Status::Review);
    assert_eq!(b.get("/layer/revert?card=api%231").await.status, StatusCode::UNPROCESSABLE_ENTITY);
    let mut news = News::new(&b).await;
    let commit = choice(&b).await;
    b.done("/do/merge", &merge(&commit, "merge")).await;
    assert_eq!(news.next().await["done"], true);
    assert!(b.get("/p/api/1").await.text.contains("Revert…"));
    let page = b.get("/layer/revert?card=api%231").await.text;
    let merge_commit = git(&repo, &["rev-parse", "--short=7", "main"]);
    for text in ["Revert api#1", merge_commit.as_str(), "Reason (optional)", "Commit message"] {
        assert!(page.contains(text), "{text}: {page}");
    }
    let merges = field(&page, "merges");
    let values = |merges| [CARD, ("message", "Back"), ("reason", "It is slow"), ("merges", merges)];
    assert!(b.refused("/do/revert", &values("99")).await.contains("the merges of api#1 changed"));
    // The error of a long work comes in its message.
    b.done("/do/revert", &values(&merges)).await;
    let end = news.next().await;
    assert!(end["error"].as_str().unwrap().contains("still open") && end.get("done").is_none(), "{end}");
    close_worktrees(&mut b);
    b.done("/do/revert", &values(&merges)).await;
    let end = news.next().await;
    assert_eq!((&end["toast"], &end["done"]), (&"Reverted api#1 in main".into(), &true.into()), "{end}");
    assert!(!repo.join("f").exists());
    assert_eq!(git(&repo, &["log", "-1", "--format=%s", "main"]), "Back");
    let d = b.s.task_detail("api#1").unwrap();
    assert_ne!(d.task.status, Status::Done);
    assert!(d.comment_list.iter().any(|c| c.body.contains("It is slow")), "{:?}", d.comment_list);
    assert!(!b.get("/p/api/1").await.text.contains("Revert…"));
}

#[tokio::test]
async fn a_plan_merges_and_reverts() {
    let (mut b, repo) = bench("git-plan").await;
    b.s.update_task(&Actor::Human, "api#1", TaskUpdate { status: Some(Status::Backlog), ..Default::default() })
        .unwrap();
    let id = b.s.start_plan(&Actor::Human, "api", "The goal", AgentChoice::of("claude")).unwrap().id;
    let items = [PlanItem { title: "a".into(), ..Default::default() }];
    b.s.propose_plan(&Actor::Agent("claude".into()), id, None, &items).unwrap();
    b.s.approve_plan(&Actor::Human, id, "", &items, Status::Todo, true).unwrap();
    work(&mut b, "a", "two\n", Status::Done);
    let (id, layer) = (id.to_string(), format!("/layer/merge?plan={id}"));
    let mut news = News::new(&b).await;
    let page = b.get(&layer).await.text;
    assert!(page.contains("Merge the plan") && page.contains("The goal"), "{page}");
    assert!(!page.contains("Approve without merge") && !page.contains("Add to queue"), "{page}");

    // The fix of a plan is a new card.
    commit(&repo, "a", "three\n");
    let commit = field(&b.get(&layer).await.text, "commit");
    let values = |action| {
        let own = [("plan", id.as_str()), MAIN, ("kind", "merge"), ("message", "The plan")];
        own.into_iter().chain([("commit", commit.as_str()), ("action", action)]).collect::<Vec<_>>()
    };
    let reply = b.done("/do/merge", &values("fix")).await;
    let fix = reply["toast"].as_str().unwrap().strip_prefix("Created ").unwrap().to_string();
    b.s.delete_task(&Actor::Human, &fix).unwrap();
    git(&repo, &["reset", "-q", "--hard", "HEAD~1"]);

    b.done("/do/merge", &values("merge")).await;
    let end = news.next().await;
    assert!(end["done"] == true && end.get("close").is_none(), "{end}");
    assert_eq!(std::fs::read_to_string(repo.join("a")).unwrap(), "two\n");
    let page = b.get(&format!("/layer/revert?plan={id}")).await.text;
    let merges = field(&page, "merges");
    close_worktrees(&mut b);
    b.done("/do/revert", &[("plan", &id), ("message", "Back"), ("merges", &merges)]).await;
    assert_eq!(news.next().await["done"], true);
    assert_eq!(std::fs::read_to_string(repo.join("a")).unwrap(), "one\n");
}

/// The project delivers with merge requests.
fn server(b: &mut Bench, repo: &Path) {
    git(&b.dir, &["clone", "-q", "--bare", "repo", "server.git"]);
    git(repo, &["remote", "add", "origin", b.dir.join("server.git").to_str().unwrap()]);
    let forge = ForgeSettings {
        kind: Some(ForgeKind::GitLab),
        host: "git.acme.com".into(),
        path: "group/api".into(),
        delivery: Delivery::Request,
        ..Default::default()
    };
    b.s.set_forge(&Actor::Human, "api", forge).unwrap();
    let script = format!(
        "#!/bin/sh\ncd '{}'\ncase \"$3 $4\" in\n\
         POST*) cat > body; echo '{{\"iid\":5,\"web_url\":\"https://x/merge_requests/5\"}}';;\n\
         *source_branch=*) echo '[]';;\n\
         *issues\\?*) echo \"$4\" >> asked; cat issues 2>/dev/null || {{ echo 'HTTP 500' >&2; exit 1; }};;\n\
         *issues/*) cat \"issue-${{4##*/}}\";;\n\
         *) echo '{{\"message\":\"404\"}}'; echo 'HTTP 404' >&2; exit 1;;\nesac\n",
        b.dir.display()
    );
    // A child writes the program: a fork of another test could keep a file of this process open.
    let (text, program) = (b.dir.join("glab.text"), b.dir.join("glab"));
    std::fs::write(&text, script).unwrap();
    assert!(Command::new("cp").arg(&text).arg(&program).status().unwrap().success());
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let client = Arc::new(move |settings: &ForgeSettings| Client::with_program(settings, program.clone()));
    let exe = platform::posix_program("true");
    b.router = kartaro_web::router_with(&b.dir.join("kartaro.db"), &b.dir, TOKEN.into(), computer(&b.dir, exe, client))
        .unwrap();
}

#[tokio::test]
async fn a_card_goes_to_the_git_server() {
    let (mut b, repo) = bench("git-request").await;
    server(&mut b, &repo);
    work(&mut b, "f", "x\n", Status::Review);
    b.cookie = b.post(TOKEN, "http").await.header("set-cookie").split(';').next().unwrap().to_string();
    let page = b.get("/p/api?view=review").await.text;
    assert!(page.contains("Approve and open MR…") && !page.contains("data-can-queue"), "{page}");
    let layer = b.done("/do/approve", &[CARD]).await["layer"].as_str().unwrap().to_string();
    assert_eq!(layer, "/layer/request?card=api%231");
    let page = b.get(&layer).await.text;
    for text in ["Title (api#1)", "The description", "Draft", "Squash the commits", "git.acme.com"] {
        assert!(page.contains(text), "{text}: {page}");
    }
    let commit = field(&page, "commit");
    let values = |commit, action| {
        [CARD, MAIN, ("title", "The title"), ("body", "The text"), ("commit", commit), ("action", action)]
    };
    assert!(b.refused("/do/request", &values("old", "send")).await.contains("has other commits now"));

    let mut news = News::new(&b).await;
    b.s.set_check(&Actor::Human, "api", "echo broken; exit 3", 20).unwrap();
    b.done("/do/request", &values(&commit, "send")).await;
    let end = news.next().await;
    assert!(end["failed"].as_str().unwrap().starts_with("api#1 was not pushed: "), "{end}");
    let page = b.get(&layer).await.text;
    assert!(page.contains("broken") && page.contains("Push anyway"), "{page}");
    b.s.set_check(&Actor::Human, "api", "sleep 20", 30).unwrap();
    b.done("/do/request", &values(&commit, "send")).await;
    assert!(b.get(&layer).await.text.contains("Working…"));
    b.done("/do/stop", &[("job", "request api#1")]).await;
    assert_eq!(news.next().await["toast"], "Stopped the check. api#1 was not pushed.");
    assert!(!git(&b.dir.join("server.git"), &["branch"]).contains("kartaro"));

    b.s.set_check(&Actor::Human, "api", "exit 3", 20).unwrap();
    b.done("/do/request", &values(&commit, "force")).await;
    let end = news.next().await;
    assert_eq!(
        (&end["toast"], &end["done"]),
        (&"api#1 is on the server: https://x/merge_requests/5".into(), &true.into()),
        "{end}"
    );
    assert!(std::fs::read_to_string(b.dir.join("body")).unwrap().contains(r#""title":"The title""#));

    // The request is open: the dialog has no fields now, and the card shows its state.
    let page = b.get(&layer).await.text;
    assert!(!page.contains("name=\"title\"") && page.contains("name=\"target\" value=\"main\""), "{page}");
    let page = b.get("/p/api/1").await.text;
    for text in ["Merge request", "MR !5", "https://x/merge_requests/5", "Open in the browser", "Push changes…"] {
        assert!(page.contains(text), "{text}: {page}");
    }
    let id = b.s.requests().unwrap().into_values().next().unwrap().id.to_string();
    b.done("/do/request-refresh", &[("id", &id)]).await;
    b.refused("/do/request-refresh", &[("id", "99")]).await;
    // The server gives an error for the problems. It is the end of the work.
    b.done("/do/request-fix", &[("id", &id)]).await;
    let end = news.next().await;
    assert!(end["error"].as_str().is_some() || end["toast"].as_str().is_some(), "{end}");
    assert_eq!(end["job"], format!("problems {id}"));
}

#[tokio::test]
async fn the_issues_of_the_git_server_become_cards() {
    let (mut b, repo) = bench("git-issues").await;
    let none = b.get("/layer/issues?project=api").await;
    assert!(none.status.is_client_error() && none.text.contains("Select the git server"), "{}", none.text);
    assert!(!b.get("/layer/palette-list?project=api&text=issues").await.text.contains("/layer/issues"));
    server(&mut b, &repo);
    b.cookie = b.post(TOKEN, "http").await.header("set-cookie").split(';').next().unwrap().to_string();
    assert!(b.get("/layer/palette-list?project=api&text=issues").await.text.contains("/layer/issues?project=api"));
    let page = b.get("/layer/issues?project=api").await.text;
    assert!(page.contains("Import issues of group/api") && page.contains("Milestone"), "{page}");

    // The error of the server shows in the list.
    let page = b.get("/layer/issue-list?project=api").await;
    assert!(page.status.is_success() && page.text.contains("class=\"error\""), "{}", page.text);

    let issue = |number: i64, body: &str| {
        serde_json::json!({ "iid": number, "title": format!("Issue {number} {SCRIPT}"), "description": body,
            "web_url": format!("https://x/issues/{number}"), "labels": ["bug"] })
    };
    let all: Vec<Value> = (1..=50).map(|number| issue(number, "")).collect();
    std::fs::write(b.dir.join("issues"), serde_json::to_string(&all).unwrap()).unwrap();
    std::fs::write(b.dir.join("issue-1"), issue(1, "The text of the server").to_string()).unwrap();
    std::fs::write(b.dir.join("issue-2"), issue(2, &"x".repeat(300_000)).to_string()).unwrap();
    // The marks of the other pages stay.
    let list = "/layer/issue-list?project=api&page=2&search=a%26b&label=bug&issue-3=on&issue-900=on";
    let page = b.get(list).await.text;
    assert!(page.contains("Page 2") && !page.contains(SCRIPT), "{page}");
    assert!(page.contains("name=\"issue-3\" checked") && page.contains("type=\"hidden\" name=\"issue-900\""), "{page}");
    assert!(page.contains("#4 has no text."), "{page}");
    let asked = std::fs::read_to_string(b.dir.join("asked")).unwrap();
    assert!(asked.contains("page=2&search=a%26b&labels=bug"), "{asked}");

    let sent = b.done("/do/issues", &[("project", "api"), ("issue-1", "on"), ("issue-2", "on")]).await;
    assert_eq!(sent["toast"], "Created 2 cards in Backlog. 1 description cut: the text was too long.");
    let card = b.s.task("api#2").unwrap();
    assert_eq!((card.status, card.description.contains("The text of the server")), (Status::Backlog, true));
    let page = b.get("/layer/issue-list?project=api").await.text;
    assert!(page.contains("in api#2") && page.contains("in api#3"), "{page}");
    // An issue has one card. An issue that the server cannot read makes none of the cards.
    assert_eq!(b.refused("/do/issues", &[("project", "api"), ("issue-1", "on")]).await, "select an issue");
    std::fs::write(b.dir.join("issue-4"), issue(4, "").to_string()).unwrap();
    b.refused("/do/issues", &[("project", "api"), ("issue-4", "on"), ("issue-77", "on")]).await;
    assert_eq!(b.s.count_tasks(None, "").unwrap(), 3);
}
