# Tables: attachments, plans, schedules, alerts, indexes

Index: [data-model.md](../data-model.md).

## Tables: attachments, plans, schedules, alerts, indexes

### `attachments`

Columns: `id`, `task_id`, `comment_id` NULL, `file`, `name`, `mime`, `size`, `created_at`

Files attached to a task (P-19).
`file` is the file name in the `files/` directory (not the path); `name` is the display name; `size` is in bytes.
`comment_id` is NULL (attachments belong to the task).
Migration 13 added this table.

### `plans`

Columns: `id`, `project_id`, `goal`, `agent`, `model`, `effort`, `profile`, `state`, `items`, `revision`, `reason`,
`created_at`, `updated_at`, `edits`, `asked`, `previous`, `summary`, `same_agent` (P-72), `archived_at` NULL,
`auto_merge`, `auto_fixes`, `chat_id` NULL, `chat_news` (P-105), `member_id` NULL (P-135), `shared_branch` (P-152),
`conflict_base`, `conflict_branch`, `conflict_files` (P-153), `reviewers` NULL (P-154), `cost_limit_cents` NULL,
`token_limit` NULL (P-c145), `target_branch` (empty = the base branch, P-d20261230),
`last_card` (the highest card number that the plan used, P-d20261230-15)

The drafts of the agents (P-35).
`items`: JSON list of the cards.
`revision` grows with each draft.
`reason`: why the plan failed.
`edits`: JSON draft with the changes of the human, empty when there are none.
`asked`: the draft that the human sent to the agent, empty after the answer.
`previous`: JSON list of the cards before the last draft (P-36).
Migration 27 added this table, migration 28 added `edits`, `asked` and `previous`, migration 29 `summary` (the decisions for all the cards, P-37).
`archived_at` is the time the human archived the plan; NULL = not archived (migration 50, P-82).
`auto_merge`: the reviewer whose approval permits the automatic merge, or empty.
`auto_fixes`: the cards that Kartaro added to fix this merge (P-84).
`shared_branch`: 1 = the cards start at the branch of the plan (migration 75, P-152).
`approve_plan` sets 1 for new plans with many agents in a project with worktrees.
It sets 0 for a plan with one agent and a plan in a project without worktrees.
Plans approved before this change keep 0.
`conflict_base` and `conflict_branch` are the commits of the base branch and of the branch of the plan of the last conflict; `conflict_files` is the JSON list of the conflict files (migration 76, P-153).
`reviewers` is the JSON `{project, members}` of the reviewers of the final review of the plan; NULL follows the project (migration 77, P-154).

### `schedules`

Columns: `id`, `project_id`, `name`, `enabled`, `action`, `timing`, `catch_up`, `overlap`, `next_at` NULL,
`created_at`, `updated_at`

The schedules of a project (P-47, rule 23).
`action`: JSON, `card` or `agent`.
`timing`: JSON, `once`, `weekly`, `every` or `cron`.
`next_at`: unix seconds; NULL = no start comes.
Migration 37 added this table and `schedule_runs`.
Migration 38 gave `every` a start: `{"every":{"hours":6,"start":<unix seconds>}}`.

### `schedule_runs`

Columns: `id`, `schedule_id`, `due_at`, `state`, `reason`, `task_id` NULL, `agent`, `model`, `effort`, `profile`,
`prompt`, `folder` NULL, `created_at`, `started_at` NULL, `ended_at` NULL, `mode`

One start of a schedule.
`mode` is empty for the default (P-80, migration 49).
`state`: `queued`, `starting`, `running`, `done`, `failed`, `cancelled`, `skipped`.
`task_id`: the card that the schedule created.

### `alerts`

Columns: `id`, `key` UNIQUE, `kind`, `project`, `task_id` NULL, `title`, `body`, `mark`, `created_at`

The events of the external alerts (P-109, migrations 60 and 63).
`mark`: the status change, the run or the time that the check of a waiting alert reads.
Its writes record no event.

### `alert_deliveries`

Columns: `id`, `alert_id`, `destination`, `state`, `attempts`, `next_try_at`, `ended_at` NULL, `error`

One send of an alert to one destination (P-118, migration 63).
Unique for `alert_id` and `destination`.
`state`: `pending`, `sent`, `failed` or `dropped`.
An alert with no delivery was only seen.
The delivery goes away with its alert.
Its writes record no event.

### `alert_cursor`

Columns: `id` = 1, `seq`

The last event that the alerts read.
No row: the alerts are off or did not start.

## Indexes

`tasks(project_id, status, position)`, `tasks(status)`, `task_tags(tag)`, `task_deps(waits_on_id)`, `tasks(parent_id)`, `comments(task_id, id)`, `comments(created_at)`, `task_changes(task_id, id)`, `task_changes(created_at)`, `work_log(task_id, id)`, `attachments(task_id, id)`, `runs(task_id, id)`, `merges(task_id, id)`, `tasks(plan_id)`, `team_members(project_id)`, `member_notes(member_id)`, `member_note_changes(member_id)`.

## Times

Times are Unix seconds.

`status_at` is the time the task entered its status column.
A new task sets `status_at` to `created_at`.
A status change sets `status_at` to the time of the change.
Other writes (comments, tags, title) do not change `status_at`.
Migration 3 added the column and set it to `updated_at` for old tasks.
