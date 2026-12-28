//! A bare repository is the server, and a script is `glab`.

use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::AtomicBool;

use kartaro_app::request::{Problems, RequestChoice, RequestDraft, Sent, has_problem};
use kartaro_app::summary::{Line, Mark};
use kartaro_core::forge::{Client, Delivery, ForgeKind, ForgeSettings};

use super::*;

/// `api#1` is in review with a branch, in a project that delivers with merge requests.
fn bench(name: &str) -> Bench {
    let mut b = Bench::new(name);
    std::fs::create_dir_all(b.repo.join(".gitlab/merge_request_templates")).unwrap();
    commit(&b.repo, ".gitlab/merge_request_templates/Default.md", "The template\n");
    git(&b.dir, &["clone", "-q", "--bare", "repo", "server.git"]);
    git(&b.repo, &["remote", "add", "origin", b.dir.join("server.git").to_str().unwrap()]);
    let forge = ForgeSettings {
        kind: Some(ForgeKind::GitLab),
        host: "git.acme.com".into(),
        path: "group/api".into(),
        delivery: Delivery::Request,
        ..Default::default()
    };
    b.s.set_forge(&Actor::Human, "api", forge).unwrap();
    b.card("Title");
    b.update("api#1", TaskUpdate { description: Some("The description".into()), ..Default::default() });
    b.work("f", "x\n", Status::Review);
    let script = format!(
        "#!/bin/sh\ncd '{}'\ncase \"$3 $4\" in\n\
         POST*) cat > body; echo '{{\"iid\":5,\"web_url\":\"https://x/5\"}}';;\n\
         *source_branch=*) echo '[]';;\n\
         *merge_requests/5/discussions*) cat notes;;\n\
         *merge_requests/5) cat mr;;\n\
         *) echo '{{\"message\":\"404\"}}'; echo 'HTTP 404' >&2; exit 1;;\nesac\n",
        b.dir.display()
    );
    // A child writes the program: a fork of another test could keep a file of this process open.
    let text = b.dir.join("glab.text");
    std::fs::write(&text, script).unwrap();
    assert!(Command::new("cp").arg(&text).arg(b.dir.join("glab")).status().unwrap().success());
    std::fs::set_permissions(b.dir.join("glab"), std::fs::Permissions::from_mode(0o755)).unwrap();
    b
}

fn send(b: &Bench, draft: &RequestDraft, title: &str, force: bool, stop: bool) -> Result<Sent, Error> {
    let choice = RequestChoice {
        target: "main".into(),
        title: title.into(),
        body: "Text".into(),
        draft: false,
        squash: true,
        force,
    };
    let order = draft.order(&b.s, &b.dir, choice)?;
    order.run(|settings| Client::with_program(settings, b.dir.join("glab")), &AtomicBool::new(stop))
}

#[test]
fn a_card_goes_to_the_server() {
    let mut b = bench("request");
    let of = RequestOf::Card(b.s.task("api#1").unwrap().id);
    let draft = RequestDraft::new(&b.s, of).unwrap();
    assert_eq!((draft.reference.as_str(), draft.start.title.as_str()), ("api#1", "Title (api#1)"));
    let details = draft.details();
    assert_eq!(details.target, "main");
    assert!(details.targets.contains(&"main".to_string()));
    assert_eq!(details.body, "The description\n\nThe template");
    let preview = draft.preview("main").unwrap();
    assert!(preview.conflicts.is_empty() && !draft.pushed(&preview));
    assert_eq!((draft.action(), draft.heading()), ("Approve and open MR".into(), "Approve and open MR".into()));
    assert!(draft.note().starts_with("Kartaro pushes to group/api on git.acme.com."));
    let read = Ok(preview.clone());
    let s = draft.summary("main", Some("main"), Some(&read), None);
    assert_eq!(
        (s.lines, s.ready),
        (vec![Line::State(Mark::Good, "No conflict. 1 commit, 1 file, +1 −0".into())], true)
    );
    assert!(!draft.summary("main", None, None, None).ready);

    assert_eq!(send(&b, &draft, " ", false, false).unwrap_err().to_string(), "Write a title.");
    let Sent::Opened(opened) = send(&b, &draft, " Title ", false, false).unwrap() else { panic!("not opened") };
    assert_eq!(opened.url, "https://x/5");
    assert!(std::fs::read_to_string(b.dir.join("body")).unwrap().contains(r#""title":"Title""#));
    b.s.save_request(&Actor::Human, of, "main", true, &opened).unwrap();

    // The next open shows the request that is on the server.
    let draft = RequestDraft::new(&b.s, of).unwrap();
    assert!(draft.start.open.is_some() && draft.pushed(&preview));
    assert_eq!(draft.details().target, "main");
    assert_eq!((draft.action(), draft.heading()), ("Push changes".into(), "Push changes to the MR".into()));
    let s = draft.summary("main", None, Some(&read), None);
    assert!(!s.ready && matches!(&s.lines[0], Line::State(Mark::Good, t) if t.starts_with("The server has this code")));
}

#[test]
fn the_agent_gets_the_problems_of_the_server() {
    let mut b = bench("request-problems");
    let of = RequestOf::Card(b.s.task("api#1").unwrap().id);
    let draft = RequestDraft::new(&b.s, of).unwrap();
    let Sent::Opened(opened) = send(&b, &draft, "T", false, false).unwrap() else { panic!("not opened") };
    b.s.save_request(&Actor::Human, of, "main", true, &opened).unwrap();
    let mut request = b.s.requests().unwrap().into_values().next().unwrap();
    assert!(!has_problem(&request));
    request.conflict = true;
    assert!(has_problem(&request));
    let problems = Problems::new(&b.s, request).unwrap();
    let read = || problems.read(|settings| Client::with_program(settings, b.dir.join("glab")));
    // The server gives an error.
    assert!(read().is_err());
    std::fs::write(b.dir.join("notes"), "[]").unwrap();
    std::fs::write(b.dir.join("mr"), r#"{"state":"opened","web_url":"https://x/5"}"#).unwrap();
    assert_eq!(read().unwrap(), None);
    std::fs::write(b.dir.join("mr"), r#"{"state":"opened","web_url":"https://x/5","has_conflicts":true}"#).unwrap();
    let text = read().unwrap().unwrap();
    assert!(text.contains("https://x/5") && text.contains("conflict with `main`"), "{text}");
}

#[test]
fn a_failed_or_stopped_check_pushes_nothing() {
    let mut b = bench("request-check");
    let of = RequestOf::Card(b.s.task("api#1").unwrap().id);
    let draft = RequestDraft::new(&b.s, of).unwrap();
    b.s.set_check(&Actor::Human, "api", "exit 3", 20).unwrap();
    assert!(matches!(send(&b, &draft, "T", false, false).unwrap(), Sent::Failed(o) if o.exit == Some(3)));
    b.s.set_check(&Actor::Human, "api", "sleep 20", 30).unwrap();
    assert!(matches!(send(&b, &draft, "T", false, true).unwrap(), Sent::Stopped));
    assert!(!git(&b.dir.join("server.git"), &["branch"]).contains("kartaro"));
    b.s.set_check(&Actor::Human, "api", "exit 3", 20).unwrap();
    assert!(matches!(send(&b, &draft, "T", true, false).unwrap(), Sent::Opened(_)));
}

#[test]
fn a_plan_has_the_name_of_its_worktree() {
    let mut b = bench("request-plan");
    b.update("api#1", to(Status::Backlog));
    let id = b.finished_plan("The goal");
    let draft = RequestDraft::new(&b.s, RequestOf::Plan(id)).unwrap();
    assert_eq!((draft.project.as_str(), draft.reference), ("api", format!("api-plan{id}")));
}
