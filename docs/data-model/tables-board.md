# Tables: projects, tasks, comments, code

Index: [data-model.md](../data-model.md).

## Tables: projects, tasks, comments, code

### `projects`

Columns: `id`, `key` UNIQUE, `name`, `position`, `agents_can_finish`, `next_number`, `archived`, `paused`, `wip_limit`,
`icon`, `color`, `setup_command`, `setup_timeout_s`, `instructions`, `workflow`,
`forge`, `sandbox`, `check_mode`, `check_on_failure`

`workflow` is the JSON of the rules and limits, `{}` = all off (P-32, migration 25).
It also has the reviewers: `review_name`, `extra_reviewers`, `review_order` and `last_reviewer_id`; a JSON with no such field has one reviewer (P-122).
`next_number` gives the task numbers.
`archived` hides the project from the sidebar and the lists.
`paused` stops new task claims by agents (P-14).
`wip_limit` is the maximum cards in `doing`, 0 = no limit (P-17).
`icon` is a name from `PROJECT_ICONS`; empty shows the first letter of the key (G-59).
`color` is a value from `PROJECT_COLORS`; empty uses the color from the key (G-62).
The ordered check commands are in `project_checks` (migration 86, P-c160).
`check_mode` is `sequential` (the default) or `parallel` (migration 87, P-c165).
`check_on_failure` is `stop` (the default) or `run-all` (migration 88, P-c166).
`instructions` is the text of the project that the prompts of the agents get; empty = none, maximum 8 KiB (migration 46, P-69).
`sandbox` is the JSON of the sandbox choice: `on`, `writable`, `hidden`, `allowed`, `blocked`; `{}` = off with no extra paths (migration 58, A-38).
`workflow` also has the escalation agent: `escalation` (the agent, empty = off) and `escalation_rounds` (1 to 20, default 2; P-c142).

### `project_checks`

Columns: `project_id`, `position`, `command`, `timeout_s`

Each row is one check command of a project.
`position` gives the order, and `timeout_s` gives its time limit in seconds.
The table has no rows when the project has no check.
The table replaces `projects.check_command` and `projects.check_timeout_s` (migration 86, P-c160).

### `project_repos`

Columns: `project_id`, `remote` UNIQUE, `path` NULL

One project can have many repo identities.
`path` is the local folder of the repo; NULL = not known (migration 23, A-21).

### `tasks`

Columns: `id`, `project_id`, `number`, `title`, `description`, `status`, `position` REAL, `priority` NULL,
`human_only`, `owner` NULL, `created_by`, `created_at`, `updated_at`, `status_at`, `steps`, `lease_at` NULL,
`seen_at` NULL, `parent_id` NULL, `plan_id` NULL, `plan_item` NULL, `agent` NULL, `model`, `effort`, `profile`,
`member_id` NULL, `reviewers` NULL, `round_reviewers` NULL, `plan_review` 0

UNIQUE (`project_id`, `number`).
`status_at` is the time the task entered the current status.
`steps` is JSON `[{text, done}]` (migration 7).
`lease_at` is the time of the last signal from the owner agent (migration 9, P-15).
`seen_at` is the time the human last opened the task; NULL = never opened (migration 12, G-43).
`parent_id` is the parent of a subtask, `ON DELETE CASCADE` (migration 23, P-30).
`plan_id` and `plan_item` are the plan of the card and its position from 1 (migration 29, P-37).
`agent` and `model` are the choice of the human; `agent` NULL = the workflow decides, `model` empty = the default (migration 32, P-41).
`reviewers` is the JSON `{project, members}` of the reviewers that the human chose (P-142); NULL = the card follows the project.
`project` is NULL (all reviewers of the project) or a list of `Reviewer` IDs, and `members` is a list of member IDs.
`round_reviewers` has the same JSON: the choice of the present review round (P-143).
A trigger copies `reviewers` to it when the card goes to `review`; "Send to reviewer" copies it too.
`plan_review` = 1 marks the final review card of a plan with many agents (migration 77, P-154); it has no `plan_item`.

### `task_tags`

Columns: `task_id`, `tag`

Lowercase.
No `#`.

### `task_deps`

Columns: `task_id`, `waits_on_id`

`task_id` waits on `waits_on_id`.
The tasks that wait on a task are its `blocks`.
The Service calculates the list; the database does not store it (G-20).

### `issue_links`

Columns: `task_id`, `project_id`, `host`, `path`, `number`, `url`

The issue that made a card.
UNIQUE for the project, the host, the path and the number (P-91).

### `requests`

Columns: `task_id` or `plan_id`, the host, the path, the number, the URL, the branch, the target, the last pushed commit, the state, the CI, the review

The pull requests and merge requests (P-92).

### `comments`

Columns: `id`, `task_id`, `author_kind`, `author`, `kind`, `body`, `data` JSON NULL, `created_at`, `edited_at` NULL

`kind`: `note`, `question`, `answer`.
Body limit: 16 KiB.
`data`: the questions of a `question` comment, the answers of an `answer` comment.
For a line note, `{"severity":"blocker"}`, `"major"` or `"minor"` when a reviewer point made the note (P-c139); a human note and an old note have NULL.
`edited_at` is NULL until the comment is edited.
Migration 2 renamed `options` to `data` and converted old options.
Migration 5 added `edited_at`.
Migration 21 added `round_id`, `path`, `line`, `side` (`old`/`new`) and `code` (the quoted line) for line notes (G-80); they are NULL for other comments.
Migration 22 added `start_line` and `start_side`, the first line of a note on many lines (G-82).
They are NULL for a note on one line; then `line` and `side` are also the first line.
`line` is always the last line, and `code` holds all the quoted lines.
Migration 41 added `resolved_at` and `resolved_by`; NULL = the note is open (P-58).

### `code_rounds`

Columns: `id`, `task_id`, `round`, `author_kind`, `author`, `branch` NULL, `base` NULL, `files` JSON, `added`,
`removed`, `patch` NULL, `created_at`, `check_secs` NULL, `check_state`, `check_note`

One code round of a task (M-21).
UNIQUE (`task_id`, `round`).
`files` is `[{path, old_path, added, removed, shown, image}]`.
`image` is the file name of the copy of an image in `files/` (M-22); it is absent when the file is not an image or the image is past a limit.
`patch` is the combined patch; NULL when the commits are not one chain.
Migration 21 added this table.
`check_secs` is the run time of the passed check (migration 23, P-29); NULL = no check.
Migration 41 added `from_sha` and `to_sha` (the commit before the code and the last commit; NULL = not one chain) and `since_patch` (the changes since the last round; NULL = not known, P-58).

### `code_commits`

Columns: `round_id`, `ord`, `sha`, `subject`, `author`, `committed_at`, `patch`

The commits of a round, oldest first, with the patch of each commit.
Migration 21 added this table.

### `events`

Columns: `seq` AUTOINCREMENT, `kind`, `project_id`, `task_id`, `created_at`, `human_move`, `project_key`

See [architecture.md](../architecture/runtime.md#event-feed).
`project_key` is the key of the project at event time.

### `task_changes`

Columns: `id`, `task_id`, `field`, `old_value`, `new_value`, `actor_kind`, `actor_name`, `created_at`

The history of a task from updates, claims, questions and answers (A-14).
`field`: `status`, `priority`, `tags`, `owner`, `title`, `parent`, `agent`, `code`, `check`, `merge`, `revert`.
Values are text for display.
Migration 6 added this table.
