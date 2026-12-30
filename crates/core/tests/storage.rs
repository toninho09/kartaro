//! The cleanup of old content (P-53) and the wait for a change (A-24).

// Clippy allows `unwrap` in a test, but not in the helper functions of this file.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use kartaro_core::{Actor, NewTask, Service, Status, TaskUpdate, now};
use rusqlite::Connection;

struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("kartaro-storage-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("runs")).unwrap();
        std::fs::create_dir_all(dir.join("files")).unwrap();
        Self(dir)
    }

    fn db(&self) -> PathBuf {
        self.0.join("kartaro.db")
    }

    fn service(&self) -> Service {
        let mut svc = Service::open(&self.db()).unwrap();
        svc.create_project("api", "API").unwrap();
        svc
    }

    fn sql(&self, sql: &str) {
        Connection::open(self.db()).unwrap().execute_batch(sql).unwrap();
    }

    /// A file that is 2 hours old.
    fn old_file(&self, name: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, "12345").unwrap();
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(7200)).unwrap();
        path
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn card(svc: &mut Service, title: &str, parent: Option<&str>, status: Status) -> String {
    let new = NewTask { title: title.into(), parent: parent.map(Into::into), ..Default::default() };
    let task = svc.create_task(&Actor::Human, "api", new).unwrap();
    let up = TaskUpdate { status: Some(status), ..Default::default() };
    svc.update_task(&Actor::Human, &task.reference, up).unwrap();
    task.reference
}

#[test]
fn deletes_only_old_archived_cards() {
    let home = Home::new("cards");
    let mut svc = home.service();
    let old = card(&mut svc, "old", None, Status::Archived);
    let done = card(&mut svc, "done", None, Status::Done);
    let parent = card(&mut svc, "parent", None, Status::Archived);
    let child = card(&mut svc, "child", Some(&parent), Status::Todo);
    let merged = card(&mut svc, "merged", None, Status::Archived);
    let worktree = card(&mut svc, "worktree", None, Status::Archived);
    let needed = card(&mut svc, "needed", None, Status::Archived);
    let waits = card(&mut svc, "waits", None, Status::Todo);
    let up = TaskUpdate { waits_on: Some(vec![needed.clone()]), ..Default::default() };
    svc.update_task(&Actor::Human, &waits, up).unwrap();
    let open_parent = card(&mut svc, "open parent", None, Status::Todo);
    let part = card(&mut svc, "part", Some(&open_parent), Status::Archived);
    let gone = svc.add_attachment_bytes(&Actor::Human, &old, "a.txt", None, b"abc").unwrap();
    let kept = svc.add_attachment_bytes(&Actor::Human, &done, "b.txt", None, b"abc").unwrap();
    home.sql(&format!(
        "UPDATE tasks SET status_at = {};
         INSERT INTO merges (task_id, branch, branch_commit, target, merge_commit, kind, delete_branch, created_at)
         SELECT id, 'b', 'c', 'main', 'm', 'merge', 1, 0 FROM tasks WHERE title = 'merged';
         INSERT INTO runs (task_id, rule, entry, agent, mode, prompt, state, folder, branch, created_at, started_at)
         SELECT id, 'todo', 0, 'claude', 'headless', '', 'done', '{}', 'b', 0, 0 FROM tasks WHERE title = 'worktree';",
        now() - 100 * 86_400,
        home.0.display()
    ));
    // The plan 2 waits for the plan 1, so the cleanup keeps the card of the plan 1 (P-85).
    let planned = card(&mut svc, "planned", None, Status::Archived);
    home.sql(
        "INSERT INTO plans (id, project_id, goal, agent, state, created_at, updated_at)
         SELECT n, p.id, 'x', 'claude', state, 0, 0 FROM projects p, (SELECT 1 n, 'approved' state UNION SELECT 2, 'ready');
         INSERT INTO plan_deps VALUES (2, 1);
         UPDATE tasks SET plan_id = 1, plan_item = 1, status_at = 0 WHERE title = 'planned';",
    );
    let new = card(&mut svc, "new", None, Status::Archived);

    let preview = svc.cleanup_preview(90).unwrap();
    assert_eq!((preview.cards, preview.files, preview.bytes), (1, 1, 3));
    assert!(svc.clean_up(&Actor::agent("claude").unwrap(), 90).is_err());
    assert_eq!(svc.clean_up(&Actor::Human, 90).unwrap(), preview);

    assert!(svc.task(&old).is_err());
    assert!(!PathBuf::from(gone.file).exists());
    assert!(PathBuf::from(kept.file).exists());
    for reference in [done, parent, child, merged, worktree, needed, part, new, planned] {
        assert!(svc.task(&reference).is_ok(), "{reference}");
    }
    assert_eq!(svc.cleanup_preview(90).unwrap(), Default::default());
    svc.discard_plan(&Actor::Human, 2).unwrap();
    assert_eq!(svc.cleanup_preview(90).unwrap().cards, 1);
}

#[test]
fn deletes_free_files_and_the_files_of_ended_agents() {
    let home = Home::new("files");
    let mut svc = home.service();
    let task = card(&mut svc, "open", None, Status::Doing);
    home.sql(
        "INSERT INTO runs (id, task_id, rule, entry, agent, mode, prompt, state, created_at, started_at)
         SELECT 7, id, 'todo', 0, 'claude', 'headless', '', 'waiting', 0, 0 FROM tasks;",
    );
    let free = home.old_file("files/free.png");
    let ended = [home.old_file("runs/run-1.log"), home.old_file("runs/run-1.sh"), home.old_file("runs/session-3.pid")];
    let waiting = home.old_file("runs/run-7.log");
    // The human deletes the conversations of a project (P-89).
    home.sql(
        "INSERT INTO agent_sessions (id, project_id, kind, agent, session, folder, closed, created_at, started_at, ended_at, acp)
         SELECT 5, id, 'chat', 'claude', 'a', '', 0, 0, 0, 1, 1 FROM projects;
         INSERT INTO agent_sessions (id, project_id, kind, agent, session, folder, closed, created_at, started_at, ended_at, acp)
         SELECT 6, id, 'chat', 'claude', 'b', '', 1, 0, 0, 1, 1 FROM projects;",
    );
    let (chat, deleted) = (home.old_file("runs/acp-5.jsonl"), home.old_file("runs/acp-6.jsonl"));
    // One new file keeps all the files of its agent.
    let working = home.old_file("runs/api-2-1.sh");
    std::fs::write(home.0.join("runs/api-2-1.log"), "x").unwrap();
    let fresh = home.0.join("files/fresh.png");
    std::fs::write(&fresh, "x").unwrap();
    // The process of this run still has its lock.
    let locked = home.old_file("runs/run-9.lock");
    let lock = std::fs::File::open(&locked).unwrap();
    lock.lock().unwrap();
    // A script that still runs, with no lock and no new file.
    let running = home.old_file("runs/api-3-1.sh");
    let started = home.0.join("runs/api-3-1.started");
    std::fs::write(&running, format!("touch {}\nsleep 30\n:\n", started.display())).unwrap();
    let old = SystemTime::now() - Duration::from_secs(7200);
    std::fs::File::options().write(true).open(&running).unwrap().set_modified(old).unwrap();
    let mut child = std::process::Command::new(kartaro_core::platform::posix_program("sh"))
        .arg(running.components().collect::<PathBuf>())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !started.exists() {
        assert!(Instant::now() < deadline, "the script did not start");
        std::thread::sleep(Duration::from_millis(5));
    }

    let result = svc.clean_up(&Actor::Human, 30);
    let still_there = running.exists();
    child.kill().unwrap();
    child.wait().unwrap();
    assert_eq!(result.unwrap().cards, 0);
    assert!(still_there);
    assert!(!free.exists());
    assert!(ended.iter().all(|f| !f.exists()));
    assert!(!deleted.exists());
    assert!([waiting, working, fresh, locked, chat].iter().all(|f| f.exists()));
    assert!(svc.task(&task).is_ok());
}

#[test]
fn storage_use_counts_each_part() {
    let home = Home::new("use");
    let svc = home.service();
    home.old_file("files/a");
    home.old_file("runs/b.log");
    std::fs::create_dir_all(home.0.join("worktrees/api-1/src")).unwrap();
    home.old_file("worktrees/api-1/src/c.rs");
    let used = svc.storage_use(true);
    assert_eq!((used.files, used.runs, used.backups, used.worktrees), (5, 5, 0, 5));
    assert!(used.database > 0);
    assert_eq!(used.counted(), used.database + 10);
    assert_eq!(svc.storage_use(false).worktrees, 0);
}

#[test]
fn wait_change_sees_a_commit_and_the_limit() {
    let home = Home::new("wait");
    let svc = home.service();
    let mut watch = svc.watch();
    for i in 0..20 {
        let seen = svc.data_version().unwrap();
        let path = home.db();
        let writer = std::thread::spawn(move || {
            let mut other = Service::open(&path).unwrap();
            std::thread::sleep(Duration::from_millis(30));
            other.rename_project("api", &format!("API {i}")).unwrap();
        });
        let start = Instant::now();
        let version = svc.wait_change(&mut watch, seen, Some(Duration::from_secs(4))).unwrap();
        assert_ne!(version, seen);
        assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
        writer.join().unwrap();
    }
    let seen = svc.data_version().unwrap();
    let start = Instant::now();
    assert_eq!(svc.wait_change(&mut watch, seen, Some(Duration::from_millis(80))).unwrap(), seen);
    assert!(start.elapsed() >= Duration::from_millis(80));

    let memory = Service::open_in_memory().unwrap();
    let seen = memory.data_version().unwrap();
    let mut watch = memory.watch();
    assert_eq!(memory.wait_change(&mut watch, seen, Some(Duration::from_millis(150))).unwrap(), seen);
}
