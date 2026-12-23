//! The service layer. All reads and writes go through `Service`.
//!
//! Rules:
//! - Each write is one transaction.
//! - Each write records an event in the same transaction.
//! - The business rules live here, not in the GUI, MCP or CLI.

use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params, params_from_iter};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::filter::{Filter, Order, SortKey, WAITING_SQL};
use crate::model::*;
use crate::watch::Watch;
use crate::workflow::AgentChoice;
use crate::{Error, db, repo};

/// The time without a signal from the owner agent before the lease expires (2 hours).
pub const LEASE_SECS: i64 = 7_200;

#[path = "service_attachment.rs"]
mod service_attachment;
#[path = "service_code.rs"]
mod service_code;
#[path = "service_comment.rs"]
mod service_comment;
#[path = "service_event.rs"]
mod service_event;
#[path = "service_memory.rs"]
mod service_memory;
#[path = "service_merge.rs"]
mod service_merge;
#[path = "service_plan.rs"]
mod service_plan;
#[path = "service_project.rs"]
mod service_project;
#[path = "service_question.rs"]
mod service_question;
#[path = "service_schedule.rs"]
mod service_schedule;
#[path = "service_session.rs"]
mod service_session;
#[path = "service_storage.rs"]
mod service_storage;
#[path = "service_workflow.rs"]
mod service_workflow;
pub(crate) use service_attachment::guess_mime;
use service_attachment::*;
use service_code::*;
use service_comment::*;
use service_event::*;
pub use service_memory::{MAX_MEMORY_BYTES, MAX_NOTE_CHARS, MAX_PENDING_NOTES, Note, answer_note};
pub use service_merge::{CardBranch, CardMerge, CheckCommand, OldBranch};
use service_project::*;
pub use service_storage::{Cleanup, StorageUse};
pub(crate) use service_workflow::limit_text;

pub struct Service {
    conn: Connection,
    /// The `files/` directory of the attachments.
    files: PathBuf,
    /// `true` when `files` is temporary and goes away with the service (`open_in_memory`).
    own_files: bool,
}

impl Drop for Service {
    fn drop(&mut self) {
        if self.own_files {
            let _ = std::fs::remove_dir_all(&self.files);
        }
    }
}

/// The states of a run that still has work (P-32).
const ACTIVE_RUNS: &str = "('queued', 'starting', 'running', 'waiting')";

const TASK_COLUMNS: &str = "t.id, p.key, t.project_id, t.number, t.title, t.description, t.status, t.position, \
     t.priority, t.human_only, t.owner, t.created_by, t.created_at, t.updated_at, \
     (SELECT group_concat(tag, ' ') FROM (SELECT tag FROM task_tags WHERE task_id = t.id ORDER BY tag)), \
     (SELECT group_concat(ref, ' ') FROM (SELECT wp.key || '#' || w.number AS ref FROM task_deps d \
        JOIN tasks w ON w.id = d.waits_on_id JOIN projects wp ON wp.id = w.project_id \
        WHERE d.task_id = t.id ORDER BY wp.key, w.number)), \
     (SELECT count(*) FROM comments c WHERE c.task_id = t.id), \
     t.status_at, t.steps, t.lease_at, \
     (SELECT added || ' ' || removed || ' ' || (check_secs IS NOT NULL) FROM code_rounds WHERE task_id = t.id ORDER BY round DESC LIMIT 1), \
     (SELECT pp.key || '#' || pt.number FROM tasks pt JOIN projects pp ON pp.id = pt.project_id WHERE pt.id = t.parent_id), \
     (SELECT count(*) FROM tasks c WHERE c.parent_id = t.id), \
     (SELECT count(*) FROM tasks c WHERE c.parent_id = t.id AND c.status IN ('done', 'archived')), \
     CASE WHEN t.status = 'doing' THEN (SELECT substr(l.body, 1, 200) FROM work_log l WHERE l.task_id = t.id ORDER BY l.id DESC LIMIT 1) END, \
     t.agent, t.model, t.effort, t.profile";

/// The SQL that gives the board order: status, then position.
const BOARD_ORDER: &str = "ORDER BY CASE t.status WHEN 'backlog' THEN 0 WHEN 'todo' THEN 1 WHEN 'doing' THEN 2 \
     WHEN 'awaiting_human' THEN 3 WHEN 'review' THEN 4 WHEN 'done' THEN 5 ELSE 6 END, t.position, t.id";

/// The SQL that gives the order of `sort:`.
fn order_sql(order: &Order) -> String {
    let dir = if order.desc { "DESC" } else { "ASC" };
    match order.key {
        SortKey::Updated => format!("ORDER BY t.updated_at {dir}, t.id"),
        SortKey::Created => format!("ORDER BY t.created_at {dir}, t.id"),
        SortKey::Priority => format!("ORDER BY COALESCE(t.priority, 2) {dir}, t.id"),
        SortKey::Id => format!("ORDER BY t.id {dir}"),
    }
}

/// Sorts tasks in Rust with the order of `sort:`.
fn sort_tasks(tasks: &mut [Task], order: &Order) {
    tasks.sort_by(|a, b| {
        let mut cmp = match order.key {
            SortKey::Updated => a.updated_at.cmp(&b.updated_at),
            SortKey::Created => a.created_at.cmp(&b.created_at),
            SortKey::Priority => a.effective_priority().cmp(&b.effective_priority()),
            SortKey::Id => a.id.cmp(&b.id),
        };
        if order.desc {
            cmp = cmp.reverse();
        }
        cmp.then(a.id.cmp(&b.id))
    });
}

fn task_from_row(r: &Row) -> rusqlite::Result<Task> {
    let key: String = r.get(1)?;
    let number: i64 = r.get(3)?;
    // The latest code round: `added removed checked`, for example `12 3 1`.
    let code: Option<String> = r.get(20)?;
    let status = r.get_ref(6)?.as_str()?;
    let split = |v: Option<String>| -> Vec<String> {
        v.map(|s| s.split(' ').filter(|x| !x.is_empty()).map(String::from).collect()).unwrap_or_default()
    };
    Ok(Task {
        id: r.get(0)?,
        reference: format!("{key}#{number}"),
        project: key,
        project_id: r.get(2)?,
        number,
        title: r.get(4)?,
        description: r.get(5)?,
        status: Status::parse(status).unwrap_or(Status::Todo),
        position: r.get(7)?,
        priority: r.get::<_, Option<i64>>(8)?.map(|p| p as u8),
        human: r.get(9)?,
        owner: r.get(10)?,
        created_by: r.get(11)?,
        created_at: r.get(12)?,
        updated_at: r.get(13)?,
        tags: split(r.get(14)?),
        waits_on: split(r.get(15)?),
        steps: r.get::<_, String>(18).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default(),
        waiting: false,
        comments: r.get(16)?,
        status_at: r.get(17)?,
        lease_at: r.get(19)?,
        code_stat: code.as_deref().and_then(|s| {
            let mut parts = s.split(' ');
            Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
        }),
        checked: code.as_deref().is_some_and(|s| s.ends_with(" 1")),
        parent: r.get(21)?,
        children: (r.get(23)?, r.get(22)?),
        last_log: r.get(24)?,
        agent: match r.get(25)? {
            Some(agent) => Some(AgentChoice { agent, model: r.get(26)?, effort: r.get(27)?, profile: r.get(28)? }),
            None => None,
        },
    })
}

/// The waiting flag uses one extra column so the main column list stays simple.
fn select_tasks(where_sql: &str, order: &str) -> String {
    format!(
        "SELECT {TASK_COLUMNS}, {WAITING_SQL} FROM tasks t JOIN projects p ON p.id = t.project_id \
         WHERE {where_sql} {order}"
    )
}

fn state_row(r: &Row) -> rusqlite::Result<TaskState> {
    let status = r.get_ref(1)?.as_str()?;
    Ok(TaskState {
        reference: r.get(0)?,
        status: Status::parse(status)
            .map_err(|e| rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Text, Box::new(e)))?,
        owner: r.get(2)?,
        lease_at: r.get(3)?,
    })
}

fn task_row(r: &Row) -> rusqlite::Result<Task> {
    let mut t = task_from_row(r)?;
    t.waiting = r.get(29)?;
    Ok(t)
}

/// The values of the first column that `sql` selects. `sql` has one `i64` parameter.
fn column<T: rusqlite::types::FromSql>(conn: &Connection, sql: &str, id: i64) -> Result<Vec<T>, Error> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([id], |r| r.get::<_, T>(0))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

fn priority_text(priority: Option<u8>) -> String {
    priority.map_or_else(|| "none".to_string(), |p| format!("P{p}"))
}

fn owner_text(owner: Option<&str>) -> String {
    owner.unwrap_or("none").to_string()
}

fn tags_text(tags: &[String]) -> String {
    if tags.is_empty() { "none".to_string() } else { tags.join(", ") }
}

fn clean_tags(tags: &[String]) -> Vec<String> {
    let mut out: Vec<String> = tags
        .iter()
        .flat_map(|t| t.split([',', ' ']))
        .map(|t| t.trim().replace('#', "").to_lowercase())
        .filter(|t| !t.is_empty())
        .collect();
    out.sort();
    out.dedup();
    out
}

static FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

fn check_priority(priority: Option<u8>) -> Result<(), Error> {
    if let Some(p) = priority
        && p > 3
    {
        return Err(Error::Invalid(format!("unknown priority 'P{p}'; use P0, P1, P2 or P3")));
    }
    Ok(())
}

/// The limits of the title, the description, the tags and the steps of a task.
fn check_task_text(title: &str, description: &str, tags: &[String], steps: &[Step]) -> Result<(), Error> {
    for (field, text) in [("title", title), ("description", description)] {
        if text.len() > MAX_TEXT_BYTES {
            return Err(Error::Invalid(format!("{field} is larger than 16 KiB")));
        }
    }
    if let Some(tag) = tags.iter().find(|tag| tag.len() > MAX_TAG_BYTES) {
        return Err(Error::Invalid(format!("tag '{tag}' is longer than 64 bytes")));
    }
    if steps.len() > MAX_STEPS {
        return Err(Error::Invalid("a task has at most 500 steps".into()));
    }
    Ok(())
}

/// The checks of a new task that need no database.
fn check_new_task(new: &NewTask) -> Result<(), Error> {
    if new.title.trim().is_empty() {
        return Err(Error::Invalid("title cannot be empty".into()));
    }
    check_priority(new.priority)?;
    check_task_text(new.title.trim(), &new.description, &clean_tags(&new.tags), &new.steps)
}

/// Saves the agent of a card. `None`: the workflow selects it.
fn set_task_agent(tx: &Transaction, id: i64, choice: Option<&AgentChoice>) -> Result<(), Error> {
    let c = choice.cloned().unwrap_or_default();
    tx.execute(
        "UPDATE tasks SET agent = ?1, model = ?2, effort = ?3, profile = ?4 WHERE id = ?5",
        params![choice.map(|c| &c.agent), c.model, c.effort, c.profile, id],
    )?;
    Ok(())
}

/// Creates a task in the transaction of the caller. Call `check_new_task` first.
fn create_task_tx(tx: &Transaction, actor: &Actor, project_key: &str, new: NewTask) -> Result<Task, Error> {
    let title = new.title.trim();
    let status = new.status.unwrap_or(Status::Todo);
    if matches!(actor, Actor::Agent(_)) && !matches!(status, Status::Backlog | Status::Todo) {
        return Err(Error::Forbidden("agents create tasks only in backlog or todo".into()));
    }
    let tags = clean_tags(&new.tags);
    let ts = now();
    let project = find_project(tx, project_key)?;
    if project.archived {
        return Err(Error::Invalid(format!("project '{}' is archived", project.key)));
    }
    let dep_ids = new.waits_on.iter().map(|r| find_task_id(tx, r)).collect::<Result<Vec<_>, _>>()?;
    let parent_id = match new.parent.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
        Some(r) => Some(check_parent(tx, None, project.id, r)?),
        None => None,
    };
    let number: i64 = tx.query_row(
        "UPDATE projects SET next_number = next_number + 1 WHERE id = ?1 RETURNING next_number - 1",
        [project.id],
        |r| r.get(0),
    )?;
    let position = next_position(tx, project.id, status)?;
    let steps = serde_json::to_string(&new.steps).map_err(|e| Error::Invalid(e.to_string()))?;
    tx.execute(
        "INSERT INTO tasks (project_id, number, title, description, status, position, priority, human_only,
                                created_by, created_at, updated_at, status_at, steps, parent_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10, ?10, ?11, ?12)",
        params![
            project.id,
            number,
            title,
            new.description,
            status.as_str(),
            position,
            new.priority,
            new.human,
            actor.name(),
            ts,
            steps,
            parent_id
        ],
    )?;
    let id = tx.last_insert_rowid();
    for tag in &tags {
        tx.execute("INSERT INTO task_tags (task_id, tag) VALUES (?1, ?2)", params![id, tag])?;
    }
    // Only a new subtask can close a cycle: its parent waits on it. The error drops the transaction.
    if parent_id.is_some()
        && let Some(message) = cycle(tx, &format!("{}#{number}", project.key), id, parent_id, &dep_ids)?
    {
        return Err(Error::Invalid(message));
    }
    for dep in dep_ids {
        tx.execute("INSERT OR IGNORE INTO task_deps (task_id, waits_on_id) VALUES (?1, ?2)", params![id, dep])?;
    }
    record(tx, "task.created", project.id, Some(id))?;
    load_task(tx, id)
}

fn find_task_id(conn: &Connection, reference: &str) -> Result<i64, Error> {
    let (key, number) = parse_reference(reference)?;
    let key = key.trim().to_lowercase();
    conn.query_row(
        "SELECT t.id FROM tasks t JOIN projects p ON p.id = t.project_id WHERE p.key = ?1 AND t.number = ?2",
        params![key, number],
        |r| r.get(0),
    )
    .optional()?
    .ok_or_else(|| Error::NotFound(format!("no task {reference}")))
}

/// The error of a dependency cycle: a task that the task `reference` waits on (`waits_on`) reaches a
/// task that waits on the task again. A parent waits on its subtasks (P-30), so `parent` waits on
/// the task. `None` when there is no cycle.
fn cycle(
    conn: &Connection,
    reference: &str,
    task_id: i64,
    parent: Option<i64>,
    waits_on: &[i64],
) -> Result<Option<String>, Error> {
    let mut stmt = conn.prepare_cached(
        "SELECT p.key || '#' || t.number, w.waits_on_id FROM tasks t JOIN projects p ON p.id = t.project_id \
         JOIN (SELECT task_id, waits_on_id FROM task_deps WHERE task_id = ?1 \
               UNION SELECT parent_id, id FROM tasks WHERE parent_id = ?1 AND id <> ?2) w ON w.task_id = t.id",
    )?;
    if let Some(id) = parent
        && waits_on.contains(&id)
    {
        return Ok(Some(format!("{} already waits on {reference}", load_task(conn, id)?.reference)));
    }
    let mut seen: HashSet<i64> = waits_on.iter().copied().collect();
    let mut queue: VecDeque<i64> = waits_on.iter().copied().collect();
    while let Some(id) = queue.pop_front() {
        let deps: Vec<(String, i64)> =
            stmt.query_map([id, task_id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        // The query skips the parent of the task in the database: a write can change it.
        if let Some(parent) = parent
            && deps.iter().any(|(_, waits_on_id)| *waits_on_id == parent)
        {
            return Ok(Some(format!("{} already waits on {reference}", load_task(conn, parent)?.reference)));
        }
        // The task `id` closes the cycle: it waits on the task again.
        if let Some((from, _)) = deps.iter().find(|(_, waits_on_id)| *waits_on_id == task_id) {
            return Ok(Some(format!("{from} already waits on {reference}")));
        }
        for (_, waits_on_id) in deps {
            if seen.insert(waits_on_id) {
                queue.push_back(waits_on_id);
            }
        }
    }
    Ok(None)
}

/// The references of the tasks in `ids` that are not finished.
fn open_refs(conn: &Connection, ids: &[i64]) -> Result<Vec<String>, Error> {
    let mut stmt = conn.prepare_cached(
        "SELECT p.key || '#' || t.number FROM tasks t JOIN projects p ON p.id = t.project_id \
         WHERE t.id = ?1 AND t.status NOT IN ('done', 'archived')",
    )?;
    let mut refs = Vec::new();
    for id in ids {
        let reference: Option<String> = stmt.query_row([id], |r| r.get(0)).optional()?;
        if let Some(reference) = reference {
            refs.push(reference);
        }
    }
    Ok(refs)
}

/// The tasks that wait on `task_id`, in board order.
fn load_blocks(conn: &Connection, task_id: i64) -> Result<Vec<Blocked>, Error> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT p.key || '#' || t.number, t.status FROM task_deps d JOIN tasks t ON t.id = d.task_id \
         JOIN projects p ON p.id = t.project_id WHERE d.waits_on_id = ?1 {BOARD_ORDER}"
    ))?;
    let rows = stmt.query_map([task_id], |r| {
        let status: String = r.get(1)?;
        Ok(Blocked { reference: r.get(0)?, status: Status::parse(&status).unwrap_or(Status::Todo) })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn load_task(conn: &Connection, id: i64) -> Result<Task, Error> {
    let mut stmt = conn.prepare_cached(&select_tasks("t.id = ?1", ""))?;
    Ok(stmt.query_row([id], task_row)?)
}

fn find_task(conn: &Connection, reference: &str) -> Result<Task, Error> {
    load_task(conn, find_task_id(conn, reference)?)
}

/// The changes of `task_id` from `update_task`, newest first.
fn load_changes(conn: &Connection, task_id: i64) -> Result<Vec<TaskChange>, Error> {
    let mut stmt = conn.prepare_cached(
        "SELECT field, old_value, new_value, actor_kind, actor_name, created_at FROM task_changes
         WHERE task_id = ?1 ORDER BY id DESC",
    )?;
    let rows = stmt.query_map([task_id], |r| {
        Ok(TaskChange {
            field: r.get(0)?,
            old_value: r.get(1)?,
            new_value: r.get(2)?,
            actor_kind: r.get(3)?,
            actor_name: r.get(4)?,
            created_at: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn next_position(conn: &Connection, project_id: i64, status: Status) -> Result<f64, Error> {
    Ok(conn.query_row(
        "SELECT COALESCE(MAX(position), 0) + 1 FROM tasks WHERE project_id = ?1 AND status = ?2",
        params![project_id, status.as_str()],
        |r| r.get(0),
    )?)
}

fn check_agent_move(conn: &Connection, task: &Task, me: &str, to: Status) -> Result<(), Error> {
    if let Some(owner) = &task.owner
        && owner != me
    {
        return Err(Error::Forbidden(format!("{} belongs to {owner}", task.reference)));
    }
    match to {
        Status::AwaitingHuman => Err(Error::Invalid("use ask_human to wait for a human decision".into())),
        Status::Done | Status::Archived => {
            let p = find_project(conn, &task.project)?;
            if p.agents_can_finish {
                Ok(())
            } else {
                Err(Error::Forbidden(format!("agents cannot finish tasks in project '{}'; use status review", p.key)))
            }
        }
        Status::Doing if task.human => Err(Error::Forbidden(format!("{} is for humans only", task.reference))),
        Status::Doing if task.waiting => Err(Error::Forbidden(waiting_text(task))),
        _ => Ok(()),
    }
}

/// The error text of a waiting task: the open `waits_on` tasks and the open subtasks (rule 6, P-30).
fn waiting_text(task: &Task) -> String {
    let mut reasons = Vec::new();
    if !task.waits_on.is_empty() {
        reasons.push(format!("waits on {}", task.waits_on.join(", ")));
    }
    let (done, total) = task.children;
    if done < total {
        reasons.push(format!("has open subtasks ({done}/{total} done)"));
    }
    format!("{} {}", task.reference, reasons.join(" and "))
}

/// Checks the new parent `parent_ref` of the task `task_id` in project `project_id` (P-30) and
/// returns the ID of the parent. `task_id` is `None` for a new task.
fn check_parent(conn: &Connection, task_id: Option<i64>, project_id: i64, parent_ref: &str) -> Result<i64, Error> {
    let parent = find_task(conn, parent_ref)?;
    if parent.project_id != project_id {
        let key: String = conn.query_row("SELECT key FROM projects WHERE id = ?1", [project_id], |r| r.get(0))?;
        return Err(Error::Invalid(format!("the parent must be in project '{key}'")));
    }
    if Some(parent.id) == task_id {
        return Err(Error::Invalid("a task cannot be its own parent".into()));
    }
    if parent.parent.is_some() {
        return Err(Error::Invalid(format!("{} is a subtask; a subtask cannot have subtasks", parent.reference)));
    }
    if let Some(id) = task_id {
        let children: i64 = conn.query_row("SELECT count(*) FROM tasks WHERE parent_id = ?1", [id], |r| r.get(0))?;
        if children > 0 {
            let task = load_task(conn, id)?;
            return Err(Error::Invalid(format!(
                "{} has subtasks; a task with subtasks cannot have a parent",
                task.reference
            )));
        }
    }
    Ok(parent.id)
}

/// The text of a parent for the task history: the reference or `none`.
fn parent_text(parent: Option<&str>) -> String {
    parent.unwrap_or("none").to_string()
}

impl Service {
    /// Starts a write transaction. `IMMEDIATE` takes the write lock first, so
    /// the checks inside the transaction see the same data as the writes.
    fn write(&mut self) -> Result<Write<'_>, Error> {
        Write::new(self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?)
    }

    /// Opens the default database (`~/.kartaro/kartaro.db`).
    pub fn open_default() -> Result<Service, Error> {
        Service::open(&db::default_db_path())
    }

    pub fn open(path: &Path) -> Result<Service, Error> {
        let files = db::files_dir(path);
        Ok(Service { conn: db::open(path)?, files, own_files: false })
    }

    /// A service with a database in memory. The `files/` directory is temporary and goes away
    /// with the service.
    pub fn open_in_memory() -> Result<Service, Error> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let files = std::env::temp_dir().join(format!(
            "kartaro-memory-files-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        Ok(Service { conn: db::open_in_memory()?, files, own_files: true })
    }

    /// The tags in use in the project `project_id`, or in all visible projects when `None`.
    pub fn tags(&self, project_id: Option<i64>) -> Result<Vec<String>, Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT DISTINCT g.tag FROM task_tags g
             JOIN tasks t ON t.id = g.task_id
             JOIN projects p ON p.id = t.project_id
             WHERE (?1 IS NULL OR t.project_id = ?1) AND (?1 IS NOT NULL OR p.archived = 0)
             ORDER BY g.tag",
        )?;
        let rows = stmt.query_map([project_id], |r| r.get(0))?;
        Ok(rows.collect::<Result<Vec<String>, _>>()?)
    }

    /// The owners in use in the project `project_id`, or in all visible projects when `None`.
    pub fn owners(&self, project_id: Option<i64>) -> Result<Vec<String>, Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT DISTINCT t.owner FROM tasks t
             JOIN projects p ON p.id = t.project_id
             WHERE t.owner IS NOT NULL
               AND (?1 IS NULL OR t.project_id = ?1)
               AND (?1 IS NOT NULL OR p.archived = 0)
             ORDER BY t.owner",
        )?;
        let rows = stmt.query_map([project_id], |r| r.get(0))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// The agent names of the board: owners and authors with kind `agent`, without repetition
    /// and without the human (G-46).
    pub fn agents(&self) -> Result<Vec<String>, Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT name FROM (
               SELECT DISTINCT owner AS name FROM tasks WHERE owner IS NOT NULL AND owner <> 'human'
               UNION
               SELECT DISTINCT author AS name FROM comments WHERE author_kind = 'agent' AND author <> 'human'
               UNION
               SELECT DISTINCT actor_name AS name FROM task_changes WHERE actor_kind = 'agent' AND actor_name <> 'human'
               UNION
               SELECT DISTINCT author AS name FROM work_log WHERE author_kind = 'agent' AND author <> 'human'
             ) ORDER BY name",
        )?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn task(&self, reference: &str) -> Result<Task, Error> {
        find_task(&self.conn, reference)
    }

    /// Loads a task by its row ID, for example from an event.
    pub fn task_by_id(&self, id: i64) -> Result<Option<Task>, Error> {
        match load_task(&self.conn, id) {
            Ok(t) => Ok(Some(t)),
            Err(Error::Db(rusqlite::Error::QueryReturnedNoRows)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn task_detail(&self, reference: &str) -> Result<TaskDetail, Error> {
        let task = self.task(reference)?;
        let comment_list = load_comments(&self.conn, task.id)?;
        let blocks = load_blocks(&self.conn, task.id)?;
        let changes = load_changes(&self.conn, task.id)?;
        let logs = load_logs(&self.conn, task.id)?;
        let attachments = load_attachments(&self.conn, task.id, &self.files)?;
        let rounds = load_rounds(&self.conn, task.id, &self.files)?;
        let subtasks = if task.children.1 > 0 {
            self.list_tasks(Some(task.project_id), &format!("parent:{}", task.reference), None)?
        } else {
            Vec::new()
        };
        let runs = self.runs(task.id)?;
        let plan = service_plan::load_plan_context(&self.conn, task.id)?;
        let spent = self.run_spent(task.id)?;
        let total_spent = self.card_spent(task.id)?;
        let conversation = self.last_session(crate::SessionOwner::Task(task.id))?;
        Ok(TaskDetail {
            task,
            comment_list,
            blocks,
            changes,
            logs,
            attachments,
            rounds,
            subtasks,
            runs,
            plan,
            spent,
            total_spent,
            conversation,
        })
    }

    /// The open questions of the agents in all projects, newest question first (G-64).
    /// A task is in the list only when it waits for a decision and its question has no answer.
    /// `query` is the search syntax, for example a word of the title.
    pub fn inbox(&self, query: &str) -> Result<Vec<InboxItem>, Error> {
        // Alone, a query with `OR` at its start or its end is an error. With the status term, it is not.
        Filter::parse(query)?;
        let tasks = self.list_tasks(None, &format!("status:awaiting_human {query}"), None)?;
        let mut items = Vec::new();
        if tasks.is_empty() {
            return Ok(items);
        }
        // One query loads the questions and the answers of all the tasks.
        let marks = vec!["?"; tasks.len()].join(",");
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {COMMENT_COLUMNS} WHERE c.task_id IN ({marks}) AND c.kind IN ('question', 'answer') ORDER BY c.id"
        ))?;
        let ids = tasks.iter().map(|t| t.id);
        let rows = stmt.query_map(params_from_iter(ids), |r| Ok((comment_row(r)?, r.get::<_, i64>(14)?)))?;
        let mut by_task: HashMap<i64, Vec<Comment>> = HashMap::new();
        for row in rows {
            let (comment, task_id) = row?;
            by_task.entry(task_id).or_default().push(comment);
        }
        for task in tasks {
            let comments = by_task.remove(&task.id).unwrap_or_default();
            if let Some(question) = open_question(task.status, &comments) {
                items.push(InboxItem { task, question: question.clone() });
            }
        }
        items.sort_by_key(|i| std::cmp::Reverse(i.question.id));
        Ok(items)
    }

    /// The number of open questions of the agents in all projects (G-64).
    /// It uses one query and loads no task or comment.
    pub fn inbox_count(&self) -> Result<usize, Error> {
        let count: i64 = self.conn.query_row(
            "SELECT count(*) FROM tasks t JOIN projects p ON p.id = t.project_id
             WHERE p.archived = 0 AND t.status = 'awaiting_human'
               AND EXISTS (
                 SELECT 1 FROM comments q
                 WHERE q.task_id = t.id AND q.kind = 'question'
                   AND q.id = (SELECT MAX(id) FROM comments WHERE task_id = t.id AND kind = 'question')
                   AND q.data IS NOT NULL AND q.data != '[]'
                   AND NOT EXISTS (
                     SELECT 1 FROM comments a WHERE a.task_id = t.id AND a.kind = 'answer' AND a.id > q.id
                   )
               )",
            [],
            |r| r.get(0),
        )?;
        Ok(count as usize)
    }

    /// Marks the task as seen by the human. The unread dot goes out (G-43).
    pub fn mark_seen(&mut self, reference: &str) -> Result<(), Error> {
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        tx.execute("UPDATE tasks SET seen_at = ?1 WHERE id = ?2", params![now(), task.id])?;
        record(&tx, "seen", task.project_id, Some(task.id))?;
        tx.commit()?;
        Ok(())
    }

    /// The IDs of the tasks with unseen agent changes, comments, or work log lines (G-43).
    pub fn unread(&self, project_id: i64) -> Result<HashSet<i64>, Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT t.id FROM tasks t
             WHERE t.project_id = ?1 AND (
               EXISTS (SELECT 1 FROM task_changes c
                       WHERE c.task_id = t.id AND c.actor_kind = 'agent'
                         AND (t.seen_at IS NULL OR c.created_at > t.seen_at))
               OR EXISTS (SELECT 1 FROM comments m
                          WHERE m.task_id = t.id AND m.author_kind = 'agent'
                            AND (t.seen_at IS NULL OR m.created_at > t.seen_at))
               OR EXISTS (SELECT 1 FROM work_log l
                          WHERE l.task_id = t.id AND l.author_kind = 'agent'
                            AND (t.seen_at IS NULL OR l.created_at > t.seen_at))
             )",
        )?;
        let rows = stmt.query_map([project_id], |r| r.get::<_, i64>(0))?;
        Ok(rows.collect::<Result<HashSet<_>, _>>()?)
    }

    /// The recent activity of the agents: changes and comments, newest first (G-44).
    pub fn activity(&self, limit: usize) -> Result<Vec<ActivityItem>, Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT kind, reference, project, title, author, field, old_value, new_value, status, created_at
             FROM (
               SELECT CASE WHEN c.field = 'status' THEN 'moved' ELSE 'changed' END AS kind,
                      p.key || '#' || t.number AS reference, p.key AS project, t.title,
                      c.actor_name AS author, c.field AS field, c.old_value, c.new_value,
                      t.status AS status, c.created_at, c.id AS source_id
               FROM task_changes c JOIN tasks t ON t.id = c.task_id JOIN projects p ON p.id = t.project_id
               WHERE c.actor_kind = 'agent'
               UNION ALL
               SELECT CASE m.kind WHEN 'question' THEN 'question' WHEN 'answer' THEN 'answer' ELSE 'comment' END,
                      p.key || '#' || t.number, p.key, t.title,
                      m.author, '' AS field, '' AS old_value, '' AS new_value,
                      t.status, m.created_at, m.id
               FROM comments m JOIN tasks t ON t.id = m.task_id JOIN projects p ON p.id = t.project_id
               WHERE m.author_kind = 'agent'
             )
             ORDER BY created_at DESC, source_id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit as i64], |r| {
            let status: String = r.get(8)?;
            Ok(ActivityItem {
                kind: r.get(0)?,
                reference: r.get(1)?,
                project: r.get(2)?,
                title: r.get(3)?,
                author: r.get(4)?,
                field: r.get(5)?,
                old_value: r.get(6)?,
                new_value: r.get(7)?,
                status: Status::parse(&status).unwrap_or(Status::Todo),
                created_at: r.get(9)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Lists tasks that match `query`. `project_id = None` means all projects.
    /// The order is board order (status, then position), or the `sort:` order of the query.
    /// `limit` is the maximum number of tasks.
    pub fn list_tasks(&self, project_id: Option<i64>, query: &str, limit: Option<usize>) -> Result<Vec<Task>, Error> {
        if limit == Some(0) {
            return Err(Error::Invalid("limit must be 1 or more".into()));
        }
        let filter = self.task_filter(project_id, query)?;
        // SQLite sorts only when it must cut the list. Its sort buffer costs more than a sort here.
        let sql_order = if limit.is_some() {
            match &filter.order {
                Some(order) => order_sql(order),
                None => BOARD_ORDER.to_string(),
            }
        } else {
            String::new()
        };
        // SQLite takes a signed 64-bit limit.
        let limit = limit.map(|n| format!(" LIMIT {}", n.min(i64::MAX as usize))).unwrap_or_default();
        let mut stmt = self.conn.prepare(&format!("{}{limit}", select_tasks(&filter.sql, &sql_order)))?;
        let rows = stmt.query_map(params_from_iter(filter.params.iter()), task_row)?;
        let mut tasks = rows.collect::<Result<Vec<_>, _>>()?;
        if sql_order.is_empty() {
            match &filter.order {
                Some(order) => sort_tasks(&mut tasks, order),
                // The board order ends with the id, as `BOARD_ORDER`.
                None => tasks.sort_by(|a, b| {
                    a.status
                        .index()
                        .cmp(&b.status.index())
                        .then(a.position.total_cmp(&b.position))
                        .then(a.id.cmp(&b.id))
                }),
            }
        }
        Ok(tasks)
    }

    /// Returns the number of tasks that match `query`. `project_id = None` means all projects.
    pub fn count_tasks(&self, project_id: Option<i64>, query: &str) -> Result<usize, Error> {
        let filter = self.task_filter(project_id, query)?;
        let sql = format!("SELECT count(*) FROM tasks t JOIN projects p ON p.id = t.project_id WHERE {}", filter.sql);
        let count: i64 = self.conn.query_row(&sql, params_from_iter(filter.params.iter()), |r| r.get(0))?;
        Ok(count as usize)
    }

    /// The filter of a task list: the tasks that match `query`, in one project when `project_id` is set.
    /// Without a project, the tasks of archived projects are left out.
    fn task_filter(&self, project_id: Option<i64>, query: &str) -> Result<Filter, Error> {
        let mut filter = Filter::parse(query)?;
        if let Some(pid) = project_id {
            filter.params.push(pid.into());
            filter.sql = format!("t.project_id = ?{} AND ({})", filter.params.len(), filter.sql);
        } else {
            filter.sql = format!("p.archived = 0 AND ({})", filter.sql);
        }
        Ok(filter)
    }

    /// The state of each open task in a project that is not archived, for the sounds of the
    /// GUI (G-42). It reads no title, description or tag, so it costs less than `list_tasks`.
    pub fn open_task_states(&self) -> Result<Vec<TaskState>, Error> {
        let filter = self.task_filter(None, "is:open")?;
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT p.key || '#' || t.number, t.status, t.owner, t.lease_at \
             FROM tasks t JOIN projects p ON p.id = t.project_id WHERE {}",
            filter.sql
        ))?;
        let rows = stmt.query_map(params_from_iter(filter.params.iter()), state_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn create_task(&mut self, actor: &Actor, project_key: &str, new: NewTask) -> Result<Task, Error> {
        actor.check()?;
        check_new_task(&new)?;
        let tx = self.write()?;
        let task = create_task_tx(&tx, actor, project_key, new)?;
        tx.commit()?;
        Ok(task)
    }

    /// Changes a task and adds an optional comment in one transaction.
    pub fn update_task(&mut self, actor: &Actor, reference: &str, up: TaskUpdate) -> Result<Task, Error> {
        self.update_task_with_files(actor, reference, up, &[])
    }

    /// Adds the tag to the task when `on` is `true`, or removes it. The tag has the same clean-up
    /// as in `update_task`. The read of the tags and the write are in one transaction, so a
    /// change of the tags that starts at the same time is not lost. When the task has the tag
    /// already (or does not have it), the task does not change and no event is recorded.
    pub fn toggle_tag(&mut self, actor: &Actor, reference: &str, tag: &str, on: bool) -> Result<Task, Error> {
        let mut cleaned = clean_tags(&[tag.to_string()]);
        if cleaned.len() != 1 {
            return Err(Error::Invalid("give one tag".into()));
        }
        let tag = cleaned.swap_remove(0);
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        let mut tags = task.tags.clone();
        if on {
            tags.push(tag);
        } else {
            tags.retain(|t| t != &tag);
        }
        tags.sort();
        tags.dedup();
        let task = if tags == task.tags {
            task
        } else {
            let up = TaskUpdate { tags: Some(tags), ..Default::default() };
            update_task_tx(&tx, actor, reference, up)?
        };
        tx.commit()?;
        Ok(task)
    }

    /// The current task and the ID of its last status change, in one read.
    pub fn status_checkpoint(&self, reference: &str) -> Result<(Task, i64), Error> {
        let tx = self.conn.unchecked_transaction()?;
        let task = find_task(&tx, reference)?;
        let cursor = tx.query_row(
            "SELECT COALESCE(MAX(id), 0) FROM task_changes WHERE task_id = ?1 AND field = 'status'",
            [task.id],
            |row| row.get(0),
        )?;
        tx.commit()?;
        Ok((task, cursor))
    }

    /// The target status of the first change after the checkpoint.
    pub fn status_after(&self, task_id: i64, cursor: i64) -> Result<Option<Status>, Error> {
        let status: Option<String> = self.conn.query_row(
            "SELECT new_value FROM task_changes WHERE task_id = ?1 AND id > ?2 AND field = 'status' ORDER BY id LIMIT 1",
            params![task_id, cursor], |row| row.get(0),
        ).optional()?;
        status.as_deref().map(Status::parse).transpose()
    }

    /// Places a card before another card, or at the end of its project column.
    pub fn place_task(&mut self, reference: &str, status: Status, before: Option<&str>) -> Result<Task, Error> {
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        let anchor = before.map(|reference| find_task(&tx, reference)).transpose()?;
        if anchor.as_ref().is_some_and(|anchor| {
            task.id == anchor.id || anchor.project_id != task.project_id || anchor.status != status
        }) {
            return Err(Error::Invalid("the target card is not in the destination column".into()));
        }
        let mut rows = {
            let mut stmt = tx.prepare(
                "SELECT id, position FROM tasks WHERE project_id = ?1 AND status = ?2 AND id != ?3
                 ORDER BY position, id",
            )?;
            stmt.query_map(params![task.project_id, status.as_str(), task.id], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?
        };
        let index = anchor.and_then(|anchor| rows.iter().position(|(id, _)| *id == anchor.id)).unwrap_or(rows.len());
        let upper = rows.get(index).map(|(_, rank)| *rank);
        let lower = index.checked_sub(1).map(|i| rows[i].1);
        let mut position = match (lower, upper) {
            (Some(low), Some(high)) => low / 2. + high / 2.,
            (Some(low), None) => low + 1.,
            (None, Some(high)) => high - 1.,
            (None, None) => 0.,
        };
        if !position.is_finite()
            || upper.is_some_and(|high| position >= high)
            || lower.is_some_and(|low| position <= low)
        {
            for (i, (id, rank)) in rows.iter_mut().enumerate() {
                *rank = i as f64;
                tx.execute("UPDATE tasks SET position = ?1 WHERE id = ?2", params![*rank, *id])?;
            }
            position = index as f64 - 0.5;
        }
        let up = TaskUpdate { status: Some(status), position: Some(position), ..Default::default() };
        let task = update_task_tx(&tx, &Actor::Human, reference, up)?;
        tx.commit()?;
        Ok(task)
    }

    /// Changes a task and attaches the `files` (display name, bytes) in one transaction.
    /// The caller reads each file with [`Service::read_attachment`] before it takes a lock, so
    /// the lock does not wait for the disk. A bad change leaves the task and the files as they
    /// are.
    pub fn update_task_with_files(
        &mut self,
        actor: &Actor,
        reference: &str,
        mut up: TaskUpdate,
        files: &[(String, Vec<u8>)],
    ) -> Result<Task, Error> {
        actor.check()?;
        if !up.is_empty() {
            check_update(&up)?;
        } else if files.is_empty() {
            return Err(Error::Invalid("nothing to change".into()));
        }
        for (name, bytes) in files {
            check_attachment(name, bytes)?;
        }
        let code_files = self.write_code_images(&mut up)?;
        let mut written = Vec::with_capacity(files.len());
        // The files go to disk before the transaction. The write lock does not wait for the disk.
        let result = (|| -> Result<Task, Error> {
            for (name, bytes) in files {
                let name = name.trim();
                let mime = guess_mime(name);
                let size = bytes.len() as i64;
                let file = self.write_file(name, bytes)?;
                written.push((file, name.to_string(), mime, size));
            }
            let tx = self.write()?;
            // Files without a change need no update.
            let task =
                if up.is_empty() { find_task(&tx, reference)? } else { update_task_tx(&tx, actor, reference, up)? };
            for (file, name, mime, size) in &written {
                insert_attachment_row(&tx, actor, &task, file, name, mime, *size)?;
            }
            tx.commit()?;
            Ok(task)
        })();
        if result.is_err() {
            remove_files(&self.files, written.iter().map(|(file, ..)| file).chain(&code_files));
        }
        result
    }
}

/// Checks the changes before a write.
fn check_update(up: &TaskUpdate) -> Result<(), Error> {
    if up.is_empty() {
        return Err(Error::Invalid("nothing to change".into()));
    }
    if let Some(c) = &up.comment {
        check_comment(c)?;
    }
    if up.notes.len() > MAX_NOTES {
        return Err(Error::Invalid(format!("too many line notes; the limit is {MAX_NOTES}")));
    }
    for note in &up.notes {
        check_comment(&note.body)?;
        if note.at.path.trim().is_empty() || note.at.code.len() > MAX_TEXT_BYTES {
            return Err(Error::Invalid("a line note needs a file and a short code line".into()));
        }
        if note.at.code.lines().count() > MAX_NOTE_LINES {
            return Err(Error::Invalid(format!("a line note quotes at most {MAX_NOTE_LINES} lines")));
        }
    }
    check_priority(up.priority.flatten())?;
    if let Some(title) = &up.title
        && title.trim().is_empty()
    {
        return Err(Error::Invalid("title cannot be empty".into()));
    }
    Ok(())
}

/// The check that an update must pass (P-29). See `Service::check_for`.
fn needed_check(
    conn: &Connection,
    actor: &Actor,
    task: &Task,
    up: &TaskUpdate,
) -> Result<Option<(String, Duration)>, Error> {
    let Actor::Agent(me) = actor else { return Ok(None) };
    if up.status != Some(Status::Review) || task.status == Status::Review || matches!(up.code, Some(CodeChange::None)) {
        return Ok(None);
    }
    // A move that the agent cannot make does not run the check or write in the work log.
    check_agent_move(conn, task, me, Status::Review)?;
    // An agent move to `review` in a linked project needs new code (M-21). This error comes before
    // the check runs, because a check can take minutes.
    if up.code.is_none() && is_linked(conn, task.project_id)? && !has_fresh_round(conn, task.id)? {
        return Err(Error::Invalid(format!(
            "{} needs code: send code with commits, or branch and base, or none: true",
            task.reference
        )));
    }
    let (command, timeout): (String, i64) =
        conn.query_row("SELECT check_command, check_timeout_s FROM projects WHERE id = ?1", [task.project_id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    if command.is_empty() {
        return Ok(None);
    }
    Ok(Some((command, Duration::from_secs(timeout.max(1) as u64))))
}

/// The body of `update_task`, in the transaction `tx`. Does not commit.
fn update_task_tx(tx: &Transaction, actor: &Actor, reference: &str, up: TaskUpdate) -> Result<Task, Error> {
    actor.check()?;
    let task = find_task(tx, reference)?;
    // An agent cannot remove the human-only flag.
    if let Actor::Agent(_) = actor
        && up.human == Some(false)
        && task.human
    {
        return Err(Error::Forbidden(format!("{} is for humans only", task.reference)));
    }
    // The agent selects the command that runs on the computer of the human.
    if matches!(actor, Actor::Agent(_)) && up.agent.is_some() {
        return Err(Error::Forbidden("agents cannot change the agent of a card".into()));
    }
    let agent = up.agent.clone().map(|a| a.map(AgentChoice::checked).transpose()).transpose()?;
    let dep_ids = match &up.waits_on {
        Some(refs) => {
            let ids = refs.iter().map(|r| find_task_id(tx, r)).collect::<Result<Vec<_>, _>>()?;
            if ids.contains(&task.id) {
                return Err(Error::Invalid("a task cannot wait on itself".into()));
            }
            Some(ids)
        }
        None => None,
    };
    // `Some(None)` removes the parent. An empty reference also removes it.
    let parent_id = match up.parent.as_ref().map(|p| p.as_deref().map(str::trim).filter(|r| !r.is_empty())) {
        Some(Some(r)) => Some(Some(check_parent(tx, Some(task.id), task.project_id, r)?)),
        Some(None) => Some(None),
        None => None,
    };
    // A write that only removes dependencies or the parent cannot make a cycle.
    if dep_ids.as_ref().is_some_and(|ids| !ids.is_empty()) || matches!(parent_id, Some(Some(_))) {
        let parent = match parent_id {
            Some(id) => id,
            None => tx.query_row("SELECT parent_id FROM tasks WHERE id = ?1", [task.id], |r| r.get(0))?,
        };
        let ids = match &dep_ids {
            Some(ids) => ids.clone(),
            None => column(tx, "SELECT waits_on_id FROM task_deps WHERE task_id = ?1", task.id)?,
        };
        if let Some(message) = cycle(tx, &task.reference, task.id, parent, &ids)? {
            return Err(Error::Invalid(message));
        }
    }

    // Status rules and the new owner.
    let status = up.status.unwrap_or(task.status);
    let mut owner = task.owner.clone();
    if status != task.status {
        if let Actor::Agent(me) = actor {
            // Rule 6 uses the new dependencies when the write changes them.
            #[allow(clippy::redundant_clone, reason = "false alarm: the function uses `task` later")]
            let mut moved = task.clone();
            if let Some(ids) = &dep_ids {
                moved.waits_on = open_refs(tx, ids)?;
                moved.waiting = !moved.waits_on.is_empty() || moved.children.0 < moved.children.1;
            }
            check_agent_move(tx, &moved, me, status)?;
        }
        match status {
            Status::Todo | Status::Backlog => owner = None,
            Status::Doing => {
                if let Actor::Agent(me) = actor {
                    owner = Some(me.clone());
                }
            }
            _ => {}
        }
    } else if let (Actor::Agent(me), Some(o)) = (actor, &task.owner)
        && o != me
        && !up.only_comment()
    {
        // Other agents may comment, but not edit a claimed task.
        return Err(Error::Forbidden(format!("{} belongs to {o}", task.reference)));
    }

    // An agent move to `review` needs new code (M-21) and, in a project with a check command, a
    // passed check (P-29).
    let check = needed_check(tx, actor, &task, &up)?;
    if check.is_some() && up.check.is_none() {
        return Err(Error::Invalid(format!("{} needs a passed check", task.reference)));
    }

    let ts = now();
    let new_title = up.title.as_deref().map(str::trim).unwrap_or(&task.title).to_string();
    let new_tags = up.tags.as_deref().map(clean_tags);
    let position = match up.position {
        Some(p) => p,
        None if status != task.status => next_position(tx, task.project_id, status)?,
        None => task.position,
    };
    let status_at = if status != task.status { ts } else { task.status_at };
    // A write of the owner agent renews the lease (P-15). A task without an owner has no lease.
    let lease_at = match (&owner, actor) {
        (None, _) => None,
        (Some(o), Actor::Agent(me)) if o == me => Some(ts),
        (Some(_), _) => task.lease_at,
    };
    let steps = up.steps.as_ref().unwrap_or(&task.steps);
    let description = up.description.as_deref().unwrap_or(&task.description);
    check_task_text(&new_title, description, new_tags.as_deref().unwrap_or(&task.tags), steps)?;
    let steps = serde_json::to_string(steps).map_err(|e| Error::Invalid(e.to_string()))?;
    tx.execute(
        "UPDATE tasks SET title = ?1, description = ?2, status = ?3, position = ?4, priority = ?5,
                          human_only = ?6, owner = ?7, status_at = ?8, updated_at = ?9, steps = ?10,
                          lease_at = ?11
         WHERE id = ?12",
        params![
            new_title,
            description,
            status.as_str(),
            position,
            up.priority.unwrap_or(task.priority),
            up.human.unwrap_or(task.human),
            owner,
            status_at,
            ts,
            steps,
            lease_at,
            task.id
        ],
    )?;
    if let Some(parent_id) = parent_id {
        tx.execute("UPDATE tasks SET parent_id = ?1 WHERE id = ?2", params![parent_id, task.id])?;
    }
    if let Some(choice) = &agent {
        set_task_agent(tx, task.id, choice.as_ref())?;
    }
    if let Some(tags) = &new_tags {
        tx.execute("DELETE FROM task_tags WHERE task_id = ?1", [task.id])?;
        for tag in tags {
            tx.execute("INSERT INTO task_tags (task_id, tag) VALUES (?1, ?2)", params![task.id, tag])?;
        }
    }
    if let Some(ids) = dep_ids {
        tx.execute("DELETE FROM task_deps WHERE task_id = ?1", [task.id])?;
        for dep in ids {
            tx.execute(
                "INSERT OR IGNORE INTO task_deps (task_id, waits_on_id) VALUES (?1, ?2)",
                params![task.id, dep],
            )?;
        }
    }
    if let Some(body) = &up.comment {
        insert_comment(tx, task.id, actor, CommentKind::Note, body, None, ts)?;
        record(tx, "comment.added", task.project_id, Some(task.id))?;
    }
    if !up.resolve_notes.is_empty() {
        // The owner before the write or after it: an agent can resolve notes in the call that takes the card.
        if let Actor::Agent(me) = actor
            && ![&task.owner, &owner].into_iter().any(|o| o.as_ref() == Some(me))
        {
            return Err(Error::Forbidden(format!("only the owner of {} can resolve its notes", task.reference)));
        }
        for id in &up.resolve_notes {
            set_resolved(tx, actor, &task, *id, true)?;
        }
    }
    for note in &up.notes {
        insert_note(tx, task.id, actor, note, ts)?;
    }
    if !up.notes.is_empty() {
        record(tx, "comment.added", task.project_id, Some(task.id))?;
    }
    let mut changes: Vec<(&str, String, String)> = Vec::new();
    if let Some(CodeChange::Round(snap)) = &up.code {
        let round = insert_round(tx, task.id, actor, snap, ts)?;
        changes.push(("code", String::new(), format!("round {round}")));
    }
    // A passed check goes on the latest round: the round of this update, or the round before it.
    if let (Some(_), Some(secs)) = (&check, up.check) {
        tx.execute(
            "UPDATE code_rounds SET check_secs = ?1
             WHERE id = (SELECT id FROM code_rounds WHERE task_id = ?2 ORDER BY round DESC LIMIT 1)",
            params![secs, task.id],
        )?;
    }
    if status != task.status {
        changes.push(("status", task.status.as_str().to_string(), status.as_str().to_string()));
    }
    if let Some(p) = up.priority
        && p != task.priority
    {
        changes.push(("priority", priority_text(task.priority), priority_text(p)));
    }
    if let Some(tags) = &new_tags
        && tags.as_slice() != task.tags.as_slice()
    {
        changes.push(("tags", tags_text(&task.tags), tags_text(tags)));
    }
    if owner != task.owner {
        changes.push(("owner", owner_text(task.owner.as_deref()), owner_text(owner.as_deref())));
    }
    if let Some(choice) = agent
        && choice != task.agent
    {
        let text = |c: &Option<AgentChoice>| c.as_ref().map_or("by the workflow".into(), AgentChoice::text);
        changes.push(("agent", text(&task.agent), text(&choice)));
    }
    if new_title != task.title {
        changes.push(("title", task.title.clone(), new_title));
    }
    if parent_id.is_some() {
        let new_parent = load_task(tx, task.id)?.parent;
        if new_parent != task.parent {
            changes.push(("parent", parent_text(task.parent.as_deref()), parent_text(new_parent.as_deref())));
        }
    }
    for (field, old_value, new_value) in &changes {
        record_change(tx, task.id, field, old_value, new_value, actor, ts)?;
    }
    if status != task.status && matches!(actor, Actor::Human) {
        record_human_move(tx, &task)?;
    } else {
        let kind = if status != task.status { "task.moved" } else { "task.updated" };
        record(tx, kind, task.project_id, Some(task.id))?;
    }
    let task = load_task(tx, task.id)?;
    Ok(task)
}

impl Service {
    /// Claims the next task for an agent and moves it to `doing`.
    ///
    /// Order: priority (none = P2), then board position. Human-only and waiting
    /// tasks are skipped. A `query` limits the selection with the search syntax.
    /// The claim is atomic: two agents never get the same task.
    pub fn next_task(&mut self, agent: &str, project_id: i64, query: &str) -> Result<Option<Task>, Error> {
        let actor = Actor::agent(agent)?;
        let agent = actor.name();
        let mut filter = self.task_filter(Some(project_id), query)?;
        filter.sql = format!(
            "{} AND p.archived = 0 AND t.status = 'todo' AND t.owner IS NULL AND t.human_only = 0 AND NOT {WAITING_SQL} \
             AND NOT EXISTS (SELECT 1 FROM runs r WHERE r.task_id = t.id AND r.state IN {ACTIVE_RUNS})",
            filter.sql
        );
        let sql = format!(
            "SELECT t.id FROM tasks t JOIN projects p ON p.id = t.project_id WHERE {} \
             ORDER BY COALESCE(t.priority, 2), t.position LIMIT 1",
            filter.sql
        );
        let tx = self.write()?;
        // The reads are in the claim transaction, so a pause or a new limit stops the claims
        // that start after them.
        let (key, paused, wip_limit): (String, bool, i64) = tx
            .query_row("SELECT key, paused, wip_limit FROM projects WHERE id = ?1", params![project_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .optional()?
            .ok_or_else(|| Error::NotFound(format!("no project with id {project_id}")))?;
        if paused {
            return Err(Error::Paused(key));
        }
        if wip_limit > 0 {
            let doing: i64 = tx.query_row(
                "SELECT count(*) FROM tasks WHERE project_id = ?1 AND status = 'doing'",
                params![project_id],
                |r| r.get(0),
            )?;
            if doing >= wip_limit {
                return Err(Error::WipLimit { key, doing, limit: wip_limit });
            }
        }
        let id: Option<i64> = tx.query_row(&sql, params_from_iter(filter.params.iter()), |r| r.get(0)).optional()?;
        let Some(id) = id else {
            return Ok(None);
        };
        let pos = next_position(&tx, project_id, Status::Doing)?;
        let ts = now();
        let changed = tx.execute(
            "UPDATE tasks SET status = 'doing', owner = ?1, position = ?2, status_at = ?3, updated_at = ?3,
                              lease_at = ?3
             WHERE id = ?4 AND owner IS NULL AND status = 'todo'",
            params![agent, pos, ts, id],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        record(&tx, "task.moved", project_id, Some(id))?;
        // The claim is a change of status and owner (rule 10).
        record_change(&tx, id, "status", Status::Todo.as_str(), Status::Doing.as_str(), &actor, ts)?;
        record_change(&tx, id, "owner", &owner_text(None), &owner_text(Some(agent)), &actor, ts)?;
        let task = load_task(&tx, id)?;
        tx.commit()?;
        Ok(Some(task))
    }

    /// Renews the lease of the task. Only the owner agent can send a heartbeat (P-15).
    pub fn heartbeat(&mut self, actor: &Actor, reference: &str) -> Result<Task, Error> {
        actor.check()?;
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        if matches!(actor, Actor::Human) || task.owner.as_deref() != Some(actor.name()) {
            return Err(Error::Forbidden(format!("only the owner can send a heartbeat for {}", task.reference)));
        }
        let ts = now();
        tx.execute("UPDATE tasks SET lease_at = ?1 WHERE id = ?2", params![ts, task.id])?;
        record(&tx, "task.heartbeat", task.project_id, Some(task.id))?;
        let task = load_task(&tx, task.id)?;
        tx.commit()?;
        Ok(task)
    }

    pub fn delete_task(&mut self, actor: &Actor, reference: &str) -> Result<(), Error> {
        actor.check()?;
        if matches!(actor, Actor::Agent(_)) {
            return Err(Error::Forbidden("agents cannot delete tasks; use status archived or review".into()));
        }
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        // The cascade removes the rows and the subtasks (P-30). The files go after the commit.
        let files = task_files(&tx, "SELECT id FROM tasks WHERE id = ?1 OR parent_id = ?1", task.id)?;
        let children: Vec<i64> = column(&tx, "SELECT id FROM tasks WHERE parent_id = ?1", task.id)?;
        tx.execute("DELETE FROM tasks WHERE id = ?1", [task.id])?;
        for child in children {
            record(&tx, "task.deleted", task.project_id, Some(child))?;
        }
        record(&tx, "task.deleted", task.project_id, Some(task.id))?;
        tx.commit()?;
        remove_files(&self.files, files);
        Ok(())
    }

    /// Deletes all archived tasks of a project and their subtasks (G-92). Returns the count of
    /// archived tasks. Only the human can delete.
    pub fn delete_archived(&mut self, actor: &Actor, project_id: i64) -> Result<usize, Error> {
        actor.check()?;
        if matches!(actor, Actor::Agent(_)) {
            return Err(Error::Forbidden("agents cannot delete tasks; use status archived or review".into()));
        }
        const GONE: &str = "SELECT id FROM tasks WHERE project_id = ?1 AND (status = 'archived' \
             OR parent_id IN (SELECT id FROM tasks WHERE project_id = ?1 AND status = 'archived'))";
        let tx = self.write()?;
        let files = task_files(&tx, GONE, project_id)?;
        let gone: Vec<i64> = column(&tx, GONE, project_id)?;
        let count = tx.execute("DELETE FROM tasks WHERE project_id = ?1 AND status = 'archived'", [project_id])?;
        for id in gone {
            record(&tx, "task.deleted", project_id, Some(id))?;
        }
        tx.commit()?;
        remove_files(&self.files, files);
        Ok(count)
    }
}
