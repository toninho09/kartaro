//! SQLite connection setup and schema migrations.

use rusqlite::{Connection, TransactionBehavior};
use std::path::{Path, PathBuf};

use crate::Error;

/// Each entry is one migration. The index + 1 is the `user_version` after it runs.
/// Append new migrations. Do not edit old ones.
const MIGRATIONS: &[&str] = &[
    r#"
CREATE TABLE projects (
    id                INTEGER PRIMARY KEY,
    key               TEXT NOT NULL UNIQUE,
    name              TEXT NOT NULL,
    position          REAL NOT NULL,
    agents_can_finish INTEGER NOT NULL DEFAULT 0,
    next_number       INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE project_repos (
    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    remote     TEXT NOT NULL UNIQUE
);

CREATE TABLE tasks (
    id          INTEGER PRIMARY KEY,
    project_id  INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    number      INTEGER NOT NULL,
    title       TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    status      TEXT NOT NULL,
    position    REAL NOT NULL,
    priority    INTEGER,
    human_only  INTEGER NOT NULL DEFAULT 0,
    owner       TEXT,
    created_by  TEXT NOT NULL,
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL,
    UNIQUE (project_id, number)
);
CREATE INDEX tasks_board ON tasks(project_id, status, position);
CREATE INDEX tasks_status ON tasks(status);

CREATE TABLE task_tags (
    task_id INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    tag     TEXT NOT NULL,
    PRIMARY KEY (task_id, tag)
) WITHOUT ROWID;
CREATE INDEX task_tags_tag ON task_tags(tag);

CREATE TABLE task_deps (
    task_id     INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    waits_on_id INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    PRIMARY KEY (task_id, waits_on_id)
) WITHOUT ROWID;
CREATE INDEX task_deps_waits_on ON task_deps(waits_on_id);

CREATE TABLE comments (
    id          INTEGER PRIMARY KEY,
    task_id     INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    author_kind TEXT NOT NULL,
    author      TEXT NOT NULL,
    kind        TEXT NOT NULL,
    body        TEXT NOT NULL,
    options     TEXT,
    created_at  INTEGER NOT NULL
);
CREATE INDEX comments_task ON comments(task_id, id);

CREATE TABLE events (
    seq        INTEGER PRIMARY KEY AUTOINCREMENT,
    kind       TEXT NOT NULL,
    project_id INTEGER,
    task_id    INTEGER,
    created_at INTEGER NOT NULL
);
"#,
    // 2: structured questions. `data` holds the questions (question rows) or the answers (answer rows) as JSON.
    r#"
ALTER TABLE comments RENAME COLUMN options TO data;
UPDATE comments SET data = json_array(json_object(
    'header', '',
    'question', body,
    'options', json((SELECT json_group_array(json_object('label', value, 'description', '')) FROM json_each(comments.data))),
    'multi_select', json('false')
)) WHERE kind = 'question';
"#,
    // 3: the time the task entered its current status.
    r#"
ALTER TABLE tasks ADD COLUMN status_at INTEGER;
UPDATE tasks SET status_at = updated_at;
"#,
    // 4: an archived project is hidden from the board and the lists.
    r#"
ALTER TABLE projects ADD COLUMN archived INTEGER NOT NULL DEFAULT 0;
"#,
    // 5: the time a comment was edited. NULL when the comment is not edited.
    r#"
ALTER TABLE comments ADD COLUMN edited_at INTEGER;
"#,
    // 6: the history of the changes of each task.
    r#"
CREATE TABLE task_changes (
    id         INTEGER PRIMARY KEY,
    task_id    INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    field      TEXT NOT NULL,
    old_value  TEXT NOT NULL,
    new_value  TEXT NOT NULL,
    actor_kind TEXT NOT NULL,
    actor_name TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE INDEX task_changes_task ON task_changes(task_id, id);
"#,
    // 7: the checklist steps of a task, as JSON `[{text, done}]`.
    r#"
ALTER TABLE tasks ADD COLUMN steps TEXT NOT NULL DEFAULT '[]';
"#,
    // 8: a paused project gives no new task to the agents (P-14).
    r#"
ALTER TABLE projects ADD COLUMN paused INTEGER NOT NULL DEFAULT 0;
"#,
    // 9: the time of the last signal from the owner agent (P-15).
    r#"
ALTER TABLE tasks ADD COLUMN lease_at INTEGER;
"#,
    // 10: the work log of a task: short lines, append-only (P-16).
    r#"
CREATE TABLE work_log (
    id          INTEGER PRIMARY KEY,
    task_id     INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    author_kind TEXT NOT NULL,
    author      TEXT NOT NULL,
    body        TEXT NOT NULL,
    created_at  INTEGER NOT NULL
);
CREATE INDEX work_log_task ON work_log(task_id, id);
"#,
    // 11: the WIP limit for doing of a project. 0 = no limit (P-17).
    r#"
ALTER TABLE projects ADD COLUMN wip_limit INTEGER NOT NULL DEFAULT 0;
"#,
    // 12: the time the human last opened the task. NULL = never opened (G-43).
    r#"
ALTER TABLE tasks ADD COLUMN seen_at INTEGER;
"#,
    // 13: the files attached to a task (P-19).
    r#"
CREATE TABLE attachments (
    id         INTEGER PRIMARY KEY,
    task_id    INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    comment_id INTEGER REFERENCES comments(id) ON DELETE CASCADE,
    file       TEXT NOT NULL,
    name       TEXT NOT NULL,
    mime       TEXT NOT NULL,
    size       INTEGER NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE INDEX attachments_task ON attachments(task_id, id);
"#,
    // 14: Reject invalid task statuses on writes.
    r#"
CREATE TRIGGER tasks_status_insert BEFORE INSERT ON tasks
WHEN NEW.status NOT IN ('backlog', 'todo', 'doing', 'awaiting_human', 'review', 'done', 'closed')
BEGIN SELECT RAISE(ABORT, 'invalid task status'); END;
CREATE TRIGGER tasks_status_update BEFORE UPDATE OF status ON tasks
WHEN NEW.status NOT IN ('backlog', 'todo', 'doing', 'awaiting_human', 'review', 'done', 'closed')
BEGIN SELECT RAISE(ABORT, 'invalid task status'); END;
"#,
    // 15: Identify human moves in the GUI event feed.
    "ALTER TABLE events ADD COLUMN human_move INTEGER NOT NULL DEFAULT 0;",
    // 16: The project key at event time, so a deleted project keeps its key.
    "ALTER TABLE events ADD COLUMN project_key TEXT;",
    // 17: the icon of a project. Empty = the first letter (G-59).
    "ALTER TABLE projects ADD COLUMN icon TEXT NOT NULL DEFAULT '';",
    // 18: the color of a project. Empty = the color from the key (G-62).
    "ALTER TABLE projects ADD COLUMN color TEXT NOT NULL DEFAULT '';",
    // 19: `attachments.file` holds only the file name. The path is `files/` next to the database.
    // The recursive CTE gives the position of the last `/` of each old absolute path.
    r#"
WITH RECURSIVE slashes(id, file, i) AS (
    SELECT id, file, instr(file, '/') FROM attachments WHERE file LIKE '%/%'
    UNION ALL
    SELECT id, file, i + instr(substr(file, i + 1), '/') FROM slashes
    WHERE instr(substr(file, i + 1), '/') > 0
)
UPDATE attachments
SET file = substr(file, (SELECT max(i) FROM slashes WHERE slashes.id = attachments.id) + 1)
WHERE file LIKE '%/%';
"#,
    // 20: the activity feed orders by time (G-44).
    r#"
CREATE INDEX IF NOT EXISTS task_changes_created_at ON task_changes(created_at);
CREATE INDEX IF NOT EXISTS comments_created_at ON comments(created_at);
"#,
    // 21: code rounds and line notes (M-21).
    r#"
CREATE TABLE code_rounds (
    id          INTEGER PRIMARY KEY,
    task_id     INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    round       INTEGER NOT NULL,
    author_kind TEXT NOT NULL,
    author      TEXT NOT NULL,
    branch      TEXT,
    base        TEXT,
    files       TEXT NOT NULL,
    added       INTEGER NOT NULL,
    removed     INTEGER NOT NULL,
    patch       TEXT,
    created_at  INTEGER NOT NULL,
    UNIQUE (task_id, round)
);
CREATE TABLE code_commits (
    round_id     INTEGER NOT NULL REFERENCES code_rounds(id) ON DELETE CASCADE,
    ord          INTEGER NOT NULL,
    sha          TEXT NOT NULL,
    subject      TEXT NOT NULL,
    author       TEXT NOT NULL,
    committed_at INTEGER NOT NULL,
    patch        TEXT NOT NULL,
    PRIMARY KEY (round_id, ord)
);
ALTER TABLE comments ADD COLUMN round_id INTEGER REFERENCES code_rounds(id) ON DELETE SET NULL;
ALTER TABLE comments ADD COLUMN path TEXT;
ALTER TABLE comments ADD COLUMN line INTEGER;
ALTER TABLE comments ADD COLUMN side TEXT;
ALTER TABLE comments ADD COLUMN code TEXT;
"#,
    // 22: the first line of a line note on many lines. NULL means the note is on one line.
    r#"
ALTER TABLE comments ADD COLUMN start_line INTEGER;
ALTER TABLE comments ADD COLUMN start_side TEXT;
"#,
    // 23: the folder of a linked repo (A-21), the check of a project (P-29) and subtasks (P-30).
    r#"
ALTER TABLE project_repos ADD COLUMN path TEXT;
ALTER TABLE projects ADD COLUMN check_command TEXT NOT NULL DEFAULT '';
ALTER TABLE projects ADD COLUMN check_timeout_s INTEGER NOT NULL DEFAULT 300;
ALTER TABLE code_rounds ADD COLUMN check_secs INTEGER;
ALTER TABLE tasks ADD COLUMN parent_id INTEGER REFERENCES tasks(id) ON DELETE CASCADE;
CREATE INDEX tasks_parent ON tasks(parent_id);
"#,
    // 24: the status `closed` is now `archived` (P-31).
    r#"
DROP TRIGGER tasks_status_insert;
DROP TRIGGER tasks_status_update;
UPDATE tasks SET status = 'archived' WHERE status = 'closed';
UPDATE task_changes SET old_value = 'archived' WHERE field = 'status' AND old_value = 'closed';
UPDATE task_changes SET new_value = 'archived' WHERE field = 'status' AND new_value = 'closed';
CREATE TRIGGER tasks_status_insert BEFORE INSERT ON tasks
WHEN NEW.status NOT IN ('backlog', 'todo', 'doing', 'awaiting_human', 'review', 'done', 'archived')
BEGIN SELECT RAISE(ABORT, 'invalid task status'); END;
CREATE TRIGGER tasks_status_update BEFORE UPDATE OF status ON tasks
WHEN NEW.status NOT IN ('backlog', 'todo', 'doing', 'awaiting_human', 'review', 'done', 'archived')
BEGIN SELECT RAISE(ABORT, 'invalid task status'); END;
"#,
    // 25: the workflow of a project and the runs that it starts (P-32).
    r#"
ALTER TABLE projects ADD COLUMN workflow TEXT NOT NULL DEFAULT '{}';
CREATE TABLE runs (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    task_id    INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    rule       TEXT NOT NULL,
    entry      INTEGER NOT NULL,
    agent      TEXT NOT NULL,
    mode       TEXT NOT NULL,
    prompt     TEXT NOT NULL,
    state      TEXT NOT NULL,
    reason     TEXT NOT NULL DEFAULT '',
    folder     TEXT,
    branch     TEXT,
    verdict    TEXT,
    created_at INTEGER NOT NULL,
    started_at INTEGER NOT NULL,
    ended_at   INTEGER
);
CREATE INDEX runs_task ON runs(task_id, id);
CREATE UNIQUE INDEX runs_active ON runs(task_id) WHERE state IN ('queued', 'starting', 'running', 'waiting');
"#,
    // 26: the merge of the branch of a card (P-34).
    r#"
ALTER TABLE projects ADD COLUMN merge_prefs TEXT NOT NULL DEFAULT '{}';
CREATE TABLE merges (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    task_id       INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    branch        TEXT NOT NULL,
    branch_commit TEXT NOT NULL,
    target        TEXT NOT NULL,
    merge_commit  TEXT NOT NULL,
    kind          TEXT NOT NULL,
    delete_branch INTEGER NOT NULL,
    created_at    INTEGER NOT NULL
);
CREATE INDEX merges_task ON merges(task_id, id);
"#,
    // 27: the plans of the agents (P-35).
    r#"
CREATE TABLE plans (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    goal       TEXT NOT NULL,
    agent      TEXT NOT NULL,
    state      TEXT NOT NULL,
    items      TEXT NOT NULL DEFAULT '[]',
    revision   INTEGER NOT NULL DEFAULT 0,
    reason     TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
"#,
    // 28: the draft with the changes of the human, and the request to the agent (P-36).
    r#"
ALTER TABLE plans ADD COLUMN edits TEXT NOT NULL DEFAULT '';
ALTER TABLE plans ADD COLUMN asked TEXT NOT NULL DEFAULT '';
ALTER TABLE plans ADD COLUMN previous TEXT NOT NULL DEFAULT '[]';
"#,
    // 29: the decisions of a plan, and the plan of each card (P-37). `plan_item` is the position from 1.
    r#"
ALTER TABLE plans ADD COLUMN summary TEXT NOT NULL DEFAULT '';
ALTER TABLE tasks ADD COLUMN plan_id INTEGER REFERENCES plans(id) ON DELETE SET NULL;
ALTER TABLE tasks ADD COLUMN plan_item INTEGER;
CREATE INDEX idx_tasks_plan ON tasks(plan_id) WHERE plan_id IS NOT NULL;
"#,
    // 30: the conversations of the agents (P-39). `session` is empty when Kartaro does not know the ID.
    r#"
CREATE TABLE agent_sessions (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    run_id     INTEGER REFERENCES runs(id) ON DELETE CASCADE,
    plan_id    INTEGER REFERENCES plans(id) ON DELETE CASCADE,
    agent      TEXT NOT NULL,
    session    TEXT NOT NULL,
    folder     TEXT NOT NULL,
    closed     INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    started_at INTEGER NOT NULL,
    ended_at   INTEGER,
    CHECK ((run_id IS NULL) <> (plan_id IS NULL))
);
CREATE INDEX agent_sessions_run ON agent_sessions(run_id) WHERE run_id IS NOT NULL;
CREATE INDEX agent_sessions_plan ON agent_sessions(plan_id) WHERE plan_id IS NOT NULL;
"#,
    // 31: the time, the tokens and the cost of a conversation (P-40). NULL: not known.
    r#"
ALTER TABLE agent_sessions ADD COLUMN work_secs INTEGER;
ALTER TABLE agent_sessions ADD COLUMN input INTEGER;
ALTER TABLE agent_sessions ADD COLUMN output INTEGER;
ALTER TABLE agent_sessions ADD COLUMN cache_read INTEGER;
ALTER TABLE agent_sessions ADD COLUMN cache_write INTEGER;
ALTER TABLE agent_sessions ADD COLUMN cost REAL;
"#,
    // 32: the agent of one card and the model of a run (P-41). NULL and '': the workflow or the CLI decides.
    r#"
ALTER TABLE tasks ADD COLUMN agent TEXT;
ALTER TABLE tasks ADD COLUMN model TEXT NOT NULL DEFAULT '';
ALTER TABLE runs ADD COLUMN model TEXT NOT NULL DEFAULT '';
"#,
    // 33: the check of a merge (P-42): '', 'passed' or 'failed' (the human merged all the same).
    r#"
ALTER TABLE merges ADD COLUMN check_result TEXT NOT NULL DEFAULT '';
"#,
    // 34: the memory of a project (P-43). `pending` = 1: the human did not accept the note yet.
    r#"
CREATE TABLE project_notes (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    body       TEXT NOT NULL,
    author     TEXT NOT NULL,
    pending    INTEGER NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE INDEX project_notes_project ON project_notes(project_id);
"#,
    // 35: the effort and the agent profile of a card, a run and a plan (P-44). '': the default.
    r#"
ALTER TABLE tasks ADD COLUMN effort TEXT NOT NULL DEFAULT '';
ALTER TABLE tasks ADD COLUMN profile TEXT NOT NULL DEFAULT '';
ALTER TABLE runs ADD COLUMN effort TEXT NOT NULL DEFAULT '';
ALTER TABLE runs ADD COLUMN profile TEXT NOT NULL DEFAULT '';
ALTER TABLE plans ADD COLUMN model TEXT NOT NULL DEFAULT '';
ALTER TABLE plans ADD COLUMN effort TEXT NOT NULL DEFAULT '';
ALTER TABLE plans ADD COLUMN profile TEXT NOT NULL DEFAULT '';
"#,
    // 36: a conversation of "Run agent" belongs to a task (P-45). SQLite cannot change a CHECK, so the table is new.
    r#"
CREATE TABLE agent_sessions_new (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    run_id      INTEGER REFERENCES runs(id) ON DELETE CASCADE,
    plan_id     INTEGER REFERENCES plans(id) ON DELETE CASCADE,
    task_id     INTEGER REFERENCES tasks(id) ON DELETE CASCADE,
    agent       TEXT NOT NULL,
    session     TEXT NOT NULL,
    folder      TEXT NOT NULL,
    closed      INTEGER NOT NULL DEFAULT 0,
    created_at  INTEGER NOT NULL,
    started_at  INTEGER NOT NULL,
    ended_at    INTEGER,
    work_secs   INTEGER,
    input       INTEGER,
    output      INTEGER,
    cache_read  INTEGER,
    cache_write INTEGER,
    cost        REAL,
    CHECK ((run_id IS NOT NULL) + (plan_id IS NOT NULL) + (task_id IS NOT NULL) = 1)
);
INSERT INTO agent_sessions_new (id, run_id, plan_id, agent, session, folder, closed, created_at, started_at, ended_at,
    work_secs, input, output, cache_read, cache_write, cost)
SELECT id, run_id, plan_id, agent, session, folder, closed, created_at, started_at, ended_at,
    work_secs, input, output, cache_read, cache_write, cost FROM agent_sessions;
DROP TABLE agent_sessions;
ALTER TABLE agent_sessions_new RENAME TO agent_sessions;
CREATE INDEX agent_sessions_run ON agent_sessions(run_id) WHERE run_id IS NOT NULL;
CREATE INDEX agent_sessions_plan ON agent_sessions(plan_id) WHERE plan_id IS NOT NULL;
CREATE INDEX agent_sessions_task ON agent_sessions(task_id) WHERE task_id IS NOT NULL;
"#,
    // 37: the schedules of a project and their starts (P-47). `action` and `timing` are JSON.
    r#"
CREATE TABLE schedules (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    name       TEXT NOT NULL,
    enabled    INTEGER NOT NULL DEFAULT 1,
    action     TEXT NOT NULL,
    timing     TEXT NOT NULL,
    catch_up   INTEGER NOT NULL,
    overlap    INTEGER NOT NULL,
    next_at    INTEGER,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE INDEX schedules_project ON schedules(project_id);
CREATE INDEX schedules_next ON schedules(next_at) WHERE next_at IS NOT NULL;
CREATE TABLE schedule_runs (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    schedule_id INTEGER NOT NULL REFERENCES schedules(id) ON DELETE CASCADE,
    due_at      INTEGER NOT NULL,
    state       TEXT NOT NULL,
    reason      TEXT NOT NULL DEFAULT '',
    task_id     INTEGER REFERENCES tasks(id) ON DELETE SET NULL,
    agent       TEXT NOT NULL DEFAULT '',
    model       TEXT NOT NULL DEFAULT '',
    effort      TEXT NOT NULL DEFAULT '',
    profile     TEXT NOT NULL DEFAULT '',
    prompt      TEXT NOT NULL DEFAULT '',
    folder      TEXT,
    created_at  INTEGER NOT NULL,
    started_at  INTEGER,
    ended_at    INTEGER
);
CREATE INDEX schedule_runs_schedule ON schedule_runs(schedule_id);
CREATE INDEX schedule_runs_task ON schedule_runs(task_id) WHERE task_id IS NOT NULL;
"#,
    // 38: an interval has a start (P-48). The next start does not change.
    r#"
UPDATE schedules
SET timing = json_object('every', json_object('hours', json_extract(timing, '$.every'),
                                              'start', coalesce(next_at, created_at)))
WHERE json_type(timing, '$.every') = 'integer';
"#,
    // 39: a conversation belongs to a project (P-52), so its cost stays when the card, the plan or the
    // start of a schedule goes away. SQLite cannot change a CHECK, so the table is new.
    r#"
CREATE TABLE agent_sessions_new (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id      INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    kind            TEXT NOT NULL,
    run_id          INTEGER REFERENCES runs(id) ON DELETE SET NULL,
    plan_id         INTEGER REFERENCES plans(id) ON DELETE SET NULL,
    task_id         INTEGER REFERENCES tasks(id) ON DELETE SET NULL,
    schedule_run_id INTEGER REFERENCES schedule_runs(id) ON DELETE SET NULL,
    agent           TEXT NOT NULL,
    session         TEXT NOT NULL,
    folder          TEXT NOT NULL,
    closed          INTEGER NOT NULL DEFAULT 0,
    created_at      INTEGER NOT NULL,
    started_at      INTEGER NOT NULL,
    ended_at        INTEGER,
    work_secs       INTEGER,
    input           INTEGER,
    output          INTEGER,
    cache_read      INTEGER,
    cache_write     INTEGER,
    cost            REAL,
    CHECK ((run_id IS NOT NULL) + (plan_id IS NOT NULL) + (task_id IS NOT NULL) + (schedule_run_id IS NOT NULL) <= 1)
);
INSERT INTO agent_sessions_new (id, project_id, kind, run_id, plan_id, task_id, agent, session, folder, closed,
    created_at, started_at, ended_at, work_secs, input, output, cache_read, cache_write, cost)
SELECT s.id, COALESCE(t.project_id, l.project_id),
    CASE WHEN s.run_id IS NOT NULL THEN 'run' WHEN s.plan_id IS NOT NULL THEN 'plan' ELSE 'task' END,
    s.run_id, s.plan_id, s.task_id, s.agent, s.session, s.folder, s.closed,
    s.created_at, s.started_at, s.ended_at, s.work_secs, s.input, s.output, s.cache_read, s.cache_write, s.cost
FROM agent_sessions s LEFT JOIN runs r ON r.id = s.run_id LEFT JOIN tasks t ON t.id = COALESCE(r.task_id, s.task_id)
    LEFT JOIN plans l ON l.id = s.plan_id;
DROP TABLE agent_sessions;
ALTER TABLE agent_sessions_new RENAME TO agent_sessions;
CREATE INDEX agent_sessions_project ON agent_sessions(project_id);
CREATE INDEX agent_sessions_run ON agent_sessions(run_id) WHERE run_id IS NOT NULL;
CREATE INDEX agent_sessions_plan ON agent_sessions(plan_id) WHERE plan_id IS NOT NULL;
CREATE INDEX agent_sessions_task ON agent_sessions(task_id) WHERE task_id IS NOT NULL;
CREATE INDEX agent_sessions_schedule ON agent_sessions(schedule_run_id) WHERE schedule_run_id IS NOT NULL;
"#,
    // 40: the wait for the usage limit of an agent CLI (P-56). `resume_at` is on a queued run that
    // Kartaro starts again by itself.
    r#"
ALTER TABLE runs ADD COLUMN resume_at INTEGER;
CREATE TABLE agent_limits (
    agent TEXT PRIMARY KEY,
    until INTEGER NOT NULL
);
"#,
    // 41: the changes of a code round since the round before it, and the state of a line note (P-58).
    r#"
ALTER TABLE code_rounds ADD COLUMN from_sha TEXT;
ALTER TABLE code_rounds ADD COLUMN to_sha TEXT;
ALTER TABLE code_rounds ADD COLUMN since_patch TEXT;
ALTER TABLE comments ADD COLUMN resolved_at INTEGER;
ALTER TABLE comments ADD COLUMN resolved_by TEXT;
"#,
    // 42: the time limit has a default (P-62). A workflow that was saved without a limit keeps no limit.
    r#"
UPDATE projects SET workflow = json_set(workflow, '$.max_minutes', 0)
WHERE workflow <> '{}' AND CASE WHEN json_valid(workflow) THEN json_extract(workflow, '$.max_minutes') IS NULL END;
"#,
];

/// The version of the schema that this program writes.
pub(crate) fn schema_version() -> usize {
    MIGRATIONS.len()
}

/// Returns the data directory: `$KARTARO_HOME` or `~/.kartaro`.
pub fn home_dir() -> PathBuf {
    // An empty value is the same as no value.
    if let Some(dir) = std::env::var_os("KARTARO_HOME").filter(|dir| !dir.is_empty()) {
        return PathBuf::from(dir);
    }
    let home = crate::platform::user_home().unwrap_or_else(|| PathBuf::from("."));
    home.join(".kartaro")
}

/// Returns the default database path.
pub fn default_db_path() -> PathBuf {
    home_dir().join("kartaro.db")
}

/// Returns the attachment directory for the database at `db_path`: `files/` next to it.
/// The default database gives `~/.kartaro/files`.
pub fn files_dir(db_path: &Path) -> PathBuf {
    db_path.parent().map(|p| p.join("files")).unwrap_or_else(|| home_dir().join("files"))
}

/// Returns the Unix socket of the board GUI: `$KARTARO_HOME/gui.sock`.
pub fn gui_socket_path() -> PathBuf {
    home_dir().join("gui.sock")
}

/// Opens the database, sets the PRAGMAs and runs the migrations.
pub fn open(path: &Path) -> Result<Connection, Error> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| Error::Invalid(format!("cannot create {}: {e}", dir.display())))?;
    }
    let mut conn = Connection::open(path)?;
    configure(&conn)?;
    migrate(&mut conn)?;
    Ok(conn)
}

/// Opens a private in-memory database (for tests).
pub fn open_in_memory() -> Result<Connection, Error> {
    let mut conn = Connection::open_in_memory()?;
    configure(&conn)?;
    migrate(&mut conn)?;
    Ok(conn)
}

fn configure(conn: &Connection) -> Result<(), Error> {
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;
         PRAGMA temp_store = MEMORY;
         PRAGMA journal_size_limit = 4194304;",
    )?;
    Ok(())
}

fn migrate(conn: &mut Connection) -> Result<(), Error> {
    // Each migration is one IMMEDIATE transaction, and the read of the version is in it.
    // Two processes that start together do not run the same migration.
    loop {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: usize = tx.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? as usize;
        if version > MIGRATIONS.len() {
            return Err(Error::Invalid(format!(
                "database version {version} is newer than this kartaro; update kartaro"
            )));
        }
        if version == MIGRATIONS.len() {
            return Ok(());
        }
        tx.execute_batch(MIGRATIONS[version])?;
        tx.pragma_update(None, "user_version", (version + 1) as i64)?;
        tx.commit()?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_2_converts_old_options() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(MIGRATIONS[0]).unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
        // The test rows have no task.
        conn.pragma_update(None, "foreign_keys", false).unwrap();
        conn.execute_batch(
            r#"INSERT INTO comments (task_id, author_kind, author, kind, body, options, created_at)
               VALUES (1, 'agent', 'claude', 'question', 'Use Postgres?', '["yes","no"]', 0),
                      (1, 'agent', 'claude', 'question', 'Why?', NULL, 0),
                      (1, 'human', 'human', 'answer', 'yes', NULL, 0);"#,
        )
        .unwrap();
        migrate(&mut conn).unwrap();
        let data: Vec<Option<String>> = conn
            .prepare("SELECT data FROM comments ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let q: Vec<crate::Question> = serde_json::from_str(data[0].as_deref().unwrap()).unwrap();
        assert_eq!(q[0].question, "Use Postgres?");
        assert_eq!(q[0].options[1].label, "no");
        assert!(!q[0].multi_select);
        let q: Vec<crate::Question> = serde_json::from_str(data[1].as_deref().unwrap()).unwrap();
        assert!(q[0].options.is_empty());
        assert_eq!(data[2], None);
    }

    #[test]
    fn migration_42_keeps_a_saved_workflow_without_a_limit() {
        let mut conn = Connection::open_in_memory().unwrap();
        for sql in &MIGRATIONS[..41] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 41).unwrap();
        let saved = ["{}", r#"{"max_runs":3}"#, r#"{"max_minutes":30}"#, "bad"];
        for (i, text) in saved.iter().enumerate() {
            let sql = "INSERT INTO projects (key, name, position, workflow) VALUES (?1, 'x', ?1, ?2)";
            conn.execute(sql, rusqlite::params![i as i64, text]).unwrap();
        }
        migrate(&mut conn).unwrap();
        let mut stmt = conn.prepare("SELECT workflow FROM projects ORDER BY id").unwrap();
        let texts: Vec<String> = stmt.query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
        let minutes: Vec<_> =
            texts.iter().map(|t| serde_json::from_str::<crate::Workflow>(t).ok().map(|w| w.max_minutes)).collect();
        assert_eq!(minutes, [Some(120), Some(0), Some(30), None]);
        assert_eq!(serde_json::from_str::<crate::Workflow>(&texts[1]).unwrap().max_runs, 3);
    }

    #[test]
    fn migration_3_fills_status_at() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(&MIGRATIONS[..2].join("\n")).unwrap();
        conn.pragma_update(None, "user_version", 2).unwrap();
        conn.pragma_update(None, "foreign_keys", false).unwrap();
        conn.execute_batch(
            r#"INSERT INTO tasks (project_id, number, title, status, position, created_by, created_at, updated_at)
               VALUES (1, 1, 'old', 'doing', 1, 'human', 0, 123);"#,
        )
        .unwrap();
        migrate(&mut conn).unwrap();
        let status_at: i64 = conn.query_row("SELECT status_at FROM tasks WHERE id = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(status_at, 123);
    }

    #[test]
    fn migration_19_keeps_only_the_file_name() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(&MIGRATIONS[..18].join("\n")).unwrap();
        conn.pragma_update(None, "user_version", 18).unwrap();
        conn.pragma_update(None, "foreign_keys", false).unwrap();
        conn.execute_batch(
            r#"INSERT INTO attachments (task_id, comment_id, file, name, mime, size, created_at) VALUES
               (1, NULL, '/Users/x/.kartaro/files/12-0.png', 'shot.png', 'image/png', 3, 0),
               (2, NULL, '/a/ab/abc/abc.png', 'abc.png', 'image/png', 3, 0),
               (3, NULL, 'plain.txt', 'plain.txt', 'text/plain', 3, 0);"#,
        )
        .unwrap();
        migrate(&mut conn).unwrap();
        let files: Vec<String> = conn
            .prepare("SELECT file FROM attachments ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(files, ["12-0.png", "abc.png", "plain.txt"]);
    }

    #[test]
    fn migration_22_keeps_line_notes_on_one_line() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(&MIGRATIONS[..21].join("\n")).unwrap();
        conn.pragma_update(None, "user_version", 21).unwrap();
        conn.pragma_update(None, "foreign_keys", false).unwrap();
        conn.execute_batch(
            "INSERT INTO comments (task_id, author_kind, author, kind, body, created_at, path, line, side)
             VALUES (1, 'human', 'human', 'note', 'hi', 0, 'a.rs', 7, 'new');",
        )
        .unwrap();
        migrate(&mut conn).unwrap();
        let start: Option<i64> = conn.query_row("SELECT start_line FROM comments", [], |r| r.get(0)).unwrap();
        assert_eq!(start, None);
    }

    #[test]
    fn migration_23_keeps_projects_and_tasks() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(&MIGRATIONS[..22].join("\n")).unwrap();
        conn.pragma_update(None, "user_version", 22).unwrap();
        conn.execute_batch(
            "INSERT INTO projects (id, key, name, position) VALUES (1, 'api', 'API', 0);
             INSERT INTO project_repos (project_id, remote) VALUES (1, 'github.com/a/b');
             INSERT INTO tasks (project_id, number, title, status, position, created_by, created_at, updated_at)
             VALUES (1, 1, 'old', 'todo', 1, 'human', 0, 0);",
        )
        .unwrap();
        migrate(&mut conn).unwrap();
        let (command, timeout): (String, i64) = conn
            .query_row("SELECT check_command, check_timeout_s FROM projects", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!((command.as_str(), timeout), ("", 300));
        let path: Option<String> = conn.query_row("SELECT path FROM project_repos", [], |r| r.get(0)).unwrap();
        assert_eq!(path, None);
        let parent: Option<i64> = conn.query_row("SELECT parent_id FROM tasks", [], |r| r.get(0)).unwrap();
        assert_eq!(parent, None);
    }

    #[test]
    fn migration_24_renames_closed_to_archived() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(&MIGRATIONS[..23].join("\n")).unwrap();
        conn.pragma_update(None, "user_version", 23).unwrap();
        conn.execute_batch(
            "INSERT INTO projects (id, key, name, position) VALUES (1, 'api', 'API', 0);
             INSERT INTO tasks (id, project_id, number, title, status, position, created_by, created_at, updated_at)
             VALUES (1, 1, 1, 'old', 'closed', 1, 'human', 0, 0);
             INSERT INTO task_changes (task_id, field, old_value, new_value, actor_kind, actor_name, created_at)
             VALUES (1, 'status', 'done', 'closed', 'human', 'human', 0);",
        )
        .unwrap();
        migrate(&mut conn).unwrap();
        let status: String = conn.query_row("SELECT status FROM tasks", [], |r| r.get(0)).unwrap();
        assert_eq!(status, "archived");
        let new_value: String = conn.query_row("SELECT new_value FROM task_changes", [], |r| r.get(0)).unwrap();
        assert_eq!(new_value, "archived");
        assert!(conn.execute("UPDATE tasks SET status = 'closed'", []).is_err());
        conn.execute("UPDATE tasks SET status = 'done'", []).unwrap();
    }

    #[test]
    fn migration_21_adds_code_rounds_and_keeps_comments() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(&MIGRATIONS[..21].join("\n")).unwrap();
        conn.pragma_update(None, "user_version", 21).unwrap();
        conn.pragma_update(None, "foreign_keys", false).unwrap();
        conn.execute_batch(
            "INSERT INTO comments (task_id, author_kind, author, kind, body, created_at) VALUES (1, 'human', 'human', 'note', 'hi', 0);",
        )
        .unwrap();
        migrate(&mut conn).unwrap();
        let (body, path): (String, Option<String>) =
            conn.query_row("SELECT body, path FROM comments", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((body.as_str(), path), ("hi", None));
        let rounds: i64 = conn.query_row("SELECT count(*) FROM code_rounds", [], |r| r.get(0)).unwrap();
        assert_eq!(rounds, 0);
    }

    #[test]
    fn migration_5_adds_edited_at() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(&MIGRATIONS[..4].join("\n")).unwrap();
        conn.pragma_update(None, "user_version", 4).unwrap();
        conn.pragma_update(None, "foreign_keys", false).unwrap();
        conn.execute_batch(
            r#"INSERT INTO comments (task_id, author_kind, author, kind, body, created_at)
               VALUES (1, 'human', 'human', 'note', 'hi', 0);"#,
        )
        .unwrap();
        migrate(&mut conn).unwrap();
        let edited_at: Option<i64> =
            conn.query_row("SELECT edited_at FROM comments WHERE id = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(edited_at, None);
    }

    #[test]
    fn migration_37_adds_schedules_and_keeps_tasks() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(&MIGRATIONS[..36].join("\n")).unwrap();
        conn.pragma_update(None, "user_version", 36).unwrap();
        conn.execute_batch(
            "INSERT INTO projects (id, key, name, position) VALUES (1, 'api', 'API', 1);
             INSERT INTO tasks (project_id, number, title, status, position, created_by, created_at, updated_at)
             VALUES (1, 1, 'a', 'todo', 1, 'human', 0, 0);",
        )
        .unwrap();
        migrate(&mut conn).unwrap();
        let count = |table: &str| -> i64 {
            conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)).unwrap()
        };
        assert_eq!((count("tasks"), count("schedules"), count("schedule_runs")), (1, 0, 0));
    }

    #[test]
    fn migration_39_gives_a_conversation_its_project() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(&MIGRATIONS[..38].join("\n")).unwrap();
        conn.pragma_update(None, "user_version", 38).unwrap();
        conn.execute_batch(
            "INSERT INTO projects (id, key, name, position) VALUES (1, 'api', 'API', 1), (2, 'web', 'Web', 2);
             INSERT INTO tasks (id, project_id, number, title, status, position, created_by, created_at, updated_at)
             VALUES (1, 1, 1, 'a', 'todo', 1, 'human', 0, 0);
             INSERT INTO plans (id, project_id, goal, agent, state, created_at, updated_at) VALUES (5, 2, 'g', 'pi', 'x', 0, 0);
             INSERT INTO agent_sessions (id, plan_id, task_id, agent, session, folder, created_at, started_at, cost)
             VALUES (3, NULL, 1, 'pi', 's', '/', 7, 7, 0.5), (4, 5, NULL, 'pi', 't', '/', 8, 8, NULL);",
        )
        .unwrap();
        migrate(&mut conn).unwrap();
        let mut stmt = conn.prepare("SELECT id, project_id, kind, cost FROM agent_sessions ORDER BY id").unwrap();
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap();
        let rows: Vec<(i64, i64, String, Option<f64>)> = rows.map(Result::unwrap).collect();
        assert_eq!(rows, [(3, 1, "task".into(), Some(0.5)), (4, 2, "plan".into(), None)]);
    }

    #[test]
    fn migration_38_gives_an_interval_a_start() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(&MIGRATIONS[..37].join("\n")).unwrap();
        conn.pragma_update(None, "user_version", 37).unwrap();
        conn.execute_batch(
            r#"INSERT INTO projects (id, key, name, position) VALUES (1, 'api', 'API', 1);
             INSERT INTO schedules (project_id, name, action, timing, next_at, catch_up, overlap, created_at, updated_at)
             VALUES (1, 'a', '{}', '{"every":24}', 500, 1, 0, 7, 7), (1, 'b', '{}', '{"every":2}', NULL, 1, 0, 7, 7),
                    (1, 'c', '{}', '{"once":9}', 9, 1, 0, 7, 7);"#,
        )
        .unwrap();
        migrate(&mut conn).unwrap();
        let mut rows = conn.prepare("SELECT timing FROM schedules ORDER BY id").unwrap();
        let timings: Vec<crate::Timing> = rows
            .query_map([], |r| r.get::<_, String>(0))
            .unwrap()
            .map(|text| serde_json::from_str(&text.unwrap()).unwrap())
            .collect();
        let every = |hours, start| crate::Timing::Every { hours, start };
        assert_eq!(timings, [every(24, 500), every(2, 7), crate::Timing::Once(9)]);
    }
}
