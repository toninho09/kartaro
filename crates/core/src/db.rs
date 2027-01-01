//! SQLite connection setup and schema migrations.
//! Doc: docs/data-model/general.md

use rusqlite::{Connection, TransactionBehavior};
use std::path::{Path, PathBuf};

use crate::Error;
use crate::backup;
use crate::journal::OrLog;

/// Each entry is one migration. The index + 1 is the `user_version` after it runs.
/// The list of SQL strings needs no migration crate (A-05). Migration 3 adds `status_at` (A-08).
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
    // 8: a paused project gives no new task to the agents.
    r#"
ALTER TABLE projects ADD COLUMN paused INTEGER NOT NULL DEFAULT 0;
"#,
    // 9: the time of the last signal from the owner agent.
    r#"
ALTER TABLE tasks ADD COLUMN lease_at INTEGER;
"#,
    // 10: the work log of a task: short lines, append-only.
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
    // 11: the WIP limit for doing of a project. 0 = no limit.
    r#"
ALTER TABLE projects ADD COLUMN wip_limit INTEGER NOT NULL DEFAULT 0;
"#,
    // 12: the time the human last opened the task. NULL = never opened.
    r#"
ALTER TABLE tasks ADD COLUMN seen_at INTEGER;
"#,
    // 13: the files attached to a task.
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
    // 17: the icon of a project. Empty = the first letter.
    "ALTER TABLE projects ADD COLUMN icon TEXT NOT NULL DEFAULT '';",
    // 18: the color of a project. Empty = the color from the key.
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
    // 20: the activity feed orders by time.
    r#"
CREATE INDEX IF NOT EXISTS task_changes_created_at ON task_changes(created_at);
CREATE INDEX IF NOT EXISTS comments_created_at ON comments(created_at);
"#,
    // 21: code rounds and line notes.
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
    // 23: the folder of a linked repo (A-21), the check of a project and subtasks.
    r#"
ALTER TABLE project_repos ADD COLUMN path TEXT;
ALTER TABLE projects ADD COLUMN check_command TEXT NOT NULL DEFAULT '';
ALTER TABLE projects ADD COLUMN check_timeout_s INTEGER NOT NULL DEFAULT 300;
ALTER TABLE code_rounds ADD COLUMN check_secs INTEGER;
ALTER TABLE tasks ADD COLUMN parent_id INTEGER REFERENCES tasks(id) ON DELETE CASCADE;
CREATE INDEX tasks_parent ON tasks(parent_id);
"#,
    // 24: the status `closed` is now `archived`.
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
    // 25: the workflow of a project and the runs that it starts.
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
    // 26: the merge of the branch of a card.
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
    // 27: the plans of the agents.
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
    // 28: the draft with the changes of the human, and the request to the agent.
    r#"
ALTER TABLE plans ADD COLUMN edits TEXT NOT NULL DEFAULT '';
ALTER TABLE plans ADD COLUMN asked TEXT NOT NULL DEFAULT '';
ALTER TABLE plans ADD COLUMN previous TEXT NOT NULL DEFAULT '[]';
"#,
    // 29: the decisions of a plan, and the plan of each card. `plan_item` is the position from 1.
    r#"
ALTER TABLE plans ADD COLUMN summary TEXT NOT NULL DEFAULT '';
ALTER TABLE tasks ADD COLUMN plan_id INTEGER REFERENCES plans(id) ON DELETE SET NULL;
ALTER TABLE tasks ADD COLUMN plan_item INTEGER;
CREATE INDEX idx_tasks_plan ON tasks(plan_id) WHERE plan_id IS NOT NULL;
"#,
    // 30: the conversations of the agents. `session` is empty when Kartaro does not know the ID.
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
    // 31: the time, the tokens and the cost of a conversation. NULL: not known.
    r#"
ALTER TABLE agent_sessions ADD COLUMN work_secs INTEGER;
ALTER TABLE agent_sessions ADD COLUMN input INTEGER;
ALTER TABLE agent_sessions ADD COLUMN output INTEGER;
ALTER TABLE agent_sessions ADD COLUMN cache_read INTEGER;
ALTER TABLE agent_sessions ADD COLUMN cache_write INTEGER;
ALTER TABLE agent_sessions ADD COLUMN cost REAL;
"#,
    // 32: the agent of one card and the model of a run. NULL and '': the workflow or the CLI decides.
    r#"
ALTER TABLE tasks ADD COLUMN agent TEXT;
ALTER TABLE tasks ADD COLUMN model TEXT NOT NULL DEFAULT '';
ALTER TABLE runs ADD COLUMN model TEXT NOT NULL DEFAULT '';
"#,
    // 33: the check of a merge: '', 'passed' or 'failed' (the human merged all the same).
    r#"
ALTER TABLE merges ADD COLUMN check_result TEXT NOT NULL DEFAULT '';
"#,
    // 34: the memory of a project. `pending` = 1: the human did not accept the note yet.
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
    // 35: the effort and the agent profile of a card, a run and a plan. '': the default.
    r#"
ALTER TABLE tasks ADD COLUMN effort TEXT NOT NULL DEFAULT '';
ALTER TABLE tasks ADD COLUMN profile TEXT NOT NULL DEFAULT '';
ALTER TABLE runs ADD COLUMN effort TEXT NOT NULL DEFAULT '';
ALTER TABLE runs ADD COLUMN profile TEXT NOT NULL DEFAULT '';
ALTER TABLE plans ADD COLUMN model TEXT NOT NULL DEFAULT '';
ALTER TABLE plans ADD COLUMN effort TEXT NOT NULL DEFAULT '';
ALTER TABLE plans ADD COLUMN profile TEXT NOT NULL DEFAULT '';
"#,
    // 36: a conversation of "Run agent" belongs to a task. SQLite cannot change a CHECK, so the table is new.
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
    // 37: the schedules of a project and their starts. `action` and `timing` are JSON.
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
    // 38: an interval has a start. The next start does not change.
    r#"
UPDATE schedules
SET timing = json_object('every', json_object('hours', json_extract(timing, '$.every'),
                                              'start', coalesce(next_at, created_at)))
WHERE json_type(timing, '$.every') = 'integer';
"#,
    // 39: a conversation belongs to a project, so its cost stays when the card, the plan or the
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
    // 40: the wait for the usage limit of an agent CLI. `resume_at` is on a queued run that
    // Kartaro starts again by itself.
    r#"
ALTER TABLE runs ADD COLUMN resume_at INTEGER;
CREATE TABLE agent_limits (
    agent TEXT PRIMARY KEY,
    until INTEGER NOT NULL
);
"#,
    // 41: the changes of a code round since the round before it, and the state of a line note.
    r#"
ALTER TABLE code_rounds ADD COLUMN from_sha TEXT;
ALTER TABLE code_rounds ADD COLUMN to_sha TEXT;
ALTER TABLE code_rounds ADD COLUMN since_patch TEXT;
ALTER TABLE comments ADD COLUMN resolved_at INTEGER;
ALTER TABLE comments ADD COLUMN resolved_by TEXT;
"#,
    // 42: the time limit has a default. A workflow that was saved without a limit keeps no limit.
    r#"
UPDATE projects SET workflow = json_set(workflow, '$.max_minutes', 0)
WHERE workflow <> '{}' AND CASE WHEN json_valid(workflow) THEN json_extract(workflow, '$.max_minutes') IS NULL END;
"#,
    // 43: the command that prepares a new worktree.
    r#"
ALTER TABLE projects ADD COLUMN setup_command TEXT NOT NULL DEFAULT '';
ALTER TABLE projects ADD COLUMN setup_timeout_s INTEGER NOT NULL DEFAULT 600;
"#,
    // 44: a suggestion that the human discarded stays, so that no agent suggests it again.
    r#"
ALTER TABLE project_notes ADD COLUMN discarded_at INTEGER;
"#,
    // 45: the merge queue. `entry` is the status change that brought the card to `review`.
    r#"
CREATE TABLE merge_queue (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    task_id INTEGER NOT NULL UNIQUE REFERENCES tasks(id) ON DELETE CASCADE,
    target TEXT NOT NULL,
    kind TEXT NOT NULL,
    message TEXT NOT NULL,
    delete_branch INTEGER NOT NULL,
    branch_commit TEXT NOT NULL,
    entry INTEGER NOT NULL,
    working INTEGER NOT NULL DEFAULT 0,
    reason TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL
);
ALTER TABLE merges ADD COLUMN queued INTEGER NOT NULL DEFAULT 0;
"#,
    // 46: the instructions of the project. Empty = no instructions.
    r#"
ALTER TABLE projects ADD COLUMN instructions TEXT NOT NULL DEFAULT '';
"#,
    // 47: the cards of the plan stay with one agent.
    r#"
ALTER TABLE plans ADD COLUMN same_agent INTEGER NOT NULL DEFAULT 0;
"#,
    // 48: the revert of a merge.
    r#"
ALTER TABLE merges ADD COLUMN new_commit INTEGER NOT NULL DEFAULT 0;
ALTER TABLE merges ADD COLUMN revert_commit TEXT NOT NULL DEFAULT '';
"#,
    // 49: the ACP conversations. `turn` is `working` or `idle`, and empty with no ACP process.
    // An `acp_requests` row is a message, a cancel or a close of the human, or a permission of the agent.
    r#"
ALTER TABLE schedule_runs ADD COLUMN mode TEXT NOT NULL DEFAULT '';
ALTER TABLE agent_sessions ADD COLUMN acp INTEGER NOT NULL DEFAULT 0;
ALTER TABLE agent_sessions ADD COLUMN turn TEXT NOT NULL DEFAULT '';
CREATE TABLE acp_requests (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id INTEGER NOT NULL REFERENCES agent_sessions(id) ON DELETE CASCADE,
    kind       TEXT NOT NULL,
    body       TEXT NOT NULL DEFAULT '',
    state      TEXT NOT NULL DEFAULT 'open',
    answer     TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL
);
CREATE INDEX acp_requests_open ON acp_requests(session_id) WHERE state <> 'done';
"#,
    // 50: the archive of a plan. NULL = not archived.
    r#"
ALTER TABLE plans ADD COLUMN archived_at INTEGER;
"#,
    // 51: the automatic approval. `runs.auto_approve` = the approval of this review waits for its
    // merge. `merge_queue.approved_by` is the reviewer agent, and empty for the human.
    // `plans.auto_merge` = the plan merges when its cards are finished.
    r#"
ALTER TABLE runs ADD COLUMN auto_approve INTEGER NOT NULL DEFAULT 0;
ALTER TABLE merge_queue ADD COLUMN approved_by TEXT NOT NULL DEFAULT '';
ALTER TABLE plans ADD COLUMN auto_merge TEXT NOT NULL DEFAULT '';
ALTER TABLE plans ADD COLUMN auto_fixes INTEGER NOT NULL DEFAULT 0;
CREATE TABLE plan_merges (
    plan_id INTEGER PRIMARY KEY REFERENCES plans(id) ON DELETE CASCADE,
    target TEXT NOT NULL,
    kind TEXT NOT NULL,
    message TEXT NOT NULL,
    branch_commit TEXT NOT NULL,
    approved_by TEXT NOT NULL,
    reason TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL
);
"#,
    // 52: the plans that a plan waits for.
    r#"
CREATE TABLE plan_deps (
    plan_id     INTEGER NOT NULL REFERENCES plans(id) ON DELETE CASCADE,
    waits_on_id INTEGER NOT NULL REFERENCES plans(id) ON DELETE CASCADE,
    PRIMARY KEY (plan_id, waits_on_id)
);
CREATE INDEX plan_deps_waits_on ON plan_deps(waits_on_id);
"#,
    // 53: the conversations of a project with no card. The row of `kind = 'chat'` has no owner.
    r#"
ALTER TABLE agent_sessions ADD COLUMN title TEXT NOT NULL DEFAULT '';
"#,
    // 54: the git server of a project, the issues of the cards and the pull requests.
    // A row of `requests` has a card or a plan. `problems` has the open problems, and `handled` the ones
    // that an agent got. `synced` = the local target has the merge.
    r#"
ALTER TABLE projects ADD COLUMN forge TEXT NOT NULL DEFAULT '{}';
CREATE TABLE issue_links (
    task_id    INTEGER PRIMARY KEY REFERENCES tasks(id) ON DELETE CASCADE,
    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    host       TEXT NOT NULL,
    path       TEXT NOT NULL COLLATE NOCASE,
    number     INTEGER NOT NULL,
    url        TEXT NOT NULL,
    UNIQUE (project_id, host, path, number)
);
CREATE TABLE requests (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id    INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    task_id       INTEGER REFERENCES tasks(id) ON DELETE CASCADE,
    plan_id       INTEGER REFERENCES plans(id) ON DELETE CASCADE,
    host          TEXT NOT NULL,
    path          TEXT NOT NULL,
    number        INTEGER NOT NULL,
    url           TEXT NOT NULL,
    branch        TEXT NOT NULL,
    remote        TEXT NOT NULL,
    remote_branch TEXT NOT NULL,
    target        TEXT NOT NULL,
    pushed        TEXT NOT NULL,
    squash        INTEGER NOT NULL,
    state         TEXT NOT NULL DEFAULT 'open',
    ci            TEXT NOT NULL DEFAULT 'unknown',
    review        TEXT NOT NULL DEFAULT 'unknown',
    conflict      INTEGER NOT NULL DEFAULT 0,
    problems      TEXT NOT NULL DEFAULT '',
    handled       TEXT NOT NULL DEFAULT '',
    synced        INTEGER NOT NULL DEFAULT 0,
    error         TEXT NOT NULL DEFAULT '',
    fails         INTEGER NOT NULL DEFAULT 0,
    next_check_at INTEGER NOT NULL DEFAULT 0,
    created_at    INTEGER NOT NULL,
    CHECK ((task_id IS NULL) <> (plan_id IS NULL))
);
CREATE INDEX requests_task ON requests(task_id, id);
CREATE INDEX requests_plan ON requests(plan_id, id);
ALTER TABLE merges ADD COLUMN on_server INTEGER NOT NULL DEFAULT 0;
"#,
    // 55: a stopped run keeps its slot until its process ends.
    r#"
ALTER TABLE runs ADD COLUMN stopping INTEGER NOT NULL DEFAULT 0;
CREATE INDEX runs_stopping ON runs(task_id) WHERE stopping = 1;
"#,
    // 56: a stopped agent of a schedule keeps its slot until its process ends.
    "ALTER TABLE schedule_runs ADD COLUMN stopping INTEGER NOT NULL DEFAULT 0;",
    // 57: the conversation of a project that started the plan. NULL: the human started it.
    // `chat_news` = 1: the agent of the conversation does not know the decision of the human yet.
    r#"
ALTER TABLE plans ADD COLUMN chat_id INTEGER REFERENCES agent_sessions(id) ON DELETE SET NULL;
ALTER TABLE plans ADD COLUMN chat_news INTEGER NOT NULL DEFAULT 0;
CREATE INDEX plans_chat ON plans(chat_id) WHERE chat_id IS NOT NULL;
"#,
    // 58: the sandbox of the agents of a project (A-38). `{}` = off, with no extra paths.
    "ALTER TABLE projects ADD COLUMN sandbox TEXT NOT NULL DEFAULT '{}';",
    // 59: whether the agent of a run started in the sandbox.
    "ALTER TABLE runs ADD COLUMN sandbox INTEGER NOT NULL DEFAULT 0;",
    // 60: the queue of the alerts that go out of the computer. `mark` is what `still valid` reads:
    // the status change of a card, a run or the time of a restart. `alert_cursor` is the last event read.
    r#"
CREATE TABLE alerts (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    key         TEXT NOT NULL UNIQUE,
    kind        TEXT NOT NULL,
    project     TEXT NOT NULL,
    task_id     INTEGER REFERENCES tasks(id) ON DELETE CASCADE,
    title       TEXT NOT NULL,
    body        TEXT NOT NULL,
    mark        INTEGER NOT NULL,
    created_at  INTEGER NOT NULL,
    attempts    INTEGER NOT NULL DEFAULT 0,
    next_try_at INTEGER NOT NULL DEFAULT 0,
    state       TEXT NOT NULL
);
CREATE TABLE alert_cursor (
    id  INTEGER PRIMARY KEY CHECK (id = 1),
    seq INTEGER NOT NULL
);
"#,
    // The answer of a conversation of a project that the human did not see.
    "ALTER TABLE agent_sessions ADD COLUMN unread INTEGER NOT NULL DEFAULT 0;",
    // The human keeps a conversation of a project at the top of the list.
    "ALTER TABLE agent_sessions ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;",
    // 63: each destination of an alert has its own delivery. The pending alerts go to the command,
    // which was the only destination. `alerts` then has only the event.
    r#"
CREATE TABLE alert_deliveries (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    alert_id    INTEGER NOT NULL REFERENCES alerts(id) ON DELETE CASCADE,
    destination TEXT NOT NULL,
    state       TEXT NOT NULL,
    attempts    INTEGER NOT NULL DEFAULT 0,
    next_try_at INTEGER NOT NULL DEFAULT 0,
    ended_at    INTEGER,
    error       TEXT NOT NULL DEFAULT '',
    UNIQUE (alert_id, destination)
);
INSERT INTO alert_deliveries (alert_id, destination, state, attempts, next_try_at)
    SELECT id, 'command', state, attempts, next_try_at FROM alerts WHERE state = 'pending';
ALTER TABLE alerts DROP COLUMN attempts;
ALTER TABLE alerts DROP COLUMN next_try_at;
ALTER TABLE alerts DROP COLUMN state;
"#,
    // 64: the reviewer of a review run and its round in one stay in `review`.
    r#"
ALTER TABLE runs ADD COLUMN reviewer INTEGER NOT NULL DEFAULT 0;
ALTER TABLE runs ADD COLUMN round INTEGER NOT NULL DEFAULT 0;
"#,
    // 65: the reviewers of a card can work at the same time.
    r#"
DROP INDEX runs_active;
CREATE UNIQUE INDEX runs_active ON runs(task_id, reviewer) WHERE state IN ('queued', 'starting', 'running', 'waiting');
"#,
    // 66: the members of the team of a project.
    r#"
CREATE TABLE team_members (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id  INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    use_for     TEXT NOT NULL,
    agent       TEXT NOT NULL,
    model       TEXT NOT NULL,
    effort      TEXT NOT NULL,
    profile     TEXT NOT NULL,
    guideline   TEXT NOT NULL,
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL,
    archived_at INTEGER
);
CREATE INDEX team_members_project ON team_members(project_id);
"#,
    // 67: the memory of each member and its history. `note_id` has no reference, because the
    // history stays when a note goes away.
    r#"
CREATE TABLE member_notes (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    member_id  INTEGER NOT NULL REFERENCES team_members(id) ON DELETE CASCADE,
    body       TEXT NOT NULL,
    author     TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE INDEX member_notes_member ON member_notes(member_id);
CREATE TABLE member_note_changes (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    member_id  INTEGER NOT NULL REFERENCES team_members(id) ON DELETE CASCADE,
    note_id    INTEGER NOT NULL,
    actor      TEXT NOT NULL,
    action     TEXT NOT NULL,
    old_body   TEXT,
    new_body   TEXT,
    created_at INTEGER NOT NULL
);
CREATE INDEX member_note_changes_member ON member_note_changes(member_id);
"#,
    // 68: a choice of an agent can be a member of the team.
    r#"
ALTER TABLE tasks ADD COLUMN member_id INTEGER REFERENCES team_members(id) ON DELETE SET NULL;
ALTER TABLE runs ADD COLUMN member_id INTEGER REFERENCES team_members(id) ON DELETE SET NULL;
ALTER TABLE schedule_runs ADD COLUMN member_id INTEGER REFERENCES team_members(id) ON DELETE SET NULL;
"#,
    // 69: the member of a conversation.
    r#"
ALTER TABLE agent_sessions ADD COLUMN member_id INTEGER REFERENCES team_members(id) ON DELETE SET NULL;
"#,
    // 70: the suggestion of members in a plan and the member that plans.
    r#"
ALTER TABLE plans ADD COLUMN member_id INTEGER REFERENCES team_members(id) ON DELETE SET NULL;
"#,
    // The reviewers that the human chose for a card, as JSON. NULL: the card follows the project.
    "ALTER TABLE tasks ADD COLUMN reviewers TEXT;",
    // The choice of the reviewers that the present review round uses. A card gets it when it goes to
    // `review`.
    r#"
ALTER TABLE tasks ADD COLUMN round_reviewers TEXT;
UPDATE tasks SET round_reviewers = reviewers;
CREATE TRIGGER tasks_round_reviewers AFTER UPDATE OF status ON tasks
WHEN NEW.status = 'review' AND OLD.status <> 'review'
BEGIN UPDATE tasks SET round_reviewers = reviewers WHERE id = NEW.id; END;
"#,
    // The reserve agent of a member, as JSON. NULL: the member has none.
    "ALTER TABLE team_members ADD COLUMN reserve TEXT;",
    // The branch of the worktree of a "Run agent". The view has the worktrees of the cards, from
    // the runs and from "Run agent".
    r#"
ALTER TABLE agent_sessions ADD COLUMN branch TEXT;
CREATE VIEW card_worktrees AS
SELECT task_id, branch, folder, created_at, id AS run_id FROM runs WHERE branch IS NOT NULL
UNION ALL
SELECT task_id, branch, folder, created_at, NULL FROM agent_sessions WHERE branch IS NOT NULL AND task_id IS NOT NULL;
"#,
    // 75: the cards of a plan with many agents share one branch, the branch of the plan.
    r#"
ALTER TABLE plans ADD COLUMN shared_branch INTEGER NOT NULL DEFAULT 0;
"#,
    // 76: the conflict of an update of the branch of the plan from the base branch.
    r#"
ALTER TABLE plans ADD COLUMN conflict_base TEXT NOT NULL DEFAULT '';
ALTER TABLE plans ADD COLUMN conflict_branch TEXT NOT NULL DEFAULT '';
ALTER TABLE plans ADD COLUMN conflict_files TEXT NOT NULL DEFAULT '';
"#,
    // 77: the reviewers of the final review of a plan and the mark of its review card.
    r#"
ALTER TABLE plans ADD COLUMN reviewers TEXT;
ALTER TABLE tasks ADD COLUMN plan_review INTEGER NOT NULL DEFAULT 0;
"#,
    // 78: the code round that a reviewer read last, for the changes since that round.
    r#"
ALTER TABLE runs ADD COLUMN code_round INTEGER NOT NULL DEFAULT 0;
"#,
    // 79: the run is of the escalation agent.
    r#"
ALTER TABLE runs ADD COLUMN escalation INTEGER NOT NULL DEFAULT 0;
"#,
    // 80: optional budgets for each plan.
    r#"
ALTER TABLE plans ADD COLUMN cost_limit_cents INTEGER CHECK (cost_limit_cents > 0);
ALTER TABLE plans ADD COLUMN token_limit INTEGER CHECK (token_limit > 0);
"#,
    // 81: changes to approved plans.
    r#"
CREATE TABLE plan_changes (
    plan_id INTEGER PRIMARY KEY REFERENCES plans(id) ON DELETE CASCADE,
    revision INTEGER NOT NULL,
    author TEXT NOT NULL,
    source_id INTEGER,
    source TEXT,
    reason TEXT NOT NULL,
    operations TEXT NOT NULL,
    before TEXT NOT NULL,
    state TEXT NOT NULL,
    comment TEXT NOT NULL DEFAULT ''
);
CREATE TABLE plan_change_cards (
    plan_id INTEGER NOT NULL REFERENCES plan_changes(plan_id) ON DELETE CASCADE,
    task_id INTEGER NOT NULL,
    reference TEXT NOT NULL,
    stale INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (task_id, plan_id)
);
CREATE INDEX plan_change_cards_plan ON plan_change_cards(plan_id);
CREATE TABLE plan_change_refusals (
    plan_id INTEGER NOT NULL REFERENCES plans(id) ON DELETE CASCADE,
    task_id INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    comment TEXT NOT NULL,
    PRIMARY KEY (plan_id, task_id)
);
CREATE TRIGGER plan_change_card_stale AFTER INSERT ON events
WHEN NEW.kind IN ('task.updated', 'task.moved', 'task.deleted', 'attachment.added', 'attachment.deleted')
BEGIN
    UPDATE plan_change_cards SET stale = 1 WHERE task_id = NEW.task_id;
END;
"#,
    // 82: requests for changes to approved plans.
    r#"
CREATE TABLE plan_change_requests (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    plan_id INTEGER NOT NULL REFERENCES plans(id) ON DELETE CASCADE,
    text TEXT NOT NULL,
    refusal TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'queued',
    error TEXT NOT NULL DEFAULT '',
    claimed_at INTEGER,
    session_id INTEGER,
    message_id INTEGER,
    submitted INTEGER NOT NULL DEFAULT 0,
    work_secs INTEGER,
    input INTEGER,
    output INTEGER,
    cache_read INTEGER,
    cache_write INTEGER,
    cost REAL
);
CREATE INDEX plan_change_requests_plan ON plan_change_requests(plan_id, id);
CREATE INDEX plan_change_requests_message ON plan_change_requests(message_id) WHERE message_id IS NOT NULL;
"#,
    // The state of a check that Kartaro runs after the move to review: '', 'pending', 'failed' or 'error'.
    // A passed check is in `check_secs`.
    "ALTER TABLE code_rounds ADD COLUMN check_state TEXT NOT NULL DEFAULT '';
     ALTER TABLE code_rounds ADD COLUMN check_note TEXT NOT NULL DEFAULT '';",
    // 84: one automatic retry of a failed headless workflow run (kartaro#158).
    "ALTER TABLE runs ADD COLUMN retried INTEGER NOT NULL DEFAULT 0;",
    // 85: the branch that takes the place of the base branch for a plan. Empty: the base branch.
    "ALTER TABLE plans ADD COLUMN target_branch TEXT NOT NULL DEFAULT '';",
    // 86: the ordered check commands of a project.
    r#"
CREATE TABLE project_checks (
    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    position   INTEGER NOT NULL,
    command    TEXT NOT NULL,
    timeout_s  INTEGER NOT NULL,
    PRIMARY KEY (project_id, position)
) WITHOUT ROWID;
INSERT INTO project_checks (project_id, position, command, timeout_s)
SELECT id, 0, check_command, check_timeout_s FROM projects WHERE check_command <> '';
ALTER TABLE projects DROP COLUMN check_command;
ALTER TABLE projects DROP COLUMN check_timeout_s;
"#,
    // 87: the mode of the check list of a project.
    "ALTER TABLE projects ADD COLUMN check_mode TEXT NOT NULL DEFAULT 'sequential';",
    // 88: the option for a failed check command of a project.
    "ALTER TABLE projects ADD COLUMN check_on_failure TEXT NOT NULL DEFAULT 'stop';",
    // 89: a card whose agent reverts a plan or a card with a conflict.
    r#"
CREATE TABLE revert_cards (
    task_id   INTEGER PRIMARY KEY REFERENCES tasks(id) ON DELETE CASCADE,
    plan_id   INTEGER REFERENCES plans(id) ON DELETE CASCADE,
    card_id   INTEGER REFERENCES tasks(id) ON DELETE CASCADE,
    merge_ids TEXT NOT NULL,
    target    TEXT NOT NULL,
    reason    TEXT NOT NULL
);
"#,
    // 90: the end of the wait of an agent for an answer, and the agent that returned a card to `todo`.
    "ALTER TABLE tasks ADD COLUMN waiting_until INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE tasks ADD COLUMN returned_by TEXT NOT NULL DEFAULT '';
     CREATE TRIGGER comments_returned_by AFTER INSERT ON comments WHEN NEW.author_kind = 'human'
     BEGIN UPDATE tasks SET returned_by = '' WHERE id = NEW.task_id; END;",
    // 91: the review of the draft of a plan by an agent, and the questions of the planner.
    r#"
ALTER TABLE plans ADD COLUMN draft_review TEXT NOT NULL DEFAULT '';
ALTER TABLE agent_sessions ADD COLUMN draft_review INTEGER NOT NULL DEFAULT 0;
CREATE TABLE draft_reviews (
    id         INTEGER PRIMARY KEY,
    plan_id    INTEGER NOT NULL REFERENCES plans(id) ON DELETE CASCADE,
    revision   INTEGER NOT NULL,
    round      INTEGER NOT NULL,
    manual     INTEGER NOT NULL DEFAULT 0,
    reviewer   TEXT NOT NULL,
    state      TEXT NOT NULL DEFAULT 'queued',
    verdict    TEXT,
    comment    TEXT NOT NULL DEFAULT '',
    points     TEXT NOT NULL DEFAULT '[]',
    replies    TEXT NOT NULL DEFAULT '[]',
    error      TEXT NOT NULL DEFAULT '',
    resume_at  INTEGER NOT NULL DEFAULT 0,
    claimed_at INTEGER NOT NULL DEFAULT 0,
    session_id INTEGER
);
CREATE INDEX draft_reviews_plan ON draft_reviews(plan_id);
CREATE TABLE plan_questions (
    id          INTEGER PRIMARY KEY,
    plan_id     INTEGER NOT NULL REFERENCES plans(id) ON DELETE CASCADE,
    questions   TEXT NOT NULL,
    answers     TEXT,
    created_at  INTEGER NOT NULL,
    read        INTEGER NOT NULL DEFAULT 0
);
"#,
    // 92: the highest card number that a plan used. A number is never used again, so an old
    // number cannot change the wrong card.
    "ALTER TABLE plans ADD COLUMN last_card INTEGER NOT NULL DEFAULT 0;",
    // 93: a card whose agent merges the branch `source` into `target`.
    r#"
CREATE TABLE merge_cards (
    task_id       INTEGER PRIMARY KEY REFERENCES tasks(id) ON DELETE CASCADE,
    source        TEXT NOT NULL,
    target        TEXT NOT NULL,
    delete_source INTEGER NOT NULL DEFAULT 0
);
"#,
    // 94: the merge method is an option of the project. It starts with the last one that the
    // project used.
    r#"
UPDATE projects SET workflow = json_set(workflow, '$.merge_kind', 'squash')
WHERE CASE WHEN json_valid(workflow) AND json_valid(merge_prefs)
      THEN json_extract(merge_prefs, '$.kind') = 'squash' END;
"#,
    // 95: the autonomous mode. `coordinator_state.session_id` is the only conversation with the
    // authority. `hold_merge` = the merge into the base branch waits for the human.
    // `team_members.created_by` = '' for the human. `draft_reviews.change_revision` = the review is of
    // this proposal, not of the draft. `talk_spend` has one row for each turn of a coordinator.
    r#"
ALTER TABLE projects ADD COLUMN coordinator TEXT NOT NULL DEFAULT '{}';
ALTER TABLE plans ADD COLUMN hold_merge INTEGER NOT NULL DEFAULT 0;
ALTER TABLE tasks ADD COLUMN hold_merge INTEGER NOT NULL DEFAULT 0;
ALTER TABLE team_members ADD COLUMN created_by TEXT NOT NULL DEFAULT '';
ALTER TABLE draft_reviews ADD COLUMN change_revision INTEGER;
CREATE TABLE coordinator_state (
    project_id INTEGER PRIMARY KEY REFERENCES projects(id) ON DELETE CASCADE,
    session_id INTEGER REFERENCES agent_sessions(id) ON DELETE SET NULL,
    step       TEXT NOT NULL DEFAULT '',
    failures   INTEGER NOT NULL DEFAULT 0,
    resume_at  INTEGER,
    message_id INTEGER,
    reserve    INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE coordinator_notes (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    body       TEXT NOT NULL,
    author     TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE INDEX coordinator_notes_project ON coordinator_notes(project_id);
CREATE TABLE coordinator_log (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    session_id INTEGER REFERENCES agent_sessions(id) ON DELETE SET NULL,
    task_id    INTEGER REFERENCES tasks(id) ON DELETE CASCADE,
    action     TEXT NOT NULL,
    reference  TEXT NOT NULL,
    reason     TEXT NOT NULL,
    change_id  INTEGER,
    created_at INTEGER NOT NULL
);
CREATE INDEX coordinator_log_project ON coordinator_log(project_id);
CREATE INDEX coordinator_log_task ON coordinator_log(task_id) WHERE task_id IS NOT NULL;
CREATE TABLE coordinator_inbox (
    project_id   INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    key          TEXT NOT NULL,
    body         TEXT NOT NULL,
    created_at   INTEGER NOT NULL,
    delivered_at INTEGER,
    message_id   INTEGER,
    handled_at   INTEGER,
    PRIMARY KEY (project_id, key)
);
CREATE TABLE talk_spend (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id  INTEGER NOT NULL REFERENCES agent_sessions(id) ON DELETE CASCADE,
    work_secs   INTEGER,
    input       INTEGER,
    output      INTEGER,
    cache_read  INTEGER,
    cache_write INTEGER,
    cost        REAL,
    created_at  INTEGER NOT NULL
);
CREATE INDEX talk_spend_session ON talk_spend(session_id);
"#,
    // 96: the text of the options that the conversation of the coordinator knows.
    r#"
ALTER TABLE coordinator_state ADD COLUMN options TEXT NOT NULL DEFAULT '';
"#,
    // 97: `coordinator` = 1 for a conversation that is or was the coordinator of its project.
    r#"
ALTER TABLE agent_sessions ADD COLUMN coordinator INTEGER NOT NULL DEFAULT 0;
UPDATE agent_sessions SET coordinator = 1
WHERE id IN (SELECT session_id FROM coordinator_state UNION SELECT session_id FROM coordinator_log
             UNION SELECT session_id FROM talk_spend);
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
/// Before the migrations of an update, it makes a copy of the database (A-34).
/// The open sets the mode of the data folder to 0700, because the conversations and the logs can have secrets (A-33).
pub fn open(path: &Path) -> Result<Connection, Error> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| Error::Invalid(format!("cannot create {}: {e}", dir.display())))?;
        // Only the data folder: `path` can be in a folder that the user shares.
        if dir == home_dir() {
            crate::platform::make_private(dir).or_log("home.private");
        }
    }
    let mut conn = Connection::open(path)?;
    configure(&conn)?;
    migrate(&mut conn, |version| {
        // An error does not stop the update, as for the daily copy.
        backup::before_update(path, version).or_log("backup.update");
    })?;
    Ok(conn)
}

/// Opens a work copy of the database and runs the migrations. It makes no backup.
pub(crate) fn open_work_copy(path: &Path) -> Result<Connection, Error> {
    let mut conn = Connection::open(path)?;
    configure(&conn)?;
    migrate(&mut conn, |_| ())?;
    Ok(conn)
}

/// Opens a private in-memory database (for tests).
pub fn open_in_memory() -> Result<Connection, Error> {
    let mut conn = Connection::open_in_memory()?;
    configure(&conn)?;
    migrate(&mut conn, |_| ())?;
    Ok(conn)
}

// One global SQLite file: WAL mode and a 5 s busy timeout let many processes read while one writes (A-02).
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

/// `before_update` gets the old version, one time, before the first migration of a database with data.
fn migrate(conn: &mut Connection, before_update: impl FnOnce(usize)) -> Result<(), Error> {
    let mut before_update = Some(before_update);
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
        // The transaction has the write lock, so no other process migrates or writes during the copy.
        if let Some(before_update) = before_update.take()
            && version > 0
        {
            before_update(version);
        }
        tx.execute_batch(MIGRATIONS[version])?;
        tx.pragma_update(None, "user_version", (version + 1) as i64)?;
        tx.commit()?;
    }
}

#[cfg(test)]
mod tests;
