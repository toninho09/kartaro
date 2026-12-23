# Business rules

All rules are in `crates/core/src/service.rs` and `service_*.rs`. The GUI and the MCP server do not check rules.
An actor is `Actor::Human` or `Actor::Agent(name)`. The agent name is the MCP `clientInfo.name` (for example `claude-code`).
`Actor::agent(name)` validates the name. It removes the spaces at the ends and keeps the case. The name has 1 to 64 bytes of
letters, digits, `.`, `_` or `-`. `human` is the name of the human, in any case: an agent cannot use it.
Each write of `Service` checks the name of the actor before the transaction. The MCP server checks the name of the client
before each tool that needs it.

## 1. Claim (`next_task`)

1. Select tasks in `todo` of the project, with no owner, not human-only, not waiting, and with no active run of the workflow (rule 19). When the agent gives a `query`, the selection also matches the search filter.
2. Order by priority (no priority = P2), then by position.
3. Move the first task to `doing` and set the owner to the agent, in the same `IMMEDIATE` transaction. The claim sets `lease_at` (see rule 12).

A bad `query` gives the filter error and claims nothing.

A paused project gives no task (P-14). `Service::next_task` reads `paused` in the claim transaction and gives `Error::Paused`; the MCP replies `project '<key>' is paused by the human; no task`; the card does not change. `update_task`, `ask_human` and comments on a task of the paused project continue.

The claim does not expire. To take a task from an agent that stopped, a human moves it to `todo` (or uses "Release" in the palette). That clears the owner.

## 2. Question (`ask_human`)

- Only the owner can ask. The task must be in `doing`.
- One call asks 1–4 questions. Each question has an optional `header` (max 12 characters), the text, 0–4 options (`label` + optional `description`) and `multi_select`.
- Option labels are not empty and are unique in a question. `multi_select` needs 2 or more options.
- The questions are one `question` comment (`data` = questions JSON).
- The task moves to `awaiting_human`. The owner stays.
- An agent cannot move a task to `awaiting_human` with `update_task`. It must use `ask_human`.
- The owner agent can move the task out of `awaiting_human` with `update_task`. The open question then stays without an answer (M-20).

## 3. Answer (`answer`)

- Only the human answers (GUI). The task must be in `awaiting_human`.
- The answer has one item for each question: the selected labels and an optional "other" text.
- Each item needs a selected label or other text. A single-select question takes max 1 label. Labels must exist in the question.
- The answer is an `answer` comment (`data` = answers JSON, body = readable text). The human cannot answer the same question twice.
- The answer starts a new lease for the task owner.
- The task moves to `doing` with the same owner.
- `ask_human` blocks until the answer (default 120 s, max 300 s, 0 = no limit). On timeout, the task stays in `awaiting_human`.
- When the human moves the task out of `awaiting_human` without an answer, `ask_human` and `wait_for_decision` end at once with no answer.
- When the task has no `question` comment (the human moved the card to `awaiting_human`, or the agent never asked), `wait_for_decision` ends at once with no answer (M-19).
- `wait_for_decision` returns the first `answer` after the last `question`.

## 4. Finish

- An agent can move a task to `done` or `archived` only if the project has `agents_can_finish = true`.
- The default is `false`. Then the error is: `agents cannot finish tasks in project '<key>'; use status review`.
- Humans can always move a task to any status.

## 5. Create

- Agents create tasks only in `backlog` or `todo`. Other statuses give: `agents create tasks only in backlog or todo`.
- An agent moves a card from `backlog` to `doing` only when the human asks for it (P-49). Kartaro does not check this: `next_task` takes only cards in `todo`, but `update_task` permits the move.
- `created_by` keeps the name of the creator (`human` or the agent name).

## 6. Dependencies (`waits_on`)

- A task waits while one of its `waits_on` tasks is not finished (`done`/`archived`).
- A parent task also waits while one of its subtasks is not finished (rule 18, P-30).
- `next_task` skips waiting tasks. An agent cannot move a waiting task to `doing`.
- The rule also applies when one `update_task` adds a dependency and moves the task to `doing`. The write fails and nothing changes.
- The GUI dims waiting cards.
- A task cannot wait on itself. The dependencies cannot form a cycle. A parent waits on its subtasks, so a subtask cannot wait on its parent, directly or through other tasks. The check runs for a new `waits_on` and for a new `parent`, also in `create_task`.

## 7. Events

Every write adds an event in the same transaction (see [architecture.md](architecture.md#event-feed)).

## 8. Projects

- An archived project is not in `list_projects` (Service and MCP) and not in the sidebar. Its tasks stay in the database.
- `next_task` and task lists without a project ignore the tasks of archived projects. A list of the project itself (`list_tasks` with its project) still returns its tasks.
- `resolve_project` still returns an archived project.
- A new task in an archived project gives: `project '<key>' is archived`.
- `delete_project` needs `force = true` when the project has tasks: `project '<key>' has tasks; delete the tasks first`. Agents cannot delete projects: `agents cannot delete projects`. Delete removes the repositories and the tasks (`ON DELETE CASCADE`) and the files of their attachments and of the copies of their code images.
- A paused project gives no new task to the agents (P-14). Only a human pauses or resumes: an agent gives `agents cannot pause or resume a project`. `set_paused` records the event `project.paused`.
- `set_project_icon` accepts a name of `PROJECT_ICONS` or an empty string (G-59). Another name gives `unknown project icon '<name>'`. The event is `project.updated`.
- `set_project_color` accepts a value of `PROJECT_COLORS` or an empty string (G-62). Another value gives `unknown project color '<color>'`. The event is `project.updated`.

## 9. Comments

- Only `note` comments can be edited or deleted. `question` and `answer` comments do not change: `question and answer comments cannot be changed`.
- A human can edit or delete any `note` comment, also a note of an agent. An agent can edit or delete only its own `note` comments: `comment <id> belongs to <author>`.
- There is no time limit.
- An edit sets `comments.edited_at` to the time of the edit. A delete removes the row. Each edit and delete records an event (`comment.updated`, `comment.deleted`).
- The comment text cannot be empty and has the limit of 16 KiB.

## 10. Task history

- `update_task` records one row in `task_changes` for each changed field: `status`, `priority`, `tags`, `owner`, `title`, `parent`, `agent` and `code` (a new code round). Description and `waits_on` are not recorded.
- `create_task` does not record a row.
- `toggle_tag(actor, reference, tag, on)` adds one tag (`on` is `true`) or removes one tag. It reads the tags and writes them in one transaction (rule 2), so a change of the tags that starts at the same time is not lost. The tag has the same clean-up as `update_task`. More than one tag in the call gives `give one tag`. When the task has the tag already (or does not have it), the task does not change and no event is recorded.
- The rows are in the same transaction as the event (rule 7).
- The values are text for display: status as `todo`, priority as `P1` or `none`, tags as `api, ui` or `none`, owner as the name or `none`.
- `task_detail` returns the changes, newest first. `get_task` shows the 5 most recent changes. The task dialog shows all changes.

## 11. Steps

- A task has a checklist: a list of steps with `text` and `done`. `create_task` and `update_task` set the list as a whole (`steps`). An empty list clears the steps.
- A task has at most 500 steps. There is no other validation.
- Steps are not in the task history (`task_changes`, A-14).
- `list_tasks` and `task_detail` return the steps.

## 12. Lease (signal of the agent)

- A task has `lease_at`: the time of the last signal from the owner agent. `next_task` sets it at the claim.
- The lease renews on each write of the owner agent on the task: `update_task` (also with a comment), `ask_human` and `log`. A write of another agent or of the human does not renew it.
- `heartbeat(actor, reference)` renews `lease_at` and records the event `task.heartbeat`. No MCP tool calls it (M-30). Only the owner agent sends it; another actor gives `only the owner can send a heartbeat for <id>`.
- The lease expires after `LEASE_SECS` = 7200 s (2 h) without a signal: `lease_expired(lease_at, now)` is `now - lease_at > LEASE_SECS`. The GUI, the sounds and `get_task` use this one function. An expired lease is only a warning, and only for a task in `doing`: the card shows a clock icon and `get_task` shows the line `No signal from <owner> for <age>`. Nothing moves by itself. The human uses Release (move to `todo`) to take the task.

## 13. Work log

- A task has a work log: short lines of what was done, separate from the comments (P-16).
- A human and an agent add a line with `add_log(actor, reference, body)`. The author is stored in each line (`author_kind` and `author`).
- The log is append-only. No one edits or deletes a line. A deleted task deletes its lines (`ON DELETE CASCADE`).
- A line has the comment rules: `check_comment` (not empty, at most 16 KiB). An agent follows the comment rules of `update_task`: any agent adds a line to any task.
- `add_log` runs in one `IMMEDIATE` transaction and records the event `task.log`. A line of the owner agent renews the lease (rule 12).
- `logs(task_id)` and `task_detail` return the lines, oldest first.

## 14. WIP limit for doing

- A project has `wip_limit`: the maximum number of cards in `doing`. 0 = no limit (P-17).
- The count is all cards in `doing` of the project, of all agents.
- Only a human sets the limit with `set_wip_limit(actor, key, limit)`. An agent gives `agents cannot change the WIP limit`. A negative value gives `WIP limit cannot be negative`. The write is one `IMMEDIATE` transaction with the event `project.wip_limit`.
- At the limit (`doing >= wip_limit > 0`), `next_task` gives no card: `Service::next_task` counts the cards in `doing` in the claim transaction and gives `Error::WipLimit`; the MCP reply is `project '<key>' is at its WIP limit (<doing>/<limit>)`. `update_task` moves to `doing` continue above the limit.
- The board shows the `doing` column header in amber when `doing >= wip_limit`, with the tooltip `WIP limit <n>`.

## 15. Attachments

- A file attached to a task is in the `attachments` table (`comment_id` is NULL) and in the `files/` directory next to the database (P-19).
- `add_attachment(actor, reference, path)` copies the file to `files/` with a unique name and records the display name, MIME type (from the file extension), size and file name. The row has no path: the path is `files/` next to the database, so the human can move the data directory. Any file type is accepted, up to `MAX_ATTACHMENT_BYTES` = 10 MB. A larger file gives `attachment is larger than 10 MB`. A missing file gives `cannot read <path>: ...`. The write is one `IMMEDIATE` transaction with the event `attachment.added`. An attachment of the owner agent renews the lease (rule 12), as a line of the work log.
- `add_attachment_bytes(actor, reference, name, mime, bytes)` stores clipboard data with the same rules.
- `delete_attachment(reference, attachment_id)` removes the row and the file. Any human or agent can delete. An attachment of another task or a missing ID gives `no attachment <id> in <reference>`. The write is one `IMMEDIATE` transaction with the event `attachment.deleted`.
- `task_detail` returns the attachments, oldest first. `file` is the path of the file in `files/` next to the database. `get_task` shows a `files:` block with one line per attachment: `- #<id> <path> (<name>, <size>)`.
- In the MCP server, `update_task` with `attachments` adds the files to the existing attachments. No MCP tool deletes an attachment (M-30).
- In the task dialog, a pasted or dropped file is attached and its Markdown reference goes into the description or the comment box: `![name](path)` for an image and `[name](path)` for another file.

An update with attachments commits the task change and attachment rows in one transaction. If an attachment fails, the task change does not commit.

## 16. Code review

- `update_task` with `code` adds a code round to the task (M-21): the round number, the author, the branch and base or the commit list, the files with their counts, and the patches. A round is an edit: the owner rule applies. The history line is `code round <n>`, in the event of the update (`task.updated`, or `task.moved` when the status changes in the same call).
- In a project with at least one linked repo, an agent move to `review` needs a round sent after the last time the task left `review`. Else the error is: `<id> needs code: send code with commits, or branch and base, or none: true`. `code` with `none: true` skips the rule. A human move is free.
- A line note is a `note` comment with the round, the file, the line, the side (`old` or `new`) and the quoted line. A note can be on many lines (G-82): it has the first line and its side too, and quotes all the lines, at most 50 (`a line note quotes at most 50 lines`). The notes of one update save in the same transaction, at most 200 (`too many line notes; the limit is 200`). A note body has the comment limit.
- In the GUI, a line note saves at "Add note" (G-81). "Request changes" needs a comment, or a line note of the human with `created_at >= status_at` of the task (added since the task entered `review`).
- In a project with a check command, an agent move to `review` also needs a passed check (rule 17).
- **Changes since the last round** (P-58): Kartaro calculates them when the round comes, because the old commits can go away after a rebase. After a rebase, git makes the last round again on the new base, so the changes of other cards do not show. There are none when this gives a conflict, when the commits are not one chain, when an old commit is not there, with git older than 2.40, or when the last round is from before P-58.
- **State of a line note** (P-58): open or resolved. The human resolves a note and opens it again. An agent resolves the notes of the card that it owns, also in the call that takes the card. Else the error is `only the owner of <id> can resolve its notes`, or `only the human can open a note again`. An open note does not stop the approval.
- `code_patches(round_id)` gives the combined patch and the patch of each commit, for the diff view.
- A round also keeps a copy of each image of the commits (M-22): the new version only (the version in the last commit; a deleted image gives the version before). An image is a file with an `image/*` MIME type from its extension. The copy goes to `files/` with the attachments. Limits: 5 MB for one image, 20 MB for all the images of one round. An image past a limit keeps only its counts ("not shown"). Rounds sent before M-22 have no copy. `delete_task` and `delete_project` also remove these files.

## 17. Check command

- A project has `check_command` (empty = no check) and `check_timeout_s` (default 300) (P-29).
- Only a human sets them with `set_check(actor, key, command, timeout_s)`. An agent gives `agents cannot change the check command`. A time limit out of 1 to 3600 gives `the check time limit must be 1 to 3600 seconds`. The write is one `IMMEDIATE` transaction with the event `project.check`.
- `kartaro mcp` runs the check when an agent moves a task into `review` with `update_task`, and the update does not send `code` with `none: true`. The command runs as `sh -c <command>` in the folder of the agent (the folder of `kartaro mcp`). The server does not hold the database lock while the check runs.
- Fail (exit code not 0, or the time limit): the card does not move. The work log gets one line from the agent: `check failed (exit <code>, <n> s)` or `check timed out after <n> s`, and the last 40 lines of the output. The reply to the agent is `error: ` and the same text.
- Pass: the update continues. The latest code round of the task keeps the run time (`check_secs`). `get_task` shows `check passed (<n> s)` on the round line. The card in Review shows a check mark next to the line counts.
- `Service::update_task` refuses an agent move to `review` without a passed check: `<id> needs a passed check`. Only the MCP server runs the check. The check does not run when the task belongs to a different agent, or when the move needs code (rule 16). A human move skips the check.

## 18. Subtasks

- A task has an optional `parent` in the same project (P-30). There is one level: a subtask cannot have subtasks, and a task with subtasks cannot get a parent.
- Humans and agents set `parent` with `create_task` and `update_task`. An agent follows the edit rules (owner, human-only). An empty value in `update_task` removes the parent.
- A parent waits while a subtask is not finished (rule 6). Nothing moves by itself.
- `delete_task` of a parent also deletes its subtasks and their files. Each subtask records `task.deleted`.
- `task_detail` returns the subtasks. The search term `parent:<id>` gives the subtasks of a task.

## 19. Workflow

A workflow starts agents when cards move (P-32). The rules are in `crates/core/src/service_workflow.rs`. `crates/core/src/dispatch.rs` starts the processes.

**Rules of a project.** Each rule is on or off and has an agent, a mode (terminal in Kartaro or headless) and a prompt. All rules are off by default. A rule with no prompt uses the default prompt of `config.toml` at the time the agent starts (G-112).

| Rule | It starts an agent for a card that is |
|---|---|
| `work` | in `todo`, and did not come from `review`. A card that waits starts when its last dependency finishes. |
| `changes` | in `todo`, and came from `review`. |
| `review` | in `review`, and came there after the human turned the rule on. |

- The state of the card decides, not the event. Thus a card that moved while Kartaro was closed starts later.
- A card gets one run for each entry in a column. A move by an agent also counts as an entry.
- The order is: priority, then `review`, `changes`, `work`, then the board order.
- `claim_run` checks the card and saves the run in one transaction. The board and `kartaro work` cannot start the same card. A card has one active run at most. `next_task` skips a card with an active run.
- A human-only card does not start. For `work` and `changes`, a card with an owner does not start.

**A card stays in the queue**, with the reason, when:

| Cause | Reason text |
|---|---|
| The project is paused | `the project is paused` |
| The project has no folder | `link the repository folder first` |
| The card waits on other cards | The list of the cards |
| The card used all its runs since the last move by a human | `run limit (<n>/<max>); move the card to start again` |
| The card is at its budget (P-55) | `card budget ($5.10/$5.00); move the card to start again` |
| The project is at its budget of the day (P-55) | `day budget (2.2M/2.0M tokens)` |
| The agent is at its usage limit (P-56) | `claude: usage limit until 17:40` |
| All the slots are in use | `waits for a free slot` |
| The project is at its WIP limit (`work` and `changes`) | `WIP limit (<doing>/<limit>)` |
| Worktrees: the code of a dependency is not in the base branch | `merge <branch> first` |
| Worktrees: the base branch was deleted | `the base branch <name> does not exist` |
| The conversation to continue is open (P-61) | `waits for the terminal of claude to close` |

**States of a run**

| State | Meaning |
|---|---|
| `starting` | The run has a slot. The process has 30 s to start. |
| `running` | The process runs. A headless agent that continues after the process of its run was killed also counts. |
| `waiting` | The process ended and the card is in `awaiting_human`. The run keeps its slot, because the folder can have unfinished changes. |
| `queued` | The human answered, or clicked "Continue", "Start over" or "Try again", or the run waits for a usage limit (P-56). The same run starts again when a slot is free. |
| `done` | The card went to `review`, `done` or `archived`, or the reviewer gave its verdict. For a headless run, the process ended too: until then the run stays `running` and keeps its slot (P-51). For a terminal run, the slot is free, also when the CLI stays open. |
| `failed` | The process ended before that. The run does not start again alone. Only a human starts it again. |
| `cancelled` | The human stopped the run or moved the card out of its column. A headless process gets `SIGTERM`. When a process of its group still works after `stop_grace_s` (1 to 300 seconds, default 10), Kartaro sends `SIGKILL` (P-50). The slot is free at the cancel. A terminal stays open. |

**Budget** (P-55). `card_cost_cents`, `card_tokens`, `day_cost_cents` and `day_tokens` of the workflow; 0 = no limit. The tokens are the input and the output, without the cache.

- At a limit, the agents at work continue and no new one starts. So the use can go above the limit.
- The budget of a card counts its runs and "Run agent" after the last move by a human. The budget of a day counts all the conversations of the project that started today, in the local time.
- Only the workflow and the schedules stop. "Run agent" and the plans continue, because the human starts them. A run that the human started again also continues.
- The use is known only when the process ends. Codex, Antigravity CLI and Gemini CLI give no cost, so they need the limit in tokens. Cursor CLI and a custom agent give nothing: use `max_runs` and the time limit.

**Usage limit of a CLI** (P-56, P-60). `crates/core/src/quota.rs`. When a headless agent ends at a usage limit, Kartaro reads the time of the reset:

| CLI | Source | The limit is for |
|---|---|---|
| Claude Code | The last answer of the conversation | The account |
| Codex | The end of the last turn and the full window (`rate_limits`) in the conversation | The account |
| Pi | The last answer of the conversation, only with a ChatGPT account | The model |
| OpenCode 2 | The end of the last turn in its database. OpenCode 1 has no such record | The model |
| Antigravity CLI, Gemini CLI | The output: `Resets in 3h32m38s`, `quota will reset after 16h03m18s` | The model |
| Cursor CLI | The output. It has only a date, so the run waits until the next day | The model |

- Kartaro reads the output only when the agent failed, and only the text of the last start.
- With no known time, the run fails as before. A custom agent always does.

- The run goes to `queued` and starts again 1 minute after the reset, in the same conversation. No other agent with the same limit starts before, in all the projects. A limit for a model stops only the agents of this CLI with the same model.
- In a shared folder, the run keeps its slot: the folder can have unfinished changes. In a worktree, the slot is free.
- "Start now" on the run, or "Continue" on another run with the same limit, removes the limit.
- An agent of a schedule fails with the same text and does not start again (rule 23).

**Quiet agents and the time limit** (P-57).

- A headless run of the workflow is quiet when its log, its conversation and its card have no write for `quiet_minutes` (`config.toml`, default 15, 0 = never). The board shows a mark and sends one notification. The run continues: a long build also looks quiet.
- `max_minutes` of the workflow (default 120, 0 = no limit, at most 1440) stops a headless agent of the workflow or of a schedule. The run fails with `stopped after <n> min (time limit)` and its slot is free.
- A workflow that was saved before the default (P-62) and has no limit keeps no limit. A project that never saved its workflow gets the default, also for its schedules.
- The time while the card is in `awaiting_human` does not count.

**Conflicts between cards** (P-59). `crates/core/src/conflicts.rs`. In a project with worktrees, Kartaro compares the branches of the cards in `doing`, `awaiting_human` and `review`, at most each 30 s. A strong warning: git cannot merge the two branches. A weak warning: the cards change the same file, also with no commit. Nothing is blocked.

**Conversations** (P-39). `crates/core/src/session.rs` has the arguments and the files of each CLI. The table `agent_sessions` has the conversations of the runs, the plans and "Run agent".

- A run that starts again continues its conversation when Kartaro knows its ID: after an answer of the human and after "Continue". The agent gets the prompt `continue`. "Start over" makes a new conversation, with the prompt of the rule and `resume`.
- Claude Code, Pi, Gemini CLI and Cursor CLI: Kartaro selects the ID at the start and checks at the end that the file exists. OpenCode, Antigravity CLI and Codex: Kartaro looks for a conversation in the same folder that started in the first 10 minutes. With none or more than one, no ID is saved.
- A custom agent, and a command that selects a conversation itself or does not start with the CLI cannot continue. They show "Try again", which starts over.
- When the command changed so that the agent cannot continue, the run fails: `the agent cannot continue its conversation; start over`.
- A failed plan continues in the same way, with the prompt `plan_continue`. "Ask for changes" with a closed terminal also continues the conversation.
- **Changes in the same conversation** (P-61). `keep_conversation` of the workflow, on by default, also in the projects from before this option. A new run of the rule `changes` continues the last conversation of the author of the card: a run of `work` or `changes`, or "Run agent". It never continues the conversation of the reviewer.
  - The agent gets the prompt of the rule `changes`, in the mode of the rule.
  - The run gets a new conversation when the ID is not known, the folder is different, or the command cannot continue. With worktrees, a conversation of "Run agent" does not fit.
  - While the process of the conversation is open, the card waits: `waits for the terminal of claude to close`. This is the last check. When no other cause holds the card, the board closes the terminal in Kartaro. Kartaro does not stop a "Run agent" that is headless or in another terminal app: the card waits for its end.
  - The old run or "Run agent" cannot continue the conversation anymore. The use of the new run is only its own part.
- "Run agent" on a task saves its conversation too (P-45), in all the modes. When the agent ends, the task shows "Continue". It opens the conversation in a terminal in Kartaro with no prompt, in the folder of the first start and with the current defaults of the CLI. A task keeps only its last conversation of "Run agent". The script of the run calls `kartaro session-end <id>` at the end. A closed terminal stops the script and the agent before this call. Then the GUI saves the end, or the dispatcher does it when the process in `runs/session-<id>.pid` does not run. "Run agent" of a project saves nothing.

**Agent of a card** (P-41). `Workflow::agent_for` selects the agent and its options (profile, model, effort) of a new run:

1. The agent that the human selected on the card.
2. The first row of "Agents by card" whose tag and priority match. A card with no priority is P2.
3. The agent of the rule. For `changes` with `keep_conversation` on, the agent of the rule `work` (P-63). The saved agent of `changes` stays and applies again when the option is off.

- The rule `review` always uses its own agent and options.
- A `changes` run that continues a conversation (P-61) keeps the agent and the options of the author. When the human selected the same CLI on the card, the options of the card apply. When the human selected another CLI, the run uses it with a new conversation.
- Only a human changes these values. An existing run keeps its agent, also after "Start over".
- A project has at most 20 rows. A row needs a tag or a priority. A model, an effort and a profile are one word each.

**Defaults of the agents** (P-44). `config.toml` has the default agent and, for each CLI, a profile, a model and an effort. `Config::resolve` fills the empty parts at the start of a run, a plan or "Run agent":

1. An empty agent becomes the default agent. A hidden or missing default agent becomes the first visible agent.
2. A choice with a profile gets no default, because the profile can have its own model.
3. In a choice without a profile, an empty model and an empty effort get the defaults of the CLI. The default profile applies only when the profile, the model and the effort are all empty.
4. A value that stays empty gives no argument: the CLI decides.

- A run and a plan save the result. A later change of the defaults does not change them, also after "Continue" and "Start over".
- A **profile** is an agent that the user made in the CLI, for example the agent `review` of OpenCode. Claude Code, Antigravity CLI and OpenCode have profiles. The profile needs permission for the tools of Kartaro, else a reviewer cannot send its verdict.
- OpenCode 1 starts a different agent when it does not know the profile or when it is a subagent. A workflow run then fails with the reason. OpenCode 2 gives its own error.

`with_choice` in `crates/core/src/session.rs` puts the options in the command. An option replaces the same option of the command.

| CLI | Profile | Model | Effort |
|---|---|---|---|
| Claude Code, Antigravity CLI | `--agent` | `--model` | `--effort` |
| Codex | No | `--model` | `-c model_reasoning_effort=` |
| Gemini CLI | No | `--model` | No |
| Pi | No | `--model` | `--thinking` |
| Cursor CLI | No | `--model` | `--model '<model>[effort=<effort>]'`; it needs a model |
| OpenCode 1 | `--agent` | `--model` | `--variant`, only headless |
| OpenCode 2 | `--agent` | `--model` | `--model <model>#<effort>`, only headless; it needs a model |

- OpenCode updates itself, so Kartaro asks its version at each start. In a terminal, OpenCode 2 takes a profile or a model only with `opencode mini`, so Kartaro uses it then.
- When the CLI cannot take an effort in the mode of the run, the run starts without it.
- A command can have the fields `{agent}`, `{model}` and `{effort}`. A custom agent needs them. A field without a value, or a value that the command cannot take, stops the run with the reason.

**Use** (P-40). `crates/core/src/usage.rs` reads the tokens and the cost of a conversation when its process ends, or when the card is done and the CLI stays open.

| CLI | Tokens | Cost |
|---|---|---|
| Claude Code | Yes, with subagents | Yes. A process that was killed gives no cost |
| Pi | Yes | Yes |
| OpenCode | Yes, with subagents | When the model has a price |
| Codex, Gemini CLI | Yes (not tested) | No |
| Antigravity CLI | Yes, with subagents | No |
| Cursor CLI, custom | No | No |

- The numbers of a continued conversation replace the old ones. "Start over" makes a new conversation, which adds to the run.
- The work time goes from the start of the process to the end of the run. When the process died and nobody saw it, that part of the time is not known. A plan has no work time of its planner.
- "Back from review" counts each move of a card from `review` to `todo` for the agent of its last run that is not a review.
- "Run agent" and the agents of the schedules count too (P-52). The terminals of the user do not count.
- **Costs of a project** (P-52): the sum of all its conversations. The use stays when the card, the plan, the schedule or an old start of a schedule is deleted. It goes away with the project.
- The use of a card is its runs and "Run agent". The use of a plan is its planner and the use of its cards.
- A conversation counts on the day of its start, also when it continues later. `+` after a number: some conversations do not have it.

**Review.** `review_task(actor, reference, verdict, comment)` needs an active `review` run on the card: `<id> has no active review run`. The reviewer does not own the card.

- `approve`: the comment is saved and the card stays in `review`. A human approves.
- `changes`: the comment is saved. The card goes to `todo` when the `changes` rule is on and the project has review rounds left. Else it stays in `review`.
- The rounds count from the last move by a human. The default is 0: the reviewer only comments.

**Concurrency** (one choice for each project): one agent at a time (default), or many agents in the same folder, or one git worktree for each card. `max_parallel` (1 to 16, default 2) is the limit for the last two. The agents of the schedules (rule 23) use the same slots. `max_runs` is 1 to 100 (default 5). `review_rounds` is 0 to 20.

**Worktrees** (P-33): the folder is `worktrees/<key>-<number>` in the data folder, and the branch is `kartaro/<key>-<number>`. A new branch starts at the base branch of the workflow (`base_branch`; empty = the `HEAD` of the repository). When the card is in `done` or `archived` and the process ended, Kartaro removes the folder. The branch stays, unless a merge asked for its deletion (rule 20). A folder with changes that have no commit stays, and the work log gets one line. The files that git ignores (for example `.env`) go away with the folder.

Only a human changes the workflow, or starts and stops a run: `agents cannot change the workflow`, `agents cannot start or stop a run`.

## 20. Merge of a card

A card in `review` with a branch of the workflow can merge when a human approves it (P-34). `crates/core/src/merge.rs` runs git. `crates/core/src/service_merge.rs` has the rules.

- The human selects the target branch and the type: a merge commit or a squash. The project keeps the last choice.
- `git merge-tree` calculates the result with no change to a folder. It needs git 2.38 or newer. With a conflict, nothing changes.
- When a folder has the target branch open, `git merge --ff-only` updates it there. Git refuses when it would replace a local change. Else only the branch moves. A target that moved at the same time gives an error, and the human tries again.
- Kartaro does not push. The merge runs no commit hooks and does not sign the commit. When a folder has the target branch open, git runs the `post-merge` hook of the repository there.
- `finish_merge` saves the merge and moves the card to `done` in one transaction. When the code is already in the target, there is no new commit, and the card only goes to `done`. Thus the human can approve again after a crash.
- **Check** (P-42): when the project has a check command, it runs on the merged code before the target moves. `crates/core/src/merge_check.rs` has the steps:
  1. Git makes the merge commit in no branch.
  2. The worktree of the card gets this commit, the command runs, and the worktree goes back to its branch. Changes in the folder that git does not ignore go to `git stash`: they can be from the check, or from a user or an agent that worked there at the same time. When the worktree does not exist or has another branch, the check uses a temporary folder in `merges/`. Kartaro removes this folder and its changes after the check.
  3. When the check passes, the target moves. When the target got a new commit during the check, the merge starts again, three times at most.
  4. When the check fails, nothing changes. The human can send the card to `todo` with the output in a comment, or merge anyway. The history of the card shows `check passed` or `check failed`.
  - The check does not run again when the code of the merge is the code that passed on the way to `review`, or when the target already has the code.
  - The human can stop the check. While it works, no agent starts for the card and the worktree stays.
  - `merges/<key>-<number>.lock` has the folder to restore. After a crash, the next step of the dispatcher restores it. Changes in the folder go to `git stash`.
  - The dispatcher deletes these entries of `git stash` after `merge_stash_days` (default 7; 0 = never), at its start and each hour (P-50). It knows them by their message, `kartaro: changes during the check of a merge`. The other entries stay.
- After a conflict, the human can send the card to `todo` with a comment that lists the files. The `changes` rule then starts the agent.
- The deletion of the branch occurs after the worktree goes away, and only when the branch has no newer commit.
- When a card has more than one merge of the same branch, only the last merge decides the deletion of the branch. The older merges do not delete it.
- A dependency is merged when its branch, or its saved merge commit, is in the base branch.
- Undo does not revert a merge. A move to `done` in another way does not merge.

| Cause | Error text |
|---|---|
| The card is not in `review` | `<id> is not in review` |
| The card has an active run | `an agent still works on <id>` |
| The worktree has changes with no commit | The dialog says so and does not merge. |
| An agent merges | `agents cannot merge a card` |
| A merge of the card works already | `a merge of <id> works already` |
| The target moved three times during the check | `<target> changed during the check; try again` |

## 21. Plan with an agent

A human gives a goal, and an agent writes a draft of the cards (P-35). `crates/core/src/service_plan.rs` has the rules.

- Only the human starts, changes, approves, discards or starts again a plan. The states are `planning`, `ready`, `approved`, `discarded` and `failed`.
- The agent sends the full draft with `propose_plan`. Each new draft replaces the last draft of the agent, while the plan is `planning` or `ready`.
- A draft has 1 to 50 cards. `waits_on` has positions in the list, from 1. The texts, the tags and the priorities follow the rules of a new card.
- The draft is not on the board. The approval creates all the cards and their dependencies in one transaction, in `todo` or `backlog`. Thus no agent claims a card before its dependencies exist.
- The human can add, change, remove, reorder and leave out cards before the approval. When a card goes away or is left out, the other cards do not wait for it.
- The database keeps the changes of the human apart from the draft of the agent (P-36). A card can have no title while the human writes. The approval checks all the rules.
- The human asks for changes: the draft with the changes and the comments goes to the agent, which reads it with `get_plan`. The comments then leave the draft of the human. A second request before the answer also has the comments of the first one. The next draft of the agent replaces the changes of the human. The cards that the human left out stay out. When the human changed something after the request, those changes stay until the human takes the new draft.
- `was` gives the old position of a card in the draft that the agent got. A card without `was` is the old card with the same title, or a new card.
- The progress of a plan comes from its cards and is not saved (P-38). A plan is finished when all its cards are in `done` or `archived`. A deleted card does not count. A plan that was approved before 0.5.0 has no link to its cards, so it is not in the list of plans.
- A plan has a summary: the decisions for all the cards, at most 4 KiB (P-37). The agent writes it and the human can change it. A new draft without a summary keeps the last text.
- The approval keeps the final cards and the summary in the plan, and each card keeps its plan and its position. `get_task` shows the goal (1000 characters), the summary and the position. Cards of plans from before 0.5.0 have no plan.
- A card with no description gives a warning on the page. The human can still create it.
- When the terminal closes before the first draft, the plan is `failed`. The same occurs for a plan that is `planning` when the app starts.

| Cause | Error text |
|---|---|
| The plan is in a different state | `plan <n> is <state>` |
| The draft has no card or too many | `a plan has 1 to 50 tasks` |
| A position does not exist | `task <n>: waits_on <x> is not a position in the plan` |
| The cards wait for each other | `these tasks wait in a cycle: <positions>` |
| The decisions are too long | `summary is larger than 4 KiB` |
| `was` does not exist in the last draft | `task <n>: was <x> is not a position in the last draft` |
| An agent starts, changes, approves or discards a plan | `only the human can start, change, approve or discard a plan` |

## 22. Memory of a project

The memory is a list of short notes that each agent of the project reads (P-43). `crates/core/src/service_memory.rs` has the rules.

- An agent suggests a note with `remember`. The note waits for the human, and no agent sees it. The human accepts it, changes it or discards it.
- A note of the human is in the memory at once. Only the human changes or deletes a note.
- The first task of a project that an agent reads in a connection ends with the memory. `get_memory` reads it again.
- "Save to memory" on an answered question makes a note from the question and the answer.
- The suggestions of an archived project do not show.

| Cause | Error text |
|---|---|
| The text is empty | `the note is empty` |
| The text is too long | `a note has at most 1000 characters` |
| The project has a note with the same text | `the memory has this note already` |
| 20 suggestions wait | `20 notes wait for the human; do not suggest more now` |
| The accepted notes are larger than 8 KiB | `the memory is full (8 KiB); delete or shorten a note` |
| An agent changes or deletes a note | `only the human can change the memory; suggest a note` |

## 23. Schedules of a project

A schedule creates a card or runs an agent at set times (P-47). `crates/core/src/schedule.rs` has the types and the times. `crates/core/src/service_schedule.rs` has the rules. Only a human changes, starts or stops a schedule: `agents cannot change the schedules`.

**Action**
- Card: a title, a description, tags, a priority, an agent, and `todo` or `backlog`. The workflow then handles the card as any other card.
- Agent: a prompt and an agent (empty = the default agent). The agent is headless, has no card and works in the folder of the project.

**Time**, in the time zone of the machine:
- One time. The schedule then goes off. A new time turns it on again.
- Days of the week and a time.
- Each 1 to 8760 hours, from a start that the human selects (P-48). The times count from this start: a late start, or "Run now", does not move them. The start can be in the past. The hours are real hours: when the clocks change, the time of day moves.
- A cron expression with 5 fields: minute, hour, day of the month, month, day of the week (0 and 7 = Sunday). A field has `*`, numbers, `1-5`, `*/15` or a list. With a limit in both day fields, one match is sufficient. An expression with no date in the next 5 years is an error.

A local time that does not exist (daylight saving time) moves forward. A local time that occurs two times starts one time.

**Start**
- The dispatcher of the board and of `kartaro work` starts the schedules. When neither runs, nothing starts.
- `fire_due` checks the time and saves the next time in one transaction. Two processes cannot start the same time.
- More than 5 minutes late: with "Start late" (`catch_up`), the schedule starts one time, for all the missed times. Without it, the start is `skipped`.
- A card of an earlier start is not in `done` or `archived`, or the last agent still works: the start is `skipped`, unless the schedule permits an overlap (`overlap`). A deleted card counts as finished. A second agent of the same schedule does not go in the queue.
- "Run now" also works when the schedule is off. It does not change the next time. It gives an error when the last card or agent is not finished and `overlap` is off.
- A paused project gets cards, but starts no agents. After the pause, the rule for a late start applies. An archived project starts nothing.

**Agents**: an agent of a schedule uses a slot of the workflow (rule 19, "Concurrency"), and starts before the cards. It does not need a rule of the workflow. The exit code 0 is `done`, and another end is `failed`. A failed agent does not start again alone.

**History**: each schedule keeps its last 50 starts, and the starts whose card is open. A deleted schedule loses its history. Its cards stay. A schedule with an agent at work cannot be deleted.

## 24. Storage

`clean_up(actor, days)` deletes old content (P-53). Only the human can do it: `agents cannot clean up`. `cleanup_preview(days)` gives the same numbers and deletes nothing.

- **Cards**: the cards in `archived` for more than `days` days, in all the projects, with their subtasks, comments, code rounds and files. A card stays when a subtask is not old or not archived, when a run is active, when its worktree exists, when its merged branch waits for the delete, or when its parent or a card that waits on it is not finished.
- **Files**: the files in `files/` that no card uses, and the scripts, logs and locks in `runs/` of the agents that ended. A file that changed in the last hour stays.
- **Events**: the last 5,000 stay. Then `VACUUM` gives the space of the database back.
- The costs of a project stay (P-52). The deleted cards stay in the daily backups for up to 7 days. The files of the attachments are in no backup.

**Limit**: `storage_limit_mb` in `config.toml`. When the data folder is larger, the board shows a message at its start and each day. It deletes nothing. The worktrees do not count: the cleanup cannot remove them. The service log counts, and it limits its own size (A-29).

## Other rules

- An agent can edit a task with no owner, subject to the human-only rule.
- An agent can add a dependency to its own task in Doing.
- A work log line from an agent marks the task as unread.
- A linked repository keeps its local folder (`project_repos.path`, A-21). The GUI and `kartaro project link` save the folder at the link. `kartaro mcp` saves its folder when the repo has no folder. "Run agent" uses the first saved folder that exists.
- A repository cannot link to a second project. Linking it to the same project does not change the link and records no event.
- A project key is case-insensitive in task references and in the search terms `project:` and `id:<key>#<number>`.

| Rule | Error text |
|---|---|
| An agent cannot change a task that another agent owns. It can still add a comment. | `<id> belongs to <owner>` |
| An agent cannot take a human-only task. | `<id> is for humans only` |
| Moving a task to `todo` or `backlog` clears the owner. | — |
| An agent that moves a task to `doing` becomes the owner. | — |
| Agents cannot delete tasks. | `agents cannot delete tasks; use status archived or review` |
| Title cannot be empty. | `title cannot be empty` |
| `update_task` needs at least one change. | `nothing to change` |
| Comment body limit is 16 KiB. | — |
| Title and description limit is 16 KiB. | `title is larger than 16 KiB`, `description is larger than 16 KiB` |
| Each tag has at most 64 bytes. | `tag '<tag>' is longer than 64 bytes` |
| A task has at most 500 steps. | `a task has at most 500 steps` |
| Priority must be P0, P1, P2 or P3. | `unknown priority 'P4'; use P0, P1, P2 or P3` |
| A date in the search must exist in the calendar. | — |
| An agent name cannot be empty. | `agent name cannot be empty` |
| An agent name has at most 64 bytes. | `agent name is too long (max 64 bytes)` |
| An agent name has only letters, digits, `.`, `_` and `-`. | `agent name '<name>' has invalid characters; use letters, digits, '.', '_' and '-'` |
| An agent name is not `human`. | `agent name '<name>' is reserved` |
| The parent is in the same project. | `the parent must be in project '<key>'` |
| A task is not its own parent. | `a task cannot be its own parent` |
| A subtask cannot have subtasks. | `<id> is a subtask; a subtask cannot have subtasks` |
| A task with subtasks cannot get a parent. | `<id> has subtasks; a task with subtasks cannot have a parent` |
| An agent move to `review` needs a passed check (rule 17). | `<id> needs a passed check` |
| The dependencies of a task cannot form a cycle. | `<id> already waits on <id>` (the task that closes the cycle, then the task you change) |
