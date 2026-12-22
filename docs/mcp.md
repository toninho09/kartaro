# MCP server

Code: `crates/mcp/src/lib.rs` (tools), `crates/mcp/src/format.rs` (text replies).

## Start

Agents start `kartaro mcp`. The transport is stdio. The server name is `kartaro`.

Register it with `kartaro connect` (see [cli.md](cli.md)), or by hand as a stdio server with the command `<path>/kartaro mcp`.

## Identity and project

- **Agent name**: the `clientInfo.name` of the MCP handshake. It becomes the task owner. An empty name is `agent`.
  A name that is not valid gives an error for each tool that uses it: `agent name ...` (see the business rules).
- **Project**: the server resolves the project from the git remote of its working directory (the directory where the agent CLI started it).
  Each tool that needs a project takes an optional `project` argument to override this.
- Without a linked project the error says: `no project is linked to <dir>. Pass project, or ask the human to run kartaro project link <key> in this repo`.

## Server instructions

The handshake sends these instructions to the agent:

> Kartaro is the task board you share with humans. Work loop: next_task claims a task (status doing). If the task has steps, mark each one done with update_task (steps) as soon as you finish it, and write a short line with log when you start a new part: the human sees them on the card. Comment on progress with update_task. If you need a human decision, call ask_human: it shows your questions on the card and blocks until the answer (on timeout or when your client ends the call, call wait_for_decision). Ask only what you cannot decide; give options when there are clear choices. When done, set status review (humans approve) and send code: the commits of the task, or a branch with its base, or none: true when there is no code. Never take tasks marked human. The first task of a project shows its memory: follow it. Suggest a new note with remember when the human decides something that later tasks need. The project comes from the current git repo; pass project only to override. To open a task in the board for the human, print `kartaro open <id>`. Call focus to know the task the human has open in the board.

## Tools

| Tool | Arguments | Reply |
|---|---|---|
| `list_projects` | — | One line per project. `*` marks the project of the current repo. Archived projects are not listed. |
| `focus` | — | `the human is looking at <id>` when the human has a task dialog open in the GUI, or `no card open` (GUI closed, no socket or no card dialog). A selected card on the board does not count. |
| `next_task` | `project?`, `query?` | Full task, `no task ready in <key>` (with a query: `no task ready in <key> for <query>`), `project '<key>' is paused by the human; no task` when the project is paused, or `project '<key>' is at its WIP limit (<doing>/<limit>)` when the project is at its WIP limit. |
| `list_tasks` | `query?`, `project?`, `limit?` (default 200, minimum 1) | One line per task, up to `limit` lines. `limit: 0` gives `limit must be 1 or more`. When the reply cuts the list, the last line is `... <N> more; add a query`. `query` uses the [search syntax](search.md). `sort:` orders the list. `is:mine` and `owner:me` mean the tasks owned by this agent. |
| `get_task` | `id` | Full task with description, attachments and comments. The first task of each project in a connection (also from `next_task`) ends with the memory of the project (P-43). A card with an active or failed run of the workflow has the line `workflow: <rule> by <agent> <state>`. An answer comment shows the value of each question. |
| `remember` | `note`, `project?` | `the note waits for the human in <key>`. Suggests a note for the memory of the project (P-43, M-27). |
| `get_memory` | `project?` | The accepted notes of the project, or `the memory of <key> is empty`. |
| `create_task` | `title`, `description?`, `tags?`, `priority?` (`P0`–`P3`; empty = P2), `status?` (`todo`/`backlog`), `waits_on?`, `steps?`, `parent?`, `project?` | The new task line. `parent` makes the task a subtask, for example `api#3` (P-30). |
| `update_task` | `id`, `status?`, `comment?`, `title?`, `description?`, `tags?`, `priority?`, `waits_on?`, `steps?`, `parent?`, `attachments?`, `code?`, `resolve_notes?` | The task line. `resolve_notes` has the comment IDs of the line notes that the owner solved (P-58). `parent` sets the parent task; an empty value removes it. The task change and attachment rows commit together. If a file fails, the task change does not commit. `steps` replaces the whole list. `attachments` adds local files (max 10 MB each). `code` sends a code round, see [Code](#code). |
| `review_task` | `id`, `verdict` (`approve`/`changes`), `comment` | The task line. For the reviewer agent that the workflow started (M-23). Kartaro does not compare the agent name: without an active review run, the reply is `<id> has no active review run`. `approve` keeps the card in `review` for the human. `changes` moves it to `todo` while the project has review rounds left. |
| `propose_plan` | `plan`, `summary?` (the decisions for all the tasks), `tasks` (1–50: `title`, `description?`, `tags?`, `priority?`, `steps?`, `waits_on?`, `was?`) | `plan <id> has <n> tasks and waits for the human`. For the agent that the human started with "Plan with agent…" (M-24). Kartaro does not compare the agent name: the prompt gives the plan number. `waits_on` has positions in the list, from 1. A new call replaces the draft; `was` gives the old position of each task that stays. No card is created before the human approves. |
| `get_plan` | `plan` | The goal, the decisions, the draft with the changes of the human, the tasks that the human left out and the comments of the human (M-25). The numbers are the positions for `was`. An approved plan shows its final tasks. |
| `heartbeat` | `reference` | `lease of <id> renews for 2h`. Only the owner agent. Renews the lease of the claim. |
| `log` | `reference`, `text` | `logged <id>`. Adds one short line to the work log of the task. The log is append-only. |
| `ask_human` | `id`, `questions` (1–4), `timeout_s?` (default 120, range 0–300; 0 = no limit) | Blocks. The answers, `no answer after <n>s; ...`, or `<id> left awaiting_human without an answer` when the human moves the task out of `awaiting_human`. See [Questions](#questions). |
| `wait_for_decision` | `id`, `timeout_s?` (default 120, range 0–300; 0 = no limit) | The answer of your last `ask_human`, at once when the human already answered. Use it also after `ask_human` ended without the answer, for example when your client ended the call. Without an answer: `no answer after <n>s; <id> waits in awaiting_human; call wait_for_decision`. When the human moves the task out of `awaiting_human` without an answer, the wait ends at once: `<id> left awaiting_human without an answer`. When the task has no question comment (also a task that never asked), the wait ends at once: `<id> has no question to answer`. |
| `wait_for_tasks` | `ids`, `timeout_s?` (default 120, range 0–300; 0 = no limit) | Blocks until all the tasks change status, or the timeout. One line per task: `api#7 doing→review` (status at the call → first new status, even if the task moves back) or `api#7 timeout`. An ID that does not exist gives `api#99 not found` before the wait. |
| `update_comment` | `id`, `comment_id`, `body` | Edits one of your `note` comments. Reply: `<id> comment #<n> updated`. |
| `delete_comment` | `id`, `comment_id` | Deletes one of your `note` comments. Reply: `<id> comment #<n> deleted`. |
| `delete_attachment` | `id`, `attachment_id` | Deletes an attachment of the task (any agent). Reply: `attachment #<n> deleted from <id>`. |

`tags` and `waits_on` replace the full list. `waits_on` takes visible IDs (`api#3`).

`update_comment` and `delete_comment` change only `note` comments. Question and answer comments do not change. An agent changes only its own comments. The comment ID comes from `get_task`.

In `list_tasks` and `next_task`, the MCP server replaces the token `is:mine` (and `owner:me`) with `owner:<agent name>`, the `clientInfo.name` of the handshake. It replaces the token only, not a substring. `-is:mine` negates the owner. `get_task` and `update_task` do not use these terms.

`next_task` takes an optional `query` that limits the claim. The filter runs before the claim rules. A bad `query` gives an error and claims nothing. When no task matches, the reply names the query.

An archived project is not in `list_projects`. `create_task` in an archived project gives: `project '<key>' is archived`.

A paused project gives no task to `next_task`: the reply is `project '<key>' is paused by the human; no task` and the card does not change. `update_task`, `ask_human`, `get_task` and comments continue.

A project at its WIP limit gives no task to `next_task`: the reply is `project '<key>' is at its WIP limit (<doing>/<limit>)` and the card does not change. The limit counts all cards in `doing` of the project, of all agents. `update_task` moves to `doing` continue above the limit.

`focus` opens `$KARTARO_HOME/gui.sock` and sends `focus`. The GUI replies one line: the reference of the open task dialog, or an empty line. When the socket is absent or the GUI is closed, the tool replies `no card open`. Only an open task dialog counts: a card selected on the board, Settings, Help or the New card dialog give `no card open`.

## Questions

`ask_human` works like the question tool of agent harnesses. The GUI shows the questions as a form on the card and in the "Waiting for me" feed. When you answer in the feed, the card leaves the feed.

```json
{"id": "api#2", "timeout_s": 120, "questions": [
  {"header": "Timeout", "question": "The session timeout is 15 min. What do we do?",
   "options": [{"label": "60 min", "description": "Change the timeout to 60 minutes"},
               {"label": "Refresh token"}]},
  {"header": "Clients", "question": "Which clients get the change?", "multi_select": true,
   "options": [{"label": "Web"}, {"label": "iOS"}, {"label": "Android"}]}
]}
```

| Field | Rule |
|---|---|
| `header` | Optional short label, max 12 characters. |
| `question` | Required text. |
| `options` | 0–4 items: `label` (unique, not empty), `description?`. Without options, the human types the answer. |
| `multi_select` | Optional. The human can select many options. Needs 2 or more options. |

`timeout_s` is the limit of the call: 0 to 300 seconds, the default is 120. With `0`, the call waits with no limit. When your client ends a call at its own limit, the task stays in `awaiting_human`: call `wait_for_decision` to get the answer.

The human can always type another answer ("Other"). Reply:

```
api#2 answered by human:
1. [Timeout] The session timeout is 15 min. What do we do? → Refresh token
2. [Clients] Which clients get the change? → Web, iOS; other: also the CLI
```

## Code

`update_task` takes `code` in one of three forms (M-21):

- `{"commits": ["a1b2c3d", ...]}`: only these commits, also when the branch has other work.
- `{"branch": "feat/x", "base": "main"}`: the commits of `branch` after its merge base with `base`. `base` is required.
- `{"none": true}`: the task has no code (docs, research).

The MCP server runs `git` in its folder before it takes the service lock. A round saves a snapshot of the patch: at most 2 MB. Binary files, files with more than 5,000 changed lines and lock files keep only their counts. A round also saves a copy of each image of the commits, the new version only: 5 MB for one image, 20 MB for one round (M-22). Errors: `<dir> is not a git repository`, `unknown commit <sha>`, `<branch> has no commits after <base>`, `code with a branch needs base, for example main`, `give code as commits, or branch and base, or none: true`.

In a project linked to a repo, a move to `review` without a new round gives `<id> needs code: send code with commits, or branch and base, or none: true`. Send `code` in the same call as `status: review`, or before it.

### Check (P-29)

When the project has a check command (`kartaro project check`), a move to `review` with `update_task` runs the check first, unless `code` is `{"none": true}`. The server runs `sh -c <command>` in its folder, without the service lock, up to the time limit of the project.

- Fail: the card does not move. The work log gets one line, and the reply is `error: check failed (exit 2, 30 s):` and the last 40 lines of the output (or `error: check timed out after <n> s`). Fix the code, then move again.
- Pass: the move continues. The round line of `get_task` ends with `· check passed (<n> s)`.

`get_task` shows the rounds and the line notes of the human:

```
code:
- round 2 · branch feat/x (base main) · 3 commits · 5 files +120 −30 · check passed (42 s)

comments:
- #14 human 2m ago on src/a.rs:42 (round 2, open):
  > let x = parse(input);
  Handle the error here.
- #15 human 1m ago on src/a.rs:50-52 (round 2, resolved by claude-code):
  > for item in items {
  >     total += item.price;
  > }
  Use iter().sum() here.
```

A note on many lines (`50-52`) quotes all its code lines, at most 50.

## Reply format

Task line:

```
api#12 [doing] P1 Fix login  tags:auth  owner:claude-code
```

Extra parts, when they apply: `human-only`, `waits_on:api#3 (waiting)` (or `(ready)`), `parent:api#3`, `subtasks:2/5` (finished/total), `comments:3`.

`get_task` lists the subtasks of a parent in a `subtasks:` block, one line each: `- api#7 [doing] Write the token table`.

Full task (`get_task`, `next_task`): the task line, the creator and age, a line `in <status> for <age>` for the time in the current column, a line `No signal from <owner> for <age>` when the task is in `doing` and the lease is expired (2 h without a signal from the owner agent, [business-rules.md](business-rules.md#12-lease-signal-of-the-agent)), a line `blocks: api#5 (todo), api#7 (doing)` when tasks wait on it, a `changes:` block with the 5 most recent changes (one line each, newest first: `- status todo→doing by pi · 2h ago`), the description, the steps, then one line per comment. The `changes:` block is absent when the task has no changes. The steps block has the form `steps:` with `- [ ] text` for an open step and `- [x] text` for a done step. It is absent when the task has no steps.

Each comment line starts with `#<comment id>`: `- #12 claude 3h ago: note text`. An edited comment shows `(edited)` after the age: `- #12 claude 3h ago (edited): note text`. A question or answer comment has `QUESTION` or `ANSWER` after the age. A question comment lists its questions with `[options: ...]`. An answer comment lists the value of each question, in the format of the reply of `ask_human`:

```
- #14 human 2m ago ANSWER:
  1. [Timeout] The session timeout is 15 min. What do we do? → Refresh token
  2. [Clients] Which clients get the change? → Web, iOS; other: also the CLI
```

When the task has work log lines, the reply ends with a `Log:` block, one line per entry in order: `- <author> <HH:MM UTC> <text>`, for example `- pi 14:02 make check: ok`. A text with more than one line shows the next lines with an indent of two spaces, so that they do not look like new entries.

When the task has attachments, the reply has a `files:` block, one line per file: `- #<id> <local path> (<name>, <size>)`, for example `- #3 /Users/me/.kartaro/files/1700000000-0.png (shot.png, 120 KB)`. The agent reads the local path.

Project line:

```
*api "API" open:4 repos:github.com/acme/api
```

## Errors

A rule error returns a tool result with `isError: true` and the text of the error (see [business-rules.md](business-rules.md)).
The text tells the agent what to do, for example `use status review`.

## Typical agent loop

1. `next_task` → the agent owns a task in `doing`.
2. `update_task(id, comment: "...")` to report progress.
3. If a decision is necessary: `ask_human(id, questions)`. It returns the answers.
   If the reply is "no answer", or when your client ends the call, call `wait_for_decision` or work on another task.
4. `update_task(id, status: "review", comment: "summary", code: {"commits": ["a1b2c3d"]})`.
5. When the human requests changes, read the line notes in `get_task`, fix the code and send a new round, with the solved notes in `resolve_notes`.

## Tests

`crates/mcp/tests/mcp.rs` runs a real `rmcp` client against the server in the same process (duplex stream).
It covers: `next_task` → `done` refused → `ask_human` with 2 questions (blocks, human answers) → bad questions refused → `ask_human` timeout → `wait_for_decision` → `review` → `create_task` → `list_tasks`, then `next_task` with a query, `wait_for_tasks`, and the comment tools `update_comment` and `delete_comment`.
