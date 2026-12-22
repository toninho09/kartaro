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

/// Number of events to keep.
const EVENT_RETENTION: i64 = 5_000;

/// The time without a signal from the owner agent before the lease expires (2 hours).
pub const LEASE_SECS: i64 = 7_200;

#[path = "service_memory.rs"]
mod service_memory;
#[path = "service_merge.rs"]
mod service_merge;
#[path = "service_plan.rs"]
mod service_plan;
#[path = "service_schedule.rs"]
mod service_schedule;
#[path = "service_session.rs"]
mod service_session;
#[path = "service_storage.rs"]
mod service_storage;
#[path = "service_workflow.rs"]
mod service_workflow;
pub use service_memory::{MAX_MEMORY_BYTES, MAX_NOTE_CHARS, MAX_PENDING_NOTES, Note, answer_note};
pub use service_merge::{CardBranch, CardMerge, CheckCommand, OldBranch};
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

/// Reads the file at `path` for an attachment (P-19). Returns the file name and the bytes.
/// Inserts the row of the file `file` that is already in the `files/` directory. The row holds
/// only the file name, so the data directory can move. The result has the file name in `file`.
/// Does not commit.
fn insert_attachment_row(
    tx: &Transaction,
    actor: &Actor,
    task: &Task,
    file: &str,
    name: &str,
    mime: &str,
    size: i64,
) -> Result<Attachment, Error> {
    let ts = now();
    tx.execute(
        "INSERT INTO attachments (task_id, comment_id, file, name, mime, size, created_at)
         VALUES (?1, NULL, ?2, ?3, ?4, ?5, ?6)",
        params![task.id, file, name, mime, size, ts],
    )?;
    let id = tx.last_insert_rowid();
    // An attachment of the owner agent is a signal (rule 12).
    if let Actor::Agent(me) = actor
        && task.owner.as_deref() == Some(me.as_str())
    {
        tx.execute("UPDATE tasks SET lease_at = ?1 WHERE id = ?2", params![ts, task.id])?;
    }
    record(tx, "attachment.added", task.project_id, Some(task.id))?;
    Ok(Attachment { id, file: file.to_string(), name: name.to_string(), mime: mime.to_string(), size, created_at: ts })
}

/// Checks the size and the name of an attachment. Returns the trimmed name.
fn check_attachment<'a>(name: &'a str, bytes: &[u8]) -> Result<&'a str, Error> {
    if bytes.len() > MAX_ATTACHMENT_BYTES {
        return Err(Error::Invalid("attachment is larger than 10 MB".into()));
    }
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::Invalid("attachment name cannot be empty".into()));
    }
    Ok(name)
}

/// Removes the files `names` of the `files/` directory. A file that is already gone is not an error.
fn remove_files(files: &Path, names: impl IntoIterator<Item = impl AsRef<str>>) {
    for name in names {
        let _ = std::fs::remove_file(files.join(name.as_ref()));
    }
}

/// The values of the first column that `sql` selects. `sql` has one `i64` parameter.
fn column<T: rusqlite::types::FromSql>(conn: &Connection, sql: &str, id: i64) -> Result<Vec<T>, Error> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([id], |r| r.get::<_, T>(0))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// The file names of `files/` that the tasks of `sql` point to: the attachments and the copies of
/// the images of the code rounds (M-22). `sql` selects task ids and has one `i64` parameter.
fn task_files(conn: &Connection, tasks: &str, id: i64) -> Result<Vec<String>, Error> {
    let mut names: Vec<String> = column(conn, &format!("SELECT file FROM attachments WHERE task_id IN ({tasks})"), id)?;
    let rounds: Vec<String> = column(conn, &format!("SELECT files FROM code_rounds WHERE task_id IN ({tasks})"), id)?;
    for json in rounds {
        for file in serde_json::from_str::<Vec<CodeFile>>(&json).unwrap_or_default() {
            names.extend(file.image);
        }
    }
    Ok(names)
}

/// The file names of `files/` that all the tasks point to, with the task.
fn all_task_files(conn: &Connection) -> Result<Vec<(i64, String)>, Error> {
    let pairs = |sql: &str| -> Result<Vec<(i64, String)>, Error> {
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    };
    let mut names = pairs("SELECT task_id, file FROM attachments")?;
    for (task, json) in pairs("SELECT task_id, files FROM code_rounds")? {
        // A name that Kartaro cannot read must not look like a free file.
        let files: Vec<CodeFile> = serde_json::from_str(&json)
            .map_err(|e| Error::Invalid(format!("a code round of the task {task} is damaged: {e}")))?;
        names.extend(files.into_iter().filter_map(|f| f.image).map(|name| (task, name)));
    }
    Ok(names)
}

fn record(tx: &Transaction, kind: &str, project_id: i64, task_id: Option<i64>) -> Result<(), Error> {
    tx.execute(
        "INSERT INTO events (kind, project_id, task_id, created_at, project_key)
         VALUES (?1, ?2, ?3, ?4, (SELECT key FROM projects WHERE id = ?2))",
        params![kind, project_id, task_id, now()],
    )?;
    Ok(())
}

fn record_human_move(tx: &Transaction, task: &Task) -> Result<(), Error> {
    tx.execute(
        "INSERT INTO events (kind, project_id, task_id, created_at, human_move, project_key)
         VALUES ('task.moved', ?1, ?2, ?3, 1, (SELECT key FROM projects WHERE id = ?1))",
        params![task.project_id, task.id, now()],
    )?;
    Ok(())
}

/// Writes one line of the task history (rule 10).
fn record_change(
    tx: &Transaction,
    task_id: i64,
    field: &str,
    old_value: &str,
    new_value: &str,
    actor: &Actor,
    ts: i64,
) -> Result<(), Error> {
    let (actor_kind, actor_name) = match actor {
        Actor::Human => (HUMAN, HUMAN),
        Actor::Agent(name) => ("agent", name.as_str()),
    };
    tx.execute(
        "INSERT INTO task_changes (task_id, field, old_value, new_value, actor_kind, actor_name, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![task_id, field, old_value, new_value, actor_kind, actor_name, ts],
    )?;
    Ok(())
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

/// A unique stored file name with the extension of `name`.
fn unique_file_name(name: &str) -> String {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let count = FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
    match Path::new(name).extension().and_then(|e| e.to_str()) {
        Some(ext) => format!("{nanos}-{count}.{ext}"),
        None => format!("{nanos}-{count}"),
    }
}

/// The MIME type from the file extension. Unknown types give `application/octet-stream`.
pub(crate) fn guess_mime(name: &str) -> String {
    let ext = Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let mime = match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        "ico" => "image/ico",
        "pdf" => "application/pdf",
        "txt" | "log" => "text/plain",
        "md" | "markdown" => "text/markdown",
        "json" => "application/json",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    };
    mime.to_string()
}

fn check_priority(priority: Option<u8>) -> Result<(), Error> {
    if let Some(p) = priority
        && p > 3
    {
        return Err(Error::Invalid(format!("unknown priority 'P{p}'; use P0, P1, P2 or P3")));
    }
    Ok(())
}

fn clean_project_key(key: &str) -> Result<String, Error> {
    let key = key.trim().to_lowercase();
    if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err(Error::Invalid("project key must use only a-z, 0-9, '-' and '_'".into()));
    }
    Ok(key)
}

fn insert_project(tx: &Transaction, key: &str, name: &str) -> Result<i64, Error> {
    let pos: f64 = tx.query_row("SELECT COALESCE(MAX(position), 0) + 1 FROM projects", [], |r| r.get(0))?;
    tx.execute("INSERT INTO projects (key, name, position) VALUES (?1, ?2, ?3)", params![key, name, pos]).map_err(
        |e| match e {
            rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::ConstraintViolation => {
                Error::Invalid(format!("project '{key}' exists"))
            }
            e => e.into(),
        },
    )?;
    Ok(tx.last_insert_rowid())
}

fn check_comment(body: &str) -> Result<(), Error> {
    if body.trim().is_empty() {
        return Err(Error::Invalid("comment cannot be empty".into()));
    }
    if body.len() > MAX_TEXT_BYTES {
        return Err(Error::Invalid("comment is longer than 16 KiB".into()));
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

const PROJECT_COLUMNS: &str = "p.id, p.key, p.name, p.agents_can_finish, \
     (SELECT json_group_array(remote) FROM (SELECT remote FROM project_repos WHERE project_id = p.id ORDER BY remote)), \
     (SELECT count(*) FROM tasks t WHERE t.project_id = p.id AND t.status NOT IN ('done','archived')), \
     p.archived, p.paused, p.wip_limit, p.icon, p.color, p.check_command, p.check_timeout_s";

fn project_row(r: &Row) -> rusqlite::Result<Project> {
    Ok(Project {
        id: r.get(0)?,
        key: r.get(1)?,
        name: r.get(2)?,
        agents_can_finish: r.get(3)?,
        repos: r
            .get::<_, Option<String>>(4)?
            .and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
            .unwrap_or_default(),
        open_tasks: r.get(5)?,
        archived: r.get(6)?,
        paused: r.get(7)?,
        wip_limit: r.get(8)?,
        icon: r.get(9)?,
        color: r.get(10)?,
        check_command: r.get(11)?,
        check_timeout_s: r.get(12)?,
    })
}

/// The project with the key `key`, with or without the archive.
fn find_project(conn: &Connection, key: &str) -> Result<Project, Error> {
    // The keys are in lower case (create_project).
    let key = key.trim().to_lowercase();
    conn.query_row(&format!("SELECT {PROJECT_COLUMNS} FROM projects p WHERE p.key = ?1"), [&key], project_row)
        .optional()?
        .ok_or_else(|| Error::NotFound(format!("no project '{key}'")))
}

fn list_projects(conn: &Connection, include_archived: bool) -> Result<Vec<Project>, Error> {
    let where_sql = if include_archived { "" } else { "WHERE p.archived = 0" };
    let sql = format!("SELECT {PROJECT_COLUMNS} FROM projects p {where_sql} ORDER BY p.position, p.id");
    let mut stmt = conn.prepare_cached(&sql)?;
    let rows = stmt.query_map([], project_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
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

fn load_logs(conn: &Connection, task_id: i64) -> Result<Vec<WorkLogEntry>, Error> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, author_kind, author, body, created_at FROM work_log WHERE task_id = ?1 ORDER BY id",
    )?;
    let rows = stmt.query_map([task_id], |r| {
        Ok(WorkLogEntry {
            id: r.get(0)?,
            author_kind: r.get(1)?,
            author: r.get(2)?,
            body: r.get(3)?,
            created_at: r.get(4)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// The attachments of the task, oldest first. `file` is the path in the `files/` directory.
fn load_attachments(conn: &Connection, task_id: i64, files: &Path) -> Result<Vec<Attachment>, Error> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, file, name, mime, size, created_at FROM attachments WHERE task_id = ?1 ORDER BY id",
    )?;
    let rows = stmt.query_map([task_id], |r| {
        Ok(Attachment {
            id: r.get(0)?,
            file: files.join(r.get::<_, String>(1)?).to_string_lossy().into_owned(),
            name: r.get(2)?,
            mime: r.get(3)?,
            size: r.get(4)?,
            created_at: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The columns and the tables that `comment_row` reads. The task ID is the column 14.
const COMMENT_COLUMNS: &str = "c.id, c.author, c.author_kind, c.kind, c.body, c.data, c.created_at, c.edited_at, \
     c.round_id, c.path, c.line, c.side, c.code, r.round, c.task_id, c.start_line, c.start_side, c.resolved_by, c.resolved_at \
     FROM comments c LEFT JOIN code_rounds r ON r.id = c.round_id";

fn comment_row(r: &Row) -> rusqlite::Result<Comment> {
    let kind = CommentKind::parse(&r.get::<_, String>(3)?);
    let data: Option<String> = r.get(5)?;
    let data = data.as_deref().unwrap_or("[]");
    let (questions, answers) = match kind {
        CommentKind::Question => (serde_json::from_str(data).unwrap_or_default(), Vec::new()),
        CommentKind::Answer => (Vec::new(), serde_json::from_str(data).unwrap_or_default()),
        CommentKind::Note => (Vec::new(), Vec::new()),
    };
    Ok(Comment {
        id: r.get(0)?,
        author: r.get(1)?,
        author_kind: r.get(2)?,
        kind,
        body: r.get(4)?,
        questions,
        answers,
        created_at: r.get(6)?,
        edited_at: r.get(7)?,
        note: match (r.get::<_, Option<i64>>(8)?, r.get::<_, Option<String>>(9)?) {
            (Some(round_id), Some(path)) => {
                let line: u32 = r.get(10)?;
                let side = Side::parse(&r.get::<_, String>(11)?);
                Some(LineRef {
                    round_id,
                    round: r.get::<_, Option<i64>>(13)?.unwrap_or(0),
                    path,
                    start: r.get::<_, Option<u32>>(15)?.unwrap_or(line),
                    start_side: r.get::<_, Option<String>>(16)?.map_or(side, |s| Side::parse(&s)),
                    line,
                    side,
                    code: r.get::<_, Option<String>>(12)?.unwrap_or_default(),
                })
            }
            _ => None,
        },
        resolved: r.get::<_, Option<String>>(17)?.zip(r.get(18)?),
    })
}

/// Resolves or opens a line note again (P-58). The caller checks the owner.
fn set_resolved(tx: &Transaction, actor: &Actor, task: &Task, comment_id: i64, resolved: bool) -> Result<(), Error> {
    let comment = find_comment(tx, task.id, comment_id)?;
    if comment.note.is_none() {
        return Err(Error::Invalid(format!("comment #{comment_id} is not a line note")));
    }
    // A second "resolved" keeps the first name and time.
    if comment.resolved.is_some() != resolved {
        let (by, at) = if resolved { (Some(actor.name()), Some(now())) } else { (None, None) };
        tx.execute(
            "UPDATE comments SET resolved_by = ?1, resolved_at = ?2 WHERE id = ?3",
            params![by, at, comment.id],
        )?;
    }
    Ok(())
}

fn load_comments(conn: &Connection, task_id: i64) -> Result<Vec<Comment>, Error> {
    let mut stmt = conn.prepare_cached(&format!("SELECT {COMMENT_COLUMNS} WHERE c.task_id = ?1 ORDER BY c.id"))?;
    let rows = stmt.query_map([task_id], comment_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The code rounds of the task, oldest first, without the patches.
/// `CodeFile::image` is the path of the copy in the `files/` directory.
fn load_rounds(conn: &Connection, task_id: i64, files: &Path) -> Result<Vec<CodeRound>, Error> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, round, author, author_kind, branch, base, files, added, removed, patch IS NOT NULL, created_at,
                check_secs, since_patch IS NOT NULL
         FROM code_rounds WHERE task_id = ?1 ORDER BY round",
    )?;
    let mut rounds = stmt
        .query_map([task_id], |r| {
            let mut round_files: Vec<CodeFile> = serde_json::from_str(&r.get::<_, String>(6)?).unwrap_or_default();
            for f in &mut round_files {
                f.image = f.image.as_ref().map(|name| files.join(name).to_string_lossy().into_owned());
            }
            Ok(CodeRound {
                id: r.get(0)?,
                round: r.get(1)?,
                author: r.get(2)?,
                author_kind: r.get(3)?,
                branch: r.get(4)?,
                base: r.get(5)?,
                commits: Vec::new(),
                files: round_files,
                added: r.get(7)?,
                removed: r.get(8)?,
                combined: r.get(9)?,
                created_at: r.get(10)?,
                check_secs: r.get(11)?,
                since: r.get(12)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut commits = conn.prepare_cached(
        "SELECT sha, subject, author, committed_at FROM code_commits WHERE round_id = ?1 ORDER BY ord",
    )?;
    for round in &mut rounds {
        round.commits = commits
            .query_map([round.id], |r| {
                Ok(CodeCommit { sha: r.get(0)?, subject: r.get(1)?, author: r.get(2)?, committed_at: r.get(3)? })
            })?
            .collect::<Result<_, _>>()?;
    }
    Ok(rounds)
}

/// Adds `snap` as the next code round of the task. Returns the number of the round.
fn insert_round(tx: &Transaction, task_id: i64, actor: &Actor, snap: &CodeSnapshot, ts: i64) -> Result<i64, Error> {
    let round: i64 =
        tx.query_row("SELECT coalesce(max(round), 0) + 1 FROM code_rounds WHERE task_id = ?1", [task_id], |r| {
            r.get(0)
        })?;
    let (added, removed) = snap.stat();
    let files = serde_json::to_string(&snap.files).map_err(|e| Error::Invalid(e.to_string()))?;
    tx.execute(
        "INSERT INTO code_rounds (task_id, round, author_kind, author, branch, base, files, added, removed, patch, created_at,
             from_sha, to_sha, since_patch)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            task_id,
            round,
            actor.kind(),
            actor.name(),
            snap.branch,
            snap.base,
            files,
            added,
            removed,
            snap.patch,
            ts,
            snap.range.as_ref().map(|r| &r.0),
            snap.range.as_ref().map(|r| &r.1),
            snap.since
        ],
    )?;
    let round_id = tx.last_insert_rowid();
    for (ord, (c, patch)) in snap.commits.iter().enumerate() {
        tx.execute(
            "INSERT INTO code_commits (round_id, ord, sha, subject, author, committed_at, patch)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![round_id, ord as i64, c.sha, c.subject, c.author, c.committed_at, patch],
        )?;
    }
    Ok(round)
}

/// `true` when the task has a code round from after the last time it left `review` (M-21).
fn has_fresh_round(conn: &Connection, task_id: i64) -> Result<bool, Error> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM code_rounds WHERE task_id = ?1 AND created_at >= coalesce(
             (SELECT max(created_at) FROM task_changes
              WHERE task_id = ?1 AND field = 'status' AND old_value = 'review'), 0))",
        [task_id],
        |r| r.get(0),
    )?)
}

/// `true` when the project links to at least one repository.
fn is_linked(conn: &Connection, project_id: i64) -> Result<bool, Error> {
    Ok(conn
        .query_row("SELECT EXISTS (SELECT 1 FROM project_repos WHERE project_id = ?1)", [project_id], |r| r.get(0))?)
}

fn find_comment(conn: &Connection, task_id: i64, comment_id: i64) -> Result<Comment, Error> {
    load_comments(conn, task_id)?
        .into_iter()
        .find(|c| c.id == comment_id)
        .ok_or_else(|| Error::NotFound(format!("no comment {comment_id}")))
}

/// A human changes any `note` comment. An agent changes only its own `note` comments.
fn check_comment_change(actor: &Actor, c: &Comment) -> Result<(), Error> {
    if c.kind != CommentKind::Note {
        return Err(Error::Invalid("question and answer comments cannot be changed".into()));
    }
    match actor {
        Actor::Human => Ok(()),
        Actor::Agent(name) if c.author_kind == "agent" && c.author == *name => Ok(()),
        Actor::Agent(_) => Err(Error::Forbidden(format!("comment {} belongs to {}", c.id, c.author))),
    }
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
    fn write(&mut self) -> Result<Transaction<'_>, Error> {
        Ok(self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?)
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

    // ---------------------------------------------------------------- projects

    pub fn list_projects(&self) -> Result<Vec<Project>, Error> {
        list_projects(&self.conn, false)
    }

    /// The archived projects, in board order. The Settings dialog shows them.
    pub fn list_archived_projects(&self) -> Result<Vec<Project>, Error> {
        Ok(list_projects(&self.conn, true)?.into_iter().filter(|p| p.archived).collect())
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

    pub fn project(&self, key: &str) -> Result<Project, Error> {
        find_project(&self.conn, key)
    }

    /// Creates a project. The key is short and used in task IDs (`api#12`).
    pub fn create_project(&mut self, key: &str, name: &str) -> Result<Project, Error> {
        let key = clean_project_key(key)?;
        let name = name.trim();
        let name = if name.is_empty() { key.as_str() } else { name };
        let tx = self.write()?;
        let id = insert_project(&tx, &key, name)?;
        record(&tx, "project.created", id, None)?;
        tx.commit()?;
        self.project(&key)
    }

    /// Creates a project and links a repository identity in one transaction. `path` is the local
    /// folder of the repo (A-21).
    pub fn create_linked_project(
        &mut self,
        key: &str,
        name: &str,
        remote: &str,
        path: Option<&Path>,
    ) -> Result<(Project, String), Error> {
        let key = clean_project_key(key)?;
        let name = name.trim();
        let name = if name.is_empty() { key.as_str() } else { name };
        let id = repo::normalize_remote(remote);
        if id.is_empty() {
            return Err(Error::Invalid("the remote cannot be empty".into()));
        }
        let tx = self.write()?;
        let linked: Option<i64> = tx
            .query_row("SELECT project_id FROM project_repos WHERE remote = ?1", [&id], |row| row.get(0))
            .optional()?;
        if linked.is_some() {
            return Err(Error::Forbidden(format!("{id} is already linked to another project")));
        }
        let project_id = insert_project(&tx, &key, name)?;
        tx.execute(
            "INSERT INTO project_repos (project_id, remote, path) VALUES (?1, ?2, ?3)",
            params![project_id, id, path.map(|p| p.to_string_lossy().into_owned())],
        )?;
        record(&tx, "project.created", project_id, None)?;
        record(&tx, "project.updated", project_id, None)?;
        let project = find_project(&tx, &key)?;
        tx.commit()?;
        Ok((project, id))
    }

    pub fn set_agents_can_finish(&mut self, key: &str, value: bool) -> Result<(), Error> {
        let tx = self.write()?;
        let p = find_project(&tx, key)?;
        tx.execute("UPDATE projects SET agents_can_finish = ?1 WHERE id = ?2", params![value, p.id])?;
        record(&tx, "project.updated", p.id, None)?;
        tx.commit()?;
        Ok(())
    }

    /// Changes the name of a project. The key does not change.
    pub fn rename_project(&mut self, key: &str, name: &str) -> Result<(), Error> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::Invalid("project name cannot be empty".into()));
        }
        let tx = self.write()?;
        let p = find_project(&tx, key)?;
        tx.execute("UPDATE projects SET name = ?1 WHERE id = ?2", params![name, p.id])?;
        record(&tx, "project.updated", p.id, None)?;
        tx.commit()?;
        Ok(())
    }

    /// Archives or unarchives a project. The tasks stay in the database.
    pub fn archive_project(&mut self, key: &str, archived: bool) -> Result<(), Error> {
        let tx = self.write()?;
        let p = find_project(&tx, key)?;
        tx.execute("UPDATE projects SET archived = ?1 WHERE id = ?2", params![archived, p.id])?;
        record(&tx, "project.updated", p.id, None)?;
        tx.commit()?;
        Ok(())
    }

    /// Pauses or resumes the agents on the project. Only a human can do it (P-14).
    pub fn set_paused(&mut self, actor: &Actor, key: &str, paused: bool) -> Result<(), Error> {
        actor.check()?;
        if matches!(actor, Actor::Agent(_)) {
            return Err(Error::Forbidden("agents cannot pause or resume a project".into()));
        }
        let tx = self.write()?;
        let p = find_project(&tx, key)?;
        tx.execute("UPDATE projects SET paused = ?1 WHERE id = ?2", params![paused, p.id])?;
        record(&tx, "project.paused", p.id, None)?;
        tx.commit()?;
        Ok(())
    }

    /// Sets the WIP limit for `doing` of the project. 0 = no limit. Only a human can do it (P-17).
    pub fn set_wip_limit(&mut self, actor: &Actor, key: &str, limit: i64) -> Result<(), Error> {
        actor.check()?;
        if matches!(actor, Actor::Agent(_)) {
            return Err(Error::Forbidden("agents cannot change the WIP limit".into()));
        }
        if limit < 0 {
            return Err(Error::Invalid("WIP limit cannot be negative".into()));
        }
        let tx = self.write()?;
        let p = find_project(&tx, key)?;
        tx.execute("UPDATE projects SET wip_limit = ?1 WHERE id = ?2", params![limit, p.id])?;
        record(&tx, "project.wip_limit", p.id, None)?;
        tx.commit()?;
        Ok(())
    }

    /// Sets the check of the project: the command that an agent move to review must pass, and its
    /// time limit in seconds. An empty command removes the check. Only a human can do it (P-29).
    pub fn set_check(&mut self, actor: &Actor, key: &str, command: &str, timeout_s: i64) -> Result<(), Error> {
        actor.check()?;
        if matches!(actor, Actor::Agent(_)) {
            return Err(Error::Forbidden("agents cannot change the check command".into()));
        }
        if !(1..=3600).contains(&timeout_s) {
            return Err(Error::Invalid("the check time limit must be 1 to 3600 seconds".into()));
        }
        let tx = self.write()?;
        let p = find_project(&tx, key)?;
        tx.execute(
            "UPDATE projects SET check_command = ?1, check_timeout_s = ?2 WHERE id = ?3",
            params![command.trim(), timeout_s, p.id],
        )?;
        record(&tx, "project.check", p.id, None)?;
        tx.commit()?;
        Ok(())
    }

    /// The check that this update must pass before it writes (P-29): the command and the time limit.
    /// `None` when the actor is a human, the update does not move the task into `review`, the
    /// project has no check command, or the update sends `none: true`.
    pub fn check_for(
        &self,
        actor: &Actor,
        reference: &str,
        up: &TaskUpdate,
    ) -> Result<Option<(String, Duration)>, Error> {
        let task = find_task(&self.conn, reference)?;
        needed_check(&self.conn, actor, &task, up)
    }

    /// Adds the report of a failed check to the work log of the task (P-29).
    pub fn record_check_failure(
        &mut self,
        actor: &Actor,
        reference: &str,
        outcome: &crate::check::CheckOutcome,
    ) -> Result<(), Error> {
        let mut text = outcome.report();
        if text.len() > MAX_TEXT_BYTES {
            // Keep the end of the output: the errors are usually there.
            let mut cut = text.len() - MAX_TEXT_BYTES + 64;
            while !text.is_char_boundary(cut) {
                cut += 1;
            }
            text = format!("{}:\n…{}", outcome.summary(), &text[cut..]);
        }
        self.add_log(actor, reference, &text).map(|_| ())
    }

    /// Sets the icon of a project. An empty value gives the first letter. Returns an error
    /// for a name that is not in `PROJECT_ICONS` (G-59).
    pub fn set_project_icon(&mut self, key: &str, icon: &str) -> Result<(), Error> {
        let icon = icon.trim();
        if !icon.is_empty() && !crate::PROJECT_ICONS.contains(&icon) {
            return Err(Error::Invalid(format!("unknown project icon '{icon}'")));
        }
        let tx = self.write()?;
        let p = find_project(&tx, key)?;
        tx.execute("UPDATE projects SET icon = ?1 WHERE id = ?2", params![icon, p.id])?;
        record(&tx, "project.updated", p.id, None)?;
        tx.commit()?;
        Ok(())
    }

    /// Sets the color of a project. An empty value gives the color from the key. Returns an
    /// error for a value that is not in `PROJECT_COLORS` (G-62).
    pub fn set_project_color(&mut self, key: &str, color: &str) -> Result<(), Error> {
        let color = color.trim();
        if !color.is_empty() && !crate::PROJECT_COLORS.contains(&color) {
            return Err(Error::Invalid(format!("unknown project color '{color}'")));
        }
        let tx = self.write()?;
        let p = find_project(&tx, key)?;
        tx.execute("UPDATE projects SET color = ?1 WHERE id = ?2", params![color, p.id])?;
        record(&tx, "project.updated", p.id, None)?;
        tx.commit()?;
        Ok(())
    }

    /// Moves a project before the project `before`, or to the end when `before` is `None`.
    /// Only the visible (not archived) projects count. The new position is the middle value
    /// between the neighbours. When no value is free between them, the projects get new positions.
    pub fn reorder_project(&mut self, key: &str, before: Option<&str>) -> Result<(), Error> {
        let tx = self.write()?;
        let p = find_project(&tx, key)?;
        if p.archived {
            return Err(Error::Invalid(format!("project '{}' is archived", p.key)));
        }
        let visible: Vec<(i64, f64)> = {
            let mut stmt = tx.prepare("SELECT id, position FROM projects WHERE archived = 0 ORDER BY position, id")?;
            let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?)))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        let visible: Vec<(i64, f64)> = visible.into_iter().filter(|(id, _)| *id != p.id).collect();
        let position = match before {
            Some(target) => {
                let target_p = find_project(&tx, target)?;
                if target_p.id == p.id {
                    return Err(Error::Invalid("a project cannot go before itself".into()));
                }
                if target_p.archived {
                    return Err(Error::Invalid(format!("project '{}' is archived", target_p.key)));
                }
                let i = visible.iter().position(|(id, _)| *id == target_p.id).unwrap_or(visible.len());
                match (i.checked_sub(1).map(|j| visible[j].1), visible.get(i).map(|x| x.1)) {
                    (Some(a), Some(b)) if a < (a + b) / 2. && (a + b) / 2. < b => (a + b) / 2.,
                    (Some(_), Some(_)) => {
                        for (n, (id, _)) in visible.iter().enumerate() {
                            tx.execute("UPDATE projects SET position = ?1 WHERE id = ?2", params![n as f64, id])?;
                        }
                        i as f64 - 0.5
                    }
                    (None, Some(b)) => b - 1.,
                    (Some(a), None) => a + 1.,
                    (None, None) => 0.,
                }
            }
            None => {
                let max = visible.iter().map(|x| x.1).fold(f64::NEG_INFINITY, f64::max);
                if max.is_finite() { max + 1. } else { 1. }
            }
        };
        tx.execute("UPDATE projects SET position = ?1 WHERE id = ?2", params![position, p.id])?;
        record(&tx, "project.updated", p.id, None)?;
        tx.commit()?;
        Ok(())
    }

    /// Deletes a project and its repositories. A project with tasks needs `force = true`.
    /// Only a human can delete a project.
    pub fn delete_project(&mut self, actor: &Actor, key: &str, force: bool) -> Result<(), Error> {
        actor.check()?;
        if matches!(actor, Actor::Agent(_)) {
            return Err(Error::Forbidden("agents cannot delete projects".into()));
        }
        let tx = self.write()?;
        let p = find_project(&tx, key)?;
        let count: i64 = tx.query_row("SELECT count(*) FROM tasks WHERE project_id = ?1", [p.id], |r| r.get(0))?;
        if count > 0 && !force {
            return Err(Error::Invalid(format!("project '{}' has tasks; delete the tasks first", p.key)));
        }
        // The cascade removes the rows. The files go after the commit.
        let files = task_files(&tx, "SELECT id FROM tasks WHERE project_id = ?1", p.id)?;
        record(&tx, "project.deleted", p.id, None)?;
        tx.execute("DELETE FROM projects WHERE id = ?1", [p.id])?;
        tx.commit()?;
        remove_files(&self.files, files);
        Ok(())
    }

    /// Links a repository identity (git remote URL or `path:/dir`) to a project. `path` is the local
    /// folder of the repo (A-21). A new link of a linked repo with a new path changes the path.
    pub fn link_repo(&mut self, key: &str, remote: &str, path: Option<&Path>) -> Result<String, Error> {
        let id = repo::normalize_remote(remote);
        if id.is_empty() {
            return Err(Error::Invalid("the remote cannot be empty".into()));
        }
        let tx = self.write()?;
        let p = find_project(&tx, key)?;
        let linked: Option<i64> = tx
            .query_row("SELECT project_id FROM project_repos WHERE remote = ?1", [&id], |row| row.get(0))
            .optional()?;
        if let Some(project_id) = linked {
            if project_id != p.id {
                return Err(Error::Forbidden(format!("{id} is already linked to another project")));
            }
            if let Some(path) = path {
                let changed = tx.execute(
                    "UPDATE project_repos SET path = ?1 WHERE remote = ?2 AND path IS NOT ?1",
                    params![path.to_string_lossy(), id],
                )?;
                if changed > 0 {
                    record(&tx, "project.updated", p.id, None)?;
                    tx.commit()?;
                }
            }
            return Ok(id);
        }
        tx.execute(
            "INSERT INTO project_repos (project_id, remote, path) VALUES (?1, ?2, ?3)",
            params![p.id, id, path.map(|p| p.to_string_lossy().into_owned())],
        )?;
        record(&tx, "project.updated", p.id, None)?;
        tx.commit()?;
        Ok(id)
    }

    /// Saves `dir` as the folder of its linked repo when the repo has no folder (A-21).
    /// `kartaro mcp` calls it at start.
    pub fn remember_repo_path(&mut self, dir: &Path) -> Result<(), Error> {
        let ids = repo::identities(dir);
        let tx = self.write()?;
        for id in ids {
            let row: Option<(i64, Option<String>)> = tx
                .query_row("SELECT project_id, path FROM project_repos WHERE remote = ?1", [&id], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })
                .optional()?;
            if let Some((project_id, path)) = row {
                if path.is_none() {
                    tx.execute(
                        "UPDATE project_repos SET path = ?1 WHERE remote = ?2",
                        params![dir.to_string_lossy(), id],
                    )?;
                    record(&tx, "project.updated", project_id, None)?;
                    tx.commit()?;
                }
                return Ok(());
            }
        }
        Ok(())
    }

    /// The first saved repo folder of the project that exists on disk (A-21).
    pub fn repo_path(&self, key: &str) -> Result<Option<PathBuf>, Error> {
        let p = find_project(&self.conn, key)?;
        let paths: Vec<String> = column(
            &self.conn,
            "SELECT path FROM project_repos WHERE project_id = ?1 AND path IS NOT NULL ORDER BY rowid",
            p.id,
        )?;
        Ok(paths.into_iter().map(PathBuf::from).find(|p| p.is_dir()))
    }

    /// Finds the project of a directory by its git remotes, then by its path.
    pub fn resolve_project(&self, dir: &Path) -> Result<Option<Project>, Error> {
        for id in repo::identities(dir) {
            let key: Option<String> = self
                .conn
                .query_row(
                    "SELECT p.key FROM project_repos r JOIN projects p ON p.id = r.project_id WHERE r.remote = ?1",
                    [&id],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(key) = key {
                return self.project(&key).map(Some);
            }
        }
        Ok(None)
    }

    // ------------------------------------------------------------------- reads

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

    /// The patches of the code round `round_id`, for the diff view (M-21).
    pub fn code_patches(&self, round_id: i64) -> Result<CodePatches, Error> {
        let (combined, since) = self
            .conn
            .query_row("SELECT patch, since_patch FROM code_rounds WHERE id = ?1", [round_id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?
            .ok_or_else(|| Error::NotFound(format!("no code round {round_id}")))?;
        let mut stmt = self.conn.prepare_cached("SELECT patch FROM code_commits WHERE round_id = ?1 ORDER BY ord")?;
        let commits = stmt.query_map([round_id], |r| r.get(0))?.collect::<Result<_, _>>()?;
        Ok(CodePatches { combined, commits, since })
    }

    /// The commits before and at the end of the last code round of a task, for `repo::since`.
    pub fn last_round_range(&self, reference: &str) -> Result<Option<(String, String)>, Error> {
        let sql = "SELECT from_sha, to_sha FROM code_rounds WHERE task_id = ?1 ORDER BY round DESC LIMIT 1";
        let row = self.conn.query_row(sql, [find_task(&self.conn, reference)?.id], |r| {
            Ok(r.get::<_, Option<String>>(0)?.zip(r.get(1)?))
        });
        Ok(row.optional()?.flatten())
    }

    /// Marks a line note as resolved, or opens it again (P-58). An agent resolves the notes of the
    /// card that it owns. Only the human opens a note again.
    pub fn resolve_note(
        &mut self,
        actor: &Actor,
        reference: &str,
        comment_id: i64,
        resolved: bool,
    ) -> Result<(), Error> {
        if resolved {
            let up = TaskUpdate { resolve_notes: vec![comment_id], ..Default::default() };
            return self.update_task(actor, reference, up).map(|_| ());
        }
        if matches!(actor, Actor::Agent(_)) {
            return Err(Error::Forbidden("only the human can open a note again".into()));
        }
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        set_resolved(&tx, actor, &task, comment_id, false)?;
        record(&tx, "comment.updated", task.project_id, Some(task.id))?;
        tx.commit()?;
        Ok(())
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

    /// The work log of the task `task_id`, oldest first.
    pub fn logs(&self, task_id: i64) -> Result<Vec<WorkLogEntry>, Error> {
        load_logs(&self.conn, task_id)
    }

    /// Attaches the file at `path` to the task (P-19). The file is copied to the `files/`
    /// directory. Any file type is accepted, up to 10 MB.
    /// Reads the file `path` for an attachment. Returns the display name and the bytes.
    /// Any file type is accepted, up to 10 MB. A caller that holds a lock reads the file before
    /// the lock, so the lock does not wait for the disk.
    pub fn read_attachment(path: &Path) -> Result<(String, Vec<u8>), Error> {
        let meta =
            std::fs::metadata(path).map_err(|e| Error::Invalid(format!("cannot read {}: {e}", path.display())))?;
        if !meta.is_file() {
            return Err(Error::Invalid(format!("{} is not a file", path.display())));
        }
        if meta.len() > MAX_ATTACHMENT_BYTES as u64 {
            return Err(Error::Invalid("attachment is larger than 10 MB".into()));
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| Error::Invalid(format!("bad file path {}", path.display())))?;
        let bytes = std::fs::read(path).map_err(|e| Error::Invalid(format!("cannot read {}: {e}", path.display())))?;
        Ok((name.to_string(), bytes))
    }

    pub fn add_attachment(&mut self, actor: &Actor, reference: &str, path: &Path) -> Result<Attachment, Error> {
        let (name, bytes) = Self::read_attachment(path)?;
        self.insert_attachment(actor, reference, &name, None, &bytes)
    }

    /// Attaches `bytes` with the display `name` to the task (P-19). The MIME type comes from
    /// `mime`, or from the file extension when `mime` is `None`.
    pub fn add_attachment_bytes(
        &mut self,
        actor: &Actor,
        reference: &str,
        name: &str,
        mime: Option<&str>,
        bytes: &[u8],
    ) -> Result<Attachment, Error> {
        self.insert_attachment(actor, reference, name, mime, bytes)
    }

    fn insert_attachment(
        &mut self,
        actor: &Actor,
        reference: &str,
        name: &str,
        mime: Option<&str>,
        bytes: &[u8],
    ) -> Result<Attachment, Error> {
        actor.check()?;
        let name = check_attachment(name, bytes)?;
        let mime =
            mime.map(str::trim).filter(|m| !m.is_empty()).map(str::to_string).unwrap_or_else(|| guess_mime(name));
        // The file goes to disk before the transaction. The write lock does not wait for the disk.
        let file = self.write_file(name, bytes)?;
        let dir = self.files.clone();
        let result = (|| -> Result<Attachment, Error> {
            let tx = self.write()?;
            let task = find_task(&tx, reference)?;
            let mut attachment = insert_attachment_row(&tx, actor, &task, &file, name, &mime, bytes.len() as i64)?;
            // The caller gets the path, as `task_detail` gives it.
            attachment.file = dir.join(&attachment.file).to_string_lossy().into_owned();
            tx.commit()?;
            Ok(attachment)
        })();
        if result.is_err() {
            remove_files(&self.files, [&file]);
        }
        result
    }

    /// Writes `bytes` to the `files/` directory with a unique name. Returns the file name.
    fn write_file(&self, name: &str, bytes: &[u8]) -> Result<String, Error> {
        std::fs::create_dir_all(&self.files)
            .map_err(|e| Error::Invalid(format!("cannot create {}: {e}", self.files.display())))?;
        let file = unique_file_name(name);
        let path = self.files.join(&file);
        std::fs::write(&path, bytes).map_err(|e| Error::Invalid(format!("cannot write {}: {e}", path.display())))?;
        Ok(file)
    }

    /// Removes the attachment `attachment_id` of `reference` and its file. Any actor can
    /// delete (P-19).
    pub fn delete_attachment(&mut self, reference: &str, attachment_id: i64) -> Result<(), Error> {
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        let file: String = tx
            .query_row(
                "SELECT file FROM attachments WHERE id = ?1 AND task_id = ?2",
                params![attachment_id, task.id],
                |r| r.get(0),
            )
            .map_err(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => {
                    Error::NotFound(format!("no attachment {attachment_id} in {reference}"))
                }
                e => Error::Db(e),
            })?;
        tx.execute("DELETE FROM attachments WHERE id = ?1", params![attachment_id])?;
        record(&tx, "attachment.deleted", task.project_id, Some(task.id))?;
        tx.commit()?;
        remove_files(&self.files, [file]);
        Ok(())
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

    // ------------------------------------------------------------------ writes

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

    /// Writes the images of the code round of `up` to the `files/` directory and sets their file
    /// name in `CodeFile::image` (M-22). Returns the written file names, for the clean-up on an
    /// error. An error removes the files that this call wrote.
    fn write_code_images(&self, up: &mut TaskUpdate) -> Result<Vec<String>, Error> {
        let Some(CodeChange::Round(snap)) = up.code.as_mut() else { return Ok(Vec::new()) };
        let mut written = Vec::new();
        for image in &snap.images {
            let file = match self.write_file(&image.path, &image.bytes) {
                Ok(file) => file,
                Err(e) => {
                    remove_files(&self.files, &written);
                    return Err(e);
                }
            };
            if let Some(f) = snap.files.iter_mut().find(|f| f.path == image.path) {
                f.image = Some(file.clone());
            }
            written.push(file);
        }
        Ok(written)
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

    /// The owner agent asks a question. The task moves to `awaiting_human`.
    pub fn ask_human(&mut self, agent: &str, reference: &str, questions: &[Question]) -> Result<Task, Error> {
        let actor = Actor::agent(agent)?;
        let agent = actor.name();
        check_questions(questions)?;
        let body = questions.iter().map(|q| q.question.trim()).collect::<Vec<_>>().join("\n");
        check_comment(&body)?;
        let data = serde_json::to_string(questions).map_err(|e| Error::Invalid(e.to_string()))?;
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        if task.owner.as_deref() != Some(agent) {
            return Err(Error::Forbidden(format!(
                "only the owner can ask about {}; claim it first (status doing)",
                task.reference
            )));
        }
        if task.status != Status::Doing {
            return Err(Error::Invalid(format!("{} is {}, not doing", task.reference, task.status)));
        }
        let ts = now();
        insert_comment(&tx, task.id, &actor, CommentKind::Question, &body, Some(data), ts)?;
        let pos = next_position(&tx, task.project_id, Status::AwaitingHuman)?;
        tx.execute(
            "UPDATE tasks SET status = 'awaiting_human', position = ?1, status_at = ?2, updated_at = ?2, lease_at = ?2
             WHERE id = ?3",
            params![pos, ts, task.id],
        )?;
        record(&tx, "comment.added", task.project_id, Some(task.id))?;
        record(&tx, "task.moved", task.project_id, Some(task.id))?;
        record_change(&tx, task.id, "status", Status::Doing.as_str(), Status::AwaitingHuman.as_str(), &actor, ts)?;
        let task = load_task(&tx, task.id)?;
        tx.commit()?;
        Ok(task)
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

    /// The human answers the last question: one answer for each question.
    /// The task goes back to `doing` with the same owner.
    pub fn answer(&mut self, reference: &str, answers: &[Answer]) -> Result<Task, Error> {
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        if task.status != Status::AwaitingHuman {
            return Err(Error::Invalid(format!("{} does not wait for a decision", task.reference)));
        }
        let comments = load_comments(&tx, task.id)?;
        let Some(index) = comments.iter().rposition(|c| c.kind == CommentKind::Question) else {
            return Err(Error::Invalid(format!("{} has no question", task.reference)));
        };
        if answer_of(&comments, comments[index].id).is_some() {
            return Err(Error::Invalid(format!("{} already has an answer", task.reference)));
        }
        let question = &comments[index];
        let answers = check_answers(&question.questions, answers)?;
        let body = answer_text(&question.questions, &answers);
        check_comment(&body)?;
        let data = serde_json::to_string(&answers).map_err(|e| Error::Invalid(e.to_string()))?;
        let ts = now();
        insert_comment(&tx, task.id, &Actor::Human, CommentKind::Answer, &body, Some(data), ts)?;
        let pos = next_position(&tx, task.project_id, Status::Doing)?;
        tx.execute(
            "UPDATE tasks SET status = 'doing', position = ?1, status_at = ?2, updated_at = ?2,
                              lease_at = CASE WHEN owner IS NOT NULL THEN ?2 END WHERE id = ?3",
            params![pos, ts, task.id],
        )?;
        record(&tx, "comment.added", task.project_id, Some(task.id))?;
        record_human_move(&tx, &task)?;
        record_change(
            &tx,
            task.id,
            "status",
            Status::AwaitingHuman.as_str(),
            Status::Doing.as_str(),
            &Actor::Human,
            ts,
        )?;
        let task = load_task(&tx, task.id)?;
        tx.commit()?;
        Ok(task)
    }

    /// Returns the last question and its human answer, if there is one.
    /// A task with no question comment gives `None`.
    pub fn decision(&self, reference: &str) -> Result<Option<(Comment, Comment)>, Error> {
        let task = self.task(reference)?;
        let comments = load_comments(&self.conn, task.id)?;
        let Some(q) = comments.iter().rposition(|c| c.kind == CommentKind::Question) else {
            return Ok(None);
        };
        let answer = answer_of(&comments, comments[q].id).cloned();
        Ok(answer.map(|a| (comments[q].clone(), a)))
    }

    /// Returns `true` when the task has a `question` comment.
    pub fn has_question(&self, reference: &str) -> Result<bool, Error> {
        let task = self.task(reference)?;
        let found: i64 = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM comments WHERE task_id = ?1 AND kind = 'question' AND data IS NOT NULL AND data != '[]')",
            [task.id],
            |r| r.get(0),
        )?;
        Ok(found != 0)
    }

    /// Changes the text of a `note` comment and sets `edited_at`.
    /// A human changes any note comment. An agent changes only its own note comments.
    pub fn update_comment(
        &mut self,
        actor: &Actor,
        reference: &str,
        comment_id: i64,
        body: &str,
    ) -> Result<Comment, Error> {
        actor.check()?;
        check_comment(body)?;
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        let comment = find_comment(&tx, task.id, comment_id)?;
        check_comment_change(actor, &comment)?;
        tx.execute("UPDATE comments SET body = ?1, edited_at = ?2 WHERE id = ?3", params![body, now(), comment.id])?;
        record(&tx, "comment.updated", task.project_id, Some(task.id))?;
        let updated = find_comment(&tx, task.id, comment.id)?;
        tx.commit()?;
        Ok(updated)
    }

    /// Deletes a `note` comment.
    /// A human deletes any note comment. An agent deletes only its own note comments.
    pub fn delete_comment(&mut self, actor: &Actor, reference: &str, comment_id: i64) -> Result<(), Error> {
        actor.check()?;
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        let comment = find_comment(&tx, task.id, comment_id)?;
        check_comment_change(actor, &comment)?;
        tx.execute("DELETE FROM comments WHERE id = ?1", [comment.id])?;
        record(&tx, "comment.deleted", task.project_id, Some(task.id))?;
        tx.commit()?;
        Ok(())
    }

    /// Adds a line to the work log of a task (P-16). The log is append-only.
    /// A line of the owner agent renews the lease.
    pub fn add_log(&mut self, actor: &Actor, reference: &str, body: &str) -> Result<WorkLogEntry, Error> {
        actor.check()?;
        check_comment(body)?;
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        let ts = now();
        let (author_kind, author) = match actor {
            Actor::Human => (HUMAN, HUMAN),
            Actor::Agent(name) => ("agent", name.as_str()),
        };
        tx.execute(
            "INSERT INTO work_log (task_id, author_kind, author, body, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![task.id, author_kind, author, body, ts],
        )?;
        let id = tx.last_insert_rowid();
        if let Actor::Agent(me) = actor
            && task.owner.as_deref() == Some(me.as_str())
        {
            tx.execute("UPDATE tasks SET lease_at = ?1 WHERE id = ?2", params![ts, task.id])?;
        }
        record(&tx, "task.log", task.project_id, Some(task.id))?;
        tx.commit()?;
        Ok(WorkLogEntry {
            id,
            author_kind: author_kind.into(),
            author: author.into(),
            body: body.into(),
            created_at: ts,
        })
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

    /// Blocks until the human answers the last question. `Some(timeout)` ends the wait after
    /// the timeout (`WaitEnd::Timeout`). `None` waits with no limit.
    /// The wait also ends when the task is no longer in `awaiting_human`: the human moved the
    /// card without an answer (`WaitEnd::Left`).
    /// A task with no question comment gives `WaitEnd::NoQuestion` at once (M-19).
    /// It sleeps until the database changes (A-24), so it costs almost nothing.
    pub fn wait_for_decision(&self, reference: &str, timeout: Option<std::time::Duration>) -> Result<WaitEnd, Error> {
        let end = timeout.map(|timeout| std::time::Instant::now() + timeout);
        let mut watch = self.watch();
        let mut version = -1;
        loop {
            let left = end.map(|end| end.saturating_duration_since(std::time::Instant::now()));
            let v = self.wait_change(&mut watch, version, left)?;
            if v != version {
                version = v;
                // Read the status before the answer. An answer that comes between the two reads
                // is then in the answer read, and the wait does not miss it.
                let waiting = self.task(reference)?.status == Status::AwaitingHuman;
                let asked = self.has_question(reference)?;
                if let Some((question, answer)) = self.decision(reference)? {
                    return Ok(WaitEnd::Answer(Box::new(question), Box::new(answer)));
                }
                if !asked {
                    return Ok(WaitEnd::NoQuestion);
                }
                if !waiting {
                    return Ok(WaitEnd::Left);
                }
            }
            if end.is_some_and(|end| std::time::Instant::now() >= end) {
                return Ok(WaitEnd::Timeout);
            }
        }
    }

    // ------------------------------------------------------------------ events

    /// SQLite changes this value when another connection commits.
    pub fn data_version(&self) -> Result<i64, Error> {
        Ok(self.conn.query_row("PRAGMA data_version", [], |r| r.get(0))?)
    }

    /// The signal for `wait_change`. Make it before the first read of the data.
    pub fn watch(&self) -> Watch {
        Watch::new(self.conn.path().filter(|p| !p.is_empty()).map(Path::new))
    }

    /// Sleeps until `data_version` is not `seen`, or until the end of `limit`. Returns `data_version`.
    /// `None` has no limit. A process that waits here does almost no work (A-24).
    pub fn wait_change(&self, watch: &mut Watch, seen: i64, limit: Option<Duration>) -> Result<i64, Error> {
        let end = limit.map(|limit| std::time::Instant::now() + limit);
        loop {
            let version = self.data_version()?;
            let left = end.map_or(Duration::MAX, |end| end.saturating_duration_since(std::time::Instant::now()));
            if version != seen || left.is_zero() {
                return Ok(version);
            }
            watch.sleep(left);
        }
    }

    pub fn last_seq(&self) -> Result<i64, Error> {
        Ok(self.conn.query_row("SELECT COALESCE(MAX(seq), 0) FROM events", [], |r| r.get(0))?)
    }

    /// Returns events after `seq`. `None` means the cursor is too old: read everything again.
    pub fn events_since(&self, seq: i64) -> Result<Option<Vec<Event>>, Error> {
        let oldest: i64 = self.conn.query_row("SELECT COALESCE(MIN(seq), 0) FROM events", [], |r| r.get(0))?;
        if oldest > seq + 1 {
            return Ok(None);
        }
        let mut stmt = self.conn.prepare_cached(
            "SELECT seq, kind, project_id, task_id, created_at, human_move, project_key
             FROM events WHERE seq > ?1 ORDER BY seq",
        )?;
        let rows = stmt.query_map([seq], |r| {
            Ok(Event {
                seq: r.get(0)?,
                kind: r.get(1)?,
                project_id: r.get(2)?,
                task_id: r.get(3)?,
                created_at: r.get(4)?,
                human_move: r.get(5)?,
                project_key: r.get(6)?,
            })
        })?;
        Ok(Some(rows.collect::<Result<_, _>>()?))
    }

    /// Deletes old events. The GUI calls this at start.
    pub fn prune_events(&mut self) -> Result<(), Error> {
        self.conn.execute("DELETE FROM events WHERE seq <= (SELECT MAX(seq) FROM events) - ?1", [EVENT_RETENTION])?;
        Ok(())
    }
}

/// Inserts the line note `note` as a comment. The round must be a round of the task.
fn insert_note(tx: &Transaction, task_id: i64, actor: &Actor, note: &LineNote, ts: i64) -> Result<(), Error> {
    let at = &note.at;
    let ok: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM code_rounds WHERE id = ?1 AND task_id = ?2)",
        params![at.round_id, task_id],
        |r| r.get(0),
    )?;
    if !ok {
        return Err(Error::Invalid("a line note is for a code round of another task".into()));
    }
    tx.execute(
        "INSERT INTO comments (task_id, author_kind, author, kind, body, created_at, round_id, path, line, side, code,
                               start_line, start_side)
         VALUES (?1, ?2, ?3, ?11, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?12, ?13)",
        params![
            task_id,
            actor.kind(),
            actor.name(),
            note.body,
            ts,
            at.round_id,
            at.path,
            at.line,
            at.side.as_str(),
            at.code,
            CommentKind::Note.as_str(),
            at.start,
            at.start_side.as_str()
        ],
    )?;
    Ok(())
}

fn insert_comment(
    tx: &Transaction,
    task_id: i64,
    actor: &Actor,
    kind: CommentKind,
    body: &str,
    data: Option<String>,
    ts: i64,
) -> Result<(), Error> {
    tx.execute(
        "INSERT INTO comments (task_id, author_kind, author, kind, body, data, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![task_id, actor.kind(), actor.name(), kind.as_str(), body, data, ts],
    )?;
    Ok(())
}
