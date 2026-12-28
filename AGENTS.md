# AGENTS.md

Kartaro is a native kanban board (Rust, GPUI, macOS and Linux; Windows is experimental) that humans and AI agents share.
Humans use the GUI. Agents use MCP (`kartaro mcp`, stdio). Both open one SQLite file.

## Commands

Use `make`, not raw `cargo`. The targets print one line on success and only the errors on failure.

| Task | Command |
|---|---|
| All checks (run before you finish) | `make check` |
| Format | `make fmt` |
| Fast tests while you work on one crate | `make test-core`, `make test-app` (the shared code), `make test-mcp`, `make test-web`, `make test-cli`, `make test-gui` |
| One test file, or one test | `make test-core FILE=merge`, `make test-core FILE=merge TEST=squash` (`FILE=unit`: the tests in `src/`) |
| Line coverage (all the crates but the GUI, ≥ 90% for each file) | `make coverage` |
| Check the dependencies (run after you change one) | `make deny` |
| Build the binary | `make build` |
| Open the GUI with test data | `make seed run` |
| See the GUI (PNG you can read) | `make shot` (`OPEN=api#1` opens a task dialog) |
| Update the doc screenshots | `make docs-shots` (`ONLY="board task-dark"` makes only those; name the images that your change affects) |
| Test on Windows from Linux (VM) | `docs/windows-vm.md` |
| Make a release (only when the user asks) | `docs/development.md`, "Make a release" |
| Check the web interface in a real Chrome | `make web-check` (`OUT_WEB=<folder>` saves screenshots) |
| List all targets | `make` |

`make test-core`, `make test-app`, `make test-mcp` and `make test-web` do not build GPUI. `make test-cli` builds the binary, thus the GUI. Use the fast targets first. Run `make check` at the end.

While you work, run only the test of your change, with `FILE` and `TEST` (about 5 s, build included). Then run the file, then the crate. `make check` takes about 70 s: run it one time, at the end. Tips and times: `docs/development.md`, "Fast development loop".

## Context budget

All the text that you read stays in your context. Find the place first, then read only that part.

- For code, call `codegraph_explore` first, with the exact names of the symbols and `maxFiles` from 3 to 5. Do not read again the source that it shows.
- Do not read a full file of more than 300 lines. Find the line with `grep -n`, then read that range. This applies to `cat` and `sed` too.
- Do not print many large files in one command.
- In `docs/`, read the index, then only the file of your area.
- In `docs/decisions/`, find the ID with `grep`. To add a decision, read only the end of the file.
- For a diff, start with `git diff --stat`, then read one file at a time. A review still reads the full diff.
- These limits are for text that you do not need. Read more when the change needs it.

## Map

| Path | Content |
|---|---|
| `crates/core/src/service.rs` | All reads, writes and business rules. Start here: it has the create, the claim and the delete of the tasks. `service_query.rs` has the reads, `service_update.rs` the changes, `service_rows.rs` the SQL rows. `service_{project,reviewers,question,attachment,code,comment,event,team,team_memory}.rs` have the other parts of the board. |
| `crates/core/src/journal.rs` | The service log: errors, warnings and operations. |
| `crates/core/src/model.rs` | Types: `Status`, `Task`, `TaskUpdate`, `Actor`. `model/`: questions, code rounds, activity, dates. |
| `crates/core/src/db.rs` | Schema and migrations. |
| `crates/core/src/backup.rs` | Daily copies of the database, restore. |
| `crates/core/src/service_workflow.rs` | Rules of the workflow. `dispatch.rs` starts the agents (`dispatch/exec.rs` is the process of one run), `worktree.rs` makes the worktrees. |
| `crates/core/src/filter.rs` | Search syntax → SQL. |
| `crates/mcp/src/lib.rs` | MCP tools. `args.rs` has their arguments, `format.rs` makes the text replies, `output.rs` the structured content, `schema.rs` the small tool schemas. |
| `crates/app/src/` | What each interface for a human needs, with no user interface (A-45): `board.rs` (the views and the read of the cards), `overview.rs` (the counts), `runs.rs`, `worker.rs` (the steps of the dispatcher and the wait for a change), `notices.rs` (the notifications and the sounds), `undo.rs`, `merge.rs`, `request.rs`, `revert.rs`, `queue.rs` (the steps of each git dialog), `summary.rs` (the lines of their state), `diff.rs` (the reader of patches), `agents.rs` (the start of an agent), `work.rs` (the rows of "Agents" and the actions of a run), `talks.rs` (the state of a conversation), `conversation.rs` (its messages), `completion.rs` (the menus `/` and `@`), `plans.rs` and `draft.rs` (the plans and the page of a draft), `chart.rs` (the rows of a time axis), `schedules.rs` (with the calendar), `away.rs`, `issues.rs`, `filter.rs`, `reviewers.rs`, `projects.rs`, `costs.rs`, `guide.rs`, `copy.rs`, `text.rs`, and for the settings `settings.rs`, `workflow.rs`, `autonomy.rs`, `budget.rs`, `integrations.rs`, `clis.rs` (the agent CLIs) and `first_commit.rs`. |
| `crates/gui/src/app.rs` | GUI state and the main render. `app/start.rs` makes the state, `navigation.rs` moves between the views, `keys.rs` has the shortcuts, `widgets.rs` the small shared elements. |
| `crates/gui/src/app/{actions,reload,undo,prefs,filter_box,header,bench}.rs` | Writes, reads of the board, Undo, changes of `config.toml`, filter box, header and toast, scroll bench. |
| `crates/gui/src/app/windows.rs` | The extra board windows, and what they share with the main window. |
| `crates/gui/src/app/*.rs` | GUI views: `sidebar`, `switcher` (the project switcher), `board`, `detail`, `question` (answer form), `dialogs`, `settings`, `palette`, `agents` (all the agents at work), `review` (list "To review"), `revert` (revert dialog), `schedules/` (list, dialog, calendar), `costs` (costs of a project), `chats` (conversations of a project), `guide` ("Getting started"), `answer_window` (small window of the menu bar item). |
| `crates/gui/src/app/{detail,board}/` | Parts of the task dialog (`agent`, `attachments`, `new_card`, `fields`, `menus`, `text`) and of the board (`card`, `column`, `lanes`). |
| `crates/gui/src/theme.rs` | Themes, status and priority colors, icons. The colors are in `crates/app/src/palette.rs` and `crates/app/themes/kartaro.json`, for the two interfaces. |
| `crates/core/src/config.rs` | `config.toml`. `config/gui.rs` has the `[gui]` section, `config/agents.rs` the agent CLIs. `prompts.rs` has the default prompts. |
| `crates/web/src/` | The web interface of `kartaro serve` (P-151, P-153). `lib.rs` has the server and the routes, `login.rs` the token, `shell.rs` the frame of the pages, `address.rs` the values of an address, `theme.rs` the CSS of the colors, `ui.rs` the small elements. `board.rs`, `feed.rs`, `card.rs` and `projects.rs` are the pages, `actions.rs` and `card_actions.rs` the writes, `layer.rs` the menus, `code.rs` the code panel, `git.rs` the merge, the request and the revert, `jobs.rs` the long work, `agents.rs`, `talk.rs` and `chats.rs` the agents and their conversations, `plans.rs`, `draft.rs`, `chart.rs`, `schedules.rs`, `costs.rs`, `issues.rs` and `away.rs` the pages of a project, `settings.rs` and `settings/` the settings, `setup.rs` the new project and the choice of a folder, `guide.rs` "Getting started", `live.rs` the dispatcher and the news for the pages, `assets/app.js` and `assets/talk.js` the code of the browser. See `docs/web.md`. |
| `crates/cli/src/main.rs` | CLI commands. `args.rs` has their arguments, `watch.rs` has `kartaro watch`. |
| `packaging/`, `scripts/package-*.sh` | The files of a release for each OS: the archives, the AppImage, the Windows installer, `Kartaro.app` and the Homebrew cask (`docs/development.md`). |
| `crates/core/src/plan.rs`, `service_plan.rs` | Plan with an agent: the draft of the cards. |
| `crates/core/src/session.rs`, `service_session.rs` | The conversations of the agent CLIs, to continue an agent. |
| `crates/core/src/models.rs` | The models and the profiles that the agent CLIs know. |
| `crates/core/src/usage.rs` | The time, tokens and cost of the agents. |
| `crates/core/src/schedule.rs`, `service_schedule.rs` | The schedules of a project. |
| `crates/core/src/timeline.rs`, `service_timeline.rs` | When the cards of the plans were in each phase, the milestones and the marks of a time axis. `crates/gui/src/app/plan/timeline.rs` is the chart, `roadmap.rs` the chart of all the plans. |
| `crates/core/src/service_memory.rs` | The memory of a project. |
| `crates/core/src/service_storage.rs` | The space of the data folder and the cleanup of old content. |
| `crates/core/src/quota.rs`, `conflicts.rs` | The usage limit of an agent CLI. The conflicts between the cards. |
| `crates/core/src/doctor.rs` | The checks of `kartaro doctor`. |
| `crates/core/src/watch.rs` | The wait for a change of the database. |
| `crates/core/src/lock.rs` | The lock files of the processes. Use `LockFile`, not a `File` with a lock. |
| `crates/core/src/platform/`, `crates/gui/src/platform/` | All the code for one operating system. |
| `crates/core/src/gui_client.rs` | One request to the GUI socket. |
| `crates/core/src/acp.rs`, `service_acp.rs`, `dispatch/acp.rs` | The conversations with an agent through ACP. `crates/gui/src/app/conversation/` is their view. |
| `crates/core/src/service_chat.rs` | The conversations of a project, with no card. |
| `crates/core/src/first_commit.rs` | The git state of a folder and its first commit, for a new project. |
| `crates/core/src/merge.rs`, `service_merge.rs`, `service_revert.rs` | Merge of the branch of a card and its revert. `revert.rs` has the git code of the revert. `service_queue.rs` has the merge queue, `dispatch/merges.rs` its process. |
| `crates/core/src/alert.rs`, `service_alert.rs`, `dispatch/alerts.rs` | The external alerts: the command, the queue and the process that sends. |
| `crates/core/src/integrations/`, `http.rs`, `secrets.rs` | Telegram, Slack and ntfy, their HTTP client and `secrets.toml`. `crates/gui/src/app/settings/integrations.rs` is the page, with one file for each form. |
| `crates/core/src/forge.rs`, `forge/`, `service_forge.rs` | GitHub and GitLab through `gh` and `glab`. The issues. `crates/gui/src/app/issues.rs` is their dialog. |
| `crates/core/src/request.rs`, `service_request.rs`, `dispatch/requests.rs` | The pull requests and merge requests of the cards. `crates/gui/src/app/request.rs` is their dialog. |
| `crates/core/src/service_approval.rs`, `crates/gui/src/app/autonomy.rs` | The automatic approval of cards and plans. The choice of the autonomy of a project. |
| `crates/core/src/service_digest.rs`, `crates/gui/src/app/away.rs` | "While you were away". |
| `<file>/tests.rs`, `crates/*/tests/` | Unit tests of a file with many tests (else they are at its end), integration tests. |
| `docs/` | Documentation. `gui.md` and `business-rules.md` are indexes of the files in `docs/gui/` and `docs/business-rules/`. `docs/pending.md` lists open work. |
| `docs/decisions/` | Decisions with dates, by group. |

Read the doc for the area before you change it. Start at `docs/business-rules.md` or `docs/gui.md` (indexes), `docs/mcp.md` or `docs/data-model.md`, and read only the part for your area.

## Rules

1. Put business rules only in `Service` (`crates/core/src/service.rs`, `service_*.rs`). The GUI, MCP and CLI only call `Service`.
2. Each write is one `IMMEDIATE` transaction and records an event (`record(...)`).
3. Do not edit old entries in `MIGRATIONS`. Add a new entry at the end.
4. Each MCP reply has a short text (`crates/mcp/src/format.rs`) and the same data as structured content (`crates/mcp/src/output.rs`). When you change one, change the other (M-29).
5. Do not decide a business rule yourself. If a task needs a rule that `docs/` does not give, ask the human.
6. Do only what the task asks (YAGNI). Prefer the simplest code (KISS). Remove duplicates (DRY).
7. Write code comments and docs in ASD-STE100 Simplified Technical English: short sentences, active voice, one meaning for each word.
8. When you make a decision, add it to `docs/decisions/` with the date. When you add open work, update `docs/pending.md`. When you finish it, move it to `docs/pending-done.md`.
9. When you change behaviour, update the doc for that area in `docs/` in the same change.
10. Do not use git worktrees.
11. NEVER add a `Co-Authored-By` line (or any other co-author or "Generated with" line) to commit messages or pull requests.
12. Put code for one operating system only in a `platform` folder (A-27). `make platform-check` finds the errors.
13. When you find an improvement that the task does not ask for, do not implement it. Suggest it as a next step in your final message.
14. Windows is not a priority. Test on Windows (`docs/windows-vm.md`) only when the `windows` job on GitHub fails or the user asks for it.
15. Put code that a web interface needs too in `crates/app`, with no GPUI (A-45). Do not write a function there for one call of `Service`.

## Traps

- The toolchain is `stable`. GPUI 0.3.0 needs Rust 1.101 or later. If the build does not find `str::trim_prefix`, run `rustup update stable`.
- For manual runs, set `KARTARO_HOME` (the Makefile uses `/tmp/kartaro-dev`). Without it, you change the user's real board in `~/.kartaro`.
- `kartaro serve`, `kartaro work` and the window start the agents of each workflow that is on. Before you start one of them with test data, put false agent CLIs first in `PATH` and set `SHELL` to a shell with no profile (`scripts/web-check.mjs` does it). Else a real agent starts and costs money.
- An agent that Kartaro starts has its variables. Run the tests without them: `env -u KARTARO_HOME -u KARTARO_TALK -u KARTARO_MEMBER make check`.
- A GPUI build uses about 5 GB of disk. Check free space before `make release`.
- `gpui_platform` needs the `font-kit` feature. Without it GPUI uses `NoopTextSystem` and the window shows no text.
- In GPUI, a scroll list in a flex column needs `.min_h_0()`. Without it, the list renders all rows (start time went from 0.3 s to 4 s).
- After a GUI change, run `make shot` and look at the PNG. A build that passes can still show a wrong layout.
- `cx.theme()` borrows `cx`. Call the `render_*` helpers before you take the theme.
- The MCP server has a hand-written `get_info`, because the instructions of a conversation are different (M-36). A `#[tool_handler]` `instructions` value must be a string literal.
