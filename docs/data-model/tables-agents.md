# Tables: runs, sessions, merges, team

Index: [data-model.md](../data-model.md).

## Tables: runs, sessions, merges, team

### `work_log`

Columns: `id`, `task_id`, `author_kind`, `author`, `body`, `created_at`

One short line of work, append-only.
Migration 10 added this table.

### `runs`

Columns: `id`, `task_id`, `rule`, `entry`, `agent`, `model`, `effort`, `profile`, `mode`, `prompt`, `state`, `reason`,
`folder` NULL, `branch` NULL, `verdict` NULL, `created_at`, `started_at`, `ended_at` NULL, `auto_approve`, `sandbox`,
`code_round`, `escalation`, `retried`

The agents that the workflow started.
`entry` is the ID of the status change in `task_changes` that started the run; 0 = the card did not move.
`mode`: `headless`, `kartaro` or `acp`.
`folder` is the folder of the agent; `branch` is set for a worktree.
The unique partial index `runs_active` permits one active run for each `task_id` and `reviewer` (migration 65).
An author run has `reviewer` 0; `claim_run` prevents an author and a reviewer at the same time.
Migration 25 added this table, migration 32 `model`.
Migration 40 added `resume_at`: when a queued run starts again after a usage limit.
`auto_approve` = 1 while the approval of this review waits for the dispatcher.
Migration 64 added `reviewer`, the ID of the reviewer of a review run (0 = the first one), and `round`, the review round in one `entry`; more than 0 = the human sent the card.
Migration 59 added `sandbox` = 1 when the last start of the agent was in the sandbox.
Migration 78 added `code_round`, the ID of the code round that a review run read last; `review_task` sets it with the verdict, 0 = no verdict.
Migration 79 added `escalation` = 1 when the escalation agent did the run.
Migration 84 added `retried` = 1 when the run used its one automatic retry.

### `agent_limits`

Columns: `agent`, `until`

The usage limit of an agent CLI (migration 40).
`agent` is the CLI, or the CLI and the model, for example `opencode a/b`.
A time in the past is no limit.

### `agent_sessions`

Columns: `id`, `project_id`, `kind`, `run_id` NULL, `plan_id` NULL, `task_id` NULL, `schedule_run_id` NULL, `agent`,
`session`, `folder`, `branch` NULL, `closed`, `created_at`, `started_at`, `ended_at` NULL, `work_secs` NULL,
`input` NULL, `output` NULL, `cache_read` NULL, `cache_write` NULL, `cost` NULL, `acp`, `turn`, `unread`, `pinned`, `coordinator`

The conversations of the agents.
Each one has a run, a plan, a task ("Run agent", migration 36) or a start of a schedule.
This owner becomes NULL when it is deleted, so that the cost stays in the project (migration 39).
`kind` is `run`, `plan`, `task`, `schedule` or `chat`.
A `chat` is a conversation of a project and has no owner: `closed` = 1 when the human deleted it.
`session` is the ID in the CLI, empty when it is not known.
`closed` = 1: the next start does not continue it.
More than one row can have the same `session`, when a run continues the conversation of an older owner: each row has only its own part of the use.
`ended_at` is NULL while the process runs.
`work_secs`, `input`, `output`, `cache_read`, `cache_write` and `cost` (US dollars) are the use of the conversation; NULL = not known.
`started_at` moves to the end of the time that is counted.
Migration 30 added this table, migration 31 the use.
`acp` = 1: the conversation works through ACP.
`turn` is `working` or `idle`; empty = no ACP process (migration 49).
`title` is the title of a conversation of a project; empty for the other kinds (migration 53).
`unread` = 1: a conversation of a project has an answer that the human did not see (migration 61).
`pinned` = 1: the human pinned the conversation of a project (migration 62).
`coordinator` = 1: the conversation is or was the coordinator of its project (migration 97).

### `acp_requests`

Columns: `id`, `session_id`, `kind`, `body`, `state`, `answer`, `created_at`

The messages between the board and the process of an ACP conversation (migration 49).
`kind`: `message`, `permission`, `question`, `cancel` or `close`.
`body`: the text, or the JSON of the permission or of the questions.
`state` = `done` after the process used it.
The text of the conversation is not here: it is in `runs/acp-<session>.jsonl`.

### `merge_queue`

Columns: `id`, `task_id` UNIQUE, `target`, `kind`, `message`, `delete_branch`, `branch_commit`, `entry`, `working`,
`reason`, `created_at`, `approved_by`

The cards that wait for their merge.
`entry` is the `task_changes.id` of the move to `review`.
`reason` = why the card did not merge.
`approved_by` = the reviewer agent, empty for the human.

### `plan_deps`

Columns: `plan_id`, `waits_on_id`

The plans that a plan waits for (migration 52).

### `plan_changes`

Columns: `plan_id`, `revision`, `author`, `source_id` NULL, `source` NULL, `reason`, `operations`, `before`, `state`,
`comment`

The last proposal of an approved plan.
`operations` and `before` are JSON.
The states are `pending`, `approved`, `refused` and `cancelled`.

### `plan_change_cards`

Columns: `plan_id`, `task_id`, `reference`, `stale`

Cards held by a pending proposal.
The events of a card change set `stale` even if the card changes back.
A resolution removes these rows.

### `plan_change_refusals`

Columns: `plan_id`, `task_id`, `comment`

The last refusal for each blocked source card.
A proposal from a different card does not remove the block.

### `plan_merges`

Columns: `plan_id`, `target`, `kind`, `message`, `branch_commit`, `approved_by`, `reason`, `created_at`

The plans that wait for their automatic merge (migration 51).
`reason` = why it stopped.

### `merges`

Columns: `id`, `task_id`, `branch`, `branch_commit`, `target`, `merge_commit`, `kind`, `delete_branch`, `created_at`,
`check_result`, `queued`, `new_commit`, `revert_commit`

The merges of the cards.
`check_result`: empty, `passed` or `failed` (merged anyway, migration 33).
`kind`: `merge` or `squash`.
`delete_branch` = 1 until the dispatcher deletes the branch or finds a newer commit.
`new_commit` = 1 when the merge made a new commit; 0 when the target already had the code and for merges before migration 48.
`revert_commit` is the commit of the revert; empty = not reverted.
Migration 26 added this table and `projects.merge_prefs` (JSON: the last target; the type before migration 94).
Migration 48 added `new_commit` and `revert_commit`.

### `project_notes`

Columns: `id`, `project_id`, `body`, `author`, `pending`, `created_at`, `discarded_at` NULL

The memory of a project.
`pending` = 1: a suggestion that the human did not accept.
Migration 34 added this table.

### `team_members`

Columns: `id`, `project_id`, `name`, `use_for`, `agent`, `model`, `effort`, `profile`, `guideline`, `created_at`,
`updated_at`, `archived_at` NULL, `reserve` NULL

The members of the team of a project (rule 30, migration 66).
`reserve`: JSON of the reserve agent, NULL = none (migration 73).
`archived_at` NULL = active.
The delete of the project deletes them.

### `member_notes`

Columns: `id`, `member_id`, `body`, `author`, `created_at`, `updated_at`

The memory of a member of a team (migration 67).
`author`: `human` or the name of the agent that added the note.

### `member_note_changes`

Columns: `id`, `member_id`, `note_id`, `actor`, `action`, `old_body` NULL, `new_body` NULL, `created_at`

The history of the memory of a member (migration 67).
`action`: `add`, `change` or `delete`.
The rows stay, because Kartaro deletes the old rows of `events`.

### `coordinator_state`

Columns: `project_id`, `session_id` NULL, `step`, `message_id` NULL, `failures`, `resume_at` NULL, `reserve`, `options`

The coordinator of a project (migration 95).
`session_id` is the conversation with the authority.
`step`: empty, `full`, `notes`, `start`, `switch`, `reserve`, `retry` or `stopped`: the next step of the conversation.
`retry` sends again to the same conversation.
`message_id` is the message that asks for the notes.
`resume_at` is the end of the usage limit, or of the wait after a failure (`failures` > 0).
`reserve` = 1 while the reserve agent is the coordinator.
`options` (migration 96) is the text of the options that the conversation knows.

### `coordinator_notes`

Columns: `id`, `project_id`, `body`, `author`, `created_at`

The memory of the coordinator (migration 95).

### `coordinator_log`

Columns: `id`, `project_id`, `session_id` NULL, `task_id` NULL, `action`, `reference`, `reason`, `change_id` NULL, `created_at`

The decisions of the coordinator (migration 95).
`action` = `message` keeps a message of the human for the next conversation.
`change_id` is the `task_changes.id` of a new start: the limits of the card count from it.

### `coordinator_inbox`

Columns: `project_id`, `key`, `body`, `created_at`, `delivered_at` NULL, `message_id` NULL, `handled_at` NULL

The open events for the coordinator (migration 95).
`handled_at` = the turn ended, and the event goes to the human.
Kartaro deletes the row when the state of the board changes.

### `talk_spend`

Columns: `id`, `session_id`, `work_secs`, `input`, `output`, `cache_read`, `cache_write`, `cost`, `created_at`

The use of each turn of a coordinator, for the day budget (migration 95).
