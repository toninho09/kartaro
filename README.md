<img src="crates/gui/assets/icon.png" width="112" alt="Kartaro" align="right">

# Kartaro

**A native kanban board that humans and AI agents share.**

One binary. One SQLite file. No server. The GUI and the agents read and write the same board.

[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT_OR_Apache--2.0-blue.svg)](#license)
![Platform: macOS and Linux](https://img.shields.io/badge/platform-macOS_%7C_Linux-black.svg)
![Rust: beta](https://img.shields.io/badge/rust-beta-orange.svg)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/board-dark.png">
  <img src="docs/images/board-light.png" alt="The board of the project API, with the columns Backlog, Todo, Doing, Awaiting human and Review">
</picture>

## Why Kartaro

- **One binary, one file.** `kartaro` opens the board. `kartaro mcp` is the MCP server. All data is in `~/.kartaro/kartaro.db`. No account, no server, no cloud.
- **The agents work when the GUI is closed.** Open the board when you want. The agents continue.
- **The human keeps the control.** Agents stop at `Review` until you approve. They ask with `ask_human`. You pause them, set limits and keep the tasks that are "Human only".
- **A native app.** Rust and [GPUI](https://gpui.rs). A fast window, notifications, a light and a dark theme, and a menu bar item on macOS.
- **Works with the agents that you have.** MCP over stdio. Claude Code, Codex, Antigravity CLI, Gemini CLI, Cursor CLI, Pi and OpenCode connect with one command. No plugin.
- **Made for code review.** The agent sends its commits. You read the diff in the task, write line notes, approve or ask for changes.

Kartaro takes its idea from [kanzo](https://github.com/emanuele-em/kanzo). It is for macOS and Linux (Wayland and X11). On Linux a tray icon replaces the menu bar item, and there is no Dock badge and no global shortcut.

## How it works

1. You write a task: a title, a description with the files, the rules and the criterion of done.
2. The agent calls `next_task`. The claim is atomic. The card goes to `Doing` with its owner.
3. The agent works and comments. When it needs a decision, it calls `ask_human`. The card goes to `Awaiting human`. You answer in the GUI. The card returns to `Doing`.
4. The agent sends its code and moves the card to `Review`. You read the diff, approve, or ask for changes.
5. "Approve" moves the card to `Done`. "Request changes" returns it to `Todo` with your notes.

The columns: `Backlog` → `Todo` → `Doing` → `Awaiting human` → `Review` → `Done` / `Archived`

## Features

### The board

Seven columns, drag and drop, and cards with the data that you need: the ID, the priority (P0 to P3), the tags with a fixed color, the steps count, the age in the column and the owner avatar.

- A card that waits on another task is dimmed. `next_task` skips it.
- A dot on a card shows a change by an agent that you did not see.
- A clock icon shows an expired lease: the owner agent gave no signal for 2 hours.
- `Done` and `Archived` are thin strips. Archived shows the last 10 cards and has a search for older cards. Hide or order the columns of each project in Settings.
- Swimlanes: group the cards of each column by priority, owner or tag.
- Filter with the search syntax. The filter box has chips and autocompletes the values.
- Select many cards with cmd-click, shift-click or `x`. Move, tag, set the priority or delete them together.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/group-dark.png">
  <img src="docs/images/group-light.png" alt="The board with swimlanes by priority in each column">
</picture>

<details>
<summary>Filter and selection</summary>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/filter-dark.png">
  <img src="docs/images/filter-light.png" alt="The filter box with the terms tag:ux and is:open, a chip for each term, the count of the cards and the two cards that match">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/select-dark.png">
  <img src="docs/images/select-light.png" alt="Two selected cards with a check mark, and the selection bar in the header: Move to, Tag, Priority and Delete">
</picture>

</details>

### Questions from the agents

The agent asks 1 to 4 questions with `ask_human`: options with a description, one choice or many, and a free text. The card goes to `Awaiting human` and keeps its owner.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/waiting-dark.png">
  <img src="docs/images/waiting-light.png" alt="The feed Waiting for me with a question of an agent and the answer form">
</picture>

- The feed **Waiting for me** (`i`) shows the open questions of all projects, each one with its answer form.
- The menu bar item counts the cards that wait for you. A click on a question opens a small answer window. The board window can stay closed.
- A system notification and a sound (optional) tell you that a card waits for you.
- **Send answer** moves the card back to `Doing` for the same agent. The answer starts a new lease.
- When the call of `ask_human` ends before your answer, the agent calls `wait_for_decision`.

### Code review

In a project with a linked repository, an agent can move a card to `Review` only with a code round: its commits, or a branch and its base. The task dialog shows the round.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/code-dark.png">
  <img src="docs/images/code-light.png" alt="The task dialog with the code panel: the commits of the round, the files and the diff with syntax colors">
</picture>

- The diff has syntax colors for Rust, TypeScript, TSX, JavaScript, Python, Go, TOML and Markdown, in the unified or the split view.
- A commit chip shows the changes of one commit.
- The images of the commits show in the panel: a thumbnail in the file list, the image large with a click.
- Write a line note on one line, or on many lines: select the lines and click `+`.
- **Approve** moves the card to `Done`. **Request changes** needs a comment or a line note. It moves the card to `Todo` and clears the owner. The agent reads the notes in `get_task` and sends a new round.
- The card shows `+a −r` of the latest round.
- A check command per project (for example `make check`): an agent cannot move code that fails it to `Review`.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/code-image-dark.png">
  <img src="docs/images/code-image-light.png" alt="The code panel with an image of the commits: a thumbnail in the file list and the image large in the place of the diff">
</picture>

### The task dialog

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/task-dark.png">
  <img src="docs/images/task-light.png" alt="The task dialog with the description, the properties, the steps and the activity">
</picture>

- A Markdown description with Edit and Preview.
- A steps checklist, `Waits on` and `Blocks`, tags, priority, owner and "Human only".
- Attachments: paste or drop a file on the description or the comment box (10 MB each).
- Comments with edit, and one timeline of the changes, the comments and the work log of the agents, oldest first.
- "Copy as Markdown" gives the task with its comments, for a prompt or a document.
- "Run agent" starts Claude Code, Codex, Antigravity CLI, Gemini CLI, Cursor CLI, OpenCode, Pi or a custom CLI for the task in your repo: in a terminal window, in a terminal inside Kartaro, or headless with a log file.
- Terminals inside the window: open a shell from the sidebar, next to your board. The sidebar shows when a terminal works, is idle or needs you.
- Subtasks: split a task into children. The parent waits until they are finished.
- "Copy prompt for" copies the prompt of an agent for the task.
- "Open in floating window": a small window that stays above the other apps.
- `kartaro open <id>` opens the dialog from a terminal or from an agent.

### You keep the control

- Agents stop at `Review`. The switch "Agents can finish" of a project lets them move a card to `Done` or `Archived`.
- **Pause** the agents of a project from the header. `next_task` gives no task until you resume.
- **WIP limit** for `Doing`: the column turns amber at the limit, and `next_task` gives no task.
- **Release** a task when an agent stopped. The owner clears.
- **Human only** tasks are never given to an agent.
- Agents create tasks only in `Backlog` or `Todo`. Agents cannot delete tasks.
- An agent cannot change a task that another agent owns.
- Saved filters: a search with a name, as a sidebar view and in the menu of the search box.
- Many projects: pin projects, put them in groups that open and close, and find a project with the search of the sidebar.

<details>
<summary>Activity</summary>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/activity-dark.png">
  <img src="docs/images/activity-light.png" alt="The activity panel of the bell: the recent changes of the agents, with the filter Needs action">
</picture>

</details>

### Every day

- **Quick add**: a global shortcut opens a small window. Type a title, select a project, press `Enter`. The card is in `Backlog`.
- **My tasks** (`u`): a view with its own query (default `is:human is:open`).
- The **bell** in the header shows the activity of the agents, with the filter "Needs action".
- Menu bar counters and the Dock badge for the cards that wait for you.
- On Linux, `ctrl` replaces `cmd` in the shortcuts. Undo with `cmd-z`. The command palette with `cmd-k`. The shortcuts dialog with `?`.
- A light and a dark theme. The default follows the appearance of the system.
- The CLI, the MCP and the search box use the same search syntax.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/palette-dark.png">
  <img src="docs/images/palette-light.png" alt="The command palette over the board: the search field and the commands, for example Move to Backlog and Priority P0">
</picture>

<details>
<summary>Quick add, shortcuts and My tasks</summary>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/quick-add-dark.png">
  <img src="docs/images/quick-add-light.png" alt="The quick add window: a title field, a project selector and the button Add">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/help-dark.png">
  <img src="docs/images/help-light.png" alt="The Keyboard shortcuts dialog over the board: the keys of the board, of the task dialog, of the palette and the general keys">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/my-tasks-dark.png">
  <img src="docs/images/my-tasks-light.png" alt="The view My tasks: the human-only open cards of all projects">
</picture>

</details>

<details>
<summary>Settings</summary>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/settings-dark.png">
  <img src="docs/images/settings-light.png" alt="The Settings window">
</picture>

</details>

## Install

### With Homebrew (macOS on Apple silicon)

```sh
brew install toninho09/tap/kartaro
```

Homebrew sets no quarantine flag on the binary, so no other step is necessary. The formula is in [homebrew-tap](https://github.com/toninho09/homebrew-tap).

### From a release

Download `kartaro-<version>-aarch64-apple-darwin.tar.gz` from [Releases](https://github.com/toninho09/kartaro/releases) (macOS on Apple silicon). The binary has no Apple signature. Remove the quarantine flag before the first start:

```sh
tar -xzf kartaro-*-aarch64-apple-darwin.tar.gz
cd kartaro-*-aarch64-apple-darwin
xattr -d com.apple.quarantine kartaro
mv kartaro /usr/local/bin/      # or another folder in your PATH
```

On Linux (x86_64, glibc 2.39 or newer, for example Ubuntu 24.04), download `kartaro-<version>-x86_64-unknown-linux-gnu.tar.gz`:

```sh
tar -xzf kartaro-*-x86_64-unknown-linux-gnu.tar.gz
mkdir -p ~/.local/bin
mv kartaro-*-x86_64-unknown-linux-gnu/kartaro ~/.local/bin/   # or another folder in your PATH
```

To show Kartaro in the app menu of the desktop, copy the desktop file and the icon of the same folder:

```sh
install -Dm644 kartaro-*-x86_64-unknown-linux-gnu/kartaro.desktop -t ~/.local/share/applications/
install -Dm644 kartaro-*-x86_64-unknown-linux-gnu/kartaro.png -t ~/.local/share/icons/hicolor/512x512/apps/
```

Or download `kartaro-<version>-x86_64.AppImage`, which is one file with no installation:

```sh
chmod +x kartaro-*-x86_64.AppImage
./kartaro-*-x86_64.AppImage             # also with commands, for example `connect`
```

On Arch Linux, put the `PKGBUILD` of the release in an empty folder and run `makepkg -si` there.

The binary needs a Vulkan driver and the libraries `libxkbcommon-x11`, `libxcb`, `fontconfig` and `libwayland-client`. Most desktops have them.

### From source

Requirements: macOS or Linux, Git, and Rust with [rustup](https://rustup.rs). The file `rust-toolchain.toml` selects the `beta` channel, because GPUI 0.3 needs Rust 1.101. rustup installs the channel at the first command.

```sh
git clone https://github.com/toninho09/kartaro
cd kartaro
cargo install --path crates/cli

kartaro connect                 # registers the MCP server in Claude Code, Codex, Antigravity CLI, Gemini CLI, Cursor CLI, Pi and OpenCode, when found

cd ~/code/my-repo
kartaro project add api         # creates the project `api` and links this repository (by its git remote)
kartaro                         # opens the board
```

The MCP server finds the project from the git remote of the folder of the agent. Start the agent in the folder of the repository.

To register the server by hand, add a stdio MCP server with the command `kartaro mcp`:

```sh
claude mcp add --scope user kartaro -- "$(command -v kartaro)" mcp
codex  mcp add kartaro -- "$(command -v kartaro)" mcp
agy mcp add kartaro -- "$(command -v kartaro)" mcp
gemini mcp add --scope user kartaro "$(command -v kartaro)" mcp
```

The guide [docs/guide.md](docs/guide.md) shows each flow step by step: a project, an agent, a task, an answer, a review.

## MCP tools

The server `kartaro mcp` runs on stdio. The name of the agent (`clientInfo.name`) becomes the owner of the tasks that it claims.

| Tool | Arguments | Use |
|---|---|---|
| `list_projects` | — | One line per project. `*` marks the project of the current folder. |
| `focus` | — | The card that the human has open in the GUI, or `no card open`. |
| `next_task` | `project?`, `query?` | Claims the next ready task (priority, then board order). Sets the owner and the lease. |
| `list_tasks` | `query?`, `project?`, `limit?` | One line per task, with the search syntax. `is:mine` = the tasks of the agent. |
| `get_task` | `id` | The full task: description, attachments, comments and line notes. |
| `create_task` | `title`, `description?`, `tags?`, `priority?`, `status?`, `waits_on?`, `steps?`, `project?` | A new task in `todo` or `backlog`. No priority = P2. |
| `update_task` | `id`, `status?`, `comment?`, `title?`, `description?`, `tags?`, `priority?`, `waits_on?`, `steps?`, `attachments?`, `code?` | Changes the task in one transaction. `code` sends a code round. `attachments` adds local files (10 MB each). |
| `review_task` | `id`, `verdict` (`approve`/`changes`), `comment` | The verdict of a reviewer agent that the workflow started. |
| `propose_plan` | `plan`, `tasks` (1–50) | Sends the draft of a plan. The human approves it before the cards exist. |
| `get_plan` | `plan` | Reads a draft with the changes and the comments of the human. |
| `heartbeat` | `reference` | Renews the lease of the claim for 2 h. Only the owner agent. |
| `log` | `reference`, `text` | Adds a line to the work log of the task. The log is append-only. |
| `ask_human` | `id`, `questions` (1–4), `timeout_s?` (0–300) | Asks the human. The card goes to `awaiting_human`. Blocks until the answer or the timeout. |
| `wait_for_decision` | `id`, `timeout_s?` (0–300) | Waits for the answer of the last `ask_human`, also after a timeout. |
| `wait_for_tasks` | `ids`, `timeout_s?` (0–300) | Blocks until all the tasks change status, or the timeout. |
| `update_comment` | `id`, `comment_id`, `body` | Edits one of the `note` comments of the agent. |
| `delete_comment` | `id`, `comment_id` | Deletes one of the `note` comments of the agent. |
| `delete_attachment` | `id`, `attachment_id` | Deletes an attachment of the task. |

The replies are short text, one line per task:

```
api#12 [doing] P1 Fix login  tags:auth  owner:claude-code
```

Each error has a clear text, for example `api#12 belongs to claude-code` or `project 'api' is at its WIP limit (3/3)`. The details are in [docs/mcp.md](docs/mcp.md).

## Search syntax

The search box of the GUI, the tool `list_tasks`, the CLI `list` and the queries of "My tasks" and `next_task` use one parser.

| Term | Matches |
|---|---|
| `tag:auth` | The tag. |
| `status:todo,doing` | One of the statuses. |
| `priority:P1`, `priority:<=P1`, `priority:P0..P1` | Priority compare or range. No priority counts as P2. |
| `owner:claude`, `project:api` | Owner name, project key. |
| `id:12`, `id:api#12`, `id:1..10` | Task number, full reference, or a range of numbers. |
| `title:login`, `description:old`, `comment:blocked` | The field contains the text. |
| `comments:2`, `comments:>2`, `comments:1..3` | Comment count compare or range. |
| `created:>2026-01-01`, `updated:2026-01-01..2026-01-31` | Date compare or range. |
| `is:waiting`, `is:human`, `is:open`, `is:finished` | Flags. `is:mine` = the tasks of the agent (MCP only). |
| `has:deps`, `has:owner`, `has:priority`, `has:tags`, `has:description` | The field has a value. `no:` is the opposite. |
| `sort:updated`, `sort:created`, `sort:priority`, `sort:id` | Order of `list_tasks`. A `-` in the value reverses the order. |
| `login page` | Free text in the title or the description. |

Put `-` before a term to negate it. Use double quotes for text with spaces (`"login page"`). All the terms must match. Details: [docs/search.md](docs/search.md).

```
tag:auth is:open priority:<=P1
status:review owner:claude-code
-is:human -has:deps login
```

## Keyboard

All the work is possible with the mouse: buttons, fields and drag and drop ([docs/gui.md](docs/gui.md#mouse)). The keys are shortcuts.

| Key | Action |
|---|---|
| `h` `j` `k` `l` or arrows | Move the selection. |
| `Enter` | Open the task dialog. |
| `n` | Open the New card dialog (status `todo`). |
| `/` | Focus the search box. |
| `m` | Palette with "Move to ..." commands. |
| `i` | Show "Waiting for me". |
| `u` | Show "My tasks". |
| `x` | Add or remove the focused card from the batch selection. |
| `cmd-z` | Undo the last human change of a card (move or field edit). |
| `cmd-k` | Command palette. |
| `?` or `cmd-/` | Keyboard shortcuts dialog. |
| `Esc` | Close the palette or the dialog, or clear the batch selection. |
| `cmd-q` | Quit. |

On Linux, use `ctrl` in place of `cmd`.

In the task dialog, `j`/`k` or the arrows show the next or the previous card of the column.

## CLI

The CLI is the same binary as the GUI. No command opens the board. `KARTARO_HOME` changes the data folder (default `~/.kartaro`).

```sh
kartaro                                   # opens the board
kartaro --project api --theme dark        # open the board of a project, in a theme for this run
kartaro --timing                          # print the time to the first frame

kartaro add "Fix login" --tags auth,api --priority P1 [--status backlog] [--waits-on api#3] [--human] [-d "description"]
kartaro list [query] [-p <key> | --all]   # one line per task; default query: is:open
kartaro move <id> <status> [-c "comment"] # status: backlog, todo, doing, awaiting_human, review, done, archived
kartaro done <id>
kartaro comment <id> "text"               # "-" reads the text from stdin
kartaro log <id> "text"                   # adds a line to the work log
kartaro code <id> [--commits <sha>...] [--branch <branch> --base <base>]   # send a code round for the review
kartaro open <id>                         # opens the task dialog in the GUI; starts the GUI when it is not running
kartaro watch [-p <key>] [--json] [--task] [--kind <kind>]   # one line per event as the board changes
kartaro restore [<name>]                 # list the daily backups, or put one back
kartaro export [--json | --md]            # all projects and tasks, also archived

kartaro project add <key> [--name "Name"]         # creates the project and links the current repository
kartaro project link <key> [remote]               # links the current repository, or the given remote
kartaro project list
kartaro project rename <key> <name>               # the key does not change
kartaro project agents-can-finish <key> on|off    # lets agents move tasks to done or archived
kartaro project archive <key> on|off              # the tasks stay
kartaro project delete <key> [--force]            # the project needs no tasks, unless --force

kartaro connect                           # registers the MCP server in the agent CLIs found on this machine
kartaro mcp                                # the MCP server on stdio (the agents start it)
```

Details: [docs/cli.md](docs/cli.md).

## Development

```sh
make check    # format, clippy and tests: run it before you finish
make          # lists all the targets
make seed run # opens the GUI with test data (KARTARO_HOME=/tmp/kartaro-dev)
make shot     # a PNG of the GUI that an agent can read
```

| Crate | Content |
|---|---|
| `kartaro-core` | The model, SQLite, the business rules in `Service`, the events and the search parser. No GPUI. |
| `kartaro-mcp` | The MCP server on stdio (rmcp). |
| `kartaro-gui` | The GUI (GPUI). |
| `kartaro` | The binary: the GUI and the CLI. |

Each write goes through `kartaro_core::Service` in one `IMMEDIATE` transaction and records an event. The GUI follows the event feed. GPUI 0.3 needs Rust 1.101, so the toolchain is `beta`. More: [docs/development.md](docs/development.md) and [docs/architecture.md](docs/architecture.md).

## Documentation

| Doc | Content |
|---|---|
| [docs/guide.md](docs/guide.md) | The user guide: each flow step by step, with a table of problems and fixes. |
| [docs/mcp.md](docs/mcp.md) | The MCP server: the tools, the questions, the code rounds, the reply format, the agent loop. |
| [docs/search.md](docs/search.md) | The search syntax, the autocomplete and the examples. |
| [docs/gui.md](docs/gui.md) | The GUI: layout, themes, dialogs, code review, keyboard, notifications. |
| [docs/cli.md](docs/cli.md) | The CLI commands. |
| [docs/architecture.md](docs/architecture.md) | The crates, the processes, the IPC, the write path, the events, the config file. |
| [docs/business-rules.md](docs/business-rules.md) | The rules of the claim, the questions, the lease, the WIP limit, the code review, and the error texts. |
| [docs/data-model.md](docs/data-model.md) | The schema and the migrations. |
| [docs/development.md](docs/development.md) | The toolchain, the checks, the CI, the tests, the screenshots. |
| [docs/decisions/](docs/decisions/README.md) | The decisions with their date. |
| [docs/pending.md](docs/pending.md) | The open work. |

Questions and ideas: [issues](https://github.com/toninho09/kartaro/issues).

## License

MIT OR Apache-2.0.
