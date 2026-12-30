# Processes and data flow

Index: [architecture.md](../architecture.md).

## Processes

```
            ┌──────────────┐        ┌──────────────────┐
 human ───► │ kartaro      │        │ kartaro mcp      │ ◄─── agent (stdio)
            │ (GUI)        │        │ (one per agent)  │
            └──────┬───────┘        └────────┬─────────┘
                   │      kartaro-core       │
                   └──────────┬──────────────┘
                              ▼
                  ~/.kartaro/kartaro.db (SQLite, WAL)
```

- `kartaro` with no command opens the GUI.
- Each agent CLI starts its own `kartaro mcp` process.
  In the sandbox, this process only relays to `kartaro mcp-serve` (M-41).
- There is no permanent server process.
  The GUI can be closed.
  Agents still work.
- Each step of the dispatcher, in the GUI or in `kartaro work`, collects the external alerts and starts `kartaro alert-exec` when one is due.
  The step does not wait for the command.
  With the GUI and `kartaro work` closed, no alert goes out.
- Set `KARTARO_HOME` to use a different data folder.

## IPC

The CLI and the MCP server talk to the running GUI through a Unix socket: `$KARTARO_HOME/gui.sock` (A-16).
The protocol is request and reply, one text line each way per connection: the client writes one line and reads one line.
`open <reference>` opens the task dialog; the reply is `ok` or the error text.
`focus` gives the reference of the open task dialog, or an empty line when no task dialog is open (M-12).
`show` comes from a second GUI process, that quits at once: the first GUI brings its window to the front and replies `ok` (G-65).
The GUI handles each connection in its own thread.
There is no server process: when the socket does not accept a connection, the CLI starts `kartaro` with no arguments and tries for 5 s, and the MCP `focus` tool replies `no card open`.

## Write path

1. A caller (GUI, MCP, CLI) calls one `Service` method.
2. The method starts a `BEGIN IMMEDIATE` transaction.
   The write lock comes first, so the checks see the same data as the writes.
3. The method checks the business rules (see [business-rules.md](../business-rules.md)).
4. The method writes the change and one or more rows in `events`.
5. The method commits and returns the new `Task`.

The GUI and the MCP server do not contain business rules.
They only call `Service`.

## Event feed

Each write adds rows to `events` with an increasing `seq`.
Kinds:
`project.created`, `project.updated`, `project.paused`, `project.wip_limit`, `project.deleted`, `task.created`, `task.moved`, `task.updated`, `task.heartbeat`, `task.log`, `task.deleted`, `seen`, `comment.added`, `comment.updated`, `comment.deleted`, `attachment.added`, `attachment.deleted`, `database.restored`.

`seen` is the event of `mark_seen`: the human saw the changes of the agents on a task (G-43).

- `Service::last_seq()` returns the newest `seq`.
- `Service::events_since(seq)` returns the events after `seq`.
  It returns `None` when the cursor is older than the oldest kept event.
  Then the reader must read everything again.
- `Service::prune_events()` keeps the last 5,000 events (`EVENT_RETENTION`).
  The GUI and `kartaro mcp` call it at start.
- Each event stores `project_key` (migration 16), the key of the project at event time.
  A `project.deleted` event keeps the key after the project row is removed.

A future share mode can serve this feed over HTTP.
No other change is necessary for that.

## Backup

The GUI and `kartaro mcp` make one copy of the database each day in `backups/` and keep 7 (A-22).
Before the migrations of an update, `db::open` makes the copy `before-update-<time>-v<schema version>.db` and keeps 3 (A-34).
A restore writes the copy in the live database and leaves one event, `database.restored`, with a `seq` above all cursors.
So `events_since` returns `None` and each reader reads everything again.
The copies do not contain `files/`.

## Service log

All the Kartaro processes write `logs/kartaro.log` in the data folder (A-29, `crates/core/src/journal.rs`).
It is not in the database: it also has the errors of the database, and a line does not wake the processes that wait for a change.
"Settings → Log" shows it (G-128).

One line has the time, the level, the source (`gui`, `mcp` or `cli`), the process ID, the operation, the card or project, and the text, with a tab between them.

| Level | Content |
|---|---|
| `error` | An operation failed, a message of an error in the board, a panic. |
| `warn` | Something failed and Kartaro continued. A tool call that Kartaro refused. |
| `info` | Each write (the kind of its event), the start and the end of a process and of an agent, the backup, the cleanup. |
| `debug` | Each other tool call of an agent, with its time in ms. |

- `log_level` in `config.toml` is the least important level that a process writes.
  The default is `debug`.
- `Service::write` gives a transaction that writes its events in the log after the commit.
  A write that fails has no line.
- The log has the references, the names of the agents and the searches.
  It does not have titles, descriptions, comments or prompts.
  The text of an error is in the log without a change.
- A process writes the same warning or error at most one time each minute.
- A file above 5 MB becomes `kartaro.old.log` and replaces the old one.
- `kartaro doctor` writes no log.

## Change detection

SQLite changes `PRAGMA data_version` when another connection commits.
The check costs microseconds.

`Service::wait_change` sleeps until `data_version` changes (`crates/core/src/watch.rs` and `platform::ChangeSignal`, A-24).
On Linux, inotify on the data folder wakes the process at a write; a check each 5 s finds a lost signal.
SQLite writes the file a moment before the other connections see the commit, so the checks after a signal are 10 ms apart for 50 ms.
On macOS, and without inotify, the check is every 100 ms.
The GUI, `kartaro mcp`, `kartaro watch` and `kartaro work` use it.

- **GUI**: a thread of its own waits for the change and sends a message to the main thread.
  Two reads are 50 ms apart or more.
  Without a change, a message comes each 5 s for the sound of an expired lease (G-42).
  When it changes, the GUI reads `events_since(cursor)`, sends notifications, and reloads the visible data.
  After a write (its own, or of another process), the GUI reads the new events again for the board (G-66).
  When the view is one project with no filter and each event is of one task, the GUI loads only the tasks of
  the events (`task_by_id`) and puts their cards in the columns.
  Each other change reads the full board.
  After its own writes, the GUI moves its cursor to `last_seq()`.
  So it does not notify the user about the user's own actions.
- **MCP `ask_human` and `wait_for_decision`**: open their own connection in `spawn_blocking` and wait for a change until the answer comes or the timeout ends.
  Other tools of the same server keep working.

- **Dispatcher** (the GUI and `kartaro work`): an error in one part of a step, for example in one project, does not stop the other parts (A-30).
  One step after a change, at most one each second.
  Without a change, `Dispatcher::pause` gives the time to the next step: 5 s while an agent works or a card waits for one, else the time of the next schedule, 60 s at most.
  The GUI looks at this time each 5 s.

## Concurrency

- WAL mode: readers do not block the writer.
- `busy_timeout = 5000`: a writer waits up to 5 s for the lock.
- The claim in `next_task` runs inside one `IMMEDIATE` transaction.
  Two agents never get the same task.
  The test `concurrent_claim` in `crates/core/tests/service.rs` proves this with 8 threads.

## HTTP client

`crates/core/src/http.rs` sends the requests of the integrations with `ureq` and `rustls` (P-117).
Its callers are in `integrations/`.

- The calls block.
  Never call them on the thread of the interface.
- `get` and `post`, with headers.
  The body of a POST is JSON or text.
- One request has at most 30 s.
  The body of a reply has at most 1 MiB.
- No redirect: a redirect can carry a token to another host.
- TLS uses the certificates of the system.
  The proxy variables of the environment apply (`ALL_PROXY`, `HTTPS_PROXY`, `HTTP_PROXY`, `NO_PROXY`), also with a SOCKS proxy.
- Each status is a reply, with the body and `Retry-After`.
- An error is `NoConnection`, `TimedOut`, `Tls` or `Other`.
  It never has the URL, a header or a body.
