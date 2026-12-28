# Architecture and data decisions

## A-01 — One binary, no server process

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: One binary `kartaro`. No command opens the GUI. `kartaro mcp` is the MCP server. Other commands are the CLI. There is no daemon.
- **Reason**: Simple install. Agents work when the GUI is closed.

## A-02 — One global SQLite file

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: `~/.kartaro/kartaro.db` holds all projects. `KARTARO_HOME` changes the folder. WAL mode, `busy_timeout = 5000`.
- **Reason**: The GUI shows all projects. Many processes can read while one writes.

## A-03 — All rules in `Service`, each write records an event

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: `kartaro_core::Service` holds all reads, writes and business rules. Each write is one `IMMEDIATE` transaction and adds a row to `events`.
- **Reason**: One place for rules. The event feed drives the GUI sync and a future share mode.

## A-04 — Change detection with `PRAGMA data_version`

- **Date**: 2026-12-19 · **Status**: Changed (A-24: no timer on Linux)
- **Decision**: Readers check `PRAGMA data_version` every 100 ms. When it changes, they read `events` after their cursor.
- **Reason**: The check costs microseconds. No file watcher and no IPC.

## A-05 — Migrations with `user_version`

- **Date**: 2026-12-19 · **Status**: Changed (the plan said `rusqlite_migration`)
- **Decision**: A list of SQL strings in `crates/core/src/db.rs`. `PRAGMA user_version` stores the applied count.
- **Reason**: Same result with one dependency less.

## A-06 — `config.toml`

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: `config.toml` in the data folder holds the GUI theme: `[gui]` `theme = "light" | "dark" | "system"`. The default is `system`. Code: `crates/core/src/config.rs`.
- **Reason**: The theme choice must stay after a restart. The database is for board data, not for settings of one user.

## A-07 — `list_tasks` sorts in Rust

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: `Service::list_tasks` with no limit reads the rows with no SQL `ORDER BY`, then sorts them in Rust: status (board order), then position. With a limit, SQLite sorts and cuts the list.
- **Reason**: The sort buffer of SQLite allocates memory for each row. For 5,000 cards it costs 2.5 ms more than the sort in Rust. The result has the same order.

## A-08 — `status_at` gives the time in the current column

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: Migration 3 adds `tasks.status_at` and sets it to `updated_at` for old tasks. A new task sets `status_at = created_at`. A status change sets `status_at = now()`. Other writes do not change it. The GUI card shows the age in the column for all cards, in the footer with the tags and the owner. The MCP `task_detail` adds the line `in <status> for <age>`. The `task_line` reply does not change.
- **Reason**: `updated_at` changes on every write (comments, tags), so it cannot give the time in the column. The age in the column shows an agent that stopped. The short `task_line` stays small.

## A-09 — More search qualifiers

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: The search parser adds `title:`, `description:`, `comment:`, `id:`, `comments:`, `has:tags`, `has:description` and `no:`. `id:12` matches the task number in the project of the filter; `id:api#12` matches the full reference. `comments:2` without an operator means exactly 2 comments. `no:<value>` is the same as `-has:<value>` for all values of `has:`.
- **Reason**: The qualifiers follow the kanzo syntax. `title:` and `description:` limit the text search to one field. `id:` finds one task. `no:` is easier to read than `-has:`.

## A-10 — CLI commands for tasks

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: The CLI adds `list`, `move`, `comment` and `done`. The names are full words. The commands call `Service` directly with `Actor::Human`. `list` without a query shows `is:open` of the current project, in board order. `-p all` shows all projects. `move` takes no position option. An error gives exit code 1 and the message of the Service on stderr.
- **Reason**: Humans and scripts use the board without the MCP server. No option until a task needs it.

## A-11 — `kartaro watch`

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: `kartaro watch` prints one event per line. The default is text; `--json` prints one JSON object per line (`seq`, `kind`, `project`, `task`, `created_at`). `-p <key>` and `--kind <kind>` filter the events. `--task` adds the task line. A `task.deleted` event prints the task row ID. It checks `data_version` every 100 ms. Ctrl-C stops it. No daemon.
- **Reason**: A script starts an agent when a task enters `todo`. Text is easy in a shell loop and JSON is easy in a program.

## A-12 — `sort:` orders the search result

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: The search parser has `sort:updated`, `sort:created`, `sort:priority` and `sort:id`. `sort:` gives an order (`Filter::order`) and adds no SQL condition. The default is descending for `updated`, `created` and `id`; `sort:priority` puts P0 first. A leading `-` in the value reverses the order. An invalid key gives an error. `list_tasks`, the MCP `list_tasks`, the CLI `list` and the "My tasks" view use the order. The project board ignores `sort:` and keeps the position order. The "Waiting for me" feed puts the newest question first (G-64). `next_task` also ignores `sort:`.
- **Reason**: Agents and scripts sort the result without a second tool. The board stays a kanban: the position of a card in its column does not change.

## A-13 — Edit and delete comments

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: `Service::update_comment` and `delete_comment` change only `note` comments. `question` and `answer` comments do not change. A human changes any note comment, also a note of an agent. An agent changes only its own note comments. There is no time limit. An edit sets `comments.edited_at` (migration 5). Each edit and delete records an event (`comment.updated`, `comment.deleted`).
- **Reason**: A note is not a decision record. The author corrects a note without a new note. A human can also correct a note of an agent.

## A-14 — Task change history

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: The table `task_changes` (migration 6) holds the history of a task. `update_task` writes one row for each changed field: `status`, `priority`, `tags`, `owner`, `title`. Description and `waits_on` do not write a row. `create_task` does not write a row. The rows are in the same transaction as the event (A-03). The values are text for display (`todo`, `P1` or `none`, `api, ui` or `none`, owner name or `none`). The history is not read from `events`, because `events` is pruned (5,000 rows) and has no actor. `task_detail` returns the changes newest first. `get_task` shows the 5 most recent; the task dialog shows all.
- **Reason**: The human and the agent see who changed what and when, for example `status todo→doing by claude · 2h ago`.

## A-15 — Steps of a task

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: A task has a list of steps (`text`, `done`) in `tasks.steps` as JSON (migration 7). `create_task` and `update_task` set the whole list. An empty list clears it. There is no extra validation. Steps are not in `task_changes`. `list_tasks` and `task_detail` return the steps. `get_task` shows a `steps:` block with `- [ ]` or `- [x]`. The card shows `done/total` with a checklist icon when the task has steps. The task dialog edits the list and saves it with "Save".
- **Reason**: Agents and humans mark the steps of a task. The task line stays short; `get_task` gives the details.

## A-16 — CLI orders to the GUI by Unix socket

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: The CLI sends `open <reference>` to the GUI over a Unix socket at `$KARTARO_HOME/gui.sock` (mode 0600), one text line per connection. No app bundle and no URL scheme. When the connection fails (no GUI, or an old file), `kartaro open` starts the same binary with no arguments, waits up to 5 s for the socket and sends the line. The GUI creates the listener at start, gives the order to the foreground executor, shows the hidden board window, opens the task dialog with `open_reference`, and brings the window to the front.
- **Reason**: An agent prints `kartaro open <id>` so the human sees the task. A socket works for the bare binary.

## A-17 — Shared agent connect module and login shell PATH

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: `crates/core/src/connect.rs` holds the three agent targets (binary, arguments, command and config file), the config file state (`Connected`, `Not connected`, `Unknown`) and the `PATH` lookup. The CLI `connect` and the GUI Settings → Agents use it. A GUI opened from the Dock or the menu bar does not inherit the `PATH` of the shell, so the GUI reads the `PATH` of the login shell (`$SHELL -ilc`) one time at start, in the background, and caches it. A config file with a bad format or a wrong type at the expected key gives `Unknown`.
- **Reason**: One source for the agent list and the status in the CLI and the GUI. An agent CLI installed by Homebrew or npm is not found with the short `PATH` of a Dock app.

## A-18 — Review fixes in core, search, MCP and CLI

- **Date**: 2026-12-20 · **Status**: Accepted
- **Decision**: Project keys are case-insensitive in task references and in the search terms `project:` and `id:<key>#<number>`. The Service checks priority P0–P3 and `parse_date` rejects dates that do not exist. `clean_tags` removes every `#`. `link_repo` to the same project records no event. `ask_human` moves the task to the end of the `awaiting_human` column. `events_since(0)` returns `None` after event retention removes old events. Events store `project_key` (migration 16), so `kartaro watch` prints the key of a deleted project. `kartaro watch` reads `data_version` before `last_seq`. `Service::create_linked_project` creates a project and its repo link in one transaction; the CLI `project add` uses it. The MCP `create_task` accepts an empty priority as P2.
- **Reason**: These cases gave wrong counts, order, validation or lost events in normal use.

## A-19 — Attachments store only the file name

- **Date**: 2026-12-20 · **Status**: Accepted
- **Decision**: `attachments.file` holds only the file name (migration 19). `Service` joins `files/` next to the database when it reads, writes or removes a file. `task_detail` and `get_task` give the absolute path. The `files/` directory of `Service::open_in_memory` is unique for each service and goes away with it.
- **Reason**: An absolute path in the row breaks the attachments when the human moves the data directory. A temporary directory per process let one test remove the files of another test.

## A-20 — `kartaro add` prints the task line

- **Date**: 2026-12-20 · **Status**: Accepted
- **Decision**: `kartaro add` prints `task_line` of the new task, the same line as `list`, `move`, `comment` and `done`: the reference, the status, the priority, the title, the tags, the owner, `human-only`, the dependencies and the count of comments. Before, it printed only the reference, the status and the title.
- **Reason**: The output of `add` did not show the priority and the tags that the command received. One format for all the commands is easier to read and to parse. The integration tests of the CLI (`crates/cli/tests/cli.rs`) found the difference.
- **Consequence**: A script that reads the output of `add` and expects only the title after the status must read the rest of the line. The tags in the line are sorted.

## A-21 — A linked repo keeps its local folder

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: `project_repos.path` keeps the local folder of a linked repo (migration 23). "Link repository folder…" in the GUI and `kartaro project link <key>` (without a remote) save the folder at the link. A new link of the same repo with another folder changes the folder and records `project.updated`. `kartaro mcp` saves its folder at start when the repo has no folder. `Service::repo_path(key)` gives the first saved folder that exists.
- **Reason**: Decision of the human (2026-12-21). "Run agent" (G-86) must start the agent in the repo folder. The GUI does not know the folder from the remote only.

## A-22 — Daily backup of the database

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: The GUI and `kartaro mcp` make one copy of the database each day (UTC) in `backups/kartaro-YYYY-MM-DD.db`, at start and then with a check each hour. The last 7 copies stay. `VACUUM INTO` makes the copy, so other processes can write at the same time. `kartaro restore` lists the copies and `kartaro restore <name>` puts one back. The code is in `crates/core/src/backup.rs`, not in `Service`, because a restore must work when the database does not open.
- **Restore**: The backup API of SQLite writes the copy in the live database in one transaction, so the GUI and the MCP servers can stay open. The restored database has one event, `database.restored`, with a `seq` above all old cursors: each reader then reads everything again. The restore first saves the current database in `backups/before-restore-<time>.db`. Kartaro does not delete these files. A damaged database moves to `before-restore-<time>.damaged`; the open processes must then start again.
- **Reason**: The human asked for it (2026-12-21). All the data is in one file.
- **Consequence**: The copies do not contain `files/` (attachments and images of the code rounds). A restore brings back a deleted task without its files.

## A-23 — `jiff` for the local time

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: `crates/core` uses `jiff` for the time zone of the machine. Kartaro has its own parser for the cron expressions.
- **Reason**: A schedule at 09:00 must stay at 09:00 when daylight saving time changes. The standard library has no time zones. The parser is short, so a second dependency is not necessary.

## A-24 — Wait for a change with inotify

- **Date**: 2026-12-22 · **Status**: Accepted (changes A-04 and the interval of the GUI)
- **Decision**: On Linux, each reader sleeps until inotify reports a write in the data folder, then checks `PRAGMA data_version`. macOS keeps a timer of 100 ms, on a thread of its own in the GUI. The dispatcher works at a change, and each 5 s only while there is work.
- **Reason**: The human wants the lowest use while idle (2026-12-22). With 2,000 cards, the idle GUI (release build) went from 5.9 ms to 0.9 ms of CPU for each second, and from 222 to 111 wakeups. About 100 of the 111 come from a thread of the NVIDIA driver. `kartaro watch` has 0.2 wakeups for each second.
- **Consequence**: `crates/core` uses `rustix` on Linux; GPUI had it already. FSEvents and kqueue are not in use: their signals for a file that stays open are not verified, and a kqueue watch opens the database file, which can release the locks of SQLite. In the GUI on macOS, a change can show 50 ms later than before.

## A-25 — `kartaro doctor`

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: `kartaro doctor` checks the database, `config.toml`, the backups, git, the agent CLIs and the folders of the projects. It opens the database to read only, runs no migration and does not rename a bad `config.toml`.
- **Reason**: The human approved the plan (2026-12-22). A check that repairs things can hide the problem.
- **Consequence**: An old database can have tables that the check cannot read. Then it gives a warning.

## A-26 — Review fixes in core

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**:
  - `kartaro restore` keeps the last ID of each table. A row that an agent writes after the backup gets a new ID, so the files and the locks of a run do not mix (A-22). Two restores in one second give two copies of the database: `before-restore-<time>.db` and `before-restore-<time>-2.db`.
  - `kartaro connect` writes a temporary file and renames it. A stop during the write does not lose the settings of the user. A symbolic link stays a link, also when its file does not exist, and the file keeps its permissions.
  - A new merge of the same branch of a card replaces the choice to delete the branch of the older merges. Only the last merge decides.
  - The cleanup keeps an archived card while its parent, or a card that waits on it, is not done or archived, because the dispatcher checks that the branch of that card is merged.
  - `inbox` gives an error for a query that is alone invalid, for example `OR` at the start.
  - OpenCode 2 accepts `--model=a/b` with `--variant`.
  - `save_group` gives an error when the old group does not exist.
- **Reason**: Review of the code before the commit of 0.3.0 (2026-12-22).

## A-27 — The code for one operating system is in `platform`

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: `crates/core/src/platform/` and `crates/gui/src/platform/` have all the code that depends on the system. They are modules with free functions and constants that `cfg` selects, not traits: one binary has only one system. macOS and Linux share `unix/` in the core. The names tell the purpose (`spawn_tree`, `kill_tree`), so a system without process groups or signals can have them too. `make platform-check` is part of `make check`.
- **Reason**: The human approved the plan (2026-12-22). A later Windows version must be a new module, not a search in the full project.
- **Consequence**: There is no Windows code yet. The scripts of the agents stay `sh` scripts. The CLI, the MCP server and a second GUI use one client of the GUI socket (`gui_client.rs`). The screenshots and the answer window of macOS keep a `cfg` outside `platform`, with the comment `platform-check: allow`.

## A-28 — Windows: shell, processes and socket

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**:
  - The user selects the shell in `[windows] shell`: `git-bash` (default) or `powershell`. The agents and the check commands use it. `cmd.exe` is not an option, because a prompt with more than one line does not pass.
  - PowerShell must be 7.3 or later. The older versions change the quotes in the arguments of a program.
  - When the selected shell does not exist, the start gives an error. Kartaro does not use the other shell.
  - Each start writes the script of the agent for the selected shell, also "Continue" and "Try again" (2026-12-24). An agent that works keeps its script when the user selects the other shell.
  - "Stop" ends all the processes of an agent at once. Windows cannot ask a process without a window to end.
  - The GUI socket stays a Unix socket (`gui.sock`). Windows 10 1803 and later have them.
  - A double click starts Kartaro again without a console window. The hidden console stays, so `git` opens no window.
- **Reason**: The human approved the plan and asked for the choice of the shell (2026-12-22). A silent change of the shell can run a check command that is for the other one.
- **Consequence**: A project has one check command, so it must work in the selected shell. An agent has no time to save its work at a stop. New dependencies, only for Windows: `dunce`, `sysinfo`, `uds_windows` and `windows-sys`.

## A-29 — Service log

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: All the processes write one text file, `logs/kartaro.log`, with the levels `error`, `warn`, `info` and `debug`. `log_level` in `config.toml` selects the least important one; the default is `debug`, so the log also has the reads of the agents. An error that does not stop the caller goes in the log. The log does not have the text of the cards.
- **Reason**: The human asked for it (2026-12-22): many errors had no trace. A table in the database cannot have the errors of the database, and each line would wake all the processes that wait for a change.
- **Consequence**: The text of an error can have a path or a part of a search. The two files use about 10 MB at most. A process that runs already uses a new level only after its next start, except the board.

## A-30 — The errors of the dispatcher are separate

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: `Dispatcher::tick` gives the runs that started and a list of errors. An error of a project, a conversation or a worktree does not stop the others.
- **Reason**: One error stopped the workflows of all the projects. It also dropped the runs that started before it in the same step, so their terminals did not open.
- **Consequence**: The board shows the errors of a step in one message, one time. The next step tries again.

## A-31 — The large source files are in smaller modules

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: The ten source files with more than 1,000 lines have child modules, one for each subject. A child starts with `use super::*`. The parent exports again the names that other modules use, so their paths do not change. The unit tests of a file go to `<file>/tests.rs` when they have more than about 200 lines; smaller tests stay in the file. The integration tests in `crates/*/tests/` stay as they are.
- **Reason**: The human asked for it. The agents read full files, and a small file uses fewer tokens (T-19).
- **Consequence**: The code only moved. `git blame` shows the move; `git blame -C` finds the older commits.

## A-32 — Kartaro protects the files of the user from the git config and from its own processes

- **Date**: 2026-12-24 · **Status**: Accepted
- **Decision**: The git commands that move a branch or remove a worktree do not use `merge.autostash` and `status.showUntrackedFiles` of the user, and they do not replace an ignored file. `kartaro run` and the processes of the agents read `config.toml` and never move it to `.bad`; only the GUI and the CLI commands that change it do that. A save keeps the symbolic link of `config.toml`.
- **Reason**: Each case could lose work: conflict markers in a file of the user, an `.env` file with the content of the branch, a new file in a removed worktree, and agents that start with the default options after an error of typing.
- **Consequence**: A merge that adds an ignored file of the user stops with the error of git. With an error in `config.toml`, `kartaro run` starts no agent.

## A-33 — Only the user can open the data folder

- **Date**: 2026-12-25 · **Status**: Accepted
- **Decision**: Kartaro sets the mode of the data folder to 0700 at the open of the database.
- **Reason**: The conversations, the logs and the attachments can have secrets.
- **Consequence**: Only the folder of `KARTARO_HOME` or `~/.kartaro` changes. On Windows, the profile folder is already private. The human can change this decision later.

## A-34 — A copy of the database before an update

- **Date**: 2026-12-25 · **Status**: Accepted (completes A-22)
- **Decision**: When a new version of Kartaro must migrate a database that has data, it first makes the copy `backups/before-update-<time>-v<schema version>.db`. The last 3 of these copies stay. The copy runs in the transaction of the first migration, so two processes that start together make one copy. An error of the copy goes to the log and does not stop the update.
- **Reason**: The daily copy starts after the migrations. After an update, the newest copy with the old schema could be some days old, or not exist.
- **Consequence**: An old Kartaro cannot open a migrated database. To go back, install the old version and run `kartaro restore before-update-…`. The first start after an update takes the time of one copy. The content of deleted cards can stay in these copies for more than 7 days.

## A-35: The sandbox of the agents on Linux

- **Date**: 2026-12-25 · **Status**: Accepted
- **Decision**: The policy is a type of core with no system code. The hidden command `kartaro sandbox-exec` turns into `bwrap`. When a protected file of git does not exist, Kartaro makes it: an empty `hooks` folder, an empty `config.worktree`, `commondir` with `.`. A protected file that is a symbolic link is an error.
- **Reason**: A mount cannot protect a file that does not exist: the agent can make it, and git outside the sandbox reads it. Git works the same with these files. The agent can replace a symbolic link.
- **Consequence**: The first sandbox of a repository adds these files to its git folder. An agent cannot change the config of the repository, so `git branch --set-upstream-to` and `git remote add` fail in the sandbox.

## A-36: The sandbox keeps the terminal session

- **Date**: 2026-12-25 · **Status**: Accepted
- **Decision**: `bwrap` runs without `--new-session`.
- **Reason**: A new session breaks the job control and the resize of an agent in a terminal, and takes the agent out of the process group that a stop signals.
- **Consequence**: A process in the sandbox can use `TIOCSTI` to type in the terminal, when the system permits it (`dev.tty.legacy_tiocsti` = 1, or a kernel before 6.2). Only an agent that attacks does this. Look at it again for the barrier against such an agent (seccomp).

## A-37: The sandbox of the agents on macOS uses `sandbox-exec`

- **Date**: 2026-12-25 · **Status**: Accepted (the human chose `sandbox-exec`)
- **Decision**: Kartaro makes an SBPL profile from the policy and runs `/usr/bin/sandbox-exec -p`. It does not block the Keychain.
- **Reason**: It is part of macOS and needs no signed app. Some agent CLIs keep their login in the Keychain.
- **Consequence**: Apple marks `sandbox-exec` as deprecated: a new macOS can remove it or change the profile language. Then `sandbox_ready` gives the reason. An agent can read the Keychain items that the system gives to its CLI. As on Linux, a process in the sandbox can use `TIOCSTI` (A-36).

## A-38: The sandbox choice is a JSON value of the project

- **Date**: 2026-12-25 · **Status**: Accepted
- **Decision**: `projects.sandbox` keeps `on`, the extra writable folders, the extra hidden paths and the default secrets that the human allows. Only a human changes it. A path is absolute or starts with `~`, and has no `..`. A writable path cannot be `/`, the home or a folder above the home.
- **Reason**: One column is sufficient for one value that changes as a whole. A folder above the home contains all the home.
- **Consequence**: The lists keep `~`, so they are correct when the home folder moves.

## A-39: One function gives the sandbox of each start

- **Date**: 2026-12-25
- **Status**: Accepted
- **Decision**: `Service::sandbox_policy` decides the sandbox of each start of an agent. `RunRequest` has the field `sandbox`, thus a new start point must give it. The command of the agent runs through `/bin/sh -c` in the sandbox. The data folder of Kartaro is writable (M-43 changes this).
- **Reason**: One place cannot forget a rule. The shell keeps the variables, quotes and operators of the command of the user. `kartaro mcp` writes the database, its `-wal` and its `-shm`.
- **Consequence**: The sandbox does not protect the database. The second phase of the plan changes this.

## A-40: A stop reaches the agent in the Linux sandbox

- **Date**: 2026-12-25
- **Status**: Accepted
- **Decision**: `bwrap` starts from a shell that ignores HUP, INT and TERM. In the sandbox, `env --default-signal` sets them back for the command. `bwrap` runs without `--die-with-parent`: the script of the agent ends at once on a stop, and this option would then kill all in the sandbox. The human decided to solve this before the agents use the sandbox.
- **Reason**: A `bwrap` that ends on TERM kills all in the sandbox at once, so the agent CLI cannot save its state. The shell and `env` need no new dependency.
- **Consequence**: The Linux sandbox needs GNU `env` 8.31 or later. `sandbox_ready` checks it, and the agent does not start without it.

## A-41: The check and the setup run in the sandbox of the project

- **Date**: 2026-12-25
- **Status**: Accepted
- **Decision**: With the sandbox on, `check::run_with` runs the check and setup commands in a sandbox. The policy is the one of an agent with no CLI state folders and no MCP socket. `merge_check::Request` carries the choice of the project (`ProjectSandbox`), because the merge chooses the folder later. Kartaro replaces the setup mark in the git folder and does not follow a link there.
- **Reason**: These commands run code that the agent wrote. Outside the sandbox, a test can do all that the sandbox refuses to the agent.
- **Consequence**: A check that writes out of its folder, the caches and the extra folders fails. The human adds the folder to the project.

## A-42: The sandbox closes the services of the system, and the CLIs of the keyring keep the session D-Bus

- **Date**: 2026-12-25
- **Status**: Accepted
- **Decision**: The sandbox hides the sockets of the services that run a command (D-Bus, systemd of the user, Docker, Podman), removes the variables that give access to them or to an account, and keeps read only the files that a CLI or a toolchain runs later. `agy`, `copilot` and `junie` get the socket and the variable of the session D-Bus, and `kartaro project sandbox` warns about them (decision of the human). The list of the open ways is in `architecture.md`.
- **Reason**: A local service runs a command outside the sandbox. These three CLIs read their login from the keyring through the session D-Bus, so without it the login fails. Claude Code, Codex, OpenCode and Pi log in without it (test of 2026-12-25).
- **Alternatives**: `xdg-dbus-proxy` with only the Secret Service (a new program, and the agent reads all the keyring). No login for these CLIs in the sandbox.

## A-43: A hostile agent proves the sandbox, and CI cannot skip it

- **Date**: 2026-12-25 · **Status**: Accepted
- **Decision**: `crates/cli/tests/sandbox_escape.rs` runs a hostile fake agent through the dispatcher. It looks at the host, not at what the agent says. When `CI` is set and the computer has no sandbox, the test fails. The Linux job installs `bubblewrap` and permits user namespaces.
- **Reason**: A test that skips in silence proves nothing.
- **Consequence**: A change that opens one of these ways out fails the test. The test runs itself again with a `HOME` of its own, for a secret of the default list.

## A-44: The human can block programs in the sandbox

- **Date**: 2026-12-27 · **Status**: Accepted
- **Decision**: The sandbox choice of a project has the list `blocked`: names or paths of programs. Each start finds the files of a name in `PATH` and adds them to the hidden paths of the policy. On macOS a hidden path also denies `process-exec*`.
- **Reason**: Request of the human. A hidden file already does not run on Linux, where `/dev/null` covers it. On macOS the profile permitted the run, because it is not a read.
- **Consequence**: The list prevents a mistake, not a hostile agent: a copy of the program in another folder runs. The sandbox does not see the arguments, so it cannot block only `docker push`.

## A-45: The code that the interfaces share is in `kartaro-app`

- **Date**: 2026-12-27 · **Status**: Accepted
- **Decision**: The crate `crates/app` (`kartaro-app`) has what each interface for a human needs: the content of the views, the flows of more than one step and the notices. It depends on `kartaro-core`. It does not depend on `gpui`, a web framework or an async runtime.
  - A business rule stays in `Service`. A read or a write of one call goes directly to `Service`, with no function in `kartaro-app`.
  - The functions are synchronous and take `&Service` or `&mut Service`. The interface selects the thread.
  - The interface keeps the drawing, the text fields, the focus, the cursor, the scroll, the dialogs and the windows.
- **Reason**: Request of the human: a web interface comes next to the GUI. The code was in `crates/gui`, which needs GPUI, so a web interface had to copy it. The compiler now shows an error when the shared code uses GPUI.
- **Consequence**: The shared code has tests without GPUI (`make test-app`) and is in the 90% of `make coverage`.

## A-46: A save of `config.toml` writes only the changed values

- **Date**: 2026-12-27 · **Status**: Accepted
- **Decision**: `config::save_changes(dir, base, mine)` takes a lock (`config.lock`), reads the file again, puts in it the values that differ between `base` and `mine`, and writes it. `base` is the config at the last read or write of the caller. A table changes key by key. A list is one value. The GUI uses this function for each save.
- **Reason**: The GUI wrote all the file from its memory. With a web interface next to it, or an editor, the last write removed the changes of the other one.
- **Consequence**: Two interfaces can change different values at the same time. For the same value, the last write wins. The GUI does not apply a change of another process before its next start. A file with an error stops the save: before, the GUI replaced the file.
- **Changed by**: A-55 (the GUI applies the change of another process).

## A-47: One source for the look of the two interfaces

- **Date**: 2026-12-28 · **Status**: Accepted
- **Decision**: `kartaro-app` has the colors (`palette.rs`, `themes/kartaro.json`) and the names, texts and icons of the marks of a card (`marks.rs`). A color is a number, and an icon is the name of a file of Lucide. The GUI makes the types of GPUI from them, and the web makes `theme.css`. In the browser, idiomorph changes only the parts of a page that are different.
- **Reason**: The human wants the same interface in the browser (2026-12-28). A copy of the colors and the texts becomes different with time. A replacement of the full content closed the menus and removed the text of a field at each change of the board.
- **Consequence**: A new color or mark goes in `kartaro-app`. The layout still has two sources: GPUI and CSS.

## A-48: The browser sends each write to one address and reads the page again

- **Date**: 2026-12-28 · **Status**: Accepted
- **Decision**: A write is `POST /do/<action>` with the fields of a form. The reply is JSON: a toast, an error, or the next address. Then the page reads its address again, as for a change of another process. The menus and the short dialogs come from `GET /layer/<name>` and stay outside of the part that changes. The Undo stack belongs to one login.
- **Reason**: One path for all the changes: the page cannot show a state that the database does not have. A new page during a menu or a form must not close it. Two browsers must not revert the changes of each other.
- **Consequence**: Each write costs one more read of the page. A drag moves the card at once, and the next page corrects its place.

## A-49: The browser saves a property at once and keeps the texts that are not saved

- **Date**: 2026-12-28 · **Status**: Accepted
- **Decision**: In the dialog of a card, a property, a reviewer or a step is one write. A write of a step has the text that the human saw, and the server refuses it when the step is different. "Save" sends only the changed texts. The browser keeps a text that is not saved for its tab, so a closed card asks nothing. A `GET` writes nothing: the script sends the write that marks a card as seen.
- **Reason**: An agent marks the steps while the human reads the card. A list of all the steps from an old page removes its marks. A browser can load a page again, or before the human opens it.
- **Consequence**: The steps are different from the GUI, which saves them with "Save". A text that is not saved is only in one tab.

## A-50: Markdown becomes HTML from its tree, with a limit

- **Date**: 2026-12-28 · **Status**: Accepted
- **Decision**: The web interface reads a text with the crate `markdown` (it was in `Cargo.lock` through GPUI Component) and writes the HTML of each known node. It does not use the HTML of the crate. HTML in a text shows as text. A text with a line of more than 100 marks of quotes and lists, or with a longer row of `*`, `_` or `~`, shows as plain text.
- **Reason**: The text comes from agents and from issues. The time of the parser grows with the square of the levels: 16 KB of `>` took 0.9 s, and the drop of its tree used all the stack and stopped the server.
- **Consequence**: One text cannot stop the server. A normal text never has 100 levels.

## A-51: The server makes the diff, in parts and with a time limit for its colors

- **Date**: 2026-12-28 · **Status**: Accepted
- **Decision**: `crates/app/src/diff.rs` reads the patches of the core, and `crates/web` writes the HTML of the lines. The colors come from `tree-sitter-highlight` with the grammars of the GUI, in parts of 32 KiB, for one second at most for a page. A page has the files of the first 1,500 lines and reads the next ones on scroll. The server makes the quote of a line note from the round, not from the browser.
- **Reason**: The patch reader of the GUI is a part of GPUI Component. The time of the colors grows with the square of the levels of the code, and the library does not stop when the caller asks. The code comes from agents.
- **Consequence**: Some files of a very large round show with no color. A part that starts in the middle of a long comment can have wrong colors.

## A-52: The long git work runs in the server, only for the code that the human saw

- **Date**: 2026-12-28 · **Status**: Accepted
- **Decision**: A merge, a push and a revert run on a thread of the server (`crates/web/src/jobs.rs`). The reply of the write comes at once, and the end comes as an event. A write of a merge, a push or a queue has the commit of the branch that the dialog showed. The server refuses it when the branch has another commit.
- **Reason**: A check can take some minutes. A phone closes its page before that. An agent can add commits while the human reads the dialog.
- **Consequence**: The GUI does not compare the commits of a merge, because its dialog reads them in the same process. The work ends with the server.

## A-53: The browser reads a conversation in parts, over one connection

- **Date**: 2026-12-28 · **Status**: Accepted
- **Decision**: `/events` tells the page that a conversation has new text, and the page asks for the parts after its last number. The server keeps the messages of the last 8 conversations in memory, and it looks at their files 4 times a second only while a page is open. The state, the requests and the field of a conversation are normal page content. `router` starts no agent: only `kartaro serve` does.
- **Reason**: A browser opens six connections to one address without `https`, so a second stream for each conversation blocks the tabs. The text of an agent changes many times a second, and a new page for each change is slow and moves the cursor of the human.
- **Consequence**: New text shows about 0.3 s after the agent writes it. After a restart of the server, the page reads the conversation again.

## A-54: The browser saves each field of a draft by itself

- **Date**: 2026-12-28 · **Status**: Accepted
- **Decision**: A write of a draft has one field, the position of its card and the shape of the draft that the page showed: its revision and the origin of each card. The server puts the field in the saved draft, in one step with the read. It refuses a write with another shape.
- **Reason**: The GUI saves the whole draft, because it has the draft in memory. A page of a browser can be old: the agent can send a new draft, and a phone can show the same plan. A whole draft from an old page removes the changes of the others.
- **Consequence**: Two pages can edit different fields of one draft. A text belongs to the card and the draft that showed when the human typed it. When the page shows another one, a message gives the text back.

## A-55: The GUI and the browser follow `config.toml`

- **Date**: 2026-12-28 · **Status**: Accepted
- **Decision**: The GUI looks at the time and the size of `config.toml` at each change of the database, and each 5 s. When the file has other values than the last read or write, the GUI takes them (`config::Follower`). A value that this GUI changed and did not save stays. The open pages of the browser read their address again for such a change. This changes A-46, where the GUI used the change at its next start.
- **Reason**: The browser now changes the settings (P-153). A window with the old columns, prompts or agents shows and starts something else than the human set.
- **Consequence**: An edit with a text editor also applies at once, and so do the commands of the agents in the file. A file with an error changes nothing, and the GUI tells it one time. A text field of the Settings that is open keeps its text: a save there writes this text.
