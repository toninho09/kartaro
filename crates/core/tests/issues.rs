//! The git server of a project and the import of issues, with a false `gh` and `glab`.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use kartaro_core::forge::{Client, ForgeKind, ForgeSettings, Issue, IssueQuery};
use kartaro_core::{Actor, MAX_TEXT_BYTES, Service, Status};

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kartaro-issues-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A CLI that writes its arguments in `args` and selects its reply with a shell `case` of the endpoint.
fn cli(dir: &Path, cases: &str) -> PathBuf {
    let file = dir.join("cli");
    let log = dir.join("args");
    let script = format!("#!/bin/sh\necho \"$GITLAB_HOST $*\" >> '{}'\ncase \"$4\" in\n{cases}\nesac\n", log.display());
    std::fs::write(&file, script).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    file
}

fn settings(kind: ForgeKind, host: &str, path: &str) -> ForgeSettings {
    ForgeSettings { kind: Some(kind), host: host.into(), path: path.into(), ..Default::default() }
}

#[test]
fn gitlab_with_a_port_and_a_subgroup() {
    let dir = folder("gitlab");
    let program = cli(
        &dir,
        r#"user) echo '{"username":"ana"}';;
projects/group%2Fsub%2Fapi) echo '{"path_with_namespace":"Group/sub/api","default_branch":"main","permissions":{"project_access":null,"group_access":{"access_level":30}}}';;
*/issues/7) echo '{"iid":7,"title":"One","description":null,"web_url":"u","author":{"username":"bo"},"labels":["a b"],"milestone":null}';;
*/issues\?*) echo '[{"iid":7,"title":"One","assignees":[{"username":"ana"}],"milestone":{"title":"v1"}}]';;
*) echo '{"message":"no"}'; echo 'HTTP 500' >&2; exit 1;;"#,
    );
    let c = Client::with_program(&settings(ForgeKind::GitLab, "git.acme.com:8443", "group/sub/api"), program).unwrap();
    assert_eq!(c.kind(), ForgeKind::GitLab);
    let test = c.test().unwrap();
    assert_eq!((test.user.as_str(), test.path.as_str(), test.can_push), ("ana", "Group/sub/api", true));
    let query = IssueQuery { search: "a&b".into(), label: "bug".into(), ..Default::default() };
    let list = c.issues(&query).unwrap();
    assert!(!list.more);
    assert_eq!((list.issues[0].milestone.as_str(), list.issues[0].assignees.len()), ("v1", 1));
    assert_eq!(c.issue(7).unwrap().labels, ["a b"]);
    assert_eq!(c.issue(8).unwrap_err().to_string(), "git.acme.com:8443: no");
    let args = std::fs::read_to_string(dir.join("args")).unwrap();
    assert!(args.lines().all(|l| l.starts_with("git.acme.com:8443 api --method GET ")), "{args}");
    assert!(args.contains("&search=a%26b&labels=bug"), "{args}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn github_issues_have_no_pull_requests() {
    let dir = folder("github");
    let program = cli(
        &dir,
        r#"user) echo '{"login":"ana"}';;
repos/acme/api) echo '{"full_name":"Acme/api","default_branch":"main","permissions":{"push":false}}';;
repos/acme/api/issues/1) echo '{"number":1,"title":"PR","pull_request":{}}';;
search/*) echo '{"total_count":120,"items":[{"number":2,"title":"Two","body":"b","html_url":"u","user":{"login":"bo"},"labels":[{"name":"bug"}],"assignees":[]}]}';;
*) echo 'not json';;"#,
    );
    let c = Client::with_program(&settings(ForgeKind::GitHub, "github.com", "acme/api"), program).unwrap();
    assert!(!c.test().unwrap().can_push);
    let list = c.issues(&IssueQuery::default()).unwrap();
    assert!(list.more);
    assert_eq!((list.issues[0].number, list.issues[0].labels[0].as_str()), (2, "bug"));
    assert!(!c.issues(&IssueQuery { page: 3, ..Default::default() }).unwrap().more);
    assert_eq!(c.issue(1).unwrap_err().to_string(), "#1 is a pull request, not an issue");
    assert_eq!(c.issue(3).unwrap_err().to_string(), "GitHub gave a reply that is not JSON");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_issue_makes_one_card() {
    let mut s = Service::open_in_memory().unwrap();
    s.create_project("api", "").unwrap();
    let forge = settings(ForgeKind::GitLab, "git.acme.com", "Group/api");
    let agent = Actor::Agent("x".into());
    assert!(s.set_forge(&agent, "api", forge.clone()).is_err());
    s.set_forge(&Actor::Human, "api", forge.clone()).unwrap();
    assert_eq!(s.forge("api").unwrap(), forge);

    let issue = Issue {
        number: 12,
        title: " Fix\nlogin ".into(),
        body: "é".repeat(MAX_TEXT_BYTES),
        url: "https://git.acme.com/Group/api/-/issues/12".into(),
        author: "bo".into(),
        labels: vec!["Good first issue".into(), "a, b".into()],
        ..Default::default()
    };
    assert!(s.import_issue(&agent, "api", &forge, &issue).is_err());
    let done = s.import_issue(&Actor::Human, "api", &forge, &issue).unwrap();
    assert!(done.cut);
    let task = done.task;
    assert_eq!((task.title.as_str(), task.status), ("Fix login", Status::Backlog));
    assert_eq!(task.tags, ["a-b", "good-first-issue"]);
    assert!(task.description.len() <= MAX_TEXT_BYTES && task.description.ends_with("for the rest.)"));
    assert!(task.description.contains("external content"));
    let link = s.issue_link(task.id).unwrap().unwrap();
    assert_eq!((link.number, link.path.as_str(), link.url), (12, "Group/api", issue.url.clone()));

    // GitLab ignores the case of the path.
    assert_eq!(s.imported_issues("api", "git.acme.com", "group/API").unwrap()[&12], "api#1");
    let e = s.import_issue(&Actor::Human, "api", &forge, &issue).unwrap_err().to_string();
    assert_eq!(e, "the issue 12 is already in api#1");
    // Without a text and a title.
    let empty = Issue { number: 13, url: "u".into(), ..Default::default() };
    let done = s.import_issue(&Actor::Human, "api", &forge, &empty).unwrap();
    assert_eq!((done.task.title.as_str(), done.task.description.as_str(), done.cut), ("Issue 13", "Issue: u", false));
    // A deleted card lets the issue come back.
    s.delete_task(&Actor::Human, "api#1").unwrap();
    assert!(s.import_issue(&Actor::Human, "api", &forge, &issue).is_ok());
}
