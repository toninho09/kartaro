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
Migration 57 adds `plans.chat_id`: the conversation of a project that started the plan.
NULL = the human started it.
`plans.chat_news` is 1 until the agent of the conversation gets the decision of the human (P-105).
Migration 61 adds `agent_sessions.unread` (P-112).
Migration 62 adds `agent_sessions.pinned` (P-113).
Migration 74 adds `agent_sessions.branch` (NULL = no worktree), the branch of the worktree of a "Run agent", and the view `card_worktrees`: the worktrees of the cards, from `runs` and `agent_sessions` (P-149).
Migration 89 adds the table `revert_cards`: the cards that revert with a conflict (P-d20261230-3).
Migration 93 adds the table `merge_cards`: `task_id`, `source`, `target` and `delete_source` of a card that merges two branches (P-d20261231).
`delete_source` = 1 until Kartaro tries to delete the source.
Migration 94 copies the last merge method of a project from `merge_prefs` to `merge_kind` in `projects.workflow` (P-d20261231-2).
Migration 66 adds the table `team_members` (P-130).
Migration 67 adds the tables `member_notes` and `member_note_changes` (P-131).
Migration 68 adds `member_id` (NULL = no member) to `tasks`, `runs` and `schedule_runs` (P-132).
A card with a member has an empty `agent`.
The workflow and the action of a schedule keep the member in their JSON (`member`, not there = no member).
Migration 69 adds `agent_sessions.member_id` (NULL = no member), the member of a conversation (P-133).

Migration 70 adds `plans.member_id` (NULL = no member), the member that makes the plan (P-135).
The member of a draft card is in the JSON of `items`.
Migration 76 adds `plans.conflict_base`, `plans.conflict_branch` and `plans.conflict_files` (P-153).
Migration 77 adds `plans.reviewers` and `tasks.plan_review` (P-154).
Migration 91 adds `draft_reviews`, `plan_questions`, `plans.draft_review` and `agent_sessions.draft_review` (P-d20261230-11).
Migration 92 adds `plans.last_card` (P-d20261230-15).
`plan_review` is 1 for the final review card of a plan with many agents; it is 0 for other tasks.

Migration 80 adds `plans.cost_limit_cents` and `plans.token_limit` (P-c145).
Each value is a positive integer or NULL.
NULL means there is no limit.
Migration 85 adds `plans.target_branch` (empty = the base branch of the project, P-d20261230).
Migration 86 adds `project_checks` for the ordered check commands of a project and removes `projects.check_command` and `projects.check_timeout_s` (P-c160).
Migration 87 adds `projects.check_mode` (`sequential` = the default, or `parallel`, P-c165).
Migration 88 adds `projects.check_on_failure` (`stop` = the default, or `run-all`, P-c166).
Migration 82 adds `code_rounds.check_state` (empty, `pending`, `failed` or `error`) and `code_rounds.check_note`, the text of a failure or an error (P-d20261229-2).
A passed check is in `check_secs`.
Migration 81 adds the tables for proposals, their card holds and their source-card refusals (P-c148).
Migration 78 adds `runs.code_round` (0 = no verdict), the code round that a review run read last (P-c141).
Migration 79 adds `runs.escalation` (P-c142).
It is 1 when the escalation agent did the run.
Migration 44 adds `project_notes.discarded_at` (NULL = not discarded, P-65).
Migration 43 adds `projects.setup_command` (empty = no setup) and `projects.setup_timeout_s` (default 600, P-64).
Migration 23 adds `project_repos.path`, `projects.check_command`, `projects.check_timeout_s`, `code_rounds.check_secs` and `tasks.parent_id`.

Each migration is one `IMMEDIATE` transaction, with the read of the version in it.
Two processes that start together do not run the same migration.

Migration 13 added the `attachments` table (P-19).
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
3. For a linked git worktree, also `path:<root of the main repository>` (P-33).

`Service::resolve_project(dir)` returns the project linked to the first identity that matches.
