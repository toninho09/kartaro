use super::*;

fn settings(kind: ForgeKind, host: &str, path: &str) -> ForgeSettings {
    ForgeSettings { kind: Some(kind), host: host.into(), path: path.into(), ..Default::default() }
}

#[test]
fn the_host_and_the_path_of_a_remote() {
    let cases = [
        ("git@github.com:Acme/Api.git", "github.com", "Acme/Api"),
        ("https://user:x@git.acme.com:8443/Group/Sub/api.git/", "git.acme.com:8443", "Group/Sub/api"),
        ("ssh://git@git.acme.com:2222/group/sub/api.git", "git.acme.com", "group/sub/api"),
        ("http://GIT.acme.com/a/b", "git.acme.com", "a/b"),
        ("git@git.acme.com:/a/b.git\n", "git.acme.com", "a/b"),
    ];
    for (url, host, path) in cases {
        assert_eq!(split_remote(url), Some((host.into(), path.into())), "{url}");
    }
    for url in ["/srv/git/api.git", "C:/repo", "file:///srv/api", "../api", ""] {
        assert_eq!(split_remote(url), None, "{url}");
    }
}

#[test]
fn the_settings_are_checked() {
    let ok = settings(ForgeKind::GitLab, " https://Git.Acme.com:8443/x ", "/group/sub/api.git").checked().unwrap();
    assert_eq!((ok.host.as_str(), ok.path.as_str()), ("git.acme.com:8443", "group/sub/api"));
    assert_eq!((ok.branch("api", "12").as_str(), ok.short_name()), ("kartaro/api-12", "MR"));
    let base = settings(ForgeKind::GitHub, "github.com", "a/b");
    assert_eq!(base.short_name(), "PR");
    assert!(base.is_known() && !ForgeSettings::default().is_known());
    assert!(!ForgeSettings { kind: None, ..base.clone() }.is_known());
    let bad: [fn(&mut ForgeSettings); 10] = [
        |s| s.host = "--input".into(),
        |s| s.host = "a b".into(),
        |s| s.path = "only".into(),
        |s| s.path = "a/../b".into(),
        |s| s.path = "a/b/c".into(),
        |s| s.remote = "--upload-pack=x".into(),
        |s| s.branch_template = "feature/{key}".into(),
        |s| s.branch_template = "feature/a b{number}".into(),
        |s| s.branch_template = "-{number}".into(),
        |s| (s.delivery, s.kind) = (Delivery::Request, None),
    ];
    for (i, change) in bad.iter().enumerate() {
        let mut s = base.clone();
        change(&mut s);
        assert!(s.checked().is_err(), "case {i}");
    }
}

#[test]
fn the_kinds_have_names() {
    assert_eq!(ForgeKind::of_host("GitHub.com"), Some(ForgeKind::GitHub));
    assert_eq!(ForgeKind::of_host("gitlab.com"), Some(ForgeKind::GitLab));
    assert_eq!(ForgeKind::of_host("git.acme.com"), None);
    assert_eq!(ForgeKind::parse(" GitLab "), Some(ForgeKind::GitLab));
    assert_eq!(ForgeKind::parse("github"), Some(ForgeKind::GitHub));
    assert_eq!(ForgeKind::parse("gitea"), None);
}

#[test]
fn an_error_says_the_reason_and_the_next_step() {
    let c = |kind| Client::with_program(&settings(kind, "git.acme.com", "a/b"), PathBuf::from("x")).unwrap();
    let gitlab = c(ForgeKind::GitLab);
    let e = gitlab.failure("", "ERROR\n\n  401 Unauthorized");
    assert!(e.contains("glab auth login --hostname git.acme.com"), "{e}");
    let e = gitlab.failure(r#"{"message":"404 Project Not Found"}"#, "404 Not Found (HTTP 404)");
    assert!(e.contains("does not find a/b") && e.contains("404 Project Not Found"), "{e}");
    let e = gitlab.failure(r#"{"message":{"base":["is protected"]}}"#, "glab: 400");
    assert_eq!(e, "git.acme.com: is protected");
    let github = c(ForgeKind::GitHub);
    let body = r#"{"message":"Validation Failed","errors":[{"message":"No commits between main and x"}]}"#;
    assert_eq!(
        github.failure(body, "gh: Validation Failed (HTTP 422)"),
        "git.acme.com: Validation Failed; No commits between main and x"
    );
    assert_eq!(github.failure("", ""), "git.acme.com: no reason");
    assert!(Client::with_program(&ForgeSettings::default(), PathBuf::new()).is_err());
    assert!(Client::new(&ForgeSettings::default()).is_err());
    assert!(github.get("user").unwrap_err().to_string().starts_with("cannot run gh"));
}
