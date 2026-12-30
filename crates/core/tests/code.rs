//! Code rounds, the code rule of `review` and line notes (M-21).

// Clippy allows `unwrap` in a test, but not in the helper functions of this file.
#![allow(clippy::unwrap_used)]

mod common;

use kartaro_core::*;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// A new git repository in a temp folder, with one commit on `main`.
fn repo(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("kartaro-code-{name}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["config", "user.email", "t@example.com"]);
    git(&dir, &["config", "user.name", "Tester"]);
    write(&dir, "README.md", "hello\n");
    commit(&dir, "First");
    dir
}

fn write(dir: &Path, file: &str, text: &str) {
    std::fs::write(dir.join(file), text).unwrap();
}

/// Commits all the files.
fn commit(dir: &Path, subject: &str) {
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", subject]);
}

fn head(dir: &Path) -> String {
    git(dir, &["rev-parse", "HEAD"])
}

fn agent() -> Actor {
    Actor::Agent("claude".into())
}

fn setup(linked: bool) -> (Service, Task) {
    let mut s = Service::open_in_memory().unwrap();
    s.create_project("api", "API").unwrap();
    if linked {
        s.link_repo("api", "github.com/acme/api", None).unwrap();
    }
    let t = s.create_task(&Actor::Human, "api", NewTask { title: "Work".into(), ..Default::default() }).unwrap();
    s.update_task(&agent(), &t.reference, TaskUpdate { status: Some(Status::Doing), ..Default::default() }).unwrap();
    (s, t)
}

fn to_review(code: Option<CodeChange>) -> TaskUpdate {
    TaskUpdate { status: Some(Status::Review), code, ..Default::default() }
}

#[test]
fn snapshot_of_one_commit_on_a_branch_with_other_work() {
    let dir = repo("one");
    git(&dir, &["checkout", "-q", "-b", "feat"]);
    write(&dir, "old.txt", "other work\n");
    commit(&dir, "Other work");
    write(&dir, "src.rs", "fn main() {}\n");
    commit(&dir, "Task work");
    let snap = repo::snapshot(&dir, &CodeSpec::Commits(vec![head(&dir)[..7].to_string()])).unwrap();
    assert_eq!(snap.commits.len(), 1);
    assert_eq!(snap.commits[0].0.subject, "Task work");
    assert_eq!(snap.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["src.rs"]);
    assert_eq!(snap.stat(), (1, 0));
    assert!(snap.patch.as_deref().unwrap().contains("+fn main() {}"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn snapshot_of_commits_that_are_not_one_chain() {
    let dir = repo("gap");
    write(&dir, "a.txt", "a\n");
    commit(&dir, "A");
    let a = head(&dir);
    write(&dir, "b.txt", "b\n");
    commit(&dir, "B");
    write(&dir, "a.txt", "a\nmore\n");
    commit(&dir, "C");
    let c = head(&dir);
    // The order of the list does not matter.
    let snap = repo::snapshot(&dir, &CodeSpec::Commits(vec![c.clone(), a])).unwrap();
    assert_eq!(snap.commits.iter().map(|(c, _)| c.subject.as_str()).collect::<Vec<_>>(), ["A", "C"]);
    assert!(snap.patch.is_none());
    assert_eq!(snap.files.len(), 1);
    assert_eq!(snap.stat(), (2, 0));
    // Two commits of one chain have one combined patch.
    let b = git(&dir, &["rev-parse", "HEAD~1"]);
    let snap = repo::snapshot(&dir, &CodeSpec::Commits(vec![c, b])).unwrap();
    assert!(snap.patch.is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn snapshot_of_a_branch_and_files_that_do_not_show() {
    let dir = repo("branch");
    git(&dir, &["checkout", "-q", "-b", "feat"]);
    write(&dir, "Cargo.lock", "lock\n");
    write(&dir, "big.txt", &"x\n".repeat(6000));
    std::fs::write(dir.join("logo.bin"), [0u8, 1, 2, 0, 255]).unwrap();
    write(&dir, "code.rs", "let a = 1;\n");
    commit(&dir, "Feature");
    let spec = CodeSpec::Branch { branch: "feat".into(), base: "main".into() };
    let snap = repo::snapshot(&dir, &spec).unwrap();
    assert_eq!(snap.branch.as_deref(), Some("feat"));
    let shown: Vec<&str> = snap.files.iter().filter(|f| f.shown).map(|f| f.path.as_str()).collect();
    assert_eq!(shown, ["code.rs"]);
    assert_eq!(snap.files.len(), 4);
    let patch = snap.patch.unwrap();
    assert!(patch.contains("code.rs") && !patch.contains("big.txt") && !patch.contains("Cargo.lock"));
    // A branch with no new commits and a bad commit are errors.
    let none = CodeSpec::Branch { branch: "main".into(), base: "main".into() };
    assert!(matches!(repo::snapshot(&dir, &none), Err(Error::Invalid(_))));
    assert!(matches!(repo::snapshot(&dir, &CodeSpec::Commits(vec!["nope".into()])), Err(Error::Invalid(_))));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn snapshot_leaves_out_the_files_after_the_size_limit() {
    let dir = repo("cap");
    // Each file has 1,100 lines of 1 KB: more than 1 MB of patch.
    let line = format!("{}\n", "y".repeat(1023));
    for name in ["a.txt", "b.txt", "c.txt"] {
        write(&dir, name, &line.repeat(1100));
    }
    commit(&dir, "Big");
    let snap = repo::snapshot(&dir, &CodeSpec::Commits(vec![head(&dir)])).unwrap();
    let shown: Vec<bool> = snap.files.iter().map(|f| f.shown).collect();
    assert_eq!(shown, [true, false, false]);
    assert!(snap.patch.unwrap().len() <= repo::MAX_PATCH_BYTES);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn snapshot_outside_a_repository_is_an_error() {
    let dir = std::env::temp_dir().join(format!("kartaro-code-norepo-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let r = repo::snapshot(&dir, &CodeSpec::Commits(vec!["HEAD".into()]));
    assert!(matches!(r, Err(Error::Invalid(m)) if m.contains("not a git repository")));
    let _ = std::fs::remove_dir_all(&dir);
}

fn snapshot() -> CodeSnapshot {
    let dir = repo("snap");
    write(&dir, "lib.rs", "fn a() {}\n");
    commit(&dir, "Add a");
    let snap = repo::snapshot(&dir, &CodeSpec::Commits(vec![head(&dir)])).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    snap
}

/// A project with a review run at work and one card with a code round.
fn review_setup() -> (Service, Task, Run) {
    let mut s = Service::open_in_memory().unwrap();
    s.create_project("api", "API").unwrap();
    s.link_repo("api", "path:/nowhere", Some(Path::new("/"))).unwrap();
    let rule = Rule { enabled: true, ..Default::default() };
    s.set_workflow(&Actor::Human, "api", Workflow { review: rule, ..Default::default() }).unwrap();
    let t = s.create_task(&Actor::Human, "api", NewTask { title: "Work".into(), ..Default::default() }).unwrap();
    s.update_task(&agent(), &t.reference, TaskUpdate { status: Some(Status::Doing), ..Default::default() }).unwrap();
    s.update_task(&agent(), &t.reference, to_review(Some(CodeChange::Round(snapshot())))).unwrap();
    let candidate =
        s.run_candidates("api").unwrap().into_iter().find(|c| c.rule == RuleKind::Review).expect("a review run");
    let run = s.claim_run(&candidate, &config::Config::default()).unwrap().unwrap();
    s.begin_run(run.id).unwrap();
    (s, t, run)
}

fn point(file: &str, line: u32, end_line: Option<u32>, severity: Severity, text: &str) -> ReviewPoint {
    ReviewPoint { file: file.into(), line, end_line, severity, text: text.into() }
}

#[test]
fn agent_needs_code_to_move_to_review_in_a_linked_project() {
    let (mut s, t) = setup(true);
    let err = s.update_task(&agent(), &t.reference, to_review(None)).unwrap_err();
    assert!(err.to_string().contains("needs code"), "{err}");
    // `none` skips the rule.
    s.update_task(&agent(), &t.reference, to_review(Some(CodeChange::None))).unwrap();

    // The human sends the task back. The old round does not count; a new one does.
    let (mut s, t) = setup(true);
    let moved = s.update_task(&agent(), &t.reference, to_review(Some(CodeChange::Round(snapshot())))).unwrap();
    assert_eq!(moved.code_stat, Some((1, 0)));
    // The rule compares seconds: the move back comes in a later second than the round.
    common::next_second();
    let back = TaskUpdate { status: Some(Status::Todo), comment: Some("fix".into()), ..Default::default() };
    s.update_task(&Actor::Human, &t.reference, back).unwrap();
    s.update_task(&agent(), &t.reference, TaskUpdate { status: Some(Status::Doing), ..Default::default() }).unwrap();
    let detail = s.task_detail(&t.reference).unwrap();
    assert_eq!(detail.rounds.len(), 1);
    assert!(s.update_task(&agent(), &t.reference, to_review(None)).is_err());
    s.update_task(
        &agent(),
        &t.reference,
        TaskUpdate { code: Some(CodeChange::Round(snapshot())), ..Default::default() },
    )
    .unwrap();
    s.update_task(&agent(), &t.reference, to_review(None)).unwrap();
    let detail = s.task_detail(&t.reference).unwrap();
    assert_eq!(detail.rounds.iter().map(|r| r.round).collect::<Vec<_>>(), [1, 2]);
    assert_eq!(detail.rounds[1].commits[0].subject, "Add a");
    assert!(detail.changes.iter().any(|c| c.field == "code" && c.new_value == "round 2"));
}

#[test]
fn review_rule_does_not_apply_to_a_human_or_an_unlinked_project() {
    let (mut s, t) = setup(true);
    s.update_task(&Actor::Human, &t.reference, to_review(None)).unwrap();
    let (mut s, t) = setup(false);
    s.update_task(&agent(), &t.reference, to_review(None)).unwrap();
}

#[test]
fn line_notes_save_as_comments_with_the_code_line() {
    let (mut s, t) = setup(true);
    s.update_task(&agent(), &t.reference, to_review(Some(CodeChange::Round(snapshot())))).unwrap();
    let round = s.task_detail(&t.reference).unwrap().rounds[0].clone();
    let patches = s.code_patches(round.id).unwrap();
    assert!(patches.combined.unwrap().contains("fn a()"));
    assert_eq!(patches.commits.len(), 1);
    let at = LineRef {
        round_id: round.id,
        round: 0,
        path: "lib.rs".into(),
        start: 1,
        start_side: Side::New,
        line: 1,
        side: Side::New,
        code: "fn a() {}".into(),
    };
    let note = LineNote { at: at.clone(), body: "Name it better".into() };
    let up = TaskUpdate { status: Some(Status::Todo), notes: vec![note], ..Default::default() };
    s.update_task(&Actor::Human, &t.reference, up).unwrap();
    let comments = s.task_detail(&t.reference).unwrap().comment_list;
    let saved = comments.last().unwrap();
    assert_eq!(saved.body, "Name it better");
    assert_eq!(saved.note, Some(LineRef { round: 1, ..at.clone() }));

    // A note for a round of another task is an error.
    let other = s.create_task(&Actor::Human, "api", NewTask { title: "Other".into(), ..Default::default() }).unwrap();
    let up = TaskUpdate { notes: vec![LineNote { at: at.clone(), body: "x".into() }], ..Default::default() };
    assert!(s.update_task(&Actor::Human, &other.reference, up).is_err());

    // A note on many lines keeps its first line and all its code lines.
    let range = LineRef { start: 1, line: 3, code: "fn a() {}\n\nfn b() {}".into(), ..at.clone() };
    let up = TaskUpdate { notes: vec![LineNote { at: range.clone(), body: "Both".into() }], ..Default::default() };
    s.update_task(&Actor::Human, &t.reference, up).unwrap();
    let saved = s.task_detail(&t.reference).unwrap().comment_list.last().unwrap().note.clone().unwrap();
    assert_eq!(saved, LineRef { round: 1, ..range });
    assert_eq!(saved.lines(), "1-3");

    // A note quotes at most MAX_NOTE_LINES lines.
    let long = LineRef { start: 1, line: 51, code: vec!["x"; 51].join("\n"), ..at };
    let up = TaskUpdate { notes: vec![LineNote { at: long, body: "x".into() }], ..Default::default() };
    let err = s.update_task(&Actor::Human, &t.reference, up).unwrap_err().to_string();
    assert!(err.contains("at most 50 lines"), "{err}");
}

#[test]
fn review_points_become_line_notes_in_both_verdicts() {
    for verdict in [Verdict::Approve, Verdict::Changes] {
        let (mut s, t, run) = review_setup();
        let r = t.reference.as_str();
        let points = [
            point("lib.rs", 1, None, Severity::Major, "Rename it"),
            point("missing.rs", 8, Some(9), Severity::Blocker, "Not in the diff"),
        ];
        s.review_task(&agent(), r, verdict, "Summary", Some(run.id), &points).unwrap();
        let detail = s.task_detail(r).unwrap();
        let notes: Vec<_> = detail.comment_list.iter().filter(|c| c.note.is_some()).collect();
        assert_eq!(notes.len(), 1);
        let note = notes[0];
        assert_eq!(note.body, "Rename it");
        assert_eq!(note.severity, Some(Severity::Major));
        assert_eq!(note.note.as_ref().unwrap().code, "fn a() {}");
        assert_eq!(note.note.as_ref().unwrap().path, "lib.rs");
        assert!(note.open_note());
        let review = detail.comment_list.iter().find(|c| c.body.starts_with("Review:")).unwrap();
        assert!(review.body.contains("Summary"), "{}", review.body);
        assert!(review.body.contains("missing.rs:8-9"), "{}", review.body);
        assert!(review.body.contains("Not in the diff"), "{}", review.body);
        // The author closes the note with resolve_notes (P-58).
        let id = note.id;
        if verdict == Verdict::Approve {
            let up = TaskUpdate { resolve_notes: vec![id], ..Default::default() };
            s.update_task(&agent(), r, up).unwrap();
            let resolved = s.task_detail(r).unwrap().comment_list.into_iter().find(|c| c.id == id).unwrap();
            assert_eq!(resolved.resolved.unwrap().0, "claude");
            assert_eq!(resolved.severity, Some(Severity::Major));
        }
    }
}

#[test]
fn review_points_check_the_limits() {
    let (mut s, t, run) = review_setup();
    let r = t.reference.as_str();
    let many: Vec<ReviewPoint> =
        (0..=MAX_NOTES).map(|i| point("lib.rs", 1, None, Severity::Minor, &format!("p{i}"))).collect();
    let err = s.review_task(&agent(), r, Verdict::Approve, "ok", Some(run.id), &many).unwrap_err().to_string();
    assert!(err.contains("too many line notes"), "{err}");
    let long = [point("lib.rs", 1, Some(1 + MAX_NOTE_LINES as u32), Severity::Minor, "Long")];
    let err = s.review_task(&agent(), r, Verdict::Approve, "ok", Some(run.id), &long).unwrap_err().to_string();
    assert!(err.contains("at most 50 lines"), "{err}");
    let bad = [point("", 1, None, Severity::Minor, "No file")];
    let err = s.review_task(&agent(), r, Verdict::Approve, "ok", Some(run.id), &bad).unwrap_err().to_string();
    assert!(err.contains("needs a file"), "{err}");
    let bad = [point("lib.rs", 2, Some(1), Severity::Minor, "Backwards")];
    let err = s.review_task(&agent(), r, Verdict::Approve, "ok", Some(run.id), &bad).unwrap_err().to_string();
    assert!(err.contains("last line"), "{err}");
    assert!(s.task_detail(r).unwrap().comment_list.is_empty());
}

/// A PNG of `size` bytes: the signature, then zeros. The snapshot does not decode the image.
fn png(size: usize) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.resize(size, 0);
    bytes
}

fn write_bytes(dir: &Path, file: &str, bytes: &[u8]) {
    std::fs::write(dir.join(file), bytes).unwrap();
}

/// A snapshot with one image file and no commit, for the tests of the service.
fn snapshot_with_image(bytes: Vec<u8>) -> CodeSnapshot {
    CodeSnapshot {
        range: None,
        since: None,
        branch: None,
        base: None,
        commits: vec![],
        files: vec![CodeFile {
            path: "logo.png".into(),
            old_path: None,
            added: 0,
            removed: 0,
            shown: false,
            image: None,
        }],
        patch: None,
        images: vec![CodeImage { path: "logo.png".into(), bytes }],
    }
}

#[test]
fn snapshot_copies_the_new_version_of_each_image() {
    let dir = repo("image-new");
    write_bytes(&dir, "logo.png", &png(100));
    commit(&dir, "Add logo");
    write_bytes(&dir, "logo.png", &png(200));
    commit(&dir, "Change logo");
    let logo = CodeImage { path: "logo.png".into(), bytes: png(200) };
    let commits = CodeSpec::Commits(vec!["HEAD~1".into(), "HEAD".into()]);
    let snap = repo::snapshot(&dir, &commits).unwrap();
    assert_eq!(snap.images, vec![logo.clone()]);
    assert!(!snap.files[0].shown);
    assert_eq!(snap.files[0].image, None, "the service sets the file name");
    let branch = CodeSpec::Branch { branch: "main".into(), base: "HEAD~2".into() };
    assert_eq!(repo::snapshot(&dir, &branch).unwrap().images, vec![logo]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn snapshot_of_a_deleted_image_gives_the_version_before() {
    let dir = repo("image-deleted");
    write_bytes(&dir, "logo.png", &png(100));
    commit(&dir, "Add logo");
    git(&dir, &["rm", "-q", "logo.png"]);
    git(&dir, &["commit", "-q", "-m", "Remove logo"]);
    let snap = repo::snapshot(&dir, &CodeSpec::Commits(vec!["HEAD".into()])).unwrap();
    assert_eq!(snap.images, vec![CodeImage { path: "logo.png".into(), bytes: png(100) }]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn snapshot_skips_the_images_past_the_limits() {
    let dir = repo("image-limits");
    write_bytes(&dir, "a.png", &png(MAX_CODE_IMAGE_BYTES));
    write_bytes(&dir, "b.png", &png(MAX_CODE_IMAGE_BYTES));
    write_bytes(&dir, "c.png", &png(MAX_CODE_IMAGE_BYTES));
    write_bytes(&dir, "d.png", &png(MAX_CODE_IMAGE_BYTES));
    write_bytes(&dir, "e.png", &png(10));
    write_bytes(&dir, "f.png", &png(MAX_CODE_IMAGE_BYTES + 1));
    commit(&dir, "Images");
    let snap = repo::snapshot(&dir, &CodeSpec::Commits(vec!["HEAD".into()])).unwrap();
    // `d` fills the round at 20 MB: `e` is past the limit of the round, `f` past the image limit.
    let paths: Vec<&str> = snap.images.iter().map(|i| i.path.as_str()).collect();
    assert_eq!(paths, ["a.png", "b.png", "c.png", "d.png"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_round_writes_its_images_to_the_files_directory() {
    let (mut s, t) = setup(true);
    let snap = snapshot_with_image(png(50));
    s.update_task(&agent(), &t.reference, to_review(Some(CodeChange::Round(snap)))).unwrap();
    let d = s.task_detail(&t.reference).unwrap();
    let image = d.rounds[0].files[0].image.clone().unwrap();
    assert!(image.ends_with(".png"), "{image}");
    assert_eq!(std::fs::read(&image).unwrap(), png(50));
    // An error after the write removes the file of the image.
    let files = Path::new(&image).parent().unwrap();
    let before = std::fs::read_dir(files).unwrap().count();
    let snap = snapshot_with_image(png(60));
    let err = s.update_task(&agent(), "api#999", to_review(Some(CodeChange::Round(snap)))).unwrap_err();
    assert_eq!(err.to_string(), "no task api#999");
    assert_eq!(std::fs::read_dir(files).unwrap().count(), before);
}

#[test]
fn delete_task_and_delete_project_remove_the_copies_of_the_images() {
    let (mut s, t) = setup(true);
    let other = s.create_task(&Actor::Human, "api", NewTask { title: "Other".into(), ..Default::default() }).unwrap();
    for (task, size) in [(&t, 50), (&other, 60)] {
        let snap = snapshot_with_image(png(size));
        s.update_task(&agent(), &task.reference, to_review(Some(CodeChange::Round(snap)))).unwrap();
    }
    let image =
        |s: &Service, reference: &str| s.task_detail(reference).unwrap().rounds[0].files[0].image.clone().unwrap();
    let (a, b) = (image(&s, &t.reference), image(&s, &other.reference));
    s.delete_task(&Actor::Human, &t.reference).unwrap();
    assert!(!Path::new(&a).exists(), "delete_task removes the copy of the image");
    assert!(Path::new(&b).exists(), "the copy of the other task stays");
    s.delete_project(&Actor::Human, "api", true).unwrap();
    assert!(!Path::new(&b).exists(), "delete_project removes the copy of the image");
}

#[test]
fn snapshot_keeps_the_patch_of_files_with_special_names() {
    let dir = repo("names");
    // Windows does not permit the other names.
    let names: &[&str] = if cfg!(windows) {
        &["my notes.txt", "é ã.txt"]
    } else {
        &["my notes.txt", "é ã.txt", "q\"uo te.txt", "back\\slash.txt", "tab\there.txt", "bell\u{1}.txt"]
    };
    for name in names {
        write(&dir, name, "text\n");
    }
    commit(&dir, "Names");
    let snap = repo::snapshot(&dir, &CodeSpec::Commits(vec![head(&dir)])).unwrap();
    assert_eq!(snap.files.len(), names.len());
    let patch = snap.patch.as_deref().unwrap();
    assert_eq!(patch.matches("diff --git ").count(), names.len(), "{patch}");
    assert_eq!(snap.commits[0].1.matches("diff --git ").count(), names.len());

    // A change of the mode has no `+++` line: the path comes from the header.
    for name in &names[..2] {
        git(&dir, &["update-index", "--chmod=+x", name]);
    }
    git(&dir, &["commit", "-q", "-m", "Mode"]);
    let snap = repo::snapshot(&dir, &CodeSpec::Commits(vec![head(&dir)])).unwrap();
    assert_eq!(snap.patch.as_deref().unwrap().matches("new mode 100755").count(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn agent_move_to_review_needs_a_passed_check() {
    let dir = repo("check");
    let (mut s, t) = setup(true);
    let human = Actor::Human;
    // The default mode is sequential and the default option for a failure is stop after the migration
    // (P-c165, P-c166).
    assert_eq!(s.project("api").unwrap().check_mode, CheckMode::Sequential);
    assert_eq!(s.project("api").unwrap().check_on_failure, CheckOnFailure::Stop);
    // Only a human sets the check or its mode (P-c160, P-c165, P-c166). Each item has a time limit.
    assert!(matches!(
        s.set_check(
            &agent(),
            "api",
            &[CheckItem { command: "make check".into(), timeout_s: 60 }],
            CheckMode::Parallel,
            kartaro_core::CheckOnFailure::Stop
        ),
        Err(Error::Forbidden(_))
    ));
    assert!(matches!(
        s.set_check(
            &agent(),
            "api",
            &[CheckItem { command: "make check".into(), timeout_s: 60 }],
            CheckMode::Sequential,
            CheckOnFailure::RunAll
        ),
        Err(Error::Forbidden(_))
    ));
    assert!(matches!(
        s.set_check(
            &human,
            "api",
            &[CheckItem { command: "make check".into(), timeout_s: 0 }],
            kartaro_core::CheckMode::Sequential,
            kartaro_core::CheckOnFailure::Stop
        ),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        s.set_check(
            &human,
            "api",
            &[
                CheckItem { command: "make fmt".into(), timeout_s: 60 },
                CheckItem { command: "make test".into(), timeout_s: 3601 },
            ],
            kartaro_core::CheckMode::Sequential,
            kartaro_core::CheckOnFailure::Stop
        ),
        Err(Error::Invalid(_))
    ));
    // The list replaces the old list. Empty commands go away.
    s.set_check(
        &human,
        "api",
        &[
            CheckItem { command: " make fmt ".into(), timeout_s: 30 },
            CheckItem { command: "  ".into(), timeout_s: 60 },
            CheckItem { command: "make test".into(), timeout_s: 120 },
        ],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    assert_eq!(
        s.project("api").unwrap().checks,
        [
            CheckItem { command: "make fmt".into(), timeout_s: 30 },
            CheckItem { command: "make test".into(), timeout_s: 120 },
        ]
    );
    s.set_check(
        &human,
        "api",
        &[CheckItem { command: "make check".into(), timeout_s: 60 }],
        CheckMode::Parallel,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    let p = s.project("api").unwrap();
    assert_eq!(p.checks, [CheckItem { command: "make check".into(), timeout_s: 60 }]);
    assert_eq!(p.check_mode, CheckMode::Parallel);
    s.set_check(
        &human,
        "api",
        &[CheckItem { command: "make check".into(), timeout_s: 60 }],
        CheckMode::Sequential,
        CheckOnFailure::RunAll,
    )
    .unwrap();
    assert_eq!(s.project("api").unwrap().check_mode, CheckMode::Sequential);
    assert_eq!(s.project("api").unwrap().check_on_failure, CheckOnFailure::RunAll);
    s.set_check(
        &human,
        "api",
        &[CheckItem { command: "make check".into(), timeout_s: 60 }],
        CheckMode::Sequential,
        CheckOnFailure::Stop,
    )
    .unwrap();

    let snap = repo::snapshot(&dir, &CodeSpec::Commits(vec![head(&dir)])).unwrap();
    let up = to_review(Some(CodeChange::Round(snap)));
    assert_eq!(
        s.check_for(&agent(), &t.reference, &up).unwrap(),
        Some(vec![CheckItem { command: "make check".into(), timeout_s: 60 }])
    );
    // A human move and `none: true` skip the check.
    assert_eq!(s.check_for(&human, &t.reference, &up).unwrap(), None);
    // The check does not run for an agent that cannot move the task.
    let other = Actor::Agent("other".into());
    assert!(matches!(s.check_for(&other, &t.reference, &up), Err(Error::Forbidden(_))));
    assert_eq!(s.check_for(&agent(), &t.reference, &to_review(Some(CodeChange::None))).unwrap(), None);
    // A move without the needed code gives the error before the check runs (M-21).
    let err = s.check_for(&agent(), &t.reference, &to_review(None)).unwrap_err();
    assert!(err.to_string().contains("needs code"), "{err}");
    // No move to review: no check.
    let comment = TaskUpdate { comment: Some("hi".into()), ..Default::default() };
    assert_eq!(s.check_for(&agent(), &t.reference, &comment).unwrap(), None);

    let err = s.update_task(&agent(), &t.reference, up.clone()).unwrap_err();
    assert_eq!(err.to_string(), format!("{} needs a passed check", t.reference));

    // A failure adds one work log line with the output.
    let outcome = check::run(&dir, "echo boom; exit 3", std::time::Duration::from_secs(10));
    s.record_check_failure(&agent(), &t.reference, &outcome).unwrap();
    let log = s.task_detail(&t.reference).unwrap().logs;
    assert!(
        log.last().unwrap().body.starts_with("check failed\n✗ echo boom; exit 3: failed (exit 3, "),
        "{}",
        log.last().unwrap().body
    );
    assert!(log.last().unwrap().body.ends_with("boom"));

    // A pass is saved on the round.
    let moved = s.update_task(&agent(), &t.reference, TaskUpdate { check: Some(42), ..up }).unwrap();
    assert_eq!(moved.status, Status::Review);
    let rounds = s.task_detail(&t.reference).unwrap().rounds;
    assert_eq!(rounds.last().unwrap().check_secs, Some(42));

    // A human move skips the check.
    s.update_task(&human, &t.reference, TaskUpdate { status: Some(Status::Doing), ..Default::default() }).unwrap();
    s.update_task(&human, &t.reference, TaskUpdate { status: Some(Status::Review), ..Default::default() }).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn repo_path_is_saved_at_link() {
    let dir = platform::real_path(&repo("path")).unwrap();
    let mut s = Service::open_in_memory().unwrap();
    s.create_project("api", "API").unwrap();
    let id = format!("path:{}", dir.display());
    s.link_repo("api", &id, None).unwrap();
    assert_eq!(s.repo_path("api").unwrap(), None);
    // `kartaro mcp` fills a missing path (A-21).
    s.remember_repo_path(&dir).unwrap();
    assert_eq!(s.repo_path("api").unwrap(), Some(dir.clone()));
    // A new link with a path changes it. A folder that does not exist is not given.
    s.link_repo("api", &id, Some(Path::new("/no/such/folder"))).unwrap();
    assert_eq!(s.repo_path("api").unwrap(), None);
    // `remember_repo_path` does not change a saved path.
    s.remember_repo_path(&dir).unwrap();
    assert_eq!(s.repo_path("api").unwrap(), None);
    s.link_repo("api", &id, Some(&dir)).unwrap();
    assert_eq!(s.repo_path("api").unwrap(), Some(dir.clone()));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The changes of the branch `work` since `last`.
fn since(dir: &Path, last: &CodeSnapshot, base: &str) -> Option<String> {
    let spec = CodeSpec::Branch { branch: "work".into(), base: base.into() };
    let snap = repo::snapshot(dir, &spec).unwrap();
    repo::since(dir, last.range.as_ref().unwrap(), &snap)
}

#[test]
fn the_changes_since_the_last_round() {
    let dir = repo("since");
    write(&dir, "a.txt", "1\n2\n3\n4\n5\n6\n7\n8\n9\n");
    commit(&dir, "Base");
    git(&dir, &["checkout", "-q", "-b", "work"]);
    write(&dir, "b.txt", "first\n");
    commit(&dir, "Round 1");
    let spec = CodeSpec::Branch { branch: "work".into(), base: "main".into() };
    let first = repo::snapshot(&dir, &spec).unwrap();

    // The same base: only the new commit.
    write(&dir, "c.txt", "second\n");
    commit(&dir, "Fix");
    let text = since(&dir, &first, "main").unwrap();
    assert!(text.contains("+second") && !text.contains("first"), "{text}");

    // A rebase brings the change of another card. It does not show.
    git(&dir, &["checkout", "-q", "main"]);
    write(&dir, "a.txt", "ONE\n2\n3\n4\n5\n6\n7\n8\n9\n");
    commit(&dir, "Other card");
    git(&dir, &["checkout", "-q", "work"]);
    git(&dir, &["rebase", "-q", "main"]);
    let text = since(&dir, &first, "main").unwrap();
    assert!(text.contains("+second") && !text.contains("ONE") && !text.contains("first"), "{text}");
    // A rebase with no conflict and no change gives an empty patch.
    let second = repo::snapshot(&dir, &spec).unwrap();
    assert_eq!(since(&dir, &second, "main").as_deref(), Some(""));

    // A commit that is not there: git fails, so the changes are not known.
    let gone = ("1".repeat(40), "2".repeat(40));
    assert_eq!(repo::since(&dir, &gone, &repo::snapshot(&dir, &spec).unwrap()), None);

    // The service keeps the range and the patch.
    let (mut s, t) = setup(true);
    assert_eq!(s.last_round_range(&t.reference).unwrap(), None);
    let round = CodeSnapshot { since: Some("diff".into()), ..first.clone() };
    s.update_task(&agent(), &t.reference, to_review(Some(CodeChange::Round(round)))).unwrap();
    assert_eq!(s.last_round_range(&t.reference).unwrap(), first.range);
    let saved = s.task_detail(&t.reference).unwrap().rounds.remove(0);
    assert!(saved.since);
    assert_eq!(s.code_patches(saved.id).unwrap().since.as_deref(), Some("diff"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A repository with a conflict in `b.txt`: the branch `work` has `Round 1` and `Fix` on `main`,
/// then `main` gets `Other card` and `Conflict`. Returns the folder and the round of `work`.
fn conflict_repo(name: &str) -> (PathBuf, CodeSnapshot) {
    let dir = repo(name);
    git(&dir, &["checkout", "-q", "-b", "work"]);
    write(&dir, "b.txt", "first\n");
    commit(&dir, "Round 1");
    write(&dir, "c.txt", "second\n");
    commit(&dir, "Fix");
    let spec = CodeSpec::Branch { branch: "work".into(), base: "main".into() };
    let round = repo::snapshot(&dir, &spec).unwrap();
    git(&dir, &["checkout", "-q", "main"]);
    write(&dir, "a.txt", "ONE\n");
    commit(&dir, "Other card");
    write(&dir, "b.txt", "different\n");
    commit(&dir, "Conflict");
    git(&dir, &["checkout", "-q", "work"]);
    (dir, round)
}

/// Runs git and gives its exit code. `git` needs a code 0.
fn git_code(dir: &Path, args: &[&str]) -> i32 {
    Command::new("git").arg("-C").arg(dir).args(args).output().unwrap().status.code().unwrap()
}

/// Solves the conflict in `b.txt` with `both`.
fn solve(dir: &Path) {
    write(dir, "b.txt", "both\n");
    git(dir, &["add", "b.txt"]);
}

/// `true` when `text` shows only the solution of the conflict: the lines with the markers go and
/// `both` comes. The change of the other card and the old code of the author do not show.
fn only_the_solution(text: &str) -> bool {
    let lines = ["-<<<<<<<", "-different", "-=======", "-first", "->>>>>>>", "+both"];
    lines.iter().all(|l| text.contains(l)) && !text.contains("ONE") && !text.contains("+second")
}

#[test]
fn the_changes_since_the_last_round_show_the_solution_of_a_conflict() {
    // The author rebases `work` on `main` and solves the conflict. A new commit comes after it.
    let (dir, round) = conflict_repo("since-rebase");
    assert_eq!(git_code(&dir, &["rebase", "-q", "main"]), 1);
    solve(&dir);
    git(&dir, &["-c", "core.editor=true", "rebase", "--continue"]);
    write(&dir, "d.txt", "third\n");
    commit(&dir, "Fix 2");
    let text = since(&dir, &round, "main").unwrap();
    assert!(only_the_solution(&text) && text.contains("+third"), "{text}");
    let _ = std::fs::remove_dir_all(&dir);

    // The author merges `main` into `work` and solves the conflict: the same changes.
    let (dir, round) = conflict_repo("since-merge");
    assert_eq!(git_code(&dir, &["merge", "-q", "--no-edit", "main"]), 1);
    solve(&dir);
    git(&dir, &["commit", "-q", "-m", "Merge main"]);
    let text = since(&dir, &round, "main").unwrap();
    assert!(only_the_solution(&text), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_owner_and_the_human_resolve_a_note() {
    let (mut s, t) = setup(true);
    let r = t.reference.as_str();
    s.update_task(&agent(), r, to_review(Some(CodeChange::Round(snapshot())))).unwrap();
    let round_id = s.task_detail(r).unwrap().rounds[0].id;
    let at = LineRef {
        round_id,
        round: 0,
        path: "lib.rs".into(),
        start: 1,
        start_side: Side::New,
        line: 1,
        side: Side::New,
        code: "fn a() {}".into(),
    };
    let notes = vec![LineNote { at, body: "Rename it".into() }];
    let up = TaskUpdate { status: Some(Status::Todo), notes, comment: Some("See".into()), ..Default::default() };
    s.update_task(&Actor::Human, r, up).unwrap();
    let find = |s: &Service| s.task_detail(r).unwrap().comment_list.into_iter().find(|c| c.note.is_some()).unwrap();
    let id = find(&s).id;
    assert!(find(&s).open_note());

    // Without the card, an agent cannot resolve. It can in the call that takes the card.
    assert!(matches!(s.resolve_note(&agent(), r, id, true), Err(Error::Forbidden(_))));
    let up = TaskUpdate { status: Some(Status::Doing), resolve_notes: vec![id], ..Default::default() };
    s.update_task(&agent(), r, up).unwrap();
    assert_eq!(find(&s).resolved.unwrap().0, "claude");
    // The second one keeps the first name.
    s.resolve_note(&Actor::Human, r, id, true).unwrap();
    assert_eq!(find(&s).resolved.unwrap().0, "claude");
    assert!(matches!(s.resolve_note(&agent(), r, id, false), Err(Error::Forbidden(_))));
    s.resolve_note(&Actor::Human, r, id, false).unwrap();
    assert!(find(&s).open_note());
    let plain = s.task_detail(r).unwrap().comment_list.into_iter().find(|c| c.note.is_none()).unwrap();
    assert!(s.resolve_note(&Actor::Human, r, plain.id, true).is_err());
}
