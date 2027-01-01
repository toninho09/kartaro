# PRAGMAs, migrations, IDs, statuses

Index: [data-model.md](../data-model.md).

## PRAGMAs

`journal_mode=WAL`, `synchronous=NORMAL`, `busy_timeout=5000`, `foreign_keys=ON`.

## Migrations

`crates/core/src/db.rs` has the list `MIGRATIONS`.
Entry `n` sets `PRAGMA user_version = n + 1`.
At open, the code runs the entries after the current `user_version`.
Add new migrations at the end.
Do not edit old entries.

## Task ID

The visible ID is `<project key>#<number>`, for example `api#12`.
`parse_reference` in `crates/core/src/model.rs` reads it.

A project key does not change after creation.
`rename_project` changes only `name`.
Task IDs keep the key.

Migration 4 added `projects.archived` (`0` = no, `1` = yes).
Old projects start as not archived.
Migration 8 added `projects.paused` (`0` = no, `1` = yes).
Old projects start as not paused.

Migration 9 added `tasks.lease_at` (unix time, NULL = no lease).
Old tasks start with NULL.

Migration 10 added the `work_log` table.

Migration 11 added `projects.wip_limit` (0 = no limit).

Migration 12 added `tasks.seen_at`.
Migration 14 rejects invalid task statuses on insert and update.
Migration 15 adds `events.human_move` so the GUI can skip notifications for human moves.
Migration 16 adds `events.project_key`, so a `project.deleted` event keeps the project key.
Migration 17 adds `projects.icon` (empty = the first letter).
Migration 18 adds `projects.color` (empty = the color from the key).
Migration 19 removes the directory from `attachments.file`: the row holds only the file name, so the data directory can move.
Migration 20 adds the indexes `task_changes(created_at)` and `comments(created_at)` for the activity feed.
Migration 46 adds `projects.instructions` (empty = no instructions).
Migration 48 adds `merges.new_commit` (1 = the merge made a new commit) and `merges.revert_commit` (the commit of the revert, empty = not reverted).
Migration 50 adds `plans.archived_at` (NULL = not archived).
Migration 45 adds the table `merge_queue` and `merges.queued` (1 = the queue did the merge).
Migration 51 adds the table `plan_merges`, `runs.auto_approve`, `merge_queue.approved_by`, `plans.auto_merge` and `plans.auto_fixes`.
Migration 52 adds the table `plan_deps`.

Migration 53 adds `agent_sessions.title`.
Migration 54 adds `projects.forge` (`{}` = local merge), the tables `issue_links` and `requests`, and `merges.on_server` (1 = the git server did the merge).
Migration 55 adds `runs.stopping`: 1 while the process of a stopped run still ends, so the run keeps its slot.
Migration 56 adds `schedule_runs.stopping`: the same for an agent of a schedule.
Migration 57 adds `plans.chat_id`: the conversation of a project that started the plan.
NULL = the human started it.
`plans.chat_news` is 1 until the agent of the conversation gets the decision of the human.
Migration 61 adds `agent_sessions.unread`.
Migration 62 adds `agent_sessions.pinned`.
Migration 74 adds `agent_sessions.branch` (NULL = no worktree), the branch of the worktree of a "Run agent", and the view `card_worktrees`: the worktrees of the cards, from `runs` and `agent_sessions`.
Migration 89 adds the table `revert_cards`: the cards that revert with a conflict.
Migration 93 adds the table `merge_cards`: `task_id`, `source`, `target` and `delete_source` of a card that merges two branches.
`delete_source` = 1 until Kartaro tries to delete the source.
Migration 94 copies the last merge method of a project from `merge_prefs` to `merge_kind` in `projects.workflow`.
Migration 95 adds the autonomous mode: `projects.coordinator` and the tables `coordinator_*` and `talk_spend`.
It also adds `plans.hold_merge` and `tasks.hold_merge` (1 = the merge into the base branch waits for the human).
`team_members.created_by` is the agent that made the member; empty = the human.
`draft_reviews.change_revision` is the proposal that the review decides; NULL = a review of the draft.
Migration 96 adds `coordinator_state.options`: the options that the conversation of the coordinator knows.
Migration 97 adds `agent_sessions.coordinator`: the conversation is or was a coordinator.
Migration 66 adds the table `team_members`.
Migration 67 adds the tables `member_notes` and `member_note_changes`.
Migration 68 adds `member_id` (NULL = no member) to `tasks`, `runs` and `schedule_runs`.
A card with a member has an empty `agent`.
The workflow and the action of a schedule keep the member in their JSON (`member`, not there = no member).
Migration 69 adds `agent_sessions.member_id` (NULL = no member), the member of a conversation.

Migration 70 adds `plans.member_id` (NULL = no member), the member that makes the plan.
The member of a draft card is in the JSON of `items`.
Migration 76 adds `plans.conflict_base`, `plans.conflict_branch` and `plans.conflict_files`.
Migration 77 adds `plans.reviewers` and `tasks.plan_review`.
Migration 91 adds `draft_reviews`, `plan_questions`, `plans.draft_review` and `agent_sessions.draft_review`.
Migration 92 adds `plans.last_card`.
`plan_review` is 1 for the final review card of a plan with many agents; it is 0 for other tasks.

Migration 80 adds `plans.cost_limit_cents` and `plans.token_limit`.
Each value is a positive integer or NULL.
NULL means there is no limit.
Migration 85 adds `plans.target_branch` (empty = the base branch of the project).
Migration 86 adds `project_checks` for the ordered check commands of a project and removes `projects.check_command` and `projects.check_timeout_s`.
Migration 87 adds `projects.check_mode` (`sequential` = the default, or `parallel`).
Migration 88 adds `projects.check_on_failure` (`stop` = the default, or `run-all`).
Migration 82 adds `code_rounds.check_state` (empty, `pending`, `failed` or `error`) and `code_rounds.check_note`, the text of a failure or an error.
A passed check is in `check_secs`.
Migration 81 adds the tables for proposals, their card holds and their source-card refusals.
Migration 78 adds `runs.code_round` (0 = no verdict), the code round that a review run read last.
Migration 79 adds `runs.escalation`.
It is 1 when the escalation agent did the run.
Migration 44 adds `project_notes.discarded_at` (NULL = not discarded).
Migration 43 adds `projects.setup_command` (empty = no setup) and `projects.setup_timeout_s` (default 600).
Migration 23 adds `project_repos.path`, `projects.check_command`, `projects.check_timeout_s`, `code_rounds.check_secs` and `tasks.parent_id`.

Each migration is one `IMMEDIATE` transaction, with the read of the version in it.
Two processes that start together do not run the same migration.

Migration 13 added the `attachments` table.
The attachment files are in `files/` next to the database (`~/.kartaro/files` by default).
The services join the directory and the file name when they read or write the files.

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

The columns are fixed.
The order above is the board order.

## Priority

`P0` (highest) to `P3`.
A task without a priority sorts as `P2` (`DEFAULT_PRIORITY`).
A value outside P0–P3 gives an error: `unknown priority 'P4'; use P0, P1, P2 or P3`.

## Position

`position` is a REAL.
It orders the tasks inside one column.

- A new task or a moved task goes to the end of the column: `MAX(position) + 1`.
- Drag and drop in the GUI sets the middle value between the two neighbours.

Projects also have a `position`.
A new project goes to the end (`MAX(position) + 1`).
`reorder_project` sets the middle value between the visible neighbours, or `MAX(position) + 1` at the end.
When no value is free between the neighbours, the visible projects get the positions 0, 1, 2, ... first.
Archived projects do not count in the order.

## Tags

`clean_tags` splits on commas and spaces, removes every `#`, makes the text lowercase, sorts, and removes duplicates.
`"Auth, ui"` becomes `["auth", "ui"]`.
`"#a#b"` becomes `"ab"`.

## Repo identity

`crates/core/src/repo.rs` gives the identities of a directory, best match first:

1. Each git remote (`origin` first), normalized: no scheme, no user, no port, no `.git`, lowercase.
   `git@github.com:Acme/API.git` and `https://github.com/acme/api` both become `github.com/acme/api`.
2. `path:<repo root>` (or `path:<directory>` when it is not a git repo).
3. For a linked git worktree, also `path:<root of the main repository>`.

`Service::resolve_project(dir)` returns the project linked to the first identity that matches.
