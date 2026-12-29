# MCP server

Code: `crates/mcp/src/lib.rs` (tools), `crates/mcp/src/args.rs` (arguments), `crates/mcp/src/format.rs` (text replies), `crates/mcp/src/output.rs` (structured content), `crates/mcp/src/schema.rs` (small schemas).

## Start

Agents start `kartaro mcp`. The transport is stdio. The server name is `kartaro`.

Register it with `kartaro connect` (see [cli.md](cli.md)), or by hand as a stdio server with the command `<path>/kartaro mcp`.

In the sandbox of an agent, `kartaro mcp` does not open the database. It relays the messages to `kartaro mcp-serve`, outside the sandbox, through the socket of `KARTARO_MCP_SOCKET` (M-41). Without this variable, it finds the socket of its sandbox itself (A-47). The first line on the socket is `board` or `talk` (`--talk`), a tab, and the data folder when `KARTARO_HOME` is set. When this folder is not the one of the server, the server replies `other`, and `kartaro mcp` opens its own database: a test or a manual run in a sandbox does not change the real board. When the connection closes, `kartaro mcp` ends with an error. The server takes the folder, so the project, and the conversation from the start of the agent, not from the client. It opens no path of the agent: the relay reads each attachment and sends its name and bytes in `files`, and the server refuses `attachments`. The relay reads the files before the check command runs, so a file that the check makes gives `cannot read`.

The server of the socket is limited to the project of the agent (M-42). Each tool refuses another project: the `project` argument, `*`, a card reference, `waits_on`, `parent` and a plan number. The error is `this agent can only use the project api`. `list_projects` shows only this project, and `focus` gives no card of another project. A card of the project still shows the references and the status of linked cards of other projects, which a human made.

## Identity and project

- **Agent name**: the `clientInfo.name` of the MCP handshake. It becomes the task owner. An empty name is `agent`.
  A name that is not valid gives an error for each tool that uses it: `agent name ...` (see the business rules).
- **Project**: the server resolves the project from the git remote of its working directory (the directory where the agent CLI started it).
  Each tool that needs a project takes an optional `project` argument to override this.
- Without a linked project the error says: `no project is linked to <dir>. Pass project, or ask the human to run kartaro project link <key> in this repo`.

## Server instructions

The handshake sends these instructions to the agent:

> Kartaro is the task board you share with humans. Work loop: next_task claims a task (status doing). If the task has steps, mark each one done with update_task (steps) as soon as you finish it, and write a short line with log when you start a new part: the human sees them on the card. Comment on progress with update_task. If you need a human decision, call ask_human: it shows your questions on the card and blocks until the answer (on timeout or when your client ends the call, call wait_for_decision). Ask only what you cannot decide; give options when there are clear choices. When done, set status review (humans approve) and send code: the commits of the task, or a branch with its base, or none: true when there is no code. Each new code replaces the one that the task shows: always send all the commits of the task, also those of earlier rounds (after a rebase or amend, their new SHAs), never only the new ones. If the project has a check command, that move runs it first and fails when the check fails: fix the code and try again. If the reply says `check pending`, end your work: Kartaro runs the check, and a failure sends the card back to todo. Never take tasks marked human. The first task of a project shows its memory: follow it. Suggest a new note with remember when the human decides something that later tasks need. The project comes from the current git repo; pass project only to override. To open a task in the board for the human, print `kartaro open <id>`. Call focus to know the task the human has open in the board.

## Tools

The tools that take the `id` of a card also accept the name `task` (M-38). The schemas show only `id`.

| Tool | Arguments | Reply |
|---|---|---|
| `list_projects` | — | One line per project. `*` marks the project of the current repo. Archived projects are not listed. |
| `focus` | — | `the human is looking at <id>` when the human has a task dialog open in the GUI, or `no card open` (GUI closed, no socket or no card dialog). A selected card on the board does not count. |
| `next_task` | `project?`, `query?` | Full task, `no task ready in <key>` (with a query: `no task ready in <key> for <query>`), `project '<key>' is paused by the human; no task` when the project is paused, or `project '<key>' is at its WIP limit (<doing>/<limit>)` when the project is at its WIP limit. |
| `list_tasks` | `query?`, `project?`, `limit?` (default 200, minimum 1) | One line per task, up to `limit` lines. `limit: 0` gives `limit must be 1 or more`. When the reply cuts the list, the last line is `... <N> more; add a query`. `query` uses the [search syntax](search.md). `sort:` orders the list. `is:mine` and `owner:me` mean the tasks owned by this agent. |
| `get_task` | `id` | Full task with description, attachments and comments. The first task of each project in a connection (also from `next_task`) ends with the memory of the project (P-43). During a review, it ends with the review notes of the other cards (M-32). A card with an active or failed run of the workflow has the line `workflow: <rule> by <agent> <state>`. A card from an issue has the line `issue: <url>`, and a card with a pull request has `pull request: <url> (<state>). The human pushes: do not push.` (`issue` and `pull_request` in the structured content, P-92). A reviewer that reviewed the card before sends also `run`, its review run: the reply has a part with the changes since the code round that it read last ([below](#changes-since-the-last-review-p-c141), P-c141). An answer comment shows the value of each question. |
| `remember` | `note`, `project?` | `the note waits for the human in <key>`. Suggests a note for the memory of the project (P-43, M-27). |
| `get_memory` | `project?` | The accepted notes of the project, or `the memory of <key> is empty`. |
| `my_memory` | `add?`, `change?` (`id`, `note`), `delete?` (ID) | Only for a member of a team, see [The memory of a member](#the-memory-of-a-member). With no argument, it reads. With one of them, it makes one change with no approval. The reply is always the present list: `your memory:` and one line `- [<id>] <note>` for each note, or `your memory is empty`. Two changes in one call are an error. |
| `create_task` | `title`, `description?`, `tags?`, `priority?` (`P0`–`P3`; empty = P2), `status?` (`todo`/`backlog`), `waits_on?`, `steps?`, `parent?`, `project?` | The new task line. `parent` makes the task a subtask, for example `api#3` (P-30). |
| `update_task` | `id`, `status?`, `comment?`, `title?`, `description?`, `tags?`, `priority?`, `waits_on?`, `steps?`, `parent?`, `attachments?`, `code?`, `resolve_notes?` | The task line. `resolve_notes` has the comment IDs of the line notes that the owner solved (P-58). `parent` sets the parent task; an empty value removes it. The task change and attachment rows commit together. If a file fails, the task change does not commit. `steps` replaces the whole list. `attachments` adds local files (max 10 MB each). `code` sends a code round, see [Code](#code). |
| `review_task` | `id`, `verdict` (`approve`/`changes`), `comment`, `points?` (`file`, `line`, `end_line?`, `severity` (`blocker`/`major`/`minor`), `text`), `run` (optional) | The task line. For the reviewer agent that the workflow started (M-23). Kartaro does not compare the agent name: without an active review run, the reply is `<id> has no active review run`. `run` is the number of the run from the prompt; it is necessary when the card has more than one review run at work (P-124). A `run` of another card, of an author, with a verdict or not active is an error. `comment` is the summary. Each point becomes a line note on the last code round, in the same transaction as the verdict. A point whose file or line is not in the diff stays in the review comment as `file:line: text` and does not fail the call. `severity` informs the human and the author: it never changes the verdict. There are at most 200 points, and a range quotes at most 50 lines. `approve` keeps the card in `review` for the human. In an automatic project, Kartaro then merges the card (P-84). `changes` moves it to `todo` while the project has review rounds left, after the other reviewers at work end. |
| `propose_plan` | `plan`, `summary?` (the decisions for all the tasks), `tasks` (1–50: `title`, `description?`, `tags?`, `priority?`, `steps?`, `waits_on?`, `was?`, `member?`, `reviewers?`) | `plan <id> has <n> tasks and waits for the human`. For the agent that the human started with "Plan with agent…" (M-24), or that has a number from `start_plan` (M-40). Kartaro does not compare the agent name: the prompt gives the plan number. `waits_on` has positions in the list, from 1. A new call replaces the draft; `was` gives the old position of each task that stays. `member` is the name of an active member of the team that fits the task, with no difference of case; an unknown name is an error with the valid names (P-135). `reviewers` is the exact list of names of reviewers of the project and of members; absent = the task follows the project, empty = no reviewer (P-144). No card is created before the human approves. |
| `propose_plan_change` | `plan`, `source?`, `reason`, `operations` | Send a proposal for an approved plan. Give the reference of the card you own in `doing` as `source`. Only the planner can omit it. The tool returns the revision and does not wait for the human. |
| `get_plan` | `plan` | The goal, the decisions, the draft with the changes of the human, the tasks that the human left out and the comments of the human (M-25). The numbers are the positions for `was`. A task with a member of the team shows its name (`member:Ana`, structured `member`). A task with its own reviewers shows them (`reviewers:Reviewer,Ana` or `reviewers:none`, structured `reviewers`); with no such field, it follows the project (P-144). An approved plan shows the card references, states, and which cards can change. It shows a pending or refused proposal and its human comment. The line `waits for plans` gives the open plans that must finish first (P-85). |
| `log` | `id`, `text` | `logged <id>`. Adds one short line to the work log of the task. The log is append-only. A line of the owner renews the lease. |
| `ask_human` | `id`, `questions` (1–4), `timeout_s?` (default 120, range 0–300; 0 = no limit) | Blocks. The answers, `no answer after <n>s; ...`, or `<id> left awaiting_human without an answer` when the human moves the task out of `awaiting_human`. See [Questions](#questions). |
| `wait_for_decision` | `id`, `timeout_s?` (default 120, range 0–300; 0 = no limit) | The answer of your last `ask_human`, at once when the human already answered. Use it also after `ask_human` ended without the answer, for example when your client ended the call. Without an answer: `no answer after <n>s; <id> waits in awaiting_human; call wait_for_decision`. When the human moves the task out of `awaiting_human` without an answer, the wait ends at once: `<id> left awaiting_human without an answer`. When the task has no question comment (also a task that never asked), the wait ends at once: `<id> has no question to answer`. |
| `wait_for_tasks` | `ids`, `timeout_s?` (default 120, range 0–300; 0 = no limit) | Blocks until all the tasks change status, or the timeout. One line per task: `api#7 doing→review` (status at the call → first new status, even if the task moves back) or `api#7 timeout`. An ID that does not exist gives `api#99 not found` before the wait. A task that the human deletes during the wait gives an error with its ID. |

For `propose_plan_change`, use `op: "change"` with `reference` and `card`,
`op: "remove"` with `reference`, or `op: "create"` with `card`. For a change,
include the complete card details. Set `card.waits_on` to card references or
positions in the list of create operations, from 1. Do not send another
proposal from the same source after a refusal unless the human asks again.
`propose_plan` stays for drafts.


The tool schemas define enum values for `create_task.status`, `update_task.status`, `review_task.verdict` and `review_task.points.severity`, and the size and range limits from `kartaro-core`. A text limit above 1000 characters is not in the schema, but the core checks it. An optional field has no `null` in the schema, but the server accepts it. The schemas are small because a client can send them to the model in each session (M-30). JSON Schema counts text in characters, and `kartaro-core` counts bytes: for text that is not ASCII, the core can refuse a text that the schema accepts. Unknown fields are rejected (`additionalProperties: false`). `priority` stays a string field and `code` stays a flat object. `timeout_s` above 300 is clamped to 300.

`tags` and `waits_on` replace the full list. `waits_on` takes visible IDs (`api#3`).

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
- `{"branch": "feat/x", "base": "main"}`: the commits of `branch` after its merge base with `base`. For the branch that Kartaro made for the card (`kartaro/<key>-<number>`), `base` is not necessary: Kartaro knows it (P-155). If the agent sends another base, Kartaro uses its own base and the reply has the line `base: feat/y (not main)` (`message` in the structured content). For other branches, `base` is required.
- `{"none": true}`: the task has no code (docs, research).

`next_task` and `get_task` show the branch of the card and its base when the branch exists: `branch: kartaro/api-12 (base feat/y)`, and `branch` in the structured content. A card of a plan with one agent does not show it.

For a card of a plan with a shared branch (P-149), send the branch of the card as `branch`. Its base is the plan branch. The round shows only the changes of the card.

The MCP server runs `git` in its folder before it takes the service lock. A round saves a snapshot of the patch: at most 2 MB. Binary files, files with more than 5,000 changed lines and lock files keep only their counts. A round also saves a copy of each image of the commits, the new version only: 5 MB for one image, 20 MB for one round (M-22). Errors: `<dir> is not a git repository`, `unknown commit <sha>`, `<branch> has no commits after <base>`, `code with a branch needs base: the branch where the work started`, `give code as commits, or branch and base, or none: true`.

In a project linked to a repo, a move to `review` without a new round gives `<id> needs code: send code with commits, or branch and base, or none: true`. Send `code` in the same call as `status: review`, or before it.

### Check (P-29)

When the project has a check command (`kartaro project check`), a move to `review` with `update_task` runs the check first, unless `code` is `{"none": true}` or Kartaro runs the check after the move. The server runs `sh -c <command>` in its folder, without the service lock, up to the time limit of the project.

- Fail: the card does not move. The work log gets one line, and the reply is `error: check failed (exit 2, 30 s):` and the last 40 lines of the output (or `error: check timed out after <n> s`). Fix the code, then move again.
- Pass: the move continues. The round line of `get_task` ends with `· check passed (<n> s)`.

For an agent of the workflow with its own branch, the move does not wait for the check (P-d20261229-2). The reply has the message `check pending; Kartaro runs it now. End your work: a failure sends the card back to todo.` The round line of `get_task` ends with `· check pending`, `· check failed (exit 2, 30 s)` or `· cannot run the check: <reason>`. The structured round has the same text in `check`.

`get_task` shows the rounds and the line notes of the human and of the reviewers. Each note shows its ID, severity when it has one, and state (open or resolved):

```
code:
- round 2 · branch feat/x (base main) · 3 commits · 5 files +120 −30 · check passed (42 s)

comments:
- #14 human 2m ago on src/a.rs:42 (round 2, open):
  > let x = parse(input);
  Handle the error here.
- #15 reviewer 1m ago on src/a.rs:41 (round 2, major, open):
  > let input = read();
  Check the error of the read.
- #16 human 1m ago on src/a.rs:50-52 (round 2, resolved by claude-code):
  > for item in items {
  >     total += item.price;
  > }
  Use iter().sum() here.
```

A note on many lines (`50-52`) quotes all its code lines, at most 50.

### Changes since the last review (P-c141)

A reviewer that comes back to a card reads only the changes after the code round that it read last. The prompt of its second review says it: read the points of the last review, then call `get_task` with `id` and `run` (the number of its review run, the same as in `review_task`).

```json
{"id": "api#12", "run": 7}
```

The reply has a part `changes since round <base>:` (`base` = the code round of the last verdict of that reviewer). The structured content has the same data in `changes_since`: `base_round`, `last_round`, `text`, `bytes`, `limit`, `too_large`, `command`.

- The changes are known and under the limit (32 KiB): `changes since round 1: round 2, 412 bytes` and the changes on the next lines. They are the `since` patches of the rounds after the base, together. With many rounds: `rounds 2 to 4, 900 bytes`.
- The card has no code round after the base: `changes since round 1: none. The card has no new code since your last review.`
- The changes are over the limit: `changes since round 2: 40000 bytes, over the limit of 32768 bytes. Read them with `git diff abc123..def456`.` The command uses the last commit of the base and the last commit of the latest round. Without them: `Read them in the commits of rounds 3 to 4 above.`
- One round after the base has no `since` patch (the agent CLI sent no diff): `changes since round 1: rounds 2 to 3, not known. Do a complete review.`

Errors: `the run <n> is not a run of <id>` and `the run <n> is not a review run`. Without `run`, the reply has no `changes since` part.

### Questions in a conversation

Only the agent of an ACP conversation has these tools (P-83, M-36). The question shows in the conversation, not on the card, and the status of the card does not change.

| Tool | Arguments | Reply |
|---|---|---|
| `ask_in_chat` | `questions` (1–4, as in `ask_human`), `timeout_s?` (default 120, range 0–300; 0 = no limit) | Blocks. The answers, or a text that says that the human skipped the question, that it is cancelled, or that the time is over. |
| `wait_for_chat_answer` | `question?` (the number in the reply of `ask_in_chat`; the default is the last question of the conversation), `timeout_s?` | The answer of this question, after a call that ended without it. |

- Only an agent that asks with these tools gets them. Claude Code asks with a form and Command Code with a permission.

### Plan in a conversation

Only the agent of a conversation of a project has this tool (P-105, M-40). The agents of a card, a schedule or a plan do not have it.

| Tool | Arguments | Reply |
|---|---|---|
| `start_plan` | `goal` | `plan <id> started`, and the instructions of the prompt "Plan". Structured: `plan`, `goal`, `instructions`. The agent then sends the draft with `propose_plan` and this number. |

### The server of a conversation

- `kartaro mcp --talk <id>` has only the tools of the conversation. Kartaro gives this server to the agent with the name `kartaro-chat`.
- With the variable `KARTARO_TALK=<id>`, `kartaro mcp` has the tools of the conversation and all the others. Kartaro sets it only for Pi.

### The memory of a member

- `kartaro mcp` and `kartaro mcp-serve` read `KARTARO_MEMBER=<id>` at their start (M-44). Kartaro sets the variable for a member of a team (P-133). In the sandbox, the server outside reads it: the agent cannot select the member.
- The server has `my_memory` only when the member exists and is not archived. With a sandbox, the member must also be of the project of the agent. Else the tools and the replies are the same as with no variable.
- The member comes only from the variable. No tool has an argument for it, and no tool assigns or changes a member.
- A server with only the tools of a conversation (`--talk`) does not have `my_memory`. The agent has it on its own board server.
- A member that the human archives during the conversation gets an error from `my_memory`.
- `remember` is different: it suggests a note for the whole project and waits for the human.

## Structured output

Each tool declares an `outputSchema`. Each reply has two forms of the same data (M-29):

- `content`: the compact text. The table of the tools and the section [Reply format](#reply-format) describe it.
- `structuredContent`: a JSON object, for clients and scripts (code mode).

| Tool | Fields |
|---|---|
| `list_projects` | `projects`: `key`, `name`, `open`, `repos`, `current?` |
| `focus` | `id?` |
| `list_tasks` | `tasks` (task lines), `more?` |
| `get_task`, `next_task` | `task?` (full task), `memory?`, `review_history?` (`notes`, `suggested_before?`, `message`), `message?` (why there is no task) |
| `create_task`, `update_task`, `review_task` | `task` (task line) |
| `get_memory` | `project`, `notes`, `message?` |
| `my_memory` | `notes`: `id`, `note` |
| `get_plan` | `id`, `project`, `state`, `goal`, `decisions?`, `decisions_changed_by_human?`, `human_comment?`, `waits_on_plans?`, `tasks`, `unsent_changes?`, `proposal?` |
| `propose_plan_change` | `plan`, `revision`, `message` |
| `propose_plan` | `plan`, `task_count`, `message` |
| `ask_human`, `wait_for_decision` | `id`, `outcome` (`answered`, `timeout`, `left`, `no_question`), `answered_by?`, `answers?` (`header?`, `question`, `selected`, `other?`), `message?` |
| `ask_in_chat`, `wait_for_chat_answer` | `question`, `outcome` (`answered`, `declined`, `cancelled`, `timeout`), `answers?`, `message?` |
| `wait_for_tasks` | `tasks`: `id`, `from`, `to?`, `timeout?` |
| `remember` | `project`, `message` |
| `log` | `id`, `message` |

A task line has `id`, `status`, `title`, `priority?`, `tags?`, `owner?`, `human_only?`, `waits_on?`, `waits_on_plans?`, `waiting?`, `parent?`, `subtask_count?` and `comment_count?`. A full task adds the parts of the full text: `created_by`, `created_at`, `status_at`, `no_signal_since?`, `workflow?`, `plan?`, `blocks?`, `subtasks?`, `changes?`, `description?`, `files?`, `code?`, `steps?`, `comments?` and `log?`.

An absent field is empty, `false` or 0. The times are ISO 8601 in UTC. An error has no `structuredContent`.

```json
{"tasks": [{"id": "api#12", "status": "doing", "title": "Fix login", "priority": "P1", "tags": ["auth"], "owner": "claude-code"}], "more": 3}
```

## Reply format

This section describes the text.

Task line:

```
api#12 [doing] P1 Fix login  tags:auth  owner:claude-code
```

Extra parts, when they apply: `human-only`, `waits_on:api#3 (waiting)` (or `(ready)`), `parent:api#3`, `subtasks:2/5` (finished/total), `comments:3`.

`get_task` lists the subtasks of a parent in a `subtasks:` block, one line each: `- api#7 [doing] Write the token table`.

Full task (`get_task`, `next_task`): the task line, the creator and age, a line `in <status> for <age>` for the time in the current column, a line `No signal from <owner> for <age>` when the task is in `doing` and the lease is expired (2 h without a signal from the owner agent, [business-rules.md](business-rules/tasks.md#12-lease-signal-of-the-agent)), a line `blocks: api#5 (todo), api#7 (doing)` when tasks wait on it, a `changes:` block with the 5 most recent changes (one line each, newest first: `- status todo→doing by pi · 2h ago`), the description, the steps, then one line per comment. The `changes:` block is absent when the task has no changes. The steps block has the form `steps:` with `- [ ] text` for an open step and `- [x] text` for a done step. It is absent when the task has no steps.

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

## Examples

The replies below come from a real server, with a project `checkout` that has a plan and a memory.

### A task of a plan (`get_task`)

The first read of a task in a project ends with the memory. A task of a plan has its position in the plan, the goal and the decisions. When the plan has one branch (P-73), the line `plan branch` gives it and asks for `code` with `commits`. The structured content has `branch`.

When the plan has a shared branch (P-152), the line `plan branch` gives the destination branch (P-149). The card starts from it. After approval, the code of the card enters it. Send `code` with `branch` and this branch as `base`. Do not commit on it. The structured content has `branch`, `shared_branch: true` and the same text in `message`.

The final review card of a plan (P-154) has `plan_review: true`. Its text says that the diff is the whole plan. The answer uses `review_task`.

`get_task` and `next_task` show a `finished dependencies:` block for direct `waits_on` cards in `done` or `archived` (P-c144). Reviewers see the same block. Open dependencies stay in `waits_on` as references only.

Each result gives the reference, title, and last comment from the owner agent, if there is one. Review comments, questions and Kartaro comments do not count. The reply cuts a comment at 1 KiB and marks the cut. It lists up to 10 commits from the last code round, with short SHAs and subjects. It shows the number of commits it does not list.

The structured content has `task.dependency_results`. Each result has `id`, `title`, optional `comment` and `comment_cut`, and `commits` when there are commits. Each commit has `sha` and `subject`. `commits_more` gives the number of commits not listed, when greater than zero.

The task of a plan with one branch:

```
checkout#6 [doing] Write the integration tests of the intents endpoint  tags:payments,tests  owner:claude-code  waits_on:checkout#3,checkout#4 (ready)
created by human 2d ago
in doing for 22m
workflow: work by claude running
plan 1 · task 6 of 12. This is context: do only this task.
plan goal: Add Stripe payment intents to the checkout
plan decisions: - Use Stripe PaymentIntents. We do not use Checkout Sessions, because the web client owns the form.
- The idempotency key is the order ID.
- Webhooks are the only source of the final status. The client polls only to show progress.
blocks: checkout#11 (backlog)

finished dependencies:
- checkout#3 Add the intents table
  Author comment: The table has a unique index on the idempotency key.
  a12b345 Add the intents table
- checkout#4 Add the intents endpoint
  b23c456 Add the intents endpoint

steps:
- [x] Test the happy path
- [x] Test a declined card
- [ ] Test a duplicate idempotency key
- [ ] Test an expired webhook signature

Log:
- claude-code 19:25 The happy path and the declined card pass. The duplicate key returns a `500`: the unique index of the intents is missing.

memory of checkout (decisions of the human; follow them):
- Use `api.acme.dev` for the tests. Never run the tests against production.
- The `payments_v2` flag is in `src/config/flags.rs`. Ask before you change it.
```

### The work loop of an agent without a workflow

```
next_task { project: "checkout" }
→ checkout#31 [doing] P1 Add a retry to the Stripe webhook sender  tags:infra,payments  owner:codex
  created by human 0s ago
  in doing for 0s
  changes:
  - owner none→codex by codex · 0s ago
  - status todo→doing by codex · 0s ago

  The sender drops a webhook when Stripe answers 5xx. Retry 3 times with a backoff. The tests are in tests/webhooks.rs.

  memory of checkout (decisions of the human; follow them):
  - Use `api.acme.dev` for the tests. Never run the tests against production.
  - The `payments_v2` flag is in `src/config/flags.rs`. Ask before you change it.

log { id: "checkout#31", text: "Read the sender. The retry is in src/webhooks/send.rs." }
→ logged checkout#31

update_task { id: "checkout#31", comment: "Ring 0.17.12 fixes the advisory. I update Cargo.lock." }
→ checkout#31 [doing] P1 Add a retry to the Stripe webhook sender  tags:infra,payments  owner:codex  comments:1

ask_human { id: "checkout#31", timeout_s: 120, questions: [
    { header: "Backoff", question: "Which backoff do we use between the 3 retries?",
      options: [{ label: "1s, 4s, 16s" }, { label: "10s, 1m, 10m" }] },
    { header: "Alarm", question: "Do we send an alarm after the last retry?",
      options: [{ label: "Yes" }, { label: "No" }] }] }
→ checkout#31 answered by human:
  1. [Backoff] Which backoff do we use between the 3 retries? → 1s, 4s, 16s
  2. [Alarm] Do we send an alarm after the last retry? → Yes

  (no answer in the time:)
→ no answer after 120s; checkout#31 waits in awaiting_human; call wait_for_decision

update_task { id: "checkout#31", status: "review", comment: "Done. `cargo test` passes.", code: { commits: ["93ba57c"] } }
→ checkout#31 [review] P1 Add a retry to the Stripe webhook sender  tags:infra,payments  owner:codex  comments:2

  (the check command of the project fails:)
→ error: check failed (exit 101, 0 s):
  … the end of the output of the check command

list_tasks { query: "status:review", project: "checkout" }
→ checkout#13 [review] P1 Fix the race in the cart merge  tags:bug,cart  owner:claude-code  comments:5
  checkout#14 [review] P1 Reject coupons below zero  tags:bug,cart  owner:codex  comments:3
```

The claim of `next_task` is atomic: two agents never get the same card. `next_task` gives only a task in `todo` with no owner. An agent cannot change a task that another agent owns: `error: checkout#31 belongs to codex`. A commit that is not in the repository is refused: `error: unknown commit c3f10ab`.

### A plan

```
propose_plan { plan: "Add Stripe payment intents to the checkout",
  summary: "Use the payment_intents API. The flag payments_v2 stays off in this release.",
  tasks: [
    { title: "Add the payment_intents table", tags: ["payments"], priority: "P1", steps: ["Migration", "Model"] },
    { title: "Write the Stripe client", tags: ["payments"], waits_on: [1] },
    … ] }
→ plan 3 has 12 tasks and waits for the human

get_plan { plan: 3 }
→ … the draft with the changes and the comments of the human
```

### The memory

```
get_memory
→ memory of checkout (decisions of the human; follow them):
  - Use `api.acme.dev` for the tests. Never run the tests against production.
  - The `payments_v2` flag is in `src/config/flags.rs`. Ask before you change it.

remember { note: "Stripe webhooks need the raw body for the signature check." }
→ the note waits for the human in checkout
```

### The memory of a member

```
my_memory { add: "The tests of checkout need Redis." }
→ your memory:
  - [4] The human wants one commit for each card.
  - [9] The tests of checkout need Redis.

my_memory { change: { id: 9, note: "The tests of checkout need Redis 7." } }
my_memory { delete: 4 }
```

## Errors

A rule error returns a tool result with `isError: true` and only the text of the error (see [business-rules.md](business-rules.md)).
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
Each successful reply is compared with the output schema of its tool. It covers: `next_task` → `done` refused → `ask_human` with 2 questions (blocks, human answers) → bad questions refused → `ask_human` timeout → `wait_for_decision` → `review` → `create_task` → `list_tasks`, then `next_task` with a query, `wait_for_tasks`, the comments, the size of the tools and the schemas.
