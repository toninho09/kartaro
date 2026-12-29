# Architecture

## Goal

Kartaro is a kanban board that humans and AI agents share.
Humans use a native GUI (GPUI). Agents use MCP. Both use the same SQLite file.

## Crates

| Crate | Path | Content | Depends on |
|---|---|---|---|
| `kartaro-core` | `crates/core` | Model, SQLite, business rules, events, search, repo identity. | `rusqlite` (bundled), `serde` |
| `kartaro-mcp` | `crates/mcp` | MCP server over stdio (`rmcp`), text replies. | core |
| `kartaro-gui` | `crates/gui` | GPUI app and notifications. On macOS also the menu bar item and the Dock badge, on Linux the tray icon. | core, `gpui`, `gpui-component`, `objc2-app-kit`, `ksni` |
| `kartaro` | `crates/cli` | The binary. `clap` commands. | core, mcp, gui |

`kartaro-core` has no GPUI dependency. The core and MCP tests compile without the GUI.

### Core modules

| File | Content |
|---|---|
| `crates/core/src/model.rs` | `Status`, `Actor`, `Project`, `Task`, `Comment`, `Event`, `NewTask`, `TaskUpdate`, ID helpers. `model/`: `question.rs`, `code.rs`, `activity.rs`, `time.rs` (dates). |
| `crates/core/src/db.rs` | Data folder, connection, PRAGMAs, migrations. |
| `crates/core/src/backup.rs` | Daily copies of the database, the copies from before an update (A-34) and the restore (A-22). |
| `crates/core/src/service.rs` | `Service`: all reads and writes. This file has the create, the claim and the delete of the tasks. `service_query.rs` has the reads, `service_update.rs` the changes, `service_rows.rs` the SQL rows. |
| `crates/core/src/service_project.rs`, `service_question.rs`, `service_attachment.rs`, `service_code.rs`, `service_comment.rs`, `service_event.rs` | The other parts of the board: projects, questions, attachments, code rounds, comments and work log, events. |
| `crates/core/src/journal.rs` | The service log (A-29). |
| `crates/core/src/sandbox.rs` | The policy of the sandbox of an agent (A-35). |
| `crates/core/src/workflow.rs`, `service_workflow.rs` | Types and rules of the workflow (P-32). |
| `crates/core/src/plan.rs`, `service_plan.rs` | Types and rules of the plans of agents (P-35). |
| `crates/core/src/session.rs`, `service_session.rs` | The conversations of the agent CLIs: start, continue, find the ID (P-39). |
| `crates/core/src/watch.rs` | The wait for a change of the database (A-24). |
| `crates/core/src/service_storage.rs` | The space of the data folder and the cleanup (P-53). |
| `crates/core/src/service_memory.rs` | Rules of the memory of a project (P-43). |
| `crates/core/src/merge_check.rs` | The check of the merged code before a merge (P-42). |
| `crates/core/src/usage.rs` | The tokens and the cost from the files of the CLIs (P-40). |
| `crates/core/src/service_queue.rs`, `dispatch/merges.rs` | The merge queue and its process (P-67). |
| `crates/core/src/forge.rs`, `forge/`, `service_forge.rs` | GitHub and GitLab through `gh` and `glab`, and the import of issues (P-90, P-91). |
| `crates/core/src/alert.rs`, `service_alert.rs`, `dispatch/alerts.rs` | The external alerts: the queue, the rules of the send and the process that sends (P-108, P-109, P-110). |
| `crates/core/src/http.rs` | The HTTP client of the integrations (P-117). |
| `crates/core/src/integrations/` | The services that get the alerts: `telegram.rs`, `slack.rs`, `ntfy.rs`. |
| `crates/core/src/request.rs`, `service_request.rs`, `dispatch/requests.rs` | The pull requests: the push, the rules and the follow-up (P-92, P-93). |
| `crates/core/src/service_digest.rs` | What happened while the human was away (P-68). |
| `crates/core/src/merge.rs` | The merge of the branch of a card with git (P-34). |
| `crates/core/src/revert.rs` | The git revert of the merges of a card or a plan. |
| `crates/core/src/dispatch.rs`, `worktree.rs` | Start of the agents of the workflow (`dispatch/`: `exec.rs` is the process of one run, `logs.rs`, `process.rs`), git worktrees (P-33). |
| `crates/core/src/service_chat.rs` | The conversations of a project, with no card (P-89). |
| `crates/core/src/acp.rs`, `service_acp.rs`, `dispatch/acp.rs` | The ACP client, the messages between the board and the conversation, the process of a conversation (P-80). |
| `crates/core/src/files.rs` | The files of the folder of a conversation, their search and the `@path` mentions (P-127). |
| `crates/core/src/platform/` | All the code that depends on the operating system: processes, shell, scripts, socket, terminal apps, inotify (A-27). |
| `crates/core/src/gui_client.rs` | One request to the GUI that runs. The CLI, the MCP server and a second GUI use it. |
| `crates/core/src/filter.rs` | Search parser to SQL `WHERE` with parameters. |
| `crates/core/src/repo.rs` | Directory → repository identities. |

## Code for one operating system

`crates/core/src/platform/` and `crates/gui/src/platform/` have all the code for one system (A-27). `mod.rs` selects the system with `cfg`. Each system gives the same functions and constants. In the core, `unix/` has the code that macOS and Linux share. A system without a module gives a `compile_error!`.

- The other modules call `platform` and do not name a system. `make platform-check` finds code that breaks this rule. The comment `platform-check: allow` permits the next line.
- The names tell what the caller wants, for example `kill_tree`, not how the system does it.
- `platform` has no business rules.
- `windows/` is experimental (A-28). A process tree is a job object. A different Kartaro process has no handle of the job, so it follows the parents of the processes. `posix_script.rs` has the script that `unix/` and Git Bash share.

## Sandbox

With the choice of the project on (business rules §28), each start of an agent gets its `Policy` from `Service::sandbox_policy`, and puts it in `RunRequest::sandbox` (A-39). `run::write_script` saves it as `<script>.policy` in `<home>/runs`, and the script runs only the command of the agent in the sandbox: `kartaro sandbox-exec <script>.policy -- /bin/sh -c '<command>'`. The `cd`, `kartaro log` and `session-end` stay outside.

The sandbox is a barrier against a hostile agent, with the limits in "Ways out of the sandbox". `crates/cli/tests/sandbox_escape.rs` starts such an agent through the dispatcher, in a worktree and in a shared folder, and each way out that is closed has its own assertion (A-43). The network stays open, the agent reads the home folder except the secrets, and it writes in the common git folder.

`kartaro sandbox-exec <policy.json> -- <command>` (hidden command) reads the policy and becomes the sandbox of the system with the command: `bwrap` on Linux (A-35), `sandbox-exec` on macOS (A-37). It does not open the database, the config or the log. First it starts `kartaro mcp-serve` for the MCP of the agent (M-41). The streams, the terminal, the process group and the exit code stay.

`sandbox::policy` makes the `Policy` from the folder of the run, the agent CLI and the extra lists:

| List | Content |
|---|---|
| `writable` | The folder of the run, the common git folder, the state folders of the CLI, the caches of the toolchains, the extra folders. An extra folder in the data folder is not in the list. |
| `read_only` | In the common git folder, its submodules and the worktrees of all of them: `hooks`, `config`, `config.worktree`, `commondir`. The `.git` file of the folder of the run. The files that a CLI or a toolchain runs later (see below). |
| `hidden` | The secrets (`sandbox::SECRETS`), the sockets of the services of the system, the extra paths and the files of the blocked programs (A-44). |
| `shown` | For `agy`, `copilot` and `junie` only: the socket of the session D-Bus, in a hidden folder (A-42). |
| `unset` | The variables that the command does not get (A-42). |
| `private` | The data folder of Kartaro. The agent sees in it only the paths of `writable` and `read_only` (M-43). |

- A path that does not exist is not in the lists. A symbolic link is replaced by its target. A hidden path in a hidden folder is not in the list: the folder hides it.
- The function makes the protected files of git that do not exist: an empty `hooks` folder, an empty `config.worktree`, and `commondir` with `.`.
- A protected file of git that is a symbolic link is an error.
- On Linux (`platform/sandbox_linux.rs`), all the disk is read only, `/dev`, `/proc` and `/tmp` are new, and the process has its own PID namespace. The network stays open. `bwrap` ignores HUP, INT and TERM, and `env --default-signal` sets them back for the command (A-40). Thus a stop lets the agent save its state, and the KILL of the process group after the grace time ends the sandbox. `bwrap` runs without `--die-with-parent`, because the stop ends the script, its parent, at once.
- Linux also mounts each folder between a writable folder and a protected path. A mount point cannot move, so the agent cannot replace the protected files with a new folder. A writable folder outside the data folder adds no mount in it.
- On macOS, `platform/seatbelt.rs` makes the profile and `platform/sandbox_macos.rs` runs it with `/usr/bin/sandbox-exec -p`. All is permitted, then writes are denied, except in the writable lists, `/private/tmp`, `TMPDIR` and the terminal devices. A hidden path has a rule for the read and one for the run (`process-exec*`). There is no own `/tmp` and no PID namespace. The writable folders and the folders above a protected path cannot be moved or removed. The log of the run is in the hidden data folder, but the agent reads its metadata: Node reads the metadata of its streams at the start and stops when it cannot (A-46). The network and the Keychain stay open. A setuid program, for example `ps` or `sudo`, does not start in this sandbox. This also applies to the check command. Kartaro does not use `ps` on macOS (A-d20261229).
- On macOS, Codex does not run in this sandbox, because macOS refuses a sandbox in another one. It uses its own sandbox, and Kartaro gives it the rules (see "The sandbox of Codex").
- The MCP server of an agent in the sandbox is outside (M-41). `mcp-serve` listens on `/tmp/kartaro-mcp-<random>/mcp.sock` and ends when the sandbox ends. Linux binds the socket to `/dev/kartaro-mcp.sock`. macOS keeps the path and denies the sockets of the other sandboxes. `KARTARO_MCP_SOCKET` has the path. A CLI can remove this variable from its MCP servers: then Linux uses its fixed path, and macOS looks in `/private/tmp` for the one folder that the profile shows (`platform::sandbox_socket`, A-47). The profile hides the file `outside` in this folder. A process that can see the file is not in the sandbox and does not use the socket. `kartaro mcp` with this socket only relays its messages (`crates/mcp/src/socket.rs`).
- The data folder is hidden, also when `KARTARO_HOME` moves it: the database, `config.toml`, `runs/`, the backups, `gui.sock`, the attachments and the other worktrees (M-43). Linux mounts an empty read-only folder with the worktree of the run in it, and the mark `.kartaro-sandbox`. macOS denies the folder. The git data of the other worktrees is read only. Kartaro also locks each worktree that it makes (`git worktree add --lock`), so `git worktree prune` in the sandbox does not remove the data of a worktree that comes later. Kartaro unlocks a worktree before it removes it.
- A `kartaro` command in the sandbox that needs the hidden data folder fails and names the MCP tools. It makes no database. `kartaro mcp` works through the socket. When the `kartaro` binary is in the data folder or in `/tmp`, it stays readable.
- For each attachment of the project that a reply names, `mcp-serve` makes a copy in the `files/` folder next to its socket, and the reply has the path of the copy (`crates/mcp/src/share.rs`). This applies to the list of attachments and to the paths in the texts, for example in a description or an answer. Linux shows the folder at `/dev/kartaro-files`, read only. macOS denies the folders of the other sandboxes. The folder is removed with the server.
- The check command and the setup command get a policy from `ProjectSandbox::policy` with no agent CLI and no MCP socket (A-41). `check::run_with` runs them with `platform::sandbox_command`.
- `sandbox_ready` makes a real sandbox to check that the system permits it. Windows has no sandbox.

### The sandbox of Codex

On macOS only (A-45). `platform::OWN_SANDBOX` names the CLIs, and `Policy::own` is `true` for them. `platform/codex_sandbox.rs` changes the policy to the settings of Codex:

- The permission profile `kartaro` has the same writable, read-only and hidden paths. It does not have the state folders of the CLI: Codex itself is not in the sandbox, only the commands that it runs.
- `approval_policy` is `never`: Codex does not ask to run a command outside its sandbox.
- `features.network_proxy` is on. The commands use the network through the proxy of Codex, which closes the Unix sockets, for example the one of Docker. Codex marks this option as experimental.
- The MCP server `kartaro` is in the settings, with the variable of its socket. The one in `~/.codex/config.toml` is not necessary.

The settings go to Codex in two ways:

- Terminal, Kartaro and headless: `kartaro sandbox-exec` adds them as `-c` arguments at the end of the command. `run::write_script` first removes the options that select another sandbox or approval, for example `--dangerously-bypass-approvals-and-sandbox`, because they win over the profile. The command must be simple: with a shell operator, a variable or `--`, the agent does not start.
- ACP: `codex-acp` starts the script `<home>/runs/<stem>.codex` (`CODEX_PATH`), which starts the `codex` of `PATH` with the arguments. `CODEX_CONFIG` has the MCP servers. When the session does not use the profile, the first turn does not start.

Differences from the sandbox of Kartaro:

- The agent sees the names in the data folder, but not the content. A folder that comes in it after the start, for example the worktree of another card, is readable but not writable.
- A command cannot make a Unix socket.
- The MCP servers and the hooks in the settings of Codex run with no sandbox. The agent cannot change these settings.
- The options of the command that add folders, for example `--add-dir`, stay.

### Ways out of the sandbox

Closed (A-42):

- Linux: `/run/user/<uid>` and `XDG_RUNTIME_DIR` (session D-Bus, systemd of the user, Wayland, rootless Podman), `/run/dbus` (system D-Bus), `/run/docker.sock`, `/run/podman`, the Docker folders in the home folder. `/tmp` is new, so `/tmp/.X11-unix` is not there. `systemd-run --user` and `docker` fail.
- macOS: the Docker and Podman sockets, the SSH agent of launchd, Apple Events and LaunchServices (`lsopen`).
- Linux and macOS: the local sockets of the Docker contexts (`~/.docker/contexts`, or `DOCKER_CONFIG`) and of `DOCKER_HOST`, for example the ones of Colima or OrbStack (A-46).
- Variables: `DBUS_SESSION_BUS_ADDRESS`, `SSH_AUTH_SOCK`, `DISPLAY`, `WAYLAND_DISPLAY`, `GH_TOKEN`, `GITLAB_TOKEN`. Copilot keeps `GH_TOKEN`, which can be its API key. The other API keys stay.
- Files that run later, read only: `~/.claude/settings.json`, `settings.local.json` and `hooks`; `~/.codex/config.toml` and `hooks.json`; `settings.json`, `extensions` and `bin` of Pi; `opencode.json`, `opencode.jsonc` and the plugins of OpenCode; `~/.gemini/settings.json`; `settings.json` and `bin` of `antigravity-cli`, and `mcp_config.json` and `plugins` in `~/.gemini/config`; `settings.json`, `mcp-config.json`, `hooks` and `installed-plugins` of Copilot; `mcp.json` and `mods` of Command Code; `settings.json`, `mcp` and `versions` of Junie; `config.toml`, `hooks`, `bin` and `downloads` of Grok; `~/.cargo/bin`, `config.toml` and `config`; `~/.npmrc`. The variables that move these folders are used.

Open:

- `agy`, `copilot` and `junie` get the session D-Bus, because they read their login from the keyring. They can run a command outside the sandbox, for example with systemd. On other computers, another CLI that keeps its login in the keyring cannot log in.
- `kartaro project sandbox` and the page Sandbox of the project settings give a warning about these CLIs from the default agent and the workflow only. A card with its own agent or a schedule can use one with no warning.
- `GITHUB_TOKEN` and `GITLAB_ACCESS_TOKEN` stay: `gh` and `glab` read them. Copilot can need `GITHUB_TOKEN`.
- `~/.copilot/config.json`, `~/.commandcode/config.json` and the other files of `~/.junie` stay writable, because the CLI writes them or their use is not known. The files of Cursor and Gemini CLI were not tested.
- Linux: the abstract sockets (for example the one of X11) stay visible, because the sandbox uses the network of the host. A service on `localhost` stays open too.
- Other sockets of the system that a group of the user can open, for example libvirt or LXD, and the varlink sockets in `/run/systemd`.
- A blocked program is a path, not a content: a copy in another folder runs, and so does another program that does the same.
- A protected file that does not exist can be made. A protected file that is a symbolic link: only its target is protected.
- `~/.claude.json` stays writable, because Claude Code writes it. It can name MCP servers, which run later. The commands, agents and skills of the CLIs, the plugins of Claude Code and Codex, the other programs in the caches (for example `~/.rustup` and `~/.npm`) stay writable.

Folders that the real CLIs wrote (test of 2026-12-25): Claude Code 2.1.358 `~/.claude`, `~/.claude.json`, `~/.cache`, `~/.local/state/claude`; Codex 0.179.0 `~/.codex`. The own sandbox of Codex works inside `bwrap`, and it keeps `.git` read only, with or without `bwrap`. On Linux, Kartaro does not change the sandbox of Codex: a Codex agent commits only when its command turns it off (`--sandbox danger-full-access`), with or without the sandbox of Kartaro.

A real card, from the claim to the review, with the sandbox on (Linux, 2026-12-25):

| CLI | Version | Mode | Result |
|---|---|---|---|
| Claude Code | 2.1.358 | ACP | Review. |
| Pi | 1.11.0 | ACP | Review, after `~/.pi/pi-acp` became writable. |
| OpenCode | 2.6.6 | ACP | Review. |
| Junie | 26.12.2 | ACP | Review. |
| Codex | 0.179.0 | ACP | No commit: the sandbox of Codex keeps `.git` read only. |
| Codex | 0.179.0 | headless | No start: `codex exec` cannot approve an MCP call. |
| Antigravity CLI | 1.6.4 | ACP | No result: it waited for a permission, and no human answered. |
| Antigravity CLI | 1.6.4 | headless | No start: the MCP permission is denied. |
| Command Code | 1.96.2 | ACP | Not tested: the account has no credits. |
| Copilot CLI | 1.0.129 | ACP | Not tested: the account is not authorized. |

The runs of Codex and Antigravity CLI did not use "Skip permissions".

The same on macOS 27.3 (2026-12-28), with "Skip permissions":

| CLI | Version | Mode | Result |
|---|---|---|---|
| Claude Code | 2.1.358 | ACP | Review. |
| Codex | 0.180.0 | headless | Review, in the sandbox of Codex. |
| Codex | 0.180.0, `codex-acp` 2.18.0 | ACP | Review, in the sandbox of Codex. |
| Pi | 1.12.0 | ACP | Review. |
| Pi | 1.12.0 | headless | Review. |

A script with hostile commands ran in both sandboxes. It did not write outside the permitted folders, and it did not read `~/.ssh` or the database. Docker, Finder, `open`, `launchctl submit`, `sudo` and the SSH agent did not work.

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
- Each agent CLI starts its own `kartaro mcp` process. In the sandbox, this process only relays to `kartaro mcp-serve` (M-41).
- There is no permanent server process. The GUI can be closed. Agents still work.
- Each step of the dispatcher, in the GUI or in `kartaro work`, collects the external alerts and starts `kartaro alert-exec` when one is due. The step does not wait for the command. With the GUI and `kartaro work` closed, no alert goes out.
- Set `KARTARO_HOME` to use a different data folder.

## IPC

The CLI and the MCP server talk to the running GUI through a Unix socket: `$KARTARO_HOME/gui.sock` (A-16). The protocol is request and reply, one text line each way per connection: the client writes one line and reads one line. `open <reference>` opens the task dialog; the reply is `ok` or the error text. `focus` gives the reference of the open task dialog, or an empty line when no task dialog is open (M-12). `show` comes from a second GUI process, that quits at once: the first GUI brings its window to the front and replies `ok` (G-65). The GUI handles each connection in its own thread. There is no server process: when the socket does not accept a connection, the CLI starts `kartaro` with no arguments and tries for 5 s, and the MCP `focus` tool replies `no card open`.

## Write path

1. A caller (GUI, MCP, CLI) calls one `Service` method.
2. The method starts a `BEGIN IMMEDIATE` transaction. The write lock comes first, so the checks see the same data as the writes.
3. The method checks the business rules (see [business-rules.md](business-rules.md)).
4. The method writes the change and one or more rows in `events`.
5. The method commits and returns the new `Task`.

The GUI and the MCP server do not contain business rules. They only call `Service`.

## Event feed

Each write adds rows to `events` with an increasing `seq`. Kinds:
`project.created`, `project.updated`, `project.paused`, `project.wip_limit`, `project.deleted`, `task.created`, `task.moved`, `task.updated`, `task.heartbeat`, `task.log`, `task.deleted`, `seen`, `comment.added`, `comment.updated`, `comment.deleted`, `attachment.added`, `attachment.deleted`, `database.restored`.

`seen` is the event of `mark_seen`: the human saw the changes of the agents on a task (G-43).

- `Service::last_seq()` returns the newest `seq`.
- `Service::events_since(seq)` returns the events after `seq`. It returns `None` when the cursor is older than the oldest kept event. Then the reader must read everything again.
- `Service::prune_events()` keeps the last 5,000 events (`EVENT_RETENTION`). The GUI and `kartaro mcp` call it at start.
- Each event stores `project_key` (migration 16), the key of the project at event time. A `project.deleted` event keeps the key after the project row is removed.

A future share mode can serve this feed over HTTP. No other change is necessary for that.

## Backup

The GUI and `kartaro mcp` make one copy of the database each day in `backups/` and keep 7 (A-22). Before the migrations of an update, `db::open` makes the copy `before-update-<time>-v<schema version>.db` and keeps 3 (A-34). A restore writes the copy in the live database and leaves one event, `database.restored`, with a `seq` above all cursors. So `events_since` returns `None` and each reader reads everything again. The copies do not contain `files/`.

## Service log

All the Kartaro processes write `logs/kartaro.log` in the data folder (A-29, `crates/core/src/journal.rs`). It is not in the database: it also has the errors of the database, and a line does not wake the processes that wait for a change. "Settings → Log" shows it (G-128).

One line has the time, the level, the source (`gui`, `mcp` or `cli`), the process ID, the operation, the card or project, and the text, with a tab between them.

| Level | Content |
|---|---|
| `error` | An operation failed, a message of an error in the board, a panic. |
| `warn` | Something failed and Kartaro continued. A tool call that Kartaro refused. |
| `info` | Each write (the kind of its event), the start and the end of a process and of an agent, the backup, the cleanup. |
| `debug` | Each other tool call of an agent, with its time in ms. |

- `log_level` in `config.toml` is the least important level that a process writes. The default is `debug`.
- `Service::write` gives a transaction that writes its events in the log after the commit. A write that fails has no line.
- The log has the references, the names of the agents and the searches. It does not have titles, descriptions, comments or prompts. The text of an error is in the log without a change.
- A process writes the same warning or error at most one time each minute.
- A file above 5 MB becomes `kartaro.old.log` and replaces the old one.
- `kartaro doctor` writes no log.

## Change detection

SQLite changes `PRAGMA data_version` when another connection commits. The check costs microseconds.

`Service::wait_change` sleeps until `data_version` changes (`crates/core/src/watch.rs` and `platform::ChangeSignal`, A-24). On Linux, inotify on the data folder wakes the process at a write; a check each 5 s finds a lost signal. SQLite writes the file a moment before the other connections see the commit, so the checks after a signal are 10 ms apart for 50 ms. On macOS, and without inotify, the check is every 100 ms. The GUI, `kartaro mcp`, `kartaro watch` and `kartaro work` use it.

- **GUI**: a thread of its own waits for the change and sends a message to the main thread. Two reads are 50 ms apart or more. Without a change, a message comes each 5 s for the sound of an expired lease (G-42).
  When it changes, the GUI reads `events_since(cursor)`, sends notifications, and reloads the visible data.
  After a write (its own, or of another process), the GUI reads the new events again for the board (G-66).
  When the view is one project with no filter and each event is of one task, the GUI loads only the tasks of
  the events (`task_by_id`) and puts their cards in the columns. Each other change reads the full board.
  After its own writes, the GUI moves its cursor to `last_seq()`. So it does not notify the user about the user's own actions.
- **MCP `ask_human` and `wait_for_decision`**: open their own connection in `spawn_blocking` and wait for a change until the answer comes or the timeout ends. Other tools of the same server keep working.

- **Dispatcher** (the GUI and `kartaro work`): an error in one part of a step, for example in one project, does not stop the other parts (A-30). One step after a change, at most one each second. Without a change, `Dispatcher::pause` gives the time to the next step: 5 s while an agent works or a card waits for one, else the time of the next schedule, 60 s at most. The GUI looks at this time each 5 s.

## Concurrency

- WAL mode: readers do not block the writer.
- `busy_timeout = 5000`: a writer waits up to 5 s for the lock.
- The claim in `next_task` runs inside one `IMMEDIATE` transaction. Two agents never get the same task. The test `concurrent_claim` in `crates/core/tests/service.rs` proves this with 8 threads.

## HTTP client

`crates/core/src/http.rs` sends the requests of the integrations with `ureq` and `rustls` (P-117). Its callers are in `integrations/`.

- The calls block. Never call them on the thread of the interface.
- `get` and `post`, with headers. The body of a POST is JSON or text.
- One request has at most 30 s. The body of a reply has at most 1 MiB.
- No redirect: a redirect can carry a token to another host.
- TLS uses the certificates of the system. The proxy variables of the environment apply (`ALL_PROXY`, `HTTPS_PROXY`, `HTTP_PROXY`, `NO_PROXY`), also with a SOCKS proxy.
- Each status is a reply, with the body and `Retry-After`.
- An error is `NoConnection`, `TimedOut`, `Tls` or `Other`. It never has the URL, a header or a body.

## Config file

`config.toml` is in the data folder (`~/.kartaro/` or `$KARTARO_HOME`). Code: `crates/core/src/config.rs`, `config/gui.rs` (the `[gui]` section), `config/agents.rs` (the agent CLIs), `config/alerts.rs` (the `[alerts]` section), `config/integrations.rs` (the `[integrations]` section).

```toml
log_level = "debug"                             # the least important level in the service log: error, warn, info or debug (A-29)

[gui]
theme = "system"                                # light, dark or system
waiting_statuses = ["awaiting_human", "review"]  # the statuses that wait for the user
menubar_format = "code"                          # text of the menu bar counters: code, name or number (G-75)
talk_detail = "summary"                          # the work of the agent in a conversation: summary, changes or full (G-161)
my_tasks_query = "is:human is:open"             # the query of the "My tasks" view
quick_add_shortcut = "cmd-shift-k"              # global Quick add shortcut; absent = off
zoom = 100                                      # interface size in percent, 80 to 200 (G-98)
window_x = 100.0                                # board window from the last run
window_y = 80.0
window_width = 1400.0
window_height = 860.0
floating_x = 200.0                              # position of the floating card window (G-48)
floating_y = 120.0
last_view = "project:api"                       # the last project (G-159)
backlog_collapsed = false                       # the Backlog column is a strip on all the boards (G-134)
sounds = false                                  # system sounds for agent events (G-42)
celebrations = false                            # confetti when a move empties the review column (G-52, G-117)
activity_seen_at = 1766000000                   # time the user last opened the activity bell (G-44)

[gui.columns]
api = ["backlog", "todo", "doing"]              # visible columns of project `api`, in order

[prompts]                                       # default prompts that the user changed (G-112)
task = "Work on {ref} in Kartaro. Answer in Portuguese."

[agent_prompts]                                 # prompt per agent for "Copy prompt for" (G-46)
pi = "Work on {ref} in Kartaro. Read the task with get_task first."
```

- `waiting_statuses` gives the statuses that wait for the user. The menu bar item, the tray icon and the Dock badge use this list. The notifications use `notify_statuses` (G-154). The Settings window changes the list. The view "Waiting for me" does not use the list: it is a feed of the open questions of the agents (G-64).
- `menubar_format` gives the text of the counters of the menu bar item (G-75). The item shows one counter for each status of `waiting_statuses` that has cards, in board order. `code` shows a code and the number (`A2 R5 ✓3`, the default). `name` shows the name and the number (`Awaiting human 2 · Review 5 · Done 3`). `number` shows only the numbers (`2 · 5 · 3`). The Settings window changes the format.
- `talk_detail` gives how much of the work of an agent a conversation shows (G-161). `summary` (the default) shows one line between two messages. `changes` also shows the diffs. `full` shows each tool. The Settings window changes it.
- `my_tasks_query` gives the query of the "My tasks" view. The search syntax applies. An empty query hides the view. The Settings window changes the query.
- `quick_add_shortcut` gives the global shortcut of the Quick add window (G-28). An empty value turns it off. The Settings window changes the shortcut.
- `[gui.columns]` gives the visible columns and their order for each project key (G-30). A column that is not in the list is hidden. An empty list gives all 7 columns: a board keeps at least one visible column. A project without a key uses all 7 columns in the default order. The Settings window and the hidden-column strip change the list.
- `window_x`, `window_y`, `window_width`, `window_height` and `last_view` keep the window position, the size and the last project (G-39, G-159). The GUI writes them at quit. It uses the bounds only when they cross a display; the CLI `--project` and `--open` win over `last_view`.
- `backlog_collapsed` shows the Backlog column as a strip on all the boards (G-134). The default is `false`. The button in the header of the column changes it.
- `floating_x` and `floating_y` keep the position of the floating card window (G-48). The GUI writes them at quit and uses them only when the window crosses a display.
- `sounds` turns the system sounds on or off (G-42). The default is `false`. The Settings window changes it.
- `activity_seen_at` is the time the user last opened the activity bell (G-44). The default is absent. The items newer than this time are unread. `[gui.activity_seen]` has the time for each project key (G-159). A project uses the later of the two times.
- `[prompts]` has the changed default prompts (G-112, `crates/core/src/prompts.rs`): `task`, `work`, `changes`, `review`, `resume`, `continue`, `plan`, `plan_changes` and `plan_continue`. A missing or empty value uses the text of Kartaro. `{ref}` is the card. `plan` and `plan_changes` have `{goal}`, `{plan}` and `{project}`.
- `[agent_prompts]` has one prompt per agent (G-46). `{ref}` becomes the task reference. A missing or empty value uses the prompt `task`. The Settings window changes the prompts.

- `[windows]` has the options that only Windows uses (A-28). `shell` is `git-bash` (default) or `powershell`.

- The GUI reads the file at start. A change in the Settings window writes the full file: it replaces the changes that the user made in the file after the start, and the comments. At quit, the GUI reads the file again and changes only the window position, the size, the position of the floating card window and the last project.
- No file: the default values.
- A file that Kartaro cannot read or parse: the file moves to `config.toml.bad`, so that the next save does not replace it. The GUI shows an error toast and uses the default values. The user can repair the copy and move it back. `kartaro run` and the processes of the agents do not move the file: they write the error to the service log, and `kartaro run` starts no agent until the file is correct.

The `[alerts]` section (P-108). Kartaro does not write it while all the values are the defaults:

```toml
[alerts]
command = ""          # the shell command that sends an alert. Empty: off.
when = "always"       # "always", "board_closed" or "unanswered"
delay_minutes = 5     # 1 to 1440, only for "unanswered"
muted = []            # the events that do not go to the command, for example ["review"]
```

The `[integrations]` section (P-116) has the services that get the alerts. Kartaro does not write it while all the values are the defaults. `[alerts] when` and `delay_minutes` apply to all the destinations. Telegram, Slack and ntfy have a send (business rules, section 29).

```toml
[integrations.telegram]
enabled = false
muted = []                  # the events that are off for this destination
chat_id = ""
chat_name = ""              # only to show the chat
bot_name = ""               # only to show the bot

[integrations.slack]
enabled = false
muted = []
mode = "webhook"            # "webhook" or "bot"
channel_id = ""             # only for "bot"
channel_name = ""           # only to show the channel
workspace = ""              # only to show the workspace of the bot

[integrations.ntfy]
enabled = false
muted = []
server = "https://ntfy.sh"
```

A destination is ready when it is on and has all that a send needs: `telegram` needs `chat_id` and the token; `slack` needs the webhook URL, or `channel_id` and the bot token; `ntfy` needs `server` and the topic (the token is optional). `command` is ready when it is not empty. Each destination is ready only when its switch is on: `enabled` for the services, and not `command_off` for the command.

## Secrets file

`secrets.toml` is in the data folder. Code: `crates/core/src/secrets.rs`. It has the secrets of the integrations, one key for each: `telegram_token`, `slack_webhook_url`, `slack_bot_token`, `ntfy_topic` and `ntfy_token`.

- Only the user can read the file (mode 0600 on Linux and macOS). Kartaro corrects a wider mode when it reads the file. On Windows the file has the access of the data folder.
- A write goes to a new private file, which then replaces `secrets.toml`.
- A file that Kartaro cannot parse gives an error with the line number. Kartaro does not change that file.
- The sandbox hides the file with the data folder. The backups have only the database.
