# Pending work (v1 plan)

Status on 2026-12-21. Agent → GUI latency: met (G-18). The source is the v1 plan from the grill-me session.
Each item has a state: **missing** (not built), **partial** (built in part), **changed** (built in a different way), or **not verified**.

Items marked **Decision** need an answer from the project owner before work starts.

## Review follow-up

Open items of the repository reviews of 2026-12-19, 2026-12-20 and 2026-12-21.

- Show `propose_plan` and `review_task` only to the agents that Kartaro starts for them (about 500 tokens). First test if each agent CLI gives its environment to the MCP server. **Decision**.
- Structured content (M-29): test it with Gemini CLI, OpenCode, Pi and Cursor CLI. `get_task` is verified with Claude Code and Codex 0.179.0, and `list_tasks` with the code mode of Codex. `ask_human` and the memory are verified only with the `rmcp` client.
- Changes in the conversation of the author (P-61): test it with a real CLI. Move a card from review to todo while its terminal is open: the terminal must close, and a new one must continue the conversation. Test it headless too.
- Codex: test "Continue" and the tokens with a real Codex (P-39, P-40). The arguments and the session files come from its documentation.
- OpenCode 2: test "Continue" with a real run, headless and in a terminal (P-39, P-60). In a terminal it uses `opencode mini`.
- Gemini CLI: test a run, "Continue" and the tokens (P-60). The arguments and the files come from its source code. `--session-id` needs a version from April 2026 or later.
- Test a model and an effort with a real Codex and a real Gemini CLI (P-44). The list of the Codex models and its arguments are verified only without a run.
- Cursor CLI: test a run, "Continue", a model with an effort and the list of the models with an account (P-46). The arguments are verified with the real CLI (2026.12.15) only up to its login. `--new-session-id` is not in its help, so a new version can remove it. Kartaro does not read its tokens.
- Verify the display ID lookup with two equal displays in a vertical arrangement.
- Verify global shortcut registration and layout changes on a non-US keyboard.
- The Markdown copy of a task prints the dates in UTC (`utc_datetime` in `crates/gui/src/app/copy.rs`). A local time is easier to read. Decide the format before the change.
- `is:mine` and `owner:me` work in the MCP tools only (`replace_mine` in `crates/mcp/src/lib.rs`). The GUI and the CLI do not replace them. This needs a rule: the GUI is the human, and the CLI has no agent name.

## Missing

No missing items.

## Partial

| # | Item | Plan | Now | Next step |
|---|---|---|---|---|
| 9 | Release build | `profile.release` with LTO. | `.github/workflows/release.yml` builds it for macOS and Linux on a `v*` tag (T-13, T-14). The tag `v0.2.0` ran and published the macOS archive. The Linux jobs did not run yet. | Set the new version in `Cargo.toml`, push its tag, then check the files of the GitHub Release. Publish the `PKGBUILD` in the AUR (T-15). Set the new version in the Homebrew formula and add the Linux archive to it (T-16). |
| 24 | Click on a notification | A click on the notification opens the task (`UNUserNotificationCenter` delegate). | Not built: an unbundled binary has no bundle identifier and `UNUserNotificationCenter` aborts (G-26). | Ship a signed app bundle with a bundle identifier, then add the delegate and call `menubar::open_in_app`. |

## Changed

| # | Item | Plan | Now | Reason |
|---|---|---|---|---|
| 10 | Migrations | `rusqlite_migration`. | Own list with `PRAGMA user_version` (`crates/core/src/db.rs`). | Same result, one dependency less. |
| 11 | GUI watcher | A background thread. | A timer on the GPUI foreground executor. | The `data_version` check costs microseconds. A thread gives no gain. |
| 12 | GUI files | `app.rs`, `board.rs`, `card.rs`, `task_detail.rs`, `sidebar.rs`, `palette.rs`, `notify.rs`. | `app.rs` (state, actions) and `app/` with `sidebar.rs`, `board.rs` (with the cards), `detail.rs`, `settings.rs`, `palette.rs`. | The card is a function in `board.rs`. See G-06. |
| 13 | Toolchain | Rust 1.100 stable. | `beta` (1.101). | GPUI 0.3.0 needs Rust 1.101 APIs. Go back to `stable` when 1.101 is released. |
| 14 | Shaders | Compiled at build time. | `runtime_shaders` (compiled at start). | This machine has no Xcode `metal` tool. This adds time to the start. |

## Not verified

| # | Item | Target | Measured | How to verify |
|---|---|---|---|---|
| 15 | Start time | < 100 ms to the first frame. | 170–200 ms, release build, 5,000 cards (`scripts/perf.py`). A GPUI window with no content takes 150–190 ms to its first frame on this machine. | Run `scripts/perf.py`. Test also without `runtime_shaders` (needs Xcode). |
| 16 | Idle memory | < 60 MB. | 96 MB RSS, release build, 5,000 cards. 44 MB of this is GPUI with an empty window. | Release build, then `ps -o rss= -p <pid>`. |
| 17 | Frame rate | 120 fps with 5,000 cards. | 60 Hz display: 2–4 frames over 16.7 ms in a scroll of 3 s; the draw of Kartaro is 0.1 ms per frame. A 120 Hz display is not tested. | `scripts/perf.py` scrolls for 3 s. Test on a 120 Hz display. |
| 19 | GUI by hand | Layout, drag and drop, keyboard, palette, dialogs, answer buttons. | Screenshots (`make docs-shots`) show the board, the task dialog and Settings. Clicks, drag and drop and the keyboard are not tested. | Plan "Verification" step 3. |
| 20 | macOS notification | Shows for each status in `[gui] waiting_statuses` (default `awaiting_human`, `review`). | The code runs. Not seen on screen. A click on the notification does not open the task (G-26). | Run an agent `ask_human` while the GUI is open. |
| 21 | `kartaro connect` | Registers the server in Claude Code, Codex, Gemini CLI, Pi (G-99), OpenCode (G-89). | Never run. | Run it, then check `claude mcp list`. |
| 22 | End-to-end with a real agent | Plan "Verification" step 3 (items 1–6). | Only the in-process `rmcp` test and a stdio smoke test. | Open Claude Code in a linked repo and follow the steps. |
| 23 | Menu bar item, Dock badge, hide on close | The item shows the count and a menu with the cards. The Dock icon shows the badge. The close button hides the window. A card that asks you opens a small answer window (G-17). | The code runs. `make shot` shows the board. A screenshot of the small answer window shows the correct layout. The item, the badge, the close button and the clicks are not seen on screen. | Run `make seed run`. Check the item and the badge. Click a card that asks you: check the small window, send an answer, press `Esc`, click outside. Close the board window: check that the app stays active and that the small window opens without the board. Click the Dock icon. |
| 25 | Run agent in iTerm2 and Ghostty (G-86) | A terminal run opens a window of the selected app with the agent in the repo folder. | `make test-core` runs a headless start and the script text. Terminal.app, iTerm2 and Ghostty are not seen on screen. | Settings → Agents → Run agent: select each app, then "Run agent" → "Claude Code in terminal" on a card of a linked project. |
| 26 | Terminals in Kartaro by hand (G-87) | Typing, `vim`, `htop`, resize, paste, IME, scroll, `cmd-q` dialog. | `make shot OPEN=terminal` shows the shell prompt. Unit tests for the key bytes, the paste and the colors. | Open a terminal, run `vim` and `htop`, resize the window, paste text, quit with a running shell. |
| 27 | Terminal state in the sidebar (G-88) | Bell from Claude Code, Codex and Gemini CLI; idle after 5 s; Dock badge and menu bar item for a bell. | `make shot OPEN=terminal` shows `Working` with the green icon. | Run Claude Code with `preferredNotifChannel terminal_bell` in a terminal, wait for a permission prompt, look at the sidebar, the badge and the menu. |
| 28 | Pi, OpenCode and custom agent (G-89) | Run agent for 5 CLIs and a custom one; Connect writes `~/.config/opencode/opencode.json`. | Unit tests of the defaults and of the OpenCode JSON. | Run "Connect" for OpenCode, then `opencode mcp list`; run Pi and OpenCode from "Run agent". |
| 29 | Agent terminals in the task dialog (G-90) | Tabs `Code` and one per terminal; `+` runs an agent; same session as the sidebar. | `make shot` with a temporary terminal for `api#4`: tab and terminal in the panel. | Run "Claude Code ▸ In Kartaro" in a task with code, type in the terminal (no dialog shortcut fires), switch tabs, close and open the dialog, look at the main-area text. |
| 30 | Run agent for a project (G-91) | The CLI starts with no prompt in the repo folder; the project mark shows in TERMINALS. | Unit tests of the command without prompt. `make shot` with temporary terminals shows the project mark. | Right click a linked project, run "Claude Code ▸ In Kartaro" and "In terminal". |
| 31 | Archived column (P-31, G-92) | Status `archived`, migration 24, last 10 cards, column search, "Archive N cards", "Delete all archived cards". | Migration test, `delete_archived` test, alias test of saved filters. `make shot` shows the last 10, the hint and `5 of 13` with a search. | Type in the search of Archived; run "Archive N cards" with a filter on; run "Delete all archived cards"; open an old `config.toml` with `closed`. |
| 32 | Organize many projects (G-93) | Pins, groups (open/close, rename, move, delete), "Find a project", drop on a section header, "Delete project…" with the typed key, scroll of the sidebar list. | Config tests of groups and pins. `make shot` shows PINNED, two groups (one collapsed) and PROJECTS, and the search `i`. | Drag a project onto a group header; open and close a group; delete a project with tasks in the dialog. |
| 33 | Settings with pages (G-94) | Pages on the left, notifications/badge/menu bar switches, terminal font and idle time, full Project page, Sidebar page. | Config test of the new settings. `make shot` of each page. | Turn off the Dock badge and the counters; change the terminal font with a terminal open; edit a saved filter from the Sidebar page and see Settings again. |
| 35 | Tray icon (G-101) | The icon, the dot and the menu on KDE Plasma and on GNOME with the extension. | The D-Bus interface gives the icon, the tooltip and the menu; the menu commands work. No test in a real tray. | Move a card to review, then look at the icon and click the menu. |
| 34 | Linux (G-95) | GUI on Wayland and X11, `ctrl` shortcuts, notifications, sounds, terminal windows. | Tests and clippy pass on Linux. The board opens on Wayland (GNOME) and X11. | Use the window buttons, the shortcuts, a notification, a sound and "Run agent" in a terminal window on Linux. Run `make check` on macOS. |
| 38 | Windows, step 1 (A-28) | The board, the CLI, MCP, the terminal and the agents work on Windows. | Tested on a Windows 11 virtual machine (2026-12-22): the board, `kartaro open`, the terminal, "Connect" in Settings for 4 CLIs, OpenCode in the two shells, "Stop". | On a real computer with a GPU: the board at more than one display scale, and an agent with a login. Git Bash failed one time with `add_item ... errno 1` when many programs started at the same time; the cause is not known. |
| 39 | Windows, next steps | Global shortcut, installer, signature. | Not started. | — |
| 36 | Usage limits of the CLIs (P-56, P-60) | A headless run waits for the reset and continues. | Unit tests with the fields of real interactive sessions. `claude -p` saves its conversation, but no headless run reached a limit yet. OpenCode 2: the reader agrees with two real records. Codex, Pi and Gemini CLI: from their source code. Antigravity CLI and Cursor CLI: from reports of users. | At the next usage limit, look at a headless run: it must be in the queue with the time of the reset. |
| 37 | Warnings of a quiet agent and of conflicts (P-57, P-59) | A mark on the card, one notification. | Core tests. | Run two agents in worktrees that change the same file, and one agent with a long command. |

## Done (for reference)

- Service log (2026-12-22, A-29, G-128): `journal.rs`, `settings/log.rs`, `log_level`. Separate errors of the dispatcher (A-30), time limit of 120 minutes (P-62, migration 42), `service.rs` in smaller files.
- Changes in the conversation of the author (2026-12-22, P-61): `Workflow.keep_conversation`, `Candidate.from`, `session::adopt`. The changes then have no agent of their own (P-63).
- Shorter default prompts (2026-12-22, M-31).
- Fewer MCP tools and small schemas (2026-12-22, M-30): 16 tools, `schema.rs`, a test of the size.
- Structured content in the MCP replies (2026-12-22, M-29): `output.rs`, an output schema for each tool, a test that compares each reply with its schema.
- Stricter MCP input payloads (2026-12-22, M-28): `deny_unknown_fields` on each tool, `id` in `heartbeat` and `log`, schema enums for `status` and `verdict`, limits of the core in the schema.
- Zombie processes (2026-12-22): `check::group_alive` and `check::process_running` count a zombie (`Z`) as stopped. Before, a cancelled agent stayed "alive" until the parent collected it, and the tests of a cancel waited for the grace time.
- Review fixes (2026-12-22, A-26, G-125): restore with the last IDs of the tables, safe write of the agent configs, the last merge decides the branch, cleanup with an open parent, web links only in the Markdown, column confirmations on the confirmed cards, merge dialog with git reads in the background, project move in its section, PTY dropped at the end of a terminal.
- The other CLIs (2026-12-22, P-60): usage limits of all the CLIs, tokens of Antigravity CLI and Gemini CLI, conversations of OpenCode 2 and Gemini CLI.
- Limits and reviews (2026-12-22, P-54 to P-59, A-25): search with `OR`, ages, `cost:` and `run:`; `kartaro doctor`; budgets; usage limits; quiet agents and the time limit; changes since the last round; resolved notes; conflicts between cards.
- Test notification (2026-12-21, G-100): `notify::post`, Settings → Notifications → "Send test".
- Daily backup and `kartaro restore` (A-22), tray icon on Linux (G-101), Linux packages (T-15) (2026-12-21).
- Review follow-up (2026-12-21): one term splitter in the core (`filter::terms`), the floating window keeps its position (`[gui] floating_x/y`), the Linux notification shows `\`, `<` and `&` as text, the confetti covers the window at each zoom. `make coverage` stops with a message when `llvm-tools` is not installed. `run.rs` has tests of the Linux terminals.
- Linux in the workflows (2026-12-21, T-14): `check.yml` and `release.yml` run on macOS and Linux. A release has one more archive, `x86_64-unknown-linux-gnu`.
- Release workflow (2026-12-21, T-13): a `v*` tag builds `kartaro-<version>-aarch64-apple-darwin.tar.gz` with its `.sha256` and publishes a GitHub Release. The version is 0.3.0 (no tag yet). README has "From a release".
- Test coverage (2026-12-21, T-12): `make coverage`; new tests for `connect.rs` (register, config folders, time limit), MCP argument errors, CLI `watch` lines (`event_lines`, `event_line`), `connect_on`, `seed`, stdin for `comment`/`log`, `list -p all`, `kartaro mcp`; GUI tests of the Markdown copy, theme and sounds. Core, MCP and CLI: 93.9% of lines.
- Settings with pages (2026-12-21, G-94): `crates/gui/src/app/settings/` (pages General, Appearance, Notifications, Agents, Terminals, Sidebar, Project, Columns, Archived projects), `[gui] notifications`, `dock_badge`, `menubar_counters`, `terminal_font_size`, `terminal_idle_s`, `menubar::Look`, `terminal::TerminalPrefs`, `move_view`, `close_dialog_to_settings`.
- Organize many projects (2026-12-21, G-93): `gui.pinned` and `[[gui.groups]]` in `config.toml`, sidebar sections PINNED/groups/PROJECTS, "Find a project", project menu "Pin", "Move to group", "Delete project…" (dialog with the typed key, `delete_project` with `force`), group menu, scroll of the sidebar list.
- Archived column (2026-12-21, P-31, G-92): status `closed` renamed to `archived` (migration 24, serde alias for `config.toml`, saved filters rewritten), last 10 cards by `status_at`, column search and hint, Done menu "Archive N cards" (all Done of the project), `Service::delete_archived` and "Delete all archived cards (N)".
- Run agent for a project (2026-12-21, G-91): `RunTarget`, project menu "Run agent", `run::command_line` without prompt, `TerminalSession.project` and its mark in the sidebar.
- Agent terminals in the task dialog (2026-12-21, G-90): `DetailTab`, `render_detail_panel`, `panel_visible`, `sync_terminal_visible`, `show_detail_terminal`; `start_terminal` returns the ID.
- Pi, OpenCode and a custom agent (2026-12-21, G-89): `RUN_AGENTS`, `Config::run_agents`, `custom_agent`, `connect::register` (OpenCode JSON), Settings field "Custom agent".
- State of a terminal in the sidebar (2026-12-21, G-88): `TerminalSession` keeps the bell, the program title and the time of the last output (`working`, `unseen`, `IDLE` = 5 s); the app reads the status of the "Run agent" tasks in `reload_counts`; bell terminals in "Waiting for me", the Dock badge and the menu bar menu.
- Terminals in the Kartaro window (2026-12-21, G-87, T-11): `alacritty_terminal` 0.26, `crates/gui/src/terminal.rs` (PTY, grid drawing, keys, paste, selection, scroll), `crates/gui/src/app/terminals.rs` (sidebar section TERMINALS, main area, Rename and Close, quit confirmation), `RunMode::Kartaro` (`<CLI> in Kartaro`), palette commands, `--open terminal`.
- Run agent, checks in Review, saved filters and subtasks (2026-12-21, A-21, P-29, P-30, G-85, G-86): migration 23 (`project_repos.path`, `projects.check_command`, `projects.check_timeout_s`, `code_rounds.check_secs`, `tasks.parent_id`); `check.rs` and `run.rs` in the core; MCP `parent` and the check in `update_task`; CLI `add --parent` and `project check`; GUI "Run agent", Parent and Subtasks in the task dialog, card chips, saved filters in the sidebar and the bookmark menu, Settings fields.

- One timeline in Activity (2026-12-21, G-84): the changes, the log lines and the comments of a task show in the order of the events, oldest first; the section Log is gone.
- Documentation (2026-12-21, P-26, P-27, P-28, T-10): the README is the showcase of the project (features, screenshots dark and light, MCP tools, search, keyboard, CLI); `docs/guide.md` is the user guide; `docs/README.md` guides the reader; the review of the reference docs closed 7 gaps (`make shot ACTIVITY=1`, `[--activity]`, `celebrations`, event `seen`, the event of a code round, the toast of "Request changes", 8 decisions absent from the index); the screenshots have 1400 px (26.4 MB -> 1.9 MB). The same day, `docs/images` got nine new pairs (group, filter, select, quick-add, help, my-tasks, palette, activity, code-image) for the README, `gui.md` and `search.md`.

- Line notes on many lines (G-82): select the lines, then `+`; at most 50 lines; migration 22.
- Images of a code round (2026-12-21, M-22, G-83): the snapshot copies the images to `files/` (one version, 5 MB per image, 20 MB per round); the file list shows a thumbnail and a click shows the image large.
- Line notes save at once and the work log is read-only in the GUI (G-81): no drafts, Request changes accepts a recent line note, no "Add log" field.
- Code review of tasks (M-21, P-25, G-80): `code_rounds` and `code_commits` tables and line note columns (migration 21), `repo::snapshot`, MCP `update_task code`, CLI `kartaro code`, review rule for linked projects, split task dialog with the diff, line notes, card badge.
- Visual refresh (2026-12-21, G-78): layered theme with shadows, status icons in place of the dots, priority bars, tag colors, avatars, column gradients, a WIP bar, a new header (project mark, `/` hint, bell bubble), a new sidebar (gradient marks, active bar, count pills), a task dialog with a status pill, property icons, a segmented Edit/Preview and an activity timeline, option tiles in the answer form, grouped Settings sections, and the same look in the palette, the Activity panel and the small windows. Only the look changed.
- Third review fixes (2026-12-21): a `config.toml` that Kartaro cannot read moves to `config.toml.bad`, so the save at quit does not replace it. A negated search term keeps the tasks with a NULL column (`-owner:claude` shows the tasks with no owner). `get_task` indents the next lines of a log entry, so a log text cannot make a false log line. "Open in floating window" runs after the update of the board, so GPUI does not panic. The owner agent can move a task out of `awaiting_human` (M-20).
- Third review, minor fixes (2026-12-21): `toggle_tag` writes nothing for a tag that the task has. `parse_date` takes the years 1 to 9999. A date in the search is a whole day (P-23). `tag:` ignores the case. An attachment file goes away when the write lock fails. `update_task_with_files` checks the actor, the size and the name. `wait_for_decision` gives one `WaitEnd` from one read order (answer, no question, left, timeout). `list_tasks` refuses `limit: 0`. The MCP tools trim `priority` and `project`. The MCP process stops 1 s after the client closes stdin. A second bad `config.toml` does not replace the first copy, and `save` syncs the file. `kartaro connect` exits 1 when a registration fails. The CLI ends with code 0 on a closed pipe. The login shell `PATH` read stops after 5 s. The agent config files follow `CLAUDE_CONFIG_DIR` and `CODEX_HOME`. One function gives the lease expiry (`lease_expired`). A human move with the CLI does not sound. A failed read keeps the sound snapshot. A GUI write handles the changes of other processes first. A failed shortcut registration shows an error and keeps the old shortcut. The socket reads 1024 bytes at most. A lock file keeps one GUI for each data folder (G-77). The palette list shows all its rows. Each close of the activity panel marks the items as read. The popup windows become active at open. A board keeps one visible column (G-76). "Connect" does not run two times at once. `kartaro list -p all` keeps its rule (P-24).
- One counter for each status in the menu bar item (2026-12-21, kartaro#90 and kartaro#91, G-75): the title of the item has one counter for each status of `waiting_statuses` that has cards, in board order. `[gui] menubar_format` gives the text: `code` (the default), `name` or `number`. Settings → "Waiting for me" has one button for each format. The Dock badge keeps the total.
- Review fixes (2026-12-21, tasks kartaro#83 to kartaro#89): the screenshot process does not send `show` (G-74), the CI installs `rustfmt` and `clippy`, `wait_for_decision` ends at once on a task with no question (M-19), `list_tasks` uses `saturating_sub` for the cut count, the activity panel copies no items on a render, `Service::inbox_count` counts the open questions in one query, and `get_task` uses `question_of` from the core.
- One helper for each repeated rule (2026-12-21): `kartaro_core::answer_of` gives the answer of a question comment to the service, the Markdown copy and the task dialog. `KartaroApp::save_config` and `project_action` replace the copies in the GUI. Tests confirm that each project icon and each project color has its item in the GUI.
- CLI integration tests (2026-12-21): the tests of the socket requests in `crates/cli/src/main.rs` run one at a time with a mutex, because they change `KARTARO_HOME`.
- Second repository review (2026-12-20 and 2026-12-21, tasks kartaro#62 to kartaro#82):
  - Core: the agent name validation (M-15), a wait that ends when the task leaves `awaiting_human` (M-16), rule 6 with the dependencies of the same write (P-22), no cycle in `waits_on` (P-20), the text limits (P-21), attachments with the file name only (A-19), the queries (`find_project` by key, the inbox in one query, the indexes of the activity, `ORDER BY` in `list_tasks`, `NotFound` in `next_task`), the migration in an `IMMEDIATE` transaction.
  - MCP: `list_tasks` with `limit` (M-17); `update_task` reads the files before the lock (M-18).
  - GUI: unsaved log and comment text (G-71), one transaction for the tag toggle (G-72), "Delete project" disabled with a hint (G-73), `kartaro open` with no reply is an error.
- Grouped board as a virtual list (2026-12-21, G-70): with a grouping, a column is a GPUI `list` of lane headers and cards, and only the rows in view render. Debug build, 10,014 cards: a render went from 80–85 ms to 0.21 ms. `--bench-scroll` starts once in a run.
- Interface details (2026-12-21, G-68, G-69): a confirmation toast has an information icon, "Release" has its own icon, the Quick add selector shows the name of the project, the celebration counts the cards in Review with no filter of the search box, the small answer window holds a weak reference to the board.
- Cheap GUI caches (2026-12-20, G-67): a render runs no SQL. The reload reads the agent names, Settings reads its lists when it opens and at each reload while it is open, the menu bar item builds its menu again only on a change, and the open task is an `Rc<TaskDetail>`.
- Reload only the changed cards (#7, 2026-12-20, G-66): after a write, the GUI changes only the cards of the events of the write (`task_by_id`) when the view is one project with no filter. The counts, the menu bar item, the activity and the open task reload each time. `Service::open_task_states` reads no title and no description for the sounds (G-42). Debug build, 6,010 cards: the reload after a write of another process went from 105 ms to 20 ms.
- Event pruning (#8, 2026-12-20): `kartaro mcp` calls `prune_events` at start, as the GUI does. The `events` table stays at the last 5,000 events also when only agents use the database.
- "Waiting for me" feed (2026-12-20, G-64): the view is a feed of the open questions of the agents with the answer form in each item; the sidebar count is the number of open questions; `Service::inbox`, `--open waiting`.
- MCP wait with no limit (2026-12-20, M-13): `timeout_s: 0` in `ask_human`, `wait_for_decision` and `wait_for_tasks` waits with no limit; `Service::wait_for_decision` takes `Option<Duration>`.
- MCP answers again (2026-12-20, M-14): `get_task` shows the value of each answer comment; `wait_for_decision` returns a given answer at once and its description says so.
- Interface fixes (2026-12-20): "Celebration" switch in Settings (G-52), new look for the collapsed Done and Closed strips (G-53), activity panel closes on an outside click (G-54), task dialog title clears the close button (G-55), accent color on selected Settings buttons (G-56), shortcut record field (G-57), menu of the Done and Closed columns with a confirmation (G-58), project icon from a fixed set (G-59), app icon in the Dock (G-60), kanban icon in the menu bar (G-61), project context menu with name, icon and color (G-62), card context menu (G-63).
- Review fixes (2026-12-20): menu bar count, drag anchor, Undo normalization, repo path spaces, `ask_human` position, date and priority validation, project key case, dialog state, tag cleanup, event cursor zero, link event, watch startup and deleted project key, atomic linked project, MCP empty priority. See A-18 and G-51.
- Core: model, schema, rules 1–7, events, search parser, repo identity. 12 tests, with the concurrent claim test.
- MCP: 8 tools, text replies, agent name from `clientInfo.name`, project from the git remote. Integration test with a real `rmcp` client.
- CLI: `mcp`, `add`, `project add|link|list|agents-can-finish`, `connect`, `export --json|--md`, `dev seed`.
- GUI: sidebar, "Waiting for me", 7 virtual columns, dialogs (task, new card, settings, new project), answers, drag and drop, keyboard, palette, notifications, sync by `data_version`.
- Menu bar item with the count and the cards that wait for the user, Dock badge, close button hides the board window (G-15). Statuses that wait for the user in `[gui] waiting_statuses`, with buttons in Settings (G-16). Small answer window from the menu bar item (G-17).
- License files (MIT, Apache-2.0), `README.md`, this `docs/` folder, `AGENTS.md`, `docs/decisions/`.
- CI: `make check` (format, clippy, tests), locally and on GitHub Actions on each push and pull request (T-09, 2026-12-20). `make deny` checks the dependencies in its own job (T-17, 2026-12-22).
- All work with the mouse (G-08): new project, link a repository folder, edit `waits_on`, delete a task (P-10).
- Markdown (G-07): Edit/Preview for the description, Markdown in comments, clickable links.
- Task change history (A-14): `task_changes`, the `changes:` line in `get_task` (5 changes) and the list in the task dialog Activity (all changes).
- Steps (A-15): JSON `steps` column, replace as a whole in `create_task`/`update_task`, `steps:` block in `get_task`, count on the card, checklist editor in the task dialog.
- MCP `wait_for_tasks` (M-11): wait for status changes of other tasks; `doing→review` or `timeout`.
- `kartaro open <id>` (A-16): Unix socket `$KARTARO_HOME/gui.sock`; the GUI shows the board and opens the task dialog; starts the GUI when closed.
- Task references in text (G-27): `key#number` in the description and comments opens the task dialog.
- Quick add window and global shortcut (G-28): `[gui] quick_add_shortcut` opens a small window; `Enter` adds the card to `backlog`.
- Swimlanes (G-29): Group menu (None, Priority, Owner, Tag); lanes with name and count in each column.
- Hide and order columns per project (G-30): `[gui.columns]`, Settings → Columns, hidden columns as thin strips.
- Approve and Request changes in review (G-31): in the task dialog and on the card; Request changes focuses the comment box.
- Agent name chip with a fixed color (G-32): `theme::agent_color`, chip in the card, Owner field and comment authors.
- Click a tag or priority to filter (G-33): toggle `tag:x` / `priority:P<n>` in the filter box.
- Empty columns are narrow and expand during drag (G-34): 120 px for 0 cards, 250 px over a card.
- Filter autocomplete (G-35): suggestions under the filter box for the 9 prefixes, `↑`/`↓`, `Tab`/`Enter`, `Esc`; `Service::tags` and `Service::owners`.
- Filter chips, count and empty result (G-36): one chip per term with `×`, `<filtered> of <total> cards`, `No card matches the filter` + `Clear filter`; `--filter` screenshot flag (`make shot FILTER=...`).
- Unsaved changes guard (G-37): "Discard changes?" layer in the task and New card dialogs for Esc, close button, click outside, Cancel and `j`/`k`.
- Copy reference and Copy as Markdown in the task dialog (G-38): `app/copy.rs::task_markdown`, "…" menu, "Copied" toast.
- Remember window bounds and the last view (G-39): `[gui]` `window_x/y/width/height` + `last_view`, saved at quit with `on_app_quit`, restored after the first frame.
- Settings → Agents (A-17, G-40): shared `crates/core/src/connect.rs`, config-file state in the line, Connect or Copy command, login shell `PATH` read one time at start.
- Tooltips (G-41): icons (Agent/Human, waiting link, age), `+`/`⌘K`, tag and priority chips, cut card titles.
- Pause a project (P-14): `projects.paused` (migration 8), `Service::set_paused` + event `project.paused`, MCP `next_task` reply, GUI header button, palette commands, sidebar pause mark.
- Lease of the claim (P-15): `tasks.lease_at` (migration 9), `LEASE_SECS` = 7200, renews on owner writes and `heartbeat`, event `task.heartbeat`, MCP `heartbeat` tool + `get_task` no-signal line, GUI card clock icon, core and MCP tests.
- Work log (P-16): `work_log` table (migration 10), `Service::add_log`/`logs` + event `task.log`, MCP `log` tool + `get_task` Log block, CLI `kartaro log`, GUI Log section in the task dialog, core and MCP tests.
- WIP limit for doing (P-17): `projects.wip_limit` (migration 11), `Service::set_wip_limit` + event `project.wip_limit`, MCP `next_task` reply at the limit, Settings number, amber `doing` header, core and MCP tests.
- Sounds and celebration (G-42): `[gui] sounds` off by default, Settings switch, `sound::sound_events` pure comparison, Pop/Glass/Blow system sounds, 1.5 s confetti canvas when a move empties review. Settings → Appearance → "Celebration" turns the confetti off (`[gui] celebrations`, G-52).
- Unread dot on cards (G-43): `tasks.seen_at` (migration 12), `Service::unread`/`mark_seen` + event `seen`, accent dot on the card, cleared when the task dialog opens.
- Activity center (G-44): `Service::activity(limit)`, bell right of `⌘K` with unread count, panel with All/Needs action filter and last 100 items, `[gui] activity_seen_at`, `--activity` screenshot flag.
- Empty state steps (G-45): three numbered steps on "No projects yet": Create a project, Link a repository (text path), Connect an agent (Settings opens with Agents first).
- Copy prompt for (G-46, before "Send to agent"): `Service::agents()`, `[agent_prompts]` in `config.toml` with default prompt, Settings → Agents prompt fields, task dialog "…" → "Copy prompt for" copies with `{ref}` replaced.
- Focus (M-12): MCP `focus` sends `focus` on `gui.sock`; the GUI replies the open task dialog reference or an empty line; reply `the human is looking at <id>` or `no card open`.
- Floating window (G-48): `crates/gui/src/app/floating.rs`; 320×400 `PopUp` over other apps; title, status, owner, age, last 20 comments and log lines; menu "…" and palette command; click title opens board dialog; `×` or Escape closes; one window.
- Collapsed Done and Closed (G-50): 48 px strips in all projects and views; click opens, header click closes; session only; drag over expands and receives the drop.
- Filter ranges (P-18): `a..b` inclusive on `created`, `updated`, `id`, `priority`, `comments`; open sides accepted; operator plus range is an error; date end covers the day.
- Attachments (P-19): `attachments` table, `files/` copies, 10 MB limit, MCP `update_task attachments` and `delete_attachment`, GUI paste/drop inserts Markdown and shows thumbnails.
- Merge of a card (P-34, G-108): `merge.rs`, table `merges` (migration 26), base branch of the worktrees.
- Progress on the card in Doing (G-109) and the "Agents" view (G-110).
- Plan with an agent (P-35, M-24, G-111): `plan.rs`, table `plans` (migration 27), tool `propose_plan`.
- Page of a plan (P-36, M-25, G-113): `app/plan/`, stages, comments, migration 28, tool `get_plan`.
- Tab "Plans" and the progress of a plan (P-38).
- Small windows and tag colors (2026-12-22, G-122): button for the file list of the code panel, scroll bar of the board, no red tags.
- Visual review (2026-12-22, G-121): the question and the actions of the task dialog, the age in the Activity panel, "Reconnect", a selected card opens Done and Archived.
- Costs of a project (P-52, G-123): `project_costs`, `costs.rs`, `kartaro costs`, migration 39.
- Schedules of a project (P-47, G-118): `schedule.rs`, `service_schedule.rs`, `schedules/`, migration 37.
- Start of an interval, calendar in the dialog (P-48): `schedules/form.rs`, migration 38.
- Calendar of the schedules (G-119): `schedules/calendar.rs`, `Schedule::starts`.
- Memory of a project (P-43, M-27): `service_memory.rs`, migration 34, tools `remember` and `get_memory`.
- Check of the merged code before a merge (P-42): `merge_check.rs`, migration 33.
- Agent and model for each card (P-41): `Workflow.routes`, `tasks.agent`, migration 32.
- Continue the conversation of "Run agent" (P-45): `continue_task`, `kartaro session-end`, migration 36.
- Defaults, profile and effort of the agents (P-44): `Config::resolve`, `with_choice`, `agent_picker.rs`, migration 35.
- Time, tokens and cost of the agents (P-40): `usage.rs`, migration 31.
- Continue an agent in its conversation (P-39): `session.rs`, `agent_sessions`, migration 30.
- Context of the plan in the cards (P-37): `plans.summary`, `tasks.plan_id`, migration 29.
- Default prompts (G-112): `prompts.rs`, `[prompts]` in `config.toml`, page "Prompts" of Settings.
- Screenshots: `screenshot` feature, `make shot`, `make docs-shots` (T-07).
- README for a team of agents (2026-12-22, G-126): the README is a landing page (the pitch, the roles, the flows with screenshots: plan, workflow, review, costs, schedules, memory, the other features, the agents that connect, the first steps, the index of the docs) with 12 new pairs of screenshots (`team-board`, `agents`, `workflow`, `plan-goal`, `plan`, `plans`, `plan-progress`, `costs`, `schedules`, `schedules-month`, `team-task`, `team-code`). The technical parts moved to the docs: `mcp.md` has a section Examples with real replies, `cli.md` has the output of `costs`, `guide.md` has all the installs. `scripts/docs-team-seed.py` makes the data of the team.
- The code for one operating system in `platform` modules (2026-12-22, A-27): `crates/core/src/platform/`, `crates/gui/src/platform/`, `gui_client.rs`, `make platform-check`.
- `cargo fmt --check`, `cargo clippy -D warnings` and `cargo test` pass.
