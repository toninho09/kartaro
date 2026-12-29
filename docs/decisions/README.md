# Decisions

Each decision has an ID, a date, a status, a title and a group prefix.

Status: **Accepted**, **Changed** (replaced by a later decision), **Open** (waits for an answer).

## New decisions

Add each new decision in its own file `docs/decisions/<ID>.md`. The ID uses the group prefix and the card number: for example `P-c141`. A second decision of the same group in the same card adds `-2`: for example `P-c141-2`. For work with no card, the ID uses the date: for example `P-d20261229`.

The file format:

```markdown
# P-c141 — Title of the decision

- **Date**: 2026-12-29 · **Status**: Accepted
- **Decision**: The rule.
- **Reason**: Why the human decided it.
- **Consequence**: What changes.
```

`make decisions` lists the new decisions with ID, date, status and title. The script fails with a clear message when a field is missing.

Do not edit the old group files or the old table for a new decision. Two cards with decisions in different files merge with no conflict.

## Old decisions

The decisions in the group files are the old decisions. Their IDs and the table do not change.

## Groups

| Group | File | Prefix |
|---|---|---|
| Product and workflow | [product.md](product.md) | `P` |
| Agents and MCP | [agents-mcp.md](agents-mcp.md) | `M` |
| Architecture and data | [architecture.md](architecture.md) | `A` |
| GUI | [gui.md](gui.md) | `G` |
| Toolchain and build | [toolchain.md](toolchain.md) | `T` |

## Index

| ID | Date | Status | Decision |
|---|---|---|---|
| P-01 | 2026-12-19 | Accepted | Kanban for humans and agents, like kanzo, with a native GPUI GUI. |
| P-02 | 2026-12-19 | Changed | macOS only in v1. Replaced by G-95. |
| P-03 | 2026-12-19 | Accepted | Seven fixed columns, with `awaiting_human`. |
| P-04 | 2026-12-19 | Accepted | After the human answers, the task goes back to `doing` with the same agent. |
| P-05 | 2026-12-19 | Accepted | `agents_can_finish` per project, default `false`. |
| P-06 | 2026-12-19 | Accepted | Agents create tasks only in `backlog` or `todo`. |
| P-07 | 2026-12-19 | Accepted | v1 scope: task core, dependencies, search, CLI. |
| P-08 | 2026-12-19 | Accepted | Share mode not in v1. The architecture is ready for it. |
| P-09 | 2026-12-19 | Accepted | License MIT OR Apache-2.0. |
| P-10 | 2026-12-19 | Accepted | Delete a task in the task panel (two clicks). |
| P-11 | 2026-12-19 | Accepted | GUI: name first and required, key suggested as a slug of the name. |
| P-12 | 2026-12-19 | Accepted | Rename a project: name only, key stable; GUI and CLI, not MCP. |
| P-13 | 2026-12-19 | Accepted | Archive and delete a project; archived projects are hidden; delete needs no tasks or `--force`. |
| P-14 | 2026-12-19 | Accepted | Pause a project: `projects.paused`; `next_task` gives no task; only a human pauses; GUI button, palette and sidebar mark. |
| P-15 | 2026-12-19 | Accepted | Lease of the claim: `tasks.lease_at`, 2 h, renews on owner writes and `heartbeat`; expired lease only warns. |
| P-16 | 2026-12-19 | Accepted | Work log of a task: `work_log` table, append-only lines, MCP `log`, CLI `kartaro log`, GUI Log section, `get_task` Log block. |
| P-17 | 2026-12-19 | Accepted | WIP limit for `doing`: `projects.wip_limit`, `next_task` stops at the limit, amber `doing` header, Settings number. |
| P-18 | 2026-12-19 | Accepted | Filter ranges `a..b` on `created`, `updated`, `id`, `priority`, `comments`; inclusive ends; open sides accepted; operator plus range is an error. |
| P-19 | 2026-12-19 | Accepted | Attachments per task, any file type up to 10 MB, copies in `files/`, MCP `attachments` add and `delete_attachment`, GUI paste/drop adds and inserts Markdown, thumbnails in the dialog. |
| P-20 | 2026-12-20 | Accepted | `update_task` rejects a `waits_on` list that makes a cycle. Error `<id> already waits on <id>`. |
| P-21 | 2026-12-20 | Accepted | Title and description ≤ 16 KiB, each tag ≤ 64 bytes, at most 500 steps. |
| P-22 | 2026-12-20 | Accepted | Rule 6 uses the `waits_on` list of the same write: an agent cannot move a task to `doing` in a call that adds an open dependency. |
| P-23 | 2026-12-21 | Accepted | A date in `created:` and `updated:` is a whole day: `=` and `<=` include the day, `>` starts at the next day. |
| P-24 | 2026-12-21 | Accepted | `kartaro list -p all` lists the project `all` when it exists, else all active projects. |
| P-25 | 2026-12-21 | Accepted | Code review of a task in Kartaro: code rounds, diff in the dialog, line notes; "Request changes" needs a comment or a note. |
| P-26 | 2026-12-21 | Accepted | `README.md` is the showcase of the project: features, screenshots dark and light, static badges; no decision IDs. |
| P-27 | 2026-12-21 | Accepted | `docs/guide.md` is the user guide: the main flows step by step; the reference docs stay the source of the details. |
| P-28 | 2026-12-21 | Accepted | The reference docs keep the decision IDs; the review closes only the gaps with the code. |
| P-29 | 2026-12-21 | Accepted | A check command per project blocks an agent move to review when it fails. |
| P-30 | 2026-12-21 | Accepted | Subtasks with one level; the parent waits on them; delete of the parent deletes them. |
| P-31 | 2026-12-21 | Accepted | The status `closed` is now `archived`; migration 24; `config.toml` keeps an alias. |
| P-32 | 2026-12-21 | Accepted | Workflow: a card that moves starts an agent; three rules for each project; `kartaro work`. |
| P-33 | 2026-12-21 | Changed | A git worktree and a branch for each card, as an option of the workflow. |
| P-34 | 2026-12-22 | Accepted | Merge of the branch of a card when the human approves it. |
| P-35 | 2026-12-22 | Accepted | Plan with an agent, with a draft that the human approves. |
| P-36 | 2026-12-22 | Accepted | The changes of the human in the draft of a plan stay and go to the agent. |
| P-37 | 2026-12-22 | Accepted | Each card of a plan shows the goal and the decisions of the plan. |
| P-38 | 2026-12-22 | Accepted | Each project has a tab "Plans" with the progress of each plan. |
| P-39 | 2026-12-22 | Accepted | An agent that stopped can continue its conversation. |
| P-40 | 2026-12-22 | Accepted | The card, the plan and "Agents" show the time, the tokens and the cost of the agents. |
| P-41 | 2026-12-22 | Accepted | The tag, the priority or the card itself selects the agent and the model. |
| P-42 | 2026-12-22 | Accepted | The check command runs on the merged code before a merge. |
| P-43 | 2026-12-22 | Accepted | Each project has a memory. Agents suggest notes and the human accepts them. |
| P-44 | 2026-12-22 | Accepted | Default agent, and a profile, a model and an effort for each CLI. |
| P-45 | 2026-12-22 | Accepted | Continue the conversation of "Run agent" on a task. |
| P-46 | 2026-12-22 | Accepted | Cursor CLI (`cursor-agent`) in "Run agent", "Connect", the workflow and the plans. |
| P-47 | 2026-12-22 | Accepted | Schedules of a project: a card or an agent at set times. |
| P-48 | 2026-12-22 | Accepted | An interval counts from a start that the human selects. |
| P-49 | 2026-12-22 | Accepted | The human wins an edit conflict; ignored files go with the worktree; backlog to `doing` on request. |
| P-50 | 2026-12-22 | Accepted | Kill a cancelled agent after 10 s; delete the stash entries of merge checks after 7 days. Both are settings. |
| P-51 | 2026-12-22 | Accepted | A headless run keeps its slot until its process ends. |
| P-52 | 2026-12-22 | Accepted | The costs of a project, with "Run agent" and the schedules. |
| P-53 | 2026-12-22 | Accepted | Cleanup of old content by the human, and a warning above a size limit. |
| P-54 | 2026-12-22 | Accepted | Search: `OR` between two terms, ages, `cost:` and `run:`. |
| P-55 | 2026-12-22 | Accepted | Budget of a card and of a day; no new agent starts at the limit. |
| P-56 | 2026-12-22 | Accepted | A run waits for the usage limit of its CLI and continues after the reset. |
| P-57 | 2026-12-22 | Accepted | Warning for a quiet agent, and a time limit that is off by default. The default changed in P-62. |
| P-58 | 2026-12-22 | Accepted | Changes since the last code round, and line notes that can be resolved. |
| P-59 | 2026-12-22 | Accepted | Warning of conflicts between the cards with worktrees. |
| P-60 | 2026-12-22 | Accepted | Usage limits, tokens and "Continue" for the other CLIs. |
| P-61 | 2026-12-22 | Accepted | Option: the changes after a review go to the conversation of the author. |
| P-62 | 2026-12-22 | Accepted | The time limit of a headless agent is 120 minutes by default. Changes P-57. |
| P-63 | 2026-12-22 | Accepted | The changes have no agent of their own when they continue the conversation. |
| P-64 | 2026-12-23 | Accepted | A setup command prepares each new worktree. A failure stops the run. |
| P-65 | 2026-12-23 | Accepted | The reviewer sees the notes of other reviews and suggests notes for the memory. A line note can go to the memory. |
| P-66 | 2026-12-23 | Accepted | The quality of each agent and model, from the approved cards. |
| P-67 | 2026-12-23 | Accepted | Merge queue: the approved cards merge one after the other. |
| P-68 | 2026-12-23 | Accepted | "While you were away": a digest after 30 minutes with no use. |
| P-69 | 2026-12-23 | Accepted | The instructions of the project go in the prompts with the field `{project_instructions}`. Max 8 KiB. |
| P-70 | 2026-12-23 | Accepted | The board shows the card that the workflow starts next. An obstacle of the card itself holds it; a limit that the project shares does not. |
| P-71 | 2026-12-23 | Accepted | The human sends a card in `review`, `todo` or `doing` again to an agent: a new run in `queued`, with no change of the status. |
| P-72 | 2026-12-23 | Accepted | One agent can do all the cards of a plan, one at a time, in one conversation. |
| P-73 | 2026-12-23 | Accepted | With worktrees, a plan with one agent has one branch and one merge. |
| P-74 | 2026-12-23 | Accepted | The default agent is the first installed CLI, and the menus show only the installed CLIs. |
| P-75 | 2026-12-23 | Accepted | One click for the recommended workflow, and one for the headless permissions of Claude Code. |
| P-76 | 2026-12-23 | Accepted | The approval of a plan closes its terminals, and the use of the planner enters the cost of the plan. |
| P-77 | 2026-12-23 | Changed | A human can revert the last merge of a card in `done`; Kartaro adds a revert commit, renames the old branch and moves the card to `backlog`. |
| P-78 | 2026-12-23 | Accepted | Command Code (`commandcode`) in "Run agent", "Connect", the workflow and the plans. |
| P-79 | 2026-12-23 | Accepted | "Skip permissions": one checkbox for each agent, for the terminal and headless, off by default. |
| P-80 | 2026-12-23 | Accepted | Conversations with the agents through ACP: a default for each agent, a mode for each stage, the terminal stays the default. |
| P-81 | 2026-12-23 | Accepted | Settings shows the npm command of a missing ACP adapter, with "Copy command" and "Install". |
| P-82 | 2026-12-23 | Accepted | The human can archive an approved plan with all its cards. Unarchive brings back only the plan. |
| P-83 | 2026-12-23 | Accepted | The agent of a conversation can ask the human with options. "Skip permissions" never answers. Claude Code sends a summary of its thoughts. |
| P-84 | 2026-12-23 | Accepted | The autonomy of a project: off, assisted or automatic. In an automatic project, the approval of the reviewer merges the card. |
| P-85 | 2026-12-23 | Accepted | A plan can wait for other plans. Its cards start after those plans finish and their code is merged. |
| P-86 | 2026-12-23 | Accepted | Copilot CLI (`copilot`) and Junie (`junie`) in "Run agent", "Connect", the workflow, the plans and the conversations. |
| P-87 | 2026-12-23 | Changed | A card whose merge also has other cards of its plan cannot revert. |
| P-88 | 2026-12-23 | Accepted | ACP is on by default. An agent with no ACP program, or with a profile, opens in a terminal. |
| P-89 | 2026-12-24 | Accepted | Conversations with an agent in a project, with no card. |
| P-90 | 2026-12-24 | Accepted | GitHub and GitLab, also on the server of a company, through `gh` and `glab`. Kartaro saves no token. |
| P-91 | 2026-12-24 | Accepted | The human imports issues as cards in Backlog. No synchronization. |
| P-92 | 2026-12-24 | Accepted | A project can merge with a pull request or a merge request. Only the human pushes. |
| P-93 | 2026-12-24 | Accepted | Kartaro follows the request. The project selects if a problem goes to the agent by itself. |
| P-94 | 2026-12-24 | Accepted | A human can revert all the merges of a plan with one agent, with one commit. All its cards go to `backlog`. |
| P-95 | 2026-12-24 | Accepted | A reserve agent does the work of an agent that is at its usage limit. |
| P-96 | 2026-12-24 | Accepted | A delete stops the agent of the card. |
| P-97 | 2026-12-24 | Accepted | A stopped agent keeps its slot until it ends. |
| P-98 | 2026-12-24 | Accepted | Only the owner and the reviewer add a subtask to a card. |
| P-99 | 2026-12-24 | Accepted | An answered run keeps its slot in a shared folder. |
| P-100 | 2026-12-24 | Accepted | A new card does not start on the old work of another card. |
| P-101 | 2026-12-25 | Accepted | A stopped agent of a schedule keeps its slot until it ends. |
| P-102 | 2026-12-25 | Accepted | A merge on the server without the last local commits tells it. |
| P-103 | 2026-12-25 | Accepted | The merge of the request of a plan closes its cards "Fix …". |
| P-104 | 2026-12-25 | Accepted | The workflow waits for the open terminal of the author. |
| P-105 | 2026-12-25 | Accepted | The agent of a conversation can start a plan. The changes go to the conversation. |
| P-106 | 2026-12-25 | Accepted | Kartaro can make the first commit of a folder, only after a click of the user. |
| P-107 | 2026-12-25 | Accepted | A conversation shows why its process failed. The board starts only its own program. |
| P-108 | 2026-12-25 | Accepted | Alerts that go out of the computer can use a command of the user; off by default. No templates. |
| P-109 | 2026-12-25 | Accepted | The queue of the external alerts is in SQLite and records no event. |
| P-110 | 2026-12-25 | Accepted | A process apart sends the external alerts, with a claim in the database. |
| P-111 | 2026-12-25 | Accepted | The newest conversation is first, and the context of the project is on by default. |
| P-112 | 2026-12-25 | Accepted | A conversation of a project has unread answers. |
| P-113 | 2026-12-25 | Accepted | The human can pin a conversation of a project. |
| P-114 | 2026-12-25 | Accepted | An idle conversation of a project closes after 1 hour. |
| P-115 | 2026-12-26 | Accepted | The file of events of an ACP conversation has the model and the effort in use. |
| P-116 | 2026-12-26 | Accepted | The secrets of the integrations are in a private file of the data folder, not in the keyring. |
| P-117 | 2026-12-26 | Accepted | The core sends HTTP with `ureq` and `rustls`; no `curl`. |
| P-118 | 2026-12-26 | Accepted | Each destination of an alert has its own delivery, attempts and result. |
| P-119 | 2026-12-26 | Accepted | Telegram connects a chat with a link and a random code, and sends in HTML. |
| P-120 | 2026-12-26 | Accepted | Slack sends the same blocks through a webhook or a bot, with no automatic mention. |
| P-121 | 2026-12-26 | Accepted | ntfy gets a JSON message; only a review and a ready plan have the default priority. |
| M-01 | 2026-12-19 | Accepted | MCP over stdio, from the same binary. |
| M-02 | 2026-12-19 | Accepted | Atomic claim with no expiry. |
| M-03 | 2026-12-19 | Accepted | `wait_for_decision` blocks, with a timeout up to 300 s. |
| M-04 | 2026-12-19 | Accepted | Compact text replies, not JSON. Changed by M-29. |
| M-05 | 2026-12-19 | Accepted | Project from the git remote of the agent directory. |
| M-06 | 2026-12-19 | Accepted | Agent name from MCP `clientInfo.name`. |
| M-07 | 2026-12-19 | Accepted | Structured questions (1–4, options, multi-select, other); `ask_human` blocks with a timeout. |
| M-08 | 2026-12-19 | Accepted | `is:mine` and `owner:me` in MCP `list_tasks`. |
| M-09 | 2026-12-19 | Accepted | `next_task` takes an optional query; a bad query is an error. |
| M-10 | 2026-12-19 | Accepted | MCP `update_comment` and `delete_comment`; comment IDs and `(edited)` in `get_task`. Changed by M-30. |
| M-11 | 2026-12-19 | Accepted | MCP `wait_for_tasks`: waits for status changes of other tasks; no owner rule; `doing→review` or `timeout`. |
| M-12 | 2026-12-19 | Accepted | MCP `focus`: socket request and reply; returns the open task dialog reference or `no card open`. |
| M-13 | 2026-12-20 | Accepted | MCP: `timeout_s` 0 waits with no limit in `ask_human`, `wait_for_decision` and `wait_for_tasks`. |
| M-14 | 2026-12-20 | Accepted | MCP: `get_task` shows the value of each answer; `wait_for_decision` reads an answer again. |
| M-15 | 2026-12-20 | Accepted | The core validates the name of each agent: 1 to 64 bytes of letters, digits, `.`, `_`, `-`; `human` is reserved. |
| M-16 | 2026-12-20 | Accepted | `ask_human` and `wait_for_decision` end with no answer when the task leaves `awaiting_human`. |
| M-17 | 2026-12-20 | Accepted | `list_tasks` has the argument `limit`, 200 by default; the last line gives the count of the cut. |
| M-18 | 2026-12-20 | Accepted | `update_task` reads the attachment files before it takes the lock of the service. |
| M-19 | 2026-12-21 | Accepted | `wait_for_decision` ends at once with no answer when the task is in `awaiting_human` with no question comment. |
| M-20 | 2026-12-21 | Accepted | The owner agent can move a task out of `awaiting_human` with `update_task`. |
| M-21 | 2026-12-21 | Accepted | The agent sends the code of a task to review (`update_task` with `code`, `kartaro code`); a move to review needs a round. |
| M-22 | 2026-12-21 | Accepted | The snapshot of a code round copies the images to `files/`: one version, 5 MB per image, 20 MB per round. |
| M-23 | 2026-12-21 | Accepted | `review_task` gives the verdict of the reviewer agent. |
| M-24 | 2026-12-22 | Accepted | `propose_plan` sends the draft of a plan. |
| M-25 | 2026-12-22 | Accepted | `get_plan` gives the review of the human; `was` in `propose_plan`. |
| M-26 | 2026-12-22 | Accepted | The default prompts say what the next reader needs. |
| M-27 | 2026-12-22 | Accepted | The first task of a connection has the memory of the project. |
| M-28 | 2026-12-22 | Accepted | Stricter MCP input payloads: `id` in `heartbeat`/`log`, `deny_unknown_fields`, enums and schema limits. |
| M-29 | 2026-12-22 | Accepted | Structured content with an output schema, together with the compact text. |
| M-30 | 2026-12-22 | Accepted | 16 tools (no `heartbeat`, comment or attachment edits) and small tool schemas. |
| M-31 | 2026-12-22 | Accepted | Shorter default prompts with the same rules. |
| M-32 | 2026-12-23 | Accepted | `get_task` gives the reviewer the review notes of the other cards. |
| M-33 | 2026-12-23 | Accepted | The default review prompt says what `changes` does (exception to M-31). |
| M-34 | 2026-12-23 | Accepted | The default prompts of the author end with the move to `review` (exception to M-31). |
| M-35 | 2026-12-23 | Accepted | The description of `get_task` and its `id` parameter name the argument. Changed by M-38. |
| M-36 | 2026-12-23 | Accepted | `ask_in_chat` and `wait_for_chat_answer` show only in the MCP server of a conversation. |
| M-37 | 2026-12-24 | Accepted | The default prompts show the call of `get_task` and the moves of the card with the settings of the project (exception to M-31). |
| M-38 | 2026-12-24 | Accepted | `task` is an alias of `id` in the MCP tools of a card. |
| M-39 | 2026-12-24 | Accepted | The number of a question in a conversation is optional. |
| M-40 | 2026-12-25 | Accepted | `start_plan` opens a plan in a conversation of a project. Each operation has one tool. |
| M-41 | 2026-12-25 | Accepted | The MCP server of an agent in the sandbox runs outside it, on a socket. |
| M-42 | 2026-12-25 | Accepted | The agent in a sandbox uses only its project. |
| M-43 | 2026-12-25 | Accepted | The sandbox hides the data folder. |
| M-44 | 2026-12-26 | Accepted | A member of a team has one tool for its memory, `my_memory`. |
| M-45 | 2026-12-29 | Accepted | Each code round has all the commits of the task. The MCP instructions say this. |
| A-01 | 2026-12-19 | Accepted | One binary. No server process. |
| A-02 | 2026-12-19 | Accepted | One global SQLite file in WAL mode. |
| A-03 | 2026-12-19 | Accepted | All rules in `Service`. Each write records an event. |
| A-04 | 2026-12-19 | Changed (A-24) | Change detection with `PRAGMA data_version`. |
| A-05 | 2026-12-19 | Changed | Migrations with `user_version`, not `rusqlite_migration`. |
| A-06 | 2026-12-19 | Accepted | `config.toml` holds the GUI theme. |
| A-07 | 2026-12-19 | Accepted | `list_tasks` sorts in Rust, not in SQLite. |
| A-08 | 2026-12-19 | Accepted | `tasks.status_at` gives the time in the current column. |
| A-09 | 2026-12-19 | Accepted | Search qualifiers: `title:`, `description:`, `comment:`, `id:`, `comments:`, `has:tags`, `has:description`, `no:`. |
| A-10 | 2026-12-19 | Accepted | CLI commands `list`, `move`, `comment`, `done`. |
| A-11 | 2026-12-19 | Accepted | CLI `watch`: one event per line, `--json`, `-p`, `--kind`, `--task`. |
| A-12 | 2026-12-19 | Accepted | `sort:` orders search results; the board keeps the position order. |
| A-13 | 2026-12-19 | Accepted | Edit and delete `note` comments; `edited_at`; events `comment.updated` and `comment.deleted`. |
| A-14 | 2026-12-19 | Accepted | Task change history in `task_changes` from `update_task`; `get_task` shows 5, the dialog shows all. |
| A-15 | 2026-12-19 | Accepted | Task steps as a JSON list; replace as a whole; `get_task` shows a steps block; card shows count. |
| A-16 | 2026-12-19 | Accepted | CLI orders to the GUI by Unix socket (`$KARTARO_HOME/gui.sock`, `open <id>`); start the GUI when closed. |
| A-17 | 2026-12-19 | Accepted | Shared agent connect module (`crates/core/src/connect.rs`); the GUI reads the login shell `PATH` one time at start. |
| A-18 | 2026-12-20 | Accepted | Review fixes in core, search, MCP and CLI: case-insensitive keys, validation, event `project_key`, watch fixes and atomic linked project. |
| A-19 | 2026-12-20 | Accepted | `attachments.file` holds only the file name (migration 19); the path is `files/` next to the database. |
| A-20 | 2026-12-20 | Accepted | `kartaro add` prints `task_line`, the same line as `list`, `move`, `comment` and `done`. |
| A-21 | 2026-12-21 | Accepted | A linked repo keeps its local folder (`project_repos.path`). |
| A-22 | 2026-12-21 | Accepted | Daily backup of the database, 7 copies; `kartaro restore`. |
| A-23 | 2026-12-22 | Accepted | `jiff` for the local time; own parser for cron. |
| A-24 | 2026-12-22 | Accepted | Wait for a change with inotify, no timer while idle. |
| A-25 | 2026-12-22 | Accepted | `kartaro doctor` checks the setup and changes nothing. |
| A-26 | 2026-12-22 | Accepted | Review fixes in core: restore with the last IDs, safe write of the agent configs, the last merge decides the branch, cleanup with an open parent. |
| A-27 | 2026-12-22 | Accepted | The code for one operating system is only in the `platform` modules of core and GUI; `make platform-check` checks it. |
| A-28 | 2026-12-22 | Accepted | Windows: the user selects Git Bash or PowerShell 7, a stop is immediate, the GUI socket stays a Unix socket. |
| A-29 | 2026-12-22 | Accepted | The service log is a text file with levels, without the text of the cards. |
| A-30 | 2026-12-22 | Accepted | An error of one part of the dispatcher does not stop the other parts. |
| A-31 | 2026-12-22 | Accepted | The large source files are in smaller modules. |
| A-32 | 2026-12-24 | Accepted | Kartaro protects the files of the user from the git config and from its own processes. |
| A-33 | 2026-12-25 | Accepted | Only the user can open the data folder. |
| A-34 | 2026-12-25 | Accepted | A copy of the database before the migrations of an update, 3 copies. |
| A-35 | 2026-12-25 | Accepted | Sandbox on Linux: policy in core, `kartaro sandbox-exec` with `bwrap`, missing git files are made. |
| A-36 | 2026-12-25 | Accepted | The sandbox keeps the terminal session (no `--new-session`). |
| A-37 | 2026-12-25 | Accepted | Sandbox on macOS: an SBPL profile with `sandbox-exec`; the Keychain stays open. |
| A-38 | 2026-12-25 | Accepted | The sandbox choice of a project is JSON in `projects.sandbox`; only a human changes it. |
| A-39 | 2026-12-25 | Accepted | `Service::sandbox_policy` gives the sandbox of each start; only the command of the agent is in it. |
| A-40 | 2026-12-25 | Accepted | The Linux sandbox ignores HUP, INT and TERM in `bwrap`, so a stop reaches the agent. |
| A-41 | 2026-12-25 | Accepted | The check and the setup run in the sandbox of the project. |
| A-42 | 2026-12-25 | Accepted | The sandbox closes the services of the system, and the CLIs of the keyring keep the session D-Bus. |
| A-43 | 2026-12-25 | Accepted | A hostile agent proves the sandbox, and CI cannot skip it. |
| A-44 | 2026-12-27 | Accepted | The human can block programs in the sandbox. |
| A-45 | 2026-12-28 | Accepted | On macOS, Codex uses its own sandbox. |
| A-46 | 2026-12-28 | Accepted | The log of the run and the Docker contexts in the sandbox. |
| A-47 | 2026-12-28 | Accepted | `kartaro mcp` finds its socket with no variable on macOS. |
| G-01 | 2026-12-19 | Accepted | GPUI 0.3.0 and gpui-component 1.0.0. |
| G-02 | 2026-12-19 | Accepted | Keyboard first, command palette, drag and drop. |
| G-03 | 2026-12-19 | Accepted | macOS notifications for `awaiting_human` and `review`. |
| G-04 | 2026-12-19 | Accepted | Sidebar with projects and "Waiting for me". |
| G-05 | 2026-12-19 | Changed | Watcher on the GPUI foreground executor, not a thread. |
| G-06 | 2026-12-19 | Changed | `app.rs` for state and actions, views in `app/*.rs`. |
| G-07 | 2026-12-19 | Accepted | Markdown in the description (Edit/Preview) and in comments; links open in the browser. |
| G-08 | 2026-12-19 | Accepted | All work with the mouse: buttons and fields for each action. |
| G-09 | 2026-12-19 | Accepted | Linear style. Light, Dark and System themes. Status and priority colors. |
| G-10 | 2026-12-19 | Accepted | Integrated title bar. |
| G-11 | 2026-12-19 | Accepted | Lucide icons from `gpui-kit-assets`. |
| G-12 | 2026-12-19 | Accepted | Errors as toasts that close after 6 s. |
| G-13 | 2026-12-19 | Accepted | Settings and New project as modal dialogs. |
| G-14 | 2026-12-19 | Accepted | Board always visible. Task and New card as dialogs, one dialog at a time. |
| G-15 | 2026-12-19 | Changed | Menu bar item with the count and a menu, Dock badge, close button hides the board window. |
| G-16 | 2026-12-19 | Accepted | The statuses that wait for the user are in `[gui] waiting_statuses`. |
| G-17 | 2026-12-19 | Accepted | Small answer window from the menu bar item. |
| G-18 | 2026-12-19 | Changed (A-24) | The GUI checks `data_version` every 50 ms. |
| G-19 | 2026-12-19 | Accepted | The menu bar reads 20 cards and a count. |
| G-20 | 2026-12-19 | Accepted | The task dialog shows "Blocks". The dependency IDs are links. |
| G-21 | 2026-12-19 | Accepted | Reorder projects by drag in the sidebar and with palette commands. |
| G-22 | 2026-12-19 | Accepted | Keyboard shortcuts dialog with `?` and `cmd-/`. |
| G-23 | 2026-12-19 | Accepted | "My tasks" view with `[gui] my_tasks_query`, key `u` and Settings field. |
| G-24 | 2026-12-19 | Accepted | Undo stack with `cmd-z` for moves and field edits; no undo when an agent changed the card since. |
| G-25 | 2026-12-19 | Accepted | Batch selection (cmd-click, Shift-click, `x`) with Move to, Tag, Priority, Delete and group drag. |
| G-26 | 2026-12-19 | Accepted | Notification click does not open the task: `UNUserNotificationCenter` needs an app bundle. |
| G-27 | 2026-12-19 | Accepted | Task references `key#number` in the description and comments are links (G-27). |
| G-28 | 2026-12-19 | Accepted | Quick add window and global shortcut `[gui] quick_add_shortcut`; new cards go to `backlog`. |
| G-29 | 2026-12-19 | Accepted | Swimlanes in each column: group by Priority, Owner or Tag from the header menu; not saved. |
| G-30 | 2026-12-19 | Accepted | Hide and order columns per project in `[gui.columns]`; a hidden column is a thin strip; click to show it. |
| G-31 | 2026-12-19 | Accepted | Approve (done) and Request changes (todo + comment focus) in review, in the dialog and on the card. |
| G-32 | 2026-12-19 | Accepted | Agent name chip with a fixed color from `theme::agent_color`; `human` keeps the `User` icon in accent. |
| G-33 | 2026-12-19 | Accepted | Click a card tag or priority to add or remove `tag:x` / `priority:P<n>` in the filter box. |
| G-34 | 2026-12-19 | Accepted | An empty column is 120 px wide and expands to 250 px while a card is dragged over it. |
| G-35 | 2026-12-19 | Accepted | Autocomplete list under the filter box for `tag:`, `owner:`, `project:`, `status:`, `priority:`, `is:`, `has:`, `no:`, `sort:`. |
| G-36 | 2026-12-19 | Accepted | Filter term chips under the header, `N de M cards` count next to the box, and `No card matches the filter` + `Clear filter` empty state. |
| G-37 | 2026-12-19 | Accepted | Ask "Discard changes?" before a dialog or `j`/`k` drops edited fields. |
| G-38 | 2026-12-19 | Accepted | "…" menu in the task dialog: copy the reference or the task as Markdown (title, fields, description, comments). |
| G-39 | 2026-12-19 | Accepted | `[gui]` window bounds and `last_view` saved at quit and restored at start when the bounds cross a display. |
| G-40 | 2026-12-19 | Accepted | Settings → Agents: shared connect module, config-file state, Connect or Copy command. |
| G-41 | 2026-12-19 | Accepted | Tooltips on icons, age, `+`, `⌘K`, tag and priority chips, and a cut card title. |
| G-42 | 2026-12-19 | Accepted | Off-by-default system sounds (Pop question, Glass review, Blow lease) and 1.5 s confetti when review empties. |
| G-43 | 2026-12-19 | Accepted | Unread accent dot on cards with agent changes or comments; `seen_at` and `mark_seen` clear it on open. |
| G-44 | 2026-12-19 | Accepted | Activity bell in the header: last 100 agent changes and comments, All/Needs action filter, unread count with `activity_seen_at`. |
| G-45 | 2026-12-19 | Accepted | Empty state with three steps: create a project, link a repository (text path), connect an agent (Settings → Agents first). |
| G-46 | 2026-12-19 | Accepted | Prompt per agent in `[agent_prompts]`; Settings → Agents fields; "…" → "Send to agent" copies the prompt with `{ref}` replaced. |
| G-48 | 2026-12-19 | Accepted | Floating card window (320×400 `PopUp`): title, status, owner, age, last 20 comments and log lines; one window; menu and palette entry. |
| G-50 | 2026-12-19 | Accepted | Done and Closed collapsed to a 48 px strip in all projects and views; click opens, header click closes; drag expands; session only. |
| G-51 | 2026-12-20 | Accepted | Review fixes in the GUI: real menu bar count, drag anchor, normalized Undo, dialog sequence and tag cleanup. |
| G-52 | 2026-12-20 | Accepted | `[gui] celebrations` is on by default; Settings → Appearance has a switch that turns the confetti off. |
| G-53 | 2026-12-20 | Accepted | Collapsed Done and Closed strips show a status icon, vertical letters and a count pill, with a status tint. |
| G-54 | 2026-12-20 | Accepted | A click outside the activity panel closes it. |
| G-55 | 2026-12-20 | Accepted | The task dialog title has 28 px of right padding, so "…" clears the "×". |
| G-56 | 2026-12-20 | Accepted | Selected theme and waiting status buttons are `primary` (accent, white text); unselected are `outline`. |
| G-57 | 2026-12-20 | Accepted | The Quick add shortcut is a record field with key caps; Esc cancels, Backspace clears. |
| G-58 | 2026-12-20 | Accepted | Right click on Done sends its cards to Closed; right click on Closed deletes its cards; both ask for a confirmation. |
| G-59 | 2026-12-20 | Accepted | `projects.icon` from a fixed set of 12; Settings picker; icon in the sidebar square and the header. |
| G-60 | 2026-12-20 | Accepted | The Dock icon is the embedded `assets/icon.png`, set with `NSApplication::setApplicationIconImage`. |
| G-61 | 2026-12-20 | Accepted | The menu bar item uses the template `assets/menubar.png` (kanban bars), not the SF Symbol `checklist`. |
| G-62 | 2026-12-20 | Accepted | Right click on a project: rename dialog, icon submenu, color submenu; `projects.color` from 8 colors. |
| G-63 | 2026-12-20 | Accepted | Right click on a card opens the items of the task dialog "…" menu. |
| G-64 | 2026-12-20 | Accepted | "Waiting for me" is a feed of the open questions of the agents; the sidebar count is the number of open questions. |
| G-65 | 2026-12-20 | Accepted | A second `kartaro` process sends `show` to the socket and quits; the first GUI comes to the front. |
| G-66 | 2026-12-20 | Accepted | After a write, the GUI changes only the cards of the tasks in the events when the view is one project with no filter. |
| G-67 | 2026-12-20 | Accepted | A render runs no SQL: the reload reads the agent names, Settings reads its lists when it opens and at each reload, the menu bar item builds again only on a change. |
| G-68 | 2026-12-21 | Accepted | A toast that is not an error has an information icon (`notice`). "Release" has the icon `CornerUpLeft`. |
| G-69 | 2026-12-21 | Accepted | The celebration counts the cards in Review with `count_tasks`; the search box does not filter the count. |
| G-70 | 2026-12-21 | Accepted | With a grouping, a column is a GPUI `list` of lane headers and cards; only the rows in view render. |
| G-71 | 2026-12-20 | Accepted | Text in the log box or in a comment in edit is an unsaved change of the task dialog (G-37). |
| G-72 | 2026-12-20 | Accepted | The Tag action of the selection bar calls `Service::toggle_tag`: one transaction for each card. |
| G-73 | 2026-12-20 | Accepted | "Delete project" is disabled when the project has tasks; the tooltip gives the count. |
| G-74 | 2026-12-21 | Accepted | A screenshot process does not send `show` to an open GUI. |
| G-75 | 2026-12-21 | Accepted | The menu bar item shows one counter for each status of `waiting_statuses` that has cards. `[gui] menubar_format` gives the text: `code`, `name` or `number`. |
| G-76 | 2026-12-21 | Accepted | A board keeps at least one visible column. |
| G-77 | 2026-12-21 | Accepted | One GUI for each data folder: a lock on `$KARTARO_HOME/gui.lock`. |
| G-78 | 2026-12-21 | Accepted | Visual refresh: layers, status icons, priority bars, tag colors, avatars. |
| G-79 | 2026-12-21 | Accepted | An empty column is as wide as its header. |
| G-80 | 2026-12-21 | Accepted | The task dialog shows the code of the task: rounds, commits, files, diff. |
| G-81 | 2026-12-21 | Accepted | Line notes save at once; the GUI does not write the work log. |
| G-82 | 2026-12-21 | Accepted | A line note can be on many lines. |
| G-83 | 2026-12-21 | Accepted | An image file of a round shows a thumbnail in the file list and a large view in the place of the diff. |
| G-84 | 2026-12-21 | Accepted | Activity is one timeline: the changes, the comments and the log lines, oldest first. |
| G-85 | 2026-12-21 | Accepted | Saved filters: one list `[[gui.views]]` for the sidebar views and the filter menu. |
| G-86 | 2026-12-21 | Accepted | Run agent from the board: in a terminal or headless, editable commands, the agent claims the task. |
| G-87 | 2026-12-21 | Accepted | Terminals in the Kartaro window: sidebar section, Run agent in Kartaro, confirmation at quit. |
| G-88 | 2026-12-21 | Accepted | The state of a terminal in the sidebar: task status, bell, working or idle after 5 s; bells count in Waiting for me and the badge. |
| G-89 | 2026-12-21 | Accepted | Pi, OpenCode and one custom agent in Run agent; OpenCode in Connect (JSON config). |
| G-90 | 2026-12-21 | Accepted | Agent terminals in tabs of the task dialog, next to the code; same session as the sidebar. |
| G-91 | 2026-12-21 | Accepted | "Run agent" for a project (no prompt, no headless); the project mark on agent terminals. |
| G-92 | 2026-12-21 | Accepted | Archived column: the last 10 cards, a search, "Archive N cards" and "Delete all archived cards". |
| G-93 | 2026-12-21 | Accepted | Organize many projects: pins, groups, sidebar search, full delete with the typed key. |
| G-94 | 2026-12-21 | Accepted | Settings with pages; notifications, Dock badge, menu bar counters and terminal settings. |
| G-95 | 2026-12-21 | Accepted | Kartaro runs on Linux (Wayland and X11). |
| G-96 | 2026-12-21 | Accepted | Link a repository folder in the New project dialog. |
| G-97 | 2026-12-21 | Accepted | "Remove" button for the custom agent. |
| G-98 | 2026-12-21 | Accepted | Zoom of the interface, 80% to 200%. |
| G-99 | 2026-12-21 | Accepted | Pi in Connect. |
| G-100 | 2026-12-21 | Accepted | Button for a test notification. |
| G-101 | 2026-12-21 | Accepted | Tray icon on Linux (StatusNotifierItem, `ksni`). |
| G-102 | 2026-12-21 | Accepted | Settings dialog of a project from the sidebar menu. |
| G-103 | 2026-12-21 | Accepted | The workflow in the board: settings page, card marks, runs in the task dialog. |
| G-104 | 2026-12-21 | Accepted | Checkbox to hide an agent in the menus and the commands. |
| G-105 | 2026-12-21 | Changed | The page Workflow is a diagram of the columns and the stages. |
| G-106 | 2026-12-21 | Accepted | The diagram shows each agent in the column that starts it. |
| G-107 | 2026-12-22 | Accepted | `app.rs` in smaller files. |
| G-108 | 2026-12-22 | Accepted | Merge dialog. |
| G-109 | 2026-12-22 | Accepted | Progress on the card in Doing. |
| G-110 | 2026-12-22 | Accepted | Agents view. |
| G-111 | 2026-12-22 | Accepted | Draft of a plan. |
| G-112 | 2026-12-22 | Accepted | The user can change the default prompts. |
| G-113 | 2026-12-22 | Accepted | Page of a plan with stages, in place of the dialog of G-111. |
| G-114 | 2026-12-22 | Accepted | Antigravity CLI (`agy`) in "Run agent" and "Connect". |
| G-115 | 2026-12-22 | Accepted | Minimize and maximize on Linux, also when the desktop hides them. |
| G-116 | 2026-12-22 | Accepted | "Send to agent" has the name "Copy prompt for". |
| G-117 | 2026-12-22 | Accepted | `[gui] celebrations` is off by default. Replaces the default of G-52. |
| G-118 | 2026-12-22 | Accepted | Tab "Schedules" beside "Board" and "Plans". |
| G-119 | 2026-12-22 | Accepted | Calendar of the schedules, by month and by week. |
| G-120 | 2026-12-22 | Accepted | Stop the headless agents of "Run agent" in the view "Agents". |
| G-121 | 2026-12-22 | Accepted | Task dialog: the open question at the top, the actions at the bottom, one main action. |
| G-122 | 2026-12-22 | Accepted | Small windows: a button for the file list and a scroll bar for the board. No red tags. |
| G-123 | 2026-12-22 | Accepted | Tab "Costs", and the cost on the cards. |
| G-124 | 2026-12-22 | Accepted | Page "Budget" in the project settings, with typed values. |
| G-125 | 2026-12-22 | Accepted | Review fixes in the GUI: web links only in the Markdown, column confirmations on the confirmed cards, merge dialog with git reads in the background, project move in its section. |
| G-126 | 2026-12-22 | Accepted | `--open` targets `agents`, `plan-page` and `plan-progress` for the screenshots of the team in the README. |
| G-127 | 2026-12-22 | Accepted | Windows has the tray icon of Linux. The icon posts the notifications, and the system plays the sounds. |
| G-128 | 2026-12-22 | Accepted | Page Log of Settings. |
| G-129 | 2026-12-23 | Accepted | Text on a tint uses `theme::text_color`, with a contrast of 4.5:1 or more in the two themes. A blocked card is flat with a dashed border. |
| G-130 | 2026-12-23 | Accepted | Each agent CLI has two letters and a fixed color; the name is gray. A card shows only the mark. |
| G-131 | 2026-12-23 | Accepted | The accent is only for the interaction. Review is cyan, agent work is amber, the human is gray. |
| G-132 | 2026-12-23 | Accepted | The palette scrolls, has group titles and finds cards. |
| G-133 | 2026-12-23 | Accepted | Limited tags, titles without backticks, fixed columns in Agents, groups in Settings, a scale in Costs. |
| G-134 | 2026-12-23 | Accepted | Backlog collapses to a strip and the choice is saved. Columns are at least 235 px wide. |
| G-135 | 2026-12-23 | Accepted | A sidebar item with the cards in Review of all the projects, and shortcuts to approve and to request changes. |
| G-136 | 2026-12-23 | Accepted | More space for the code, properties in one line, tabs in a small window, "Save" only with a change, "Delete…" in the menu. |
| G-137 | 2026-12-23 | Accepted | Settings -> Appearance has "Code font size" (10 to 20 px, default 13); it sets the mono font of the code texts, multiplied by the zoom. |
| G-138 | 2026-12-23 | Accepted | A card in Review that the reviewer agent approved shows a green BadgeCheck mark with the agent name in its tooltip. |
| G-139 | 2026-12-23 | Accepted | In a terminal, Shift+Enter and Ctrl+Enter send `\n`, F1 to F4 keep their modifiers, and Ctrl+/ sends 0x1f. |
| G-140 | 2026-12-23 | Accepted | The board closes the terminal of a workflow run that is done. A switch in Settings, on by default. |
| G-141 | 2026-12-23 | Accepted | The empty board connects the agents in place and opens a repository. The folder names the project. |
| G-142 | 2026-12-23 | Accepted | The short path of G-66 also changes the cards that wait on a changed task, and its parent. |
| G-143 | 2026-12-23 | Accepted | "New card" in the header has an arrow with "Plan with agent…". |
| G-144 | 2026-12-23 | Accepted | The next card of the workflow shows a `Next` pill after its reference, in the color of the agent work, with the reason in its tooltip. |
| G-145 | 2026-12-23 | Accepted | The card menu has "Send to author" or "Send to reviewer": a new run of the workflow without a move of the card. |
| G-146 | 2026-12-23 | Accepted | The same title again, with no change of the screen, does not make a terminal "Working". |
| G-147 | 2026-12-23 | Accepted | A card in `done` that Kartaro merged has "Revert…" in the task dialog, with a preview first. |
| G-148 | 2026-12-23 | Accepted | The GUI shows the number of a plan (`plans.id`) as `#14`. |
| G-149 | 2026-12-23 | Accepted | A row of "To review" shows the seal and "Approved by <agent>" when the reviewer agent approved the card. |
| G-150 | 2026-12-23 | Accepted | "Archive" of a plan opens a warning; the archived plans are in a closed section "Archived" of the tab "Plans". |
| G-151 | 2026-12-23 | Accepted | The tab "Plans" has a search of the plans of the project, also the archived ones. |
| G-152 | 2026-12-23 | Accepted | "New project" asks how the agents work, with no first value. The page Workflow has the same choice. |
| G-153 | 2026-12-23 | Accepted | The menu "Waits for" on the page of a plan selects the plans that must finish first. |
| G-154 | 2026-12-23 | Accepted | The user selects the notifications by status and by kind; seven new kinds. |
| G-155 | 2026-12-23 | Accepted | The guide "Getting started": agent, project and first plan. Only a new user sees it by itself. |
| G-156 | 2026-12-23 | Accepted | "Run agent" shows only the connected agents until the user selects others. |
| G-157 | 2026-12-24 | Accepted | The header button is "Plan with agent". Its arrow has "New card". Changes G-143. |
| G-158 | 2026-12-24 | Accepted | More than one board window in one process. The main window owns the terminals, the plans and the notifications. |
| G-159 | 2026-12-24 | Accepted | The window shows one project. A switcher at the top of the sidebar changes it, and "All projects" shows the views of all the projects. |
| G-160 | 2026-12-24 | Accepted | The page "Conversations" of a project. These conversations are not in TERMINALS. |
| G-161 | 2026-12-24 | Accepted | One line for the work of the agent in a conversation. Settings can show the file changes or all the details. |
| G-162 | 2026-12-24 | Accepted | Each delete asks in a dialog. The question opens over the open dialog. |
| G-163 | 2026-12-24 | Accepted | The page "Git server" of the project settings. |
| G-164 | 2026-12-24 | Accepted | The dialog of a pull request and its mark on the card. |
| G-165 | 2026-12-24 | Accepted | The dialog "Import issues". |
| G-166 | 2026-12-24 | Accepted | The page of a plan that can revert has "Revert plan…", with the dialog of the card revert. |
| G-167 | 2026-12-24 | Accepted | The field "Reserve agent" in the limits of the workflow. |
| G-168 | 2026-12-24 | Accepted | The dialogs do not lose a text. |
| G-169 | 2026-12-24 | Accepted | A late answer tells the human. |
| G-170 | 2026-12-24 | Accepted | The merge, pull request and revert dialogs ask before they drop a text. |
| G-171 | 2026-12-25 | Accepted | A window, the app and Settings ask before they drop a text. |
| G-172 | 2026-12-25 | Accepted | A conversation shows its open plan. |
| G-173 | 2026-12-25 | Accepted | "New project" offers the first commit of a folder with no git. |
| G-174 | 2026-12-25 | Accepted | The project settings have a page Sandbox. |
| G-175 | 2026-12-25 | Accepted | A dot for unread answers replaces the count of conversations. |
| G-176 | 2026-12-25 | Accepted | The pinned conversations have a section at the top of the list. |
| G-177 | 2026-12-26 | Accepted | A line below the field of a conversation shows the agent, the model, the effort, the context and the cost. |
| G-178 | 2026-12-26 | Accepted | The task dialog shows the plan of a card, and a click opens the progress page of the plan. |
| G-179 | 2026-12-26 | Accepted | A card of a plan shows the plan on the board, and a click opens the progress page of the plan. |
| G-180 | 2026-12-26 | Accepted | The external alerts and the git servers have the page Integrations in Settings. |
| G-181 | 2026-12-26 | Accepted | Telegram connects with the token of the bot and one message; Kartaro finds the chat. |
| G-182 | 2026-12-26 | Accepted | Slack connects through a webhook or a bot, and only after a test that works. |
| G-183 | 2026-12-26 | Accepted | ntfy connects after a test that works; only the topic can be copied later. |
| G-184 | 2026-12-26 | Accepted | The first reviewer does not move on the Workflow page. |
| G-185 | 2026-12-26 | Accepted | The progress page of a plan has the selector "Stages \| Timeline". The chart is a component that does not know the plans. |
| G-186 | 2026-12-26 | Accepted | The tab "Plans" has the selector "List \| Timeline", with a chart of all the plans. |
| G-187 | 2026-12-26 | Accepted | The charts "Timeline" have the scales "Fit \| Hour \| Day \| Week" with a horizontal scroll. |
| G-188 | 2026-12-26 | Accepted | The charts "Timeline" show the newest first: the last stage and the latest start. |
| G-189 | 2026-12-27 | Accepted | The header of the board has a "Member" menu that writes the `member:` terms. |
| G-190 | 2026-12-27 | Accepted | The task dialog has a section "Timeline" with the phases of its card. |
| G-191 | 2026-12-27 | Accepted | The task dialog chooses the reviewers of a card in a menu of check boxes. |
| G-192 | 2026-12-27 | Accepted | The draft of a plan chooses the reviewers of each card. |
| G-193 | 2026-12-27 | Accepted | "New card" chooses the reviewers. |
| G-194 | 2026-12-27 | Accepted | The prompt fields of a project show the default. |
| G-195 | 2026-12-27 | Accepted | A project opens with its last page. |
| G-196 | 2026-12-27 | Accepted | "Open" and "Show in folder" on the attachments of a card. |
| G-197 | 2026-12-28 | Accepted | A star on each row of the model list of the agent picker marks the favorite models of each CLI. |
| G-198 | 2026-12-28 | Accepted | The progress page of a plan has the selector "Stages \| Timeline \| Graph", with the dependencies of the cards in columns and lines. |
| G-199 | 2026-12-28 | Accepted | The page of a draft has the selector "Stages \| Graph" with the dependencies of the draft on the screen. |
| T-01 | 2026-12-19 | Accepted | Performance targets. |
| T-02 | 2026-12-19 | Changed | Toolchain `beta` (Rust 1.101). |
| T-03 | 2026-12-19 | Changed | `runtime_shaders`: no Xcode at build time. |
| T-04 | 2026-12-19 | Accepted | Small debug info in the dev profile. |
| T-05 | 2026-12-19 | Accepted | `make` targets with short output for agents. |
| T-06 | 2026-12-19 | Accepted | `font-kit` feature: GPUI draws no text without it. |
| T-07 | 2026-12-19 | Accepted | `screenshot` feature with `render_to_image`. |
| T-08 | 2026-12-19 | Accepted | Global shortcut with the Carbon framework FFI (`RegisterEventHotKey`), no hotkey crate. |
| T-09 | 2026-12-20 | Accepted | CI: GitHub Actions runs `make check` on `macos-latest` on each push and pull request. |
| T-10 | 2026-12-21 | Accepted | The screenshots of `docs/images` have a width of 1400 px; `scripts/docs-shots.sh` resamples them with `sips`. |
| T-11 | 2026-12-21 | Accepted | `alacritty_terminal` for the embedded terminals. |
| T-12 | 2026-12-21 | Accepted | `make coverage`: each file of core, MCP and CLI has at least 90% line coverage; the GUI is not in the measure. |
| T-13 | 2026-12-21 | Accepted | A `v*` tag builds the macOS arm64 binary and publishes a GitHub Release (`release.yml`). |
| T-14 | 2026-12-21 | Accepted | The check and release workflows also run on Linux x86_64 (`ubuntu-24.04`). |
| T-15 | 2026-12-21 | Accepted | Linux packages: desktop file, AppImage and `PKGBUILD` for the AUR. |
| T-16 | 2026-12-21 | Changed | Homebrew formula in `toninho09/homebrew-tap`. Replaced by T-28. |
| T-17 | 2026-12-22 | Accepted | More Clippy rules and `cargo-deny`. |
| T-18 | 2026-12-22 | Accepted | Screenshots on Linux with the pixels of the X server. |
| T-19 | 2026-12-22 | Accepted | Small docs by area and a context budget for the agents. |
| T-20 | 2026-12-23 | Accepted | `make docs-shots ONLY=` makes only the named screenshots. |
| T-21 | 2026-12-24 | Accepted | The landing page is static files in `landingpage/`, with no build. |
| T-22 | 2026-12-24 | Accepted | The Windows installer uses Inno Setup and installs for one user. |
| T-23 | 2026-12-24 | Accepted | The landing page uses the demo of the visitor, and has a command palette. |
| T-24 | 2026-12-24 | Accepted | `make docs-shots` updates the images of the landing page. |
| T-25 | 2026-12-25 | Accepted | Toolchain `stable` (Rust 1.101 or later). |
| T-26 | 2026-12-27 | Accepted | The landing page opens in English and shows the features of 0.7.0. |
| T-27 | 2026-12-27 | Accepted | `make deny` ignores the report `RUSTSEC-2026-0724` of `zbus` 5. |
| T-28 | 2026-12-27 | Accepted | The macOS release has `Kartaro.app` in a `.zip` file and a Homebrew cask. The cask replaces the formula and removes the quarantine flag. |
| P-122 | 2026-12-26 | Accepted | A project can have 8 reviewers; all of them must approve. |
| P-123 | 2026-12-26 | Accepted | The reviewers work in sequence; only the approval that completes the round permits the merge. |
| P-124 | 2026-12-26 | Accepted | Parallel reviewers share the folder; `review_task` takes the number of the run. |
| P-125 | 2026-12-26 | Accepted | A `/` command of the agent in a conversation goes alone; context and news wait for a normal message. |
| P-126 | 2026-12-26 | Accepted | The message field of a conversation has its own menu of commands, above the field. |
| P-127 | 2026-12-26 | Accepted | `@path` in a conversation also goes as a `resource_link`; the core lists the files with git. |
| P-128 | 2026-12-26 | Accepted | The menu of `@` uses the menu of the commands and reads the files in the background. |
| P-129 | 2026-12-26 | Accepted | The timeline of a plan comes from the history of the cards. A card that left `done` has no mark until the next `done`. |
| P-137 | 2026-12-26 | Accepted | The page "Team" shows and edits the memory of a member, with its history. |
| P-136 | 2026-12-26 | Accepted | The project settings have the page "Team": the members, their form, archive with the uses, and restore. |
| P-138 | 2026-12-26 | Accepted | The agent fields offer the members before the CLIs; a warning shows when a member can review their own work. |
| P-139 | 2026-12-26 | Accepted | The plan dialog offers the members; a draft card shows its member and the human changes it. |
| P-140 | 2026-12-26 | Accepted | The filter `member:<name>` finds the cards that a member is assigned to or worked on. |
| P-141 | 2026-12-27 | Accepted | The timeline of P-129 also applies to one card with no plan. |
| P-142 | 2026-12-27 | Accepted | A card can have its own reviewers; with no choice it follows the project. |
| P-143 | 2026-12-27 | Accepted | A review round keeps the reviewers that the card had at its start. |
| P-144 | 2026-12-27 | Accepted | A plan can choose the reviewers of each card. |
| P-145 | 2026-12-27 | Accepted | A member can have its own reserve agent; it comes before the one of the project. |
| P-146 | 2026-12-28 | Accepted | Cursor CLI through ACP gives the names of the models and a separate effort. |
| P-147 | 2026-12-28 | Accepted | Grok is an agent. Cursor CLI trusts the folder through ACP. |
| P-148 | 2026-12-28 | Accepted | The field "Effort" shows only the efforts of the model. The default effort applies only with the default model. |
| P-149 | 2026-12-28 | Accepted | "Run agent" on a card works in the worktree of the card when the project uses worktrees. |
| P-150 | 2026-12-28 | Accepted | "Run agent" warns when the worktree can miss the code of a dependency, and starts. |
| P-151 | 2026-12-28 | Accepted | "Start over" of an author run selects the agent, its options, its mode and its member again, as a new run. A review run keeps them. |
| P-152 | 2026-12-28 | Accepted | A plan with many agents has one branch. Each card starts at the branch of the plan. |
| P-155 | 2026-12-29 | Accepted | Kartaro gives the base of the branch of a card. It replaces another base from the agent and tells the agent. |
