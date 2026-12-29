# GUI decisions

## Review fixes — 2026-12-19

- **Decision**: Undo groups batch moves and field edits. Each card still has its own transaction.
- **Reason**: One Undo matches one user action. Cards that changed since the action stay unchanged.
- Use the display ID for menu bar windows. Resolve character shortcuts with the active keyboard layout.
- Use a target card to place a card in a column. Rebalance the column when no rank fits between two cards.

## G-01 — GPUI and gpui-component

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: `gpui` 0.3.0 and `gpui_platform` 0.3.0 from crates.io, pinned with `=`. `gpui-component` 1.0.0 for text inputs and the theme.
- **Reason**: GPUI renders on the GPU and is fast. gpui-component gives text inputs, so we do not write our own.

## G-02 — Keyboard first, palette, drag and drop

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: `h/j/k/l` and arrows move, `n` new card, `/` search, `m` move, `Enter` panel, `cmd-k` palette. Cards can also be dragged between and inside columns.
- **Reason**: Fast work for people who use the keyboard. Drag and drop for people who use the mouse.

## G-03 — macOS notifications

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: A notification shows when a task moves to `awaiting_human` or `review`. Not for the user's own changes.
- **Reason**: The human must know when an agent waits.
- **Changed by**: G-16 (the statuses come from the config), G-26 (a click does not open the task).

## G-04 — Sidebar and "Waiting for me"

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: The sidebar lists the projects and a "Waiting for me" view: `awaiting_human` and `review` tasks of all projects.
- **Reason**: One place to see all the work that waits for the human.
- **Changed by**: G-16 (the statuses come from the config), G-64 (the view is a feed of open questions; the count is the number of open questions), G-159 (the sidebar shows one project; the switcher has the list of projects).

## G-05 — Watcher on the foreground executor

- **Date**: 2026-12-19 · **Status**: Changed (the plan said a background thread; G-18 changes the interval)
- **Decision**: A GPUI timer on the foreground executor checks `data_version` every 100 ms.
- **Reason**: The check costs microseconds. A thread adds code and gives no gain.

## G-06 — View files

- **Date**: 2026-12-19 · **Status**: Changed (first one `app.rs` file, then split)
- **Decision**: `crates/gui/src/app.rs` holds the state, the data and the actions. The views are child modules in `crates/gui/src/app/`: `sidebar.rs`, `board.rs`, `detail.rs`, `settings.rs`, `palette.rs`. They are `impl KartaroApp` blocks, not new entities.
- **Reason**: `app.rs` had 1,260 lines, and the new look changed each view.

## G-07 — Markdown description

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: The description has Edit and Preview. Preview renders Markdown with `TextView::markdown` from gpui-component (headings, lists, inline code, code blocks, links, emphasis). Code blocks are monospace with a background; no syntax highlight. Notes and questions in Activity render Markdown too. Links open in the browser. The inputs stay plain text. No new crate. The dialog opens in Preview when the description is not empty.
- **Reason**: Humans and agents write Markdown. Text is easier to read rendered.

## G-08 — All work with the mouse

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: Each action has a button or a field in the GUI: new project, link a repository folder (macOS dialog), "Agents can finish" switch, "+" on each column, status and priority buttons, "Human only" switch, "Release to Todo", "Save", "Delete", "×" to close the panel and the error bar. The keyboard and the palette stay as shortcuts.
- **Reason**: The user asked that a user can do all work with buttons and the mouse.
- **Consequence**: The task panel edits `waits_on`. One "Save" button saves title, tags, waits on and description.

## G-09 — Linear style, light and dark themes

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: The look follows Linear: dense, thin borders, small icons, a colored dot for each status. Two themes, "Kartaro Light" and "Kartaro Dark", in `crates/gui/themes/kartaro.json`. The user selects Light, Dark or System in Settings or in the palette. System follows the macOS appearance and changes with it.
- **Colors**: accent `#5e6ad2`. Status: Backlog and Closed gray, Todo light gray, Doing `#f2c94c`, Awaiting human `#f2994a`, Review `#5e6ad2`, Done `#4cb782`. Priority: P0 red, P1 orange, P2 yellow, P3 gray. Code: `crates/gui/src/theme.rs`.
- **Reason**: The user asked for a modern look, a theme choice, and a look close to similar products.
- **Changed by**: G-78 (a status icon in place of the dot, layered surfaces, shadows, priority bars, tag colors).

## G-10 — Integrated title bar

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: The window has a transparent title bar (`TitleBar::window_options()`). The macOS window buttons sit on the sidebar. The header row (view name, search, "New card", "⌘K") moves the window.
- **Reason**: The user chose this, like Linear and Zed.

## G-11 — Lucide icons from `gpui-kit-assets`

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: The icons come from `gpui-kit-assets` 1.0.0 (the Lucide icons of gpui-component). The binary embeds only the gpui-component icon set and the extra icons that `theme.rs` names.
- **Reason**: The same icon set as the components. A small binary.

## G-12 — Errors as toasts

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: An error shows as a toast at the bottom right, with a close button. It closes after 6 s. It replaces the red bar across the board.
- **Reason**: The bar moved the board down and stayed until the user closed it.

## G-13 — Settings and New project as modal dialogs

- **Date**: 2026-12-19 · **Status**: Accepted (changes the Settings panel of G-09 and the sidebar form of G-08)
- **Decision**: "Settings" and "New project" open as modal dialogs (gpui-component `Dialog`). The right side is only for the task panel. Code: `crates/gui/src/app/dialogs.rs`.
- **Reason**: The user asked for it.

## G-14 — The board is always visible; one dialog at a time

- **Date**: 2026-12-19 · **Status**: Accepted (changes the task panel of G-09 and the inline "new card" input)
- **Decision**: The board is always visible. The task details and "New card" open as modal dialogs, like Settings and New project (G-13). Only one dialog shows at a time: a new dialog closes the open one. "New card" has all the task fields. In the task dialog, `j`/`k` and the arrows show the next or the previous card of the column.
- **Reason**: The user asked for it.
- **Consequence**: Esc or a click outside closes a dialog without a save.

## G-15 — Menu bar item and Dock badge

- **Date**: 2026-12-19 · **Status**: Changed (G-16, G-17, G-19, G-75)
- **Decision**: Kartaro shows an item in the macOS menu bar with the number of cards that wait for the user and a menu with these cards. The Dock icon shows the same number as a badge. Code: `crates/gui/src/menubar.rs` (`NSStatusItem`, `NSDockTile`).
- **Reason**: The user asked for the status in the menu bar, so the user sees a card that asks for interaction without the Kartaro window.
- **Consequence**: The app needs the `objc2-app-kit` crate. The close button of the window hides the window, it does not quit the app. A click on the Dock icon shows the window again. The count is the number of cards in the statuses of G-16. G-75 changes the title of the item to one counter for each status.

## G-16 — The statuses that wait for the user

- **Date**: 2026-12-19 · **Status**: Accepted (changes G-03 and G-04)
- **Decision**: The list `[gui] waiting_statuses` in `config.toml` gives the statuses that wait for the user. The default is `["awaiting_human", "review"]`. The view "Waiting for me", the count in the sidebar, the count in the menu bar and the Dock badge, and the notifications use this list. An empty list gives an empty view, no count and no notification.
- **Reason**: The user asked for a list that the user can change, for example `doing` with a question.
- **Consequence**: The Settings window has a group "Waiting for me" with one status button for each status. Code: `crates/gui/src/app/settings.rs` and `KartaroApp::set_waiting_statuses` in `crates/gui/src/app.rs`.
- **Changed by**: G-64 (the view "Waiting for me" and the count in the sidebar do not use the list; the feed shows the open questions of the agents).
## G-17 — Answer from the menu bar item

- **Date**: 2026-12-19 · **Status**: Accepted (changes G-15)
- **Decision**: A click on a card with the status `awaiting_human` in the menu of the item opens a small window under the item. The window has the reference, the project, the title and the answer form of the first open question, the same form as the task dialog. "Send answer" writes the answer and closes the window. `Esc` or a click outside of the window closes it. "Open in Kartaro" closes the window and opens the board with the "Waiting for me" view and the task dialog. A click on a card of another status opens the board with the task dialog. Code: `crates/gui/src/app/answer_window.rs`.
- **Reason**: The user asked for a way to answer a question from the menu bar item, without the board window. The board window can stay hidden.
- **Consequence**: The close button of the board window hides only that window (AppKit `orderOut`), not the full app. The app stays active. The app quits when the board window closes for real (⌘Q or "Quit Kartaro"); the small window closes alone. GPUI has no API to hide one window, so `crates/gui/src/menubar.rs` finds the AppKit window by its class name `GPUIWindow`. When the window is not found, the close button hides the full app, as before.

## G-18 — The GUI checks every 50 ms

- **Date**: 2026-12-19 · **Status**: Changed (changes G-05; A-24 replaces the interval)
- **Decision**: The timer of the GUI checks `data_version` every 50 ms (`POLL` in `crates/gui/src/app.rs`).
- **Reason**: An agent change then shows in 43–51 ms on average (p95 52–66 ms), against 73–86 ms with 100 ms. The idle CPU of the GUI stays at 0.4–0.5 %.
- **Consequence**: The target "agent change visible < 250 ms" is met (T-01). The MCP server keeps its interval of 100 ms for `wait_for_decision`.

## G-19 — The menu bar reads 20 cards and a count

- **Date**: 2026-12-19 · **Status**: Accepted (completes G-15)
- **Decision**: The menu of the item shows the first 20 cards that wait for you, in board order. Kartaro reads only these 20 cards and the count (`Service::list_tasks` with a limit, and `Service::count_tasks`). Kartaro makes the item after the first frame of the board window.
- **Reason**: With 1,000 cards that wait, the read of all the cards cost 4 ms on each reload. The item at the start delayed the first frame by 11 ms.
- **Consequence**: `MAX_CARDS` is in `crates/gui/src/menubar.rs`. The "Waiting for me" feed reads the open questions with no limit (G-64).

## G-20 — The task dialog shows "Blocks" and the dependency IDs are links

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: The task dialog shows a "Blocks" property when tasks wait on the task. Each ID shows its status. The IDs under "Waits on" and in "Blocks" are links. A click opens the dialog of that task, also when that task is not on the board.
- **Reason**: The dialog showed only what a task waits on. The user could not see which tasks wait for the task that is open, and could not open a dependency with one click.
- **Consequence**: `Service::task_detail` reads `blocks` (`Blocked` in `crates/core/src/model.rs`). The MCP `get_task` reply has a line `blocks: …`. The task line does not change.

## G-21 — Reorder projects by drag and palette

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: The human reorders projects in the sidebar by drag. A drop on a row puts the project before that row. A drop below the last project moves it to the end. The palette has "Move project up" and "Move project down" for the current project. Only visible (not archived) projects count in the order. The new position is the middle value between the neighbours, or `MAX(position) + 1` at the end (`Service::reorder_project`).
- **Reason**: The human controls the project order. The keyboard and the palette do the same action. Archived projects do not appear.

## G-22 — Keyboard shortcuts dialog

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: `?` (on the board) and `cmd-/` open the "Keyboard shortcuts" dialog. The palette has the item "Keyboard shortcuts". The dialog is a modal dialog (G-14) and has four sections: Board, Task dialog, Palette and General. The keys show with the `Kbd` element of gpui-component. The table is in `crates/gui/src/app/dialogs.rs`; `docs/gui.md` is the reference. `--open help` opens the dialog for a screenshot.
- **Reason**: The user can see the shortcuts without the docs. One dialog at a time stays.

## G-23 — The "My tasks" view

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: The sidebar has a "My tasks" view below "Waiting for me". The query is `[gui] my_tasks_query` in `config.toml`, default `is:human is:open`. The Settings window has the query field and "Save". The view shows the tasks of all projects and the sidebar shows the count. The key `u` and the palette item "Go to My tasks" open the view. The header title is "My tasks". An empty query hides the view. `--open my-tasks` opens the view for a screenshot.
- **Reason**: The human sees the tasks that are for humans without a search. The filter is configurable in the same way as the waiting statuses.

## G-24 — Undo the last human change

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: `cmd-z` on the board and "Undo last change" in the palette revert the last human change of a card. The stack has all changes of the session, newest last. The changes are moves (status and position) and field edits (title, description, tags, priority, waits on, human-only). Each undo is `Service::update_task` with `Actor::Human` and records an event. The undo runs only when the card still has the values that the change set. When an agent changed them since, the undo does nothing and shows "<id> moved since; nothing to undo" (or "changed since"). Toasts: "Moved back <id> to <status>" and "Restored <id>".
- **Reason**: A bad move or edit is easy to make with drag and drop. An undo does not hide the change of an agent.

## G-25 — Batch selection of cards

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: Cmd-click toggles a card in the selection; Shift-click selects the column range from the cursor; `x` toggles the focused card; `Esc` or the bar "×" clears the selection. Selected cards show a check mark and the accent border. The header selection bar has Move to, Tag (dialog: add or remove one tag), Priority and Delete (two clicks). Dragging a card of the selection moves all selected cards as one block in board order. A batch action makes one `Service` call per card (one transaction and one event per card). `--screenshot --select <ids>` selects cards for a screenshot.
- **Reason**: Moving, tagging, prioritizing and deleting many cards takes one action. No new `Service` method is needed.

## G-26 — A click on a notification does not open the task

- **Date**: 2026-12-19 · **Status**: Accepted (changes G-03)
- **Decision**: The macOS notification stays text-only (`mac-notification-sys`). A click on the notification does not open the task. The menu bar item opens the task. `objc2-user-notifications` and a delegate `didReceiveNotificationResponse` are not used.
- **Reason**: The binary has no app bundle. The 2026-12-19 spike showed that `NSBundle.mainBundle().bundleIdentifier()` is `None` and that `UNUserNotificationCenter.currentNotificationCenter()` ends the process with `NSInternalInconsistencyException` (`bundleProxyForCurrentProcess is nil`). Thus the `UNUserNotificationCenter` path cannot run without an app bundle.
- **Consequence**: To open the task on a click, ship Kartaro as a signed app bundle with a bundle identifier. Then use `UNUserNotificationCenter` and call `menubar::open_in_app` from the delegate. Code: `crates/gui/src/notify.rs`.

## G-27 — Task references in the description and comments

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: In the description (Preview) and in the comment text (notes and question texts), a task reference with the pattern `[a-z][a-z0-9_-]*#[0-9]+` is a link in the style of the `ref_links` of `Blocks`. A click opens the dialog of that task through `open_reference`, also when the task is not on the board. `#12` alone, `api#` and punctuation after a reference are not part of the link. A pure function `segments` splits the text into text and reference parts; text parts render Markdown. Markdown marks that span a reference (`**api#12**`, `` `api#12` ``) do not stay one mark.
- **Reason**: A note that speaks of another task opens it with one click. The key prefix makes a match clear: `#12` alone is ambiguous.

## G-28 — Quick add window and global shortcut

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: A global shortcut opens a small window in the style of the answer window (G-17). It has only a title field, a project selector and "Add". `Enter` or "Add" makes the card with status `backlog` through `Service::create_task` with `Actor::Human`, then closes the window. `Esc` or a click outside closes the window. The default project is the project of the current board; the selector changes it. The shortcut has no default: `[gui] quick_add_shortcut` in `config.toml` turns it on, and an empty value turns it off. Settings → "Quick add" saves the value. The pattern is `mod-mod-key`, for example `cmd-shift-k` (T-08).
- **Reason**: The human captures a card quickly from any app. Backlog is the place for new cards that are not ready. A global shortcut that the user selects does not take a key that the user uses in other apps.

## G-29 — Swimlanes in the board

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: The board header has a "Group" menu: None (default), Priority, Owner or Tag. Each column groups its cards into lanes before it renders them. Priority order: P0, P1, P2, P3, No priority. Owner order: You (`human`), then the agents in alphabetical order, then Unassigned. Tag order: each tag of the visible cards in alphabetical order, then No tag. A card with two tags shows in the two lanes. Empty lanes do not show. A lane header shows the name and the count of the cards. Cards keep the order of the column. The choice is not saved.
- **Reason**: A large column is easier to scan when a property of the cards splits it. The grouping is a view preference that changes during the work.

## G-30 — Hide and order columns per project

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: `[gui.columns]` in `config.toml` maps a project key to the list of its visible statuses, in order. A column that is not in the list is hidden. A project without a key uses all 7 columns in the default order. Settings → "Columns" (for the current project) has a checkbox for each column and up/down arrows for the visible columns; each change saves the file. The full default order removes the key; an empty list hides all columns. On a project board, the visible columns show in the list order; each hidden column shows after them as a thin strip with the dot, the count and the name in a vertical stack of letters. A click on the strip shows the column again at its default position and saves the file. The "My tasks" view shows all 7 columns. The "Waiting for me" view is a feed without columns (G-64). Hidden columns are skipped by the left/right cursor keys.
- **Reason**: A project does not need all 7 columns. The user sets the order one time and keeps it.

## G-31 — Approve and Request changes in review

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: A task in `review` has "Approve" and "Request changes" next to "Save" in the task dialog and as icon buttons on the card (on hover or when the card is selected). "Approve" moves the task to `done`. From the dialog it closes the dialog; from the card it does not open the dialog. From the card, "Request changes" opens the dialog and puts the focus in the comment box. In the dialog, "Request changes" requires a comment. It saves the comment and moves the task to `todo` in one transaction. The move clears the owner. The agent reads the reason in `get_task`. Both actions use `Service::update_task` with `Actor::Human`, so the rule records `task.moved`. Drag and drop and the keyboard do not change.
- **Reason**: The review decision is one click. The reason for the change goes in a comment of the task.
- **Changed by**: G-121 (the actions are at the bottom of the dialog, not next to "Save").

## G-32 — Agent name chip with a fixed color

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: `theme::agent_color(name)` picks one of 8 fixed colors with a hash of the name. The same name always gives the same color in all views. There is no setting. In the card, in the "Owner" field and as the author of a comment, an agent (a name different from `human`) shows as a chip with its name and its color. The owner `human` keeps the `User` icon in the accent color. `kartaro#27` (swimlanes) and `kartaro#39` (activity center) will use the same function.
- **Reason**: With more than one agent, the color shows who has the card at a glance. A hash needs no configuration and is stable between sessions.
- **Changed by**: G-130 (a mark with two letters for each CLI, and the name in gray).

## G-33 — Click a tag or a priority to filter the board

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: The tag chips and the priority text of a card are clickable. A click adds `tag:<tag>` or `priority:P<n>` to the end of the filter text, or removes that term when it is already there (the other terms stay). The function `toggle_filter_term` splits the filter text into terms (the filter tokenizer: double quotes keep spaces) and joins the terms with one space. The card click does not open the task dialog.
- **Reason**: The human filters by a tag or a priority without typing. A second click removes the filter.

## G-34 — An empty column is narrow and expands during a drag

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: A column with 0 cards after the filter shows only its header (dot, name, count, `+`) with 120 px of width. A column with cards keeps at least 250 px. During a drag, an empty column under the card expands to 250 px and goes back to 120 px when the card leaves. The drop rules do not change. The same rule applies to the "My tasks" view. The "Waiting for me" feed has no columns (G-64).
- **Reason**: An empty column does not need the space of a full column. Cards in the other columns get more room. The expanded column is a large drop target.
- **Changed by**: G-79 (the header sets the width of an empty column, at least 120 px).

## G-35 — Autocomplete in the board filter

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: With the caret right after `prefix:` (no space), the filter box shows a list of up to 8 values under it, filtered by the text after the colon (case-insensitive prefix). Prefixes with a list: `tag:` (tags of the project tasks, or of visible projects when no project is shown), `owner:` (owners of those tasks), `project:` (visible project keys), `status:`, `priority:`, `is:`, `has:`, `no:` and `sort:`. There is no list for `title:`, `description:`, `comment:`, `id:`, `comments:` and dates. `↑`/`↓` move the highlight, `Tab` or `Enter` replace the typed part with the value and a space, `Esc` closes the list; a second `Esc` clears the focus as before. `is:mine` is not in the list because the board filter does not accept it (MCP only). The keystroke interceptor consumes the list keys before the input.
- **Reason**: The syntax is long. The human does not need to remember the values. The tags and owners come from the tasks of the current project, so a value that filters nothing does not show.

## G-36 — Filter chips, count and empty result

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: When the filter text has terms, a row under the header shows one chip per term, with an `×` that removes that term from the filter text. The split follows the filter tokenizer: spaces separate terms and double quotes keep spaces. The search box stays the plain `Input` of gpui-component. With terms in the filter, a count next to the box shows `<filtered> of <total> cards` with `,` between thousands: `<filtered>` is the sum of the columns of the board; `<total>` is `count_tasks` for the view without the search filter (the project, the open questions of `Service::inbox` or `my_tasks_query`). When the filter matches no card, the board shows `No card matches the filter` and a `Clear filter` button in the center; the button empties the search box. The same header, chips and count work in the "Waiting for me" feed (G-64) and in the "My tasks" view.
- **Reason**: A raw filter string hides which terms are active and how many cards remain. An empty result needs a clear way out.

## G-37 — Ask before a dialog drops edited fields

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: The task dialog and the "New card" dialog compare their fields with the values that the dialog loaded. The task dialog fields are title, description, tags, `waits_on` and steps. The "New card" dialog asks only when the title or the description has text. With an edit, `Esc`, the close button, a click outside, the `Cancel` button of "New card" and `j`/`k` (another card) do not close or switch at once: a "Discard changes?" layer shows inside the same dialog with "Discard" and "Keep editing". "Keep editing" is the default button and `Enter` keeps editing; `Esc` closes the layer. `Discard` closes the dialog or shows the other card. The dialog vetoes the close through the `on_cancel` callback of the dialog. The property changes that save at once (status, priority, owner, human only) are not part of the comparison. "Save" sets the new loaded values.
- **Reason**: `Esc` and a click outside are easy to hit. A lost description or a long list of steps costs time. The layer stays inside the one open dialog (G-13), so the focus and the keys do not change.

## G-38 — Copy the task and its reference from the dialog

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: The title row of the task dialog has a "…" menu with "Copy reference" (`api#12`) and "Copy as Markdown". The Markdown has the title as `# Title`; one line `ID · Status · Priority · Owner` with the empty fields omitted; `Tags:` and `Waits on:` lines when they exist; `## Description` when the description is not empty; and `## Comments` with one line `- author · YYYY-MM-DD HH:MM UTC: text` per comment with text. The pure function `task_markdown` in `app/copy.rs` builds the text. The clipboard write is `cx.write_to_clipboard`; after a copy a toast shows "Copied".
- **Reason**: A task in a chat with an agent needs the full context: the ID, the status, the description and the comments. A fixed Markdown form makes the paste compact and readable.

## G-39 — Remember the window bounds and the last view

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: `config.toml` keeps the board window position and size (`window_x`, `window_y`, `window_width`, `window_height`) and the last view (`last_view`: `project:<key>`, `waiting` or `my-tasks`) in `[gui]`. The GUI writes them at quit through `App::on_app_quit` (it does not write them in screenshot mode). At start it uses the saved bounds when all four values exist and the bounds cross a display; otherwise it uses the default 1400×860 centered bounds. After the first frame it selects `last_view`; the CLI `--project` and `--open` win over it. The column scroll is not kept.
- **Reason**: The human opens the board again in the same place and view. A screen change can make the saved bounds unreachable, so the bounds need a check.
- **Changed by**: G-159 (the last project opens, not the last view).

## G-40 — Settings → Agents

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: Settings has an "Agents" section with one line for each target of `crates/core/src/connect.rs` (A-17): the CLI name, its path on the `PATH` of the login shell, the state from the CLI config file (`Connected`, `Not connected` or `Unknown`) and a button. When the binary is on the `PATH`, the button is "Connect" and runs the command of `kartaro connect` in the background, with the path found and the `PATH` of the login shell; the line shows "Running…" and then the result. Otherwise the button is "Copy command" and copies the command to the clipboard; the line shows "Copied". The section reads the `PATH` and the config files when Settings opens.
- **Reason**: The human connects the agents and sees if they are connected without the terminal. The GUI reads the `PATH` of the login shell because a Dock app does not get it.

## G-41 — Tooltips

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: A tooltip uses the gpui-component tooltip (`Tooltip::new(text)`) through the GPUI `tooltip` builder on the hovered element; a card of the virtual list builds its tooltip only on hover. The texts: bot icon `Agent: <name>`, user icon `Human`, link icon of a waiting card `Waits on <refs>`, age `<age> in <status>`, `+` and "New card" `New card`, `⌘K` `Command palette`, tag chip `Filter by tag:<tag>`, priority `Priority P<n>`. The card title shows its full text only when the line is cut: `on_prepaint` compares the text width with the title box and the tooltip builder returns an empty view when the text fits.
- **Reason**: An icon or a cut title does not show its meaning. A tooltip explains it without a click. Only the hovered card builds its tooltip, so the scroll keeps its speed.

## G-42 — Sounds and celebration

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: `[gui] sounds` is `false` by default. Settings → Appearance has a "Sounds" switch that saves the file. With sounds on, the GUI plays macOS system sounds with `NSSound::soundNamed` (`objc2-app-kit`): "Pop" for a task that an agent moves to `awaiting_human`, "Glass" for a task that an agent moves to `review`, "Blow" for a task in `doing` whose lease expires. The pure function `sound::sound_events(old, new, old_now, now)` in `crates/gui/src/sound.rs` compares the open tasks at two points and returns the events. It ignores a move to `awaiting_human` or `review` that has no agent owner and sounds a lease expiry one time. The GUI checks after each poll change and on each poll tick for lease expiry; a human write resets the snapshot without a sound. When a human move empties the `review` column, the board shows 1.5 s of confetti drawn with a GPUI `canvas` and `paint_quad`; no asset and no new dependency.
- **Reason**: The user hears an agent in another window without watching the board. The celebration marks the last card of the review.

## G-43 — Unread dot on cards with agent activity

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: `tasks.seen_at` is the time the human last opened the task (migration 12; NULL = never opened). `Service::unread(project_id)` returns the IDs of the tasks of the project with a `task_changes` row with `actor_kind = 'agent'` or a comment with `author_kind = 'agent'` newer than `seen_at`, or with such activity when `seen_at` is NULL. A change of the human does not make a task unread. `Service::mark_seen(reference)` writes `seen_at` in one `IMMEDIATE` transaction and records the event `seen`. Opening the task dialog (`fill_detail`) calls `mark_seen`. The card shows a small accent dot at the top right when its ID is in the unread set, with the tooltip "Changed by an agent". The GUI reloads `unread` with the columns: for a project view it calls `unread` for the project; for the views across projects it unites `unread` of all projects.
- **Reason**: A card that an agent changed needs attention after the notification is gone. The dot goes out when the human opens the task.

## G-44 — Activity center

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: `Service::activity(limit)` reads the union of `task_changes` rows with `actor_kind = 'agent'` and comments with `author_kind = 'agent'`, newest first, with the reference, the project, the task title and the current status. A status change is `moved`, another field change is `changed`, and a comment kind gives `comment`, `question` or `answer`. The header has a bell to the right of `⌘K` with the count of items newer than `[gui] activity_seen_at`. Opening the bell sets `activity_seen_at` to the current time and saves `config.toml`; the filter starts at "All". The panel under the bell shows the last 100 items with the "All" and "Needs action" filters; "Needs action" keeps tasks in `awaiting_human` or `review`. A click on an item opens the task through `open_reference`. The `--activity` screenshot flag opens the panel.
- **Reason**: The work of the agents is visible without the macOS notification. The user sees what the agents did in all projects.
- **Changed by**: G-159 (the activity is of the open project).

## G-45 — Three steps in the empty state

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: With no projects, the board shows "No projects yet" and three numbered steps. Step 1 "Create a project" has a button that opens the New project dialog. Step 2 "Link a repository" shows the path `Settings → Project → "Link repository folder…"` and has no button: the step needs a project. Step 3 "Connect an agent" has a button that opens Settings with the Agents section first. `settings_agents_first` moves the Agents section before Appearance; the regular Settings entry keeps the standard order.
- **Reason**: A new user sees the three steps in order. The first and the third work at once; the second needs a project, so the GUI shows where it is.

## G-46 — Send to agent: ready prompt per agent

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: `Service::agents()` gives the agent names of the board: task owners and the authors of comments, task changes and work log lines with agent kind, without repetition and without `human`. `config.toml` has `[agent_prompts]`, one text per agent. `Config::prompt_for(agent)` gives the saved text, or `Work on {ref} in Kartaro. Read the task with get_task first.` when the text is missing or empty. `fill_prompt` replaces `{ref}` with the task reference. Settings → Agents has one prompt field per agent of the board, filled with the saved text or the default; "Save" writes `config.toml`. The "…" menu of the task dialog has the submenu "Send to agent" with one item per agent; a click copies the prompt with `{ref}` replaced and shows "Prompt copied for <agent>".
- **Reason**: A prompt for an agent is ready in one click. The user changes the wording of the prompt per agent without a new build.

## G-48 — Floating card window

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: `crates/gui/src/app/floating.rs` holds one small window (`WindowKind::PopUp`, 320×400 px) that follows one card above the other apps. It shows the title, status, owner, age of the last change, and the last 20 comments and work log lines in time order. `KartaroApp::reload` reads the card again, thus the window updates with each sync of the board and after each write of the GUI (a write of the GUI connection does not change `data_version`). A click on the title opens the task dialog in the board window. "×" and Escape close it. There is one window: "Open in floating window" in the "…" menu of the task dialog and the command palette command with a selected card change its card or open it. Since 2026-12-21 the window opens at its last position: `[gui] floating_x` and `floating_y`, written at quit.
- **Reason**: The user follows an agent in another app without the full board window.

## G-50 — Collapsed Done and Closed columns

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: Done and Closed show as a 48 px strip in all projects and views: status dot, count (the filtered count when a filter is active) and the name in a vertical stack of letters. A click opens the column at the normal width; a click on the column header collapses it again. The cursor keys open the column when the selection goes into it, thus the selected card is always visible. The open state is kept only in memory (`KartaroApp::open_collapsed`), not in `config.toml`. During a drag, the strip expands to 250 px while a card is over it and receives the drop, as an empty column (G-34). A column hidden by G-30 stays hidden.
- **Reason**: With many finished cards, the Done and Closed columns take screen space without daily use. The collapsed strip keeps their count visible.
- **Changed by**: G-134 (a button in the header closes the column; Backlog has the strip too, and its choice is saved).

## G-51 — Review fixes in the GUI

- **Date**: 2026-12-20 · **Status**: Accepted
- **Decision**: The menu bar item and the Dock badge show the total count from `count_tasks`; the menu keeps at most 20 cards. A drag in the same column resolves the target row before it removes the dragged card; a drop on the card itself does nothing. Undo records the values returned by `update_task`, not the raw field text, so normalized tags, titles and dependencies revert correctly. `open_dialog` increments `dialog_seq` before it closes the old dialog, so an immediate old-dialog release does not clear the new state. The batch tag input removes every `#`.
- **Reason**: These cases gave a capped count, a wrong drop order, false Undo conflicts and a possible empty task dialog.
- **Changed by**: G-75 (the title of the item shows one counter for each status; the Dock badge keeps the total).

## G-52 — Celebration switch in Settings

- **Date**: 2026-12-20 · **Status**: Accepted
- **Decision**: `[gui] celebrations` is `true` by default. Settings → Appearance has a "Celebration" switch that saves `config.toml`. `KartaroApp::celebrate` returns before it starts the timer when the value is `false`.
- **Reason**: Some users do not want the confetti. The switch removes it without a change of the board.

## G-53 — Collapsed Done and Closed strips

- **Date**: 2026-12-20 · **Status**: Accepted
- **Decision**: G-50 stays. The strip shows a status icon at the top (`circle-check` for Done, `check` for Closed), the name in a vertical stack of letters in the middle and the count in a rounded pill at the bottom. The background and the border use the status color at low opacity; the hover makes the background stronger. Closed uses `muted.foreground`, because the status color of Closed is too faint. The icons come from the default component bundle.
- **Reason**: The old strip was a flat gray box with a small dot and a number. The new strip reads as its status and keeps the count visible.
- **Changed by**: G-78 (the strip uses the status icon of G-78: Closed shows `circle-x`; the count pill uses the status color).

## G-54 — The activity panel closes on an outside click

- **Date**: 2026-12-20 · **Status**: Accepted
- **Decision**: While the activity panel is open, the window renders a transparent backdrop under the panel. A click on the backdrop sets `activity_open` to `false`. The panel stops the propagation of a click, so a click inside the panel keeps it open.
- **Reason**: The panel stayed open after a click on the board.

## G-55 — The task dialog header keeps clear of the close button

- **Date**: 2026-12-20 · **Status**: Accepted
- **Decision**: The title of the task dialog has 28 px of right padding. The "More" button ("…") sits left of this space.
- **Reason**: The dialog draws its close button ("×") in the top right corner. The "…" button touched the "×" and was almost under it.

## G-56 — Selected items in Settings choice groups

- **Date**: 2026-12-20 · **Status**: Accepted
- **Decision**: The theme group and the "Statuses that wait for you" group are rows of buttons. A selected button uses `Button::primary()` (accent background, white text); an unselected button uses `Button::outline()`. A click on a waiting status adds or removes that one status (`KartaroApp::toggle_waiting_status`).
- **Reason**: The outline selected style of `ButtonGroup` was a gray that was too near the unselected color, and `Button::active` painted only while the button was pressed. The user could not see the active theme or the waiting statuses.

## G-57 — Quick add shortcut field

- **Date**: 2026-12-20 · **Status**: Accepted
- **Decision**: The text input of the Quick add shortcut becomes a record field. A click starts the record. The app holds the keys with `App::intercept_keystrokes` while `shortcut_recording` is true. The next keystroke with cmd, ctrl or alt becomes `[gui] quick_add_shortcut`; `Esc` cancels; `Backspace` or `Delete` without a modifier clears it. The field shows the shortcut as key caps (`⌘ ⇧ K`). "Clear" turns it off. A key without a modifier and a key that `menubar::is_valid_shortcut` rejects do nothing.
- **Reason**: The user had to know the text syntax `cmd-shift-k`. The record field needs no syntax.

## G-58 — Menu of the Done and Closed columns

- **Date**: 2026-12-20 · **Status**: Accepted
- **Decision**: A right click on the Done or Closed column, open or closed, opens a context menu with one item. Done has "Send N cards to Closed": the cards of Done in the current view (after the filter) move to Closed, in one batch. Closed has "Delete N cards": the cards of Closed in the current view are deleted, in one batch. A confirmation dialog shows the count and the effect. Cancel closes the dialog. The item is disabled when the column has no cards. The actions are `KartaroApp::send_done_to_closed` and `KartaroApp::delete_closed_cards`.
- **Reason**: The user removes the finished cards without a drag for each card. The confirmation prevents an accidental delete.

## G-59 — Icon of a project

- **Date**: 2026-12-20 · **Status**: Accepted
- **Decision**: `projects.icon` (migration 17) holds a name from `PROJECT_ICONS` in `crates/core/src/model.rs`, or an empty string. `Service::set_project_icon` accepts only a name of the list and records `project.updated`. Settings → Project has a picker: "Letter" (empty) and the 12 icons. The sidebar square shows the icon instead of the first letter; a paused project keeps the `Pause` icon. The header of a project view shows the icon, or the Kanban icon when the project has no icon. The extra icons are in `theme::ExtraIcons`.
- **Reason**: A name or a key letter does not show the area of the project at a look. The small list keeps the picker simple and the assets in the bundle.

## G-60 — Icon of the app

- **Date**: 2026-12-20 · **Status**: Accepted
- **Decision**: `crates/gui/assets/icon.png` is a 1024×1024 PNG with the accent square and the white kanban symbol. `menubar::init` calls `set_app_icon`: the PNG is in the binary with `include_bytes!`, `NSImage` reads it from `NSData`, and `NSApplication::setApplicationIconImage` sets the Dock icon. The menu bar item has its own template PNG (G-61).
- **Reason**: An unbundled binary shows the default executable icon in the Dock. The runtime image needs no signed app bundle.

## G-61 — Icon of the menu bar item

- **Date**: 2026-12-20 · **Status**: Accepted
- **Decision**: The menu bar item uses `crates/gui/assets/menubar.png` (44×44, transparent, three white bars) with `NSImage::setTemplate(true)` and a size of 18×18, in place of the SF Symbol `checklist`.
- **Reason**: The item shows the same kanban symbol as the app icon. A template image is black in the light menu bar and white in the dark menu bar.

## G-62 — Context menu of a project

- **Date**: 2026-12-20 · **Status**: Accepted
- **Decision**: A right click on a project in the sidebar opens a menu with "Rename…", "Icon" and "Color". "Rename…" opens a dialog with the `project_name_input` and "Save"; it renames the project of the menu, not the project of the board. "Icon" lists "Letter" and the 12 names of `PROJECT_ICONS`; "Color" lists "From key" and the 8 values of `PROJECT_COLORS`. A click saves with `Service::set_project_icon`/`set_project_color`. `projects.color` (migration 18) holds a `#rrggbb` value or an empty string; `theme::project_color_of` uses the value when it is set, else the color from the key. The palette is the same 8 colors as before.
- **Reason**: The user changes the name, the icon and the color of a project without the Settings dialog, and a color from the key was not a choice.

## G-63 — Context menu of a card

- **Date**: 2026-12-20 · **Status**: Accepted
- **Decision**: A right click on a card opens the items of the "…" menu of the task dialog: "Copy reference", "Copy as Markdown", "Open in floating window" and the "Send to agent" submenu. `detail::fill_task_menu` builds the items for both menus. "Copy as Markdown" of a card reads the task of the menu with `task_detail`, so it works for a card that is not open in the dialog.
- **Reason**: The same actions are available on the board without opening the dialog first. One function keeps the two menus equal.

## G-64 — "Waiting for me" is a feed of open questions

- **Date**: 2026-12-20 · **Status**: Accepted (changes G-04 and G-16)
- **Decision**: The view "Waiting for me" is a vertical feed of the open questions of the agents in all projects. A card is in the feed when its status is `awaiting_human` and its last question comment has no answer comment after it (`kartaro_core::open_question`). The newest question is first. Each item shows the card reference, the project key, the agent chip, the age of the question, the title of the card, the description of the card (Markdown) and the answer form, the same form as the task dialog. "Send answer" writes the answer and the item leaves the feed. A click on the title opens the task dialog. The search box filters the feed by the card fields. The feed has no columns, no "Group" menu and no "New card" button. With no open question, the feed shows "No question waits for you.". The count in the sidebar is the number of open questions. The key `i`, the palette item "Go to Waiting for me" and `--open waiting` open the feed.
- **Reason**: The user asked for one place to interact with the agents that work and wait for an answer. A board of `awaiting_human` and `review` cards mixes two different jobs and shows no question.
- **Consequence**: `[gui] waiting_statuses` no longer changes the view and the sidebar count. The menu bar count, the Dock badge, the notifications and the Settings group keep the list. `Service::inbox(query)` in `crates/core/src/service.rs` gives the items. `Service::inbox_count()` counts the open questions in one query, and the sidebar uses it on each reload. `crates/gui/src/app/inbox.rs` renders the feed. A card in `review` is not in the feed; the user finds it on the project board. `sort:` in the search box has no effect on the feed (A-12).
- **Changed by**: G-159 (the feed is of the open project, or of all projects).

## G-65 — A second GUI shows the window of the first GUI

- **Date**: 2026-12-20 · **Status**: Accepted
- **Decision**: When `$KARTARO_HOME/gui.sock` accepts a connection, a new `kartaro` process sends `show` to the socket and quits with exit code 0. The first GUI receives `show` and does the same as a click on the Dock icon (`menubar::show`): the app comes to the front and the board window is active. The other arguments of the second process have no effect. The CLI `open` gives the error `the gui did not reply` when a GUI accepts the connection and sends no line in 2 s; before, an empty reply was a success.
- **Reason**: Two GUIs on one board give two windows with different states and no clear one in front. One line in the protocol solves the problem with no lock file.

## G-66 — A write changes only the cards of its tasks

- **Date**: 2026-12-20 · **Status**: Accepted
- **Decision**: After a write (of the user or of another process), the GUI reads the events after the sequence of the last sync of the board. When the view is one project, the filter box is empty and each event has a task, the GUI loads each task of the events with `Service::task_by_id` and puts its card in the column of its status, in the position order. A task that is deleted or that is in a different project leaves the board. Each other change reads the full board: a view with a filter, "My tasks", "Waiting for me", an event of a project (it can change many cards, for example the key of a project), and a sequence that is too old. The counts, the menu bar item, the activity, the open task dialog and the floating window reload after each write, also in the short path. `Service::open_task_states` gives the state of the open tasks for the sounds (G-42). It reads no title and no description.
- **Reason**: The board of the performance test has 6,010 cards. A full read of the board was 55 ms and the sounds read 35 ms, after each write of an agent. The cards of the events are the only change of the board in the common case. The short path costs 0.6 ms for the cards. The reload after a write went from 105 ms to 20 ms in a debug build.
- **Consequence**: A change of the database with no event does not change the board. Rule 2 says that each write records an event. `--bench-poll` prints the time of each part: `projects`, `waiting`, `menu`, then `cards` (short path) or `tasks` and `rest` (full read).

## G-67 — A render runs no SQL

- **Date**: 2026-12-20 · **Status**: Accepted
- **Decision**: A render function of the GUI calls no `Service` function that reads the database. The reload reads the agent names of the board; the "Send to agent" prompts of each card use that list. Settings reads its lists of projects when it opens and at each reload while it is open. The menu bar item builds its menu again only when its cards or its count change. The task dialog and the floating window read the open task from an `Rc<TaskDetail>`, so a render makes no copy of it.
- **Reason**: Each card ran `Service::agents` in each frame to build the prompts of its menu, and a render of the task dialog made a copy of the task with its comments. With 6,010 cards, the reload after a write went from 21.8 ms to 18.8 ms, and a frame does less work when the board has many cards. The result on the screen is the same.
- **Consequence**: A change of the agents, of the projects, or of the count of tasks of a project shows in the GUI at the next reload (50 ms), not in the same frame.

## G-68 — A toast that is not an error has an information icon

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: `KartaroApp::error` shows a toast with the warning icon in the danger color. `KartaroApp::notice` shows the same toast with the information icon in the accent color. "Copied", "Prompt copied for …" and the messages of Undo ("Moved back `api#3` to todo", "Restored `api#3`") use `notice`. The palette command "Release task" and the button "Release" of the task dialog have the icon `CornerUpLeft` (Lucide). "Release" moves the card to `todo` and clears the owner. The icon of Undo made the user think that "Release" reverts the last change.
- **Reason**: A confirmation with a warning icon looks like an error. A user who copies a reference looks at the bottom right to know that the copy is good.
- **Consequence**: A message that says that an action was not done stays an error toast, for example "Nothing to undo".

## G-69 — The celebration counts the cards in Review with no filter of the search box

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: After a move of the user from `review`, the GUI starts the confetti when the count of the tasks in `review` is 0. `KartaroApp::review_count` reads the count with `Service::count_tasks` and the query `status:review` (and the query of "My tasks" in that view). The search box does not filter the count.
- **Reason**: Before, the GUI looked at the Review column on the screen. With a filter in the search box, the column was empty although cards were still in `review`, and the confetti came for a column that was not empty.
- **Consequence**: A card that the search box hides stops the confetti. The count is one SQL read after each move from `review`.

## G-70 — The grouped board is a virtual list

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: With a grouping, each column is a GPUI `list` with a `ListState`. `KartaroApp::lanes` holds the lanes of each column and `lane_scrolls` holds the list of each column. The rows of the list are the lane headers and the cards. The list measures only the rows in view, because a header and a card do not have the same height. The reload builds the lanes (`rebuild_lanes`); a render builds none. `select` scrolls the list to the row of the selected card in its lane (`grouped_row`). `--bench-scroll` scrolls the list of the first column when the board is grouped, and the bench starts once in a run: a render does not start it again.
- **Reason**: The grouped column rendered each lane header and each card in each frame. Debug build, project with 10,014 cards, 2,002 cards in Todo after the filter: a render took 80–85 ms and a frame came each 400–490 ms. Now a render takes 0.21 ms and a frame comes each 17 ms (60 Hz), the same as the board with no grouping. The screenshot is pixel-equal to the screenshot before the change.
- **Consequence**: The length of the scroll is an estimate until the list measures a row: a lane header is shorter than the size hint of a row (86 px). The gap above a card is a padding of its row, because the list stacks the sizes of the rows and a margin is not a size.

## G-71 — Text in the log box or in a comment in edit is an unsaved change

- **Date**: 2026-12-20 · **Status**: Accepted
- **Decision**: The task dialog asks before it closes when the log box or a comment in edit has text (G-37). `fill_detail` clears the log box when the dialog opens a card. The "Cancel" button of the rename dialog of a project goes through the same guard as the other dialogs. The arrow keys of the dialog use a safe column index. The dialog clears the state of a comment edit and of the project key when it closes.
- **Reason**: A log line and a comment edit cost the same work as a description. Before, that text was lost.

## G-72 — The Tag action changes the tag in one transaction

- **Date**: 2026-12-20 · **Status**: Accepted
- **Decision**: The Tag action of the selection bar calls `Service::toggle_tag`, one transaction for each card.
- **Reason**: Before, the GUI read the tags and wrote the full list with `update_task`; an edit of the tags of an agent between the two calls was lost. A read and a write of the same field must be in one transaction (rule 2).

## G-73 — "Delete project" is disabled when the project has tasks

- **Date**: 2026-12-20 · **Status**: Accepted
- **Decision**: "Delete project" in Settings is disabled when the project has tasks. The tooltip gives the count: `<n> tasks; delete the tasks first`.
- **Reason**: The service refuses to delete a project with tasks (rule 8). A disabled button shows the rule before the click; a toast after the click shows it too late.

## G-74 — A screenshot process does not send `show` to an open GUI

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: `kartaro --screenshot <path>` does not call `socket::show_first()`. It saves the PNG also when another GUI listens on `$KARTARO_HOME/gui.sock` (G-65).
- **Reason**: Before, `make shot` and `make docs-shots` sent `show` to the open GUI, received `ok` and quit with exit code 0 without a PNG. The old PNG stayed, and nothing showed the error.

## G-75 — One counter for each status in the menu bar item

- **Date**: 2026-12-21 · **Status**: Accepted (changes G-15 and G-51)
- **Decision**: The menu bar item shows one counter for each status of `[gui] waiting_statuses` that has cards, in board order. A status with no cards gives no counter. When no status has cards, the item shows only the symbol. The Dock badge shows the total of the counters. `[gui] menubar_format` gives the text of the counters: `code` (the default) shows a code and the number (`A2 R5 ✓3`; `✓` is Done, because `Doing` has `D`), `name` shows the name and the number (`Awaiting human 2 · Review 5 · Done 3`), `number` shows only the numbers (`2 · 5 · 3`). The tooltip of the item gives the name and the count of each status. Code: `counters` in `crates/gui/src/menubar.rs`, `KartaroApp::reload_counts` in `crates/gui/src/app.rs`, `MenuBarFormat` in `crates/core/src/config.rs`.
- **Reason**: The user asked for one counter for each status, for example `done` and `review`, so that the user sees each status without the Kartaro window. The user asked for a choice between the three formats.
- **Consequence**: `reload_counts` reads one count for each status of the list with `Service::count_tasks`, in place of one count of the list. The total is the sum of the counts. The menu of the item does not change: it shows the first 20 cards in board order, so the cards of a status stay together. A render runs no SQL (G-67): the counts stay in `KartaroApp::waiting_counts`. The Settings window has one button for each format in the "Waiting for me" section. A click saves the format and changes the item at once, with no read of the database (`KartaroApp::set_menubar_format`).

## G-76 — A board keeps at least one visible column

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: In Settings → Columns, the checkbox of the last visible column is disabled. An empty list in `[gui.columns]` gives all 7 columns.
- **Reason**: Decision of the human after a code review. A board with no column has no place for the cursor.

## G-77 — One GUI for each data folder, with a lock file

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: The GUI holds a lock on `$KARTARO_HOME/gui.lock` while it runs. A second GUI that cannot take the lock sends `show` and quits. A screenshot process takes no lock.
- **Reason**: Before, a second GUI started when the first GUI did not reply to `show` in 2 s. Then two GUIs ran on one database.

## G-78 — Visual refresh: layers, status icons, priority bars, tag colors

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: The GUI keeps the dense style of G-09 and adds depth, color and hierarchy. Only the look changes. No rule, data, shortcut or command changes.
  - **Theme** (`crates/gui/themes/kartaro.json`): `shadow` on, `radius` 7, `radius.lg` 12. Three surface layers: the window background, the column (`muted`) and the card (`popover`). Dark: background `#0d0e10`, column `#141518`, card `#1a1b1f`, border `#25272c`, ring `#7c86f0`. Light: background `#fbfbfc`, column `#f1f1f4`, card `#ffffff`, border `#e4e4e9`. The accent stays `#5e6ad2`.
  - **Status icon** (`theme::status_icon`): a Lucide icon in the status color replaces the dot in all views. Backlog `circle-dashed`, Todo `circle`, Doing `loader-circle`, Awaiting human `circle-question-mark`, Review `eye`, Done `circle-check`, Closed `circle-x`.
  - **Priority bars** (`priority_bars` in `app.rs`): three bars in the priority color. P1 fills three bars, P2 two, P3 one. P0 is a red square with `!`. The card, the task dialog and the priority menu use them.
  - **Tag color** (`theme::tag_color`): a fixed color from a hash of the tag name, with the palette of the agent chips (G-32). The chip has the color at 14 % as background and the color as text.
  - **Avatar** (`avatar` in `app.rs`): a round mark with the first letter of the agent name in its color; the human has the `User` icon in the accent color. The owner chip, the activity timeline, the Activity panel and the floating window use it.
  - **Board**: each column has a gradient of its status color at the top. The header has the status icon, the name and the count in a pill (`count_pill`). In a project with a WIP limit, a 3 px bar under the `doing` header shows the share of the limit. A card is a raised surface with a soft shadow (`theme::card_shadow`); the hover adds a larger shadow (`theme::lifted_shadow`); the selected card has a ring and a glow (`theme::focus_glow`). The reference uses the mono font. A card in `awaiting_human` has a tint of the question color. The row height is 92 px (G-70 stays: fixed height).
  - **Header and sidebar**: the header shows the project mark, the name and the count of open cards. The search box has the `/` key hint. `⌘K` is a key cap. The bell has a bubble with the unread count. The filter chips use the accent color. The sidebar brand and the project marks use gradients. The active item has an accent tint and a bar on the left. The counts are pills; the "Waiting for me" pill has the question color.
  - **Dialogs**: the task title is larger. The title row has a status pill. Each property has an icon. Edit and Preview are a segmented control. The activity is a timeline with avatars on a vertical line. Settings shows each section in a rounded group with an icon. The palette marks the selected row with the accent tint and a bar, and shows keys as key caps.
  - **Waiting for me**: the feed is centered (max 760 px). The options of a question are tiles. A question has an orange `?` badge.
- **Reason**: The user asked for a much more beautiful GUI. The old surfaces had little contrast, the status was a 9 px dot, the priority was text, and all tags were gray.
- **Performance**: shadows and gradients are GPU quads. The render still reads no SQL (G-67) and the card height stays fixed (G-70).
- **Changed by**: G-129 (text colors), G-130 (agent marks), G-131 (Review is cyan, the human is gray).

## G-79 — An empty column is as wide as its header

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: A column with 0 cards after the filter has the width of its header (status icon, name, count pill, `+`), at least 120 px. G-34 stays for the rest: only the header shows, and a drag expands the column to 250 px.
- **Reason**: With the header of G-78, 120 px cut the names to "B…" and "T…". The user could not read the column names.

## G-80 — The task dialog shows the code of the task

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: When a task has a code round (M-21), the task dialog is wide (up to 1500 px) and as tall as the window: the task on the left, the code panel on the right. Each side scrolls alone. The "Code" button in the dialog title (`+a −r`) hides and shows the panel (session only). The panel has the round menu (newest first), the commit chips ("All" and each commit), Unified or Split, a file list with the counts and a "viewed" mark (session only; a viewed file folds), and the diff of gpui-component with syntax colors (tree-sitter: Rust, TypeScript, TSX, JavaScript, Python, Go, TOML, Markdown). Line notes are only in the "All" view: a click on the `+` of a line opens a note box. A note is a draft until Approve, Request changes or Save, and counts as an unsaved change (G-37). Saved notes of the round show under their line. In Activity a line note shows `on <file>:<line> · round <n>` and the quoted line. A card with code shows `+a −r` of the latest round. The Kartaro themes have their own syntax colors with no pure red or green, so the text stays readable on the colors of the removed and added lines.
- **Reason**: Decision of the human (grill of 2026-12-21). The patch loads when the round or the commit changes, never in render (G-67). The card height does not change (G-70).
- **Changed by**: G-81. A line note saves at once; there are no drafts.

## G-81 — Line notes save at once; the GUI does not write the work log

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: "Add note" in the code panel saves the line note as a comment at once (`update_task` with one note). The note shows under its line and in Activity. There are no drafts and no "Remove": the note is a `note` comment, so Activity has "Edit" and "Delete" for it. Only a note box with text counts as an unsaved change. "Request changes" needs a comment in the box, or a line note of the human with a time at or after `status_at` of the task (the time it entered `review`). The task dialog shows the work log as read-only lines; the field and "Add log" are gone. The "Log" section shows only when the task has log lines. Agents (MCP `log`) and the CLI (`kartaro log`) still write the log.
- **Reason**: Decision of the human after use of G-80: the draft flow was strange, and the human does not write the work log.

## G-82 — A line note can be on many lines

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: In the code panel, select text over many lines, then click the `+` at the end of the selection (the gesture of the gpui-component diff). The note quotes all the selected lines, at most 50; `Service` rejects more. The lines stay selected while the note box is open. The `+` of one line still makes a note on one line. The note shows under its last line with `lines <a>-<b>`. Activity shows `on <file>:<a>-<b> · round <n>` and all the quoted lines. `get_task` shows `on <file>:<a>-<b> (round <n>):`, then each quoted line with `> `, then the body on its own line. The table `comments` keeps the first line in `start_line` and `start_side` (migration 22).
- **Reason**: Decision of the human (2026-12-21). A review comment is often about a block of code, not one line.

## G-83 — An image file shows a thumbnail and a large view

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: In the file list of the code panel, an image file has the `image` icon, the label "image" and a thumbnail of 72 px, as the attachments of the task (P-19). A click on the file shows the image large in the place of the diff, at the full width, with "Back to the diff", the path in the repository and `Esc` to return. `Esc` closes the image before the dialog. A click on a file of the diff closes the image and scrolls to the file.
- **Reason**: Decision of the human (2026-12-21). The human wants to see the image of a commit in the task dialog, where it was "not shown".

## G-84 — Activity is one timeline: changes, comments and log lines, oldest first

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: The section Activity of the task dialog is one timeline in the order of the events, oldest first. The line "Created by" is the first entry. After it, the changes from `update_task`, the lines of the work log and the comments follow by their time. Two entries with the same time show in this order: the change, the log line, the comment. A log line has the avatar, the author chip, the word "logged", the age and the text; it has no edit and no delete. The section Log does not exist.
- **Reason**: Decision of the human (2026-12-21). The changes showed newest first and the comments oldest first, so the Activity had two orders. The human wants one sequence that follows the events, as a conversation: the newest entry is at the bottom, near the comment box.

## G-85 — Saved filters: one list for the sidebar and the filter menu

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: `[[gui.views]]` in `config.toml` keeps the saved filters, each with `name` and `query`. Each saved filter is a sidebar view of all projects (as "My tasks", with a count) and an item of the bookmark menu next to the search box, which puts the query in the search box of the current board. "Save current filter…" asks the name. A right click on the sidebar item has "Edit…" and "Delete". The names are unique and not empty. The last view can be `view:<name>`.
- **Reason**: Decision of the human (2026-12-21): both uses, from one list.
- **Changed by**: G-159 (a saved filter shows the cards of the open project).

## G-86 — Run agent from the board

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: The card context menu, the "…" menu of the task dialog and the palette have "Run agent": `<CLI> in terminal` and `<CLI> headless` for Claude Code, Codex and Gemini CLI. The command templates are editable per CLI (`[agent_commands.<bin>]`, `{prompt}` is the quoted prompt; defaults `claude {prompt}` / `claude -p {prompt}`, `codex {prompt}` / `codex exec {prompt}`, `gemini -i {prompt}` / `gemini -p {prompt}`). The terminal app is a setting: Terminal, iTerm2 or Ghostty (`[gui] terminal_app`). Kartaro writes a script in `runs/` and runs it in the repo folder (A-21). A headless run has its own process group, so it continues after the GUI quits; its output goes to a log file, and `kartaro log` adds the end line with the exit code. The agent claims the task itself: Kartaro does not claim it. The default prompt becomes `Work on {ref} in Kartaro. Read the task with get_task, then move it to doing.` A terminal run shows the error of the launcher when the terminal app does not open.
- **Reason**: Decision of the human (2026-12-21). Before, the human copied a prompt ("Send to agent") and pasted it in a terminal.

## G-87 — Terminals in the Kartaro window

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: The sidebar has a section TERMINALS under PROJECTS: one item for each open terminal and "New terminal". A click on an item shows the terminal in the main area, in the place of the board (a field `terminal_open`, not a new `Scope`, so the board views do not change). "New terminal" starts the login shell in the linked repo folder of the current project, else in the home folder. "Run agent" has a third mode, `<CLI> in Kartaro`: Kartaro writes the script of the run (G-86, the "In terminal" command) and runs `/bin/sh <script>` in a new terminal with the title `<bin> <ref>`. The process continues when the user goes to another view. A terminal whose process ended stays in the list with `exited` until the user closes it. The item menu has "Rename…" and "Close"; "Close" on a running process asks first. `cmd-q` and "Quit Kartaro" with running terminals ask first; "Quit" sends SIGHUP to the processes and waits for at most 1 s. The terminals do not open again after a restart. The PTY and the grid come from `alacritty_terminal` (T-11); Kartaro draws the grid with GPUI.
- **Reason**: Decision of the human (2026-12-21): create the terminals from the sidebar, use them for "Run agent" and for a free shell, and confirm at quit. A terminal inside the window keeps the agent run next to the board.
- **Changed by**: G-159 (a terminal belongs to a project).

## G-88 — The state of a terminal in the sidebar

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: Each terminal item in the sidebar shows a state. The first state that applies is used: exited; waits for your answer (the task of a "Run agent" in Kartaro is in `awaiting_human`); needs you (the program rang the bell); working (output in the last 5 s); idle (no output for 5 s). A dot shows unseen output of a terminal that is not visible. A "Run agent" terminal also shows the status icon of its task, with a warning clock for an expired lease. The bell clears when the user types in the terminal or shows it. A terminal that rang the bell counts in "Waiting for me" (one item at the top of the feed, with "Open terminal"), in the Dock badge and in the menu bar menu. A terminal whose task waits for an answer counts only one time, as the question. The program title (OSC 0 or 2) shows in the tooltip and in the header. The icon moves: a green loader turns while the terminal works, and the bell pulses when the terminal needs the human (request of the human, 2026-12-21). Idle and exited terminals have a still icon, so the window draws no frames for them.
- **Reason**: Decision of the human (2026-12-21): use both signals (the task status and the activity of the terminal), idle after 5 s, and count the terminals that need the human in "Waiting for me" and in the Dock badge. The task status is the same for all agents. The activity and the bell also work for a free shell. `alacritty_terminal` does not give OSC 9 notifications, so the bell is the signal of the program.

## G-89 — Pi, OpenCode and a custom agent

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: "Run agent" has five CLIs: Claude Code, Codex, Gemini CLI, OpenCode and Pi (`RUN_AGENTS`), then one custom agent from Settings → Agents (`custom_agent` in `config.toml`). The custom agent has a name, which is also its binary, and the two commands of G-86 (default `<name> {prompt}`). OpenCode defaults: `opencode --prompt {prompt}` in a terminal, `opencode run {prompt}` headless. Pi defaults: `pi {prompt}` and `pi -p {prompt}`. "Connect" and `kartaro connect` also register Kartaro in OpenCode. OpenCode has no `mcp add` command, so Kartaro adds `mcp.kartaro` to `~/.config/opencode/opencode.json` and keeps the other keys (the JSON keeps its key order). A file with comments (JSONC) does not change. Pi has no MCP, thus it has no "Connect" line (changed by G-99). The "Run agent" menu has one submenu for each agent, and the submenu has the modes "In terminal", "In Kartaro" and "Headless" (request of the human, 2026-12-21). The palette keeps one item for each agent and mode, because the user types to search it.
- **Reason**: Request of the human (2026-12-21): add Pi and OpenCode to "Run agent" and "Connect", and one custom agent with a name and commands. One custom agent is enough (KISS); the command fields already let the user change all the commands.

## G-90 — Agent terminals in the task dialog

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: The right panel of the task dialog (G-80) has tabs: `Code` and one tab for each terminal of the task. "Run agent ▸ <agent> ▸ In Kartaro" keeps the task dialog open (from the card menu or the palette, it opens the dialog) and selects the tab of the new terminal. This changes G-87, where the run closed the dialog. A `+` in the tab bar runs an agent in Kartaro for the task. The terminal is the same session as in the sidebar TERMINALS: closing the dialog does not stop the agent. The panel shows for a task with code or with terminals. A terminal draws in one place only: when the dialog shows it, the main area shows `Shown in the task dialog`. The two sides of the wide dialog scroll alone and keep the dialog height: the dialog body is not in the scroll area of the dialog, so a long activity does not make the panel taller (request of the human, 2026-12-21). A divider between the two sides changes their width (task side 420–900 px, panel at least 360 px), with `h_resizable` of gpui-component; the width is not saved (request of the human, 2026-12-21).
- **Reason**: Decision of the human (2026-12-21): "In Kartaro" opens in the tab, the same terminal as the sidebar, one tab for each terminal. The user can follow the agent and the changed code of the task in one place.


## G-91 — Run agent for a project

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: The right-click menu of a project in the sidebar has "Run agent ▸ <agent> ▸ In terminal / In Kartaro". The agent starts in the repo folder of the project with no prompt. `run::command_line` with an empty prompt removes `{prompt}` and the flag in front of it (`opencode --prompt {prompt}` becomes `opencode`). A headless run needs a prompt: the menu has no "Headless", and `run::start` refuses a headless run with an empty prompt. A Kartaro run opens the terminal in the main area. In TERMINALS, the item of an agent terminal (task or project) shows the mark of its project; a free shell shows none.
- **Reason**: Request of the human (2026-12-21): no prompt, the same submenu as the task (without "Headless", because a headless agent with no prompt does nothing), the project icon only on agent terminals.

## G-92 — The Archived column: the last 10 cards and a search

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: The Archived column shows the last 10 cards that went into it (by `status_at`, newest first). A search field under its header matches the title, the ID or a tag (no case), and the column then shows all matches. A hint under the field tells how the column works. The count pill shows all archived cards of the view. The menu of Done has "Archive N cards": in a project view all Done cards of the project, also the cards that the filter hides. The menu of Archived has "Delete N cards" (the cards that the column shows) and, in a project view, "Delete all archived cards (N)" (`Service::delete_archived`, one transaction). Each action has a confirmation. The menu bar code of Archived is `X`. This changes G-58 and G-50 only in the names and the counts.
- **Reason**: Decision of the human (2026-12-21). Old cards made the board heavy. The human finds an old card with the search.

## G-93 — Organize many projects: pins, groups, sidebar search, full delete

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: The sidebar shows the projects in sections: PINNED, one section for each group, then PROJECTS (no group). A pinned project leaves its group while it is pinned. A group opens and closes, and has a menu: rename, move up, move down, delete. The project menu has "Pin"/"Unpin", "Move to group" and "Delete project…". A drop of a project on a section header puts it in that section. A field "Find a project" above the projects filters them by name or key; `Enter` opens the first match. The pins and the groups are in `config.toml` (`gui.pinned`, `[[gui.groups]]`), not in the database: agents do not see them and there is no migration. "Delete project…" (project menu and Settings) opens a dialog that shows the count of tasks and asks the user to type the key; then it deletes the project with its tasks and files. This replaces the two-click delete and the disabled button of G-73. The sidebar list scrolls.
- **Reason**: Decision of the human (2026-12-21): with many projects the sidebar list is long. The human chose groups, pins, a search of projects only, the data in `config.toml` (like the saved filters, G-85), the order PINNED, groups, PROJECTS, and a full delete that needs the typed key.
- **Changed by**: G-159 (the sections are in the project switcher).

## G-94 — Settings with pages, and new settings

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: The Settings dialog is 820 px wide. It has a list of pages on the left: General, Appearance, Notifications, Agents, Terminals, Sidebar, and, when a project board shows, Project and Columns; Archived projects shows when a project is archived. New settings in `config.toml`: `[gui] notifications` (macOS notifications, default on), `[gui] dock_badge` (default on), `[gui] menubar_counters` (default on; off hides only the text counters, the symbol stays), `[gui] terminal_font_size` (10 to 20, default 13) and `[gui] terminal_idle_s` (2 to 60, default 5). A terminal change applies to the open terminals at once. The General page shows the data folder, `config.toml` and the database path, and the version. The Project page has all the settings of a project: name, icon, color, place in the sidebar, "Pause agents", the agent rules, the repositories, archive and delete. The Sidebar page lists the saved filters and the project groups, with move, change and delete. A dialog that a Settings page opens goes back to Settings after "Save".
- **Reason**: Decision of the human (2026-12-21): the old Settings was one long list. The human chose pages on the left, the new settings for notifications, the badge and the terminals, a full project page, the data and about part, and a page to manage the saved filters and the groups. The menu bar switch hides only the counters, so the item and its menu stay usable.

## G-95 — Kartaro runs on Linux

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: The GUI runs on Linux with Wayland and X11. This changes P-02. `menubar.rs` stays for macOS; `menubar_linux.rs` has the same functions without a menu bar item, a badge or a global shortcut. The close button quits the app on Linux. `ctrl` replaces `cmd`, but in a terminal the `ctrl` keys go to the shell. Notifications use `notify-send` and sounds use `canberra-gtk-play`. "Run agent" uses `$TERMINAL` or the first known terminal app.
- **Reason**: The human asked for Linux support (2026-12-21). Without a menu bar item, a hidden window has no visible way back, so the close button quits. The system programs need no new dependency.

## G-96 — Repository folder in the New project dialog

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: The New project dialog has an optional "Repository folder" field. The project and its link are one transaction (`Service::create_linked_project`, which also saves the local folder).
- **Reason**: The human asked for it (2026-12-21). Before, the user had to create the project and then link the folder in Settings.

## G-97 — Remove the custom agent

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: In Settings → Agents, the command row of the custom agent has "Remove" next to "Save". It removes the agent and its commands from `config.toml`. The commands of a known agent stay.
- **Reason**: The human could not find how to remove the agent (2026-12-21): the only way was to save an empty name.

## G-98 — Zoom of the interface

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: `[gui] zoom` in `config.toml` (80 to 200 percent, step 10, default 100) scales the interface. Settings → Appearance and `cmd-=`, `cmd--` and `cmd-0` change it. `theme::set_zoom` scales the font sizes in the theme configs, and the views use `theme::px` in place of `gpui::px`. The terminal font size is multiplied by the zoom.
- **Reason**: The human asked for it (2026-12-21). GPUI has `Window::set_scale_factor` only for tests.

## G-99 — Pi in Connect

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: "Connect" and `kartaro connect` also register Kartaro in Pi, with `pi mcp add kartaro -- <kartaro> mcp`. The state comes from `mcpServers` in `~/.pi/agent/mcp.json` (`PI_CODING_AGENT_DIR` changes the folder). This changes the Pi part of G-89.
- **Reason**: The human asked for it (2026-12-21). Pi now has MCP and the `pi mcp` command (seen in Pi 1.11.0).

## G-100 — Test notification

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: Settings → Notifications → "Send test" posts a notification, also when `[gui] notifications` is off. A toast shows "Test notification sent" or the error, for example when `notify-send` is not installed.
- **Reason**: The human asked for it (2026-12-21). The other notifications ignore errors, so the user does not see why none shows.

## G-101 — Tray icon on Linux

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: On Linux, Kartaro has a tray icon (`crates/gui/src/menubar_linux.rs`). It uses StatusNotifierItem over D-Bus, with the crate `ksni`. The icon has a red dot when a card or a terminal waits for you. The menu has the same lines as the macOS menu. A click on a card always opens the board on the task, because the desktop does not give the position of the icon for the small answer window. A left click shows the board, when the desktop sends it. The close button still quits the app (G-95).
- **Reason**: The human asked for it (2026-12-21). StatusNotifierItem has no text next to the icon, so the dot replaces the counters. GNOME shows no tray without an extension, and GPUI cannot hide a window on Linux, so a close button that only hides the window could leave no way back.

## G-102 — Settings dialog of a project

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: The project menu of the sidebar has "Settings…". It opens the Settings dialog with only the pages Project and Columns, for the project of the menu (`project_edit_key`). The board stays on its project. The two pages in Settings stay, for the project of the board.
- **Reason**: The human asked for it (2026-12-21). Before, the user had to open the board of a project to change its settings.
- **Changed by**: G-159 ("Project settings" in the sidebar; Settings has no project pages).

## G-103 — The workflow in the board

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: The project settings have the page Workflow. A card shows a mark for a run, the queue or a failure. The task dialog lists the runs with "Log", "Stop" and "Try again". A failure sends a notification. A background thread starts the agents. A terminal rule opens a terminal and does not take the focus. A switch that starts agents at once asks first.
- **Reason**: Decision of the human (P-32). An agent that starts alone must be easy to see and to stop.

## G-104 — Hide agents

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: Each agent in Settings → Agents → "Run agent" has a checkbox (default on). `hidden_agents` in `config.toml` keeps the agents with no check. `Config::run_agents` does not return them, so the menus, the palette and the workflow list do not show them. Their commands stay saved. A workflow rule that uses a hidden agent continues to use it. "Connect" and "Send to agent" show all their agents.
- **Reason**: Request of the human (2026-12-21). Most users have one or two of the CLIs. A stop of a workflow because of a display choice would be a surprise.

## G-105 — The workflow as a diagram

- **Date**: 2026-12-21 · **Status**: Changed (G-106 moves the stages into the columns)
- **Decision**: The page Workflow shows the diagram Todo → Author → Review → Reviewer → Done, with "Changes" on the way back to Todo. A stage that is on has the accent color. A stage that is off is dashed. A click on a stage shows its options below the diagram. The concurrency is three cards. The limits have "−" and "+" and save at each click. The page stays in the settings dialog of the project.
- **Reason**: Request of the human (2026-12-21). The three equal forms of G-103 did not show what occurs with a card.

## G-106 — Each agent in the column that starts it

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: The diagram of the page Workflow shows the columns Todo, Doing, Review and Done. The stages are in the columns, not between them: "Author" and "Changes" in Todo, "Reviewer" in Review. The arrows show only the moves of a card. This replaces the layout of G-105. "Runs in" is now "Opens in".
- **Reason**: Request of the human (2026-12-21). A stage between two columns looked like a step after the column. The reviewer works while the card is in Review.

## G-107 — `app.rs` in smaller files

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: `crates/gui/src/app.rs` keeps the state, the start, the navigation and the main render. The writes, the reads, Undo, the changes of `config.toml`, the filter box, the header and the bench are in their own files in `crates/gui/src/app/`. This continues G-06.
- **Reason**: The file had 3,316 lines. The work of 0.3.0 adds more code to the same areas.

## G-108 — Merge dialog

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: "Approve and merge…" opens a dialog for a card with a branch. "Approve without merge" is in the dialog. Cards with no branch keep "Approve".
- **Reason**: The target and the type are a choice for each merge (P-34).

## G-109 — Progress on the card in Doing

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: A card in Doing shows its current step (or its last work log line), a bar of the steps and the time of work. Only the rows of the Doing column are higher.
- **Reason**: The human sees what each agent does with no click. One height for each column keeps the virtual list fast.

## G-110 — Agents view

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: "Agents" in the sidebar shows the agents of all projects: what needs the human, what works, the queue with the reasons and the last runs. Shortcut `a`.
- **Reason**: The runs were visible only on each card. With many agents, the human needs one place to follow, stop and start them again.
- **Changed by**: G-159 (the view is of the open project, or of all projects).

## G-111 — Draft of a plan

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: The draft is a dialog with one row for each card; a click opens the fields. A new draft of the agent does not replace the changes of the human without a click. The plans wait in "Waiting for me".
- **Reason**: The human reads the plan as a list and changes only some cards. "Waiting for me" is the place for all that needs the human.

## G-112 — The user can change the default prompts

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: Settings has the page "Prompts" with all the default prompts. The changes are in `[prompts]` in `config.toml`. The order is: the text of the project (workflow) or of the agent, then the text of `[prompts]`, then the text of Kartaro. A text must keep its necessary fields: `{ref}`, or `{goal}` and `{plan}`. The prompts for one agent (G-46) move from the page "Agents" to this page.
- **Reason**: Request of the human (2026-12-22). The same change in each project is slow. Without `{ref}` or `{plan}`, the agent does not know its card or its plan.

## G-113 — Page of a plan with stages

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: The draft of a plan is a page in place of the board, with one column for each stage of the dependencies, a panel and automatic save. It replaces the dialog of G-111. The stage comes from the dependencies, so a card has no drag and drop.
- **Reason**: Decision of the human (2026-12-22). The list did not show the order and what can run at the same time, and a request for changes left the draft.

## G-114 — Antigravity CLI

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: "Run agent" and "Connect" have Antigravity CLI (`agy`). Gemini CLI stays in the lists. A user can hide it (G-104). An empty config file of a CLI means "Not connected".
- **Reason**: Request of the human (2026-12-22). Antigravity CLI replaced Gemini CLI for personal accounts in June 2026. Company licenses and paid API keys still use Gemini CLI.

## G-115 — Minimize and maximize on GNOME

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: On Linux, the header adds "Minimize" and "Maximize" when the `button-layout` of the desktop does not have them. The other buttons keep the place of the setting.
- **Reason**: Request of the human (2026-12-22). GNOME shows only "Close" by default, and `TitleBar` obeys this setting, so the board had no visible button for these actions.

## G-116 — "Copy prompt for" in place of "Send to agent"

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: The submenu "Send to agent" (G-46) has the name "Copy prompt for". Its action does not change.
- **Reason**: Request of the human (2026-12-22). The item only copies text. The old name looked like "Run agent".

## G-117 — The celebration is off by default

- **Date**: 2026-12-22
- **Status**: Accepted. Replaces the default value of G-52.
- **Decision**: `[gui] celebrations` is `false` by default. The switch in Settings → Appearance stays.
- **Reason**: The user asked for it. The confetti is for the users who want it.
- **Consequence**: Kartaro writes all the values of `config.toml`, so a file from an older version keeps `celebrations = true`. The user turns it off with the switch.

## G-118 — Tab "Schedules"

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: The schedules have a tab beside "Board" and "Plans", and one dialog for a new schedule and for a change. Their agents also show in the view "Agents".
- **Reason**: The human selected the tab. The settings of a project hide the next start and the history.

## G-119 — Calendar of the schedules

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: The tab "Schedules" has the views "List", "Month" and "Week". The calendar shows the next starts and the starts that occurred. The starts of one schedule in one day (month) or one hour (week) are one entry.
- **Reason**: The human selected the two periods, the history and the clicks. The list does not show how the starts spread over the days. Without the groups, a schedule each 5 minutes fills a day with 288 entries.

## G-120 — Stop the headless agents of "Run agent"

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: The view "Agents" shows the headless agents of "Run agent" with "Log" and "Stop". `run::start` writes `runs/<name>.agent` with the process ID, the card, the CLI and the time.
- **Reason**: The human wants one place to see and stop all the headless agents. The runs of the workflow and of the schedules had "Stop" already.

## G-121 — The question at the top and the actions at the bottom of the task dialog

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: The form of the open question is above the title field, not in Activity. "Save", "Delete", "Comment", "Request changes" and "Approve" are under the reply box and do not scroll. "Save" is disabled when no field has a change. In review, only "Approve" has the accent color. The title row shows the name of the project, not its key.
- **Reason**: The question was below all the properties, so the user did not see that an agent waited. The actions went out of view in a long card. Two buttons with the accent color did not show which one is the main action.
- **Changed by**: G-136 ("Save" shows only with a change; "Delete…" is in the "…" menu).

## G-122 — Small windows, and no red tags

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: A button at the start of the code panel header hides and shows the file list (session only). When the columns do not fit, the board shows a scroll bar at the bottom, and a selection scrolls to its column. The minimum width of a column stays 250 px. A tag whose color was red is now cyan. The other tags and the agents keep their colors.
- **Reason**: Decision of the human. In a small window the file list used all the code panel, and nothing showed that the board had more columns. A red tag looked like P0.
- **Changed by**: G-134 (the minimum width of a column is 235 px).

## G-123 — Tab "Costs"

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: The tab "Costs" is beside "Schedules". It shows the total, one bar for each day (each month for "All"), and lists by source, agent, plan and card. The range is 30 days at the start. A card shows its cost in line 1 only when a cost is known.
- **Reason**: The human selected a page of its own (2026-12-22). A card with "not reported" on each line has no use.

## G-124 — Page "Budget" in the project settings

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: The budgets (P-55) and the time limit of an agent (P-57) are on their own page, after Workflow. The user types each value, with cents.
- **Reason**: Decision of the human (2026-12-22). The fields were at the end of the long Workflow page, and buttons with steps of one dollar did not permit cents.

## G-125 — Review fixes in the GUI

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**:
  - Only `http`, `https` and `mailto` links open in the Markdown texts, because an agent writes the text. A link to a local file or to an app stays text.
  - The confirmation of a column menu (G-58) acts on the cards that were there when the menu opened. The count of "Delete all archived cards" ignores the search box, as the action does. The count of the header includes all the archived cards of the view.
  - The merge dialog reads git on a background thread. The result of an old open of the dialog does not go in a new form: a failed check of the old open shows a toast.
  - "Move project up" and "Move project down" stay in the sidebar section of the project (G-93).
  - The page of the agents shows the ranges of the usage when the longest range has usage.
  - "Delete project" stays open when the write fails. A rule of the workflow does not change when the count of its cards gives an error. An Undo of many cards continues when one card fails. The move of a view reloads the board.
  - A terminal that ended drops its PTY at once. The PTY sends SIGHUP to its process ID at its end, and the system can give the ID to a different process. The conversation of the agent ends also when the terminal ended before its close.
- **Reason**: Review of the code before the commit of 0.3.0 (2026-12-22).

## G-126 — Targets of `--open` for the screenshots of a team

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**:
  - `--open` has three new targets for the screenshots of the docs: `agents` opens the view Agents, `plan-page` opens the page of the first plan that is `ready` of the first project, and `plan-progress` opens the progress of the first plan `approved` that is not finished.
  - The screenshot of the view Agents waits 1300 ms, the other screenshots 800 ms. The loop that reads the output of the agents waits 1 s before its first read.
  - `start_agent_output` starts also in a screenshot, before the guard that starts the dispatcher. It reads files only. It starts no agent.
  - `scripts/docs-team-seed.py` makes the data of a team in the project `checkout` for `scripts/docs-shots.sh`.
- **Reason**: The README shows the flows of a team of agents: the plan, the workflow, the review, the costs and the schedules. The screenshots need a board with many agents at work.

## G-127 — Tray icon, notifications and sounds on Windows

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: On Windows, Kartaro has a tray icon with the same dot, menu and commands as on Linux (G-101). `platform/tray.rs` has the common part. `platform/windows/tray_icon.rs` draws the icon with `Shell_NotifyIconW`, on its own thread. The same icon posts the notifications, without a sound. `PlaySoundW` plays the system sounds. The close button still quits the app.
- **Reason**: The human asked for it (2026-12-22). A notification of the tray icon needs no installer and no app ID. The Windows API needs no new crate: `windows-sys` is in Kartaro already.
- **Consequence**: After a click on a notification, Windows does not let Kartaro become the active app. The board opens in front of the other windows, but it does not have the keyboard until a click. Tested on a Windows 11 virtual machine (2026-12-22): the icon, the dot, the menu, the notifications and the three sounds.

## G-128 — Page Log of Settings

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: Settings has the page "Log" after "Storage". It shows the last 1,000 lines of the service log (A-29) with a filter by level and by text. It opens with the level "Info". The recorded level is on the same page.
- **Reason**: The human asked to see the log in Settings, with levels to find a line (2026-12-22).
- **Consequence**: The filter reads the full files, at most about 10 MB, on a background thread, and only when the file changed.

## G-129 — Text colors with enough contrast

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: `theme::text_color(base, cx)` gives the text color for a base color from the table `TEXT_COLORS`, one for each theme. Tags, count pills, status pills, agent marks, question headers, priorities and error texts use it. Icons, bars and tints keep the base color. A card that waits has the background of the column, a dashed border and a gray title, not an opacity of 55 %.
- **Reason**: In the light theme, the tags had a contrast of 2.0:1 to 3.6:1 and a blocked card 2.2:1. The minimum of WCAG AA for small text is 4.5:1.
- **Consequence**: A new base color for a text needs a line in the table. A test checks each pair.

## G-130 — Agent marks with two letters

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: `theme::agent_mark(name)` gives the letters and the color (`CC`, `CX`, `GE`, `OC`, `PI`, `AG`, `CU`). `claude` and `claude-code` have the same mark. Another agent has its first two letters and a color from its name. The mark is a rounded rectangle; the human has a round gray mark. A card shows only the mark, with the name in the tooltip; the other views show the name in gray.
- **Reason**: Decision of the human (2026-12-23). The hash gave near colors to different agents and different colors to the same CLI, and `codex` and `claude` had the same letter. The mark alone leaves space for the tags.
- **Consequence**: Only the look changes. The stored names and the groups of "Costs" stay.

## G-131 — One role for each color

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: The accent color shows the selection, the focus, the unread dot, links and the main button. `status_color(Review)` is cyan. The icon of an active run and the counts of the agents at work have the color of Doing. The human has a gray mark.
- **Reason**: The accent color had six meanings: Review, human, selection, unread, running and main button.
- **Consequence**: A new element that is not for the interaction does not use the accent color.

## G-132 — Palette with groups, scroll and cards

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: The palette shows all the commands in a list that scrolls, with the groups: selected card, "Go to", "Create", "Project" and "App". From 2 characters it also shows up to 8 cards of all the projects. The search runs when the text changes, not in the render.
- **Reason**: The list stopped at 14 commands and did not say so. The field said "search" but did not find a card.
- **Consequence**: `Service::list_tasks` finds the cards, with the search syntax.

## G-133 — Small layout fixes

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: A card shows two tags, or one when it has code, steps or subtasks, then `+N`. A card in Doing with no report says "No progress reported yet". Titles show without the backticks of Markdown; the field keeps them. The orange bar of a question is inside the card. The rows of Agents have columns with a fixed width. Settings has the titles "App" and "Project: <name>". The chart of Costs has lines for the highest cost and its half.
- **Reason**: The design review of 2026-12-23 found tags cut in the middle of a word, an empty line, columns that were not in line and a chart with no scale.
- **Consequence**: None for the data.

## G-134 — Backlog as a strip

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: The header of Backlog has a "Collapse column" button, as Done and Archived. `[gui] backlog_collapsed` keeps the choice for all the boards; the default is open. The cursor keys open the column only for the session. The minimum width of a column is 235 px, not 250 px.
- **Reason**: Decision of the human (2026-12-23). In the default window (1400 px) the Review column was cut. With Backlog as a strip, all the columns fit.
- **Consequence**: One function, `is_collapsed`, decides for the three columns.

## G-135 — View "To review"

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: `Scope::Review` shows the cards in Review of all the projects, the oldest first, with the size of the code, the check, "Request changes" and "Approve" in each row. `r` opens the view. `Shift+A` approves and `Shift+R` requests changes, there, on a board and in the task dialog. They change only a card in Review.
- **Reason**: Decision of the human (2026-12-23): an own item, so "Waiting for me" stays a feed of questions (G-64). The review is the main work of the human, and there was no list of it for all the projects.
- **Consequence**: The reload puts the cards in the Review column, so the cursor, the selection and the filter need no new code.
- **Changed by**: G-159 (the view is of the open project, or of all projects).

## G-136 — Task dialog for reviews

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: With the right panel open, the task side starts at 35 % of the dialog (at least 360 px). In Review, one line shows the main properties, with "Show properties". Below 1200 px the dialog has the tabs "Task" and "Code". The first row of the code header wraps. "Save" shows only with a change, next to "Unsaved changes". "Delete…" is in the "…" menu, and the bottom of the dialog asks for the confirmation.
- **Reason**: Decision of the human (2026-12-23) for "Save" and "Delete". The diff had less than half of the dialog and was not readable at 1000 px, and "Delete" was next to "Save".
- **Consequence**: The right click menu of a card has no "Delete…".

## G-137 — Code font size setting

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: Settings -> Appearance has a "Code font size" field. The value is `[gui] code_font_size`, from 10 to 20 px, default 13; a value outside the range shows an error toast and Kartaro saves nothing. The value sets the `mono_font_size` of the theme, multiplied by the zoom, so the code review diff and the other code and mono texts change at once. The normal UI text and the terminals do not change (they keep `terminal_font_size`).
- **Reason**: Decision of the human (2026-12-23): the code review diff was too large, and there was no way to change its size.
- **Consequence**: Kartaro uses the existing `mono_font_size` of gpui-component. No change to gpui-component.

## G-138 — Mark for the approval of the reviewer

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: A card in `review` that its reviewer agent approved shows a green `BadgeCheck` icon on a tint of green in the third line, always visible. The tint and the larger size make it different from the `CircleCheck` of the check of the code next to it. The tooltip is `Approved by the reviewer <agent>`. `Service::agent_approvals` gives the task IDs and the agent names in one query. An approval counts when the verdict `approve` is on the latest review run of the card, the run belongs to the present stay in `review` (`runs.entry` is the last change of the status), and no code round came after the run started. The state of the run does not matter (P-51). The icon is in the `ExtraIcons` of `theme.rs`: the default bundle of `gpui-kit-assets` does not have it.
- **Reason**: Task kartaro#37. The human had to open each card in Review to see the verdict of the reviewer agent. The review of the task asked for the tint: two equal green icons were not readable apart.
- **Consequence**: The mark is information only: the human still approves and merges. `CircleCheck` stays the mark of the passed check of the code, and the simple check stays the Approve button.

## G-139 — Modifiers of Enter, F1 to F4 and Ctrl+/ in a terminal

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: Shift+Enter, Ctrl+Enter and Ctrl+Shift+Enter send `\n` (Ctrl+J) to the program of a terminal. Enter alone keeps `\r`, and Alt+Enter (also with Shift or Ctrl) keeps `ESC CR`. F1 to F4 with Shift, Alt or Ctrl send the xterm form `ESC [ 1 ; <param> P` to `S`; F1 to F4 alone keep `ESC O P` to `S` in both cursor modes. Ctrl+/ sends `0x1f` (undo in the shells and in Claude Code).
- **Reason**: Task kartaro#23. `key_bytes` dropped the modifiers of these keys: Shift+Enter sent `\r`, the same byte as Enter, so the agent CLI sent the message instead of a new line. A test in a PTY on 2026-12-23 showed that `\n` breaks the line in Claude Code, Codex, OpenCode, Pi and Antigravity CLI, and that bash, zsh and fish run the command, as with Enter.
- **Consequence**: Rejected `ESC CR` for Shift+Enter: ESC leaves the insert mode of vim. Rejected the kitty keyboard protocol: a larger change to all the keys, which this bug does not need.

## G-140 — Close the terminals of finished runs

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: The board closes the terminal of a workflow run when the run is `done` for 30 s, the terminal is idle or exited, no view shows it, and its task does not wait for an answer. The bell does not keep the terminal open. The terminals of failed and cancelled runs, of "Run agent", of plans and of the user stay open. `[gui] close_finished_terminals` (Settings → Terminals, on by default) turns it off.
- **Reason**: Decision of the human (2026-12-23). A run that is done gives its slot back, but its CLI stayed open. Each new card opened one more terminal, and the slots did not limit them. Some CLIs ring the bell at each end of a turn, so the bell is not a sign of open work. The 30 s let the agent write its last message after it moves the card.
- **Consequence**: The text of the terminal, and a text that the human did not send, are lost. The conversation stays saved, so "Changes" can continue it (P-61). To talk with the author in review, keep its terminal on the screen or turn the switch off.

## G-141 — Start from a repository

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: The empty board has two steps: connect the installed agent CLIs in place, then "Open a repository…". The folder gives the name and the key of the new project, also in "Choose folder…" of the New project dialog. This changes the steps of G-45.
- **Reason**: Request of the human (2026-12-23). The step "Link a repository" was only a text that sent the user to Settings.
- **Consequence**: "Connect" is the first step, because the empty board goes away with the first project.

## G-142 — A write also changes the linked cards

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: The short path of G-66 also loads the tasks that wait on a task of the events, and its parent (`Service::linked_tasks`). A deleted task and a task with a new parent read the full board. This changes G-66.
- **Reason**: These cards have no event of their own. After a move from `review` to `done`, the cards that waited on the task stayed dim until the next full read.
- **Consequence**: The database does not have the old links of a deleted task or the old parent. The full read is the simple solution for these rare changes.

## G-143 — "Plan with agent…" beside "New card"

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: "New card" in the header is a split button. The button opens the New card dialog, as before. The arrow opens a menu with "Plan with agent…", which opens the goal dialog of the plan.
- **Reason**: Request of the human (2026-12-23). On a board with cards, the action was only in the menu of the project, in the palette and in the tab "Plans".
- **Consequence**: The "+" of a column has no arrow, because a plan has no target column.

## G-144 — The mark "Next" on the next card of the board

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: The board shows a `Next` pill after the reference of the card that the workflow of the project starts next (`dispatch::next_card`, P-70), in the color of the agent work (G-131). Its tooltip is `Next card for the agents`, with the reason when the card waits. A project has one next card at most, and no next card when its workflow rules are off. The pill follows the workflow, not the filter. The card height does not change. `Worker::step` in `crates/gui/src/app/workflow.rs` computes the task IDs in the background and keeps them in `KartaroApp` (G-67). The clock mark does not change.
- **Reason**: Task kartaro#29. The human wants to see which card the agents get next. A waiting card showed only a clock and the reason in its tooltip.
- **Consequence**: The pill is the first candidate that can start now, else the first candidate with no obstacle of its own. The obstacles of the card itself skip it; the limits of the project and of the day keep it, with the reason in the tooltip. `next_task` of the MCP does not change. The section "Queue" of the view "Agents" shows the cards with a reason in the start order, project after project, and the next card has the label `next` (kartaro#30). The next card is not always the first row.

## G-145 — "Send to author" and "Send to reviewer" in the card menu

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: The card menu (right click and "…" of the task dialog, G-63) has "Send to reviewer" or "Send to author" before "Run agent". `Service::send_rule` selects the label and `Service::send_to_agent` puts the run in the queue (P-71). The item does not show when the card has no send. It is disabled while a run of the card is active. There is no confirmation and no toast on success.
- **Reason**: Task kartaro#33. The human starts the agent of the workflow again, after an error or for a new review, without a move of the card. The run mark of the card shows the queue and the start.
- **Consequence**: The names "author" and "reviewer" are the names of the diagram in Settings → Workflow. There is no key, no palette item and no action for many cards.

## G-146 — The same title is not output of a terminal

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: When a program sets the same title again and the screen does not change, the terminal does not count it as output.
- **Reason**: Report of the human (2026-12-23). An idle Command Code sets its title each 5 s. "Idle after" is also 5 s by default, so its terminal always showed as working, and the board did not close it after the run (G-140).
- **Consequence**: The first title after a change of the screen still counts, so the terminal becomes idle some seconds later.

## G-147 — "Revert…" in the task dialog

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: A card in `done` that can be reverted (P-77) has "Revert…" in the footer of the task dialog. It opens a small dialog with the preview, the commit message and an optional reason. There is no shortcut, palette command, button on the board card or batch revert.
- **Reason**: Task kartaro#20. A revert changes code, so it starts only from the open card and shows its effect first.
- **Consequence**: The revert runs in the background and saves when the dialog is closed. A drag out of Done, "Move to…" and `cmd-z` still change only the status.

## G-148 — The number of a plan

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: The tab "Plans", the progress page and the page of a draft show `#<id>` before the goal. The number is `plans.id`. There is no new counter.
- **Reason**: Task kartaro#40. The agents and the prompts say "plan 14", so the human must see the same number.
- **Consequence**: The number is unique across all the projects. Thus the numbers of one project can have gaps.

## G-149 — The approval of the reviewer in "To review"

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: A row of "To review" (G-135) shows the seal of the board card (G-138) and "Approved by <agent>" before the size of the code, when the reviewer agent approved the card. Without an approval it shows nothing more.
- **Reason**: Request of the human (2026-12-23). The human wants to see the approval in the list.
- **Consequence**: The rule of the approval stays in `Service::agent_approvals`. There are no other review states, and no filter or order by approval.

## G-150 — The archive of a plan in the tab "Plans"

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: The row and the progress page of an approved plan have "Archive" (P-82). It always opens a dialog with the counts of the cards and a warning when cards are open. "Unarchive" acts at once. The archived plans are in a last section "Archived", closed at the start. They do not count in the number of the tab.
- **Reason**: Task kartaro#42. The archive moves cards and Kartaro cannot bring back their statuses, so the human must see the effect first.
- **Consequence**: There is no shortcut, palette command, Undo or archive of many plans. The state of the section is not saved.

## G-151 — The search of the plans

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: The list of the tab "Plans" has the field "Search plans…". The rule is `PlanProgress::matches`. It searches the plans of the open project, also the archived ones. Discarded plans and approved plans with no card stay hidden.
- **Reason**: Request of the human (2026-12-23). The human wants to find old plans.
- **Consequence**: There is no search in all the projects, no filter syntax and no shortcut.

## G-152 — The choice of the autonomy

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: "New project" has three cards for the autonomy (P-84). None is selected, and the project needs one. "Automatic" shows its risks and a checkbox for "Skip permissions", off at the start. The page Workflow has the same cards in place of "Use recommended setup". An automatic project gives no notification for a card in Review, only for a card that stops.
- **Reason**: Decision of the human (2026-12-23). The agents cost money and can merge code, so the choice must be clear. "Skip permissions" applies to all the projects, so it needs its own click.
- **Consequence**: Each new project in the GUI needs one more click.

## G-153 — The menu "Waits for" of a plan

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: The footer of a draft and the top row of the progress page have the same menu with the open plans of the project (P-85). Each click saves at once. A finished plan shows only when it is selected.
- **Reason**: The human wants to select the plans before and after the approval (2026-12-23).
- **Consequence**: The menu closes after each click. A selection that makes a cycle shows an error and changes nothing.

## G-154 — The selection of the notifications

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: The page Notifications selects the statuses (`notify_statuses`) and the kinds of the notifications. `waiting_statuses` is only for the Dock badge, the menu bar and the tray icon. New kinds: plan complete, agents with no work, schedule finished, planning failed, budget of the day, usage limit and cards in conflict. All the kinds are on at the start. The file saves the kinds that are off.
- **Reason**: Request of the human (2026-12-23). The human wants to select the notifications and to follow the work without the board.
- **Consequence**: An old `config.toml` copies `waiting_statuses` one time. "Plan complete" also shows when the human moves the last card, because it is a milestone. "Agents have no work" waits 30 s, because the dispatcher needs time between two cards. An automatic project makes no sound for a card in Review, also when the notifications are off.

## G-155 — The guide "Getting started"

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: A page in place of the board takes a new user through three steps: connect an agent, create a project and make the first plan. It opens by itself only with no project. It stays until "Skip the guide" or "Finish", and the palette and the help open it again. This changes the steps of G-45 and G-141.
- **Reason**: Request of the human (2026-12-23). The empty board went away with the first project, before the first plan.
- **Consequence**: The guide ends when the cards of a plan exist. It does not test the sign-in of the agent, because a test uses tokens. `[gui] guide_open` saves the choice.
- **Changed by**: G-159 (the guide opens at each start with no project).

## G-156 — "Run agent" shows the connected agents

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: In Settings → Agents → "Run agent", only the connected agents and the custom agent have a check at the start. The choice of the user is stronger: `hidden_agents` and `shown_agents` save it. A saved default agent stays. This changes the default of G-104.
- **Reason**: Request of the human (2026-12-23). An agent that is not connected has no tools of the board.
- **Consequence**: An installed agent that is not connected goes away from the menus until "Connect" or a check. A workflow rule that uses it continues to use it.

## G-157 — "Plan with agent" is the button of the header

- **Date**: 2026-12-24 · **Status**: Accepted
- **Decision**: The split button of the header opens the goal dialog of the plan. Its arrow opens a menu with "New card". This changes the order of G-143.
- **Reason**: Request of the human (2026-12-24).
- **Consequence**: A new card from the header needs two clicks. `n` and the "+" of a column still open the New card dialog directly.

## G-158 — More than one board window in one process

- **Date**: 2026-12-24 · **Status**: Accepted
- **Decision**: "Open in new window" in the project menu and "New window" in the palette open an extra board window. It has its own view, filter, dialogs, Undo and database connection. The main window owns the work of the process: the dispatcher, the terminals, the pages of the plans, the socket, the tray icon, the notifications and the sounds. An action of an extra window that needs a terminal or the page of a plan runs in the main window, and that window comes to the front. A conversation (ACP) shows in each window. A change of `config.toml` goes to all the windows.
- **Reason**: The human wants to see two projects at the same time. Two processes on one board (G-77) use the same socket and the same `config.toml`, and can send each notification two times. One database for each project (against A-02) removes the views of all projects.
- **Consequence**: G-65 and G-77 do not change: a second `kartaro` shows the main window. On Linux and Windows, the close button of the main window makes the newest extra window the main one, because the human does not want all the windows to close. The terminals, the state of the notifications and the floating window go to it, and the loops of the process look for the main window at each step. The app quits with the last window. A window that runs a merge or a revert does not close, because it saves the result of the git command. An extra window does not open again at the next start. Code: `crates/gui/src/app/windows.rs`.

## G-159 — The window shows one project

- **Date**: 2026-12-24 · **Status**: Accepted (changes G-04, G-39, G-44, G-64, G-85, G-87, G-93, G-102, G-110, G-135 and G-155)
- **Decision**: The top of the sidebar is a project switcher, and the rest of the sidebar is of that project: Board, Plans, Schedules, Costs, "Waiting for me", "To review", "My tasks", "Agents", the saved filters and the terminals. "All projects" is an item of the switcher and shows the same views for all the projects. The app opens the board of the last project. A change of project always opens the board. The count of the switcher has only what stops an agent in the other projects. The cards in Review show only in the rows of the switcher. `p` opens the switcher and `ctrl-1` to `ctrl-9` (`cmd` on macOS) open a project. "Project settings" is separate from Settings.
- **Reason**: Request of the human (2026-12-24). The old sidebar had the views of all projects, the projects and the terminals at the same level, so all the projects looked open at the same time.
- **Consequence**: The tray icon, the menu bar, the Dock badge and the notifications continue to show all the projects. A card of another project opens in its dialog, and the project does not change. A terminal of another project changes the project. `[gui] last_view` has only `project:<key>`, and `[gui.activity_seen]` has the read time of each project. The digest "While you were away" is in "Waiting for me" of "All projects". On Linux and Windows, `ctrl-1` to `ctrl-9` go to the shell in a terminal. The switcher is a panel, not a `Popover`, because it must stay open with a menu or a drag.
- **Changed by**: G-195 (a project opens with its last page).

## G-160 — The page "Conversations"

- **Date**: 2026-12-24 · **Status**: Accepted (changes G-159)
- **Decision**: The sidebar of a project has the page "Conversations" below "Plans" (P-89). The list is on the left, and the conversation or a new one is on the right. These conversations are not in TERMINALS. The count is the number of conversations whose agent runs.
- **Changed by**: G-175 (a dot for unread answers replaces the count).
- **Reason**: Decision of the human (2026-12-24). The conversations stay after their end, and TERMINALS has only what is open.
- **Consequence**: "Open" in "Waiting for me", "Agents" and the palette goes to this page. The page uses the same view as the conversation of a card.

## G-161 — One line for the work of the agent

- **Date**: 2026-12-24 · **Status**: Accepted (changes the view of P-80)
- **Decision**: In a conversation, the tools, the changed files and the thoughts between two messages show as one line with a count for each kind of work. A click opens the details. Settings → Appearance has "Summary" (the default), "Summary and file changes" and "All details", for all the conversations. The request for a permission does not change.
- **Reason**: Decision of the human (2026-12-24). People who are not technical also use the conversations. An agent made 3 to 11 tool calls between two messages, and they took more space than the text.
- **Consequence**: The file of events does not change, so old conversations have the line too. The text uses the `kind` of ACP. A tool that failed shows only in the details, because the agent usually tries again.

## G-162 — Each delete asks in a dialog

- **Date**: 2026-12-24 · **Status**: Accepted (changes G-14 and the second click of P-53)
- **Decision**: Each control that deletes saved data opens a question with "Cancel" and "Delete", "Remove", "Discard" or "Restore". The question tells what goes away. It opens over the open dialog, and that dialog keeps its fields.
- **Reason**: Decision of the human (2026-12-24). Some controls deleted with one click, for example an attachment, a note, a saved filter or a prompt. Other controls used a second click on the same button.
- **Consequence**: `ask_delete` in `crates/gui/src/app/dialogs.rs` is the only question for a delete. The delete of a project still asks for its key (G-93), and "Archive" of a plan or a column keeps its own dialog. A control that Undo reverts ("Remove tag"), or that changes only a field that is not saved, does not ask. `Enter` deletes nothing.

## G-163 — The page Git server

- **Date**: 2026-12-24 · **Status**: Accepted
- **Decision**: The project settings have a page for the server, the test of the connection and the merge options.
- **Reason**: P-90 to P-93 need settings for each project.
- **Consequence**: The page shows the options of a request only when the project uses requests.

## G-164 — The dialog of a pull request

- **Date**: 2026-12-24 · **Status**: Accepted
- **Decision**: "Approve" opens a dialog with the title and the text before the push. The card has a mark with the number and the state.
- **Reason**: People out of the board see the text, so the human reads it first.
- **Consequence**: The dialog is different from the merge dialog, which stays for the local merge.

## G-165 — The dialog Import issues

- **Date**: 2026-12-24 · **Status**: Accepted
- **Decision**: A list with filters and pages. An issue with a card shows the card and cannot be selected. A project with no known git server does not show "Import issues…".
- **Reason**: A large project has too many issues to import all. The integration is optional (request of the human).
- **Consequence**: The dialog reads the server only when it is open.

## G-166 — "Revert plan…" on the page of a plan

- **Date**: 2026-12-24 · **Status**: Accepted
- **Decision**: The page of a plan that can revert (P-94) has "Revert plan…" in the top row. It opens the dialog of G-147 with the data of the plan. There is no shortcut, palette command or button in the list. The target `plan-revert` of `--open` shows the dialog in a screenshot.
- **Reason**: The same as G-147: a revert changes code, so it starts only from the open plan and shows its effect first.
- **Consequence**: The card dialog of such a plan still has no "Revert…".

## G-167 — The field "Reserve agent"

- **Date**: 2026-12-24 · **Status**: Accepted
- **Decision**: The group "Limits" of the page Workflow has the agent fields "Reserve agent" (P-95). The empty value is "None: wait for the reset". The notification of a usage limit has the title "An agent is at its usage limit".
- **Reason**: The option is for all the stages, so it is not in the options of one stage. The old title said that the agent waits, and now another agent can continue.
- **Consequence**: The work log of the card tells which agent continues.

## G-168 — The dialogs do not lose a text

- **Date**: 2026-12-24 · **Status**: Accepted
- **Decision**: `Enter` in a one-line field does not close a dialog. The fields with an action for `Enter` run it, and the action closes the dialog. The questions before the stop of a terminal and before the quit open over the open dialog, as the question before a delete (G-162). A line note with a text stays when the user selects other lines, and the code panel shows no other part until the user adds or cancels it. A text in the field of a new step is an unsaved change. The cursor of the board stays on its card when the card moves in its column.
- **Reason**: In each case a text went away with no question, or a key changed another card.
- **Consequence**: `Enter` in the title of an open card saves and the dialog stays open.

## G-169 — A late answer tells the human

- **Date**: 2026-12-24 · **Status**: Accepted
- **Decision**: When the human answers the question of a card and the turn of the agent ended before, the conversation and its notification tell that the agent waits for a message. Kartaro sends no message by itself.
- **Reason**: `ask_human` can end before the answer. The card went to `doing`, but nobody told the agent.
- **Consequence**: The human sends the message that continues the work.

## G-170 — The merge, pull request and revert dialogs ask before they drop a text

- **Date**: 2026-12-24 · **Status**: Accepted
- **Decision**: These dialogs show "Discard changes?" when the user changed a text. A text from Kartaro does not count.
- **Reason**: `Esc` or a click outside dropped a long description with no question.
- **Consequence**: A change of the target branch or of an option closes with no question.

## G-171 — A window, the app and Settings ask before they drop a text

- **Date**: 2026-12-25 · **Status**: Accepted
- **Decision**: Settings shows "Discard changes?" for a text that is not saved. A board window and "Quit Kartaro" ask first when a dialog, a note or a message to an agent has a text.
- **Reason**: The text was lost with no question.
- **Consequence**: On macOS, the close button of the main window hides it, so it does not ask. The limits of the page Budget save at the close. The small windows (answer, quick add) do not ask.

## G-172 — A conversation shows its open plan

- **Date**: 2026-12-25 · **Status**: Accepted
- **Decision**: A conversation of a project has a line with the number and the state of its open plan, and "Open plan". The tab "Agent" of the plan shows the conversation. A failed plan of a conversation has no "Start over".
- **Reason**: The human goes from the discussion to the draft and back. "Start over" would lose the discussion.
- **Consequence**: The line goes away when the human approves or discards the plan.

## G-173 — "New project" offers the first commit

- **Date**: 2026-12-25 · **Status**: Accepted
- **Decision**: The dialog warns when the folder has no git or no commits, and "Initialize repository" makes the first commit (P-106). The list of files takes the place of the form, with the alerts above it. The list draws at most 200 files.
- **Reason**: Request of the human (2026-12-25). The user saw only later that there are no worktrees, diff or merge. A list in place of the form shows the alerts with no scroll of the dialog.
- **Consequence**: The dialog cannot create the project while the list shows. "Link repository folder…" in Settings does not change.

## G-174 — The project settings have a page Sandbox

- **Date**: 2026-12-25 · **Status**: Accepted
- **Decision**: The project settings have the page "Sandbox": the option, the path lists and the warnings. A run keeps whether its agent started in the sandbox, and the card dialog shows it. When the sandbox is not available, the switch can only go off.
- **Reason**: The human sets the isolation and sees what it permits. With the option on and no sandbox, no agent starts.
- **Consequence**: Migration 59 adds `runs.sandbox`. The command line can still set the option on.

## G-175 — Unread answers in place of the count of conversations

- **Date**: 2026-12-25 · **Status**: Accepted (changes G-160)
- **Decision**: The item "Conversations" of the sidebar shows no count. It shows a dot when the project has an unread conversation (P-112). A row of an unread one has a semibold title and a dot. The icon of an open and idle conversation is green, and of an ended one is faint.
- **Reason**: Request of the human (2026-12-25). The human wants to know if a message is not seen, not how many agents run. The two message icons looked almost the same.
- **Consequence**: The sidebar does not tell how many agents run.

## G-176 — A section for the pinned conversations

- **Date**: 2026-12-25 · **Status**: Accepted (changes G-160)
- **Decision**: The list of the page "Conversations" shows the section PINNED and then CONVERSATIONS. With no pin, it has no section labels. "Pin" and "Unpin" are in the right click menu of a row.
- **Reason**: Request of the human (2026-12-25). The important conversations stay at the top, independent of their age.
- **Consequence**: There is no manual order and no limit of pins (P-113).

## G-177 — A line below the field of a conversation shows the agent, the model and the cost

- **Date**: 2026-12-26 · **Status**: Accepted
- **Decision**: Each ACP conversation has a line below the field: agent, model, effort, context and cost, only when known. The model that the agent says it uses has priority over the chosen one. The cost is the last total in US dollars from the agent. Kartaro does not calculate prices.
- **Reason**: Request of the human (2026-12-26).
- **Consequence**: The data comes from the file of events. No database change. An agent with no cost has a line with no cost. The line also ends with the use of the 5 hour and week limits of the Claude plan, from the `_meta` data of its adapter. A window whose reset time passed does not show. Other agents do not send this data to Kartaro.


## G-178 — The task dialog shows the plan of a card and opens it

- **Date**: 2026-12-26 · **Status**: Accepted
- **Decision**: A card of a plan has the property "Plan": the number of the plan, the first line of its goal and the position of the card. A click opens the progress page of the plan, with one function that all the places use. A card with no plan shows nothing new.
- **Reason**: Request of the human: see the plan of a card and go to it.
- **Consequence**: The data is in `TaskDetail.plan`. No database change, and no change to MCP or the CLI.

## G-179 — The board card shows its plan and opens it

- **Date**: 2026-12-26 · **Status**: Accepted
- **Decision**: A card of a plan has a mark on its last line: the plan icon and the number of the plan. The tooltip has the goal. A click opens the progress page of the plan with the function of G-178. The mark does not shrink and stays outside the part of the line that is cut.
- **Reason**: Request of the human: see the plan of a card on the board and go to it.
- **Consequence**: `Task.plan` has the plan. It is not in the JSON of the CLI and of MCP. A card with a plan shows at most one tag.

## G-180 — The external alerts and the git servers have the page Integrations

- **Date**: 2026-12-26 · **Status**: Accepted
- **Decision**: The general settings have the page "Integrations", after Notifications. Each destination of the alerts has one row with its state, its last send and a switch. The switch of "Custom command" writes `[alerts] command_off` and keeps the command. The page also shows the login of `gh` and `glab`.
- **Reason**: Request of the human. The switch must not delete the command of the user.
- **Consequence**: The page Notifications has only a line that opens Integrations. A present command stays on.

## G-181 — The connection to Telegram is a guided form in Integrations

- **Date**: 2026-12-26 · **Status**: Accepted
- **Decision**: The row "Telegram" asks only for the token of the bot. The user sends the message of a link to the bot, and Kartaro takes the chat from it. Kartaro saves nothing before the chat comes. `config.toml` also keeps the user name of the bot, to show it.
- **Reason**: Request of the human: connect with no chat ID to find.
- **Consequence**: The shared parts of a destination (hidden field, test button, "Disconnect", events) are for Slack and ntfy too.

## G-182 — Slack connects only after a test that works

- **Date**: 2026-12-26 · **Status**: Accepted
- **Decision**: The row "Slack" has two ways, webhook (recommended) and bot. Kartaro saves a connection only after a test message goes through it, and deletes the secret of the other way only then. `config.toml` also keeps the name of the workspace of the bot, to show it. The core has the list of the scopes of the app.
- **Reason**: Request of the human.
- **Consequence**: A connection that fails changes nothing.

## G-183 — ntfy connects after a test, and only its topic can be copied

- **Date**: 2026-12-26 · **Status**: Accepted
- **Decision**: The row "ntfy" saves a connection only after a test message goes through it. After the save, "Copy the topic" puts the topic in the clipboard; the page does not print it, and no other secret can be copied. A server with `http://` gets a warning and is accepted.
- **Reason**: Request of the human (kartaro#85). The app of the phone needs the topic.
- **Consequence**: The topic can go to the clipboard at any time while ntfy is connected.

## G-184 — The first reviewer does not move on the Workflow page

- **Date**: 2026-12-26 · **Status**: Accepted
- **Decision**: The list of the reviewers changes the order of the second reviewer and the next ones only. The first reviewer does not move and you cannot remove it.
- **Reason**: Decision of the human (kartaro#90). The first reviewer is the rule "review" (P-122), with the switch of the stage.
- **Consequence**: To get another first reviewer, change its fields.

## G-185 — The timeline of a plan is a second view of its progress page

- **Date**: 2026-12-26 · **Status**: Accepted
- **Decision**: The progress page has the selector "Stages | Timeline". "Stages" is the default and Kartaro does not save the selection. The chart is a component with rows, made of `div`s, that does not know the plans. The core calculates the marks of the axis in the local time, at most 7.
- **Reason**: Decision of the human (plan of kartaro#97). The tab of all the plans uses the same component, and the GUI has no `jiff`.
- **Consequence**: See [gui/agents.md](../gui/agents.md).

## G-186 — The tab "Plans" has a chart of all the plans

- **Date**: 2026-12-26 · **Status**: Accepted
- **Decision**: The tab has the selector "List | Timeline". The chart uses the component of G-185, with one violet bar for each plan and the card rows of the chart of one plan. The core gives the plans, their order and their bars. The selection and the open plans stay only in memory. The axis also has a step of 4 days.
- **Reason**: Decision of the human (plan of kartaro#98). Violet is not the color of a phase, and the accent is only for the interaction (G-131). Without the step of 4 days, a period of two weeks had one mark.
- **Consequence**: See [gui/agents.md](../gui/agents.md).

## G-187 — The charts "Timeline" have fixed scales with a horizontal scroll

- **Date**: 2026-12-26 · **Status**: Accepted
- **Decision**: Both charts have "Fit | Hour | Day | Week" (60, 120 and 140 px for one unit). The labels are in a column that does not scroll horizontally. The scale stays only in memory, one for each chart, and not in `config.toml`.
- **Reason**: Decision of the human (plan of kartaro#99). The plans take from some minutes to many days, and with "Fit" a short plan is only a line on the chart of all the plans.
- **Consequence**: No zoom with the wheel or with gestures, no keys and no selection of a period. See [gui/agents.md](../gui/agents.md).

## G-188 — The charts "Timeline" show the newest first

- **Date**: 2026-12-26 · **Status**: Accepted
- **Decision**: The chart of one plan shows the stages from the last to the first. In each stage, and in an open plan on the chart of all the plans, the card with the latest first start is first. Cards with no start are before the cards that started. Ties and cards with no start have the reverse order of the draft. This changes the order of the cards of G-186.
- **Reason**: Decision of the human (plan of kartaro#111). The chart of all the plans already had the newest plan at the top, and the chart of one plan did the contrary.
- **Consequence**: The order of the plans, the view "Stages", the list of plans and the direction of the time axis do not change. See [gui/agents.md](../gui/agents.md).

## G-189 — The header of the board has a "Member" menu

- **Date**: 2026-12-27 · **Status**: Accepted
- **Decision**: The menu writes the filter text: one group of `member:` terms with `OR`. It has no state of its own and does not save the selection in `config.toml`. Only the board of a project with active members shows it.
- **Reason**: Decision of the human (plan of kartaro#113): select the members with the mouse. With the text as the only state, the menu, the chips and the typed terms always agree.
- **Consequence**: See [gui/layout.md](../gui/layout.md). A click on the label of a card does not filter, and the board does not group by member.

## G-190 — The task dialog has the timeline of its card

- **Date**: 2026-12-27 · **Status**: Accepted
- **Decision**: The section "Timeline" is before "Activity" and uses the chart component of G-185 as a section: the height of its rows, no vertical scroll, and a column of labels of 140 px. The first row is the card and the other rows are its phases. A card that did not start has no section.
- **Reason**: Decision of the human (plan of kartaro#114). One row for each phase makes the rounds of review visible. The task side of the split dialog can be 360 px wide.
- **Consequence**: See [gui/task-dialog.md](../gui/task-dialog.md). The small card, MCP and the CLI have no timeline.

## G-191 — The task dialog chooses the reviewers of a card

- **Date**: 2026-12-27
- **Status**: Accepted
- **Decision**: "Reviewers" is below "Agent". It is a popover with check boxes that stays open, not a menu that closes after each selection. The picker is one component (`app/reviewer_picker.rs`), so that the plan and the dialog "New card" can use it. A change saves at once, as the field "Agent". The warnings of the core are under the field and replace the warning of P-138 under "Agent".
- **Reason**: The human marks more than one reviewer, and one click for each opening is slow. The warning of the core uses the reviewers of the card and its route, so it is correct for a card with its own reviewers.
- **Consequence**: See [gui/task-dialog.md](../gui/task-dialog.md).

## G-192 — The draft of a plan chooses the reviewers of each card

- **Date**: 2026-12-27
- **Status**: Accepted
- **Decision**: The section "Reviewers" is below "Member" and uses the picker of G-191. The reading view shows the value as text, as "Member". "Apply to all cards" copies only the reviewers, to the cards that are not left out, with no question before it. The warnings come from the core (`Workflow::draft_reviewers`).
- **Reason**: The plan is the place where the human chooses who does each card, so the choice of who reviews is there too. A card that is left out is not created, thus it keeps its choice.
- **Consequence**: See [gui/agents.md](../gui/agents.md). The dialog "New card" has no selector yet.

## G-193 — "New card" chooses the reviewers

- **Date**: 2026-12-27
- **Status**: Accepted
- **Decision**: The dialog "New card" has the field "Reviewers" below "Priority", with the picker of G-191. As "Priority" and "Tags", a choice alone does not make the dialog ask before it closes.
- **Reason**: A new card starts with the correct reviewers. All the properties of the dialog behave the same way.
- **Consequence**: See [gui/task-dialog.md](../gui/task-dialog.md).

## G-194 — The prompt fields of a project show the default

- **Date**: 2026-12-27
- **Status**: Accepted
- **Decision**: On the Workflow page, a prompt field has the effective text. A default text saves as empty. "Restore default" asks only when the project has a saved text.
- **Reason**: The human can read, copy and edit the default. A placeholder does not permit that.
- **Consequence**: See [gui/agents.md](../gui/agents.md).

## G-195 — A project opens with its last page

- **Date**: 2026-12-27
- **Status**: Accepted (changes G-159)
- **Decision**: A change of project with a number key, the switcher or the palette shows the page that the project had when the human left it. The number of the open project shows its board. "All projects" always opens "Waiting for me". The memory is for each window and is not in `config.toml`.
- **Reason**: Request of the human (2026-12-27). The human changes between projects during a conversation and had to open the conversation again each time.
- **Consequence**: See [gui/layout.md](../gui/layout.md). Code: `open_project` and `remember_page` in `crates/gui/src/app/navigation.rs`.

## G-196 — Open an attachment from the task dialog

- **Date**: 2026-12-27
- **Status**: Accepted
- **Decision**: Each attachment has "Open" and "Show in folder". A click on its thumbnail also opens it. "Open" gives the file to the app of the system, and is only on the file types in `OPEN_TYPES`: images, PDF, text, documents, sound and video.
- **Reason**: Request of the human (2026-12-27): the dialog showed the attachments, but the human could not open them. An agent can attach a file of any type, so a type that can start a program (for example `.desktop`, `.command`, `.exe`) does not open with one click.
- **Consequence**: See [gui/task-dialog.md](../gui/task-dialog.md). There is no "Download": "Show in folder" gives the file, with its name in `files/`. Code: `crates/gui/src/app/detail/attachments.rs`.

## G-197 — Favorite models in the lists of the agent picker

- **Date**: 2026-12-28
- **Status**: Accepted
- **Decision**: Each row of the model list of the agent picker has a star. The favorites are for each CLI and live in `config.toml` in `[agent_defaults.<cli>]` as `favorite_models`. The favorites come first, in the order of the list of the CLI. A favorite that the CLI does not list stays hidden in the list and stays in `config.toml`. All the lists of the picker have the star: Settings, card, workflow, plan, schedules and chats.
- **Reason**: Request of the human (2026-12-28): the human uses some models more than the others.
- **Consequence**: See [gui/settings.md](../gui/settings.md). Code: `crates/gui/src/app/agent_picker.rs`, `crates/core/src/config/agents.rs`.

## G-198 — The graph view of a plan

- **Date**: 2026-12-28
- **Status**: Accepted
- **Decision**: The progress page of a plan has the selector "Stages | Timeline | Graph". The graph is a component that receives ready nodes and lines and does not know the plans. It uses `PlanGraph` for the columns, the lines and the chain of each card. Nodes have a fixed width and height and stand in columns and rows. Curved lines go behind the nodes, from the right middle of the origin to the left middle of the destination. A line is green when the origin is finished, else gray. A click opens the card. The pointer on a node highlights its complete chain before and after and makes the rest faint.
- **Reason**: Request of the human (2026-12-28): the human needs to see the dependencies of the cards of a plan.
- **Consequence**: See [gui/agents.md](../gui/agents.md). Code: `crates/gui/src/app/plan/graph.rs`, `crates/core/src/plan_graph.rs`.

## G-199 — The graph view of a draft

- **Date**: 2026-12-28
- **Status**: Accepted
- **Decision**: The page of a draft has the selector "Stages | Graph" above the stages, and the panel shows in both views. The selector and its selection are only in memory, and "Stages" is the default. The selector does not show while the agent makes the plan or when the plan failed. The graph of a draft uses `PlanGraph::from_draft` with the draft on the screen, and it shows only the cards of the draft. A card left out keeps a node, has a faint node, a title with a line through it and no lines. All lines are gray. A node shows the number of the card and "New" or "Changed", its title on one line, and its member and priority. A click selects the card and opens the "Card" tab. The arrows select a node and scroll to it. The checkbox and "Add a card" show only in "Stages". A draft with no cards shows a short text.
- **Reason**: Request of the human (2026-12-28): the human wants to see the dependencies before creating the cards, to find a wrong order in the draft.
- **Consequence**: See [gui/agents.md](../gui/agents.md). Code: `crates/gui/src/app/plan/page.rs`, `crates/gui/src/app/plan/graph.rs`, `crates/core/src/plan_graph.rs`. Target `--open plan-page-graph`.
