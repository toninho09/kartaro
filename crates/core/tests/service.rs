// Clippy allows `unwrap` in a test, but not in the helper functions of this file.
#![allow(clippy::unwrap_used)]

mod common;

use kartaro_core::*;
use std::time::Duration;

fn agent(name: &str) -> Actor {
    Actor::Agent(name.into())
}

fn setup() -> Service {
    let mut s = Service::open_in_memory().unwrap();
    s.create_project("api", "API").unwrap();
    s
}

fn add(s: &mut Service, title: &str, f: impl FnOnce(&mut NewTask)) -> Task {
    let mut n = NewTask { title: title.into(), ..Default::default() };
    f(&mut n);
    s.create_task(&Actor::Human, "api", n).unwrap()
}

fn pid(s: &Service) -> i64 {
    s.project("api").unwrap().id
}

#[test]
fn open_task_states_reads_only_the_open_tasks() {
    let mut s = setup();
    let t = add(&mut s, "Work", |n| n.description = "A long text".into());
    s.update_task(&agent("claude"), &t.reference, TaskUpdate { status: Some(Status::Doing), ..Default::default() })
        .unwrap();
    add(&mut s, "Done", |n| n.status = Some(Status::Done));
    let states = s.open_task_states().unwrap();
    assert_eq!(states.len(), 1);
    assert_eq!(states[0].reference, t.reference);
    assert_eq!(states[0].status, Status::Doing);
    // An agent that moves a task to doing is its owner (P-15).
    assert_eq!(states[0].owner.as_deref(), Some("claude"));
    assert!(states[0].lease_at.is_some());

    // A task of an archived project is not in the list.
    s.archive_project("api", true).unwrap();
    assert!(s.open_task_states().unwrap().is_empty());
}

#[test]
fn toggle_tag_adds_and_removes_one_tag() {
    let mut s = setup();
    let t = add(&mut s, "Work", |n| n.tags = vec!["ui".into()]);

    // The clean-up of `update_task` applies: one tag, in lower case, without `#`.
    let t = s.toggle_tag(&Actor::Human, &t.reference, "#API", true).unwrap();
    assert_eq!(t.tags, vec!["api", "ui"]);
    let changes = |s: &Service| s.task_detail(&t.reference).unwrap().changes;
    assert_eq!(changes(&s).iter().filter(|c| c.field == "tags").count(), 1);

    // The tag is there already: no change and no row in `task_changes`.
    let seq = s.last_seq().unwrap();
    let same = s.toggle_tag(&Actor::Human, &t.reference, "api", true).unwrap();
    assert_eq!(same.tags, t.tags);
    assert_eq!(same.updated_at, t.updated_at);
    assert_eq!(s.last_seq().unwrap(), seq, "no event");
    assert_eq!(changes(&s).iter().filter(|c| c.field == "tags").count(), 1);

    // The removal records the change from `api, ui` to `ui`. The list is newest first.
    let t = s.toggle_tag(&Actor::Human, &t.reference, "api", false).unwrap();
    assert_eq!(t.tags, vec!["ui"]);
    let last = changes(&s).into_iter().find(|c| c.field == "tags").unwrap();
    assert_eq!((last.old_value, last.new_value), ("api, ui".to_string(), "ui".to_string()));

    // An empty tag and two tags in one call are errors.
    assert!(s.toggle_tag(&Actor::Human, &t.reference, " ", true).is_err());
    assert!(s.toggle_tag(&Actor::Human, &t.reference, "a b", true).is_err());
    assert_eq!(s.task(&t.reference).unwrap().tags, vec!["ui"]);
}

#[test]
fn update_task_to_doing_uses_the_new_dependencies() {
    let mut s = setup();
    add(&mut s, "Work", |n| n.priority = Some(0));
    let open = add(&mut s, "Open", |_| {});
    let work = s.next_task("claude", pid(&s), "").unwrap().unwrap();
    assert_eq!(work.title, "Work");
    // The human puts the task back to todo.
    s.place_task(&work.reference, Status::Todo, None).unwrap();

    // A dependency alone is accepted (rule 6).
    let dep = TaskUpdate { waits_on: Some(vec![open.reference.clone()]), ..Default::default() };
    s.update_task(&agent("claude"), &work.reference, dep).unwrap();
    let after = s.task(&work.reference).unwrap();
    assert_eq!((after.status, after.waits_on), (Status::Todo, vec!["api#2".to_string()]));

    // The dependency and the move to doing in one write: the write fails and nothing changes.
    // The dependency from the first write stays.
    s.place_task(&work.reference, Status::Todo, None).unwrap();
    let up =
        TaskUpdate { waits_on: Some(vec![open.reference.clone()]), status: Some(Status::Doing), ..Default::default() };
    let err = s.update_task(&agent("claude"), &work.reference, up).unwrap_err();
    assert!(matches!(err, Error::Forbidden(ref m) if m == "api#1 waits on api#2"), "{err:?}");
    // The error does not name a finished dependency.
    let done = add(&mut s, "Done", |_| {}).reference;
    s.place_task(&done, Status::Done, None).unwrap();
    let up = TaskUpdate {
        waits_on: Some(vec![done, open.reference.clone()]),
        status: Some(Status::Doing),
        ..Default::default()
    };
    let err = s.update_task(&agent("claude"), &work.reference, up).unwrap_err();
    assert!(matches!(err, Error::Forbidden(ref m) if m == "api#1 waits on api#2"), "{err:?}");
    let after = s.task(&work.reference).unwrap();
    assert_eq!((after.status, after.owner.as_deref(), after.waits_on.len()), (Status::Todo, None, 1));

    // A finished dependency does not block the move.
    s.place_task(&open.reference, Status::Done, None).unwrap();
    let up =
        TaskUpdate { waits_on: Some(vec![open.reference.clone()]), status: Some(Status::Doing), ..Default::default() };
    let after = s.update_task(&agent("claude"), &work.reference, up).unwrap();
    assert_eq!((after.status, after.waiting), (Status::Doing, false));
}

#[test]
fn waits_on_rejects_a_cycle() {
    let mut s = setup();
    let a = add(&mut s, "A", |_| {});
    let b = add(&mut s, "B", |_| {});
    let c = add(&mut s, "C", |_| {});
    let deps = |refs: &[&str]| TaskUpdate {
        waits_on: Some(refs.iter().map(|r| r.to_string()).collect()),
        ..Default::default()
    };

    s.update_task(&Actor::Human, &a.reference, deps(&[&b.reference])).unwrap();
    // A -> B, B -> A.
    let err = s.update_task(&Actor::Human, &b.reference, deps(&[&a.reference])).unwrap_err();
    assert!(matches!(err, Error::Invalid(ref m) if m == "api#1 already waits on api#2"), "{err:?}");

    // A -> B, B -> C, C -> A. Nothing changes.
    s.update_task(&Actor::Human, &b.reference, deps(&[&c.reference])).unwrap();
    let err = s.update_task(&Actor::Human, &c.reference, deps(&[&a.reference])).unwrap_err();
    assert!(matches!(err, Error::Invalid(ref m) if m == "api#2 already waits on api#3"), "{err:?}");
    assert!(s.task(&c.reference).unwrap().waits_on.is_empty());
    assert_eq!(s.task(&b.reference).unwrap().waits_on, vec!["api#3".to_string()]);

    // The same task twice in the list is not a cycle. An empty list removes the dependencies.
    s.update_task(&Actor::Human, &b.reference, deps(&[&c.reference, &c.reference])).unwrap();
    s.update_task(&Actor::Human, &a.reference, deps(&[])).unwrap();
    assert!(s.task(&a.reference).unwrap().waits_on.is_empty());
}

#[test]
fn a_subtask_cannot_wait_on_its_parent() {
    let mut s = setup();
    let parent = add(&mut s, "Parent", |_| {});
    let sub = add(&mut s, "Sub", |n| n.parent = Some("api#1".into()));
    let other = add(&mut s, "Other", |n| n.waits_on = vec!["api#1".into()]);
    let deps = |r: &str| TaskUpdate { waits_on: Some(vec![r.into()]), ..Default::default() };
    let parent_is = |r: &str| TaskUpdate { parent: Some(Some(r.into())), ..Default::default() };
    let refused = |r: Result<Task, Error>, text: &str| {
        let err = r.unwrap_err();
        assert!(matches!(err, Error::Invalid(ref m) if m == text), "{err:?}");
    };

    // Directly, and through a task that waits on the parent.
    refused(s.update_task(&Actor::Human, &sub.reference, deps("api#1")), "api#1 already waits on api#2");
    refused(s.update_task(&Actor::Human, &sub.reference, deps("api#3")), "api#1 already waits on api#2");
    // The parent cannot wait on a task that waits on it.
    refused(s.update_task(&Actor::Human, &parent.reference, deps("api#3")), "api#3 already waits on api#1");
    // A new parent for a task that waits on it.
    refused(s.update_task(&Actor::Human, &other.reference, parent_is("api#1")), "api#1 already waits on api#3");
    // A new subtask. The number is not used.
    let new = NewTask {
        title: "New".into(),
        parent: Some("api#1".into()),
        waits_on: vec!["api#3".into()],
        ..Default::default()
    };
    refused(s.create_task(&Actor::Human, "api", new), "api#1 already waits on api#4");
    assert_eq!(add(&mut s, "Next", |_| {}).reference, "api#4");

    // A subtask that moves to a new parent can wait on its old parent.
    let up = TaskUpdate { waits_on: Some(vec!["api#1".into()]), ..parent_is("api#4") };
    s.update_task(&Actor::Human, &sub.reference, up).unwrap();
    s.update_task(&Actor::Human, &sub.reference, deps("api#4")).unwrap_err();
    let back = TaskUpdate { waits_on: Some(Vec::new()), ..parent_is("api#1") };
    s.update_task(&Actor::Human, &sub.reference, back).unwrap();

    // A subtask can wait on its sibling.
    let sibling = add(&mut s, "Sibling", |n| n.parent = Some("api#1".into()));
    s.update_task(&Actor::Human, &sub.reference, deps(&sibling.reference)).unwrap();
}

/// A code round with no commit.
fn empty_round() -> CodeChange {
    CodeChange::Round(CodeSnapshot {
        branch: None,
        base: None,
        commits: Vec::new(),
        files: Vec::new(),
        patch: None,
        images: Vec::new(),
        range: None,
        since: None,
    })
}

/// The body of a comment of a dependency and `true` when it is cut.
fn comment_text(c: &Option<DependencyComment>) -> Option<(&str, bool)> {
    c.as_ref().map(|c| (c.body.as_str(), c.cut))
}

#[test]
fn dependency_results_give_the_work_summary_and_the_last_comment() {
    let mut s = setup();
    s.link_repo("api", "path:/nowhere", Some(std::path::Path::new("/"))).unwrap();
    let review = Rule { enabled: true, ..Default::default() };
    s.set_workflow(&Actor::Human, "api", Workflow { review, ..Default::default() }).unwrap();
    // The author and the reviewer have the same name.
    let pi = agent("pi");
    // A comment and its code round in one call: `update_task` writes the comment before the round.
    let send = |s: &mut Service, r: &str, comment: &str| {
        let up = TaskUpdate {
            status: Some(Status::Review),
            code: Some(empty_round()),
            comment: Some(comment.into()),
            ..Default::default()
        };
        s.update_task(&pi, r, up).unwrap();
    };
    let back = |s: &mut Service, r: &str| {
        let up = TaskUpdate { status: Some(Status::Doing), ..Default::default() };
        s.update_task(&pi, r, up).unwrap();
    };
    // The reviewer `pi` gives its verdict.
    let verdict = |s: &mut Service, r: &str, v: Verdict| {
        let candidate = s.run_candidates("api").unwrap().remove(0);
        let run = s.claim_run(&candidate, &kartaro_core::config::Config::default()).unwrap().unwrap();
        s.review_task(&pi, r, v, "Reviewer comment", Some(run.id), &[]).unwrap();
    };
    let done = |s: &mut Service, r: &str| {
        let up = TaskUpdate { status: Some(Status::Done), ..Default::default() };
        s.update_task(&Actor::Human, r, up).unwrap();
    };
    // The body has 1024 bytes: the cut removes `é` and the rest.
    let long = format!("{}é not shown", "a".repeat(1023));
    let cards: Vec<Task> = ["One round", "Three rounds", "No code", "No owner", "Comment after code"]
        .map(|title| add(&mut s, title, |n| n.status = Some(Status::Doing)))
        .into();
    let [one, three, no_code, no_owner, after] = &cards[..] else { unreachable!() };
    // One round: one comment.
    back(&mut s, &one.reference);
    send(&mut s, &one.reference, &long);
    verdict(&mut s, &one.reference, Verdict::Approve);
    done(&mut s, &one.reference);
    // Three rounds: the comment of the first round and the comment of the last one.
    // The board saves its times in seconds: each round is in a later second than the one before.
    back(&mut s, &three.reference);
    send(&mut s, &three.reference, "Summary of the work");
    verdict(&mut s, &three.reference, Verdict::Changes);
    back(&mut s, &three.reference);
    common::next_second();
    send(&mut s, &three.reference, "Second comment");
    verdict(&mut s, &three.reference, Verdict::Approve);
    back(&mut s, &three.reference);
    common::next_second();
    send(&mut s, &three.reference, "Last comment");
    verdict(&mut s, &three.reference, Verdict::Approve);
    done(&mut s, &three.reference);
    // No code: the last comment of the owner.
    back(&mut s, &no_code.reference);
    let up = TaskUpdate { comment: Some("No code".into()), ..Default::default() };
    s.update_task(&pi, &no_code.reference, up).unwrap();
    done(&mut s, &no_code.reference);
    // No owner: the author is the agent of the code round.
    send(&mut s, &no_owner.reference, "No owner");
    verdict(&mut s, &no_owner.reference, Verdict::Approve);
    done(&mut s, &no_owner.reference);
    // A code round with no comment, then one comment after the round.
    let up = TaskUpdate { status: Some(Status::Review), code: Some(empty_round()), ..Default::default() };
    s.update_task(&pi, &after.reference, up).unwrap();
    common::next_second();
    let up = TaskUpdate { comment: Some("Only comment".into()), ..Default::default() };
    s.update_task(&pi, &after.reference, up).unwrap();
    verdict(&mut s, &after.reference, Verdict::Approve);
    done(&mut s, &after.reference);

    let waits: Vec<String> = cards.iter().map(|t| t.reference.clone()).collect();
    let task = add(&mut s, "Use all", |n| n.waits_on = waits);
    let results = s.dependency_results(task.id).unwrap();
    let titles: Vec<&str> = results.iter().map(|r| r.title.as_str()).collect();
    assert_eq!(titles, ["One round", "Three rounds", "No code", "No owner", "Comment after code"]);
    // One round: the comment is cut at 1 KiB. The review comment of `pi` does not count.
    let cut = "a".repeat(1023);
    assert_eq!(comment_text(&results[0].work_summary), Some((cut.as_str(), true)));
    assert_eq!(comment_text(&results[0].last_comment), None);
    // Three rounds: the first comment and the last one. The second comment is out.
    assert_eq!(comment_text(&results[1].work_summary), Some(("Summary of the work", false)));
    assert_eq!(comment_text(&results[1].last_comment), Some(("Last comment", false)));
    // No code: the last comment of the owner.
    assert_eq!(comment_text(&results[2].work_summary), Some(("No code", false)));
    assert_eq!(comment_text(&results[2].last_comment), None);
    // No owner: the author of the code round.
    assert_eq!(comment_text(&results[3].work_summary), Some(("No owner", false)));
    assert_eq!(comment_text(&results[3].last_comment), None);
    // Comment after code: no work summary, and the only comment is the last comment.
    assert_eq!(comment_text(&results[4].work_summary), None);
    assert_eq!(comment_text(&results[4].last_comment), Some(("Only comment", false)));
    for r in &results {
        assert!(r.commits.is_empty() && r.commits_more == 0);
    }
}

#[test]
fn text_limits() {
    let mut s = setup();
    let t = add(&mut s, "Limit", |_| {});
    let kib = |n: usize| "a".repeat(n);
    let tag = |n: usize| vec!["t".repeat(n)];
    let steps = |n: usize| vec![Step { text: "s".into(), done: false }; n];
    let new = |title: String, description: String, tags: Vec<String>, steps: Vec<Step>| NewTask {
        title,
        description,
        tags,
        steps,
        ..Default::default()
    };
    let up =
        |title: Option<String>, description: Option<String>, tags: Option<Vec<String>>, steps: Option<Vec<Step>>| {
            TaskUpdate { title, description, tags, steps, ..Default::default() }
        };
    let limit = 16 * 1024;

    // At the limit: the two writes accept the task.
    let big = new(kib(limit), kib(limit), tag(MAX_TAG_BYTES), steps(MAX_STEPS));
    s.create_task(&Actor::Human, "api", big).unwrap();
    let big = up(Some(kib(limit)), Some(kib(limit)), Some(tag(MAX_TAG_BYTES)), Some(steps(MAX_STEPS)));
    let after = s.update_task(&Actor::Human, &t.reference, big).unwrap();
    assert_eq!((after.title.len(), after.steps.len(), after.tags.len()), (limit, MAX_STEPS, 1));

    // One unit above the limit: each field fails in the two writes, and nothing changes.
    let long_tag = format!("tag '{}' is longer than 64 bytes", "t".repeat(MAX_TAG_BYTES + 1));
    let cases = [
        (
            "title is larger than 16 KiB".to_string(),
            new(kib(limit + 1), String::new(), vec![], vec![]),
            up(Some(kib(limit + 1)), None, None, None),
        ),
        (
            "description is larger than 16 KiB".to_string(),
            new("T".into(), kib(limit + 1), vec![], vec![]),
            up(None, Some(kib(limit + 1)), None, None),
        ),
        (
            long_tag,
            new("T".into(), String::new(), tag(MAX_TAG_BYTES + 1), vec![]),
            up(None, None, Some(tag(MAX_TAG_BYTES + 1)), None),
        ),
        (
            "a task has at most 500 steps".to_string(),
            new("T".into(), String::new(), vec![], steps(MAX_STEPS + 1)),
            up(None, None, None, Some(steps(MAX_STEPS + 1))),
        ),
    ];
    for (message, new, up) in cases {
        assert_eq!(s.create_task(&Actor::Human, "api", new).unwrap_err().to_string(), message);
        assert_eq!(s.update_task(&Actor::Human, &t.reference, up).unwrap_err().to_string(), message);
    }
    let after = s.task(&t.reference).unwrap();
    assert_eq!((after.title.len(), after.steps.len()), (limit, MAX_STEPS));
    assert_eq!(s.list_tasks(None, "", None).unwrap().len(), 2);
}

#[test]
fn attachments_follow_the_data_directory() {
    let root = std::env::temp_dir().join(format!("kartaro-core-move-home-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let home = root.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let path = home.join("kartaro.db");
    let source = root.join("shot.png");
    std::fs::write(&source, [1, 2, 3]).unwrap();
    {
        let mut svc = Service::open(&path).unwrap();
        svc.create_project("api", "API").unwrap();
        svc.create_task(&Actor::Human, "api", NewTask { title: "Shot".into(), ..Default::default() }).unwrap();
        let a = svc.add_attachment(&Actor::Human, "api#1", &source).unwrap();
        assert!(a.file.starts_with(home.to_string_lossy().as_ref()), "{}", a.file);
        assert!(std::path::Path::new(&a.file).exists());
    }
    // The row holds only the file name.
    let conn = rusqlite::Connection::open(&path).unwrap();
    let file: String = conn.query_row("SELECT file FROM attachments", [], |r| r.get(0)).unwrap();
    assert!(!file.contains(std::path::is_separator), "{file}");
    // Windows does not rename the folder of an open file.
    drop(conn);

    // The human moves the data directory. The attachment follows.
    let moved = root.join("moved");
    std::fs::rename(&home, &moved).unwrap();
    let mut svc = Service::open(&moved.join("kartaro.db")).unwrap();
    let a = svc.task_detail("api#1").unwrap().attachments.remove(0);
    assert!(a.file.starts_with(moved.to_string_lossy().as_ref()), "{}", a.file);
    assert!(std::path::Path::new(&a.file).exists());
    svc.delete_attachment("api#1", a.id).unwrap();
    assert!(!std::path::Path::new(&a.file).exists());
    drop(svc);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn memory_service_removes_its_files() {
    let dir = {
        let mut svc = Service::open_in_memory().unwrap();
        svc.create_project("api", "API").unwrap();
        svc.create_task(&Actor::Human, "api", NewTask { title: "T".into(), ..Default::default() }).unwrap();
        let a = svc.add_attachment_bytes(&Actor::Human, "api#1", "a.txt", None, b"hi").unwrap();
        let dir = std::path::PathBuf::from(&a.file).parent().unwrap().to_path_buf();
        assert!(std::path::Path::new(&a.file).exists());
        dir
    };
    assert!(!dir.exists());
}

#[test]
fn agent_names_are_valid() {
    // The case stays. The spaces at the ends go.
    assert_eq!(Actor::agent("  Claude-Code_1.x ").unwrap(), Actor::Agent("Claude-Code_1.x".into()));
    assert_eq!(Actor::agent("").unwrap_err().to_string(), "agent name cannot be empty");
    Actor::agent(&"a".repeat(64)).unwrap();
    assert_eq!(Actor::agent(&"a".repeat(65)).unwrap_err().to_string(), "agent name is too long (max 64 bytes)");
    assert_eq!(
        Actor::agent("claude code").unwrap_err().to_string(),
        "agent name 'claude code' has invalid characters; use letters, digits, '.', '_' and '-'"
    );
    assert_eq!(Actor::agent("Human").unwrap_err().to_string(), "agent name 'Human' is reserved");
    assert_eq!(Actor::Human.check().unwrap(), ());

    // Each write of an agent with a bad name fails and changes nothing.
    let mut svc = setup();
    let task = add(&mut svc, "Claim", |_| {});
    let reserved = "agent name 'human' is reserved";
    assert_eq!(svc.next_task("human", pid(&svc), "").unwrap_err().to_string(), reserved);
    assert!(svc.ask_human("human", &task.reference, &[]).unwrap_err().to_string().contains(reserved));
    assert!(svc.task(&task.reference).unwrap().owner.is_none());
    let bad = Actor::Agent("bad name".into());
    let up = TaskUpdate { title: Some("x".into()), ..Default::default() };
    assert!(svc.update_task(&bad, &task.reference, up).unwrap_err().to_string().starts_with("agent name"));
    assert!(svc.create_task(&bad, "api", NewTask { title: "x".into(), ..Default::default() }).is_err());
    assert!(svc.add_log(&bad, &task.reference, "line").is_err());
    assert!(svc.delete_task(&bad, &task.reference).is_err());
    assert!(svc.set_paused(&bad, "api", true).is_err());
    assert!(svc.task(&task.reference).unwrap().title == "Claim");
    assert_eq!(svc.list_tasks(None, "", None).unwrap().len(), 1);
}

#[test]
fn position_rebalances_between_close_neighbors() {
    let mut svc = setup();
    let left = add(&mut svc, "Left", |t| t.status = Some(Status::Todo));
    let right = add(&mut svc, "Right", |t| t.status = Some(Status::Todo));
    for _ in 0..80 {
        let card = add(&mut svc, "Insert", |t| t.status = Some(Status::Todo));
        let moved = svc.place_task(&card.reference, Status::Todo, Some(&right.reference)).unwrap();
        assert!(moved.position < svc.task(&right.reference).unwrap().position);
    }
    let cards = svc.list_tasks(Some(pid(&svc)), "status:todo", None).unwrap();
    assert_eq!(cards.first().unwrap().id, left.id);
    assert_eq!(cards.last().unwrap().id, right.id);
    assert!(cards.windows(2).all(|pair| pair[0].position < pair[1].position));
}

#[test]
fn status_events_distinguish_human_moves() {
    let mut svc = setup();
    let task = add(&mut svc, "Move", |t| t.status = Some(Status::Todo));
    let cursor = svc.last_seq().unwrap();
    svc.next_task("claude", pid(&svc), "").unwrap().unwrap();
    svc.update_task(&Actor::Human, &task.reference, TaskUpdate { status: Some(Status::Review), ..Default::default() })
        .unwrap();
    let events = svc.events_since(cursor).unwrap().unwrap();
    assert_eq!(
        events.iter().map(|event| (event.kind.as_str(), event.human_move)).collect::<Vec<_>>(),
        [("task.moved", false), ("task.moved", true)]
    );
}

#[test]
fn status_checkpoint_keeps_the_first_transition() {
    let mut svc = setup();
    let task = add(&mut svc, "Move", |t| t.status = Some(Status::Todo));
    let (_, cursor) = svc.status_checkpoint(&task.reference).unwrap();
    for status in [Status::Doing, Status::Todo] {
        svc.update_task(&Actor::Human, &task.reference, TaskUpdate { status: Some(status), ..Default::default() })
            .unwrap();
    }
    assert_eq!(svc.status_after(task.id, cursor).unwrap(), Some(Status::Doing));
}

#[test]
fn numbers_and_references() {
    let mut s = setup();
    let a = add(&mut s, "a", |_| {});
    let b = add(&mut s, "b", |n| n.tags = vec!["Auth, ui".into()]);
    assert_eq!(a.reference, "api#1");
    assert_eq!(b.reference, "api#2");
    assert_eq!(b.tags, vec!["auth", "ui"]);
    assert_eq!(s.task_by_id(a.id).unwrap().unwrap().reference, "api#1");
    assert!(s.task_by_id(9999).unwrap().is_none());
}

#[test]
fn next_task_order_and_skips() {
    let mut s = setup();
    let p = pid(&s);
    add(&mut s, "low", |n| n.priority = Some(3));
    add(&mut s, "human", |n| {
        n.priority = Some(0);
        n.human = true
    });
    let blocker = add(&mut s, "blocker", |n| n.status = Some(Status::Backlog));
    add(&mut s, "waiting", |n| {
        n.priority = Some(0);
        n.waits_on = vec![blocker.reference.clone()]
    });
    add(&mut s, "default p2", |_| {});
    add(&mut s, "high", |n| n.priority = Some(1));

    let t = s.next_task("claude", p, "").unwrap().unwrap();
    assert_eq!(t.title, "high");
    assert_eq!(t.status, Status::Doing);
    assert_eq!(t.owner.as_deref(), Some("claude"));
    assert_eq!(s.next_task("codex", p, "").unwrap().unwrap().title, "default p2");
    assert_eq!(s.next_task("codex", p, "").unwrap().unwrap().title, "low");
    assert!(s.next_task("codex", p, "").unwrap().is_none());

    // The waiting task becomes free when its dependency is done.
    s.update_task(&Actor::Human, &blocker.reference, TaskUpdate { status: Some(Status::Done), ..Default::default() })
        .unwrap();
    assert_eq!(s.next_task("codex", p, "").unwrap().unwrap().title, "waiting");
}

#[test]
fn concurrent_claim_gives_task_once() {
    let dir = std::env::temp_dir().join(format!("kartaro-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("k.db");
    let mut s = Service::open(&path).unwrap();
    s.create_project("api", "").unwrap();
    s.create_task(&Actor::Human, "api", NewTask { title: "only".into(), ..Default::default() }).unwrap();
    let p = pid(&s);

    let handles: Vec<_> = (0..8)
        .map(|i| {
            let path = path.clone();
            std::thread::spawn(move || {
                let mut s = Service::open(&path).unwrap();
                s.next_task(&format!("agent{i}"), p, "").unwrap().is_some()
            })
        })
        .collect();
    let wins = handles.into_iter().map(|h| h.join().unwrap()).filter(|w| *w).count();
    assert_eq!(wins, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn agent_cannot_finish_unless_project_allows() {
    let mut s = setup();
    let p = pid(&s);
    add(&mut s, "x", |_| {});
    let t = s.next_task("claude", p, "").unwrap().unwrap();
    let done = TaskUpdate { status: Some(Status::Done), ..Default::default() };
    let err = s.update_task(&agent("claude"), &t.reference, done.clone()).unwrap_err();
    assert!(matches!(err, Error::Forbidden(_)), "{err}");
    assert!(err.to_string().contains("use status review"));

    s.set_agents_can_finish("api", true).unwrap();
    let t = s.update_task(&agent("claude"), &t.reference, done).unwrap();
    assert_eq!(t.status, Status::Done);
}

#[test]
fn agent_create_only_backlog_or_todo() {
    let mut s = setup();
    let new = |st| NewTask { title: "t".into(), status: Some(st), ..Default::default() };
    assert!(s.create_task(&agent("a"), "api", new(Status::Todo)).is_ok());
    assert!(s.create_task(&agent("a"), "api", new(Status::Backlog)).is_ok());
    let t = s.create_task(&agent("a"), "api", new(Status::Review));
    assert!(matches!(t, Err(Error::Forbidden(_))));
    assert_eq!(s.create_task(&agent("a"), "api", new(Status::Todo)).unwrap().created_by, "a");
}

#[test]
fn other_agent_cannot_move_claimed_task() {
    let mut s = setup();
    let p = pid(&s);
    add(&mut s, "x", |_| {});
    let t = s.next_task("claude", p, "").unwrap().unwrap();
    let review = TaskUpdate { status: Some(Status::Review), ..Default::default() };
    assert!(matches!(s.update_task(&agent("codex"), &t.reference, review), Err(Error::Forbidden(_))));
    // A comment from another agent is fine.
    let c = TaskUpdate { comment: Some("note".into()), ..Default::default() };
    assert!(s.update_task(&agent("codex"), &t.reference, c).is_ok());
    // A comment with another change is not fine.
    let c = TaskUpdate { comment: Some("note".into()), title: Some("new".into()), ..Default::default() };
    assert!(matches!(s.update_task(&agent("codex"), &t.reference, c), Err(Error::Forbidden(_))));
    assert_eq!(s.task(&t.reference).unwrap().title, "x");
}

#[test]
fn agent_takes_unowned_task_in_doing() {
    let mut s = setup();
    // A human moves the task to `doing`: no owner, no lease.
    let t = add(&mut s, "x", |_| {});
    let t = s
        .update_task(&Actor::Human, &t.reference, TaskUpdate { status: Some(Status::Doing), ..Default::default() })
        .unwrap();
    assert_eq!(t.owner, None);
    assert!(t.lease_at.is_none());
    let (status_at, position) = (t.status_at, t.position);

    // A comment does not take the task.
    let c = TaskUpdate { comment: Some("note".into()), ..Default::default() };
    s.update_task(&agent("claude"), &t.reference, c).unwrap();
    assert_eq!(s.task(&t.reference).unwrap().owner, None);

    // An explicit write of `doing` takes the task and starts the lease. The task does not move:
    // no change of status, `status_at` or position.
    let up = TaskUpdate { status: Some(Status::Doing), ..Default::default() };
    let t = s.update_task(&agent("claude"), &t.reference, up).unwrap();
    assert_eq!(t.owner.as_deref(), Some("claude"));
    assert!(t.lease_at.is_some());
    assert_eq!((t.status, t.status_at, t.position), (Status::Doing, status_at, position));

    // The new change of owner is there, and the last change of status stays the move of the human.
    let rows: Vec<(String, String, String, String)> = s
        .task_detail(&t.reference)
        .unwrap()
        .changes
        .iter()
        .map(|c| (c.field.clone(), c.old_value.clone(), c.new_value.clone(), c.actor_kind.clone()))
        .collect();
    assert!(rows.contains(&("owner".into(), "none".into(), "claude".into(), "agent".into())), "{rows:?}");
    let last = rows.iter().rev().find(|r| r.0 == "status").unwrap();
    assert_eq!((last.1.as_str(), last.2.as_str(), last.3.as_str()), ("todo", "doing", "human"));

    // After the takeover the agent can ask a human.
    let qs = [question("Use Postgres?", &["yes", "no"], false)];
    s.ask_human("claude", &t.reference, &qs).unwrap();

    // The task of another agent keeps the error.
    let up = TaskUpdate { status: Some(Status::Doing), ..Default::default() };
    let err = s.update_task(&agent("codex"), &t.reference, up).unwrap_err();
    assert!(err.to_string().contains("belongs to claude"), "{err}");

    // A human-only task does not get an owner.
    let h = add(&mut s, "human", |n| n.human = true);
    s.update_task(&Actor::Human, &h.reference, TaskUpdate { status: Some(Status::Doing), ..Default::default() })
        .unwrap();
    let up = TaskUpdate { status: Some(Status::Doing), ..Default::default() };
    let t = s.update_task(&agent("claude"), &h.reference, up).unwrap();
    assert_eq!(t.owner, None);
}

#[test]
fn agent_cannot_clear_human_only() {
    let mut s = setup();
    let t = add(&mut s, "x", |n| n.human = true);
    let up = TaskUpdate { human: Some(false), ..Default::default() };
    let err = s.update_task(&agent("claude"), &t.reference, up).unwrap_err();
    assert!(matches!(err, Error::Forbidden(_)), "{err}");
    assert!(s.task(&t.reference).unwrap().human);
    // A human can.
    let up = TaskUpdate { human: Some(false), ..Default::default() };
    s.update_task(&Actor::Human, &t.reference, up).unwrap();
    assert!(!s.task(&t.reference).unwrap().human);
}

fn question(text: &str, options: &[&str], multi_select: bool) -> Question {
    Question {
        header: String::new(),
        question: text.into(),
        options: options
            .iter()
            .map(|l| QuestionOption { label: l.to_string(), description: format!("about {l}") })
            .collect(),
        multi_select,
    }
}

fn answer(selected: &[&str], other: Option<&str>) -> Answer {
    Answer { selected: selected.iter().map(|s| s.to_string()).collect(), other: other.map(str::to_string) }
}

#[test]
fn wait_for_decision_with_no_limit() {
    let dir = std::env::temp_dir().join(format!("kartaro-core-wait-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("k.db");
    let mut s = Service::open(&path).unwrap();
    s.create_project("api", "").unwrap();
    add(&mut s, "x", |_| {});
    let t = s.next_task("claude", pid(&s), "").unwrap().unwrap();
    let t = s.ask_human("claude", &t.reference, &[question("Use Postgres?", &["yes", "no"], false)]).unwrap();
    let reference = t.reference.clone();

    // The answer comes from another connection after 300 ms. The wait has no limit.
    let answerer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        Service::open(&path).unwrap().answer(&reference, &[answer(&["yes"], None)]).unwrap();
    });
    let WaitEnd::Answer(_, a) = s.wait_for_decision(&t.reference, None).unwrap() else { panic!("no answer") };
    answerer.join().unwrap();
    assert_eq!(a.answers[0].selected, ["yes"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn wait_for_decision_ends_when_the_card_leaves_awaiting_human() {
    let dir = std::env::temp_dir().join(format!("kartaro-core-wait-left-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("k.db");
    let mut s = Service::open(&path).unwrap();
    s.create_project("api", "").unwrap();
    add(&mut s, "x", |_| {});
    let t = s.next_task("claude", pid(&s), "").unwrap().unwrap();
    let t = s.ask_human("claude", &t.reference, &[question("Use Postgres?", &["yes", "no"], false)]).unwrap();
    let reference = t.reference.clone();

    // The human moves the card to review from another connection. The wait has no limit and ends.
    let mover = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        let up = TaskUpdate { status: Some(Status::Review), ..Default::default() };
        Service::open(&path).unwrap().update_task(&Actor::Human, &reference, up).unwrap();
    });
    let started = std::time::Instant::now();
    assert_eq!(s.wait_for_decision(&t.reference, None).unwrap(), WaitEnd::Left);
    mover.join().unwrap();
    assert!(started.elapsed() < Duration::from_secs(2));
    // A new wait on the same card ends at once.
    assert_eq!(s.wait_for_decision(&t.reference, None).unwrap(), WaitEnd::Left);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn wait_for_decision_ends_at_once_without_a_question() {
    let mut s = setup();
    let t = add(&mut s, "no question", |n| n.status = Some(Status::AwaitingHuman));
    // The human moved the card to awaiting_human without ask_human.
    assert!(s.decision(&t.reference).unwrap().is_none());
    assert!(!s.has_question(&t.reference).unwrap());
    let started = std::time::Instant::now();
    assert_eq!(s.wait_for_decision(&t.reference, None).unwrap(), WaitEnd::NoQuestion);
    assert!(started.elapsed() < Duration::from_secs(2));
    // A task in doing that never asked has no question too.
    let t = add(&mut s, "never asked", |_| {});
    assert_eq!(s.wait_for_decision(&t.reference, None).unwrap(), WaitEnd::NoQuestion);
}

#[test]
fn ask_answer_round_trip() {
    let mut s = setup();
    let p = pid(&s);
    add(&mut s, "x", |_| {});
    let t = s.next_task("claude", p, "").unwrap().unwrap();
    let qs = vec![question("Use Postgres?", &["yes", "no"], false), question("Which clients?", &["web", "cli"], true)];

    assert!(matches!(s.ask_human("codex", &t.reference, &qs), Err(Error::Forbidden(_))));
    assert!(matches!(s.ask_human("claude", &t.reference, &[]), Err(Error::Invalid(_))));
    let t = s.ask_human("claude", &t.reference, &qs).unwrap();
    assert_eq!(t.status, Status::AwaitingHuman);
    assert!(s.decision(&t.reference).unwrap().is_none());
    assert_eq!(s.wait_for_decision(&t.reference, Some(Duration::from_millis(150))).unwrap(), WaitEnd::Timeout);

    // A bad answer changes nothing.
    assert!(s.answer(&t.reference, &[answer(&["yes", "no"], None), answer(&["web"], None)]).is_err());
    assert_eq!(s.task(&t.reference).unwrap().status, Status::AwaitingHuman);

    let t = s.answer(&t.reference, &[answer(&["yes"], None), answer(&["web", "cli"], Some(" mobile "))]).unwrap();
    assert_eq!(t.status, Status::Doing);
    assert_eq!(t.owner.as_deref(), Some("claude"));
    // The question, the answer and the claim are in the history.
    let changes = s.task_detail(&t.reference).unwrap().changes;
    let rows: Vec<(&str, &str, &str, &str)> = changes
        .iter()
        .map(|c| (c.field.as_str(), c.old_value.as_str(), c.new_value.as_str(), c.actor_kind.as_str()))
        .collect();
    assert_eq!(
        rows,
        vec![
            ("status", "awaiting_human", "doing", "human"),
            ("status", "doing", "awaiting_human", "agent"),
            ("owner", "none", "claude", "agent"),
            ("status", "todo", "doing", "agent")
        ]
    );
    let WaitEnd::Answer(q, a) = s.wait_for_decision(&t.reference, Some(Duration::from_secs(1))).unwrap() else {
        panic!("no answer")
    };
    assert_eq!(q.questions, qs);
    assert_eq!(a.answers[1].other.as_deref(), Some("mobile"));
    assert_eq!(a.body, "Use Postgres?: yes\nWhich clients?: web, cli; mobile");
    assert!(s.answer(&t.reference, &[answer(&["yes"], None)]).is_err(), "the task does not wait anymore");

    let detail = s.task_detail(&t.reference).unwrap();
    assert_eq!(detail.comment_list[0].questions[0].options[1].description, "about no");
    assert_eq!(t.lease_at, Some(t.status_at));
    s.update_task(
        &Actor::Human,
        &t.reference,
        TaskUpdate { status: Some(Status::AwaitingHuman), ..Default::default() },
    )
    .unwrap();
    let err = s.answer(&t.reference, &[answer(&["yes"], None), answer(&["web"], None)]).unwrap_err();
    assert!(err.to_string().contains("already has an answer"));
}

#[test]
fn update_is_atomic() {
    let mut s = setup();
    let t = add(&mut s, "x", |_| {});
    // Bad dependency: nothing changes, also not the comment.
    let up = TaskUpdate { comment: Some("hi".into()), waits_on: Some(vec!["api#99".into()]), ..Default::default() };
    assert!(s.update_task(&Actor::Human, &t.reference, up).is_err());
    assert_eq!(s.task(&t.reference).unwrap().comments, 0);
    assert!(s.update_task(&Actor::Human, &t.reference, TaskUpdate::default()).is_err());
    let empty = TaskUpdate { comment: Some("  ".into()), ..Default::default() };
    assert!(s.update_task(&Actor::Human, &t.reference, empty).is_err());
}

#[test]
fn releasing_clears_owner() {
    let mut s = setup();
    let p = pid(&s);
    add(&mut s, "x", |_| {});
    let t = s.next_task("claude", p, "").unwrap().unwrap();
    let t = s
        .update_task(&Actor::Human, &t.reference, TaskUpdate { status: Some(Status::Todo), ..Default::default() })
        .unwrap();
    assert_eq!(t.owner, None);
    // A task without an owner has no lease.
    assert!(t.lease_at.is_none());
}

#[test]
fn filters_and_events() {
    let mut s = setup();
    let before = s.last_seq().unwrap();
    add(&mut s, "Fix login", |n| {
        n.tags = vec!["auth".into()];
        n.priority = Some(0)
    });
    add(&mut s, "Docs", |n| n.status = Some(Status::Backlog));
    let p = Some(pid(&s));
    assert_eq!(s.list_tasks(p, "tag:auth", None).unwrap().len(), 1);
    assert_eq!(s.list_tasks(p, "priority:<=P1", None).unwrap().len(), 1);
    assert_eq!(s.list_tasks(p, "-status:backlog", None).unwrap()[0].title, "Fix login");
    assert_eq!(s.list_tasks(p, "login", None).unwrap().len(), 1);
    assert_eq!(s.list_tasks(p, "tag:AUTH", None).unwrap().len(), 1);
    assert!(s.list_tasks(p, "", Some(0)).is_err());
    assert_eq!(s.list_tasks(p, "", Some(usize::MAX)).unwrap().len(), 2);
    assert!(s.list_tasks(p, "created:300000000000-01-01", None).is_err());
    // A negated term keeps the tasks where the column is NULL.
    assert_eq!(s.list_tasks(p, "-owner:claude", None).unwrap().len(), 2);
    assert_eq!(s.list_tasks(None, "project:api", None).unwrap().len(), 2);
    assert_eq!(s.list_tasks(None, "project:api", Some(1)).unwrap().len(), 1);
    let tasks = s.list_tasks(p, "", None).unwrap();
    let titles: Vec<&str> = tasks.iter().map(|t| t.title.as_str()).collect();
    assert_eq!(titles, ["Docs", "Fix login"], "board order: backlog before todo");
    assert_eq!(s.count_tasks(None, "project:api").unwrap(), 2);
    assert_eq!(s.count_tasks(p, "status:backlog").unwrap(), 1);
    let events = s.events_since(before).unwrap().unwrap();
    assert_eq!(events.len(), 2);
    assert!(events.iter().all(|e| e.kind == "task.created"));
}

#[test]
fn resolves_project_by_path() {
    let mut s = setup();
    let dir = platform::real_path(&std::env::temp_dir()).unwrap();
    s.link_repo("api", &format!("path:{}", dir.display()), None).unwrap();
    // temp_dir is not a git repo, so the identity is the path.
    let p = s.resolve_project(&dir).unwrap();
    assert_eq!(p.map(|p| p.key), Some("api".into()));
}

#[test]
fn task_detail_lists_blocks() {
    let mut s = setup();
    let a = add(&mut s, "a", |_| {});
    let b = add(&mut s, "b", |n| n.waits_on = vec![a.reference.clone()]);
    let detail = s.task_detail(&a.reference).unwrap();
    assert_eq!(detail.blocks, vec![Blocked { reference: b.reference.clone(), status: Status::Todo }]);
    assert!(s.task_detail(&b.reference).unwrap().blocks.is_empty());
}

#[test]
fn next_task_with_query() {
    let mut s = setup();
    let p = pid(&s);
    add(&mut s, "first", |_| {});
    add(&mut s, "tagged", |n| n.tags = vec!["auth".into()]);
    let t = s.next_task("claude", p, "tag:auth").unwrap().unwrap();
    assert_eq!(t.title, "tagged");
    assert_eq!(t.status, Status::Doing);
    assert_eq!(t.owner.as_deref(), Some("claude"));
    assert!(s.next_task("claude", p, "tag:missing").unwrap().is_none());
    assert!(s.next_task("claude", p, "foo:bar").is_err());
    // A project that does not exist is not found.
    assert_eq!(s.next_task("claude", p + 100, "").unwrap_err().to_string(), format!("no project with id {}", p + 100));
    // The untagged task stays in todo.
    let first = s.task("api#1").unwrap();
    assert_eq!(first.status, Status::Todo);
    assert_eq!(first.owner, None);
}

#[test]
fn status_at_changes_only_on_move() {
    let mut s = setup();
    let p = pid(&s);
    let t = add(&mut s, "x", |_| {});
    let created = t.status_at;
    let up = TaskUpdate { comment: Some("hi".into()), tags: Some(vec!["a".into()]), ..Default::default() };
    let t = s.update_task(&Actor::Human, &t.reference, up).unwrap();
    assert_eq!(t.status_at, created, "a comment and a tag change keep status_at");

    common::next_second();
    let review = TaskUpdate { status: Some(Status::Review), ..Default::default() };
    let t = s.update_task(&Actor::Human, &t.reference, review).unwrap();
    assert!(t.status_at > created, "a move sets status_at");
    let moved = t.status_at;

    add(&mut s, "y", |_| {});
    common::next_second();
    let claimed = s.next_task("claude", p, "").unwrap().unwrap();
    assert!(claimed.status_at > moved, "next_task sets status_at");
}

fn titles(s: &Service, p: Option<i64>, query: &str, limit: Option<usize>) -> Vec<String> {
    s.list_tasks(p, query, limit).unwrap().into_iter().map(|t| t.title).collect()
}

#[test]
fn sort_orders_tasks() {
    let mut s = setup();
    let p = Some(pid(&s));
    let a = add(&mut s, "a", |n| n.priority = Some(3));
    add(&mut s, "b", |n| n.priority = Some(0));
    add(&mut s, "c", |n| n.priority = Some(1));

    assert_eq!(titles(&s, p, "sort:priority", None), ["b", "c", "a"]);
    assert_eq!(titles(&s, p, "sort:priority", Some(2)), ["b", "c"]);
    assert_eq!(titles(&s, p, "sort:-priority", None), ["a", "c", "b"]);
    assert_eq!(titles(&s, p, "sort:-priority", Some(2)), ["a", "c"]);
    assert_eq!(titles(&s, p, "sort:id", None), ["c", "b", "a"]);

    // The task changed last comes first with sort:updated and last with sort:-updated.
    common::next_second();
    s.update_task(&Actor::Human, &a.reference, TaskUpdate { comment: Some("x".into()), ..Default::default() }).unwrap();
    // The clock can change its second between "b" and "c", so their order is not fixed.
    assert_eq!(titles(&s, p, "sort:updated", None)[0], "a");
    assert_eq!(titles(&s, p, "sort:-updated", None)[2], "a");
}

#[test]
fn rename_project_keeps_key_and_records_event() {
    let mut s = setup();
    let t = add(&mut s, "x", |_| {});
    let before = s.last_seq().unwrap();
    assert!(s.rename_project("api", "  ").is_err());
    s.rename_project("api", " Public API ").unwrap();
    let p = s.project("api").unwrap();
    assert_eq!(p.name, "Public API");
    assert_eq!(p.key, "api");
    assert_eq!(s.task(&t.reference).unwrap().reference, "api#1");
    let events = s.events_since(before).unwrap().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].kind, "project.updated");
    assert!(s.rename_project("nope", "x").is_err());
}

#[test]
fn project_lookup_ignores_case_and_rejects_empty_remote() {
    let mut s = setup();
    assert_eq!(s.project("API").unwrap().key, "api");
    assert!(matches!(s.link_repo("api", "  ", None), Err(Error::Invalid(_))));
}

#[test]
fn delete_and_archive_project() {
    let mut s = setup();
    let p = pid(&s);
    add(&mut s, "x", |_| {});
    // A project with tasks needs force. Agents cannot delete projects.
    let err = s.delete_project(&Actor::Human, "api", false).unwrap_err();
    assert!(err.to_string().contains("has tasks"), "{err}");
    assert!(s.delete_project(&agent("claude"), "api", true).is_err());
    assert_eq!(s.project("api").unwrap().key, "api");

    // Archive hides the project and its tasks from all-project reads.
    s.archive_project("api", true).unwrap();
    assert!(s.project("api").unwrap().archived);
    assert!(s.list_projects().unwrap().is_empty());
    assert_eq!(s.list_archived_projects().unwrap().len(), 1);
    assert!(s.list_tasks(None, "", None).unwrap().is_empty());
    assert_eq!(s.count_tasks(None, "").unwrap(), 0);
    assert_eq!(s.list_tasks(Some(p), "", None).unwrap().len(), 1);
    let err = s.next_task("claude", p, "").unwrap_err();
    assert!(err.to_string().contains("project 'api' is archived"), "{err}");
    let err = s.create_task(&Actor::Human, "api", NewTask { title: "y".into(), ..Default::default() }).unwrap_err();
    assert!(err.to_string().contains("project 'api' is archived"), "{err}");

    // Unarchive shows the project again.
    s.archive_project("api", false).unwrap();
    assert_eq!(s.list_projects().unwrap().len(), 1);
    assert!(s.list_archived_projects().unwrap().is_empty());

    // Delete with force removes the project and records the event.
    let before = s.last_seq().unwrap();
    s.delete_project(&Actor::Human, "api", true).unwrap();
    assert!(s.project("api").is_err());
    assert!(s.list_projects().unwrap().is_empty());
    let events = s.events_since(before).unwrap().unwrap();
    assert_eq!(events[0].kind, "project.deleted");
}

#[test]
fn reorder_projects() {
    let mut s = setup();
    s.create_project("two", "Two").unwrap();
    s.create_project("three", "Three").unwrap();
    let keys = |s: &Service| -> Vec<String> { s.list_projects().unwrap().into_iter().map(|p| p.key).collect() };
    assert_eq!(keys(&s), ["api", "two", "three"]);

    let before = s.last_seq().unwrap();
    s.reorder_project("three", Some("two")).unwrap();
    assert_eq!(keys(&s), ["api", "three", "two"]);
    s.reorder_project("api", None).unwrap();
    assert_eq!(keys(&s), ["three", "two", "api"]);
    s.reorder_project("two", Some("three")).unwrap();
    assert_eq!(keys(&s), ["two", "three", "api"]);
    let events = s.events_since(before).unwrap().unwrap();
    assert!(events.iter().all(|e| e.kind == "project.updated"));

    assert!(s.reorder_project("api", Some("api")).is_err());
    assert!(s.reorder_project("api", Some("nope")).is_err());
    assert!(s.reorder_project("nope", None).is_err());

    // Archived projects do not count as neighbours and do not move.
    s.archive_project("three", true).unwrap();
    s.reorder_project("api", Some("two")).unwrap();
    assert_eq!(keys(&s), ["api", "two"]);
    assert!(s.reorder_project("three", None).is_err());

    // Many drops between the same neighbours use all the values between them.
    s.archive_project("three", false).unwrap();
    s.reorder_project("three", None).unwrap();
    for _ in 0..40 {
        s.reorder_project("three", Some("two")).unwrap();
        assert_eq!(keys(&s), ["api", "three", "two"]);
        s.reorder_project("two", Some("three")).unwrap();
        assert_eq!(keys(&s), ["api", "two", "three"]);
    }
}

#[test]
fn comment_edit_and_delete() {
    let mut s = setup();
    let p = pid(&s);
    let t = add(&mut s, "x", |_| {});
    let up = TaskUpdate { comment: Some("first".into()), ..Default::default() };
    s.update_task(&Actor::Human, &t.reference, up).unwrap();
    let id = s.task_detail(&t.reference).unwrap().comment_list[0].id;
    assert_eq!(s.task_detail(&t.reference).unwrap().comment_list[0].edited_at, None);

    // An agent cannot change a comment of a human.
    assert!(matches!(s.update_comment(&agent("claude"), &t.reference, id, "no"), Err(Error::Forbidden(_))));
    assert!(matches!(s.delete_comment(&agent("claude"), &t.reference, id), Err(Error::Forbidden(_))));
    assert!(matches!(s.update_comment(&Actor::Human, &t.reference, 9999, "x"), Err(Error::NotFound(_))));

    // The human changes any note comment.
    let before = s.last_seq().unwrap();
    let c = s.update_comment(&Actor::Human, &t.reference, id, "second").unwrap();
    assert_eq!(c.body, "second");
    assert!(c.edited_at.is_some());
    let events = s.events_since(before).unwrap().unwrap();
    assert_eq!(events[0].kind, "comment.updated");
    assert!(s.update_comment(&Actor::Human, &t.reference, id, "  ").is_err());

    // An agent changes and deletes only its own note comments.
    let claimed = s.next_task("claude", p, "").unwrap().unwrap();
    let up = TaskUpdate { comment: Some("mine".into()), ..Default::default() };
    s.update_task(&agent("claude"), &claimed.reference, up).unwrap();
    let id2 = s.task_detail(&claimed.reference).unwrap().comment_list.last().unwrap().id;
    assert!(matches!(s.update_comment(&agent("codex"), &claimed.reference, id2, "no"), Err(Error::Forbidden(_))));
    assert_eq!(s.update_comment(&agent("claude"), &claimed.reference, id2, "mine 2").unwrap().body, "mine 2");
    let before = s.last_seq().unwrap();
    s.delete_comment(&agent("claude"), &claimed.reference, id2).unwrap();
    assert_eq!(s.task_detail(&claimed.reference).unwrap().comment_list.len(), 1);
    let events = s.events_since(before).unwrap().unwrap();
    assert_eq!(events[0].kind, "comment.deleted");

    // A question comment does not change, also for the human.
    let qs = vec![question("Why?", &[], false)];
    s.ask_human("claude", &claimed.reference, &qs).unwrap();
    let qid = s.task_detail(&claimed.reference).unwrap().comment_list.last().unwrap().id;
    assert!(matches!(s.update_comment(&Actor::Human, &claimed.reference, qid, "x"), Err(Error::Invalid(_))));
    assert!(matches!(s.delete_comment(&Actor::Human, &claimed.reference, qid), Err(Error::Invalid(_))));
}

#[test]
fn task_change_history() {
    let mut s = setup();
    let t = add(&mut s, "Old", |n| n.tags = vec!["api".into()]);
    assert!(s.task_detail(&t.reference).unwrap().changes.is_empty());

    // A comment and a description change are not in the history.
    let up = TaskUpdate { comment: Some("note".into()), description: Some("new text".into()), ..Default::default() };
    s.update_task(&Actor::Human, &t.reference, up).unwrap();
    assert!(s.task_detail(&t.reference).unwrap().changes.is_empty());

    // Status and priority make two rows, newest first.
    let up = TaskUpdate { status: Some(Status::Doing), priority: Some(Some(1)), ..Default::default() };
    s.update_task(&Actor::Human, &t.reference, up).unwrap();
    let changes = s.task_detail(&t.reference).unwrap().changes;
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0].field, "priority");
    assert_eq!((changes[0].old_value.as_str(), changes[0].new_value.as_str()), ("none", "P1"));
    assert_eq!(changes[1].field, "status");
    assert_eq!((changes[1].old_value.as_str(), changes[1].new_value.as_str()), ("todo", "doing"));
    assert_eq!((changes[1].actor_kind.as_str(), changes[1].actor_name.as_str()), ("human", "human"));

    // An agent changes the title and the tags of its claimed task.
    let p = pid(&s);
    add(&mut s, "second", |_| {});
    let claimed = s.next_task("claude", p, "").unwrap().unwrap();
    let up = TaskUpdate { title: Some(" New ".into()), tags: Some(vec!["UI".into()]), ..Default::default() };
    s.update_task(&agent("claude"), &claimed.reference, up).unwrap();
    let changes = s.task_detail(&claimed.reference).unwrap().changes;
    assert_eq!(changes.len(), 4);
    assert_eq!(changes[0].field, "title");
    assert_eq!((changes[0].old_value.as_str(), changes[0].new_value.as_str()), ("second", "New"));
    assert_eq!(changes[1].field, "tags");
    assert_eq!((changes[1].old_value.as_str(), changes[1].new_value.as_str()), ("none", "ui"));
    assert_eq!((changes[1].actor_kind.as_str(), changes[1].actor_name.as_str()), ("agent", "claude"));
    // The claim is a change of owner and status.
    assert_eq!(changes[2].field, "owner");
    assert_eq!((changes[2].old_value.as_str(), changes[2].new_value.as_str()), ("none", "claude"));
    assert_eq!(changes[3].field, "status");
    assert_eq!((changes[3].old_value.as_str(), changes[3].new_value.as_str()), ("todo", "doing"));
    assert_eq!((changes[3].actor_kind.as_str(), changes[3].actor_name.as_str()), ("agent", "claude"));

    // A move to todo clears the owner (claude): status and owner rows.
    let up = TaskUpdate { status: Some(Status::Todo), ..Default::default() };
    s.update_task(&Actor::Human, &claimed.reference, up).unwrap();
    let changes = s.task_detail(&claimed.reference).unwrap().changes;
    assert_eq!(changes[0].field, "owner");
    assert_eq!((changes[0].old_value.as_str(), changes[0].new_value.as_str()), ("claude", "none"));
    assert_eq!(changes[1].field, "status");
    assert_eq!((changes[1].old_value.as_str(), changes[1].new_value.as_str()), ("doing", "todo"));
}

#[test]
fn steps_create_update_and_clear() {
    let mut s = setup();
    let p = pid(&s);
    let new = NewTask {
        title: "with steps".into(),
        steps: vec![Step { text: "one".into(), done: false }, Step { text: "two".into(), done: true }],
        ..Default::default()
    };
    let t = s.create_task(&Actor::Human, "api", new).unwrap();
    assert_eq!(t.steps.len(), 2);
    assert!(t.steps[1].done);
    assert_eq!(s.task_detail(&t.reference).unwrap().task.steps, t.steps);

    // update_task replaces the whole list.
    let up = TaskUpdate { steps: Some(vec![Step { text: "one".into(), done: true }]), ..Default::default() };
    let t = s.update_task(&Actor::Human, &t.reference, up).unwrap();
    assert_eq!(t.steps, vec![Step { text: "one".into(), done: true }]);

    // An empty list clears the steps.
    let up = TaskUpdate { steps: Some(Vec::new()), ..Default::default() };
    let t = s.update_task(&Actor::Human, &t.reference, up).unwrap();
    assert!(t.steps.is_empty());
    assert!(s.task_detail(&t.reference).unwrap().task.steps.is_empty());

    // A status change keeps the steps.
    let up = TaskUpdate { steps: Some(vec![Step { text: "keep".into(), done: false }]), ..Default::default() };
    s.update_task(&Actor::Human, &t.reference, up).unwrap();
    let up = TaskUpdate { status: Some(Status::Doing), ..Default::default() };
    let t = s.update_task(&Actor::Human, &t.reference, up).unwrap();
    assert_eq!(t.steps.len(), 1);
    assert_eq!(t.steps[0].text, "keep");

    // Steps are not in the change history.
    assert!(s.task_detail(&t.reference).unwrap().changes.iter().all(|c| c.field != "steps"));

    // list_tasks also returns the steps.
    assert_eq!(s.list_tasks(Some(p), "", None).unwrap()[0].steps.len(), 1);
}

#[test]
fn tags_and_owners_for_the_filter() {
    let mut s = setup();
    let p = pid(&s);
    add(&mut s, "a", |n| n.tags = vec!["api, ui".into()]);
    add(&mut s, "b", |n| n.tags = vec!["ui".into()]);
    s.create_project("web", "Web").unwrap();
    let q = s.project("web").unwrap().id;
    s.create_task(&Actor::Human, "web", NewTask { title: "c".into(), tags: vec!["web".into()], ..Default::default() })
        .unwrap();

    let a = s.next_task("claude", p, "").unwrap().unwrap();
    assert_eq!(a.title, "a");
    let b = s.next_task("codex", p, "").unwrap().unwrap();
    assert_eq!(b.title, "b");
    let c = s.next_task("gemini", q, "").unwrap().unwrap();
    assert_eq!(c.title, "c");

    assert_eq!(s.tags(Some(p)).unwrap(), ["api", "ui"]);
    assert_eq!(s.tags(None).unwrap(), ["api", "ui", "web"]);
    assert_eq!(s.owners(Some(p)).unwrap(), ["claude", "codex"]);
    assert_eq!(s.owners(None).unwrap(), ["claude", "codex", "gemini"]);

    // An archived project is not in the all-projects lists, but its own lists stay.
    s.archive_project("web", true).unwrap();
    assert_eq!(s.tags(None).unwrap(), ["api", "ui"]);
    assert_eq!(s.owners(None).unwrap(), ["claude", "codex"]);
    assert_eq!(s.tags(Some(q)).unwrap(), ["web"]);
    assert_eq!(s.owners(Some(q)).unwrap(), ["gemini"]);

    let empty = s.create_project("empty", "Empty").unwrap();
    assert!(s.tags(Some(empty.id)).unwrap().is_empty());
    assert!(s.owners(Some(empty.id)).unwrap().is_empty());
}

#[test]
fn pause_project_is_human_only_and_records_event() {
    let mut s = setup();
    let before = s.last_seq().unwrap();
    let err = s.set_paused(&agent("claude"), "api", true).unwrap_err();
    assert!(err.to_string().contains("agents cannot pause or resume a project"), "{err}");
    assert!(!s.project("api").unwrap().paused);
    s.set_paused(&Actor::Human, "api", true).unwrap();
    assert!(s.project("api").unwrap().paused);
    let events = s.events_since(before).unwrap().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].kind, "project.paused");
    s.set_paused(&Actor::Human, "api", false).unwrap();
    assert!(!s.project("api").unwrap().paused);
    assert!(s.set_paused(&Actor::Human, "nope", true).is_err());

    // A paused project gives no task to next_task (P-14).
    let api = s.project("api").unwrap();
    s.create_task(&Actor::Human, "api", NewTask { title: "Work".into(), ..Default::default() }).unwrap();
    s.set_paused(&Actor::Human, "api", true).unwrap();
    let err = s.next_task("claude", api.id, "").unwrap_err();
    assert!(matches!(err, Error::Paused(ref key) if key == "api"), "{err}");
    assert_eq!(s.task("api#1").unwrap().status, Status::Todo);
    s.set_paused(&Actor::Human, "api", false).unwrap();
    assert_eq!(s.next_task("claude", api.id, "").unwrap().map(|t| t.status), Some(Status::Doing));
}

#[test]
fn lease_renews_on_owner_writes_and_heartbeat() {
    let dir = std::env::temp_dir().join(format!("kartaro-core-lease-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("kartaro.db");
    let mut s = Service::open(&path).unwrap();
    s.create_project("api", "API").unwrap();
    s.create_task(&Actor::Human, "api", NewTask { title: "Work".into(), ..Default::default() }).unwrap();
    let p = pid(&s);
    let t = s.next_task("claude", p, "").unwrap().unwrap();
    assert!(t.lease_at.is_some(), "claim sets lease_at");

    // Age the lease with direct SQL.
    let old = now() - 9_000;
    let age_lease = || {
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute("UPDATE tasks SET lease_at = ?1 WHERE id = ?2", rusqlite::params![old, t.id])
            .unwrap();
    };
    age_lease();
    assert!(lease_expired(s.task("api#1").unwrap().lease_at.unwrap(), now()));

    // A comment of another agent does not renew the lease.
    let up = TaskUpdate { comment: Some("hello".into()), ..Default::default() };
    s.update_task(&agent("other"), "api#1", up).unwrap();
    assert_eq!(s.task("api#1").unwrap().lease_at, Some(old));

    // A heartbeat of a non-owner fails.
    let err = s.heartbeat(&agent("other"), "api#1").unwrap_err();
    assert!(err.to_string().contains("only the owner can send a heartbeat"), "{err}");

    // A write of the owner renews the lease.
    let up = TaskUpdate { comment: Some("working".into()), ..Default::default() };
    s.update_task(&agent("claude"), "api#1", up).unwrap();
    assert!(s.task("api#1").unwrap().lease_at.unwrap() > old);

    // A heartbeat of the owner renews the lease and records the event.
    age_lease();
    let before = s.last_seq().unwrap();
    let t = s.heartbeat(&agent("claude"), "api#1").unwrap();
    assert!(t.lease_at.unwrap() > old);
    let events = s.events_since(before).unwrap().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].kind, "task.heartbeat");

    // ask_human renews the lease too.
    age_lease();
    let qs = [Question { header: "Q".into(), question: "Which?".into(), options: vec![], multi_select: false }];
    let t = s.ask_human("claude", "api#1", &qs).unwrap();
    assert!(t.lease_at.unwrap() > old);

    // A log line of the owner renews the lease too.
    age_lease();
    s.add_log(&agent("claude"), "api#1", "step").unwrap();
    assert!(s.task("api#1").unwrap().lease_at.unwrap() > old);
}

#[test]
fn work_log_is_append_only_in_order() {
    let mut s = setup();
    let t = add(&mut s, "x", |_| {});
    s.next_task("claude", pid(&s), "").unwrap();
    let before = s.last_seq().unwrap();
    s.add_log(&Actor::Human, "api#1", "start").unwrap();
    s.add_log(&agent("other"), "api#1", "note").unwrap();
    s.add_log(&agent("claude"), "api#1", "make check: ok").unwrap();
    let logs = s.logs(t.id).unwrap();
    assert_eq!(logs.iter().map(|l| l.body.as_str()).collect::<Vec<_>>(), ["start", "note", "make check: ok"]);
    assert_eq!(logs.iter().map(|l| l.author.as_str()).collect::<Vec<_>>(), ["human", "other", "claude"]);
    assert_eq!(logs[1].author_kind, "agent");
    let events = s.events_since(before).unwrap().unwrap();
    assert_eq!(events.len(), 3);
    assert!(events.iter().all(|e| e.kind == "task.log"));
    assert!(s.add_log(&Actor::Human, "api#1", "  ").is_err());
    assert!(s.add_log(&Actor::Human, "api#1", &"x".repeat(20_000)).is_err());
    assert_eq!(s.task_detail("api#1").unwrap().logs, logs);
}

#[test]
fn wip_limit_is_set_by_a_human() {
    let mut s = setup();
    let err = s.set_wip_limit(&agent("claude"), "api", 3).unwrap_err();
    assert!(matches!(err, Error::Forbidden(_)), "{err}");
    assert_eq!(s.project("api").unwrap().wip_limit, 0);
    let before = s.last_seq().unwrap();
    s.set_wip_limit(&Actor::Human, "api", 3).unwrap();
    assert_eq!(s.project("api").unwrap().wip_limit, 3);
    let events = s.events_since(before).unwrap().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].kind, "project.wip_limit");
    assert!(matches!(s.set_wip_limit(&Actor::Human, "api", -1), Err(Error::Invalid(_))));
    s.set_wip_limit(&Actor::Human, "api", 0).unwrap();
    assert_eq!(s.project("api").unwrap().wip_limit, 0);
}

#[test]
fn project_icon_is_from_the_list() {
    let mut s = setup();
    assert_eq!(s.project("api").unwrap().icon, "");
    let before = s.last_seq().unwrap();
    s.set_project_icon("api", "rocket").unwrap();
    assert_eq!(s.project("api").unwrap().icon, "rocket");
    let events = s.events_since(before).unwrap().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].kind, "project.updated");
    let err = s.set_project_icon("api", "unknown").unwrap_err();
    assert!(matches!(err, Error::Invalid(_)), "{err}");
    s.set_project_icon("api", "").unwrap();
    assert_eq!(s.project("api").unwrap().icon, "");
    assert!(s.set_project_icon("nope", "rocket").is_err());
}

#[test]
fn project_color_is_from_the_list() {
    let mut s = setup();
    assert_eq!(s.project("api").unwrap().color, "");
    let before = s.last_seq().unwrap();
    s.set_project_color("api", "#4cb782").unwrap();
    assert_eq!(s.project("api").unwrap().color, "#4cb782");
    let events = s.events_since(before).unwrap().unwrap();
    assert_eq!(events.len(), 1);
    assert!(matches!(s.set_project_color("api", "#123456"), Err(Error::Invalid(_))));
    s.set_project_color("api", "").unwrap();
    assert_eq!(s.project("api").unwrap().color, "");
    assert!(s.set_project_color("nope", "#4cb782").is_err());
}

#[test]
fn project_instructions_are_set_and_removed_by_a_human() {
    let mut s = setup();
    // A new project has no instructions.
    assert_eq!(s.project("api").unwrap().instructions, "");
    // An agent cannot change them.
    let err = s.set_project_instructions(&agent("claude"), "api", "text").unwrap_err();
    assert!(matches!(err, Error::Forbidden(_)), "{err}");
    assert_eq!(err.to_string(), "agents cannot change the project instructions");
    assert_eq!(s.project("api").unwrap().instructions, "");
    // The human saves and reads them again.
    let before = s.last_seq().unwrap();
    s.set_project_instructions(&Actor::Human, "api", "Write tests first").unwrap();
    assert_eq!(s.project("api").unwrap().instructions, "Write tests first");
    let events = s.events_since(before).unwrap().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].kind, "project.updated");
    // The text is trimmed, and an empty text removes them.
    s.set_project_instructions(&Actor::Human, "api", "  be brief  ").unwrap();
    assert_eq!(s.project("api").unwrap().instructions, "be brief");
    s.set_project_instructions(&Actor::Human, "api", "   ").unwrap();
    assert_eq!(s.project("api").unwrap().instructions, "");
    // A limit of 8 KiB: 8192 bytes are valid, 8193 are not.
    let full = "x".repeat(MAX_PROJECT_INSTRUCTIONS_BYTES);
    s.set_project_instructions(&Actor::Human, "api", &full).unwrap();
    assert_eq!(s.project("api").unwrap().instructions, full);
    let err = s.set_project_instructions(&Actor::Human, "api", &format!("{full}x")).unwrap_err();
    assert!(matches!(err, Error::Invalid(_)), "{err}");
    assert_eq!(err.to_string(), "the project instructions are larger than 8 KiB");
    assert!(s.set_project_instructions(&Actor::Human, "nope", "text").is_err());
}

#[test]
fn next_task_stops_at_the_wip_limit() {
    let mut s = setup();
    let api = s.project("api").unwrap();
    for title in ["a", "b", "c"] {
        s.create_task(&Actor::Human, "api", NewTask { title: title.into(), ..Default::default() }).unwrap();
    }
    s.set_wip_limit(&Actor::Human, "api", 2).unwrap();
    s.next_task("claude", api.id, "").unwrap();
    s.next_task("pi", api.id, "").unwrap();
    let err = s.next_task("claude", api.id, "").unwrap_err();
    assert_eq!(err.to_string(), "project 'api' is at its WIP limit (2/2)");
    assert_eq!(s.task("api#3").unwrap().status, Status::Todo);
    s.set_wip_limit(&Actor::Human, "api", 0).unwrap();
    assert_eq!(s.next_task("claude", api.id, "").unwrap().map(|t| t.status), Some(Status::Doing));
}

#[test]
fn unread_marks_agent_activity_and_mark_seen_clears_it() {
    let mut s = setup();
    let p = pid(&s);
    let a = add(&mut s, "a", |_| {});
    let b = add(&mut s, "b", |_| {});
    let c = add(&mut s, "c", |_| {});
    assert!(s.unread(p).unwrap().is_empty());
    s.add_log(&Actor::Human, &c.reference, "Human work").unwrap();
    assert!(!s.unread(p).unwrap().contains(&c.id));
    s.add_log(&agent("claude"), &c.reference, "Agent work").unwrap();
    assert!(s.unread(p).unwrap().contains(&c.id));
    // A human change does not make the task unread.
    s.update_task(&Actor::Human, &a.reference, TaskUpdate { title: Some("by human".into()), ..Default::default() })
        .unwrap();
    assert!(!s.unread(p).unwrap().contains(&a.id));
    // An agent change makes the task unread.
    s.update_task(&agent("claude"), &a.reference, TaskUpdate { title: Some("by agent".into()), ..Default::default() })
        .unwrap();
    assert!(s.unread(p).unwrap().contains(&a.id));
    // An agent comment makes the task unread too.
    s.update_task(&agent("claude"), &b.reference, TaskUpdate { comment: Some("working".into()), ..Default::default() })
        .unwrap();
    assert!(s.unread(p).unwrap().contains(&b.id));
    // Opening the task marks it as seen.
    let before = s.last_seq().unwrap();
    s.mark_seen(&a.reference).unwrap();
    assert!(!s.unread(p).unwrap().contains(&a.id));
    let events = s.events_since(before).unwrap().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].kind, "seen");
}

#[test]
fn attachments_add_list_delete_and_limit() {
    let dir = std::env::temp_dir().join(format!("kartaro-attach-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    let t = s.create_task(&Actor::Human, "api", NewTask { title: "x".into(), ..Default::default() }).unwrap();

    let src = dir.join("pic.png");
    std::fs::write(&src, b"pngbytes").unwrap();
    let before = s.last_seq().unwrap();
    let a = s.add_attachment(&Actor::Human, &t.reference, &src).unwrap();
    assert_eq!(a.name, "pic.png");
    assert_eq!(a.mime, "image/png");
    assert_eq!(a.size, 8);
    assert!(std::path::Path::new(&a.file).parent().unwrap().ends_with("files"));
    assert_eq!(std::fs::read(&a.file).unwrap(), b"pngbytes");
    let events = s.events_since(before).unwrap().unwrap();
    assert_eq!(events.last().unwrap().kind, "attachment.added");

    // An agent adds too.
    let src2 = dir.join("log.txt");
    std::fs::write(&src2, b"log line").unwrap();
    let b = s.add_attachment(&agent("claude"), &t.reference, &src2).unwrap();
    assert_eq!(b.mime, "text/plain");
    // Bytes store the given name and MIME.
    let c = s.add_attachment_bytes(&Actor::Human, &t.reference, "note.bin", None, b"abc").unwrap();
    assert_eq!((c.name.as_str(), c.mime.as_str(), c.size), ("note.bin", "application/octet-stream", 3));
    let d = s.task_detail(&t.reference).unwrap();
    assert_eq!(d.attachments.len(), 3);
    assert_eq!(d.attachments[0].id, a.id);

    // Any agent or human removes.
    let before = s.last_seq().unwrap();
    s.delete_attachment(&t.reference, a.id).unwrap();
    assert!(!std::path::Path::new(&a.file).exists());
    assert_eq!(s.task_detail(&t.reference).unwrap().attachments.len(), 2);
    let events = s.events_since(before).unwrap().unwrap();
    assert_eq!(events.last().unwrap().kind, "attachment.deleted");
    assert!(matches!(s.delete_attachment(&t.reference, 9999), Err(Error::NotFound(_))));
    // A task in another project cannot delete the attachment of this task.
    s.create_project("web", "Web").unwrap();
    let other = s.create_task(&Actor::Human, "web", NewTask { title: "y".into(), ..Default::default() }).unwrap();
    assert!(matches!(s.delete_attachment(&other.reference, b.id), Err(Error::NotFound(_))));

    // The 10 MB limit.
    let big = vec![0u8; MAX_ATTACHMENT_BYTES + 1];
    assert!(matches!(
        s.add_attachment_bytes(&Actor::Human, &t.reference, "big.bin", None, &big),
        Err(Error::Invalid(_))
    ));
    // Missing source file.
    assert!(s.add_attachment(&Actor::Human, &t.reference, &dir.join("nope.png")).is_err());

    // The caller reads the file before it takes a lock.
    let good_path = dir.join("good.txt");
    std::fs::write(&good_path, b"good").unwrap();
    let good = Service::read_attachment(&good_path).unwrap();
    assert_eq!(good, ("good.txt".to_string(), b"good".to_vec()));
    assert!(Service::read_attachment(&dir.join("nope.txt")).is_err());
    // A change with files is one transaction. A bad change changes nothing.
    let bad = TaskUpdate { title: Some("  ".into()), ..Default::default() };
    assert!(s.update_task_with_files(&Actor::Human, &t.reference, bad, std::slice::from_ref(&good)).is_err());
    assert_eq!(s.task(&t.reference).unwrap().title, "x");
    assert_eq!(s.task_detail(&t.reference).unwrap().attachments.len(), 2);
    assert_eq!(std::fs::read_dir(dir.join("files")).unwrap().count(), 2, "the file of the bad call is gone");
    let up = TaskUpdate { title: Some("new title".into()), ..Default::default() };
    let t = s.update_task_with_files(&Actor::Human, &t.reference, up, &[good]).unwrap();
    // Nothing to change.
    assert!(s.update_task_with_files(&Actor::Human, &t.reference, TaskUpdate::default(), &[]).is_err());
    assert_eq!(t.title, "new title");
    assert_eq!(s.task_detail(&t.reference).unwrap().attachments.len(), 3);

    // Delete the task: the files go too.
    let files: Vec<String> = s.task_detail(&t.reference).unwrap().attachments.into_iter().map(|a| a.file).collect();
    s.delete_task(&Actor::Human, &t.reference).unwrap();
    assert!(files.iter().all(|f| !std::path::Path::new(f).exists()));
    assert_eq!(std::fs::read_dir(dir.join("files")).unwrap().count(), 0);

    // Delete a project with force: the files of its tasks go too.
    let t = s.create_task(&Actor::Human, "api", NewTask { title: "y".into(), ..Default::default() }).unwrap();
    let a = s.add_attachment_bytes(&Actor::Human, &t.reference, "note.bin", None, b"abc").unwrap();
    s.delete_project(&Actor::Human, "api", true).unwrap();
    assert!(!std::path::Path::new(&a.file).exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn activity_lists_agent_changes_and_comments_newest_first() {
    let mut s = setup();
    let t = add(&mut s, "x", |_| {});
    // A human change is not in the activity.
    s.update_task(&Actor::Human, &t.reference, TaskUpdate { title: Some("human".into()), ..Default::default() })
        .unwrap();
    assert!(s.activity(None, 100).unwrap().is_empty());
    // An agent status change is a move.
    s.update_task(&agent("claude"), &t.reference, TaskUpdate { status: Some(Status::Doing), ..Default::default() })
        .unwrap();
    common::next_second();
    // An agent comment.
    s.update_task(&agent("pi"), &t.reference, TaskUpdate { comment: Some("working".into()), ..Default::default() })
        .unwrap();
    let items = s.activity(None, 100).unwrap();
    assert_eq!(items.len(), 3);
    assert_eq!(items[0].kind, "comment");
    assert_eq!(items[0].author, "pi");
    assert_eq!(items[0].reference, t.reference);
    assert!(items.iter().all(|i| i.author == "pi" || i.author == "claude"));
    let moved = items.iter().find(|i| i.kind == "moved").unwrap();
    assert_eq!(moved.author, "claude");
    assert_eq!(moved.reference, t.reference);
    assert_eq!(moved.old_value, "todo");
    assert_eq!(moved.new_value, "doing");
    // The text has the names of the statuses and no age.
    assert_eq!(moved.text(), format!("claude moved {} Todo→Doing", t.reference));
    assert_eq!(items[0].text(), format!("pi commented on {}", t.reference));
    assert_eq!(s.activity(None, 1).unwrap().len(), 1);
}

#[test]
fn agents_lists_agents_without_repetition_or_human() {
    let mut s = setup();
    let p = pid(&s);
    let a = add(&mut s, "a", |_| {});
    add(&mut s, "b", |_| {});
    assert!(s.agents().unwrap().is_empty());
    s.next_task("claude", p, "").unwrap();
    s.update_task(&agent("pi"), &a.reference, TaskUpdate { comment: Some("hi".into()), ..Default::default() }).unwrap();
    s.update_task(&agent("claude"), &a.reference, TaskUpdate { title: Some("x".into()), ..Default::default() })
        .unwrap();
    s.add_log(&Actor::Human, &a.reference, "human line").unwrap();
    assert_eq!(s.agents().unwrap(), vec!["claude".to_string(), "pi".to_string()]);
}

#[test]
fn project_repos_keep_spaces_and_same_link_adds_no_event() {
    let mut s = setup();
    s.link_repo("api", "path:/Users/me/My Project", None).unwrap();
    assert_eq!(s.project("api").unwrap().repos, vec!["path:/Users/me/My Project".to_string()]);
    let before = s.last_seq().unwrap();
    s.link_repo("api", "path:/Users/me/My Project", None).unwrap();
    assert!(s.events_since(before).unwrap().unwrap().is_empty());
}

#[test]
fn task_and_filter_lookup_ignore_key_case_and_reject_self_reorder() {
    let mut s = setup();
    let t = add(&mut s, "x", |_| {});
    assert_eq!(s.task("API#1").unwrap().id, t.id);
    let up = TaskUpdate { title: Some("New".into()), ..Default::default() };
    assert_eq!(s.update_task(&Actor::Human, "API#1", up).unwrap().title, "New");
    assert_eq!(s.list_tasks(Some(pid(&s)), "id:API#1", None).unwrap().len(), 1);
    assert_eq!(s.list_tasks(None, "project:API", None).unwrap().len(), 1);
    s.create_project("two", "Two").unwrap();
    assert!(s.reorder_project("api", Some("API")).is_err());
}

#[test]
fn service_rejects_priority_out_of_range() {
    let mut s = setup();
    let bad = NewTask { title: "bad".into(), priority: Some(4), ..Default::default() };
    let err = s.create_task(&Actor::Human, "api", bad).unwrap_err();
    assert!(matches!(err, Error::Invalid(ref m) if m.contains("unknown priority")), "{err}");
    let t = add(&mut s, "x", |_| {});
    let up = TaskUpdate { priority: Some(Some(4)), ..Default::default() };
    assert!(matches!(s.update_task(&Actor::Human, &t.reference, up), Err(Error::Invalid(_))));
    let up = TaskUpdate { priority: Some(None), ..Default::default() };
    assert!(s.update_task(&Actor::Human, &t.reference, up).is_ok());
}

#[test]
fn tags_remove_every_hash() {
    let mut s = setup();
    let t = add(&mut s, "x", |n| n.tags = vec!["#A#B, C#".into()]);
    assert_eq!(t.tags, vec!["ab".to_string(), "c".to_string()]);
}

#[test]
fn ask_human_puts_the_task_at_the_end_of_the_awaiting_column() {
    let mut s = setup();
    let p = pid(&s);
    let existing = add(&mut s, "existing", |n| n.status = Some(Status::AwaitingHuman));
    let work = add(&mut s, "work", |_| {});
    let claimed = s.next_task("claude", p, "").unwrap().unwrap();
    assert_eq!(claimed.reference, work.reference);
    let qs = [question("Q?", &[], false)];
    let moved = s.ask_human("claude", &claimed.reference, &qs).unwrap();
    assert_eq!(moved.status, Status::AwaitingHuman);
    assert!(moved.position > existing.position);
}

/// The number of open questions in all the projects.
fn open_questions(s: &Service) -> usize {
    s.attention().unwrap().values().map(|a| a.questions).sum()
}

#[test]
fn inbox_lists_only_open_questions_newest_first() {
    let mut s = setup();
    let p = pid(&s);
    // A task in awaiting_human without a question is not in the inbox. A task in review is not.
    add(&mut s, "no question", |n| n.status = Some(Status::AwaitingHuman));
    add(&mut s, "review me", |n| n.status = Some(Status::Review));
    add(&mut s, "first", |_| {});
    add(&mut s, "second", |_| {});
    assert!(s.inbox(None, "").unwrap().is_empty());

    let first = s.next_task("claude", p, "").unwrap().unwrap();
    s.ask_human("claude", &first.reference, &[question("Q1?", &[], false)]).unwrap();
    let second = s.next_task("pi", p, "").unwrap().unwrap();
    s.ask_human("pi", &second.reference, &[question("Q2?", &[], false)]).unwrap();

    let items = s.inbox(None, "").unwrap();
    assert_eq!(open_questions(&s), items.len());
    let references = items.iter().map(|i| i.task.reference.as_str()).collect::<Vec<_>>();
    assert_eq!(references, [second.reference.as_str(), first.reference.as_str()]);
    assert_eq!(items[0].question.author, "pi");
    assert_eq!(items[0].question.kind, CommentKind::Question);
    assert_eq!(items[0].question.questions[0].question, "Q2?");
    // The search query applies.
    assert_eq!(s.inbox(None, "first").unwrap().len(), 1);
    assert_eq!(s.inbox(None, "review").unwrap().len(), 0);
    assert!(s.inbox(None, "OR first").is_err());

    // An answer removes the item.
    s.answer(&second.reference, &[answer(&[], Some("do it"))]).unwrap();
    let items = s.inbox(None, "").unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(open_questions(&s), 1);
    assert_eq!(items[0].task.reference, first.reference);
    // An archived project does not count.
    s.archive_project("api", true).unwrap();
    assert_eq!(open_questions(&s), 0);
}

#[test]
fn inbox_activity_and_attention_of_one_project() {
    let mut s = setup();
    let api = pid(&s);
    let web = s.create_project("web", "Web").unwrap().id;
    for (project, title) in [("api", "in api"), ("web", "in web")] {
        s.create_task(&Actor::Human, project, NewTask { title: title.into(), ..Default::default() }).unwrap();
    }
    add(&mut s, "review me", |n| n.status = Some(Status::Review));
    // A card in awaiting_human with no question does not count.
    add(&mut s, "no question", |n| n.status = Some(Status::AwaitingHuman));
    for id in [api, web] {
        let task = s.next_task("claude", id, "").unwrap().unwrap();
        s.ask_human("claude", &task.reference, &[question("Q?", &[], false)]).unwrap();
    }

    let titles = |id| s.inbox(id, "").unwrap().into_iter().map(|i| i.task.title).collect::<Vec<_>>();
    assert_eq!(titles(Some(api)), ["in api"]);
    assert_eq!(titles(Some(web)), ["in web"]);
    assert_eq!(titles(None).len(), 2);
    // The limit applies after the filter of the project: the newest items are of `web`.
    assert!(s.activity(Some(api), 1).unwrap().iter().all(|a| a.project == "api"));
    assert_eq!(s.activity(Some(api), 1).unwrap().len(), 1);
    assert_eq!(s.activity(None, 1).unwrap()[0].project, "web");

    let attention = s.attention().unwrap();
    assert_eq!(attention[&api], Attention { questions: 1, reviews: 1 });
    assert_eq!(attention[&web], Attention { questions: 1, reviews: 0 });
    s.archive_project("web", true).unwrap();
    assert!(!s.attention().unwrap().contains_key(&web));
}

#[test]
fn open_question_needs_the_status_a_question_and_no_answer() {
    let comment = |id: i64, kind: CommentKind, questions: Vec<Question>| Comment {
        id,
        author: "pi".into(),
        author_kind: "agent".into(),
        kind,
        body: String::new(),
        questions,
        answers: Vec::new(),
        created_at: 0,
        edited_at: None,
        note: None,
        resolved: None,
        severity: None,
    };
    let q = || vec![question("Q?", &[], false)];
    let comments = vec![comment(1, CommentKind::Note, vec![]), comment(2, CommentKind::Question, q())];
    assert_eq!(open_question(Status::AwaitingHuman, &comments).unwrap().id, 2);
    assert!(open_question(Status::Doing, &comments).is_none());
    // A question comment without questions is not a question.
    let empty = vec![comment(3, CommentKind::Question, vec![])];
    assert!(open_question(Status::AwaitingHuman, &empty).is_none());
    // An answer after the question closes it.
    let answered = vec![
        comment(4, CommentKind::Question, q()),
        comment(5, CommentKind::Answer, vec![]),
        comment(6, CommentKind::Note, vec![]),
    ];
    assert!(open_question(Status::AwaitingHuman, &answered).is_none());
    // A new question after an answer is open again.
    let reopened = vec![
        comment(7, CommentKind::Question, q()),
        comment(8, CommentKind::Answer, vec![]),
        comment(9, CommentKind::Question, q()),
    ];
    assert_eq!(open_question(Status::AwaitingHuman, &reopened).unwrap().id, 9);
}

#[test]
fn create_linked_project_rolls_back_on_a_bad_link() {
    let mut s = setup();
    s.create_project("other", "Other").unwrap();
    s.link_repo("other", "github.com/acme/shared", None).unwrap();
    let before = s.last_seq().unwrap();
    let err = s.create_linked_project("new", "New", "github.com/acme/shared", None).unwrap_err();
    assert!(matches!(err, Error::Forbidden(_)), "{err}");
    assert!(s.project("new").is_err());
    assert!(s.events_since(before).unwrap().unwrap().is_empty());
    let dir = std::env::temp_dir();
    let (p, id) = s.create_linked_project("web", "Web", "git@github.com:Acme/Web.git", Some(&dir)).unwrap();
    assert_eq!(s.repo_path("web").unwrap(), Some(dir));
    assert_eq!(p.key, "web");
    assert_eq!(id, "github.com/acme/web");
    assert_eq!(p.repos, vec![id]);
    let events = s.events_since(before).unwrap().unwrap();
    assert_eq!(events.iter().map(|e| e.kind.as_str()).collect::<Vec<_>>(), ["project.created", "project.updated"]);
}

#[test]
fn events_since_zero_is_none_after_prune_and_deleted_project_keeps_key() {
    let dir = std::env::temp_dir().join(format!("kartaro-events-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("kartaro.db");
    let mut s = Service::open(&path).unwrap();
    s.create_project("api", "API").unwrap();
    rusqlite::Connection::open(&path).unwrap().execute("DELETE FROM events WHERE seq <= 1", []).unwrap();
    s.create_task(&Actor::Human, "api", NewTask { title: "x".into(), ..Default::default() }).unwrap();
    assert!(s.events_since(0).unwrap().is_none());
    let events = s.events_since(1).unwrap().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].project_key.as_deref(), Some("api"));
    let before = s.last_seq().unwrap();
    s.delete_project(&Actor::Human, "api", true).unwrap();
    let events = s.events_since(before).unwrap().unwrap();
    assert_eq!(events[0].kind, "project.deleted");
    assert_eq!(events[0].project_key.as_deref(), Some("api"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn subtasks_rules() {
    let mut s = setup();
    s.create_project("web", "Web").unwrap();
    let parent = add(&mut s, "parent", |_| {});
    let a = add(&mut s, "a", |n| n.parent = Some(parent.reference.clone()));
    assert_eq!(a.parent.as_deref(), Some(parent.reference.as_str()));
    let b = add(&mut s, "b", |n| n.parent = Some(parent.reference.clone()));
    let p = s.task(&parent.reference).unwrap();
    assert_eq!(p.children, (0, 2));
    assert!(p.waiting, "a parent waits on its open subtasks");

    // One level only, the same project, not itself.
    let err = s
        .create_task(
            &Actor::Human,
            "api",
            NewTask { title: "c".into(), parent: Some(a.reference.clone()), ..Default::default() },
        )
        .unwrap_err();
    assert!(err.to_string().contains("a subtask cannot have subtasks"), "{err}");
    let err = s
        .create_task(
            &Actor::Human,
            "web",
            NewTask { title: "w".into(), parent: Some(parent.reference.clone()), ..Default::default() },
        )
        .unwrap_err();
    assert_eq!(err.to_string(), "the parent must be in project 'web'");
    let own = TaskUpdate { parent: Some(Some(parent.reference.clone())), ..Default::default() };
    assert!(s.update_task(&Actor::Human, &parent.reference, own).is_err());
    let other = add(&mut s, "other", |_| {});
    let err = s
        .update_task(
            &Actor::Human,
            &parent.reference,
            TaskUpdate { parent: Some(Some(other.reference)), ..Default::default() },
        )
        .unwrap_err();
    assert!(err.to_string().contains("has subtasks"), "{err}");

    // The parent is not given by next_task while a subtask is open.
    let q = format!("parent:{}", parent.reference);
    assert_eq!(s.list_tasks(Some(pid(&s)), &q, None).unwrap().len(), 2);
    for t in [&a, &b] {
        s.update_task(&Actor::Human, &t.reference, TaskUpdate { status: Some(Status::Done), ..Default::default() })
            .unwrap();
    }
    let p = s.task(&parent.reference).unwrap();
    assert_eq!(p.children, (2, 2));
    assert!(!p.waiting);

    // A change of parent is in the history. `Some(None)` removes the parent.
    s.update_task(&Actor::Human, &b.reference, TaskUpdate { parent: Some(None), ..Default::default() }).unwrap();
    assert_eq!(s.task(&b.reference).unwrap().parent, None);
    let changes = s.task_detail(&b.reference).unwrap().changes;
    assert!(changes.iter().any(|c| c.field == "parent" && c.new_value == "none"), "{changes:?}");

    // A delete of the parent deletes its subtasks and records one event for each.
    let seq = s.last_seq().unwrap();
    s.delete_task(&Actor::Human, &parent.reference).unwrap();
    assert!(s.task(&a.reference).is_err());
    assert!(s.task(&b.reference).is_ok());
    let events = s.events_since(seq).unwrap().unwrap();
    assert_eq!(events.iter().filter(|e| e.kind == "task.deleted").count(), 2);
}

#[test]
fn next_task_skips_a_parent_with_open_subtasks() {
    let mut s = setup();
    let parent = add(&mut s, "parent", |n| n.priority = Some(0));
    add(&mut s, "child", |n| n.parent = Some(parent.reference.clone()));
    let got = s.next_task("claude", pid(&s), "").unwrap().unwrap();
    assert_eq!(got.title, "child");
}

#[test]
fn a_finished_task_frees_its_linked_tasks() {
    let mut s = setup();
    let parent = add(&mut s, "parent", |_| {});
    let child = add(&mut s, "child", |n| {
        n.parent = Some(parent.reference.clone());
        n.status = Some(Status::Review);
    });
    let next = add(&mut s, "next", |n| n.waits_on = vec![child.reference.clone()]);
    add(&mut s, "other", |_| {});
    let mut linked = s.linked_tasks(child.id).unwrap();
    linked.sort_unstable();
    assert_eq!(linked, [parent.id, next.id]);
    assert!(s.task(&next.reference).unwrap().waiting);
    assert!(s.next_task("claude", pid(&s), "next").unwrap().is_none());
    let done = TaskUpdate { status: Some(Status::Done), ..Default::default() };
    s.update_task(&Actor::Human, &child.reference, done).unwrap();
    for id in linked {
        assert!(!s.task_by_id(id).unwrap().unwrap().waiting);
    }
    assert_eq!(s.next_task("claude", pid(&s), "next").unwrap().unwrap().id, next.id);
}

#[test]
fn delete_archived_removes_only_the_archived_tasks_of_the_project() {
    let mut s = setup();
    let keep = add(&mut s, "keep", |_| {});
    let old = add(&mut s, "old", |_| {});
    let child = add(&mut s, "child", |n| n.parent = Some(old.reference.clone()));
    let old2 = add(&mut s, "old2", |_| {});
    for t in [&old, &old2] {
        s.update_task(&Actor::Human, &t.reference, TaskUpdate { status: Some(Status::Archived), ..Default::default() })
            .unwrap();
    }
    assert!(s.delete_archived(&agent("claude"), pid(&s)).is_err());
    let seq = s.last_seq().unwrap();
    assert_eq!(s.delete_archived(&Actor::Human, pid(&s)).unwrap(), 2);
    assert!(s.task(&keep.reference).is_ok());
    for t in [&old, &child, &old2] {
        assert!(s.task(&t.reference).is_err());
    }
    let events = s.events_since(seq).unwrap().unwrap();
    assert_eq!(events.iter().filter(|e| e.kind == "task.deleted").count(), 3);
}

#[test]
fn last_log_only_for_a_task_in_doing() {
    let mut s = setup();
    add(&mut s, "a", |_| {});
    s.add_log(&Actor::Human, "api#1", "first").unwrap();
    s.add_log(&Actor::Human, "api#1", &"é".repeat(300)).unwrap();
    let last = |s: &Service| s.list_tasks(None, "", None).unwrap()[0].last_log.clone();
    assert_eq!(last(&s), None);
    let up = TaskUpdate { status: Some(Status::Doing), ..Default::default() };
    s.update_task(&Actor::Human, "api#1", up).unwrap();
    assert_eq!(last(&s), Some("é".repeat(200)));
}

#[test]
fn only_a_human_changes_the_sandbox() {
    let mut s = setup();
    assert_eq!(s.project("api").unwrap().sandbox, SandboxSettings::default());
    let change = SandboxChange { on: Some(true), ..Default::default() };
    let agent = Actor::Agent("claude".into());
    assert!(matches!(s.set_sandbox(&agent, "api", &change), Err(Error::Forbidden(_))));
    assert!(!s.project("api").unwrap().sandbox.on);
    assert!(s.set_sandbox(&Actor::Human, "api", &change).unwrap().on);
    assert!(s.project("api").unwrap().sandbox.on);
    assert!(s.set_sandbox(&Actor::Human, "no", &change).is_err());
}

#[test]
fn overview_gives_the_state_of_each_project() {
    let dir = std::env::temp_dir().join(format!("kartaro-core-overview-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("kartaro.db");
    let mut s = Service::open(&path).unwrap();
    let api = s.create_project("api", "API").unwrap().id;
    let empty = s.create_project("empty", "Empty").unwrap().id;
    let old = s.create_project("old", "Old").unwrap().id;
    s.archive_project("old", true).unwrap();
    let conn = rusqlite::Connection::open(&path).unwrap();
    let set = |s: &mut Service, r: &str, status| {
        s.update_task(&Actor::Human, r, TaskUpdate { status: Some(status), ..Default::default() }).unwrap();
    };
    let since = now() - 1_000;

    add(&mut s, "todo", |_| {});
    add(&mut s, "doing", |n| n.status = Some(Status::Doing));
    let [done, archived, reopened, before] =
        ["done", "archived", "reopened", "before"].map(|title| add(&mut s, title, |_| {}));
    for t in [&done, &archived, &reopened, &before] {
        set(&mut s, &t.reference, Status::Done);
    }
    set(&mut s, &archived.reference, Status::Archived);
    set(&mut s, &reopened.reference, Status::Todo);
    conn.execute("UPDATE task_changes SET created_at = ?1 WHERE task_id = ?2", [since - 1, before.id]).unwrap();

    // One plan has open cards, the other one is finished.
    let mut plan = |goal: &str| {
        let id = s.start_plan(&Actor::Human, "api", goal, workflow::AgentChoice::of("claude")).unwrap().id;
        let items = ["a", "b"].map(|t| PlanItem { title: t.into(), ..Default::default() });
        s.propose_plan(&agent("claude"), id, None, &items).unwrap();
        (id, s.approve_plan(&Actor::Human, id, "", &items, Status::Backlog, false).unwrap())
    };
    let (open, cards) = plan("open");
    let (_, finished) = plan("finished");
    for t in [&cards[0], &finished[0], &finished[1]] {
        set(&mut s, &t.reference, Status::Done);
    }
    for (project, at, cost) in [(api, since, 0.5), (api, since - 1, 9.), (old, since, 1.)] {
        conn.execute(
            "INSERT INTO agent_sessions (project_id, kind, agent, session, folder, created_at, started_at, cost)
             VALUES (?1, 'chat', 'claude', '', '/', ?2, ?2, ?3)",
            rusqlite::params![project, at, cost],
        )
        .unwrap();
    }
    let last = now() + 50;
    conn.execute("UPDATE task_changes SET created_at = ?1 WHERE task_id = ?2 AND field = 'status'", [last, done.id])
        .unwrap();

    let tz = kartaro_core::schedule::local_zone();
    let all = s.overview(since, &tz).unwrap();
    assert_eq!(all.len(), 2, "an archived project is not in the overview");
    assert_eq!(all[&empty], ProjectOverview::default());
    let p = &all[&api];
    // "done", "archived" and 3 cards of the plans. The reopened card and the old one do not count.
    let done_cards: usize = p.days.values().map(|d| d.done).sum();
    assert_eq!((p.todo, p.doing, done_cards), (2, 1, 5));
    assert_eq!(p.plans, [PlanCount { id: open, goal: "open".into(), done: 1, total: 2 }]);
    let spent = p.days[&kartaro_core::schedule::local_date(since, &tz)].spent;
    assert_eq!((spent.cost, spent.sessions), (Some(0.5), 1));
    assert_eq!(p.last_activity, Some(last));

    conn.execute(
        "INSERT INTO runs (task_id, rule, entry, agent, mode, prompt, state, reason, created_at, started_at, ended_at)
         VALUES (?1, 'todo', 0, 'claude', 'headless', '', 'failed', 'no key', ?2, ?2, ?2)",
        [reopened.id, last + 1],
    )
    .unwrap();
    let events = s.overview_events(since, 20).unwrap();
    let count = |kind| events.iter().filter(|e| e.kind == kind).count();
    assert_eq!(count(OverviewEventKind::Finished), 5);
    assert_eq!(count(OverviewEventKind::PlanApproved), 2);
    assert_eq!(events[0].kind, OverviewEventKind::Failed);
    assert_eq!((events[0].reference.as_ref(), events[0].detail.as_str()), (Some(&reopened.reference), "no key"));
    assert_eq!(events[1].reference.as_ref(), Some(&done.reference), "newest first");
    assert_eq!(s.overview_events(since, 1).unwrap().len(), 1);
    drop((s, conn));
    std::fs::remove_dir_all(&dir).unwrap();
}
