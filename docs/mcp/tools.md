# Tools

Index: [mcp.md](../mcp.md).

## Tools

The profile of the server selects the board tools ([Tool profiles](server.md#tool-profiles)).
The tools that take the `id` of a card also accept the name `task`.
The tool `review_task` also accepts `decision` for `verdict`.
The schemas show only the correct names.
The rules of all the arguments are in [format.md](format.md).

### `list_projects`

Reply: One line per project.
`*` marks the project of the current repo.
Archived projects are not listed.

### `focus`

Reply: `the human is looking at <id>` when the human has a task dialog open in the GUI, or `no card open` (GUI closed, no socket or no card dialog).
A selected card on the board does not count.

### `next_task`

Arguments: `project?`, `query?`

Reply: Full task, `no task ready in <key>` (with a query: `no task ready in <key> for <query>`), followed by `; end your work` or `; you have <ids> in doing: continue`; `project '<key>' is archived`; `project '<key>' is paused by the human; no task` when the project is paused, or `project '<key>' is at its WIP limit (<doing>/<limit>)` when the project is at its WIP limit.

### `list_tasks`

Arguments: `query?`, `project?`, `limit?` (default 200, minimum 1)

Reply: One line per task, up to `limit` lines.
`limit: 0` gives `limit must be 1 or more`.
When the reply cuts the list, the last line is `... <N> more; add a query`.
`query` uses the [search syntax](../search.md).
`sort:` orders the list.
`is:mine` and `owner:me` mean the tasks owned by this agent.

### `get_task`

Arguments: `id`, `run?`, `since?`, `comments?`

Reply: Full task with description, attachments and comments.
The first task of each project in a connection (also from `next_task`) ends with the memory of the project.
During a review, it ends with the review notes of the other cards.
A card with an active or failed run of the workflow has the line `workflow: <rule> by <agent> <state>`.
A card from an issue has the line `issue: <url>`, and a card with a pull request has `pull request: <url> (<state>). The human pushes: do not push.` (`issue` and `pull_request` in the structured content).
A reviewer that reviewed the card before sends also `run`, its review run: the reply has a part with the changes since the code round that it read last ([below](flows.md#changes-since-the-last-review)).
An answer comment shows the value of each question.
A long thread is short: `comments` and `since` choose what to read ([Long threads](flows.md#long-threads)).

### `remember`

Arguments: `note`, `project?`

Reply: `the note waits for the human in <key>`.
Suggests a note for the memory of the project.
The coordinator uses [`coordinator_memory`](coordinator.md#coordinator_memory) with `project: true`, which writes with no approval.
When the server knows the conversation of the coordinator (Pi), `remember` does the same: `saved in the memory of <key>`.

### `get_memory`

Arguments: `project?`

Reply: The accepted notes of the project, or `the memory of <key> is empty`.

### `my_memory`

Arguments: `add?`, `change?` (`id`, `note`), `delete?` (ID)

Reply: Only for a member of a team, see [The memory of a member](examples.md#the-memory-of-a-member).
With no argument, it reads.
With one of them, it makes one change with no approval.
The reply is always the present list: `your memory:` and one line `- [<id>] <note>` for each note, or `your memory is empty`.
Two changes in one call are an error.

### `create_task`

Arguments: `title`, `description?`, `tags?`, `priority?` (`P0`–`P3`; empty = P2), `status?` (`todo`/`backlog`),
`waits_on?`, `steps?`, `parent?`, `project?`

Reply: The new task line.
`parent` makes the task a subtask, for example `api#3`.

### `update_task`

Arguments: `id`, `status?`, `comment?`, `title?`, `description?`, `tags?`, `priority?`, `waits_on?`, `steps?`,
`parent?`, `attachments?`, `code?`, `resolve_notes?`

Reply: The task line.
`resolve_notes` has the comment IDs of the line notes that the owner solved.
`parent` sets the parent task; an empty value removes it.
The task change and attachment rows commit together.
If a file fails, the task change does not commit.
`steps` replaces the whole list.
`attachments` adds local files (max 10 MB each).
`code` sends a code round, see [Code](flows.md#code).
`code` accepts an object or text with the JSON object of that code.

### `review_task`

Arguments: `id`, `verdict` (`approve`/`changes`; `decision` is an alias), `comment?`, `points?` (`file`, `line`, `end_line?`,
`severity` (`blocker`/`major`/`minor`), `text`), `run` (optional)

`changes` needs a `comment` or a point.

Reply: The task line.
For the reviewer agent that the workflow started.
Kartaro does not compare the agent name: without an active review run, the reply is `<id> has no active review run`.
`run` is the number of the run from the prompt; it is necessary when the card has more than one review run at work.
A `run` of another card, of an author, with a verdict or not active is an error.
`comment` is the summary.
Each point becomes a line note on the last code round, in the same transaction as the verdict.
A point whose file or line is not in the diff stays in the review comment as `file:line: text` and does not fail the call.
`severity` informs the human and the author: it never changes the verdict.
There are at most 200 points, and a range quotes at most 50 lines.
`approve` keeps the card in `review` for the human.
In an automatic project, Kartaro then merges the card.
`changes` moves it to `todo` while the project has review rounds left, after the other reviewers at work end.

### `propose_plan`

Arguments: `plan`, `summary?` (the decisions for all the tasks, at most 16 KiB), `tasks` (1–50: `card?`, `key?`, `title`,
`description?`, `tags?`, `priority?`, `steps?`, `waits_on?`, `member?`, `reviewers?`)

Reply: `plan <id> has <n> tasks and waits for the human`, or `waits for its review` when a reviewer reads the draft first.
For the agent that the human started with "Plan with agent…", or that has a number from `start_plan`.
Kartaro does not compare the agent name: the prompt gives the plan number.
A new call replaces the draft. `card` keeps a task of the last draft; a task with no `card` is new.
`waits_on` has card numbers or keys of tasks of the same call.
`member` is the name of an active member of the team that fits the task, with no difference of case; an unknown name is an error with the valid names.
`reviewers` is the exact list of names of reviewers of the project and of members; absent = the task follows the project, empty = no reviewer.
No card is created before the human approves.

### `review_plan` and `revise_draft`

The tools of the [review of a plan draft](../business-rules.md#code-merge-plans-requests).

### `propose_plan_change`

Arguments: `plan`, `id?`, `reason`, `operations` ([operations](format.md#operations-of-a-plan))

Reply: Send a proposal for an approved plan.
Give the reference of the card you own in `doing` as `id`.
Only the planner can omit it.
The tool returns the revision and does not wait for the human.

### `get_plan`

The reply also has the number of each card, the last review with its comments, and the answers to the planner.

Arguments: `plan`

Reply: The goal, the decisions, the draft with the changes of the human, the tasks that the human left out and the comments of the human.
Each task shows its card number (`[card 3]`), and `waits_on` has card numbers.
A task with a member of the team shows its name (`member:Ana`, structured `member`).
A task with its own reviewers shows them (`reviewers:Reviewer,Ana` or `reviewers:none`, structured `reviewers`); with no such field, it follows the project.
An approved plan shows the card references, states, and which cards can change.
It shows a pending or refused proposal and its human comment.
The line `waits for plans` gives the open plans that must finish first.

### `log`

Arguments: `id`, `text`

Reply: `logged <id>`.
Adds one short line to the work log of the task.
The log is append-only.
A line of the owner renews the lease.

### `ask_human`

Arguments: `id`, `questions` (1–4), `timeout_s?` (default 120, range 0–300; 0 = no limit), `run?` (only for a reviewer: the number of its run)

Reply: Blocks.
The answers, `no answer after <n>s; ...`, or `<id> left awaiting_human without an answer` when the human moves the task out of `awaiting_human`.
See [Questions](flows.md#questions).

For a question about a plan, the planner gives `plan` and not `id`. This applies to `wait_for_decision` too.

### `wait_for_decision`

Arguments: `id`, `timeout_s?` (default 120, range 0–300; 0 = no limit)

Reply: The answer of your last `ask_human`, at once when the human already answered.
Use it also after `ask_human` ended without the answer, for example when your client ended the call.
An answer also gives the status of the card and the next step.
Without an answer: `no answer after <n>s; <id> waits in awaiting_human; call wait_for_decision`.
When the human moves the task out of `awaiting_human` without an answer, the wait ends at once: `<id> left awaiting_human without an answer`.
When the task has no question comment (also a task that never asked), the wait ends at once: `<id> has no question to answer`.

### `wait_for_tasks`

Arguments: `ids`, `timeout_s?` (default 120, range 0–300; 0 = no limit)

Reply: Blocks until all the tasks change status, or the timeout.
One line per task: `api#7 doing→review` (status at the call → first new status, even if the task moves back) or `api#7 timeout, still doing`.
For a task in `done` or `archived`, the wait ends at once: `api#7 is done`.
An ID that does not exist gives `api#99 not found` before the wait.
A task that the human deletes during the wait gives an error with its ID.

## Details

The tool schemas define enum values for `create_task.status`, `update_task.status`, `review_task.verdict` and `review_task.points.severity`, and the size and range limits from `kartaro-core`.
A text limit above 1000 characters is not in the schema, but the core checks it.
An optional field has no `null` in the schema, but the server accepts it.
The schemas are small because a client can send them to the model in each session.
JSON Schema counts text in characters, and `kartaro-core` counts bytes: for text that is not ASCII, the core can refuse a text that the schema accepts.
Unknown fields are rejected (`additionalProperties: false`).
`priority` stays a string field and `code` stays a flat object in the schema.
`code` as text must be the JSON object; a bad text gives an error with an example.
A call with both `verdict` and `decision` is an error.
`timeout_s` above 300 is clamped to 300.

`tags` and `waits_on` replace the full list.
`waits_on` takes visible IDs (`api#3`).

In `list_tasks` and `next_task`, the MCP server replaces the token `is:mine` (and `owner:me`) with `owner:<agent name>`, the `clientInfo.name` of the handshake.
It replaces the token only, not a substring.
`-is:mine` negates the owner.
`get_task` and `update_task` do not use these terms.

`next_task` takes an optional `query` that limits the claim.
The filter runs before the claim rules.
A bad `query` gives an error and claims nothing.
When no task matches, the reply names the query.

An archived project is not in `list_projects`.
`create_task` in an archived project gives: `project '<key>' is archived`.

A paused project gives no task to `next_task`: the reply is `project '<key>' is paused by the human; no task` and the card does not change.
`update_task`, `ask_human`, `get_task` and comments continue.

A project at its WIP limit gives no task to `next_task`: the reply is `project '<key>' is at its WIP limit (<doing>/<limit>)` and the card does not change.
The limit counts all cards in `doing` of the project, of all agents.
`update_task` moves to `doing` continue above the limit.

`focus` opens `$KARTARO_HOME/gui.sock` and sends `focus`.
The GUI replies one line: the reference of the open task dialog, or an empty line.
When the socket is absent or the GUI is closed, the tool replies `no card open`.
Only an open task dialog counts: a card selected on the board, Settings, Help or the New card dialog give `no card open`.
