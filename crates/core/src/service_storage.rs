//! The disk space of the data folder and the cleanup of old content (P-53).
//! Doc: docs/business-rules/projects/services.md

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::Connection;

use super::{ACTIVE_RUNS, Service, all_task_files, record, service_plan_change};
use crate::filter::open_plan_sql;
use crate::journal::{self, OrLog};
use crate::model::*;
use crate::{Error, dispatch, now, platform, run};

/// A file that changed less than one hour ago stays: its writer can still need it.
const FRESH: Duration = Duration::from_secs(3600);

/// The bytes of each part of the data folder.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct StorageUse {
    pub database: u64,
    pub files: u64,
    pub runs: u64,
    /// The service log (A-29).
    pub logs: u64,
    pub backups: u64,
    /// The worktrees of the cards at work. The limit does not count them: the cleanup cannot remove them.
    pub worktrees: u64,
}

impl StorageUse {
    /// The use of the data folder `home`. `files` is the folder of the attachments.
    pub(crate) fn of(home: &Path, files: &Path, worktrees: bool) -> Self {
        let database = ["kartaro.db", "kartaro.db-wal", "kartaro.db-shm"];
        Self {
            database: database.iter().filter_map(|f| home.join(f).metadata().ok()).map(|m| m.len()).sum(),
            files: folder_size(files),
            runs: folder_size(&dispatch::runs_dir(home)),
            logs: folder_size(&journal::dir(home)),
            backups: folder_size(&home.join("backups")),
            worktrees: if worktrees { folder_size(&home.join("worktrees")) } else { 0 },
        }
    }

    /// The bytes that count for the limit.
    pub fn counted(&self) -> u64 {
        self.database + self.files + self.runs + self.logs + self.backups
    }
}

/// What a cleanup deletes.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Cleanup {
    /// The archived cards, without their subtasks.
    pub cards: usize,
    /// The attachments, the images of the code rounds, the scripts and the logs.
    pub files: usize,
    /// The bytes of `files`. The space of the database comes on top.
    pub bytes: u64,
}

/// The cards and the files of a cleanup.
struct Old {
    /// The ID and the project of each card, with the subtasks.
    tasks: Vec<(i64, i64)>,
    cards: usize,
    files: Vec<PathBuf>,
}

impl Old {
    fn summary(&self) -> Cleanup {
        let bytes = self.files.iter().filter_map(|f| f.metadata().ok()).map(|m| m.len()).sum();
        Cleanup { cards: self.cards, files: self.files.len(), bytes }
    }
}

impl Service {
    /// The space of the data folder. `worktrees` can have many files, so it is only read when asked.
    pub fn storage_use(&self, worktrees: bool) -> StorageUse {
        StorageUse::of(self.home(), &self.files, worktrees)
    }

    /// What `clean_up` deletes now.
    pub fn cleanup_preview(&self, days: u32) -> Result<Cleanup, Error> {
        Ok(old_content(&self.conn, &self.files, self.home(), days)?.summary())
    }

    /// Deletes the cards that are in `archived` for more than `days` days, the files that no card
    /// uses, and the scripts and logs of the agents that ended. Then it compacts the database.
    /// Only the human can do it.
    pub fn clean_up(&mut self, actor: &Actor, days: u32) -> Result<Cleanup, Error> {
        actor.check()?;
        if matches!(actor, Actor::Agent(_)) {
            return Err(Error::Forbidden("agents cannot clean up".into()));
        }
        let (files, home) = (self.files.clone(), self.home().to_path_buf());
        let tx = self.write()?;
        let old = old_content(&tx, &files, &home, days)?;
        let done = old.summary();
        for (id, project) in &old.tasks {
            tx.execute("DELETE FROM tasks WHERE id = ?1", [id])?;
            record(&tx, "task.deleted", *project, Some(*id))?;
        }
        service_plan_change::cancel_for_deleted(&tx)?;
        tx.commit()?;
        for file in &old.files {
            journal::remove_file(file);
        }
        self.prune_events()?;
        // The content is gone already. A busy database gets its space back at the next cleanup.
        self.conn.execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);").or_log("cleanup.compact");
        journal::info("cleanup", "", format!("{} cards, {} files, {} bytes", done.cards, done.files, done.bytes));
        Ok(done)
    }

    /// The data folder.
    pub(super) fn home(&self) -> &Path {
        self.files.parent().unwrap_or(&self.files)
    }
}

fn old_content(conn: &Connection, files: &Path, home: &Path, days: u32) -> Result<Old, Error> {
    let (tasks, cards) = old_tasks(conn, now() - i64::from(days) * 86_400)?;
    let gone: HashSet<i64> = tasks.iter().map(|t| t.0).collect();
    let mut old = Old { tasks, cards, files: Vec::new() };
    // The names that the cards use, and the names of the cards that go away.
    let (mut used, mut free) = (HashSet::new(), HashSet::new());
    for (task, name) in all_task_files(conn)? {
        if gone.contains(&task) {
            free.insert(name)
        } else {
            used.insert(name)
        };
    }
    for (path, name) in folder_files(files) {
        if !used.contains(&name) && (free.contains(&name) || !fresh(&path)) {
            old.files.push(path);
        }
    }
    old.files.extend(old_run_files(conn, &dispatch::runs_dir(home))?);
    Ok(old)
}

/// The archived cards that did not change their status after `before`, with their subtasks, and the
/// number of cards without the subtasks. A card stays while an agent, a worktree, a branch to delete
/// or a subtask that is not old needs it. It also stays while its parent or a card that waits on it
/// or on its plan (P-85) is not finished: the dispatcher checks that its branch is merged.
fn old_tasks(conn: &Connection, before: i64) -> Result<(Vec<(i64, i64)>, usize), Error> {
    let mut stmt = conn.prepare(&format!(
        "SELECT t.id, t.project_id, t.parent_id FROM tasks t WHERE t.status = 'archived' AND t.status_at < ?1 \
         AND NOT EXISTS (SELECT 1 FROM runs r WHERE r.task_id = t.id AND r.state IN {ACTIVE_RUNS}) \
         AND NOT EXISTS (SELECT 1 FROM merges m WHERE m.task_id = t.id AND m.delete_branch = 1) \
         AND NOT EXISTS (SELECT 1 FROM tasks w WHERE w.status NOT IN ('done', 'archived') AND (w.id = t.parent_id \
           OR w.id IN (SELECT d.task_id FROM task_deps d WHERE d.waits_on_id = t.id))) \
         AND NOT EXISTS (SELECT 1 FROM plan_deps d JOIN plans l ON l.id = d.plan_id \
           WHERE d.waits_on_id = t.plan_id AND {})",
        open_plan_sql!()
    ))?;
    let rows = stmt.query_map([before], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    let mut list: Vec<(i64, i64, Option<i64>)> = rows.collect::<Result<_, _>>()?;
    let mut stmt = conn.prepare("SELECT task_id, folder FROM card_worktrees WHERE folder IS NOT NULL")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
    let folders = rows.collect::<Result<Vec<_>, _>>()?;
    let busy: HashSet<i64> = folders.into_iter().filter(|(_, f)| Path::new(f).is_dir()).map(|(id, _)| id).collect();
    list.retain(|t| !busy.contains(&t.0));
    let old: HashSet<i64> = list.iter().map(|t| t.0).collect();
    let mut stmt = conn.prepare("SELECT id, parent_id FROM tasks WHERE parent_id IS NOT NULL")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
    let children = rows.collect::<Result<Vec<_>, _>>()?;
    let kept: HashSet<i64> =
        children.into_iter().filter(|(id, _)| !old.contains(id)).map(|(_, parent)| parent).collect();
    list.retain(|t| !kept.contains(&t.0));
    let cards = list.iter().filter(|t| t.2.is_none()).count();
    Ok((list.into_iter().map(|t| (t.0, t.1)).collect(), cards))
}

/// The files of the agents that ended. The name of a file is `<stem>.<extension>`.
fn old_run_files(conn: &Connection, runs: &Path) -> Result<Vec<PathBuf>, Error> {
    let list = folder_files(runs);
    if list.is_empty() {
        return Ok(Vec::new());
    }
    // The commands of all the processes. Without them, nothing tells which agent still works.
    let Some(commands) = platform::all_commands() else { return Ok(Vec::new()) };
    let mut stmt = conn.prepare(&format!("SELECT id FROM runs WHERE state IN {ACTIVE_RUNS}"))?;
    let active = stmt.query_map([], |r| Ok(format!("run-{}", r.get::<_, i64>(0)?)))?;
    let mut busy: HashSet<String> = active.collect::<Result<_, _>>()?;
    // The events of an ACP conversation have the name of the conversation, not of its run (P-80).
    // The human deletes the conversations of a project (P-89).
    let mut stmt = conn.prepare(
        "SELECT id FROM agent_sessions WHERE (acp = 1 AND ended_at IS NULL) OR (kind = 'chat' AND closed = 0)",
    )?;
    for id in stmt.query_map([], |r| r.get::<_, i64>(0))? {
        busy.insert(format!("acp-{}", id?));
    }
    for (path, _) in &list {
        let stem = stem(path);
        let session = stem.strip_prefix("session-").and_then(|id| id.parse().ok());
        let works = fresh(path)
            || commands.contains(&*platform::script_path(runs, &stem).to_string_lossy())
            || session.is_some_and(|id| run::session_alive(runs, id, 0))
            || dispatch::alive(runs, &stem);
        if works {
            busy.insert(stem);
        }
    }
    Ok(list.into_iter().map(|(path, _)| path).filter(|path| !busy.contains(&stem(path))).collect())
}

/// The files of the conversation `id` of a project.
pub(super) fn chat_files(home: &Path, id: i64) -> Vec<PathBuf> {
    let name = format!("acp-{id}");
    let list = folder_files(&dispatch::runs_dir(home)).into_iter().map(|(path, _)| path);
    list.filter(|path| stem(path) == name).collect()
}

fn stem(path: &Path) -> String {
    path.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

fn fresh(path: &Path) -> bool {
    let changed = path.metadata().and_then(|m| m.modified()).ok();
    changed.is_none_or(|at| at.elapsed().is_ok_and(|age| age < FRESH) || at.elapsed().is_err())
}

/// The files directly in `dir`, with their names. A symbolic link is not a file.
fn folder_files(dir: &Path) -> Vec<(PathBuf, String)> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let files = entries.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_file()));
    files.map(|e| (e.path(), e.file_name().to_string_lossy().into_owned())).collect()
}

/// The bytes of all the files in `dir`. It does not follow symbolic links.
fn folder_size(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    let size = |e: std::fs::DirEntry| match e.metadata() {
        Ok(m) if m.is_dir() => folder_size(&e.path()),
        Ok(m) if m.is_file() => m.len(),
        _ => 0,
    };
    entries.flatten().map(size).sum()
}
