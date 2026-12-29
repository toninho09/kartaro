# Crates and platform code

Index: [architecture.md](../architecture.md).

## Goal

Kartaro is a kanban board that humans and AI agents share.
Humans use a native GUI (GPUI).
Agents use MCP.
Both use the same SQLite file.

## Crates

| Crate | Path | Content | Depends on |
|---|---|---|---|
| `kartaro-core` | `crates/core` | Model, SQLite, business rules, events, search, repo identity. | `rusqlite` (bundled), `serde` |
| `kartaro-mcp` | `crates/mcp` | MCP server over stdio (`rmcp`), text replies. | core |
| `kartaro-gui` | `crates/gui` | GPUI app and notifications. On macOS also the menu bar item and the Dock badge, on Linux the tray icon. | core, `gpui`, `gpui-component`, `objc2-app-kit`, `ksni` |
| `kartaro` | `crates/cli` | The binary. `clap` commands. | core, mcp, gui |

`kartaro-core` has no GPUI dependency.
The core and MCP tests compile without the GUI.

### Core modules

| File | Content |
|---|---|
| `crates/core/src/model.rs` | `Status`, `Actor`, `Project`, `Task`, `Comment`, `Event`, `NewTask`, `TaskUpdate`, ID helpers. `model/`: `question.rs`, `code.rs`, `activity.rs`, `time.rs` (dates). |
| `crates/core/src/db.rs` | Data folder, connection, PRAGMAs, migrations. |
| `crates/core/src/backup.rs` | Daily copies of the database, the copies from before an update (A-34) and the restore (A-22). |
| `crates/core/src/service.rs` | `Service`: all reads and writes. This file has the create, the claim and the delete of the tasks. `service_query.rs` has the reads, `service_update.rs` the changes, `service_rows.rs` the SQL rows. |
| `crates/core/src/service_project.rs`, `service_question.rs`, `service_attachment.rs`, `service_code.rs`, `service_comment.rs`, `service_event.rs` | The other parts of the board: projects, questions, attachments, code rounds, comments and work log, events. |
| `crates/core/src/journal.rs` | The service log (A-29). |
| `crates/core/src/sandbox.rs` | The policy of the sandbox of an agent (A-35). |
| `crates/core/src/workflow.rs`, `service_workflow.rs` | Types and rules of the workflow (P-32). |
| `crates/core/src/plan.rs`, `service_plan.rs` | Types and rules of the plans of agents (P-35). |
| `crates/core/src/session.rs`, `service_session.rs` | The conversations of the agent CLIs: start, continue, find the ID (P-39). |
| `crates/core/src/watch.rs` | The wait for a change of the database (A-24). |
| `crates/core/src/service_storage.rs` | The space of the data folder and the cleanup (P-53). |
| `crates/core/src/service_memory.rs` | Rules of the memory of a project (P-43). |
| `crates/core/src/merge_check.rs` | The check of the merged code before a merge (P-42). |
| `crates/core/src/usage.rs` | The tokens and the cost from the files of the CLIs (P-40). |
| `crates/core/src/service_queue.rs`, `dispatch/merges.rs` | The merge queue and its process (P-67). |
| `crates/core/src/forge.rs`, `forge/`, `service_forge.rs` | GitHub and GitLab through `gh` and `glab`, and the import of issues (P-90, P-91). |
| `crates/core/src/alert.rs`, `service_alert.rs`, `dispatch/alerts.rs` | The external alerts: the queue, the rules of the send and the process that sends (P-108, P-109, P-110). |
| `crates/core/src/http.rs` | The HTTP client of the integrations (P-117). |
| `crates/core/src/integrations/` | The services that get the alerts: `telegram.rs`, `slack.rs`, `ntfy.rs`. |
| `crates/core/src/request.rs`, `service_request.rs`, `dispatch/requests.rs` | The pull requests: the push, the rules and the follow-up (P-92, P-93). |
| `crates/core/src/service_digest.rs` | What happened while the human was away (P-68). |
| `crates/core/src/merge.rs` | The merge of the branch of a card with git (P-34). |
| `crates/core/src/revert.rs` | The git revert of the merges of a card or a plan. |
| `crates/core/src/dispatch.rs`, `worktree.rs` | Start of the agents of the workflow (`dispatch/`: `exec.rs` is the process of one run, `logs.rs`, `process.rs`), git worktrees (P-33). |
| `crates/core/src/service_chat.rs` | The conversations of a project, with no card (P-89). |
| `crates/core/src/acp.rs`, `service_acp.rs`, `dispatch/acp.rs` | The ACP client, the messages between the board and the conversation, the process of a conversation (P-80). |
| `crates/core/src/files.rs` | The files of the folder of a conversation, their search and the `@path` mentions (P-127). |
| `crates/core/src/platform/` | All the code that depends on the operating system: processes, shell, scripts, socket, terminal apps, inotify (A-27). |
| `crates/core/src/gui_client.rs` | One request to the GUI that runs. The CLI, the MCP server and a second GUI use it. |
| `crates/core/src/filter.rs` | Search parser to SQL `WHERE` with parameters. |
| `crates/core/src/repo.rs` | Directory → repository identities. |

## Code for one operating system

`crates/core/src/platform/` and `crates/gui/src/platform/` have all the code for one system (A-27).
`mod.rs` selects the system with `cfg`.
Each system gives the same functions and constants.
In the core, `unix/` has the code that macOS and Linux share.
A system without a module gives a `compile_error!`.

- The other modules call `platform` and do not name a system.
  `make platform-check` finds code that breaks this rule.
  The comment `platform-check: allow` permits the next line.
- The names tell what the caller wants, for example `kill_tree`, not how the system does it.
- `platform` has no business rules.
- `windows/` is experimental (A-28).
  A process tree is a job object.
  A different Kartaro process has no handle of the job, so it follows the parents of the processes.
  `posix_script.rs` has the script that `unix/` and Git Bash share.
