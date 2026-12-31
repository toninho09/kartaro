//! A card whose agent merges one branch into another (P-d20261231), with real git repositories.

// Clippy allows `unwrap` in a test, but not in the helper functions of this file.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::process::Command;

use kartaro_core::config::RunMode;
use kartaro_core::merge::{self, MergeKind};
use kartaro_core::*;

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

fn to(status: Status) -> TaskUpdate {
    TaskUpdate { status: Some(status), ..Default::default() }
}

/// The base is `main`. `dev` and `feat` have a conflict in the file `a`.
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
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("kartaro-merge-card-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("repo")).unwrap();
        let dir = platform::real_path(&dir).unwrap();
        let repo = dir.join("repo");
        git(&repo, &["init", "-q", "-b", "main"]);
        git(&repo, &["config", "user.email", "a@b.c"]);
        git(&repo, &["config", "user.name", "a"]);
        git(&repo, &["config", "core.autocrlf", "false"]);
        commit(&repo, "a", "one\n");
        for (branch, text) in [("dev", "dev\n"), ("feat", "feat\n")] {
            git(&repo, &["checkout", "-q", "-b", branch, "main"]);
            commit(&repo, "a", text);
        }
        git(&repo, &["checkout", "-q", "main"]);
        let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
        s.create_project("api", "API").unwrap();
        s.link_repo("api", &format!("path:{}", repo.display()), Some(&repo)).unwrap();
        let work = Rule {
            enabled: true,
            choice: AgentChoice::of("claude"),
            mode: Some(RunMode::Headless),
            ..Default::default()
        };
        let wf = Workflow {
            work,
            concurrency: Concurrency::Worktree,
            base_branch: "main".into(),
            merge_kind: MergeKind::Squash,
            ..Default::default()
        };
        s.set_workflow(&Actor::Human, "api", wf).unwrap();
        let d = dispatch::Dispatcher::new(dir.clone(), platform::posix_program("true"), true, None);
        Self { dir, repo, s, d }
    }

    /// The agent merges `feat`, resolves the conflict and sends the card to review.
    fn work(&mut self, card: &str) {
        let run = self.d.tick(&mut self.s, &config::Config::default()).started.remove(0).0;
        assert_eq!(run.reference, card);
        let folder = PathBuf::from(run.folder.unwrap());
        assert_eq!(std::fs::read_to_string(folder.join("a")).unwrap(), "dev\n", "the card starts at its target");
        let out = Command::new("git").arg("-C").arg(&folder).args(["merge", "--no-ff", "feat"]).output().unwrap();
        assert!(!out.status.success(), "the branches have a conflict");
        commit(&folder, "a", "both\n");
        self.s.end_run(run.id, "").unwrap();
        self.s.update_task(&Actor::Human, card, to(Status::Review)).unwrap();
    }

    fn merge(&mut self, card: &str) {
        let done = merge::merge(&self.repo, "kartaro/api-1", "dev", MergeKind::Merge, "merge").unwrap();
        self.s.finish_merge(&Actor::Human, card, &done, true).unwrap();
        assert_eq!(self.s.task(card).unwrap().status, Status::Done);
    }

    fn last_comment(&self, card: &str) -> Option<String> {
        self.s.task_detail(card).unwrap().comment_list.pop().map(|c| c.body)
    }
}

#[test]
fn the_agent_resolves_the_conflict_and_the_target_gets_the_source() {
    let mut b = Bench::new("flow");
    let card = b.s.create_merge_card(&Actor::Human, "api", "feat", "dev", true).unwrap();
    assert_eq!((card.title.as_str(), card.status), ("Merge feat into dev", Status::Todo));
    assert!(card.description.contains("git merge --no-ff feat"), "{}", card.description);
    let card = card.reference;
    let fixed = CardTarget { branch: "dev".into(), merge_commit: true };
    assert_eq!(b.s.card_target(&card).unwrap(), Some(fixed));
    b.work(&card);

    let order = |target: &str, kind| MergeOrder {
        target: target.into(),
        kind,
        message: "m".into(),
        delete_branch: true,
        branch_commit: "c".into(),
    };
    let e = b.s.queue_merge(&Actor::Human, &card, &order("main", MergeKind::Merge)).unwrap_err().to_string();
    assert_eq!(e, format!("{card} merges only into dev"));
    let e = b.s.queue_merge(&Actor::Human, &card, &order("dev", MergeKind::Squash)).unwrap_err().to_string();
    assert_eq!(e, format!("{card} merges into dev with a merge commit"));

    let feat = merge::branch_commit(&b.repo, "feat").unwrap();
    b.merge(&card);
    assert_eq!(git(&b.repo, &["show", "dev:a"]), "both");
    git(&b.repo, &["merge-base", "--is-ancestor", &feat, "dev"]);
    assert_eq!(git(&b.repo, &["show", "main:a"]), "one");
    assert!(merge::branch_commit(&b.repo, "feat").is_none(), "the human asked for the deletion");
    assert_eq!(b.last_comment(&card), None);
    assert_eq!(b.s.merge_prefs("api").unwrap().target, "", "the last target of the project stays");
}

#[test]
fn the_source_stays_without_the_option_or_with_an_obstacle() {
    let mut b = Bench::new("keep");
    let card = b.s.create_merge_card(&Actor::Human, "api", "feat", "dev", false).unwrap().reference;
    b.work(&card);
    b.merge(&card);
    assert!(merge::branch_commit(&b.repo, "feat").is_some());
    assert_eq!(b.last_comment(&card), None);

    let mut b = Bench::new("commit");
    let card = b.s.create_merge_card(&Actor::Human, "api", "feat", "dev", true).unwrap().reference;
    b.work(&card);
    git(&b.repo, &["checkout", "-q", "feat"]);
    commit(&b.repo, "b", "new\n");
    git(&b.repo, &["checkout", "-q", "main"]);
    b.merge(&card);
    assert!(merge::branch_commit(&b.repo, "feat").is_some());
    let text = b.last_comment(&card).unwrap();
    assert_eq!(text, "Kartaro did not delete the branch `feat`: it has commits that are not in `dev`.");

    let mut b = Bench::new("open");
    let card = b.s.create_merge_card(&Actor::Human, "api", "feat", "dev", true).unwrap().reference;
    b.work(&card);
    git(&b.repo, &["checkout", "-q", "feat"]);
    b.merge(&card);
    assert!(merge::branch_commit(&b.repo, "feat").is_some());
    let text = b.last_comment(&card).unwrap();
    assert_eq!(text, "Kartaro did not delete the branch `feat`: a folder has it open.");
}

#[test]
fn the_errors_create_no_card() {
    let mut b = Bench::new("errors");
    git(&b.repo, &["branch", "old", "main"]);
    git(&b.repo, &["branch", "kartaro/x", "feat"]);
    git(&b.repo, &["branch", "behind", "main"]);
    commit(&b.repo, "b", "new\n");
    let agent = Actor::Agent("claude".into());
    let cases = [
        (&agent, "feat", "dev", false, "agents cannot merge branches"),
        (&Actor::Human, "dev", "dev", false, "select two different branches"),
        (&Actor::Human, "nope", "dev", false, "the branch nope does not exist"),
        (&Actor::Human, "feat", "nope", false, "the branch nope does not exist"),
        (&Actor::Human, "kartaro/x", "dev", false, "the branches kartaro/… are for the cards and the plans"),
        (&Actor::Human, "old", "dev", false, "dev already has all the code of old"),
        (&Actor::Human, "main", "behind", true, "main is the base branch of the project; keep it"),
    ];
    for (actor, source, target, delete, text) in cases {
        let e = b.s.create_merge_card(actor, "api", source, target, delete).unwrap_err().to_string();
        assert_eq!(e, text);
    }
    let mut wf = b.s.workflow("api").unwrap();
    wf.concurrency = Concurrency::Sequential;
    b.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let e = b.s.create_merge_card(&Actor::Human, "api", "feat", "dev", false).unwrap_err().to_string();
    assert_eq!(e, "a merge of branches needs worktrees; select Worktrees in the workflow of the project");
    assert!(b.s.task("api#1").is_err());
}
