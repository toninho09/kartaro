# Data model

The database is `~/.kartaro/kartaro.db` (or `$KARTARO_HOME/kartaro.db`). The daily copies (A-22) and the copies from before an update (A-34) are in `backups/` next to it.

## PRAGMAs

`journal_mode=WAL`, `synchronous=NORMAL`, `busy_timeout=5000`, `foreign_keys=ON`.

## Migrations

`crates/core/src/db.rs` has the list `MIGRATIONS`. Entry `n` sets `PRAGMA user_version = n + 1`.
At open, the code runs the entries after the current `user_version`.
Add new migrations at the end. Do not edit old entries.

## Tables

| Table | Columns | Notes |
|---|---|---|
| `projects` | `id`, `key` UNIQUE, `name`, `position`, `agents_can_finish`, `next_number`, `archived`, `paused`, `wip_limit`, `icon`, `color`, `check_command`, `check_timeout_s`, `setup_command`, `setup_timeout_s`, `instructions`, `workflow`, `forge`, `sandbox` | `workflow` is the JSON of the rules and limits, `{}` = all off (P-32, migration 25). It also has the reviewers: `review_name`, `extra_reviewers`, `review_order` and `last_reviewer_id`; a JSON with no such field has one reviewer (P-122). `next_number` gives the task numbers. `archived` hides the project from the sidebar and the lists. `paused` stops new task claims by agents (P-14). `wip_limit` is the maximum cards in `doing`, 0 = no limit (P-17). `icon` is a name from `PROJECT_ICONS`; empty shows the first letter of the key (G-59). `color` is a value from `PROJECT_COLORS`; empty uses the color from the key (G-62). `check_command` is the check of an agent move to `review`, empty = no check; `check_timeout_s` is its time limit, default 300 (migration 23, P-29). `instructions` is the text of the project that the prompts of the agents get; empty = none, maximum 8 KiB (migration 46, P-69). `sandbox` is the JSON of the sandbox choice: `on`, `writable`, `hidden`, `allowed`, `blocked`; `{}` = off with no extra paths (migration 58, A-38). `workflow` also has the escalation agent: `escalation` (the agent, empty = off) and `escalation_rounds` (1 to 20, default 2; P-c142). |
| `project_repos` | `project_id`, `remote` UNIQUE, `path` NULL | One project can have many repo identities. `path` is the local folder of the repo; NULL = not known (migration 23, A-21). |
| `tasks` | `id`, `project_id`, `number`, `title`, `description`, `status`, `position` REAL, `priority` NULL, `human_only`, `owner` NULL, `created_by`, `created_at`, `updated_at`, `status_at`, `steps`, `lease_at` NULL, `seen_at` NULL, `parent_id` NULL, `plan_id` NULL, `plan_item` NULL, `agent` NULL, `model`, `effort`, `profile`, `member_id` NULL, `reviewers` NULL, `round_reviewers` NULL, `plan_review` 0 | UNIQUE (`project_id`, `number`). `status_at` is the time the task entered the current status. `steps` is JSON `[{text, done}]` (migration 7). `lease_at` is the time of the last signal from the owner agent (migration 9, P-15). `seen_at` is the time the human last opened the task; NULL = never opened (migration 12, G-43). `parent_id` is the parent of a subtask, `ON DELETE CASCADE` (migration 23, P-30). `plan_id` and `plan_item` are the plan of the card and its position from 1 (migration 29, P-37). `agent` and `model` are the choice of the human; `agent` NULL = the workflow decides, `model` empty = the default (migration 32, P-41). `reviewers` is the JSON `{project, members}` of the reviewers that the human chose (P-142); NULL = the card follows the project. `project` is NULL (all reviewers of the project) or a list of `Reviewer` IDs, and `members` is a list of member IDs. `round_reviewers` has the same JSON: the choice of the present review round (P-143). A trigger copies `reviewers` to it when the card goes to `review`; "Send to reviewer" copies it too. `plan_review` = 1 marks the final review card of a plan with many agents (migration 77, P-154); it has no `plan_item`. |
| `task_tags` | `task_id`, `tag` | Lowercase. No `#`. |
| `task_deps` | `task_id`, `waits_on_id` | `task_id` waits on `waits_on_id`. The tasks that wait on a task are its `blocks`. The Service calculates the list; the database does not store it (G-20). |
| `issue_links` | `task_id`, `project_id`, `host`, `path`, `number`, `url` | The issue that made a card. UNIQUE for the project, the host, the path and the number (P-91). |
| `requests` | `task_id` or `plan_id`, the host, the path, the number, the URL, the branch, the target, the last pushed commit, the state, the CI, the review | The pull requests and merge requests (P-92). |
| `comments` | `id`, `task_id`, `author_kind`, `author`, `kind`, `body`, `data` JSON NULL, `created_at`, `edited_at` NULL | `kind`: `note`, `question`, `answer`. Body limit: 16 KiB. `data`: the questions of a `question` comment, the answers of an `answer` comment. For a line note, `{"severity":"blocker"}`, `"major"` or `"minor"` when a reviewer point made the note (P-c139); a human note and an old note have NULL. `edited_at` is NULL until the comment is edited. Migration 2 renamed `options` to `data` and converted old options. Migration 5 added `edited_at`. Migration 21 added `round_id`, `path`, `line`, `side` (`old`/`new`) and `code` (the quoted line) for line notes (G-80); they are NULL for other comments. Migration 22 added `start_line` and `start_side`, the first line of a note on many lines (G-82). They are NULL for a note on one line; then `line` and `side` are also the first line. `line` is always the last line, and `code` holds all the quoted lines. Migration 41 added `resolved_at` and `resolved_by`; NULL = the note is open (P-58). |
| `code_rounds` | `id`, `task_id`, `round`, `author_kind`, `author`, `branch` NULL, `base` NULL, `files` JSON, `added`, `removed`, `patch` NULL, `created_at`, `check_secs` NULL, `check_state`, `check_note` | One code round of a task (M-21). UNIQUE (`task_id`, `round`). `files` is `[{path, old_path, added, removed, shown, image}]`. `image` is the file name of the copy of an image in `files/` (M-22); it is absent when the file is not an image or the image is past a limit. `patch` is the combined patch; NULL when the commits are not one chain. Migration 21 added this table. `check_secs` is the run time of the passed check (migration 23, P-29); NULL = no check. Migration 41 added `from_sha` and `to_sha` (the commit before the code and the last commit; NULL = not one chain) and `since_patch` (the changes since the last round; NULL = not known, P-58). |
| `code_commits` | `round_id`, `ord`, `sha`, `subject`, `author`, `committed_at`, `patch` | The commits of a round, oldest first, with the patch of each commit. Migration 21 added this table. |
| `events` | `seq` AUTOINCREMENT, `kind`, `project_id`, `task_id`, `created_at`, `human_move`, `project_key` | See [architecture.md](architecture.md#event-feed). `project_key` is the key of the project at event time. |
| `task_changes` | `id`, `task_id`, `field`, `old_value`, `new_value`, `actor_kind`, `actor_name`, `created_at` | The history of a task from updates, claims, questions and answers (A-14). `field`: `status`, `priority`, `tags`, `owner`, `title`, `parent`, `agent`, `code`, `check`, `merge`, `revert`. Values are text for display. Migration 6 added this table. |
| `work_log` | `id`, `task_id`, `author_kind`, `author`, `body`, `created_at` | One short line of work, append-only (P-16). Migration 10 added this table. |
| `runs` | `id`, `task_id`, `rule`, `entry`, `agent`, `model`, `effort`, `profile`, `mode`, `prompt`, `state`, `reason`, `folder` NULL, `branch` NULL, `verdict` NULL, `created_at`, `started_at`, `ended_at` NULL, `auto_approve`, `sandbox`, `code_round`, `escalation` | The agents that the workflow started (P-32). `entry` is the ID of the status change in `task_changes` that started the run; 0 = the card did not move. `mode`: `headless`, `kartaro` or `acp` (P-80). `folder` is the folder of the agent; `branch` is set for a worktree (P-33). The unique partial index `runs_active` permits one active run for each `task_id` and `reviewer` (migration 65, P-124). An author run has `reviewer` 0; `claim_run` prevents an author and a reviewer at the same time. Migration 25 added this table, migration 32 `model` (P-41). Migration 40 added `resume_at`: when a queued run starts again after a usage limit (P-56). `auto_approve` = 1 while the approval of this review waits for the dispatcher (P-84). Migration 64 added `reviewer`, the ID of the reviewer of a review run (0 = the first one), and `round`, the review round in one `entry`; more than 0 = the human sent the card (P-123). Migration 59 added `sandbox` = 1 when the last start of the agent was in the sandbox (G-174). Migration 78 added `code_round`, the ID of the code round that a review run read last; `review_task` sets it with the verdict, 0 = no verdict (P-c141). Migration 79 added `escalation` = 1 when the escalation agent did the run (P-c142). |
| `agent_limits` | `agent`, `until` | The usage limit of an agent CLI (P-56, migration 40). `agent` is the CLI, or the CLI and the model, for example `opencode a/b` (P-60). A time in the past is no limit. |
| `agent_sessions` | `id`, `project_id`, `kind`, `run_id` NULL, `plan_id` NULL, `task_id` NULL, `schedule_run_id` NULL, `agent`, `session`, `folder`, `branch` NULL, `closed`, `created_at`, `started_at`, `ended_at` NULL, `work_secs` NULL, `input` NULL, `output` NULL, `cache_read` NULL, `cache_write` NULL, `cost` NULL, `acp`, `turn`, `unread`, `pinned` | The conversations of the agents (P-39). Each one has a run, a plan, a task ("Run agent", P-45, migration 36) or a start of a schedule. This owner becomes NULL when it is deleted, so that the cost stays in the project (P-52, migration 39). `kind` is `run`, `plan`, `task`, `schedule` or `chat`. A `chat` is a conversation of a project and has no owner (P-89): `closed` = 1 when the human deleted it. `session` is the ID in the CLI, empty when it is not known. `closed` = 1: the next start does not continue it. More than one row can have the same `session`, when a run continues the conversation of an older owner (P-61): each row has only its own part of the use. `ended_at` is NULL while the process runs. `work_secs`, `input`, `output`, `cache_read`, `cache_write` and `cost` (US dollars) are the use of the conversation (P-40); NULL = not known. `started_at` moves to the end of the time that is counted. Migration 30 added this table, migration 31 the use. `acp` = 1: the conversation works through ACP. `turn` is `working` or `idle`; empty = no ACP process (P-80, migration 49). `title` is the title of a conversation of a project; empty for the other kinds (P-89, migration 53). `unread` = 1: a conversation of a project has an answer that the human did not see (P-112, migration 61). `pinned` = 1: the human pinned the conversation of a project (P-113, migration 62). |
| `acp_requests` | `id`, `session_id`, `kind`, `body`, `state`, `answer`, `created_at` | The messages between the board and the process of an ACP conversation (P-80, migration 49). `kind`: `message`, `permission`, `question` (P-83), `cancel` or `close`. `body`: the text, or the JSON of the permission or of the questions. `state` = `done` after the process used it. The text of the conversation is not here: it is in `runs/acp-<session>.jsonl`. |
| `merge_queue` | `id`, `task_id` UNIQUE, `target`, `kind`, `message`, `delete_branch`, `branch_commit`, `entry`, `working`, `reason`, `created_at`, `approved_by` | The cards that wait for their merge (P-67). `entry` is the `task_changes.id` of the move to `review`. `reason` = why the card did not merge. `approved_by` = the reviewer agent, empty for the human (P-84). |
| `plan_deps` | `plan_id`, `waits_on_id` | The plans that a plan waits for (P-85, migration 52). |
| `plan_changes` | `plan_id`, `revision`, `author`, `source_id` NULL, `source` NULL, `reason`, `operations`, `before`, `state`, `comment` | The last proposal of an approved plan (P-c148). `operations` and `before` are JSON. The states are `pending`, `approved`, `refused` and `cancelled`. |
| `plan_change_cards` | `plan_id`, `task_id`, `reference`, `stale` | Cards held by a pending proposal. The events of a card change set `stale` even if the card changes back. A resolution removes these rows. |
| `plan_change_refusals` | `plan_id`, `task_id`, `comment` | The last refusal for each blocked source card. A proposal from a different card does not remove the block. |
| `plan_merges` | `plan_id`, `target`, `kind`, `message`, `branch_commit`, `approved_by`, `reason`, `created_at` | The plans that wait for their automatic merge (P-84, migration 51). `reason` = why it stopped. |
| `merges` | `id`, `task_id`, `branch`, `branch_commit`, `target`, `merge_commit`, `kind`, `delete_branch`, `created_at`, `check_result`, `queued`, `new_commit`, `revert_commit` | The merges of the cards (P-34). `check_result`: empty, `passed` or `failed` (merged anyway, migration 33, P-42). `kind`: `merge` or `squash`. `delete_branch` = 1 until the dispatcher deletes the branch or finds a newer commit. `new_commit` = 1 when the merge made a new commit; 0 when the target already had the code and for merges before migration 48 (P-77). `revert_commit` is the commit of the revert; empty = not reverted. Migration 26 added this table and `projects.merge_prefs` (JSON: the last target and type). Migration 48 added `new_commit` and `revert_commit` (P-77). |
| `project_notes` | `id`, `project_id`, `body`, `author`, `pending`, `created_at`, `discarded_at` NULL | The memory of a project (P-43). `pending` = 1: a suggestion that the human did not accept. Migration 34 added this table. |
| `team_members` | `id`, `project_id`, `name`, `use_for`, `agent`, `model`, `effort`, `profile`, `guideline`, `created_at`, `updated_at`, `archived_at` NULL, `reserve` NULL | The members of the team of a project (P-130, rule 30, migration 66). `reserve`: JSON of the reserve agent, NULL = none (P-145, migration 73). `archived_at` NULL = active. The delete of the project deletes them. |
| `member_notes` | `id`, `member_id`, `body`, `author`, `created_at`, `updated_at` | The memory of a member of a team (P-131, migration 67). `author`: `human` or the name of the agent that added the note. |
| `member_note_changes` | `id`, `member_id`, `note_id`, `actor`, `action`, `old_body` NULL, `new_body` NULL, `created_at` | The history of the memory of a member (P-131, migration 67). `action`: `add`, `change` or `delete`. The rows stay, because Kartaro deletes the old rows of `events`. |
| `attachments` | `id`, `task_id`, `comment_id` NULL, `file`, `name`, `mime`, `size`, `created_at` | Files attached to a task (P-19). `file` is the file name in the `files/` directory (not the path); `name` is the display name; `size` is in bytes. `comment_id` is NULL (attachments belong to the task). Migration 13 added this table. |
| `plans` | `id`, `project_id`, `goal`, `agent`, `model`, `effort`, `profile`, `state`, `items`, `revision`, `reason`, `created_at`, `updated_at`, `edits`, `asked`, `previous`, `summary`, `same_agent` (P-72), `archived_at` NULL, `auto_merge`, `auto_fixes`, `chat_id` NULL, `chat_news` (P-105), `member_id` NULL (P-135), `shared_branch` (P-152), `conflict_base`, `conflict_branch`, `conflict_files` (P-153), `reviewers` NULL (P-154), `cost_limit_cents` NULL, `token_limit` NULL (P-c145) | The drafts of the agents (P-35). `items`: JSON list of the cards. `revision` grows with each draft. `reason`: why the plan failed. `edits`: JSON draft with the changes of the human, empty when there are none. `asked`: the draft that the human sent to the agent, empty after the answer. `previous`: JSON list of the cards before the last draft (P-36). Migration 27 added this table, migration 28 added `edits`, `asked` and `previous`, migration 29 `summary` (the decisions for all the cards, P-37). `archived_at` is the time the human archived the plan; NULL = not archived (migration 50, P-82). `auto_merge`: the reviewer whose approval permits the automatic merge, or empty. `auto_fixes`: the cards that Kartaro added to fix this merge (P-84). `shared_branch`: 1 = the cards start at the branch of the plan (migration 75, P-152). `approve_plan` sets 1 for new plans with many agents in a project with worktrees. It sets 0 for a plan with one agent and a plan in a project without worktrees. Plans approved before this change keep 0. `conflict_base` and `conflict_branch` are the commits of the base branch and of the branch of the plan of the last conflict; `conflict_files` is the JSON list of the conflict files (migration 76, P-153). `reviewers` is the JSON `{project, members}` of the reviewers of the final review of the plan; NULL follows the project (migration 77, P-154). |
| `schedules` | `id`, `project_id`, `name`, `enabled`, `action`, `timing`, `catch_up`, `overlap`, `next_at` NULL, `created_at`, `updated_at` | The schedules of a project (P-47, rule 23). `action`: JSON, `card` or `agent`. `timing`: JSON, `once`, `weekly`, `every` or `cron`. `next_at`: unix seconds; NULL = no start comes. Migration 37 added this table and `schedule_runs`. Migration 38 gave `every` a start: `{"every":{"hours":6,"start":<unix seconds>}}`. |
| `schedule_runs` | `id`, `schedule_id`, `due_at`, `state`, `reason`, `task_id` NULL, `agent`, `model`, `effort`, `profile`, `prompt`, `folder` NULL, `created_at`, `started_at` NULL, `ended_at` NULL, `mode` | One start of a schedule. `mode` is empty for the default (P-80, migration 49). `state`: `queued`, `starting`, `running`, `done`, `failed`, `cancelled`, `skipped`. `task_id`: the card that the schedule created. |
| `alerts` | `id`, `key` UNIQUE, `kind`, `project`, `task_id` NULL, `title`, `body`, `mark`, `created_at` | The events of the external alerts (P-109, migrations 60 and 63). `mark`: the status change, the run or the time that the check of a waiting alert reads. Its writes record no event. |
| `alert_deliveries` | `id`, `alert_id`, `destination`, `state`, `attempts`, `next_try_at`, `ended_at` NULL, `error` | One send of an alert to one destination (P-118, migration 63). Unique for `alert_id` and `destination`. `state`: `pending`, `sent`, `failed` or `dropped`. An alert with no delivery was only seen. The delivery goes away with its alert. Its writes record no event. |
| `alert_cursor` | `id` = 1, `seq` | The last event that the alerts read. No row: the alerts are off or did not start. |

Indexes: `tasks(project_id, status, position)`, `tasks(status)`, `task_tags(tag)`, `task_deps(waits_on_id)`, `tasks(parent_id)`, `comments(task_id, id)`, `comments(created_at)`, `task_changes(task_id, id)`, `task_changes(created_at)`, `work_log(task_id, id)`, `attachments(task_id, id)`, `runs(task_id, id)`, `merges(task_id, id)`, `tasks(plan_id)`, `team_members(project_id)`, `member_notes(member_id)`, `member_note_changes(member_id)`.

Times are Unix seconds.

`status_at` is the time the task entered its status column. A new task sets `status_at` to `created_at`. A status change sets `status_at` to the time of the change. Other writes (comments, tags, title) do not change `status_at`. Migration 3 added the column and set it to `updated_at` for old tasks.

## Task ID

The visible ID is `<project key>#<number>`, for example `api#12`.
`parse_reference` in `crates/core/src/model.rs` reads it.

A project key does not change after creation. `rename_project` changes only `name`. Task IDs keep the key.

Migration 4 added `projects.archived` (`0` = no, `1` = yes). Old projects start as not archived.
Migration 8 added `projects.paused` (`0` = no, `1` = yes). Old projects start as not paused.

Migration 9 added `tasks.lease_at` (unix time, NULL = no lease). Old tasks start with NULL.

Migration 10 added the `work_log` table (P-16).

Migration 11 added `projects.wip_limit` (0 = no limit, P-17).

Migration 12 added `tasks.seen_at` (G-43).
Migration 14 rejects invalid task statuses on insert and update.
Migration 15 adds `events.human_move` so the GUI can skip notifications for human moves.
Migration 16 adds `events.project_key`, so a `project.deleted` event keeps the project key.
Migration 17 adds `projects.icon` (empty = the first letter, G-59).
Migration 18 adds `projects.color` (empty = the color from the key, G-62).
Migration 19 removes the directory from `attachments.file`: the row holds only the file name, so the data directory can move.
Migration 20 adds the indexes `task_changes(created_at)` and `comments(created_at)` for the activity feed (G-44).
Migration 46 adds `projects.instructions` (empty = no instructions, P-69).
Migration 48 adds `merges.new_commit` (1 = the merge made a new commit) and `merges.revert_commit` (the commit of the revert, empty = not reverted, P-77).
Migration 50 adds `plans.archived_at` (NULL = not archived, P-82).
Migration 45 adds the table `merge_queue` and `merges.queued` (1 = the queue did the merge, P-67, P-68).
Migration 51 adds the table `plan_merges`, `runs.auto_approve`, `merge_queue.approved_by`, `plans.auto_merge` and `plans.auto_fixes` (P-84).
Migration 52 adds the table `plan_deps` (P-85).

Migration 53 adds `agent_sessions.title` (P-89).
Migration 54 adds `projects.forge` (`{}` = local merge), the tables `issue_links` and `requests`, and `merges.on_server` (1 = the git server did the merge) (P-90 to P-93).
Migration 55 adds `runs.stopping`: 1 while the process of a stopped run still ends, so the run keeps its slot (P-97).
Migration 56 adds `schedule_runs.stopping`: the same for an agent of a schedule (P-101).
Migration 57 adds `plans.chat_id`: the conversation of a project that started the plan. NULL = the human started it. `plans.chat_news` is 1 until the agent of the conversation gets the decision of the human (P-105).
Migration 61 adds `agent_sessions.unread` (P-112).
Migration 62 adds `agent_sessions.pinned` (P-113).
Migration 74 adds `agent_sessions.branch` (NULL = no worktree), the branch of the worktree of a "Run agent", and the view `card_worktrees`: the worktrees of the cards, from `runs` and `agent_sessions` (P-149).
Migration 66 adds the table `team_members` (P-130).
Migration 67 adds the tables `member_notes` and `member_note_changes` (P-131).
Migration 68 adds `member_id` (NULL = no member) to `tasks`, `runs` and `schedule_runs` (P-132). A card with a member has an empty `agent`. The workflow and the action of a schedule keep the member in their JSON (`member`, not there = no member).
Migration 69 adds `agent_sessions.member_id` (NULL = no member), the member of a conversation (P-133).

Migration 70 adds `plans.member_id` (NULL = no member), the member that makes the plan (P-135). The member of a draft card is in the JSON of `items`.
Migration 76 adds `plans.conflict_base`, `plans.conflict_branch` and `plans.conflict_files` (P-153).
Migration 77 adds `plans.reviewers` and `tasks.plan_review` (P-154). `plan_review` is 1 for the final review card of a plan with many agents; it is 0 for other tasks.

Migration 80 adds `plans.cost_limit_cents` and `plans.token_limit` (P-c145). Each value is a positive integer or NULL. NULL means there is no limit.
Migration 82 adds `code_rounds.check_state` (empty, `pending`, `failed` or `error`) and `code_rounds.check_note`, the text of a failure or an error (P-d20261229-2). A passed check is in `check_secs`.
Migration 81 adds the tables for proposals, their card holds and their source-card refusals (P-c148).
Migration 78 adds `runs.code_round` (0 = no verdict), the code round that a review run read last (P-c141).
Migration 79 adds `runs.escalation` (P-c142). It is 1 when the escalation agent did the run.
Migration 44 adds `project_notes.discarded_at` (NULL = not discarded, P-65).
Migration 43 adds `projects.setup_command` (empty = no setup) and `projects.setup_timeout_s` (default 600, P-64).
Migration 23 adds `project_repos.path`, `projects.check_command`, `projects.check_timeout_s`, `code_rounds.check_secs` and `tasks.parent_id`.

Each migration is one `IMMEDIATE` transaction, with the read of the version in it. Two processes that start together do not run the same migration.

Migration 13 added the `attachments` table (P-19). The attachment files are in `files/` next to the database (`~/.kartaro/files` by default). The services join the directory and the file name when they read or write the files.

## Statuses

| Status | Label | Finished |
|---|---|---|
| `backlog` | Backlog | no |
| `todo` | Todo | no |
| `doing` | Doing | no |
| `awaiting_human` | Awaiting human | no |
| `review` | Review | no |
| `done` | Done | yes |
| `archived` | Archived | yes |

The columns are fixed. The order above is the board order.

## Priority

`P0` (highest) to `P3`. A task without a priority sorts as `P2` (`DEFAULT_PRIORITY`).
A value outside P0–P3 gives an error: `unknown priority 'P4'; use P0, P1, P2 or P3`.

## Position

`position` is a REAL. It orders the tasks inside one column.

- A new task or a moved task goes to the end of the column: `MAX(position) + 1`.
- Drag and drop in the GUI sets the middle value between the two neighbours.

Projects also have a `position`. A new project goes to the end (`MAX(position) + 1`).
`reorder_project` sets the middle value between the visible neighbours, or `MAX(position) + 1` at the end. When no value is free between the neighbours, the visible projects get the positions 0, 1, 2, ... first.
Archived projects do not count in the order.

## Tags

`clean_tags` splits on commas and spaces, removes every `#`, makes the text lowercase, sorts, and removes duplicates.
`"Auth, ui"` becomes `["auth", "ui"]`. `"#a#b"` becomes `"ab"`.

## Repo identity

`crates/core/src/repo.rs` gives the identities of a directory, best match first:

1. Each git remote (`origin` first), normalized: no scheme, no user, no port, no `.git`, lowercase.
   `git@github.com:Acme/API.git` and `https://github.com/acme/api` both become `github.com/acme/api`.
2. `path:<repo root>` (or `path:<directory>` when it is not a git repo).
3. For a linked git worktree, also `path:<root of the main repository>` (P-33).

`Service::resolve_project(dir)` returns the project linked to the first identity that matches.
