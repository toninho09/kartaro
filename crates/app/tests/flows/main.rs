//! The steps that write: Undo, merge, revert, pull request and the start of an agent. The git repositories
//! are real, and the agents are false.

// Clippy allows `unwrap` in a test, but not in the helper functions of this file.
#![allow(clippy::unwrap_used)]

mod agents;
mod first_commit;
mod merge;
mod queue;
#[cfg(unix)]
mod request;
mod revert;
mod undo;

use std::path::{Path, PathBuf};
use std::process::Command;

use kartaro_core::config::{Config, RunMode};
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

/// The project `api` with a repository on the branch `main`, which has the file `a`.
struct Bench {
    /// The data folder.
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
        let dir = std::env::temp_dir().join(format!("kartaro-flows-{name}-{}", std::process::id()));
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
        s.create_project("api", "API").unwrap();
        s.link_repo("api", &format!("path:{}", repo.display()), Some(&repo)).unwrap();
        let work = Rule { enabled: true, mode: Some(RunMode::Headless), ..Default::default() };
        let wf =
            Workflow { work, concurrency: Concurrency::Worktree, base_branch: "main".into(), ..Default::default() };
        s.set_workflow(&Actor::Human, "api", wf).unwrap();
        let d = dispatch::Dispatcher::new(dir.clone(), platform::posix_program("true"), true, None);
        Self { dir, repo, s, d }
    }

    fn db(&self) -> PathBuf {
        self.dir.join("kartaro.db")
    }

    fn card(&mut self, title: &str) -> Task {
        let new = NewTask { title: title.into(), status: Some(Status::Todo), ..Default::default() };
        self.s.create_task(&Actor::Human, "api", new).unwrap()
    }

    fn update(&mut self, reference: &str, up: TaskUpdate) -> Task {
        self.s.update_task(&Actor::Human, reference, up).unwrap()
    }

    fn status(&self, reference: &str) -> Status {
        self.s.task(reference).unwrap().status
    }

    /// The agent of the workflow works on the next card, and commits `text` in `file` of its worktree.
    fn work(&mut self, file: &str, text: &str, end: Status) -> String {
        let run = self.d.tick(&mut self.s, &Config::default()).started.remove(0).0;
        commit(Path::new(run.folder.as_ref().unwrap()), file, text);
        self.s.end_run(run.id, "").unwrap();
        self.update(&run.reference, to(end));
        run.reference
    }

    /// The dispatcher removes the worktrees of the work that is merged.
    fn close_worktrees(&mut self) {
        let started = self.d.tick(&mut self.s, &Config::default()).started;
        assert!(started.is_empty());
    }

    /// A plan with one agent and one card, which is done with the text `two` in the file `a`.
    fn finished_plan(&mut self, goal: &str) -> i64 {
        let id = self.s.start_plan(&Actor::Human, "api", goal, AgentChoice::of("claude")).unwrap().id;
        let items = [PlanItem { title: "a".into(), ..Default::default() }];
        self.s.propose_plan(&Actor::Agent("claude".into()), id, None, &items).unwrap();
        self.s.approve_plan(&Actor::Human, id, "", &items, Status::Todo, true).unwrap();
        self.work("a", "two\n", Status::Done);
        id
    }
}
