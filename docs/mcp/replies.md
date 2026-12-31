# Replies

Index: [mcp.md](../mcp.md).

## Structured output

Each tool declares an `outputSchema`.
Each reply has two forms of the same data:

- `content`: the compact text.
  The table of the tools and the section [Reply format](#reply-format) describe it.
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
| `coordinator_memory` | as `my_memory` |
| `answer_question`, `steer_task` | `task` (task line) |
| `manage_member` | `member?`, `question?`, `team` (`id`, `name`, `use_for`, `agent`, `reserve?`), `models` |
| `get_plan` | `id`, `project`, `state`, `goal`, `decisions?`, `decisions_changed_by_human?`, `human_comment?`, `waits_on_plans?`, `tasks`, `unsent_changes?`, `proposal?` |
| `propose_plan_change` | `plan`, `revision`, `message` |
| `propose_plan`, `decide_plan` | `plan`, `task_count`, `message` |
| `ask_human`, `wait_for_decision` | `id`, `outcome` (`answered`, `timeout`, `left`, `no_question`), `answered_by?`, `answers?` (`header?`, `question`, `selected`, `other?`), `message?` |
| `ask_in_chat`, `wait_for_chat_answer` | `question`, `outcome` (`answered`, `declined`, `cancelled`, `timeout`), `answers?`, `message?` |
| `wait_for_tasks` | `tasks`: `id`, `from`, `to?`, `timeout?` |
| `remember` | `project`, `message` |
| `log` | `id`, `message` |

A task line has `id`, `status`, `title`, `priority?`, `tags?`, `owner?`, `human_only?`, `waits_on?`, `waits_on_plans?`, `waiting?`, `parent?`, `subtask_count?` and `comment_count?`.
A full task adds the parts of the full text: `created_by`, `created_at`, `status_at`, `no_signal_since?`, `workflow?`, `plan?`, `blocks?`, `subtasks?`, `changes?`, `description?`, `files?`, `code?`, `steps?`, `comments?`, `log?`, `log_older?` and `message?`.
A comment with `cut` has only its start in `body`. `log_older` is the number of log lines that are not in `log`. `message` says how to read the other parts.

`plan` has `id`, `position`, `total`, `goal`, `goal_cut?`, `decisions?`, `branch?`, `shared_branch?`, `plan_review?` and `message`.
`message` is the text of the plan context. When `goal_cut` is `true`, it also says to read the full goal with `get_plan` and the number of the plan.

Each result in `dependency_results` has `id`, `title`, `work_summary?`, `work_summary_cut?`, `last_comment?`, `last_comment_cut?`, `commits?` and `commits_more?`.
`work_summary` is the last comment of the author before the first code round of the card.
`last_comment` is the last comment of the author, when it is another comment, or when there is no `work_summary`.
A `*_cut` field is `true` when its comment is cut at 1 KiB.
Each commit has `sha` and `subject`.
`commits_more` gives the number of commits not listed, when greater than zero.

An absent field is empty, `false` or 0.
The times are ISO 8601 in UTC.
An error has no `structuredContent`.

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

Full task (`get_task`, `next_task`), in this order:

- the task line.
- the creator and age.
- a line `in <status> for <age>` for the time in the current column.
- a line `No signal from <owner> for <age>` when the task is in `doing` and the lease is expired (2 h without a signal from the owner agent, [business-rules.md](../business-rules.md#tasks)).
- a line `blocks: api#5 (todo), api#7 (doing)` when tasks wait on it.
- a `changes:` block with the 5 most recent changes (one line each, newest first: `- status todo→doing by pi · 2h ago`).
- the description.
- the steps.
- then one line per comment.
The `changes:` block is absent when the task has no changes.
The steps block has the form `steps:` with `- [ ] text` for an open step and `- [x] text` for a done step.
It is absent when the task has no steps.

Each comment line starts with `#<comment id>`: `- #12 claude 3h ago: note text`.
An edited comment shows `(edited)` after the age: `- #12 claude 3h ago (edited): note text`.
An old comment can have one line that ends with `(cut)`: `- #12 claude 3h ago: Start of the text… (cut)` ([Long threads](flows.md#long-threads)).
A question or answer comment has `QUESTION` or `ANSWER` after the age.
A question comment lists its questions with `[options: ...]`.
An answer comment lists the value of each question, in the format of the reply of `ask_human`:

```
- #14 human 2m ago ANSWER:
  1. [Timeout] The session timeout is 15 min. What do we do? → Refresh token
  2. [Clients] Which clients get the change? → Web, iOS; other: also the CLI
```

When the task has work log lines, the reply ends with a `Log:` block, one line per entry in order: `- <author> <HH:MM UTC> <text>`, for example `- pi 14:02 make check: ok`.
A text with more than one line shows the next lines with an indent of two spaces, so that they do not look like new entries.
When the reply leaves out old lines, the block starts with `… <n> older lines`.

When the task has attachments, the reply has a `files:` block, one line per file: `- #<id> <local path> (<name>, <size>)`, for example `- #3 /Users/me/.kartaro/files/1700000000-0.png (shot.png, 120 KB)`.
The agent reads the local path.

Project line:

```
*api "API" open:4 repos:github.com/acme/api
```
