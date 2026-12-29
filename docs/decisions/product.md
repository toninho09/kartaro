# Product and workflow decisions

## P-01 — Kanban for humans and agents, with a native GUI

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: Make a kanban board like [kanzo](https://github.com/emanuele-em/kanzo). Use a native GPUI GUI, not a web UI. The board is the interface between AI agents and humans.
- **Reason**: Performance is a requirement. MCP is part of the core from the start.

## P-02 — macOS only in v1

- **Date**: 2026-12-19 · **Status**: Changed by G-95
- **Decision**: v1 supports only macOS.
- **Reason**: Smaller scope. Notifications and the GPUI platform code are tested on one OS.
- **Consequence**: `mac-notification-sys` and `gpui_platform` macOS code. No Linux or Windows build.

## P-03 — Seven fixed columns

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: The columns are fixed: `backlog`, `todo`, `doing`, `awaiting_human`, `review`, `done`, `closed`. Users cannot add columns.
- **Reason**: Agents need a stable workflow. `awaiting_human` shows the tasks where an agent waits for a person.

## P-04 — The answer returns the task to the same agent

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: When an agent asks a question, the task goes to `awaiting_human` and keeps its owner. When the human answers, the task goes back to `doing` with the same owner.
- **Reason**: The agent that asked has the context to continue.

## P-05 — `agents_can_finish` per project

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: Each project has the flag `agents_can_finish`, default `false`. With `false`, only a human moves tasks to `done` or `closed`. Agents stop at `review`.
- **Reason**: A human approves the work by default. Trusted projects can allow agents to finish.

## P-06 — Agents create tasks in `backlog` or `todo`

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: Agents can create tasks, but only in `backlog` or `todo`. The task records its creator.
- **Reason**: Agents can split work, but they cannot skip the queue.

## P-07 — v1 scope

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: v1 has the task core, dependencies (`waits_on`), GitHub-style search and a CLI.
- **Reason**: These are necessary for an agent work loop. Other kanzo features wait.

## P-08 — Share mode not in v1

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: No share mode (kanzo `share on`/`join`) in v1. All writes record events with a cursor, so a later HTTP transport can serve the same feed.
- **Reason**: Keep v1 small, but do not block the feature.

## P-09 — License

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: MIT OR Apache-2.0.

## P-10 — Delete a task

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: The task panel has a "Delete" button. It needs two clicks. Only humans delete (`Service::delete_task`). No CLI command.
- **Reason**: The user asked that all work is possible in the GUI with the mouse.

## P-11 — Project key from the name in the GUI

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: The "New project" dialog asks for the name first. The name is required in the GUI. The GUI suggests the key as a slug of the full name: lowercase ASCII words joined with `-`, accents removed ("Public API Gateway" → `public-api-gateway`). The user can change the key.
- **Reason**: The user asked for it and chose the full slug and a required name.
- **Consequence**: The CLI does not change: `kartaro project add <key> [--name]` still takes the key, and the name is optional there.

## P-12 — Rename a project

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: `rename_project` changes only the name of a project. The key does not change, so task IDs (`key#n`) stay the same. The GUI has a Name field and "Save" in Settings. The CLI has `kartaro project rename <key> <name>`. The MCP server has no rename tool.
- **Reason**: A wrong name is easy to fix. Agents do not need to change project names.

## P-13 — Archive and delete a project

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: An archived project leaves the sidebar and `list_projects` (Service and MCP) always. Its tasks stay. `next_task` and task lists across all projects ignore archived projects. `resolve_project` still returns an archived project. `create_task` in an archived project gives `project '<key>' is archived`. `delete_project` needs no tasks, or `--force`; only a human deletes a project. The GUI Settings has "Archive"/"Unarchive", "Delete project" with two clicks, and an "Archived projects" list with "Unarchive". The CLI has `project archive <key> on|off` and `project delete <key> [--force]`.
- **Reason**: An old project does not fill the sidebar. Its tasks are not lost. A project with tasks needs a clear second step to delete.

## P-14 — Pause the agents of a project

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: A project has `paused` (`projects.paused`, default 0). A paused project gives no new task: `Service::next_task` reads `paused` in the claim transaction, so a pause also stops the claims that start after it; it gives `Error::Paused` and the MCP replies `project '<key>' is paused by the human; no task`; the card does not change. An agent that has a task can still use `update_task`, `ask_human` and comments on that task. Only a human pauses or resumes the project; an agent gives `agents cannot pause or resume a project`. `Service::set_paused(actor, key, value)` runs in one `IMMEDIATE` transaction and records the event `project.paused`. The GUI header has a pause button (Pause when active, Play when paused, tooltips "Pause agents" / "Resume agents"), the palette has "Pause agents in <project>" and "Resume agents in <project>", and the sidebar project row shows a pause icon in place of the letter.
- **Reason**: A human stops the agents for one project with one click, without closing the project or stopping the running work.

## P-15 — Lease of the claim

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: A task has `tasks.lease_at`, the time of the last signal from the owner agent (migration 9; NULL when there is none). `LEASE_SECS` = 7200 (2 h). The lease is set at the claim (`next_task`) and renews on a write of the owner agent on the task (`update_task`, a comment, `ask_human`) and on `heartbeat`. `heartbeat(actor, reference)` renews only for the owner agent and records the event `task.heartbeat`; the MCP reply is `lease of <id> renews for 2h`. An expired lease (`signal_age(now) > LEASE_SECS`) only warns, and only while the task is in `doing`: the card shows a warning-colored clock icon with the tooltip `No signal from <owner> for <age>`, and `get_task` adds the line `No signal from <owner> for <age>`. Nothing moves by itself; the human uses Release.
- **Reason**: A session that stops leaves a card in doing with no sign. The warning shows it, and a long task can renew the lease.

## P-16 — Work log of a task

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: A task has a work log: short lines of what was done, separate from the comments (table `work_log`, migration 10). A human and an agent write a line with `Service::add_log(actor, reference, body)`; each line stores its author (`author_kind`, `author`). The log is append-only: no edit and no delete. A line uses the comment rules (`check_comment`: not empty, at most 16 KiB); an agent writes by the comment rules of `update_task`. `add_log` is one `IMMEDIATE` transaction with the event `task.log`; a line of the owner agent renews the lease (P-15). `get_task` shows all lines at the end in a `Log:` block as `- <author> <HH:MM UTC> <text>`. The MCP tool is `log(reference, text)` (`logged <id>`); the CLI command is `kartaro log <id> <text>`; the task dialog shows a "Log" section after Activity with a field and "Add log". **Changed by G-81**: the task dialog only shows the log; the GUI does not write it.
- **Reason**: The human sees the steps of the work without reading a large comment. Separate lines stay short and in order.

## P-17 — WIP limit for doing

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: A project has `wip_limit`, the maximum number of cards in `doing` (migration 11; 0 = no limit). The count is all cards in `doing` of the project, of all agents. Only a human sets it with `Service::set_wip_limit(actor, key, limit)`: an agent gives `agents cannot change the WIP limit`, a negative value gives `WIP limit cannot be negative`; the write is one `IMMEDIATE` transaction with the event `project.wip_limit`. At the limit (`doing >= wip_limit > 0`), `next_task` gives no card: `Service::next_task` counts `doing` in the claim transaction and gives `Error::WipLimit`; the MCP replies `project '<key>' is at its WIP limit (<doing>/<limit>)`; `update_task` moves to `doing` continue above the limit. The board shows the `doing` column header in amber when the project is at the limit, with the tooltip `WIP limit <n>`. Settings has the "WIP limit for doing" number with "Save".
- **Reason**: Ten agents in `doing` at the same time cost tokens and do not go faster. The limit stops new claims and shows that the project is full.

## P-18 — Filter ranges with `..`

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: A filter value `a..b` is an inclusive range on `created`, `updated`, `id`, `priority` and `comments`. The date end `<b>` covers the whole day (`created_at < <b> + 86400`). An open side is accepted: `..3` (up to 3) and `3..` (from 3). `..` with no side is an error. An operator and a range together (`comments:>1..3`) is an error.
- **Reason**: A date range such as a week or a month is one term, not two terms with an operator on each side. The inclusive ends match what the user reads.

## P-19 — Images and attachments

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: An attachment belongs to a task (`attachments` table, migration 13; `comment_id` is NULL). Any file type is accepted, up to 10 MB. `Service::add_attachment(actor, reference, path)` copies the file to `files/` next to the database with a unique name and records the path, name, MIME type (from the extension), size and time; the event is `attachment.added`. `Service::add_attachment_bytes` does the same for clipboard data. Any human or agent removes an attachment with `Service::delete_attachment(reference, attachment_id)`: the row and the file go; the event is `attachment.deleted`. `task_detail` lists the attachments; `get_task` shows a `files:` block with `- #<id> <path> (<name>, <size>)`; the agent reads the local path. In MCP, `update_task` with `attachments` adds paths to the existing list and `delete_attachment(id, attachment_id)` removes one. In the GUI, pasting or dropping an image or file on the description or the comment box adds the attachment and inserts `![name](path)` for an image or `[name](path)` for another file at the cursor in that field; the task dialog shows the attachments with thumbnails and "Delete".
- **Reason**: The human shows a screenshot to the agent and the agent reads the file. A separate list with local paths keeps the text short, and the Markdown reference shows the image where the user wrote it.

## P-20 — No cycle in the dependencies

- **Date**: 2026-12-20 · **Status**: Accepted
- **Decision**: `update_task` rejects a `waits_on` list that makes a cycle. The error is `<id> already waits on <id>`: the task that closes the cycle, then the task you change. The write fails and nothing changes. `create_task` has no check: a new task has no task that waits on it.
- **Reason**: A cycle stops each task of the cycle with no way to finish them from the board. The user asked to reject the cycle with an error.

## P-21 — Text limits of a task

- **Date**: 2026-12-20 · **Status**: Accepted
- **Decision**: The title and the description of a task have the limit of the comments: 16 KiB. Each tag has at most 64 bytes. A task has at most 500 steps. `create_task` and `update_task` reject a value above the limit, and the write fails with nothing changed.
- **Reason**: The task had no limit on these fields. The user chose the limit of the comments for the texts, 64 bytes for a tag and 500 steps.

## P-22 — Rule 6 uses the dependencies of the same write

- **Date**: 2026-12-20 · **Status**: Accepted
- **Decision**: `update_task` gives `check_agent_move` the new `waits_on` list when the write changes it. An agent cannot move a task to `doing` in a call that adds a dependency that is not finished. The error is `api#1 waits on api#2` and the write changes nothing.
- **Reason**: Before, the rule read the dependencies in the database. An agent could add an open dependency and move the task to `doing` in one call. Rule 6 must be true after each write.

## P-23 — A date in the search is a whole day

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: In `created:` and `updated:`, a date is a whole day (UTC). `=` and `<=` include the day. `>` starts at the next day. `<` and `>=` use the start of the day. The year is 1 to 9999.
- **Reason**: Decision of the human after a code review. Before, `<=DAY` did not include the day, but `=DAY` did.

## P-24 — `kartaro list -p all`: a project with the key `all` wins

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: `kartaro list -p all` lists the project with the key `all` when it exists. Else it lists all active projects. `--all` always lists all active projects.
- **Reason**: Decision of the human after a code review. The behaviour does not change; this records the rule.

## P-25 — Code review of a task in Kartaro

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: A task can have code rounds (M-21). The human reads the diff in the task dialog and writes notes on lines (G-80). A note saves at "Add note" (G-81). "Request changes" needs a comment, or a line note of the human added since the task entered `review`. The human cannot change the code. `kartaro code <id>` sends a round from the current folder as the human.
- **Reason**: Decision of the human (grill of 2026-12-21). Before, the human opened the repo in another tool to read the diff of a task.

## P-26 — The README is the showcase of the project

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: `README.md` shows the main features of Kartaro with the screenshots of `docs/images`, static badges (license, platform, Rust channel) and one picture for the dark theme and one for the light theme (`prefers-color-scheme`). The README has no decision IDs.
- **Reason**: The README was a summary of v1. A user who opens the repository must see the features at once: the code review, the questions of the agents, the control of the human. The user chose the scope (README, guide, index, review of the gaps) and static badges only.

## P-27 — `docs/guide.md` is the user guide

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: `docs/guide.md` shows the main flows step by step: the install, a project, an agent, a task, the work loop, an answer, a review, the control, the daily use, and a table of problems and fixes. The reference docs (`gui.md`, `mcp.md`, `cli.md`, `search.md`, `business-rules.md`) stay the source of the details. The guide links to them and quotes their error texts.
- **Reason**: The reference docs describe the parts, not the flows. A new user needs the order of the steps. One source for the details prevents two texts that disagree.

## P-28 — The reference docs keep the decision IDs

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: The reference docs keep the decision IDs (`P-xx`, `M-xx`, `A-xx`, `G-xx`, `T-xx`). The review of the documentation closes only the gaps between the docs and the code. It does not change the style of the docs.
- **Reason**: Each ID connects a rule to its date and its reason in `docs/decisions/`. The user did not choose a full rewrite of the reference docs. The README and the guide, for new users, have no IDs.

## P-29 — A check command blocks an agent move to review

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: A project has `check_command` and `check_timeout_s` (default 300, range 1 to 3600). Only a human sets them (GUI Settings, `kartaro project check`). `kartaro mcp` runs the command with `sh -c` in its folder when an agent moves a task into `review` with code (not `none: true`). Fail or time limit: the move fails, the agent gets the last 40 lines of the output, and the work log gets one line. Pass: the latest code round keeps the run time (`check_secs`). `Service::update_task` refuses an agent move to `review` without a passed check. A human move skips the check.
- **Reason**: Decision of the human (2026-12-21). The human wants to review only code that passes the checks of the project. The MCP server runs in the folder of the agent, with the code of the agent, so it runs the check and not the GUI.

## P-30 — Subtasks with one level; the parent waits on them

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: A task has an optional `parent` in the same project (`tasks.parent_id`, migration 23). One level only: a subtask cannot have subtasks. A parent waits while a subtask is not finished (rule 6); nothing moves by itself. Delete of a parent deletes its subtasks (`ON DELETE CASCADE`, and `delete_task` removes their files and records their events). Humans and agents set `parent`; the edit rules apply. The search term `parent:<id>` gives the subtasks.
- **Reason**: Decision of the human (2026-12-21). Agents and humans split large tasks. One level keeps the board and the rules simple.

## P-31 — The status `closed` is now `archived`

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: The last status is `archived` (label "Archived") in the database, MCP, the CLI and the search (`status:archived`). Migration 24 changes the tasks and the status history, and makes the status triggers again. The input accepts only `archived`; `closed` gives `unknown status`. Only the load of `config.toml` accepts `closed` (a serde alias), and the load changes `status:closed` in the saved filters to `status:archived`. Without the alias, an old `config.toml` becomes `config.toml.bad` and the user loses the settings.
- **Reason**: Decision of the human (2026-12-21). The last column is an archive of old cards, not a second Done.

## P-32 — Workflow: a card that moves starts an agent

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: Each project has three rules: `work`, `changes` and `review` ([rule 19](../business-rules/workflow.md#19-workflow)). Each rule selects the agent, the mode and the prompt. The board and `kartaro work` start the agents. The state of the card decides, not the event. A failed run does not start again alone. The moves of agents also start runs, with a limit for each card that starts again at a move by a human. A reviewer can send a card back for the number of rounds of the project (default 0). A human gives the final approval.
- **Reason**: Decision of the human (2026-12-21). The human moves cards and does not start each agent. The decision by state also covers the moves while Kartaro was closed, and the event feed is pruned.

## P-33 — A git worktree for each card

- **Date**: 2026-12-21 · **Status**: Changed (P-34 adds the merge and the deletion of the branch)
- **Decision**: The concurrency of a project is one agent at a time (default), many agents in the same folder, or one worktree for each card. Kartaro makes the folder and the branch `kartaro/<key>-<number>`. In `done`, it removes the folder and keeps the branch; it does not merge and does not use `--force`. A card does not start while the branch of a dependency is not merged. Rule 10 of `AGENTS.md` (no worktrees) is for the development of Kartaro, not for this function.
- **Reason**: Decision of the human (2026-12-21). Agents that work at the same time need separate folders. Without the merge check, an agent works without the code that it depends on.

## P-34 — Merge of the branch when the human approves

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: A human can merge the branch of a card in review. The human selects the target and the type (merge commit or squash). A conflict changes nothing, and the human can send the card back to the agent. The branch is deleted by default. The workflow has a base branch for new worktrees. Kartaro does not push. This changes P-33: Kartaro now merges, and it deletes a branch when the human asks.
- **Reason**: Decision of the human (2026-12-22). With worktrees, each approved card needed a merge by hand, and the next cards waited for it. `git merge-tree` finds a conflict before a file changes.

## P-35 — Plan with an agent, with a draft

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: The human gives a goal, and an agent in a terminal writes a draft of the cards. The board gets the cards only after the human approves the draft. All the cards are created in one transaction. There is no headless mode.
- **Reason**: Decision of the human (2026-12-22). To write each card by hand is slow. With the workflow on, a card in Todo starts an agent, thus the human must see the plan first.

## P-36 — The changes of the human in a plan stay

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: Kartaro saves the changes and the comments of the human in a draft, apart from the draft of the agent. A request for changes sends that draft to the agent. The next draft replaces the changes only when the agent got all of them. The human can leave out cards.
- **Reason**: Request of the human (2026-12-22). The changes were lost when the dialog closed, and the agent did not know them.

## P-37 — The cards of a plan know the plan

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: A plan has a summary with the decisions for all the cards. The approval keeps the final draft in the plan and the position of each card. `get_task` shows the goal, the summary and the position. A card with no description gives a warning, not an error.
- **Reason**: Request of the human (2026-12-22). A different agent does each card, and it did not know the goal or the decisions of the conversation.

## P-38 — Tab "Plans" with the progress

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: Each project has the tab "Plans" next to the board. An approved plan stays there and shows its real cards in stages. The progress comes from the cards; no state of the progress is in the database.
- **Reason**: Decision of the human (2026-12-22). A plan disappeared after the approval, so nobody could see how far the goal was. A saved state can differ from the cards.

## P-39 — An agent continues its conversation

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: Kartaro saves the conversation ID of each agent that the workflow or a plan starts. After a stop, "Continue" starts the CLI in the same conversation and "Start over" makes a new one. An answer of the human also continues the conversation. Claude Code and Pi get an ID from Kartaro. For OpenCode, Antigravity CLI and Codex, Kartaro finds the ID in the files of the CLI. It saves an ID only when exactly one conversation fits. A failed continue does not start a new conversation by itself.
- **Reason**: Decision of the human (2026-12-22). An agent that stopped lost all that it knew. A real test (2026-12-22) continued Claude Code, Pi, OpenCode and Antigravity CLI. A wrong conversation is worse than a new one. The files of the CLIs are internal, so Kartaro only reads them and works without them.

## P-40 — The time, the tokens and the cost of the agents

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: Kartaro reads the use of each conversation of the workflow and the plans from the files of the CLI. The card, the plan and the view "Agents" show it. Input, output and cache are separate. The cost is only what the CLI reports. Missing numbers show as "not reported" or with a `+`.
- **Reason**: Decision of the human (2026-12-22). Nobody could see what a card or an agent costs. The cache is most of the tokens, so one sum would be misleading. An own price table gets old. A continued conversation has cumulative numbers, so the new numbers replace the old ones.
- **Change** (2026-12-22): P-52 adds the total of a project, and counts "Run agent" and the agents of the schedules.

## P-41 — The agent for each card

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: The list "Agents by card" of a project selects an agent and a model by tag, by priority, or by both. The first row that matches wins. The human can also select the agent and the model of one card, and this choice wins. The choices are for the author (`work` and `changes`), not for the reviewer. Each stage also has a model. Only a human changes these values.
- **Reason**: Decision of the human (2026-12-22). A small card does not need the most expensive model. The value decides which command runs on the computer of the human, so an agent must not change it. A model that the command cannot take stops the run, because a run with a different model would be a surprise.

## P-42 — The check before a merge

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: Before a merge, the check command of the project runs on the merged code. A failure stops the merge. The human can send the card back to the agent or merge anyway. The check runs in the worktree of the card, not in a new folder.
- **Reason**: Decision of the human (2026-12-22). Two cards can pass alone and fail together. The target branch must not move before the result is known. A new folder has no build files, so a check there is slow or fails.
- **Change** (2026-12-22): Changes in the worktree after the check go to `git stash`. Before, `git reset --hard` and `git clean` removed them. A user or an agent CLI that is still open can edit the folder during the check, and that work was lost.

## P-43 — The memory of a project

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: Each project has short notes that all its agents read. An agent suggests a note, and the human accepts, changes or discards it. The human can also write a note. A note has at most 1000 characters and the memory at most 8 KiB.
- **Reason**: Decision of the human (2026-12-22). Agents asked the same questions again. A wrong note goes to all the agents, so the human accepts each one. The limits keep the token cost low.

## P-44 — The defaults, the profile and the effort of the agents

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: Settings has a default agent, and a profile, a model and an effort for each CLI. The plan, the stages of the workflow, "Agents by card" and the card can select other values. "Run agent" uses only the defaults. A run saves its values at the start. The lists of the models come from the CLI, and the custom agent has an optional list of the user.
- **Reason**: Decision of the human (2026-12-22). A model name is for one CLI only, so one default for all the CLIs has no use. The human wants to send the reviews to an agent that they made in OpenCode. Such a profile can have its own model, so the default model must not replace it.

## P-45 — Continue the conversation of "Run agent"

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: Kartaro saves the conversation of "Run agent" on a task. After the agent ends, the task shows "Continue", which opens the conversation in a terminal in Kartaro and sends no prompt. The task keeps only the last conversation. Its use does not count in the usage of the agents.
- **Reason**: Request of the human (2026-12-22). A closed terminal lost the conversation. The human started this agent, so the human writes the next message. The script of the run saves the end, because Kartaro does not see the process in an external terminal. The script does not trap signals: a trap kept the agent alive after its terminal closed. The dispatcher finds a script that stopped with its process ID.
- **Change** (2026-12-22): The use of "Run agent" counts (P-52).

## P-46 — Cursor CLI

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: Cursor CLI is an agent of Kartaro, with the binary `cursor-agent`. Its installer also makes the name `agent`, which is too general. Kartaro selects the ID of a conversation (`--new-session-id`) and continues it with `--resume`. The effort goes into the model: `'<model>[effort=high]'`. "Connect" writes `~/.cursor/mcp.json`, because the CLI has no `mcp add`. The headless command has `--trust`, but not `--force`.
- **Reason**: Request of the human (2026-12-22). Without `--trust`, a headless run stops in each new folder, for example a worktree. `--force` allows all the commands: only the user can decide that, in Settings → Agents.
- **Consequence**: In a headless run, Cursor CLI refuses the tools that its permissions do not allow. The guide shows the permission for Kartaro. Kartaro does not show the tokens and the cost of Cursor CLI.

## P-47 — Schedules of a project

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: A schedule creates a card or runs a headless agent with no card ([rule 23](../business-rules/projects.md#23-schedules-of-a-project)). The time is one time, days of the week, an interval or a cron expression. A late start and an overlap are options of each schedule. An agent of a schedule uses a slot of the workflow. A paused project gets cards, but no agents. Only humans change the schedules.
- **Reason**: Request of the human (2026-12-22), who selected these rules. The dispatcher of the workflow already looks at the board at short intervals, so no new process is necessary.
- **Consequence**: Nothing starts when the board and `kartaro work` are closed. The time and the cost of these agents are not in "Usage".
- **Change** (2026-12-22): The use of the agents of a schedule counts (P-52), for the starts after this change.

## P-48 — An interval has a start

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: A schedule each N hours counts from a start that the human selects, not from the last start. Migration 38 uses the next start of the old schedules as their start.
- **Reason**: The human could not select the time when an interval starts. With a fixed start, a late start does not move the next times.

## P-49 — Rules after the review

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: The text of the human replaces the text of an agent when both change the same field of a card. The worktree of a finished card goes away with the files that git ignores. An agent can move a card from `backlog` to `doing` when the human asks for it.
- **Reason**: Decision of the human (2026-12-22), after a review of the code found these cases. The code did this already.

## P-50 — The end of a cancelled agent and the old stash entries

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: Kartaro kills a cancelled headless agent that does not end in 10 seconds. Kartaro deletes the changes that the check of a merge put in `git stash` after 7 days. The human can change the two times in Settings → Agents, or in `config.toml` (`stop_grace_s`, `merge_stash_days`).
- **Reason**: Decision of the human (2026-12-22). An agent that ignores `SIGTERM` worked for ever. The stash entries had no end.
- **Consequence**: The slot is free at the cancel, so another agent can start before the old process ends. This time is now short.

## P-51 — A headless run keeps its slot until its process ends

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: A headless run is `done` only when its card is complete and its process ended. A terminal run does not change: its slot is free when the card is complete.
- **Reason**: Decision of the human (2026-12-22). The agent can still write in the folder after its last move of the card, and the next agent started in the same folder.
- **Consequence**: An agent that does not end keeps the next card and the merge of its card waiting. The human stops it in the view "Agents" (G-120).

## P-52 — The costs of a project

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: Each project has the total time, tokens and cost of all the agents that Kartaro started: the workflow, the plans, "Run agent" and the schedules. The tab "Costs" and `kartaro costs` show it. The cards on the board, the cards of a plan and the list of the plans show their cost. The use stays in the total when the card, the plan or the schedule is deleted. There is no limit and no warning.
- **Reason**: Decision of the human (2026-12-22). A total without "Run agent" and the schedules is less than the real cost. Kartaro deletes the old starts of a schedule, so their use must not go with them. Some CLIs do not report a cost, so a limit is not reliable.
- **Consequence**: The CLI gives only the total of a conversation, so all its use counts on the day of its start. There is no list by model: a conversation does not save its model.

## P-53 — Cleanup of old content and a size limit

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: Settings → Storage deletes the cards that are archived for more than 30, 90 or 180 days, the files that no card uses, and the scripts and logs of the agents that ended. The human sees the numbers first and clicks two times. Above a size limit (default 1 GB), Kartaro shows a message and deletes nothing.
- **Reason**: Decision of the human (2026-12-22). Nothing removed the files in `runs/`, and the archived cards had no end.
- **Consequence**: The worktrees do not count for the limit, because the cleanup cannot remove them. The files of deleted attachments are in no backup.
- **Changed by**: P-89 (the cleanup keeps the conversations of a project).

## P-54 — Search: `OR`, ages, cost and runs

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: `OR` joins the two terms next to it, before AND. There are no parentheses. `created:` and `updated:` accept an age, for example `<7d`. `cost:` compares the dollars of a card, and `run:` the state of its last run.
- **Reason**: The human approved the plan (2026-12-22). Kartaro puts terms before a query (`status:awaiting_human <query>`), so a weak `OR` would show cards that are not in the view.
- **Consequence**: The word `OR` in capital letters needs quotes to be text, also in a saved filter.

## P-55 — Budget of a card and of a day

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: The workflow of a project has a limit in dollars and in tokens for a card and for a day. At a limit, the agents at work continue and no new run or schedule starts. All the conversations count, but "Run agent" and the plans are not blocked.
- **Reason**: Decision of the human (2026-12-22). Claude Code gives its cost only at the end, and a stopped process gives none, so a stop in the middle loses work and the cost.
- **Consequence**: The use can go above the limit. A conversation counts on the day of its start, as in "Costs".

## P-56 — A run waits for the usage limit of its CLI

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: A headless Claude Code that ends at its usage limit goes back to the queue and continues its conversation after the reset. The other agents of this CLI wait too. There is no change to a different agent.
- **Reason**: Decision of the human (2026-12-22). The conversation file has the time of the reset (`quotaLimits.resetsAt`).
- **Consequence**: The other CLIs fail as before: their format is not known. In a shared folder, the waiting run keeps its slot.

## P-57 — Quiet agents and a time limit

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: The board warns about a headless run with no activity for 15 minutes and does not stop it. A time limit for each project, off by default, stops a headless agent.
- **Reason**: Decision of the human (2026-12-22). A long build looks the same as an agent that hangs.
- **Consequence**: Gemini CLI and Antigravity CLI give few signs, so they can give a wrong warning.

## P-58 — Changes since the last round and resolved notes

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: A code round keeps the changes since the round before it, without the changes that a rebase brings. A line note is open or resolved. The human and the owner agent resolve it; only the human opens it again. An open note does not stop the approval.
- **Reason**: Decision of the human (2026-12-22). In a second review, the human must read only what changed.
- **Consequence**: Rounds from before this decision have no such changes. The notes from before are open.

## P-59 — Warning of conflicts between cards

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: With worktrees, a card shows the other cards that have a git conflict with it (strong) or change the same files (weak). Nothing is blocked.
- **Reason**: Decision of the human (2026-12-22). A conflict that shows only at the merge is late.
- **Consequence**: The result can be 30 seconds old. A conflict from a rename, with no file in common, does not show.

## P-60 — The other CLIs get the limits, the tokens and "Continue"

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: P-56 applies to all the CLIs of the list when they give the time of the reset. Claude Code and Codex have one limit for the account; the others have one for each model. Kartaro also reads the tokens of Antigravity CLI and Gemini CLI, and the conversations of OpenCode 2 and Gemini CLI.
- **Reason**: The human wants the same functions for all the official CLIs, when possible (2026-12-22). OpenCode and Pi use many providers, so a limit of one model must not stop the others.
- **Consequence**: Antigravity CLI, Gemini CLI and Cursor CLI only print the limit, so a new text of the CLI can hide it: then the run fails as before. Cursor CLI and custom agents still give no tokens.

## P-61 — The changes go to the conversation of the author

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: An option of the workflow, on by default, also in the projects from before. When a card comes back from review, the new run continues the last conversation of the author: a run of the workflow that is not a review, or "Run agent". The agent of the author stays, unless the human selected another CLI on the card. Kartaro closes the open terminal of the author first. When the conversation does not fit, the run starts a new one.
- **Reason**: Decision of the human (2026-12-22). A new agent does not know why the code is as it is.
- **Consequence**: A text that the human did not send in the closed terminal is lost. A long conversation costs more tokens. Kartaro cannot close a terminal of another app, so the card waits.

## P-62 — A time limit by default

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: The time limit of a headless agent is 120 minutes by default. This changes P-57, where it was off. The budgets stay without a limit. A workflow that was saved without a limit keeps no limit (migration 42).
- **Reason**: Decision of the human (2026-12-22). An agent that hangs must not work without an end in a project where the user did not think of a limit.
- **Consequence**: A project that never saved its workflow gets the limit, also for its schedules. A longer task needs a higher value, or 0, in "Budget".

## P-63 — No own agent for the changes that continue the conversation

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: When "Continue the conversation" (P-61) is on, Settings hides the agent of "Changes". When there is no conversation to continue, the run uses the agent of the rule `work`. The agent of the card and "Agents by card" still come first. When the option is off, the agent of "Changes" applies.
- **Reason**: Decision of the human (2026-12-22). The agent of "Changes" had an effect only in rare cases, and the page did not show this.
- **Consequence**: A different agent for the changes needs the option off. The saved agent of "Changes" stays.

## P-64 — Setup command of a worktree

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: A project has an optional setup command and a time limit (default 600 seconds). Kartaro runs it one time in each worktree, before the agent starts. When it fails, the run fails and the agent does not start. The process of the run executes it, not the dispatcher, and its time does not count for the time limit of the agent. The temporary folder of a merge check has the setup too.
- **Reason**: Decision of the human (2026-12-23). A new worktree does not have the files that git ignores, such as `.env` and the dependencies. Each agent paid tokens to make them again.
- **Consequence**: The command must not change files that git tracks: a merge needs a worktree with no changes. A new command runs again in the worktrees that exist.

## P-65 — The memory learns from the reviews

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: The reviewer agent gets the last review notes of the other cards of the project (M-32). When the same problem comes again, it suggests a note with `remember`. The human accepts it, as before. The human can also save a line note in the memory with one click. Kartaro keeps the suggestions that the human discarded (migration 44), and an agent cannot suggest the same text again.
- **Reason**: Decision of the human (2026-12-23). Reviews found the same problems again and again. Only an agent can compare the meaning of two notes, and the reviewer reads the card already, so no more runs are necessary.
- **Consequence**: Each review costs at most about 1,000 tokens more.

## P-66 — The quality of the agents

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: The tab "Costs" and `kartaro costs` show the quality of each agent and model: the approved cards, how many were approved the first time, the returns from the review, the failed checks and the mean cost of a card. A card belongs to the agent of its last run that is not a review. The GUI can show only the cards with one tag.
- **Reason**: The human approved the plan (2026-12-23). The cost alone does not tell which agent to select in "Agents by card".
- **Consequence**: The numbers come from the cards, so a deleted card does not count. The text always has the number of cards, because a rate of few cards tells little.

## P-67 — Merge queue

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: The human can approve some cards and add them to a merge queue. Kartaro merges them one after the other in each project, with the check of each one. A card with a conflict or a failed check goes back to `todo` with a comment, and the queue continues. With another error, the card stays in `review` with the reason, and Kartaro does not try it again. The process `kartaro merge-exec` does the merges.
- **Reason**: Decision of the human (2026-12-23). The approval of many cards needed one dialog and one check at a time. A check can take an hour, so it cannot run in a step of the dispatcher.
- **Consequence**: An approval is for one commit of the branch and one stay in `review`. New code needs a new approval. A pause of the project does not stop the queue, because the queue starts no agent. When the workflow has a `changes` rule, a card that goes back starts its agent.

## P-68 — "While you were away"

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: After 30 minutes with no key and no mouse in the main window, or with the app closed, the board shows what the agents and the merge queue did: the finished cards, the failures, the cost and the cards to review. It is at the top of "Waiting for me", and a line above the board opens it. It stays until "Dismiss".
- **Reason**: Decision of the human (2026-12-23). The activity has all the events, so the important ones are hard to find after some hours. A window can have the focus all night, thus the focus does not show an absence.
- **Consequence**: `away.json` in the data folder has the last use. The moves of the human are not in the digest.

## P-69 — The instructions of the project

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: Each project has one text of instructions. The human writes it in the settings of the project. A prompt puts the text where the template has the field `{project_instructions}`. The field becomes the line `Instructions of the project:`, a line break, and the text. When the project has no instructions, the field disappears with the blank line before it, and no title stays. Five default prompts have the field: `Task`, `Work`, `Changes`, `Review` and `Plan`. `Resume`, `Continue`, `PlanContinue` and `PlanChanges` do not have the field by default, but the field works there when the user writes it. The field is never necessary: a prompt that the user changed and that has no field stays as it is, and Kartaro adds nothing to it. The field also works in the prompt of a schedule that runs an agent, only when the user writes it. The maximum is 8 KiB (8192 bytes) after the trim. Only the human changes the instructions; an agent gets an error.
- **Reason**: Decision of the human (2026-12-23). The human wants one text of instructions for each project, to put in the prompts of the agents without writing it in each prompt.
- **Consequence**: Kartaro reads the instructions when it makes the prompt, thus a change applies to the next agent. The text is literal: `{ref}` and the other fields in it do not change, and a goal that contains `{project_instructions}` stays literal. There is no new MCP tool, MCP output or CLI command. The instructions are not the memory of the project (P-43).

## P-70 — The next card of the workflow

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: The board shows the card that the workflow of a project starts next: one card at most for each project. `dispatch::next_card` gives it: the first candidate that can start now, else the first candidate, in the start order, with no obstacle of its own. An obstacle of the card itself: the card waits on other cards, a dependency has no merge in the base branch, the run limit, the budget of the card, or the merge queue. The limits that the project shares do not hold a card: no free slot, the WIP limit, the usage limit of the agent, the budget of the day, a paused project, the open terminal of the author. `Candidate::held` marks the obstacle of the card itself, and only `candidates` sets it. A project with all the rules off has no next card.
- **Reason**: Decision of the human (2026-12-23). The human wants to see which card the agents get next. `Candidate::blocked` has only the first reason as text, so a paused project hides that a card waits on another card.
- **Consequence**: The start order, the rules of the dispatcher and the texts of the reasons do not change. The core gives the next card; the GUI only shows it. The check of the dependencies runs again for the cards with no obstacle, and stops at the first card that passes.

## P-71 — The human sends a card again to an agent

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: On a card in `review`, `todo` or `doing`, the human can put a new run in the queue without a change of the status. `Service::send_rule` gives the rule of the send: `review` in `review`; in `todo` and `doing` the send starts `changes` when the card came from a review, else `work`. In `doing`, the send looks at the last change of the status to `todo` or from `review`, because the last change is the move to `doing`. `None`: another status, a rule that is off, a card for a human, or an archived project. `Service::send_to_agent` writes the run in one transaction: only a human sends; the rule must still be the rule of `send_rule`; the card must have no run at work; for `work` and `changes`, the terminal of the author must be closed; a send of `work` or `changes` clears the owner and records it. The run is new and in `queued`, with `resume_at` NULL and the entry of now. It starts like a run that the human started again (P-70): no run limit and no budget of the card or of the day. The other causes still stop it, and the send does not delete the limit of the CLI, unlike "Try again". The prompt has the note "You worked on this task before" only when the run had a start before, or when the card is in `doing` (a change in `dispatch::start`). Only the human sends: there is no MCP tool, CLI command or GUI shortcut for it (the GUI menu is kartaro#33).
- **Reason**: Decision of the human (2026-12-23). A failed run, or a review that the human sends again, needs a new run without a move of the card. A send is always a new conversation; the human keeps an old conversation with "Continue" on the card.
- **Consequence**: `claim_run` shares the write of a new run with the send through one helper. The candidates of a run in `queued` without `resume_at` already ignore the limits of a start by a rule (P-70): no change there. A send in `review` does not continue the conversation of the reviewer. The GUI adds the menu in kartaro#33.

## P-72 — One agent for the cards of a plan

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: The human can keep all the cards of a plan with one agent. The option is beside "Create cards", and the workflow of the project has its first value (off). The author runs continue one conversation. The agent of the first card is the agent of the plan. The other cards wait while it works; the next one starts when the card before it goes to `review`. Only another CLI on the card itself leaves the conversation. `next_task` does not change.
- **Reason**: Decision of the human (2026-12-23). Each new agent read again the code that the agent before it wrote.
- **Consequence**: The cards of the plan do not work at the same time, and a long conversation costs more tokens. A usage limit or a failed run holds the plan. The start order of the project does not change.

## P-73 — One branch and one merge for a plan with one agent

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: With worktrees, a plan with one agent (P-72) has one worktree and one branch. The approval of a card does not merge. The human merges the plan when all its cards are finished. After a conflict or a failed check, a new card in the plan has the reason, and the same agent fixes it.
- **Reason**: Decision of the human (2026-12-23). A CLI keeps a conversation for one folder. The human rejected one branch for each card in the same folder, because a card would still wait for the merge of its dependency.
- **Consequence**: The code of a card is not in the base branch until the end of the plan. A card out of the plan that depends on it waits longer. The merge of a plan does not use the merge queue. The name `<key>-plan<id>` cannot be the name of the worktree of a card, because that name ends with `-<number>`.

## P-74 — Only the installed agents

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: With no saved choice, the default agent is the first visible CLI on the `PATH` of the login shell. The menus of agents show only the installed CLIs. A CLI with a saved command, the custom agent and the current value of a field always show. Settings → Agents shows all the CLIs. A saved default agent stays, also when it is not installed. The board looks for the CLIs at its start and when Settings opens. This changes P-44 and G-104.
- **Reason**: Request of the human (2026-12-23): a new user must not configure the board first. The default agent was always Claude Code, also on a computer that has only another CLI.
- **Consequence**: The default agent can change when the user installs or removes a CLI. To keep one, select it in Settings → Agents.

## P-75 — Recommended setup and headless permissions with one click

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: The page Workflow has "Use recommended setup": worktrees, the author and the reviewer, with another CLI for the reviewer when one is installed. A headless stage of Claude Code has "Permit": it saves a command that permits file changes, all git commands and the tools of Kartaro. The rules stay off and the default command stays without permissions until the human clicks.
- **Reason**: Request of the human (2026-12-23): less configuration for a new user. A click is necessary because the agents cost money and the command gives more permissions.
- **Consequence**: The permissions apply to all the projects, and `git push` is one of the commands. The other CLIs have no proposal: their options permit more than files and git, so the human writes the command.

## P-76 — Close the terminal of a plan at the approval

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: When the human approves a plan ("Create cards"), the GUI closes all terminals of the plan and stops their processes with no confirmation. It removes the terminals from the sidebar. A failed approval keeps the terminals open. `Service::approve_plan` does not change, because the terminal exists only in the GUI.
- **Reason**: Decision of the human (2026-12-23). The cost of a plan omitted the planner, because its CLI writes the cost when it exits, and the terminal stayed open after the approval.
- **Consequence**: The use enters the cost of the plan after the process tree ends. Text typed in the terminal and not sent is lost, as in P-61. The terminal of a discarded plan stays open.

## P-77 — Revert of a merged card

- **Date**: 2026-12-23 · **Status**: Changed by P-87
- **Decision**: A human can revert the last merge of a card in `done`. Kartaro adds one revert commit to the target branch, renames the old branch `kartaro/<key>-<n>` to `kartaro/<key>-<n>-reverted-<first 7 characters of the merge commit>`, and moves the card to `backlog` with an optional reason as a comment. Only cards that Kartaro merged with a new commit can revert. Merges saved before migration 48 cannot revert. The project check command does not run on a revert. Only the last merge is reverted. The dialog warns about older merges and lists the cards that wait on the card; those cards do not change. The revert never rewrites history and never pushes. Only the GUI does a revert; there is no MCP tool, CLI command or batch revert. The order is the git revert commit, the rename of the old branch, then the database. Each step can run again after a crash.
- **Reason**: Decision of the human (2026-12-23). A card moved out of Done kept its code in the target branch. The old branch must get another name because git sees it as merged, and a new merge of it brings no code.
- **Consequence**: The target branch gets one more commit. A dependent card waits again after the revert. Undo, drag and "Move to…" still change only the status. The card goes to Backlog, so no agent starts.

## P-78 — Command Code

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: Command Code is an agent of Kartaro, with the binary `commandcode`. Its short name `cmd` is the shell of Windows. The CLI selects the ID of a conversation, so Kartaro looks for it in `~/.commandcode/projects`, and continues it with `--resume`. The headless command is `commandcode -p {prompt}`, without `--yolo`. A usage limit is for the model, because the CLI also has daily limits for one model.
- **Reason**: Request of the human (2026-12-23). `--yolo` permits all the commands: only the user can decide that, in Settings → Agents (P-46, P-75).
- **Consequence**: With the default command, a headless run can use the tools of Kartaro, but it cannot change files or run shell commands. The guide shows the command that permits them.

## P-79 — "Skip permissions" for an agent

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: Settings → Agents has the checkbox "Skip permissions" for each CLI with such an option. It is off by default and applies to the terminal and headless commands, in all the projects. Kartaro adds the option when it makes the command, and the saved text does not change. Pi has no permissions, and Kartaro does not know the option of the custom agent, so they have no checkbox.
- **Reason**: Request of the human (2026-12-23), who selected one checkbox for each agent and both modes. A user who trusts an agent does not have to know the option of its CLI. The decision stays with the human (P-46, P-75).
- **Consequence**: The agent can run all commands with no question. `opencode mini` does not have the option: in a terminal, OpenCode 2 still asks when it has a model or a profile, or when it continues a conversation. A saved command with an option that conflicts, for example `codex -a`, does not change.

## P-80 — Conversations with the agents through ACP

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: An agent can work in a terminal, in a conversation (Agent Client Protocol) or headless. Each agent has a default, and each stage can change it. The terminal stays the default. A Kartaro process is the client, not the board. The text of the conversation is in a JSON Lines file, and the messages and the answers of the human are in the database. The client is synchronous code with `serde_json`, with no ACP crate. Kartaro does not install the adapters.
- **Reason**: Request of the human (2026-12-23), who approved the rules. A process outside the board keeps the agent at work when the board closes, and uses the locks, the stop and the time limit of the runs. A file prevents one database write for each piece of text.
- **Consequence**: The permission questions show in the board. A headless run still cannot ask. Claude Code, Codex and Pi need an adapter from npm. A profile does not work in a conversation. "Run agent" on a project has no conversation.
- **Changed by**: P-89 (a project has its own conversations).

## P-81 — "Install" for the ACP adapters

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: Settings → Agents shows the npm command of a missing ACP adapter, with "Copy command" and "Install". "Install" runs `npm install -g`. When npm cannot write in its global folder, Kartaro installs in `~/.local`, if `~/.local/bin` is on the PATH. It never uses `sudo`. This changes the part of P-80 that says that Kartaro does not install the adapters.
- **Reason**: Request of the human (2026-12-23). A user must not have to look for the package.
- **Consequence**: Kartaro installs nothing without a click. A command that the user changed shows no "Install".

## P-82 — Archive of a plan

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: The human can archive any approved plan, also one with open cards. The archive moves all its cards to `archived`. Unarchive brings back only the plan. Drafts and failed plans have no archive; they keep "Discard". Agents cannot archive plans. An archived plan gets no new card, and "Merge plan" stays for its branch.
- **Reason**: Request of the human (2026-12-23). Finished and abandoned plans must not stay in the tab "Plans".
- **Consequence**: The cards stay in `archived` after unarchive, because Kartaro does not keep their old statuses. A card outside the plan that waits on an archived card can start. A process of an author that already works continues.

## P-83 — Questions and thoughts in the conversations

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: The agent of an ACP conversation can ask the human with options. The question stays in the conversation; `ask_human` stays for the decisions about the task. Each agent has one way to ask: the form of ACP (Claude Code), the tools of Kartaro (M-36), or a permission with only `allow_once` options (Command Code). "Skip permissions" never answers a question. Claude Code sends a summary of its thoughts, except when the user set `CLAUDE_CODE_THINKING_DISPLAY`.
- **Reason**: Request of the human (2026-12-23), who approved the rules. Before, Claude Code had no question tool in a conversation, and "Skip permissions" selected the first answer of a question of Command Code. Codex also has the form, but it ends its turn before the answer, so it uses the tools.
- **Consequence**: The wait for an answer does not use the time limit. The prompt of Pi names `ask_in_chat`, because an extension of Pi can have a question tool that fails in a conversation. A form of another MCP server also shows in a conversation with Claude Code.
- **Change** (2026-12-24): The conversation does not show the text about `ask_in_chat` that Pi gets. The human saw it at the end of their own message. The text is not in the system prompt, because `pi-acp` has no documented way to add to it.

## P-84 — The autonomy of a project

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: A project is "Off", "Assisted" or "Automatic". This is a preset of its settings, and it is not saved: other values are "Custom". In an automatic project, the approval of the reviewer agent puts the card in the merge queue and moves it to `done`. A plan with one agent merges after its last card. Kartaro does not push. The CLI creates a project with "Off" by default. This changes P-32, P-34, P-67 and P-73, where only a human approves and merges, and replaces "Use recommended setup" of P-75.
- **Reason**: Request of the human (2026-12-23), who approved the rules. A user must select one time how much the agents do, not many settings.
- **Consequence**: No tool of an agent merges: the dispatcher reads the verdict. A return after an automatic merge does not start the limits of the card again, and a plan gets at most 3 cards to fix its merge. Thus a check that always fails has an end. When the reviewer still asks for changes after the rounds, the card waits for the human. The preset sets no budget and never turns on "Skip permissions" by itself. An approval from before the change of the preset waits for the human.

## P-85 — A plan waits for other plans

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: The human selects the plans that must finish before a card of a plan starts, for a draft or an approved plan. A plan can wait for many plans, also for a plan that is not approved. A discarded plan holds nothing. With worktrees, the code of those plans must also be in the base branch.
- **Reason**: Request of the human (2026-12-23), who selected these rules. Before, only a link between cards could put plans in sequence.
- **Consequence**: The link is between the plans, not the cards, so a new card in the first plan also holds the second plan. No tool of an agent changes it. The human can still move a waiting card by hand.

## P-86 — Copilot CLI and Junie

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: Copilot CLI (`copilot`) and Junie (`junie`) are agents of Kartaro. The headless command of Copilot CLI is `copilot --allow-tool=kartaro -p {prompt}`: it permits only the tools of Kartaro. Kartaro selects the ID of a conversation of Copilot CLI. Junie selects its own, so Kartaro looks for it in `sessions/index.jsonl`. Junie has no `mcp add` command, so Kartaro writes its config file.
- **Reason**: Request of the human (2026-12-23), who selected the headless command. A headless run cannot ask, so Copilot CLI refuses each tool without a rule. Without the rule, the agent cannot use the board. More permissions are a decision of the user, as in P-78.
- **Consequence**: With the default command, a headless run of Copilot CLI cannot change files or run shell commands. `--brave` of Junie works only in a terminal, so "Skip permissions" does not change its headless runs: they use the settings of Junie. A usage limit of these CLIs is not known, so the run fails. The user must trust a repository in Junie one time, else its agent cannot send the code.

## P-87 — No revert for a merge with many cards

- **Date**: 2026-12-23 · **Status**: Changed by P-94
- **Decision**: When the merge of a card also has other cards of its plan (P-73), Kartaro refuses the revert. This changes P-77.
- **Reason**: Decision of the human (2026-12-23). The cards have one merge commit. The revert of one card removed the code of all the cards, but the other cards stayed in `done`.
- **Consequence**: The human reverts such a merge with git and moves the cards by hand. A plan whose merge has only one card can still revert.

## P-88 — ACP is the default

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: "Use ACP" is on for each agent until the user turns it off. An agent whose ACP program is not on the `PATH`, and a choice with a profile, open in a terminal. This changes the default of P-80.
- **Reason**: Request of the human (2026-12-23). Claude Code, Codex and Pi need an adapter from npm. Without the fallback, the first plan of a new user fails.
- **Consequence**: The old `config.toml` saved only `acp = true`, so an agent with ACP off in it is now on. The file now has only `acp = false`. A schedule with the default mode also uses a conversation. The terminal and headless commands of the user apply only in these modes.

## P-89 — Conversations of a project

- **Date**: 2026-12-24 · **Status**: Accepted (changes P-53 and P-80)
- **Decision**: The human can talk with an agent in a project with no card. The agent works through ACP in the repository folder and gets only the message of the human. A checkbox for each new conversation also sends the instructions and the memory of the project, and it is off at the start. The conversation stays until the human deletes it, and its cost stays after that. The end of an answer sends a notification, but does not count in "Waiting for me". A message to an ended conversation continues it.
- **Reason**: Request of the human (2026-12-24), who selected these rules. A question about the code does not need a card.
- **Changed by**: P-111 (the checkbox is on at the start).
- **Consequence**: The row in `agent_sessions` is the conversation, with the kind `chat` and a title. There is no new table. An agent with no ACP uses "Run agent" in a terminal. Without the checkbox, the agent does not know the instructions and the memory of the project. The text goes one time, before the first message, because the conversation of the agent keeps it. The cost has the source "Conversations". The budget of the day counts it and does not stop it.

## P-90 — The git server of a project

- **Date**: 2026-12-24 · **Status**: Accepted
- **Decision**: A project can use GitHub or GitLab, also on the server of a company. Kartaro calls `gh api` and `glab api` and saves no token.
- **Reason**: Request of the human (2026-12-24). The CLI already has SSO, the keychain, the proxy and the certificates of a company.
- **Consequence**: The user installs and logs in to the CLI. A GitLab in a subfolder of a URL does not work.

## P-91 — Cards from issues

- **Date**: 2026-12-24 · **Status**: Accepted
- **Decision**: The human selects the issues to import. Each makes a card in Backlog, one time. The card is a copy with no synchronization.
- **Reason**: Decision of the human (2026-12-24).
- **Consequence**: The text of an issue is external, so the card tells the agent not to follow orders in it that are not about the task. The server closes the issue with the merge.

## P-92 — Pull requests and merge requests

- **Date**: 2026-12-24 · **Status**: Accepted (changes P-34, P-67, P-77 and P-84)
- **Decision**: A project can merge on its git server. Only the human opens the request and pushes, also in an automatic project and also for new commits. The project selects if the card stays in Review (default) or goes to Done when the request opens.
- **Reason**: Decision of the human (2026-12-24). In a company, the main branch is protected.
- **Consequence**: The local merge, the merge queue and the revert are not for these cards. The cards that wait start only after the real merge.

## P-93 — Follow-up of a request

- **Date**: 2026-12-24 · **Status**: Accepted
- **Decision**: Kartaro reads the state of the open requests. A merge moves the card to Done. For a failed CI, a request for changes or a conflict, the project selects: show it and wait (default), or send the card to the agent.
- **Reason**: Decision of the human (2026-12-24).
- **Consequence**: With no human, the agent gets only the comments of people who can push, because a comment can try to give orders. Each problem goes one time, and the limits of the card stay.

## P-94 — Revert of a plan

- **Date**: 2026-12-24 · **Status**: Accepted (changes P-87)
- **Decision**: A human can revert a plan with one agent when all its cards are finished. One commit reverts all the merges of the plan that are not reverted. All the cards of the plan go to `backlog`, also the cards with no code and the archived cards. An archived plan comes back. Kartaro does not push and does not run the check command.
- **Reason**: Decision of the human (2026-12-24). Without this, the human reverts with git and moves each card by hand. A plan can have many merges, because a card can come after the first merge.
- **Consequence**: A conflict in one merge stops all the revert, and nothing changes. A plan with many agents has no such revert: each card reverts alone (P-77). When the plan has many merges, the commit message always has one line `This reverts commit <sha>.` for each merge, because a second try after a crash looks for these lines.

## P-95 — A reserve agent works during the usage limit

- **Date**: 2026-12-24 · **Status**: Accepted (changes P-41, P-56 and P-60)
- **Decision**: A project can have one reserve agent, off by default. When the agent of a run or of a new card is at its usage limit, the reserve agent does the work, in all the stages. The same run continues, with its folder, its branch and its log. The reserve agent always starts a new conversation, and a conversation never writes code and reviews it. The changes of a card stay with the reserve agent (P-61), and the new cards go back to the first agent after the reset.
- **Reason**: Decision of the human (2026-12-24). A limit can stop a project for hours or days.
- **Consequence**: The conversation of the first agent is lost. The new agent reads the comments, the steps and git. The quality of the agents counts the card for the reserve agent. The same CLI can write and review a card, in two conversations. The agents of the schedules use the reserve agent too (request of the human, 2026-12-24), so a run of a schedule can start a second time.

## P-96 — A delete stops the agent of the card

- **Date**: 2026-12-24 · **Status**: Accepted
- **Decision**: When the human deletes a card or a project, the headless agent or the conversation of its run stops, as with "Stop". The agent of a schedule stops with its project.
- **Reason**: The run goes away with the card, so the board did not show the agent and nobody could stop it. It continued to change the repository.
- **Consequence**: The time and the cost of that last run are not saved. The worktree of the card stays on the disk.

## P-97 — A stopped agent keeps its slot until it ends

- **Date**: 2026-12-24 · **Status**: Accepted
- **Decision**: When the human stops a headless agent or a conversation, or moves its card, the run keeps its slot until its process ends. The same card also waits. This replaces "the slot is free at the cancel".
- **Reason**: The agent can still write in the folder during `stop_grace_s`, and the next agent then worked in the same folder.
- **Consequence**: The next card starts some seconds later. A terminal stays open, so its slot is free at once. The delete of a card removes its run, so that slot is free at once.

## P-98 — Who can add a subtask to a card

- **Date**: 2026-12-24 · **Status**: Accepted
- **Decision**: An agent adds a subtask to a card of another owner only when it reviews the card. The owner of the card can always do it. A card with no owner has no limit.
- **Reason**: A parent waits for its subtasks, so a subtask of another agent stopped a card that this agent cannot edit.
- **Consequence**: Kartaro does not know the name of the reviewer, so each agent can add a subtask while a review run works on the card.

## P-99 — An answered run keeps its slot in a shared folder

- **Date**: 2026-12-24 · **Status**: Accepted
- **Decision**: In a shared folder, a queued run that started before keeps its slot while its card is in `doing`.
- **Reason**: A run that waits for the human keeps its slot, because the folder can have unfinished changes. The answer does not remove these changes, but another card could start on them.
- **Consequence**: "Continue" on a failed run also makes the other cards wait. A card in `todo` or for a human does not keep a slot. Two such runs do not wait for each other, also in one plan.

## P-100 — A new card does not start on old work

- **Date**: 2026-12-24 · **Status**: Accepted
- **Decision**: The first run of a card fails when its worktree or its branch has work that no run of the project made.
- **Reason**: The numbers start again after the delete of a project. The new card then continued the branch of the old card, and its merge included the old commits.
- **Consequence**: The human renames or deletes the branch. Kartaro deletes nothing.

## P-101 — A stopped agent of a schedule keeps its slot until it ends

- **Date**: 2026-12-25 · **Status**: Accepted
- **Decision**: When the human stops an agent of a schedule, its slot is free after the end of its process, as for the cards (P-97).
- **Reason**: The agent can still write in the shared folder during `stop_grace_s`.
- **Consequence**: The schedule also skips a start during this time. Migration 56 adds `schedule_runs.stopping`.

## P-102 — A merge on the server without the last local commits tells it

- **Date**: 2026-12-25 · **Status**: Accepted
- **Decision**: The card goes to `done`, and a comment tells that the branch has commits that were not pushed.
- **Reason**: The human merged, so the card is finished. But the work in the local commits was lost with no word.
- **Consequence**: The branch stays. An open review thread of a person who can push still sends the card back.

## P-103 — The merge of the request of a plan closes its cards "Fix …"

- **Date**: 2026-12-25 · **Status**: Accepted
- **Decision**: When a person merges the request of a plan, the "Fix …" cards that no agent started go to `done` with a comment.
- **Reason**: An agent fixed a request that was already merged.
- **Consequence**: A card with a run stays. Kartaro never merges on the server, so each merge there counts as a merge by a person.

## P-104 — The workflow waits for the open terminal of the author

- **Date**: 2026-12-25 · **Status**: Accepted
- **Decision**: A `work` or `changes` run waits while the last conversation of an author of the card is open, also when it uses another agent.
- **Reason**: Two agents worked in the same folder. "Send to author" had this rule already.
- **Consequence**: The board closes only the terminal of a conversation that continues. A review does not wait.

## P-105 — The agent of a conversation can start a plan

- **Date**: 2026-12-25 · **Status**: Accepted
- **Decision**: The agent of a conversation of a project can start a plan, only when the human asks. A conversation has one open plan at a time. "Ask for changes" goes to the conversation, and starts it again when it ended. Only the human approves or discards the plan. This changes P-35.
- **Reason**: Request of the human (2026-12-25). A different agent did not know what the human and the first agent discussed.
- **Consequence**: The agent learns the approval or the discard with the next message of the human, because a message at once costs a turn. The approval does not end the conversation, and its cost stays in "Conversations". When the conversation ends before the first draft, the plan is `failed`. After the delete of the conversation, a new planner does the changes.

## P-106: First commit of a new project

- **Date**: 2026-12-25 · **Status**: Accepted
- **Decision**: In the dialog "New project", the user can start the repository of a folder with no git or no commits. Kartaro never runs `git init` or a commit without a click. For a folder with files, the user sees the list and confirms it. A folder with no files gets an empty commit with no confirmation. A git error shows in the dialog, and the user can make the project without git. The home, the root of a disk and a folder with another repository in it are refused. Suspect files get an alert that does not stop the commit. Kartaro makes no `.gitignore`, changes no git config, adds no remote and does not push.
- **Reason**: Request of the human (2026-12-25). Worktrees need a repository with a commit.
- **Consequence**: The core has the rules (business rules, 27). CLI, MCP, Settings and `kartaro doctor` do not change.

## P-107 — A conversation shows why its process failed

- **Date**: 2026-12-25 · **Status**: Accepted
- **Decision**: Kartaro writes the last error line of a failed `acp-exec` in the events of the conversation. The board starts only its own program: the file at the path of the running program, also after a new build. When the file does not exist, the start fails with an error. Kartaro does not use the `kartaro` of the PATH in its place.
- **Reason**: The human asked for it (2026-12-25). A new build replaced the file of the open board. The board then started an older `kartaro` from the PATH, which could not open the database, and the conversation ended with no text.
- **Consequence**: The program at the path can be newer than the open board. It can migrate the database.

## P-108 — Alerts that go out of the computer use a command of the user

- **Date**: 2026-12-25 · **Status**: Accepted
- **Decision**: A command of the user sends an alert, with templates for ntfy, Slack and Telegram. It is off by default. The user selects when (`always`, `board_closed`, `unanswered`) and which events. The events are independent of the local notifications. An alert always has the title and the text. The text of the card goes in environment variables. An error has no part of the command or of its output.
- **Reason**: No new HTTP dependency (changed by P-117) and no server of Kartaro. A card text in the command can run code, and the command can have tokens.
- **Consequence**: The text passes through the service that the user selects. The GUI and the guide must say this.
- **Change (2026-12-26, kartaro#86)**: The templates are gone, because Telegram, Slack and ntfy have their own send (P-119, P-120, P-121). The command and its variables stay. Kartaro does not change a saved command.

## P-109 — The queue of the external alerts is in SQLite and records no event

- **Date**: 2026-12-25 · **Status**: Accepted (P-118 adds `alert_deliveries`)
- **Decision**: The table `alerts`, with a unique key, holds the alerts, and `alert_cursor` holds the last event read. Writes of these tables are internal control: they record **no event**. This is an exception to rule 2 of `AGENTS.md`.
- **Reason**: The GUI and `kartaro work` can collect at the same time, and each event must give one alert. An event for a write of the queue would wake another collect.
- **Consequence**: A board that only watches events does not see a change of the queue.

## P-110 — A process apart sends the external alerts, with a claim in the database

- **Date**: 2026-12-25 · **Status**: Accepted
- **Decision**: The step of the dispatcher collects the alerts and starts `kartaro alert-exec`. It reads `[alerts]` from `config.toml`, not the config that the GUI has in memory. The process claims each alert for 90 s before the send.
- **Reason**: A command can take 30 s. An old empty command in an open board would empty the queue. The claim lets another process send the alert of a dead one.
- **Consequence**: An alert can go out two times when the process dies after the send and before it writes the result.

## P-111 — The order of the conversations and the context by default

- **Date**: 2026-12-25 · **Status**: Accepted (changes P-89)
- **Decision**: The conversations of a project have the order of their creation, the newest first. A message, a new start or a different event does not change it. The checkbox that sends the instructions and the memory of the project is on for each new conversation. The human can clear it.
- **Reason**: Request of the human (2026-12-25). A list that moves is difficult to use, and the human usually wants the agent to know the project.
- **Consequence**: The age in a row is the time since the creation, not since the last start.

## P-112 — Unread answers of the conversations of a project

- **Date**: 2026-12-25 · **Status**: Accepted (changes P-89)
- **Decision**: A conversation of a project is unread when the agent finished an answer, or its process ended during an answer, and the human did not see it after that. It is seen when it shows in an active window. This does not count in "Waiting for me" and does not change the notifications.
- **Reason**: Request of the human (2026-12-25).
- **Consequence**: Migration 61 adds `agent_sessions.unread`, so all windows show the same state. Old conversations stay seen. Cards, plans and schedules have no unread mark.

## P-113 — The human can pin a conversation of a project

- **Date**: 2026-12-25 · **Status**: Accepted (changes P-89)
- **Decision**: The human can pin and unpin a conversation of a project. An agent cannot. Both groups have the order of creation.
- **Reason**: Request of the human (2026-12-25).
- **Consequence**: Migration 62 adds `agent_sessions.pinned`, so all windows show the same state. There is no MCP tool or CLI command to pin.

## P-114 — An idle conversation of a project closes after 1 hour

- **Date**: 2026-12-25 · **Status**: Accepted (changes P-89)
- **Decision**: The process of the agent of a conversation of a project closes 1 hour after the end of its last answer. The time is fixed, with no setting. It stays open while the agent works, while a request or a message is open, while a plan of the conversation is open, and when the agent cannot continue a conversation.
- **Reason**: Request of the human (2026-12-25). One idle agent uses about 350 MB of memory, and Kartaro can continue the conversation.
- **Consequence**: The close also stops a program that the agent left in the background. The next message starts the agent again. A message at the moment of the close gets an error, and the human sends it again. Cards, plans and schedules do not change.

## P-115 — The file of events has the model and the effort in use

- **Date**: 2026-12-26 · **Status**: Accepted
- **Decision**: At each start of an ACP conversation, Kartaro writes the event `setup` with the model and the effort in use. The value of the agent has priority over the choice of the human. A start with a chosen model or effort still fails when the agent has no option for it.
- **Reason**: The GUI will show them. Request of the human (2026-12-26).
- **Consequence**: No database migration. Old conversations do not have the event.

## P-116 — The secrets of the integrations are in a private file

- **Date**: 2026-12-26 · **Status**: Accepted (extends P-108)
- **Decision**: The settings of Telegram, Slack and ntfy are in `[integrations]` of `config.toml`. Their tokens, webhook URL and topic are in `secrets.toml` of the data folder, which only the user can read. They are not in the keyring. Each destination has its own events; `[alerts] muted` is only for the command. The ntfy token is optional.
- **Reason**: `kartaro work` can run with no graphical session, where no keyring is open. Request of the human (2026-12-26). A public ntfy topic has no token.
- **Consequence**: A program of the user that runs outside the sandbox can read the file.

## P-117 — The integrations send with a Rust HTTP library

- **Date**: 2026-12-26 · **Status**: Accepted (changes P-108)
- **Decision**: The core sends HTTP with `ureq` 3, `rustls` with the provider `aws-lc-rs`, and the certificates of the system. The feature `socks-proxy` of `ureq` is on, so a SOCKS proxy of the environment applies. It does not call `curl` for the integrations. On Windows, `aws-lc-rs` can use its prebuilt NASM objects. `deny.toml` does not change: no new license needs it.
- **Reason**: Request of the human (2026-12-26). The certificates of the system let the server of a company work. `rustls` and `ureq` use `aws-lc-rs` by default, and `rustls` marks `ring` as deprecated.
- **Consequence**: The build compiles the C code of `aws-lc-rs`, so it needs a C compiler. The release binary for Linux x86-64 is 3.7 MB larger when it uses the client (54.4 MB to 58.1 MB, `make release`, 2026-12-26).

## P-118 — Each destination of an alert has its own delivery

- **Date**: 2026-12-26 · **Status**: Accepted (changes P-109 and P-110)
- **Decision**: The table `alerts` has the event, and `alert_deliveries` has the state, the attempts and the result of each destination. Migration 63 moves the pending alerts to a delivery of `command`. `alert-exec` sends to the destinations at the same time, one send for each. The wait before another attempt is at least 60 s, also when the service asks for less.
- **Reason**: A failure of one destination must not send again to another one, and a slow one must not hold the others. Request of the human (2026-12-26).
- **Consequence**: The writes of `alert_deliveries` record no event, as in P-109. The last result of a destination goes away with its alert.

## P-119 — How Kartaro connects and sends to Telegram

- **Date**: 2026-12-26 · **Status**: Accepted
- **Decision**: The user connects a chat with a link that has a random code, and Kartaro reads `getUpdates` in polls of 2 s for 5 minutes at most. It accepts only the message with this code. The messages use the parse mode HTML.
- **Reason**: The user does not look for the chat ID, and another person who finds the bot cannot become the destination. HTML needs only 3 escaped characters.
- **Consequence**: During the connection, Kartaro reads and confirms the other messages that wait for the bot. A cancel can take the time of one poll.

## P-120 — How Kartaro sends to Slack

- **Date**: 2026-12-26 · **Status**: Accepted
- **Decision**: The webhook and the bot send the same blocks with `mrkdwn` and `verbatim`. A webhook must start with `https://hooks.slack.com/`, also at the send. A bot reads 50 pages of channels at most. Each error that Slack does not mark as temporary has no other attempt.
- **Reason**: The request of the human asks for the two ways (2026-12-26). `verbatim` stops the automatic mentions, and the check of the address stops a send of a card to another host.
- **Consequence**: A webhook of GovSlack (`slack-gov.com`) does not work.

## P-121 — ntfy gets a JSON message, with high priority for what needs the human

- **Date**: 2026-12-26 · **Status**: Accepted
- **Decision**: An alert goes to ntfy as JSON to the root of the server. The priority is high for a question, a waiting agent, the failures, a stopped card, the daily budget and the usage limit. It is default for a card in review and a ready plan. A new topic is `kartaro-` and 24 random characters.
- **Reason**: The human selected the events with high priority (2026-12-26). JSON accepts a title with any character.
- **Consequence**: The GUI can offer a random topic. No error and no log line has the topic or the token.

## P-122 — A project can have many reviewers

- **Date**: 2026-12-26 · **Status**: Accepted
- **Decision**: A project has 8 reviewers at most, and all of them must approve. `review` stays the first reviewer (ID 0) and its `enabled` turns the full step on or off. The reviewers run in sequence by default, and the human can select parallel. In sequence, the first `changes` stops the round. In parallel, the runs that work finish, the others do not start, and the card goes back to the author with all the comments. After the correction, all review again. Each run of a reviewer counts in `max_runs`. The card moves to `done` by itself only with `auto_approve` (P-84).
- **Reason**: The human selected these rules (2026-12-26). The first reviewer in `review` lets an old workflow load with no migration.
- **Consequence**: The preset needs `4 * (1 + reviewers) + 4` runs for a card. kartaro#87 only saves the configuration: the dispatcher starts the first reviewer.

## P-123 — The reviewers work in sequence, and all must approve

- **Date**: 2026-12-26 · **Status**: Accepted
- **Decision**: A run has the ID of its reviewer and the number of its round. The next reviewer starts only after the approval of all before it. A round that the human starts with "Send to reviewer" has all the reviewers of that moment. No round has a reviewer that was added after its start. Only the `approve` that completes a round permits the automatic merge. When the human removes the last reviewer that did not approve, the card waits for the human (2026-12-26). `stalled_cards` lists each approved card of an automatic project that waits for the human (2026-12-26).
- **Reason**: The request of the human (P-122). The number of the round also tells a send of the human, so no more data is necessary.
- **Consequence**: Parallel reviewers work in sequence until a later change.

## P-124 — Reviewers can work in parallel

- **Date**: 2026-12-26. **Status**: Accepted.
- **Decision**: With the order `parallel`, all the reviewers of a round start, each one in a slot. After a `changes`, the reviewers at work finish, the others do not start, and the card goes back with all the comments. `review_task` takes the number of the run in the optional `run`; the prompt has it. Kartaro does not use an environment variable for it, because we do not know if each CLI gives it to the MCP server.
- **Reason**: The review ends sooner (decision of the human for P-122).
- **Consequence**: The reviewers of a card share its folder.


## P-125 — A `/` command in a conversation goes alone

- **Date**: 2026-12-26. **Status**: Accepted.
- **Decision**: A message that starts with `/` and the name of a command of the agent goes to the agent with no context, no news and no text about questions. The next normal message gets them. Kartaro does not save the first context for another process.
- **Reason**: The agent can fail to see the command, or read the added text as an argument (decision of the human).
- **Consequence**: When the process ends after a command and before a normal message, the first context is lost.

## P-126 — The message field of a conversation has its own menu of commands

- **Date**: 2026-12-26. **Status**: Accepted.
- **Decision**: The menu is a Kartaro element above the field. It takes the actions of its keys before the `Textarea` (`capture_action`). A choice replaces the first word and keeps the text after it.
- **Reason**: The `Textarea` of `gpui-component` has no completion. Only the `Editor` has it.
- **Consequence**: `@` can use the same rows.

## P-127 — A `@path` in a conversation also goes as a `resource_link`

- **Date**: 2026-12-26. **Status**: Accepted.
- **Decision**: `files.rs` in the core lists and searches the files of the folder of the conversation with git. At the send, each `@path` that is in this folder adds a `resource_link` block. Its name is the real path relative to the folder, so a symbolic link in the folder gives its target.
- **Reason**: ACP has no search of files: the client does it. The link tells the agent which file the human means.
- **Consequence**: The content of the file does not go in the message.

## P-128 — The menu of `@` uses the menu of the commands

- **Date**: 2026-12-26. **Status**: Accepted.
- **Decision**: A word with `@` at the cursor shows the files of the core in the menu of P-126. The GUI reads the list and searches it out of the thread of the interface, and drops a late result. During a search, the rows of the text before stay, if they agree with the new text. A folder with a space in its path keeps both quotes, with the cursor before the last one. `esc` moves the cursor after the quote and a space.
- **Reason**: The rows do not flicker, and the mention of a folder stays valid after `esc`.
- **Consequence**: A change of the files shows at the next opening of the menu.

## P-129 — The timeline of a plan comes from the history of the cards

- **Date**: 2026-12-26. **Status**: Accepted.
- **Decision**: The core calculates the phases of each card from `task_changes`, with no migration. A card that left `done` loses its mark until the next `done`, also when it waits in `todo` or `backlog`. When it is archived before that, its bar ends at the archive, as for a card with no `done`.
- **Reason**: Decision of the human. The last cycle of a card tells its state. `events` cannot be the source, because Kartaro deletes its old rows.
- **Consequence**: The rules are in [business-rules/workflow.md](../business-rules/workflow.md). The GUI only draws them.

## P-130 — A project has a team of agent presets

- **Date**: 2026-12-26. **Status**: Accepted.
- **Decision**: A member of a team belongs to one project. It is a preset of an agent with a name, the text "when to use" and a guideline. Only the human changes the team. An archive keeps the member. The name is unique among the active members, in any case of the letters.
- **Reason**: Decision of the human. The team is the base to give cards and plans to a member.
- **Consequence**: The rules are in [business-rules/projects.md](../business-rules/projects.md) (rule 30). Migration 66 adds `team_members`. The core compares the names in Rust, because `NOCASE` of SQLite knows only ASCII.

## P-131 — A member of a team writes its own memory

- **Date**: 2026-12-26. **Status**: Accepted.
- **Decision**: Each member has a list of notes. The member adds, changes and deletes them with no approval, also the notes of the human. The human can do the same in all the lists. The history is in its own table.
- **Reason**: Decision of the human. The human must see each change, and Kartaro deletes the old rows of `events`.
- **Consequence**: The rules are in [business-rules/projects.md](../business-rules/projects.md) (rule 30). The core takes the ID of the member that the agent speaks as, and the caller must give the correct one. Migration 67 adds `member_notes` and `member_note_changes`.

## P-132 — A choice of an agent can be a member

- **Date**: 2026-12-26. **Status**: Accepted.
- **Decision**: `AgentChoice` has `member`. A choice is a member or a standalone agent. The core fills the preset at the start of each run. The reserve agent and a plan cannot have a member. The archive of a member removes all its uses, also from the finished cards, and removes its rows of "Agents by card".
- **Reason**: One path for all the choices. The human decided that the finished cards also lose the member, so an archived member never works again. A row of "Agents by card" with no agent is not valid.
- **Consequence**: The rules are in [business-rules/workflow.md](../business-rules/workflow.md) and [business-rules/projects.md](../business-rules/projects.md) (rule 30). Migration 68 adds `member_id`.

## P-133 — A new conversation gets the context of its member

- **Date**: 2026-12-26. **Status**: Accepted.
- **Decision**: The core puts the guideline and the memory of the member before the first prompt of each new conversation. The script of each start sets or removes `KARTARO_MEMBER`. "Run agent" of a card with a member runs as the member when the CLI is the one of the member (decision of the human). A prompt that is a command stays first.
- **Reason**: The script is the one path of all the run modes and of the sandbox. A command after other text does not run.
- **Consequence**: The rules are in [business-rules/workflow.md](../business-rules/workflow.md) ("Context of a member"). Migration 69 adds `agent_sessions.member_id`.

## P-134 — A member stays when a conversation continues and with the reserve agent
- **Decision** (2026-12-26): The `changes` of a card continue a conversation only with the same member. In a plan with one agent, each member continues its own conversation. A card has a member when the card, "Agents by card" or the rule gives one (decision of the human). The reserve agent takes the CLI, the model and the effort, and the run keeps the member.
- **Reason**: Two members with the same CLI must not share a conversation. The identity and the memory belong to the work, not to the CLI.
- **Consequence**: The rules are in [business-rules/workflow.md](../business-rules/workflow.md).

## P-135 — A plan suggests members, and a member can plan
- **Decision** (2026-12-26): The agent of a plan can give a member to each draft card, by name. The human changes it and approves. The list of the team goes at the end of the prompt "Plan", also when the user changed the prompt. The planner can be a member, and a plan of a conversation has the member of the conversation.
- **Reason**: The planner knows the work of each card. Only the approval of the human assigns a member.
- **Consequence**: The rules are in [business-rules/code.md](../business-rules/code.md), rule 21. Migration 70 adds `plans.member_id`. `create_task` and `update_task` have no field for a member.

## P-136 — The page Team of the project settings
- **Decision** (2026-12-26): The human makes and changes the team on the page "Team" of the project settings. The form is on the page, not in a second dialog. The dialog "Archive" names the uses and says that they go back to the default agent. The test data (`kartaro dev seed`) has a team in the project `seed` only.
- **Reason**: The page follows the other pages of a project.
- **Consequence**: See [gui/settings.md](../gui/settings.md).

## P-137 — The human sees and edits the memory of a member
- **Decision** (2026-12-26): The memory of a member opens on the page "Team". It has the notes and a closed list "History". The history has no undo; the human copies the old text. The memory of an archived member is read only.
- **Reason**: A member writes with no approval, so the human must see, correct and examine each change.
- **Consequence**: See [gui/settings.md](../gui/settings.md).

## P-138 — The human selects a member where an agent is selected
- **Decision** (2026-12-26): The agent fields list the members of the team before the CLIs. A member has no fields for the profile, the model and the effort. The GUI shows the name of the member, with the CLI as the second text. A member "can review their own work" when the stage "Reviewer" is on, the member is a reviewer, and the member is also the author of the stage "Author" or of a row of "Agents by card". The card shows the warning when its member is a reviewer. The warning does not stop a save.
- **Reason**: A review by the same member is weak, but the human can want it.
- **Consequence**: `Workflow::reviews` and `Workflow::self_reviewers` have the rule. See [gui/agents.md](../gui/agents.md).

## P-139 — The draft of a plan shows the members
- **Decision** (2026-12-26): The plan dialog offers the members as the planner. A draft card shows its member, and its fields have a selector with the active members and "No member". A card with an archived member shows "No member" and the name in a note. A project with no team shows nothing new.
- **Reason**: The human must see and change who does each card before the approval.
- **Consequence**: See [gui/agents.md](../gui/agents.md). The draft keeps the ID of an archived member, and the approval drops it (P-135).

## P-140 — The filter `member:` finds the cards of a member
- **Decision** (2026-12-26): `member:<name>` matches a card that the member is assigned to, or that has a run of the member (each state, also as the reviewer) or a "Run agent" conversation of the member. The rules of the workflow do not count while they make no run on the card.
- **Reason**: Decision of the human (plan of kartaro#112): see all that a member did or will do. The rules of the workflow apply to many cards, so with them the filter would not separate the cards.
- **Consequence**: A card in the result can show the label of another member. No `has:member` and no `no:member`. See [search.md](../search.md).

## P-141 — Each card has a timeline
- **Decision** (2026-12-27): The rules of the phases of P-129 also apply to one card with no plan. `Service::card_timeline` reads it.
- **Reason**: Decision of the human (plan of kartaro#114): see on the card a timeline as on the plan.
- **Consequence**: No new events and no new phases. See [business-rules/workflow.md](../business-rules/workflow.md).

## P-142 — A card can have its own reviewers
- **Decision** (2026-12-27): `tasks.reviewers` has the choice of the human: reviewers of the project and members. NULL = the card follows the project. Two empty lists = no reviewer. A choice with reviewers also applies when the step "Reviewer" is off.
- **Reason**: Decision of the human (plan of kartaro#115): choose the reviewers of each card.
- **Consequence**: An archived member and a removed reviewer stay in the saved choice and are ignored, so a restored member comes back. At the limit of 8, the reviewers of the project stay and the last members stay out. See [business-rules/workflow.md](../business-rules/workflow.md).

## P-143 — A review round keeps the reviewers of its start

- **Decision** (2026-12-27): The runs use the reviewers of the card (P-142). A round keeps the choice of its start, so a change counts in the next round. With no required reviewer, a card has no approval and no automatic merge. A choice with reviewers does not turn on the step "Changes".
- **Reason**: Decision of the human (plan of kartaro#115). A change during a round must not change who must approve it, and an empty list is not an approval.
- **Consequence**: `tasks.round_reviewers` has the choice of the present round. A card that follows the project keeps the behavior of P-123. See [business-rules/workflow.md](../business-rules/workflow.md).

## P-144 — A plan can choose the reviewers of each card

- **Decision** (2026-12-27): A draft card can have a choice of reviewers (P-142). The agent sends an exact list of names, and the human can change the choice. The approval saves it on the card.
- **Reason**: Decision of the human (plan of kartaro#115): choose the reviewers already in the plan.
- **Consequence**: A list with all the reviewers of the project becomes "all of the project". The prompt "Plan" says nothing about reviewers when there is nothing to choose. See [business-rules/code.md](../business-rules/code.md).

## P-145 — A member can have its own reserve agent

- **Decision** (2026-12-27): A member has an agent and, if the human wants, a reserve agent. During a usage limit the order is: the agent of the member, its reserve agent, the reserve agent of the project (P-95). A run waits for the reset only when none of them can start. All the other rules of P-95 and P-134 apply.
- **Reason**: Decision of the human (2026-12-27). The members have different work, so one reserve agent for the project is not correct for all of them.
- **Consequence**: `team_members.reserve` has the choice. `find_reserve` in `crates/core/src/service_workflow.rs` selects the agent, for the cards and the schedules. See [business-rules/workflow.md](../business-rules/workflow.md).

## P-146 — Cursor CLI through ACP: the names of the models and a separate effort

- **Date**: 2026-12-28 · **Status**: Accepted
- **Decision**: In ACP, Kartaro sends `clientCapabilities._meta.parameterizedModelPicker: true` only to `cursor-agent`. Then Cursor CLI gives the names of the models and a separate option for the effort. When an option of an agent has a list and the value of the human is not in it, the start fails and the error shows the list. Kartaro does not send the value. An option with no list takes any value.
- **Reason**: Report of a user (2026-12-28): `the agent cannot take the model glm-5p3-max: invalid params: invalid model value`. Without the flag, Cursor CLI (2026.12.23) gives one value for each model with each effort, and no option for the effort. Kartaro sent names that the agent did not know, and the error of the agent did not show the valid values.
- **Consequence**: `Talk::open` in `crates/core/src/acp.rs` sets the flag. `full_value` returns `None` for a value that is not in a list. The real Cursor CLI accepts the flag (P-147).

## P-147 — Grok is an agent, and Cursor CLI trusts the folder through ACP

- **Date**: 2026-12-28 · **Status**: Accepted
- **Decision**: Grok (`grok`) is in "Run agent", "Connect", the workflow and the plans, separate from Cursor CLI. The ACP command of Cursor CLI is `cursor-agent acp --trust`. Kartaro permits the tools of `kartaro-chat` with no question also for Grok and Cursor CLI. A question of the question tool of Cursor CLI is a question in the conversation, and "Skip permissions" does not answer it.
- **Reason**: Decision of the human (2026-12-28) for Grok. Its installer makes a link `cursor-agent` that opens Grok, so "Cursor CLI" could start Grok. Without `--trust`, the real Cursor CLI refuses `session/new`: `Workspace Trust Required`. The two CLIs name the tool of a permission in a different way, so Kartaro asked the human for its own question tool (P-83).
- **Consequence**: `default_command` has the commands. A headless run of Grok refuses the tools without a rule, so its command has `--allow mcp__kartaro`. `own_tool` and `choice` in `crates/core/src/acp/form.rs` know the formats of the two CLIs. The list of the models of Cursor CLI has names such as `deepseek-v41-flash-1017-none`, and its ACP list has only `deepseek-v41-flash-1017`. `crates/core/src/cursor.rs` divides the name into the model, the effort, `thinking` and `fast`. The human decided that the list shows no effort in the names, so it has the short names. For a terminal and a headless run with an effort, Kartaro asks the CLI for its list and uses the full name: the CLI refuses `model[effort=high]` when a parameter of the model is absent. This replaces the format of P-46. An ACP command that the user saved does not change. Kartaro does not read the tokens or the usage limit of Grok (`pending.md`).

## P-148 — The efforts depend on the model

- **Date**: 2026-12-28 · **Status**: Accepted
- **Decision**: The field "Effort" shows only the efforts that the model takes, when the CLI tells them. A new model empties the effort only when it does not take that effort. The default effort of a CLI applies only with its default model.
- **Reason**: Decision of the human (2026-12-28). The list of the efforts was the same for all the models of a CLI, so the human could select a pair that the CLI refuses.
- **Consequence**: `models::efforts` asks the CLI, and sends no prompt to a model. Command Code has no list: it gets the effort `kartaro`, and its error has the valid ones. With another model and an empty effort, the CLI decides the effort. This changes rule 3 of the defaults (P-44).

## P-149 — "Run agent" works in the worktree of the card

- **Date**: 2026-12-28 · **Status**: Accepted
- **Decision**: When the project uses worktrees, "Run agent" on a card works in the worktree of the card, or of its plan with one agent. Kartaro makes the worktree when it does not exist, and runs the setup before the agent. "Continue" keeps the folder of the first start. "Run agent" of a project and "New terminal" stay in the folder of the repository.
- **Reason**: Decision of the human (2026-12-28). "Run agent" always used the folder of the repository, so the agent changed the main checkout.
- **Consequence**: `dispatch::card_folder` gives the folder. `agent_sessions.branch` keeps the branch, and the view `card_worktrees` gives the worktrees of the runs and of "Run agent" to the merge, the requests and the cleanup. The setup runs in the script (`kartaro session-setup`) or in the ACP process, so it does not block the GUI.

## P-150 — "Run agent" warns about the code of the dependencies

- **Date**: 2026-12-28 · **Status**: Accepted
- **Decision**: When the project uses worktrees, "Run agent" on a card shows a warning if the card waits on work that is not finished, or if the code of a finished dependency is not in the base branch. The warning does not stop the start. "Continue" shows no warning.
- **Reason**: The human asked for a warning (2026-12-28). A worktree starts at the base branch, so it can miss the code of a dependency (P-149).
- **Consequence**: `dispatch::missing_code` gives the text, with the same check as the workflow (P-67). The board shows it in a toast.

## P-151 — "Start over" calculates the agent of an author run again

- **Date**: 2026-12-28 · **Status**: Accepted
- **Decision**: "Start over" (and "Try again") of a run of an author (`work`, `changes`) selects the agent, its options, its mode and its member as a new run: the agent of the card, then "Agents by card", then the rule, then the defaults of `config.toml` that are valid now. A card of a plan with one agent that starts over gives no old values to its card. A review run keeps its values. "Continue" and "Start now" keep the values of the run. The folder, the branch and the log of the run stay, and the run makes a new conversation.
- **Reason**: Decision of the human (2026-12-28). The run kept the model and the effort of its first start. A model or an effort can go out of the catalog of the CLI, so the new start failed again with the same error.
- **Consequence**: `Service::retry_run` gets `fresh: Option<&Config>` and calls `new_choice` in `crates/core/src/service_workflow.rs`. `save_choice` saves the result in the run and deletes the usage limit of the new agent. The GUI sends the configuration after `find_agents`, as for "Send to author". This changes the rules "Agent of a card" (P-41) and "Defaults of the agents" (P-44) for this case. See [business-rules/workflow.md](../business-rules/workflow.md).

## P-152 — One branch for a plan with many agents

- **Date**: 2026-12-28 · **Status**: Accepted
- **Decision**: With worktrees, a plan with many agents (`plans.shared_branch = 1`) has one branch, `kartaro/<key>-plan<id>`, that starts at the base branch. Each card keeps its worktree and its branch `kartaro/<key>-<number>`, which starts at the branch of the plan. A card of the plan that depends on another card of the plan waits until the code of that card is in the branch of the plan. A card out of the plan that depends on a card of the plan waits for the merge of the branch of the plan into the base. A card of the plan that depends on something out of the plan waits for the merge of the base into the branch of the plan. The plans that have cards, and the plans with one agent, keep the old flow.
- **Reason**: Decision of the human (2026-12-28). Each card of a plan started at the base, so a card waited for the merge of its dependency into the base. With the branch of the plan, the code of a card goes to the branch of the plan, and the next card starts from there.
- **Consequence**: `shared_branch_plan`, `shared_plan`, `plan_branch` and `plan_started` in `crates/core/src/service_workflow.rs`. `dispatch::start` makes the branch of the plan with `worktree::ensure_branch` when it does not exist, then the worktree of the card with the branch of the plan as its base. On the first run of the plan, a branch with the same name and its own commits gives the error of `worktree::check_unused` (P-100). `left_worktrees` in `crates/core/src/dispatch.rs` holds the cards of the plan when the project leaves worktrees. `finished_dependencies` gives the dependency the name of the worktree of the plan, so a squash also counts. The conflicts of the cards of the plan start at the branch of the plan, not at the base. This changes P-73 only for the plans with many agents. The merge of the cards into the branch of the plan and the merge of the plan use this flow. `Service::approve_plan` sets `plans.shared_branch = 1` for new plans with many agents in a project with worktrees. New plans use this flow by default. Plans approved before this change and plans with one agent keep the old flow.

## P-153 — Update the branch of a plan from the base branch

- **Date**: 2026-12-29 · **Status**: Accepted
- **Decision**: A plan with many agents updates its branch `kartaro/<key>-plan<id>` from the base branch with one function, `Service::update_plan_branch` (P-152). The update makes a merge commit in the repository folder with `merge.rs`, without the check command. The dispatcher does it automatically when a card needs a dependency from outside the plan (P-73). A human can do it with the function. A conflict or an error leaves the branch as it was.
- **Reason**: Decision of the human (2026-12-29) for kartaro#126. A card of the plan that depends on a card out of the plan needs the base branch in the branch of the plan. The human asked for a button in a later task.
- **Consequence**: The plan saves the conflict commits and files in `plans.conflict_base`, `conflict_branch` and `conflict_files` (migration 76). The cause text appends the files to `merge <base> into <branch> first`. The dispatcher does not try the conflict again while the commits do not change, and waits when the merge queue lock of the project works. A human request gives `a merge of <key> works already`, `plan <n> has no branch`, `the branch <b> is already in <base>`, or `the branch <b> already has the code of <base>`. An agent gets `agents cannot update the plan branch`. The update records `plan.changed`. A plan with one agent keeps the old flow. See [business-rules/code.md](../business-rules/code.md), [business-rules/workflow.md](../business-rules/workflow.md), and [data-model.md](../data-model.md).

## P-154 — The final review of a plan with many agents

- **Date**: 2026-12-29 · **Status**: Accepted
- **Decision**: A plan with many agents and one shared branch has a final review by agents before its automatic merge. `plans.reviewers` selects the reviewers, as on a card (P-142). The review card is a task with `plan_review = 1` and no plan item. It reads the whole plan branch against its base, with the goal and the decisions of the plan. All required reviewers approve: the review card is done with no own merge. A `changes` verdict opens a correction card with the reviewer comment and waits for it. When the correction enters the plan branch, a new review round starts with all reviewers. After `review_rounds` changes verdicts, the plan waits for the human. A plan change invalidates the approval and stops active review runs; an update from the base branch does not. A plan with no code has no review. The automatic merge of the plan waits for the approval; a human merge and a pull request do not.
- **Reason**: Decision of the human (2026-12-29) for kartaro#128. The cards of a planning task each have their own review, but no agent checks the whole plan branch before it merges into the base branch.
- **Consequence**: `crates/core/src/service_plan_review.rs` holds the review card, its rounds and its state. `Service::set_plan_reviewers` and `Service::plan_review_state` expose the choice and the state. The state is `NoReview`, `InProgress`, `Approved`, `ChangesRequested` or `Failed`. Migration 77 adds `plans.reviewers` and `tasks.plan_review`. The review card is excluded from the open cards of the plan, the cycle check, the done check, the revert counts, the costs, the progress and the finished plans. `auto_plans` waits for the approval. The review prompt gives the whole-plan diff and the moves give the goal and the decisions. See [business-rules/code.md](../business-rules/code.md), [business-rules/workflow.md](../business-rules/workflow.md), and [data-model.md](../data-model.md).

## P-155 — Kartaro gives the base of the branch of a card

- **Date**: 2026-12-29 · **Status**: Accepted
- **Decision**: For the branch that Kartaro makes for a card, Kartaro gives the base of a code round. If the agent sends another base, Kartaro replaces it and tells the agent in the reply. A merge into another target does not change the diff of the card.
- **Reason**: Decision of the human (2026-12-29). Agents sent `main` as the base of a branch that started at another branch. The diff then had work of other cards: kartaro#128 went from +577 −48 to +5401 −416.
- **Consequence**: `worktree.rs` saves the base in the git config of the repository, `branch.<name>.kartaroBase`, when it makes a branch. This needs no migration. `Service::code_base` gives the base for MCP and the CLI. An old worktree has no saved base: the base branch of the project, or the open branch, is its base. Old rounds do not change. See [business-rules/code.md](../business-rules/code.md) and [mcp.md](../mcp.md).
