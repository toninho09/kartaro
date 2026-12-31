# Data model

The database is `~/.kartaro/kartaro.db` (or `$KARTARO_HOME/kartaro.db`).
The daily copies (A-22) and the copies from before an update (A-34) are in `backups/` next to it.

## Files

Read only the file of your topic.
The paths in "Code" are in `crates/core/src/`, unless they start with `crates/`.

| File | Topics | Code |
|---|---|---|
| [data-model/general.md](data-model/general.md) | PRAGMAs, Migrations, Task ID, Migration list, Statuses, Priority, Position, Tags, Repo identity | `db.rs`, `model.rs` |
| [data-model/tables-board.md](data-model/tables-board.md) | projects, project_repos, tasks, task_tags, task_deps, issue_links, requests, comments, code_rounds, code_commits, events, task_changes | `db.rs` |
| [data-model/tables-agents.md](data-model/tables-agents.md) | work_log, runs, agent_limits, agent_sessions, acp_requests, merge_queue, plan_deps, plan_changes, plan_merges, merges, project_notes, team_members, member_notes, coordinator_state, coordinator_notes, coordinator_log, coordinator_inbox, talk_spend | `db.rs` |
| [data-model/tables-other.md](data-model/tables-other.md) | attachments, plans, schedules, schedule_runs, alerts, alert_deliveries, alert_cursor, Indexes, Times | `db.rs` |
