# Kartaro

A native kanban board for humans and AI agents. The GUI uses [GPUI](https://gpui.rs).
Agents use the board through MCP. Inspired by [kanzo](https://github.com/emanuele-em/kanzo).

- One binary. `kartaro` opens the board. `kartaro mcp` is the MCP server (stdio).
- One SQLite file in `~/.kartaro/kartaro.db` (set `KARTARO_HOME` to change the folder).
  The GUI and the agents open the same file. Agents work when the GUI is closed.
- macOS only (v1).

![Board, dark theme](docs/images/board-dark.png)
![Board, light theme](docs/images/board-light.png)

The GUI has a light and a dark theme. The default follows the macOS appearance. Change it in **Settings**.

## Columns

`Backlog` → `Todo` → `Doing` → `Awaiting human` → `Review` → `Done` / `Closed`

- An agent claims a task with `next_task`. The claim is atomic and does not expire.
  To give back a task of an agent that stopped, move it to `Todo`.
- An agent asks 1–4 questions with `ask_human` (options, multi-select, free text), like the question tool of agent harnesses. The task goes to `Awaiting human` and keeps its owner. The call blocks until you answer on the card.
  You answer in the task dialog. The task goes back to `Doing` for the same agent.
- Agents can move tasks to `Done`/`Closed` only if the project allows it
  (`kartaro project agents-can-finish <key> on`). The default is off: agents stop at `Review`.
- Agents create tasks only in `Backlog` or `Todo`.
- A task with an open `waits_on` dependency is dimmed and `next_task` skips it.
- A task marked "human-only" is never given to an agent.

## Install

```sh
cargo install --path crates/cli
kartaro connect          # registers the MCP server in Claude Code, Codex and Gemini CLI, if found
cd ~/code/my-repo
kartaro project add api  # creates project `api` and links this repo (by git remote)
kartaro                  # opens the board
```

To register by hand, add a stdio MCP server with the command `kartaro mcp`.

## MCP tools

| Tool | Use |
|---|---|
| `list_projects` | Projects, open task counts, linked repos. |
| `next_task` | Claim the next ready task (priority, then board order). Optional `query`. |
| `list_tasks` | Search with the board syntax (`is:mine` = your tasks). |
| `get_task` | One task with description and comments. |
| `create_task` | New task in `todo` or `backlog`. |
| `update_task` | Status, comment, title, description, tags, priority, `waits_on`, in one atomic call. |
| `ask_human` | Ask 1–4 questions; the task goes to `awaiting_human`. Blocks up to 300 s for the answers. |
| `wait_for_decision` | After an `ask_human` timeout: block up to 300 s for the answers. |
| `update_comment` | Edit one of your note comments (by comment ID). |
| `delete_comment` | Delete one of your note comments (by comment ID). |

The project comes from the git remote of the agent's directory. Replies are compact text:

```
api#12 [doing] P1 Fix login  tags:auth  owner:claude-code
```

## Search syntax

`tag:auth` `status:todo,doing` `priority:<=P1` `owner:claude` `project:api`
`is:waiting` `is:human` `is:open` `is:finished` `has:deps` `has:owner`
`title:login` `description:old` `comment:blocked` `id:12` `id:api#12` `comments:>2`
`has:tags` `has:description` `no:tags`
`created:>2026-01-01` `updated:<2026-02-01`, free text, and `-` to negate (`-is:human`).
`sort:updated` `sort:created` `sort:priority` `sort:id` (a leading `-` in the value reverses the order).

## Mouse and keyboard

All work is possible with the mouse: buttons, fields and drag and drop. See [docs/gui.md](docs/gui.md#mouse). The keys below are shortcuts.

| Key | Action |
|---|---|
| `h` `j` `k` `l` / arrows | Move the selection |
| `Enter` | Open the task dialog |
| `n` | New card |
| `/` | Search |
| `m` | Move the card (palette) |
| `i` | "Waiting for me": the feed of the open questions (all projects) |
| `u` | "My tasks" (all projects) |
| `cmd-z` | Undo the last move or field edit of a card |
| `x` | Select or unselect the focused card |
| `cmd-k` | Command palette |
| `?` / `cmd-/` | Keyboard shortcuts |
| `Esc` | Close the dialog or palette, or clear the selection |

You can also drag cards between and inside columns.
Cmd-click or Shift-click cards to select several. The header bar moves, tags, sets the priority or deletes the selected cards; drag a selected card to move the group.
You get a macOS notification when an agent asks a question or sends a task to review.

## CLI

```sh
kartaro add "Fix login" --tags auth,api --priority P1 [--status backlog] [--waits-on api#3] [--human]
kartaro list [query] [-p <key> | --all]
kartaro move <id> <status> [-c "comment"]
kartaro comment <id> "text"     # "-" reads the text from stdin
kartaro done <id>
kartaro watch [-p <key>] [--json] [--task] [--kind <kind>]
kartaro project add <key> [--name "Name"] | link <key> [remote] | list | agents-can-finish <key> on|off
kartaro export [--json | --md]
kartaro --timing         # prints the time to the first frame
kartaro dev seed 5000    # performance test data in project `seed`
```

## Development

```sh
make check   # format, clippy, tests
make         # list all targets
```

Crates: `kartaro-core` (model, SQLite, rules, events, search; no GPUI),
`kartaro-mcp` (rmcp server), `kartaro-gui` (GPUI), `kartaro` (binary).
Every write goes through `kartaro_core::Service` in one transaction and records an event.
The GUI follows the event feed (`PRAGMA data_version` every 100 ms).
A future share mode can serve the same feed over HTTP.

GPUI 0.3 needs Rust 1.101, so `rust-toolchain.toml` uses the `beta` channel.
Change it to `stable` when Rust 1.101 is released.
The GUI compiles its Metal shaders at run time (`runtime_shaders`), so the build does not need Xcode.

## Documentation

See [docs/](docs/README.md): architecture, data model, rules, MCP, search, GUI, CLI, development, and [pending work](docs/pending.md).

## License

MIT OR Apache-2.0.
