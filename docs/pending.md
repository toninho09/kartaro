# Pending work (v1 plan)

Status on 2026-12-21. Agent → GUI latency: met (G-18). The source is the v1 plan from the grill-me session.
Each item has a state: **missing** (not built), **partial** (built in part), **changed** (built in a different way), or **not verified**.

When you finish an item, remove it. The history is in git and in [decisions/](decisions/README.md).

Items marked **Decision** need an answer from the project owner before work starts.

## Review follow-up

Open items of the repository reviews of 2026-12-19, 2026-12-20 and 2026-12-21.

- Cost of the review on real cards (kartaro#151): measure the share of the reviews in the cost of the cards, after 10 real cards with the new version. Compare it with the 60% that the real board had on 2026-12-29. The test cards of kartaro#151 are too small for this. **not verified**.
- Full workflow with a real CLI (kartaro#151, 2026-12-29): tested with Pi 1.12.0 and `zai/glm-5.3-flash`, headless, with worktrees. The steps of the human used `Service` and the CLI, not the board. Not tested: other CLIs, terminal and ACP modes, the clicks in the board, and the short second review on a branch with many files (P-c141). **not verified**.
- Extra board windows (G-158): open them again at the next start. Show the terminals of the main window in the "Agents" view and in "Waiting for me" of an extra window. Test them on macOS: hide the main window while an extra window is open. **missing**.
- Show `propose_plan` and `review_task` only to the agents that Kartaro starts for them (about 500 tokens). First test if each agent CLI gives its environment to the MCP server. **Decision**.
- Structured content (M-29): test it with Gemini CLI, OpenCode, Pi and Cursor CLI. `get_task` is verified with Claude Code and Codex 0.179.0, and `list_tasks` with the code mode of Codex. `ask_human` and the memory are verified only with the `rmcp` client.
- Changes in the conversation of the author (P-61): test it with a real CLI. Move a card from review to todo while its terminal is open: the terminal must close, and a new one must continue the conversation. Test it headless too.
- Close of the finished terminals (G-140): test it with a real CLI. The terminal must close about 30 s after the card goes to review. Move the card back to todo: the new run must continue the conversation of the author.
- One agent for a plan (P-72, P-73): test a plan of 3 cards with a real CLI, headless and in a terminal, with and without worktrees. The second card must know the work of the first one.
- Codex: test "Continue" and the tokens with a real Codex (P-39, P-40). The arguments and the session files come from its documentation.
- OpenCode 2: test "Continue" with a real run, headless and in a terminal (P-39, P-60). In a terminal it uses `opencode mini`.
- Gemini CLI: test a run, "Continue" and the tokens (P-60). The arguments and the files come from its source code. `--session-id` needs a version from April 2026 or later.
- Test a model and an effort with a real Codex and a real Gemini CLI (P-44). The list of the Codex models and its arguments are verified only without a run.
- Cursor CLI: test a run in a terminal and headless, "Continue", and a model with an effort (P-46). The free plan refuses a named model, so this needs a paid plan. The list of the models and a conversation through ACP work with the real CLI (2026.12.23, P-147). `--new-session-id` is not in its help, so a new version can remove it. Kartaro does not read its tokens. Through ACP, test the question tool of Cursor CLI itself (P-147): the code comes from the source of the CLI.
- Grok (P-147): Kartaro does not read its tokens and does not know its usage limit. Test a run in a terminal, and a model with an effort through ACP.
- One branch for a plan with many agents (P-152): test a plan of 3 cards with real CLIs and worktrees. Start two agents at the same time. Test a conflict between the two agents, a conflict with the base branch, and the final review before the merge. Test a `changes` verdict and an approval. A dependent card must start from the code of the earlier card in the branch of the plan. The tests use the process `true`.
- "Skip permissions": test `gemini --yolo` and `cursor-agent --force` with the real CLIs (P-79). They were not installed.
- Command Code: test a real usage limit (P-78). The text comes from the code of the CLI (1.96.2). Also find where the use of its subagents is: Kartaro reads only the main conversation.
- Copilot CLI: test it with an account that has access (P-86). The arguments of 1.0.129 are verified only up to its login. Test a run, "Continue", `--yolo`, the model and the effort in a conversation, and the use after "Continue": Kartaro takes the last `session.shutdown` as the total. Then find out if its conversations are the same in a terminal and through ACP.
- Junie: test a headless run with Brave Mode off (P-86). With it on, Junie asks nothing. Find out if Junie then refuses the tools of Kartaro.
- Copilot CLI and Junie: find how they show a usage limit (P-86). Now the run fails.
- Members of a team (P-132): the GUI does not show a member. A card, a rule and a queued run of a schedule with a member show an empty agent. **missing**.
- Members of a team (P-132): a run that "Send to agent" puts in the queue keeps the preset of the time of the send, not of its start. **missing**.
- Members of a team (P-133): test with each real CLI that its MCP server gets `KARTARO_MEMBER`. Kartaro sets it for the agent. A CLI can filter the variables of its MCP servers (Codex keeps only a short list). `KARTARO_TALK` does not show this: only Pi uses it. **not verified**.
- Members of a team (P-133): "Continue" of a conversation of "Run agent" in a terminal uses the present defaults of the CLI, not the model and the effort of the member. **Decision**.
- Verify the display ID lookup with two equal displays in a vertical arrangement.
- Verify global shortcut registration and layout changes on a non-US keyboard.
- The Markdown copy of a task prints the dates in UTC (`utc_datetime` in `crates/gui/src/app/copy.rs`). A local time is easier to read. Decide the format before the change.
- `is:mine` and `owner:me` work in the MCP tools only (`replace_mine` in `crates/mcp/src/lib.rs`). The GUI and the CLI do not replace them. This needs a rule: the GUI is the human, and the CLI has no agent name.

## Dependencies

- `zbus` 5 (T-27): `deny.toml` ignores `RUSTSEC-2026-0724`, because GPUI 0.3.0 and `ksni` need `zbus` 5 and only 6.9.0 has the fix. At each update of GPUI, run `cargo tree -i zbus@5 --target all`. When no crate uses `zbus` 5, remove the exception. **missing**.

## Sandbox

Open points of the first sandbox (A-35, A-37, A-39).

- macOS: test an interactive terminal and the renewal of a login token in the sandbox. Claude Code, Codex and Pi did a real card (2026-12-28).
- macOS: the sandbox of Codex (A-45) has no automatic test with the real Codex. A new version can change the profiles or `network_proxy`.
- `agy`, `copilot` and `junie` keep the session D-Bus, and other ways out stay open (`architecture.md`, "Ways out of the sandbox").
- The agent can write in a part of the folders of the CLI and of the caches: some of their programs run later with no sandbox.
- A hooks folder in the work tree (`core.hooksPath`) and the `.git` file of a submodule in the work tree stay writable.
- `~/.cargo/credentials.toml` and `~/.npmrc` can have tokens. They are not in the list of secrets.
- A real card did not reach the review in the sandbox with Codex on Linux, Antigravity CLI, Command Code and Copilot CLI (table in `architecture.md`, "Sandbox"). Test Codex and Antigravity CLI with "Skip permissions", and the other two with an account that works. On the Mac, the account of Cursor CLI and Copilot CLI does not permit the use, and Gemini CLI does not answer in ACP, also with no sandbox. Pi and OpenCode start and work, but their cards did not end.
- OpenCode can send `code` of `update_task` as text, and the MCP server refuses it (2026-12-28). It is not a problem of the sandbox.
- The warning about the session D-Bus reads the default agent and the workflow. A card or a schedule with its own `agy`, `copilot` or `junie` gives no warning.

## Missing

- Second review of a reviewer (P-c141): an option of the project to turn the short review off. Now all the projects use it. **missing**.
- Second review of a reviewer (P-c141): a diff screen with the changes since the code round that a reviewer read last. Now only `get_task` gives them. **missing**.
- Reviewers of a card (P-142): a saved choice keeps an archived member and a removed reviewer, but a write with one of them fails. A client that reads the choice, changes it and writes it must remove these IDs first, or `Service` must accept the IDs that the saved choice has. **missing**.

## Partial

| # | Item | Plan | Now | Next step |
|---|---|---|---|---|
| 9 | Release build | `profile.release` with LTO. | `.github/workflows/release.yml` builds it for macOS and Linux on a `v*` tag (T-13, T-14). The tag `v0.2.0` ran and published the macOS archive. The Linux jobs did not run yet. The release 0.7.1 publishes the archive, `Kartaro.app` in the `.zip` file and the cask `kartaro.rb` (T-28). | Publish the `PKGBUILD` in the AUR (T-15). Open the pull request of the tap: `Casks/kartaro.rb` from the release, and the end of `Formula/kartaro.rb` (T-28). |
| 24 | Click on a notification | A click on the notification opens the task (`UNUserNotificationCenter` delegate). | Not built. The release now has an app bundle with the bundle identifier `com.toninho09.kartaro` (T-28), with the ad hoc signature of the linker. `UNUserNotificationCenter` with that bundle is not tested (G-26). | Run the app from the bundle and look at a notification. If the identifier is accepted, add the delegate and call `menubar::open_in_app`. If not, the bundle needs an Apple signature. |

## Changed

| # | Item | Plan | Now | Reason |
|---|---|---|---|---|
| 10 | Migrations | `rusqlite_migration`. | Own list with `PRAGMA user_version` (`crates/core/src/db.rs`). | Same result, one dependency less. |
| 11 | GUI watcher | A background thread. | A timer on the GPUI foreground executor. | The `data_version` check costs microseconds. A thread gives no gain. |
| 12 | GUI files | `app.rs`, `board.rs`, `card.rs`, `task_detail.rs`, `sidebar.rs`, `palette.rs`, `notify.rs`. | `app.rs` (state, actions) and `app/` with `sidebar.rs`, `board.rs` (with the cards), `detail.rs`, `settings.rs`, `palette.rs`. | The card is a function in `board/card.rs`. See G-06. |
| 14 | Shaders | Compiled at build time. | `runtime_shaders` (compiled at start). | This machine has no Xcode `metal` tool. This adds time to the start. |

## Not verified

| # | Item | Target | Measured | How to verify |
|---|---|---|---|---|
| 15 | Start time | < 100 ms to the first frame. | 170–200 ms, release build, 5,000 cards (`scripts/perf.py`). A GPUI window with no content takes 150–190 ms to its first frame on this machine. | Run `scripts/perf.py`. Test also without `runtime_shaders` (needs Xcode). |
| 16 | Idle memory | < 60 MB. | 96 MB RSS, release build, 5,000 cards. 44 MB of this is GPUI with an empty window. | Release build, then `ps -o rss= -p <pid>`. |
| 17 | Frame rate | 120 fps with 5,000 cards. | 60 Hz display: 2–4 frames over 16.7 ms in a scroll of 3 s; the draw of Kartaro is 0.1 ms per frame. A 120 Hz display is not tested. | `scripts/perf.py` scrolls for 3 s. Test on a 120 Hz display. |
| 19 | GUI by hand | Layout, drag and drop, keyboard, palette, dialogs, answer buttons. | Screenshots (`make docs-shots`) show the board, the task dialog and Settings. Clicks, drag and drop and the keyboard are not tested. | Plan "Verification" step 3. |
| 20 | macOS notification | Shows for each status in `[gui] notify_statuses` (default `awaiting_human`, `review`). | The code runs. Not seen on screen. A click on the notification does not open the task (G-26). | Run an agent `ask_human` while the GUI is open. |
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
| 39 | Windows, next steps | Global shortcut, signature, installer (T-22). | The installer is ready. Tested on the Windows 11 virtual machine with the binary of 0.5.0 (2026-12-24): the steps of `release.yml`, the pages, the Start menu, the `PATH`, an update and a removal while Kartaro is open. The shortcut and the signature are not started. | Look at the job of Windows in the next run of `release.yml`. |
| 36 | Usage limits of the CLIs (P-56, P-60) | A headless run waits for the reset and continues. | Unit tests with the fields of real interactive sessions. `claude -p` saves its conversation, but no headless run reached a limit yet. OpenCode 2: the reader agrees with two real records. Codex, Pi and Gemini CLI: from their source code. Antigravity CLI and Cursor CLI: from reports of users. | At the next usage limit, look at a headless run: it must be in the queue with the time of the reset. With a reserve agent (P-95), the run must continue with the other CLI in the same branch. |
| 37 | Warnings of a quiet agent and of conflicts (P-57, P-59) | A mark on the card, one notification. | Core tests. | Run two agents in worktrees that change the same file, and one agent with a long command. |
| 40 | Wait for the plan processes on Windows (P-40) | The wait for the use of a planner ends when all the processes of its terminal ended. | Found by review (kartaro#21): on Windows the wait can end too early. The PTY child has no job, and when the root already ended, `tree_alive` sees an empty tree while a child still runs. Unix is correct. | Start a plan on Windows, close the terminal before the draft, and check `ended_at` and `cost` in `agent_sessions`. |
| 41 | Conversations through ACP (P-80) | The agents work in a conversation in the board. | Tests with an agent of the tests. Real cards with Claude Code and OpenCode. Questions (P-83) with Claude Code, Codex, OpenCode, Antigravity CLI and Pi; the answers came from a script, not from the form. Short conversations with Cursor CLI and Grok, with a question and a permission (P-147). | Try Gemini CLI. Try Command Code with credits, also a question. In the board: answer a real question and a real permission, make a plan, start a schedule, and close the board during a turn. |
| 42 | Conversations of a project (P-89) | The human talks with an agent with no card. | Core tests with an agent of the tests. The page in screenshots. Claude Code answered, ended and continued the conversation; a program sent the messages, not the board. | In the board, with a real CLI: send a message, answer a permission, close the board during a turn, end, continue and delete the conversation, and get the notification with another page open. Click the line of the work of the agent (G-161) while the agent works. |
| 43 | Git servers (P-90 to P-93) | Issues and requests on GitHub, GitHub Enterprise Server and GitLab. | Tested with GitLab CE 19.7 in a container (port, subgroup, issue, request, failed CI, second push, merge). On github.com only the reads are tested. **Not verified**: a request opened on GitHub, GitHub Enterprise Server, the paid functions of GitLab, macOS and Windows. | Open and merge a pull request in a test repository on GitHub. Repeat on a server of a company. |
| 44 | Plan from a conversation (P-105) | The agent of a conversation starts a plan. | Core and MCP tests with an agent of the tests. Claude Code (2026-12-25): the draft, changes in an open and in an ended conversation, the approval, and a request without the word "Kartaro". A program did the steps of the human, not the board. | In the board: "Open plan", "Ask for changes", "Continue" after a failure, and "Discard". With Codex, Pi and Command Code: ask for a plan and for changes. |
| 45 | External alerts (P-108, P-117) | An alert reaches Telegram, Slack (webhook and bot) and ntfy, and a command of the user works on Windows. | The core tests of each service use a local server. `crates/cli/tests/alerts.rs` sends to ntfy and to a command from `kartaro work` with no board. **Not verified**: real accounts of the three services, the clicks in Settings → Integrations, and Windows. | With real accounts, connect each row of Settings → Integrations, click "Send a test", and let an agent ask a question with the board closed. Also check a public and a private Slack channel, a Telegram group and an ntfy topic with a token. On Windows, connect one service and save your own command. |
| 40 | macOS app bundle and cask (T-28) | The app is in Launchpad, Spotlight and the Dock with the Kartaro icon. `brew upgrade --cask` replaces the app and removes the quarantine flag. | Tested on this Mac (2026-12-27): `brew reinstall --cask` puts `/Applications/Kartaro.app` and the link `kartaro`; `kartaro --version` runs after the `postflight_steps` block; `open -a Kartaro` opens the app by name; System Events shows the name `Kartaro` and the identifier. Launchpad, Spotlight and the Dock are not seen on screen. `brew reinstall --cask` 0.7.0 → 0.7.1 from the tap (2026-12-28) replaces the app and the block removes the flag. `brew upgrade --cask` is not run. | Open Launchpad and Spotlight, search `Kartaro`, look at the Dock. After the next release, run `brew upgrade --cask kartaro` and check `xattr -p com.apple.quarantine /Applications/Kartaro.app` (no attribute). |
