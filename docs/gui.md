# GUI

![Board, dark theme](images/board-dark.png)

Code:
- `crates/gui/src/lib.rs`: window start, assets, themes.
- `crates/gui/src/app.rs`: state, start, navigation and the main render.
- `crates/gui/src/app/actions.rs` (writes), `reload.rs` (watcher and reads), `undo.rs`, `prefs.rs` (changes of `config.toml`), `filter_box.rs`, `header.rs` (header, toast, celebration), `bench.rs` (G-107).
- `crates/gui/src/app/`: views. `sidebar.rs`, `projects.rs` (pins, groups, project search and delete, G-93), `board.rs` (columns and cards), `inbox.rs` (the "Waiting for me" feed), `detail.rs` (task dialog and New card dialog), `dialogs.rs` (dialog frame and the "Settings" and "New project" dialogs), `settings.rs` (the body of the Settings dialog), `palette.rs`, `answer_window.rs` (the small answer window of the menu bar item), `quick_add.rs` (the small Quick add window).
- `crates/gui/src/theme.rs`: themes, status and priority colors, extra icons. Colors: `crates/gui/themes/kartaro.json`.
- `crates/gui/src/platform/`: the code and the constants for one system (A-27). `macos/menubar.rs`: the menu bar item and the Dock badge. `tray.rs`: the content and the commands of the tray icon of Linux and Windows. `tray_icon.rs` of each of the two: the icon and its menu (G-101, G-127). `notify.rs` and `sound.rs` of each system post a notification and play a sound.
- `crates/gui/src/notify.rs`, `sound.rs`: when to send a notification or play a sound, the same on all systems.
- `crates/gui/src/terminal.rs`: the terminal view (PTY, grid drawing, keys, paste, selection, scroll). `crates/gui/src/app/terminals.rs`: the terminals in the sidebar, the main area and the dialogs (G-87).

Libraries: `gpui` 0.3.0, `gpui_platform` 0.3.0 (features `font-kit` and `runtime_shaders`), `gpui-component` 1.0.0 (inputs, buttons, menus, theme), `gpui-kit-assets` 1.0.0 (Lucide icons), `objc2-app-kit` 0.3.2 (menu bar item, Dock badge), `ksni` 0.3.9 (tray icon on Linux).

## Layout

```
┌──────────┬────────────────────────────────────────────────────┐
│ ● ● ●    │ API                   [Filter…] [+ New card] ⌘K    │
│ Kartaro  ├───────┬──────┬───────┬──────────┬──────┬──────┬────┤
│ Waiting 2│Backlog│ Todo │ Doing │ Awaiting │Review│ Done │Clos│
│ Projects │ cards │      │       │  human   │      │      │ed  │
│ + New    │       │      │       │          │      │      │    │
│ Settings │       │      │       │          │      │      │    │
└──────────┴───────┴──────┴───────┴──────────┴──────┴──────┴────┘
```

- **Title bar**: integrated (G-10). The macOS window buttons sit on the sidebar. The header row moves the window.
- **Header**: the view mark (the project mark on a project view) and name, on a project view the count of open cards in a pill, the search box (with the `/` key hint when it is empty), the bookmark menu of the saved filters, the "Group" menu, "New card", the pause button, "⌘K" as a key cap and the bell with a bubble that shows the count of unread activity (G-78). On a project view the mark is the colored square of the sidebar (G-59). On a project view the pause button sits left of "⌘K": it shows the `Pause` icon when the agents run and the `Play` icon when the project is paused, with the tooltip "Pause agents" or "Resume agents" (P-14). With the caret right after a prefix (for example `tag:` or `status:`), the search box shows up to 8 matching values under it (G-35, [search.md](search.md#autocomplete)). `↑`/`↓` move in the list, `Tab` or `Enter` complete the value and add a space, `Esc` closes the list (a second `Esc` clears the focus). With terms in the filter, a row under the header shows one chip per term with an `×` that removes the term, and a count next to the search box shows `"<filtered> of <total> cards"` (G-36). The total is the cards of the view without the filter.
- **Sidebar** (220 px): the counts are pills (G-78); the active item has an accent tint and a bar on the left. "Waiting for me" with the count of the open questions in the question color (G-64), "My tasks" with a count, one item for each saved filter with a bookmark icon and a count (G-85), the projects (not archived; square with a gradient of the project color with the icon of the project, or with the first letter of the key when it has no icon; open task count; a paused project shows a `Pause` icon in place of the icon or the letter, tooltip "Agents paused"), "New project", and "Settings" at the bottom. Under the projects, the section TERMINALS lists the open terminals and "New terminal" (G-87). A right click on a project opens a menu (G-62): "Settings…" (the settings dialog of that project, G-102), "Rename…" (a dialog with the name field), "Plan with agent…" (P-35), "Run agent" (G-91), "Icon" (Letter and the 12 icons) and "Color" (From key and the 8 colors), "Pin" or "Unpin", "Move to group" (each group, "New group…", "No group") and "Delete project…" (G-93).
- **Organize the projects** (G-93): above the projects a field "Find a project" filters the project rows by name or key (no case). With text, a section with no match hides and a collapsed group shows its matches. `Enter` opens the first match; the `×` clears the field. The projects show in sections: PINNED (only when a project is pinned), one section for each group, then PROJECTS (the projects with no group). A pinned project leaves its group while it is pinned. The header of a group has a chevron, the name and the count of its projects; a click opens or closes the group. A right click on the header opens "Rename…", "Move up", "Move down" and "Delete group" (its projects go to PROJECTS). A drop of a project on a section header puts the project in that section; a drop on a group or on PROJECTS also unpins it. A drop on a project row reorders the projects and puts the dragged project in the section of the row. In a section, the projects keep the order of the board. The pins and the groups are in `config.toml`: `[gui] pinned = ["api"]` and `[[gui.groups]]` with `name`, `projects` (keys) and `collapsed`. A group name cannot be empty and is unique (`the group name cannot be empty`, `a group with the name '<name>' exists`). A key of an archived or deleted project does not show. The sidebar list scrolls when it is longer than the window; "Settings" stays at the bottom.
- **Settings of a project** (G-102): "Settings…" in the project menu opens the dialog "Settings of <name>". It has the pages Project, Workflow, Budget, Memory and Columns of Settings, for the project of the menu. The board does not change.
- **Delete project** (G-93): "Delete project…" in the project menu or in Settings → Project opens a dialog: `Delete project <name>?`, the count of tasks (`N tasks, their comments and their files go away. This cannot be undone.`) and `Type <key> to confirm.` with a field. The "Delete project" button is enabled only when the field text is the key. The delete removes the project, its tasks and their files (`Service::delete_project` with `force`), and removes the key from the pins, the groups and the columns of `config.toml`. When the deleted project was open, the view goes to the first project.
- **Waiting for me**: a feed of the open questions of the agents in all projects (G-64). Only the cards in `awaiting_human` with a question that has no answer are in the feed. The newest question is first. Each item shows the reference, the project, the agent, the age of the question, the title of the card, the description of the card (Markdown) and the answer form, the same form as the task dialog ([Answer form](#task-dialog)). **Send answer** writes the answer and the item leaves the feed. A click on the title opens the task dialog. The search box filters the feed by the card (title, tags, status and the other card fields, not the text of the question). The feed is a centered column, at most 760 px wide (G-78). The feed has no columns, no "Group" menu and no "New card" button. When no question is open, the feed shows "All clear" and "No question waits for you." under a green check.

![Waiting for me feed](images/waiting-light.png)
- **My tasks**: tasks of all projects that match `[gui] my_tasks_query` (default: `is:human is:open`). The sidebar shows the count. An empty query hides the view: no cards and no count.
- **Agents** (G-110): the agents of all projects, see [Agents view](#agents-view-g-110). The sidebar shows the number of agents at work, and a red dot when a run failed.
- **Saved filters** (G-85): `[[gui.views]]` in `config.toml`, each with `name` and `query`. Each saved filter is a view of all projects in the sidebar, as "My tasks", with the count of its tasks and the query as tooltip. A right click on the item opens a menu: "Edit…" (a dialog with the name and the query) and "Delete". The bookmark button next to the search box opens a menu: "Save current filter…" (a dialog that asks the name; disabled when the search box is empty) and one item for each saved filter. A click on an item puts its query in the search box of the current board. The name cannot be empty and is unique (`the filter name cannot be empty`, `a filter with the name '<name>' exists`).
- The board, or the feed in "Waiting for me", is always visible. All work on an item happens in a dialog over it (see [Dialogs](#dialogs)).
- **Column header**: status icon (G-78), name, count in a pill and a "+" button. The column has a gradient of the status color at the top. "+" opens the New card dialog with the status of that column. In a project view with a WIP limit, a 3 px bar under the `doing` header shows the number of cards against the limit, and the count pill is amber when the number of cards in `doing` of the project is at or above the limit; the tooltip is `WIP limit <n>` (P-17). The color uses all cards in `doing` of the project, not only the visible cards after the filter.
- **Columns**: the 7 statuses, minimum 250 px wide. A column with no cards after the filter shows only its header (icon, name, count, `+`). The header sets the width, at least 120 px, so the name shows in full (G-34, G-79); during a drag, an empty column expands to 250 px while a card is over it. Done and Archived are collapsed to a 48 px strip in all projects and views: a status icon, the name in a vertical stack of letters and the count (the filtered count with a filter; for Archived, all archived cards of the view) in a small pill at the bottom (G-50). The strip has a soft background and a border in the status color. A click opens the column at the normal width; a click on its header closes it again. Archived shows only the last 10 cards that went into it, newest first (by `status_at`). Under its header, a search field finds older cards: the text matches the title, the ID or a tag (no case), and the column then shows all the matches. The board shortcuts (`j`, `n`, `x`…) do not work while this field has the focus. A hint under the field tells how it works: `The last 10 archived cards. Search to find older cards.` (more than 10), `Archived cards, newest first.` (10 or less) or `N of M archived cards match.` (with a search) (G-92). A right click on Done or Archived, open or collapsed, opens a menu: Done has "Archive N cards" (in a project view, all Done cards of the project, also the cards that the filter hides; in other views, the cards of the column). Archived has "Delete N cards" (the cards that the column shows) and, in a project view, "Delete all archived cards (N)" (all archived cards of the project). A confirmation dialog shows the count before the action runs (G-58, G-92). The cursor keys also open the column when the selection goes into it. The choice is only for the session and is not saved. During a drag, the strip expands to 250 px while a card is over it, and it receives the drop. The board scrolls to the side. When the columns do not fit in the window, a scroll bar stays visible at the bottom, and the board scrolls to the column of the selected card (G-122). Each column is a `uniform_list` (virtual list, row height 92 px, and 116 px in Doing). Only visible cards render. With a grouping, a column shows lanes in a virtual list of lane headers and cards: only the rows in view render (see [Swimlanes](#swimlanes)). The project board shows the visible columns in the order of `[gui.columns]` for the project (default: all 7 in the default order). A hidden column shows as a thin strip with the status icon, the count and the name in a vertical stack of letters; a click shows the column again and saves `config.toml` (G-30). A column hidden in `config.toml` stays hidden. The "My tasks" view shows all 7 columns. The "Waiting for me" feed has no columns (G-64). Hidden columns are skipped by the left/right cursor keys.
- **Card**: a raised surface with a soft shadow; the hover adds a larger shadow (G-78). Line 1 the ID (mono font), the cost of its agents when it is known (P-52; the tooltip has the time and the tokens) and the priority bars (P0 is a red square with `!`), line 2 the title, line 3 the tags (each tag has a fixed color from its name, never red, which is the color of P0, G-122), the steps count (for example `2/5` with a checklist icon, only when the task has steps), the subtasks count (for example `1/3` with a tree icon, only for a parent, P-30), the parent of a subtask (for example `api#1` with an arrow icon), the age in the current column (for example `3h`) and the owner. A click on a tag or on the priority adds `tag:<tag>` or `priority:P<n>` to the filter box, or removes the term when it is already there (G-33). An agent owner shows as a round avatar with the first letter and its name, in a fixed color from a hash of the name (G-32, G-78). The owner `human` shows the `User` icon in the accent color. The selected card has a ring and a glow. `Awaiting human` cards have an orange bar on the left and an orange tint. Cards that wait on unfinished tasks or subtasks are dimmed and show a link icon. A card with a code round whose check passed shows a check icon next to the line counts (P-29). A card in `review` shows Approve and Request changes (check and comment icons) on hover or when it is the selected card: Approve moves it to Done without opening the dialog; Request changes opens the dialog and puts the focus in the comment box (G-31). A card with an agent change, comment or work log line newer than the last time you opened it shows a small accent dot before the ID, tooltip "Changed by an agent" (G-43). A change of the user does not show the dot. Opening the task dialog clears the dot and saves `seen_at`. A card in `doing` whose lease is expired (more than 2 h without a signal from the owner agent, P-15) shows a warning-colored clock icon before the age; the tooltip is `No signal from <owner> for <age>`. A card in `doing` has one more line (G-109): a thin bar of the finished steps, the current step (`3/5 · Write tests`) and the time of work. With no steps, the text is the last line of the work log. The time starts at the start of the active run of the workflow, else when the card came into Doing; it updates each minute. This card does not show the steps count and the age in its third line. A right click on a card opens the same menu as the "…" of the task dialog: "Copy reference", "Copy as Markdown", "Open in floating window", "Run agent" and "Copy prompt for" (G-63, G-86). Nothing moves by itself.
- **Errors**: a toast at the bottom right with a warning icon in a tinted circle. It closes after 6 s (G-12). A confirmation shows the same toast with an information icon, for example "Copied" after a copy or "Moved back `api#3` to todo" after Undo (G-68).
- **Window state**: the position and size of the board window and the last view (`project:<key>`, `waiting`, `my-tasks` or `view:<name>`) are in `[gui]` in `config.toml` (G-39). The GUI writes them at quit and uses the bounds at the next start when they cross a display. The last view applies after the first frame; `--project` and `--open` win over it. The scroll of the columns is not kept.

## Themes

- Light, Dark and System (G-09). The default is System: it follows the appearance of the desktop and changes with it.
- Change it in Settings → Appearance, or with the palette commands "Theme: Light", "Theme: Dark", "Theme: System".
- The GUI saves the choice in `config.toml` (see [architecture.md](architecture.md#config-file)).
- **Zoom** (G-98): Settings → Appearance has "−", the percent and "+". `cmd-=` and `cmd--` change the zoom by 10%, and `cmd-0` or a click on the percent gives 100%. The limits are 80% and 200%. The zoom changes all the windows and the terminals at once, and the GUI saves it in `config.toml` (`[gui] zoom`). An open quick add or answer window keeps its window size until it opens again.
- `kartaro --theme <light|dark|system>` uses a theme for one run and does not save it.

![Board, light theme](images/board-light.png)

## Swimlanes

The "Group" menu of the header groups the cards of each column into lanes (G-29):

- **None** (default): no lanes.
- **Priority**: P0, P1, P2, P3, No priority.
- **Owner**: You (owner `human`), then each agent in alphabetical order, then Unassigned.
- **Tag**: each tag of the visible cards in alphabetical order, then No tag. A card with two tags shows in the two lanes.

A lane that has no card does not show. The lane header has the name and the count of the cards in the lane. A card with two tags counts in each of its lanes. Cards keep the order of the column inside a lane. Drag and drop still works in the column. The choice is not saved: the next start shows None. The grouped column is one virtual list (G-70): the lane headers and the cards are its rows, and only the rows in view render. The cursor keys scroll to the selected card in its lane.

![Swimlanes by priority](images/group-light.png)

## Dialogs

The task, "New card", "Settings" and "New project" open as modal dialogs over the board (G-13, G-14).

- Only one dialog shows at a time. A new dialog closes the open dialog first. The palette does not open while a dialog shows.
- `Esc`, the close button or a click outside closes a dialog. A closed dialog does not save its fields; click "Save" first to keep the changes. When an agent changed the same field at the same time, "Save" replaces its text with no message (P-49). When a field is edited, the dialog asks first (G-37).
- When a field differs from its loaded value, the dialog does not close at once (G-37). The task dialog fields are title, description, tags, `waits_on` and steps. Text in the reply box, in the log box or in a comment in edit also counts. The "New card" dialog shows the question only when the title or the description has text, and "New project" only when the name or the key has text. "Approve" closes the task dialog, so it asks too. A field edit is a difference from the loaded value; the immediate property changes (status, priority, owner, human only) are not fields here. When an agent changes a field that you did not edit, the open dialog shows the new value. A field with your edit keeps your text.
- The question is a "Discard changes?" layer inside the same dialog, with "Discard" and "Keep editing". "Keep editing" is the default button and `Enter` keeps editing. `Esc` closes the layer and keeps editing. "Discard" closes the dialog and drops the fields. The `Cancel` button of the "New card" dialog uses the same rule.
- With edited fields, `j`/`k` or the up/down arrows show the same layer before they show another card of the column. "Discard" shows the other card at the new selection.

### Settings

Sidebar "Settings" or the palette command "Settings" opens it (G-94). The dialog has a list of pages on the left and the page on the right. The page body scrolls. Each section of a page is a rounded group with an icon and a title (G-78). Each change saves at once in `config.toml` or in the database, except the fields with a "Save" button.

- **General**
  - **My tasks**: the query field and "Save". Kartaro saves the query in `config.toml` (`[gui] my_tasks_query`). The view "My tasks" uses this query. The query uses the [search syntax](search.md).
  - **Quick add**: the global shortcut record field (G-28, G-57). Kartaro saves the shortcut in `config.toml` (`[gui] quick_add_shortcut`). A click on the field starts the record: press a modifier and a key, for example `cmd-shift-k`, `ctrl-alt-space` or `cmd-f2`. At least one of `cmd`, `ctrl` or `alt` is necessary. The field shows the keys as key caps. `Esc` cancels the record, `Backspace` clears the shortcut and "Clear" turns it off. When macOS cannot register the shortcut (another app has it, or the key is not on the keyboard layout), an error toast shows, Kartaro does not save it and the old shortcut stays active.
  - **Data**: the data folder (`KARTARO_HOME`) with "Open in Finder" ("Open folder" on Linux), the settings file `config.toml` with "Open config.toml" (Kartaro reads it at start), and the path of the database. It also shows the path of the backups (A-22).
  - **About**: the version of Kartaro.
- **Appearance**: Light / Dark / System, and the "Celebration" switch for the confetti (default off, G-52, G-117, `[gui] celebrations`).
- **Notifications**
  - **Waiting for me**: one button for each status (G-16). The selected statuses are the statuses that wait for you. Kartaro saves the list in `config.toml` (`[gui] waiting_statuses`). The notifications, the Dock badge and the menu bar counters use this list. The view "Waiting for me" is a feed of open questions and does not use this list (G-64).
  - **Alerts**: "Notifications" turns the system notifications on or off (default on, `[gui] notifications`). "Send test" posts a test notification, also when the notifications are off, and a toast shows the result or the error (G-100). "Dock badge" turns the badge of the Dock icon on or off (default on, `[gui] dock_badge`). "Sounds" turns the system sounds on or off (default off, G-42, `[gui] sounds`).
  - **Menu bar**: "Counters" shows or hides the counters next to the icon (default on, `[gui] menubar_counters`). The icon and its menu always stay. "Format" has one button for each format of the counters (G-75): "Code and number", "Name and number" and "Numbers" (`[gui] menubar_format`). The item of the menu bar changes at once.
- **Agents**
  - **Connect** (G-40): one line for each of `claude`, `codex`, `agy`, `gemini`, `pi` (G-99), `opencode` (G-89) and `cursor-agent` (P-46): the CLI name, its path when it is on the `PATH`, and the state from its config file (`Connected`, `Not connected` or `Unknown`). The config file is under `HOME`; `CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `PI_CODING_AGENT_DIR` and `XDG_CONFIG_HOME` change the folder, as in the CLIs. OpenCode has no `mcp add` command: "Connect" adds the entry `mcp.kartaro` (`{"type": "local", "command": [<kartaro>, "mcp"], "enabled": true}`) to `~/.config/opencode/opencode.json` and keeps the other keys. For Cursor CLI, it adds `mcpServers.kartaro` to `~/.cursor/mcp.json` in the same way. A file that is not plain JSON (for example with comments) does not change, and the line shows the error. Pi needs a version with `pi mcp`. Without `HOME`, the state is `Unknown`. "Connect" runs the command of `kartaro connect`. A connected CLI shows "Reconnect", which runs the same command. When the CLI is not on the `PATH`, the button is "Copy command" and copies the command to the clipboard. The result of the command, or "Copied", shows in the line. The GUI reads the `PATH` of the login shell one time at start (A-17). After 5 s the read stops and the GUI uses its own `PATH`.
  - **Defaults** (P-44): the default agent, and one row for each visible CLI with its agent fields. The custom agent also has "Models of <name>", an optional list with commas.
  - **Agent fields** (P-44, `crates/gui/src/app/agent_picker.rs`): the CLI, "Profile", "Model" and "Effort". Settings, the workflow, the card and the plan use them. A field shows only when the CLI takes the option. An empty field shows the default. A click opens a list with a search. `Enter` takes the same name, else the first match, else the text. "Use “…”" takes a name that is not in the list. Each change saves at once. A change of the CLI empties the options.
  - **The lists** come from the CLI (`crates/core/src/models.rs`), in the background, at the first open. The refresh button reads them again. Claude Code has no command for its models, so its list is fixed. Gemini CLI has no list.
  - **Run agent** (G-86): three buttons for the terminal app (Terminal, iTerm2, Ghostty; `[gui] terminal_app`, default Terminal) and, for each CLI (Claude Code, Codex, Antigravity CLI, Gemini CLI, OpenCode, Pi, Cursor CLI and the custom agent, G-89), two command fields: "In terminal" and "Headless". An empty field shows the default (`claude {prompt}` / `claude -p {prompt}`, `codex {prompt}` / `codex exec {prompt}`, `gemini -i {prompt}` / `gemini -p {prompt}`, `opencode --prompt {prompt}` / `opencode run {prompt}`, `pi {prompt}` / `pi -p {prompt}`, `cursor-agent {prompt}` / `cursor-agent -p --trust {prompt}`, `<name> {prompt}` for the custom agent). "Save" writes `[agent_commands.<bin>]` in `config.toml`. `{prompt}` becomes the quoted prompt of the agent. The last line is "Custom agent": a name field and "Save". The name is the binary of the CLI, for example `aider`. "Save" writes `custom_agent` in `config.toml`, and the agent gets command fields and items in "Run agent". An empty name removes it. A name of a known CLI adds nothing. "Remove" in the row of the custom agent, next to "Save", removes it and its commands (G-97). Each agent has a checkbox (G-104, `hidden_agents` in `config.toml`). An agent with no check does not show in the "Run agent" menus, the palette, the `+` of the task dialog and the agent list of the workflow. When no agent has a check, the "Run agent" menus do not show. A workflow rule that uses a hidden agent continues to use it.
  - **Stop and clean up** (P-50): "Warn when quiet for" (5, 15, 30 or 60 min, or "Never", default 15 min, `quiet_minutes`, P-57), "Force stop after" (5, 10, 30 or 60 s, default 10 s, `stop_grace_s`) and "Delete stashed changes after" (1, 7 or 30 days, or "Never", default 7 days, `merge_stash_days`). `config.toml` also permits other values.
- **Prompts** (G-112): the texts that Kartaro gives to the agents. Each field shows the text in use. "Save" writes it in `[prompts]` in `config.toml`; "Restore default" or an empty field gives the text of Kartaro again. "Restore all defaults" at the top asks first, then deletes all the texts of the page, also the texts for one agent. The texts of the projects stay. A text without a necessary field, for example `{ref}`, gives an error and does not save.
  - **Cards**: "Work on a card", for "Run agent" and "Copy prompt for".
  - **Workflow**: "Author", "Changes", "Reviewer", "Start over" (the text after the prompt when an agent starts again with a new conversation) and "Continue" (the prompt for the same conversation). The text in the Workflow page of a project wins.
  - **Plans**: "Plan with agent", "Changes to a plan" and "Continue a plan".
  - **For one agent** (G-46): one field for each agent of the board (`Service::agents()`), in place of "Work on a card". "Save" writes `[agent_prompts]`.
- **Terminals**: "Font size" (10 to 20 points, default 13, `[gui] terminal_font_size`) and "Idle after" (2 to 60 seconds, default 5, `[gui] terminal_idle_s`): after this time with no output, a terminal shows as idle, not as working (G-88). "Save" applies the value to the open terminals at once. A value out of the range gives an error and does not save.
- **Storage** (P-53): "Clean up" has the age of the archived cards (30, 90 or 180 days, default 90, `cleanup_days`), the number of cards and files that go away, and the button "Clean up old content", which needs two clicks. "Space in use" shows the size of the database, the attachments, the scripts and logs of the agents, the backups and the worktrees. "Warn above" has the limit: 500 MB, 1 GB (default), 5 GB or "No limit" (`storage_limit_mb`, 0 = no limit).
- **Log** (G-128, `settings/log.rs`): the service log (A-29), the newest line first, at most 1,000 lines. "Error", "Warn", "Info" and "Debug" show this level and the more important ones; the page opens with "Info". The text box searches the card, the operation, the source and the text. A click on a line shows its full text with "Copy". "Open file" opens the file in the default app. "Record from" is `log_level`: the board uses it at once, the other processes at their next start. The page reads the file again each 2 s.
- **Sidebar**: the saved filters (G-85) and the project groups (G-93). Each line has "Move up", "Move down", "Change…" or "Rename…" and "Delete". A deleted group does not delete its projects. "New group…" adds a group. A dialog that this page opens goes back to Settings when you save.
- **Project** (when a project board shows):
  - **Look**: the Name field with "Save" (changes the name only; the key does not change), the Icon picker ("Letter" plus 12 icons; a click saves the icon in `projects.icon`, G-59) and the color swatches ("From key" plus 8 colors, G-62).
  - **Sidebar**: "Place in the sidebar": Pinned, No group or a group (G-93).
  - **Agents**: the "Pause agents" switch (P-14: `next_task` gives no task of the project), the "Agents can finish" switch, the "WIP limit for Doing" number with "Save" (0 = no limit, P-17), and the "Check command" field with the time limit in seconds and "Save" (empty command = no check, P-29).
  - **Repositories**: the linked repositories and "Link repository folder…".
  - **Archive and delete**: "Archive" (the project leaves the sidebar and the lists; the tasks stay) and "Delete project…", which opens the delete dialog of G-93 (type the key to confirm; the tasks go away too).
- **Budget** (when a project board shows, G-124, `settings/budget.rs`): the cost and the tokens of a card and of a day (P-55), and the time of an agent (P-57). Type a value, then press `Enter` or leave the field: dollars with cents (`0.25` or `0,25`), tokens (`250k`, `1.5M`) and minutes. An empty field is no limit.
- **Memory** (when a project board shows, P-43): the suggestions of the agents with "Accept", "Edit" and "Discard", and the notes of the project. See [rule 22](business-rules.md#22-memory-of-a-project).
- **Workflow** (when a project board shows, G-103, G-105): the rules that start agents when cards move ([rule 19](business-rules.md#19-workflow)). See [Workflow](#workflow).
- **Columns** (when a project board shows): one checkbox for each of the 7 statuses and up/down arrows for the visible columns. A checked column is visible; the list order is the board order. A board keeps at least one visible column: the checkbox of the last visible column is disabled. A hidden column shows as a thin strip on the board (G-30). Each change saves `[gui.columns]` in `config.toml` for the project. The full default order removes the project key.
- **Archived projects** (when a project is archived): each line shows the name and an "Unarchive" button.

![Settings](images/settings-light.png)

### New project

Sidebar "New project" or the empty state button opens it.

- **Name**: required. It shows in the sidebar.
- **Key**: the GUI makes it from the name (`key_from_name` in `crates/core/src/model.rs`): lowercase ASCII words joined with `-`, accents removed. For example "Public API Gateway" gives `public-api-gateway`. The user can change it. After a change, the key does not follow the name. When the user clears the key, it follows the name again. Task IDs use the key, for example `public-api-gateway#12`.
- **Repository folder** (optional, G-96): "Choose folder…" opens the folder dialog of the system. "Create project" creates the project and links the folder in one transaction, with the same rule as Settings → "Link repository folder…". When the link fails (for example the repository is in another project), the GUI creates no project and shows the error.
- `Enter` in a field or "Create project" creates the project, closes the dialog and shows the new board. An error (for example a key that exists) shows in the dialog.

## Tooltips

A hover over some parts of the board and the task dialog shows a short text (G-41):

- The bot icon of a comment or of a change row of an agent: `Agent: claude`. The user icon: `Human`.
- The link icon of a card that waits: `Waits on api#3, api#7`.
- The age in the column: `3h in doing`.
- A card with an expired lease: `No signal from claude for 3h`.
- The `doing` column header in a project with a WIP limit: `WIP limit 3`.
- The unread dot on a card: `Changed by an agent`.
- "+" on a column and "New card": `New card`. "⌘K": `Command palette`.
- A tag chip: `Filter by tag:api`. The priority: `Priority P1`.
- The card title: the full title, only when the line is cut.

## Mouse

The user can do all work with the mouse. The keyboard and the palette are shortcuts.

| Work | Control |
|---|---|
| Create a project | Sidebar "New project": type the name (the key comes from the name), then "Create project". |
| Link a repository | "Choose folder…" in the New project dialog, or Settings → "Link repository folder…": the folder dialog of the system. The GUI links the git remote of that folder (or `path:<folder>` when it has no remote). |
| Let agents finish tasks | Settings → "Agents can finish" switch. |
| Set the WIP limit | Settings → "WIP limit for doing" number, then "Save". 0 = no limit. |
| Change the theme | Settings → Light / Dark / System. |
| Show the views | Sidebar "Waiting for me" or "My tasks"; the palette has "Go to Waiting for me" and "Go to My tasks". |
| Change the "My tasks" query | Settings → "My tasks" query field, then "Save". |
| Set the Quick add shortcut | Settings → "Quick add" shortcut field, then "Save". |
| Add a card | "+" on a column or "New card": the New card dialog. |
| Open a task | Click the card (a plain click also clears the selection). |
| See the activity of the agents | Bell in the header, to the right of `⌘K`. |
| Select several cards | Cmd-click a card to add or remove it. Shift-click a card selects the range in the column from the cursor. Press `x` to add or remove the focused card. `Esc` or "×" in the selection bar clears the selection. |
| Batch actions | Header selection bar: "Move to", "Tag", "Priority", "Delete" (two clicks), "×" to clear. Drag a selected card to move all selected cards. |
| Move a task | Drag the card, or the Status menu in the task dialog. |
| Release a task | "Release" next to the owner in the task dialog. |
| Edit a task | Task dialog fields, then "Save". |
| Filter by tag or priority | Click a tag or the priority of a card: the filter box gets `tag:<tag>` or `priority:P<n>`, or loses the term when it is already there (G-33). |
| Approve a review task | Task dialog "Approve", or the check button on the card (hover or selected). The task goes to Done. |
| Request changes on a review task | Enter a comment in the task dialog. Select "Request changes" to save the comment and move the task to Todo. |
| Priority, human only | Priority menu and "Human only" switch. They save at once. |
| Delete a task | Task dialog "Delete", then "Click again to delete". |
| Answer a question | The form in the feed "Waiting for me", in the task dialog, or in Activity: options, "Other answer…", then "Send answer". |
| Comment | The text area at the bottom, then "Comment". |
| Close a dialog | "×" at the top, `Esc` or a click outside. |
| Close an error | "×" on the toast. |

### Selection

Cmd-click a card to add or remove it from the batch selection. Shift-click a card selects the range in that column from the cursor to the clicked card. The key `x` adds or removes the focused card. `Esc` or the "×" button of the selection bar clears the selection. A plain click clears the selection and opens the task.

![Selection bar](images/select-light.png)

A selected card has a blue border and a check mark. While there is a selection, the header shows the selection bar: "N selected", "Move to" (status menu), "Tag", "Priority" (None, P0–P3), "Delete" and "×". The search box and "New card" hide while the selection is active.

- **Move to** moves all selected cards to the end of the column of the status. A drag of a selected card moves all selected cards as one block to the drop place, in board order. The drop clears the selection.
- **Tag** opens a dialog with one tag field and "Add tag" / "Remove tag". It adds the tag to or removes the tag from all selected cards. Each card is one `Service::toggle_tag` transaction, so an edit of the tags of an agent at the same time is not lost. The input stays plain text.
- **Priority** sets the priority of all selected cards.
- **Delete** needs two clicks ("Click again to delete N"). Then it deletes the selected cards.
- Each card of a batch is one `Service::update_task` or `delete_task` call with `Actor::Human`: one transaction and one event per card (A-03). A batch action is not atomic as a whole. One `cmd-z` reverts the last batch move or field edit. It skips cards that changed since the batch.

## Empty state

With no projects, the board shows "No projects yet" and three steps (G-45): (1) "Create a project" with a button that opens the New project dialog; (2) "Link a repository" with the path `Settings → Project → "Link repository folder…"` and no button, because the step needs a project; (3) "Connect an agent" with a button that opens Settings with the "Agents" section first.

A project with no cards shows "Plan with agent…" in the Todo column (G-111).

With a filter that matches no card, the board shows "No card matches the filter" and a "Clear filter" button in the center. "Clear filter" empties the search box (G-36). The same message shows in the "Waiting for me" feed when the filter matches no item.

## Task dialog

![Task dialog](images/task-light.png)

Open it with `Enter` or a click on a card.

- Title: status pill (icon and name in the status color, G-78), ID and name of the project. The "…" button in this row has "Copy reference" (`api#12`), "Copy as Markdown" (G-38) and "Open in floating window" (G-48). The Markdown has the title as `# Title`; a line `ID · Status · Priority · Owner`; `Tags:` and `Waits on:` when they exist; `## Description` when the description is not empty; and `## Comments` with `- author · YYYY-MM-DD HH:MM UTC: text` for each comment. The export includes steps, questions, answers and the work log. Empty fields do not appear. After a copy, a toast shows "Copied". The same menu has "Run agent" (G-86) with one submenu for each agent: Claude Code, Codex, Antigravity CLI, Gemini CLI, OpenCode, Pi and the custom agent of Settings (G-89). The submenu of an agent has "In terminal", "In Kartaro" (G-87) and "Headless". The items are disabled for a human-only or finished task. A click writes a script in `runs/` of the data folder and starts the command in the linked repo folder (A-21); without a folder, the toast is `Link the repository folder first`. A terminal run opens a window of the terminal app. A Kartaro run opens a terminal with the title `<bin> <ref>` in a tab of the task dialog (G-90); it uses the "In terminal" command. From the card menu or the palette, the task dialog opens first. When the app is not installed, the toast shows the error of the launcher, for example `cannot open Ghostty: …`. A headless run has no window and continues after the GUI quits: the output goes to `runs/<id>-<time>.log`, the work log gets `run of <bin> started (headless), log: <path>`, and at the end `kartaro log` adds `run of <bin> ended (exit <code>), log: <path>`. The agent claims the task itself. "Run agent" in the right-click menu of a project in the sidebar (G-91) has the same submenu for each agent, with "In terminal" and "In Kartaro" only. The agent starts in the repo folder with no prompt: `{prompt}` and the flag in front of it go out of the command (`gemini -i {prompt}` runs `gemini`). A headless run needs a prompt, thus the project menu has no "Headless". A Kartaro run opens the terminal `<bin> <key>` in the main area. The same menu has "Copy prompt for" with one item per agent of the board (G-46): a click copies the prompt of the agent with `{ref}` replaced by the task reference and shows the toast "Prompt copied for pi".
- Title (large text) and description fields. The description has Edit and Preview, as a segmented control: Edit shows the input; Preview shows the rendered Markdown (headings, lists, inline code, code blocks with a background, links, emphasis). Code blocks have no syntax highlight. Links open in the browser: only `http`, `https` and `mailto` links open, in all the Markdown texts, because an agent can write a link to a local file or to an app. The dialog opens in Preview when the description is not empty. The inputs stay plain text. A task reference in the text (`api#12`, pattern `[a-z][a-z0-9_-]*#[0-9]+`) is a link in the style of the `Blocks` links; a click opens that task dialog. `#12` alone stays text (G-27).
- **Attachments**: under the description, the attached files, oldest first, with a 72 px thumbnail for images (or a file icon), the name, the size and the local path (tooltip with the full path) and "Delete". A paste or a drop of an image or file on the description or the comment box copies the file to `files/` and inserts `![name](path)` for an image or `[name](path)` for another file at the cursor in that field. A file larger than 10 MB shows a toast (P-19).
- **Properties**: "Agent" (P-41) shows when the project has a workflow: the agent fields (P-44), with "By the workflow" for no agent of its own. Each label has an icon (G-78). Status (menu with the status icons), Priority (menu: None, P0–P3; the value shows the priority bars), Owner with "Release", Human only (switch), Tags, Waits on (`api#3, api#7`), Steps, Parent (`api#3`; only for a task with no subtasks, P-30), Subtasks (only for a task with no parent: the finished count, one link with the status icon for each subtask, and "Add subtask", which opens the New card dialog for a subtask), Blocks (only when tasks wait on this one). The owner uses the same chip as the card (G-32). Status, priority, "Release" and "Human only" save at once. The IDs under Waits on and in Blocks are links. A click opens the dialog of that task, also when that task is not on the board.
- **Steps**: one checkbox for each step, a field and "Add" for a new step, and an "×" button to remove a step. `Enter` in the step field adds the step. The changes save with "Save"; the GUI sends the whole list.
- **Workflow** (G-103): the runs of the card, newest first, with the rule, the agent, the state, the reason and the age. "Log" opens the output of a headless run. "Stop" stops an active run. "Start now" starts a run that waits for a usage limit (P-56). "Continue" starts a failed run again in the same conversation and "Start over" with a new one (P-39). When the agent cannot continue, there is only "Try again". Under each run are its time, tokens and cost (P-40), and the total of the card when there is more than one run or a conversation of "Run agent" (P-52).
- **Conversation** (P-45): the last conversation of "Run agent", with the agent, the state and the age. While the agent runs in Kartaro, "Show terminal" goes to its terminal: a closed task dialog does not stop the agent. After the end, "Continue" opens the conversation again in a terminal tab of the dialog, and you write the next message.
- **Question** (G-121): when an agent waits for an answer, the answer form is the first thing in the dialog, above the title field. Activity shows the open question as "Answer it at the top".
- The actions are at the bottom, under the reply box, and do not scroll (G-121): "Save" and "Delete" on the left, "Comment" on the right.
- "Save" saves title, tags, waits on, parent, description and steps. It is disabled when none of these fields has a change. `Enter` in a one-line field also saves.
- "Delete" needs two clicks. Then the dialog closes. For a parent, the second click says `Click again to delete with <n> subtasks`: the subtasks go too.
- A task in `review` has "Request changes" and "Approve" after "Comment" (G-31). "Approve" is the one button with the accent color; "Save" has only a border (G-121). "Approve" moves the task to `done` and closes the dialog. "Request changes" requires a comment, or a line note of the human added since the task entered `review` (G-81). It saves the comment and moves the task to `todo` in one transaction. The move clears the owner; the agent reads the reason in `get_task`. Without a comment and a line note, the toast is `Enter a comment or add a line note, then select Request changes.` Both use `Service::update_task` with `Actor::Human`.
- **Activity**: one timeline with an avatar for each entry on a vertical line (G-78). The entries are the changes from `update_task`, the lines of the work log and the comments, in the order of the events, oldest first (G-84). The first line tells who created the task and when. Each entry has the avatar of the author and the age. The author of a comment or of a log line uses the same chip as the owner (G-32). A change line has the format `status todo→doing by claude · 2h ago`. A log line has the chip, the word "logged", the age and the text. A question has an orange avatar. The text of a note and of a question renders Markdown and task references are links (G-27). A `note` comment shows "Edit" and "Delete" on hover. "Edit" shows an input with "Save" and "Cancel". "Delete" needs two clicks ("Click again to delete"). An edited comment shows `(edited)` next to the age. Question and answer comments do not change. A log line has no edit and no delete: the log is append-only. The GUI does not write the log; agents (MCP `log`) and the CLI (`kartaro log`) write it (P-16, G-81).
- The reply box is at the bottom of the dialog. It does not scroll with the body. "Comment" adds a comment.
- With the focus on the dialog (not in a field), `j`/`k` or the up/down arrows show the next or the previous card of the same column. Click an empty part of the dialog to move the focus out of a field.

### Code panel

![Code panel](images/code-light.png)

When the task has a code round (M-21) or a terminal (G-90), the dialog is wide and the right panel shows (G-80). The button in the dialog title (`+a −r`, or `Terminal` when the task has no code) hides and shows it. The wide dialog has the full window height. Its two sides scroll alone: many comments in the activity do not make the right panel taller, and the panel keeps the dialog height. Drag the line between the two sides to change their width: the task side is 420 to 900 px wide, and the right panel is at least 360 px wide. Kartaro does not save the width.

The right panel has tabs (G-90): `Code` (when the task has a code round), then one tab for each terminal of the task (a terminal of "Run agent … In Kartaro"), with the state icon of G-88. The `+` at the end of the tab bar has one item for each agent: a click runs the agent in Kartaro for the task and selects its tab. It is disabled for a human-only or finished task. A terminal tab has a header (state, "Close") and the terminal. The terminal is the same as in the sidebar TERMINALS: closing the dialog does not stop it, and the task dialog shows it again. When the main area shows the same terminal, the main area shows `Shown in the task dialog`, because a terminal draws in one place only. The chosen tab stays when the task opens again; when its terminal is closed, the panel shows `Code`, else the first terminal, else it hides.

- Header: a button that hides or shows the file list (for the session, for more space for the diff, G-122), the round menu (`Round 2 · claude-code · 1h ago`, newest first), the source (`feat/x → main` or `3 commits`), the counts and Unified / Split. Under it, the commit chips: "All", "Since round N" when Kartaro knows the changes since the last round (P-58), and one chip for each commit (`a1b2c3d subject`). "N open notes" lists the open line notes of all the rounds; a click shows the round and the file. A new round shows when it comes. When a line note has text in edit, the round of the note stays; select the new round in the menu.
- File list: each file with its counts. A click scrolls the diff to the file. An image file shows a 72 px thumbnail with the label "image"; a click shows the image large in the place of the diff: it fits the area, with "Back to the diff", its path and `Esc` to return (G-83). A file that does not show (binary, large, lock file or past 2 MB) is dimmed with "not shown". The "Viewed" check in the file header folds the file and adds a check in the list (session only).
- Diff: syntax colors for Rust, TypeScript, TSX, JavaScript, Python, Go, TOML and Markdown.
- Line notes: only in "All". A click on the `+` of a line opens a note box with "Add note" and "Cancel". For a note on many lines, select text over the lines with the mouse, then click the `+` at the end of the selection (G-82). The lines stay selected while the note box is open. A selection of more than 50 lines gives the toast "Select at most 50 lines for one note." The note shows under the last line with `lines 10-14`; Activity shows `on <file>:10-14` and all the quoted lines. "Add note" saves the note as a comment at once (G-81). It shows under its line and in Activity, where "Edit" and "Delete" work as for other comments. A note box with text counts as an unsaved change.
- "Resolve" on a line note marks it as resolved, and "Reopen" opens it again (P-58). A resolved note is pale and shows who resolved it.
- In Activity, a line note shows `on <file>:<line> · round <n> · open` and the quoted line with a green (new side) or red (old side) bar.
- A card shows `+a −r` of the latest round.

![An image of the round, large](images/code-image-light.png)

## New card dialog

Open it with "+" on a column (that status), "New card" in the header, `n`, or the palette (status `todo`). It needs a project board.

- The same fields as the task dialog: title, description, Status, Priority, Human only, Tags, Waits on.
- The title is required. An error shows in the dialog.
- "Add subtask" in the task dialog opens it with the title "New subtask of `<id>`". The card goes to the project of the parent.
- "Create card" or `Enter` in a one-line field creates the card. The dialog closes and the board selects the new card.

## Floating window

The floating window follows one card in a window of 320×400 px that stays above the other apps (G-48). Open it with "Open in floating window" in the "…" menu of the task dialog, or with the command palette command "Open in floating window" for the selected card. It shows the title, the status, the owner, the age of the last change, and the last 20 comments and log lines in time order. The list updates with each sync of the board and after each change from the GUI. A click on the title shows the card dialog in the board. "×" or Escape closes the window. There is one window: opening another card replaces its content. The window opens at its last position, also after a restart (`[gui] floating_x`, `floating_y`). The first time it opens at the center of the display. On Wayland the desktop selects the position.

## Keyboard

| Key | Action |
|---|---|
| `h` `j` `k` `l` or arrows | Move the selection. |
| `Enter` | Open the task dialog. |
| `n` | Open the New card dialog (status `todo`). |
| `/` | Focus the search box. |
| `m` | Palette with "Move to ..." commands. |
| `i` | Show "Waiting for me". |
| `u` | Show "My tasks". |
| `a` | Show "Agents". |
| `cmd-z` | Undo the last human change of a card (move or field edit). |
| `x` | Add or remove the focused card from the batch selection. |
| `cmd-k` | Command palette. |
| `?` or `cmd-/` | Keyboard shortcuts dialog. |
| `cmd-=`, `cmd--`, `cmd-0` | Zoom in, zoom out, normal size (G-98). |
| `Esc` | Close the palette or the dialog, or clear the batch selection. |
| `cmd-q` | Quit. With running terminals, a dialog asks first (G-87). |

In the "Waiting for me" feed, the keys of the cards have no effect: the arrows, `Enter`, `m` and `x`. `n` shows the toast "select a project first" (G-64).

`?` or `cmd-/` opens the "Keyboard shortcuts" dialog. It has four sections: Board, Task dialog (`j`/`k` or the arrows show the next or the previous card), Palette (`up`/`down` and `Enter`) and General. The palette also has the item "Keyboard shortcuts". `Esc` closes the dialog.

![Keyboard shortcuts dialog](images/help-light.png)

## Command palette

Type to filter. `up`/`down` select, `Enter` runs. A click outside the palette closes it.

- Move the selected card to a status.
- Release the card (move to `todo`, clear the owner).
- Toggle human-only.
- Set or clear the priority.
- Go to a project, to "Waiting for me", to "My tasks" or to "Agents".
- Open view `<name>` and Apply filter `<name>` for each saved filter (G-85).
- Run agent: `<CLI> in terminal`, `<CLI> in Kartaro` or `<CLI> headless` for the selected card (G-86, G-87).
- New terminal, and Go to terminal `<name>` for each open terminal (G-87).
- Move project up / Move project down (the current project, in its sidebar section).
- Plan with agent in `<project>` (P-35).
- Plans of `<project>` (P-38).
- Schedules of `<project>`, and New schedule in `<project>` (P-47).
- New card.
- Undo last change.
- Toggle `agents_can_finish` of the current project.
- Pause agents in `<project>` or Resume agents in `<project>` (the current project).
- Theme: Light, Dark or System.
- Settings.

![Command palette](images/palette-light.png)

## Drag and drop

- Drag a card to another column or to a new place in the same column.
- A drop on a card puts the dragged card before it. A line above the card shows the drop place.
- A drop on the empty part of a column moves the card to that column.
- The new `position` is the middle value between the neighbours.
- Drag a project row in the sidebar to reorder the projects. A drop on a row puts the project before it. A drop below the last project moves it to the end. Archived projects do not count in the order.

## Undo

`cmd-z` or "Undo last change" in the palette reverts the last human change of a card: a move (status and position) or a field edit (title, description, tags, priority, waits on, human-only). The stack keeps all changes of the session, newest last. Each undo is a normal `Service::update_task` with `Actor::Human` and records an event.

An undo runs only when the card still has the values that the change set. If an agent moved the card or changed the same field since, the undo does nothing and shows "api#12 moved since; nothing to undo" (or "changed since"). A move undo shows "Moved back api#12 to Todo"; an edit undo shows "Restored api#12".

## Quick add

The global shortcut from `[gui] quick_add_shortcut` opens a small window in the style of the answer window (G-28). It has a title field, a project selector and an "Add" button. `Enter` or "Add" makes the card in the project and closes the window. The new card has the status `backlog`. `Esc` or a click outside of the window closes it without a card.

![Quick add window](images/quick-add-light.png)

The default project is the project of the current board. The selector shows the name of each project and changes it for this window. An error shows in the window and the window stays open. The shortcut is off by default. Settings → "Quick add" sets it. The field shows the keys as key caps (for example ⌘ ⇧ K). A click on the field starts the record: the field shows "Press the keys…" and the next key combination with cmd, ctrl or alt becomes the shortcut. `Esc` cancels the record. `Backspace` clears the shortcut. "Clear" turns it off (G-57).

## Activity

The bell in the header, to the right of `⌘K`, opens the activity panel (G-44). It shows the unread count. The items are the recent agent activity of all projects: changes from `task_changes` with `actor_kind = 'agent'` and comments with `author_kind = 'agent'`. Changes of the user do not show. The panel shows the last 100 items, newest first, for example `pi moved api#12 Todo→Doing`, `codex commented on api#7` or `pi asks you on api#9`. The age is at the right of the line and stays visible when the line is cut.

The filter has "All" (default) and "Needs action" (tasks in `awaiting_human` or `review`). A click on an item opens the task dialog of that task. A click outside the panel closes it (G-54). Opening and closing the panel (the bell, a click on an item or a click outside) mark all items as read and save the time in `[gui] activity_seen_at` in `config.toml`. `make shot ACTIVITY=1` shows the open panel.

![Activity panel](images/activity-light.png)

## Notifications

When the event feed shows a task that moved to a status in `[gui] waiting_statuses` (default: `awaiting_human`, `review`), the GUI sends a system notification. For `awaiting_human`, the title is "<id> asks you" and the text is the first open question. For `review`, the title is "<id> is ready for review" and the text is the title of the task. For each other status, the title is "<id> is <status>" and the text is the title of the task.
The GUI does not notify about changes that the user made in the same window.
Settings → Notifications → "Notifications" turns them off (`[gui] notifications`, G-94).
A click on the notification does not open the task (G-26). The binary has no app bundle; `UNUserNotificationCenter` needs a bundle identifier and aborts without one. Use the menu bar item to open a task.

A run of the workflow that fails also sends a notification, with the reason (G-103).

## Workflow

The page Workflow of the settings has these parts (G-105, `settings/workflow.rs` and `settings/workflow_flow.rs`):

- **Diagram** (G-106): the columns Todo, Doing, Review and Done. Each agent is in the column that starts it: "Author" (new card) and "Changes" (back from Review) in Todo, "Reviewer" in Review. Doing shows the number of authors that work, "Reviewer" shows its own number. The arrows are the moves of a card: an accent arrow needs no human. The way back tells who can ask for changes: you, or also the reviewer when "Review rounds" is 1 or more and "Reviewer" and "Changes" are on. A stage that is on has the accent color. A stage that is off is dashed. A click selects a stage.
- **Options of the selected stage**: the switch, the agent fields (P-44, with "Default agent"), "Opens in" (terminal or headless) and the prompt, a field with more than one line. "Changes" also has the switch "Continue the conversation" at the top (P-61, on by default). When it is on, the agent fields of "Changes" do not show, and the diagram shows "Same as Author" (P-63). When cards are ready, the switch asks before it starts agents. A headless stage shows a note about permissions with a link to the Agents page.
- **Agents by card** (P-41): the rows that select an agent and its options by tag and priority, with the number of cards in Todo. The arrows change the order. "Add" or `Enter` saves the new row.
- **Limits**: the concurrency as three cards, and the numbers with "−" and "+". Each click saves.
- A project with no linked folder shows "Link repository folder…" at the top.

The board starts the agents of the workflow while it is open (`crates/gui/src/app/workflow.rs`). The work is in a background thread with its own database connection. It looks for changes each second, and does a full step at least each 5 seconds. A terminal rule opens a terminal under TERMINALS. It does not open a dialog and does not take the focus.

A card shows a mark next to its age: an agent runs, the card waits in the queue, or the run failed. The tooltip gives the reason.

A card has a comparison icon when its branch changes the same files as another card (P-59): red for a conflict, gray for the same files. The tooltip has the cards and the files. An orange triangle in place of the run icon is a quiet agent (P-57).

## Sounds and celebration

The sounds are off by default. Settings → Notifications → "Sounds" turns them on (`[gui] sounds`, G-42). The GUI plays macOS system sounds: "Pop" when an agent moves a task to `awaiting_human`, "Glass" when an agent moves a task to `review`, and "Blow" when the lease of a task in `doing` expires. A change keeps the owner: a move with no agent owner and a move that the user makes in the GUI do not play a sound. A lease expiry plays one sound. The GUI tests the lease expiry on each poll tick, without a change of the database.

When a move of the user empties the `review` column of the board, the window shows 1.5 s of confetti. The count of the column has no filter from the search box: a card that the search box hides is still in `review` (G-69). The confetti is drawn with a GPUI `canvas`; there is no image file and no new dependency. The celebration is off by default (G-117). Settings → Appearance → "Celebration" turns it on (`[gui] celebrations`, G-42).

## Terminals

The sidebar section TERMINALS has one item for each open terminal and "New terminal" (G-87).

- "New terminal" starts the login shell of the user. The folder is the linked repo folder of the current project, else the home folder. The name is the name of the folder.
- A click on an item shows the terminal in the main area, in the place of the board. The header shows the state icon, the name, the state (see below) and "Close". A click on a project or a view shows the board again. The process continues when the terminal is not visible.
- The terminal gets all keys except the cmd shortcuts of the app. Enter, escape, tab and shift-tab go to the program (completion in the shell), not to the dialog or the focus of the window. cmd-c copies the selection and cmd-v pastes.
- When the process ends, the item shows `exited` and the terminal stays open with its text. "Close" removes it.
- Each item shows the state of its terminal (G-88). The first state that applies is used:
  1. **Exited**: a muted terminal icon and `exited`.
  2. **Waits for your answer**: the task of a "Run agent" in Kartaro is in `awaiting_human`. A bell icon in the question color that pulses. The moving icons have 8 steps, because each step draws the window again.
  3. **Needs you**: the program rang the bell (`BEL`). A bell icon in the question color. The bell pulses. Input in the terminal or a click on the item clears it.
  4. **Working**: output in the last 5 s. A green loader icon that turns.
  5. **Idle**: no output for 5 s. A muted terminal icon that does not move.
- An accent dot shows when a terminal that is not visible has new output.
- The item of a "Run agent" in Kartaro also shows the mark of its project (G-91), tooltip the project name. A free shell from "New terminal" shows no project mark.
- The item of a "Run agent" in Kartaro for a task also shows the status icon of its task. A `doing` task with an expired lease (P-15) shows a warning clock. Kartaro reads the status at each reload of the board.
- The tooltip of the item and the header of the terminal show the state, the task status and the title that the program sets (OSC 0 or 2).
- A terminal that rang the bell counts in "Waiting for me" and in the Dock badge. "Waiting for me" shows it at the top of the feed with "Open terminal". The menu bar item has `<name> · needs you`, and a click shows the terminal. A terminal whose task waits for an answer counts only one time, as the question.
- Claude Code rings the bell when it waits for you only with the setting `preferredNotifChannel` set to `terminal_bell` (`claude config set --global preferredNotifChannel terminal_bell`).
- A right click on an item has "Rename…" and "Close". "Close" on a running terminal asks first, then sends SIGHUP to the process.
- The terminal has the keyboard: the shortcuts of the board do not work in it. `cmd-c` copies the selection, `cmd-v` pastes (bracketed paste when the program asks for it). The other `cmd` shortcuts (`cmd-k`, `cmd-q`) stay with the app. Option is Meta (`option-b` sends `ESC b`).
- Mouse: drag selects, a double click selects a word, a triple click selects a line. The wheel scrolls the history (10,000 lines). A program that asks for the mouse (Claude Code in full screen, `tmux`, `htop`) gets the wheel events. Another full screen program (`less`, `vim`) gets arrow keys.
- Colors: the 16 ANSI colors come from the theme; 256 colors and true color work. The font is the mono font of the theme, 13 px.
- `cmd-q` or "Quit Kartaro" with running terminals shows "Quit Kartaro?" with the count. "Quit" stops the processes (SIGHUP) and waits for at most 1 s. The terminals do not open again after a restart.
- `--screenshot --open terminal` opens a new terminal before the capture (`make shot OPEN=terminal`).

## Linux

The GUI runs on Wayland and X11 (G-95). The differences from macOS:

- `ctrl` replaces `cmd` in the shortcuts. In a terminal, `ctrl-c`, `ctrl-k`, `ctrl-q`, `ctrl-z` and `ctrl-/` go to the shell. `ctrl-shift-c` copies and `ctrl-shift-v` pastes.
- There is no menu bar item, no Dock badge, no small answer window and no global shortcut. Settings does not show their options.
- A tray icon replaces the menu bar item (G-101). A red dot shows that something waits for you. The tooltip gives the count of each status. The menu has the terminals and the cards that wait for you (up to 20), **Show Kartaro** and **Quit Kartaro**. A click on a card opens the board on the task. KDE Plasma and most desktops show the icon. GNOME needs the extension "AppIndicator and KStatusNotifierItem Support".
- The close button quits the app, also with the tray icon. With running terminals, Kartaro asks first (G-87).
- When the desktop draws no window frame (GNOME on Wayland), the header shows the window buttons. It always has "Minimize" and "Maximize", also when the desktop setting has only "Close" (the default of GNOME, G-115). A tiling desktop that does not permit them shows only "Close".
- The notifications use `notify-send`. The sounds use `canberra-gtk-play`. Without these programs there is no notification or no sound.
- "Run agent" in a terminal window opens `$TERMINAL`, or the first known terminal app that is installed.
- GPUI 0.3 cannot save a window image on Linux, so the X server gives the pixels (T-18). `make shot` and `make docs-shots` use X11, also in a Wayland session (XWayland). The screenshot shortcut works only when the board uses X11.

## Narrow window

When the window is less than 1200 px wide at 100% zoom, the header shows less: "New card" has only its icon, the group button has a short text and the `Ctrl+K` button is hidden. The controls of the header never cover the window buttons.

## Windows

The support is experimental (A-28). The differences from macOS:

- `ctrl` replaces `cmd` in the shortcuts, as on Linux. The terminal has the same rules for `ctrl`.
- The tray icon (G-127) has a red dot when a card or a terminal waits for you. The tooltip gives the counts. A left click shows the board. A right click opens a menu with the same lines as on Linux. Windows can put a new icon behind the arrow of the task bar: drag it to the task bar to see it always.
- The tray icon posts the notifications. A click on a notification shows the board in front, but Windows does not give it the keyboard before you click it. "Do not disturb" of Windows hides them.
- The sounds are events of the sound settings of Windows: `Notification.IM` for a question, `Notification.Default` for a review, and `SystemExclamation` for a lease that expired.
- There is no global shortcut yet. Settings does not show its option.
- The close button quits the app. With running terminals, Kartaro asks first (G-87).
- Settings → Agents → **Shell** selects Git Bash or PowerShell 7 for the agents and the check commands. "New terminal" opens Windows PowerShell.
- "Run agent" in a terminal window opens Windows Terminal, or a console window without it.

## Menu bar and Dock

This section is for macOS.

Kartaro has an item in the macOS menu bar (G-15): the kanban symbol and one counter for each status of `[gui] waiting_statuses` that has cards, in board order (G-75). A status with no cards gives no counter. The tooltip of the item gives the name of each status, for example "Awaiting human: 2, Review: 5". `[gui] menubar_format` gives the text of the counters: `code` (the default) shows a code and the number, for example `A2 R5 ✓3` (`B`, `T`, `D`, `A`, `R` and `X` for Backlog, Todo, Doing, Awaiting human, Review and Archived, and `✓` for Done); `name` shows the name and the number, for example `Awaiting human 2 · Review 5 · Done 3`; `number` shows only the numbers, for example `2 · 5 · 3`. The symbol is the template PNG in `crates/gui/assets/menubar.png`, so it follows the light and dark menu bar (G-61). The total of the counters is the badge of the Dock icon. Settings → Notifications turns off the counters (`[gui] menubar_counters`; the symbol stays) and the badge (`[gui] dock_badge`) (G-94). Kartaro makes the item after the first frame of the board window. The Dock icon is the PNG in `crates/gui/assets/icon.png` (G-60): the accent square with the kanban symbol. The binary has no app bundle, so `menubar::set_app_icon` sets the icon with `NSApplication::setApplicationIconImage`.

The menu of the item shows the cards that wait for you, up to 20. Each line has the reference, the reason ("asks you", "is ready for review") and the title. A click on a card with the status `awaiting_human` opens a small window under the item (G-17). A click on a card of another status opens the "Waiting for me" view and the task dialog of that card.

- **Show Kartaro**: shows the window.
- **Quit Kartaro**: quits the app (the same as ⌘Q). With running terminals, the board window shows and asks first (G-87).

The small answer window has the reference, the project, the title and the answer form of the first open question of the card, the same form as the task dialog. **Send answer** writes the answer and closes the window. `Esc` or a click outside of the window closes it. **Open in Kartaro** closes the window and opens the "Waiting for me" view with the task dialog. The window does not need the board window: the board window can stay hidden.

The close button hides the board window. It does not quit the app and the app stays active. The item in the menu bar stays. A click on the Dock icon or on **Show Kartaro** shows the window again. When the list `waiting_statuses` is empty, or when no status of the list has cards, the item shows only the symbol. The view "Waiting for me" does not use the list (G-64).

## Orders from the CLI

The GUI binds `$KARTARO_HOME/gui.sock` at start with mode 0600 (A-16). The socket takes one text line per connection and replies one line: `open <reference>`, `focus` and `show`. A request line has a maximum of 1024 bytes. The GUI holds a lock on `$KARTARO_HOME/gui.lock` while it runs. A second `kartaro` process cannot take the lock: it sends `show` on the socket and quits, also when the first GUI does not reply in time. The first GUI does the same as for a click on the Dock icon: it comes to the front (G-65).

For `open <reference>`, the GUI shows the board window when it is hidden (G-15), opens the task dialog through `open_reference` (a task outside the board included), and brings the window to the front. An old socket file gives a failed connection: the CLI then starts the GUI.

## Sync with agents

See [architecture.md](architecture.md#change-detection). The GUI waits for a change of the database (A-24) and reloads the projects, the menu bar item, the counts, the activity, and the open task. After a write, the GUI changes only the cards of the tasks in the events of the write when the view is one project with no filter (G-66). A filter, the views "My tasks" and "Waiting for me", an event of a project, and a cursor that is too old read the full board. The result is the same. The full read costs more time.

A render runs no SQL (G-67). The reload reads the agent names for the "Copy prompt for" prompts. Settings reads its lists of projects when it opens and at each reload while it is open. The menu bar item changes only when its cards, its counters or its format change.

## Screenshots

Builds with the `screenshot` feature can save a PNG of the window. On macOS, GPUI draws the frame to an image (`Window::render_to_image`), so the screen recording permission is not necessary. On Linux, `crates/gui/src/x11_shot.rs` reads the window from the X server (T-18).

- `cmd-shift-s` saves `screenshots/kartaro-<unix time>.png` in the current directory and shows a notification.
- `kartaro --screenshot <path> [--project <key>] [--open <id>|settings|settings-agents|workflow|plan|plan-page|plan-progress|plans|costs|schedules|schedules-month|schedules-week|schedule|agents|new-project|help|quick-add|my-tasks|waiting|palette|terminal|<id>@<image path>] [--theme <theme>]` saves one PNG, then quits. It does not send `show` to an open GUI (G-74). `<id>@<path>` opens the task and shows the image `path` of its code round large. With `quick-add`, the capture takes the quick-add window.
- `make shot`, `make docs-shots`: see [development.md](development.md#screenshots).

## Start time

`kartaro --timing` prints the time from process start to the first frame.

## Merge dialog (P-34, G-108)

`crates/gui/src/app/merge.rs`. "Approve" of a card with a branch is "Approve and merge…", in the task dialog and on the card. It opens a dialog:

- The branch, the target (a menu of the local branches), and a summary: commits, files and lines, or the files with a conflict.
- The type ("Merge commit" or "Squash"), the commit message, and "Delete the branch" (on).
- "Approve without merge" only moves the card. A drag to Done does the same.
- With a conflict, the main button is "Ask the agent to fix".
- When the project has a check command (P-42), the dialog shows the seconds of the check and "Stop the check". After a failure it shows the end of the output, "Ask the agent to fix" and "Merge anyway". The merge continues when the user closes the dialog.
- The other cards that have a conflict with this branch or change the same files (P-59).
- A warning when the target is not the base of the next worktrees.

Git runs on a background thread. The base branch is in Settings of the project → Workflow → Limits, when "Worktrees" is selected.

## Agents view (G-110)

`crates/gui/src/app/agents.rs`. The view has no filter box and no columns. An empty section does not show:

| Section | Rows | Buttons |
|---|---|---|
| Needs attention | Runs that failed or wait for an answer; terminals that ask or rang the bell | "Continue", "Start over", "Try again", "Answer", "Terminal" |
| Working | Active runs (a quiet run shows `no activity for 20m`, P-57), the terminals and the headless agents of "Run agent" (G-120), and the cards in Doing of other agents ("external", at most 50) | "Stop", "Log", "Terminal" |
| Queue | The cards that the workflow does not start yet, with the reason | None |
| Recent | The last 20 ended runs | "Log" |
| Usage (P-40) | For each agent CLI: the cards, how many came back from review, the time, the tokens and the cost | "7 days", "30 days" |

A row has the card (a click opens it), the last output line, the rule, the agent and the time. A headless run reads the end of its log. A terminal reads its screen. An external agent shows the progress text of its card (G-109), or for how long it gave no signal. The view reads the output each second on a background thread, only while it is open. "Stop" sends `SIGTERM` to the agent and its children, then `SIGKILL` after `stop_grace_s` (P-50). A run shows "finishing" when its card is complete and its process still works (P-51). An external agent has no "Stop": Kartaro does not control its process.

## Plan with an agent (P-35, G-113)

`crates/gui/src/app/plan/`. "Plan with agent…" is in the menu of a project, in the palette and in the Todo column of a project with no cards. The project needs a linked folder. The dialog (`goal.rs`) asks for the goal and the agent.

The page of the plan (`page.rs`) takes the place of the board. It opens when the plan starts, from "Waiting for me", and from the terminal of the agent in the sidebar. The plan is in the count of "Waiting for me" until you create the cards or discard the plan.

- **While the agent makes the plan**: the goal and the terminal. The agent can ask you questions there.
- **Stages** (`stages.rs`): one column for each stage. A card is one stage after the last card that it waits for. The cards of a stage *can* run at the same time; the workflow of the project has the real limit. A card shows its number, title, priority, tags and number of steps. The badges are "New" and "Changed" (by the agent, in the last draft), "Edited" and "Yours" (by you). The selected card shows its neighbors with a border and "Needed first" or "Waits for it".
- **Checkbox of a card**: a card with no check is not created. A note tells which cards do not wait for it any more.
- **Panel** (`panel.rs`): "Card" shows the card as text, "Edit" opens the fields, and "…" moves or removes the card. It also has the comment for the agent and what the agent changed. "Plan" has the whole goal, the decisions for all the cards (P-37), the comment on the whole plan and the cards that the last draft removed. "Agent" has the terminal.
- **Save**: each change saves itself after 500 ms, and when the page closes or Kartaro quits. An error keeps the text on the screen.
- **Ask for changes**: sends one line to the terminal of the agent (the prompt "Changes to a plan", G-112). The agent reads your changes and comments with `get_plan`. The comment fields become empty, and the panel shows the text below "Sent to the agent" until the new draft. The button is off until you write or change something more. When the agent stopped, the button is "Ask again": Kartaro starts the agent again with the same request.
- **A new draft**: a note counts the new, changed and removed cards until "Got it". When you changed the draft after the request, your changes stay and "Use the new draft" replaces them.
- **Create**: "Create in" selects Todo or Backlog. A note shows when the workflow can start agents for the cards of stage 1.
- **Tab "Plans"** (`list.rs`, P-38): the header of a project has "Board", "Plans" and "Schedules". The list has the drafts, the plans in progress and the finished plans. The count is the number of plans that are not finished. `Esc` goes back one level.
- **Progress** (`progress.rs`, P-38): a plan with cards shows its progress, its decisions, the cards that need you and the stages with the real cards: status, agent, time in the status and why a card does not move. A click opens the card. The page opens after "Create cards" too.
- **A plan that failed** shows its reason with "Discard" and "Continue" and "Start over", or "Try again" when the agent cannot continue (P-39).

Keys: the arrows select a card, `Space` changes its checkbox, `Enter` opens the fields, `Esc` closes the fields, then the page.

## Memory of a project (P-43)

`crates/gui/src/app/memory.rs`. "Waiting for me" shows each suggestion of an agent after the questions, and the counter of the sidebar includes it. "Edit" opens the text in its row, and "Save" accepts it. An answered question in the task dialog has "Save to memory".

## Costs of a project (P-52, G-123)

`crates/gui/src/app/costs.rs`. The tab "Costs" is beside "Schedules". `Esc` goes back to the board. The palette has "Costs of `<project>`", and `--open costs` shows the tab in a screenshot.

- **Range**: "7 days", "30 days" (at the start) or "All". It changes all the page.
- **Total**: the cost, the time, the tokens and the number of conversations. There is one bar for each day, or for each month with "All". The tooltip of a bar has its cost.
- **Lists**: by source (workflow, plans, "Run agent", schedules), by agent, by plan, and the 10 cards with the highest cost. A click opens the plan or the card.
- The list of the plans and the cards in a plan show their cost too.

## Schedules of a project (P-47, G-118, G-119)

`crates/gui/src/app/schedules/` has the views: `mod.rs` (the tab, the list and the rows of the view "Agents"), `form.rs` (the dialog) and `calendar.rs` (the month and the week).

- **Tab "Schedules"**: beside "Board", "Plans" and "Costs". The count is the number of schedules that are on. A row has the time, the next start, the action, the last start, "Run now", "Edit" and a switch. "History" shows the last 10 starts, with "Open" for a card and "Log" for an agent. `Esc` goes back to the board.
- **Dialog**: the name (empty = the title of the card), the action, the time and the two options of rule 23. "One time" and the start of "Interval" have a field that opens a calendar with a time (`date_field.rs`). The `DatePicker` of the library is not used: its calendar has a fixed width, and the days go out of it when the zoom is not 100%. "One time" does not permit the days before today. "Days" has a time field. The next 3 starts show below the time. An error shows above the buttons. "Delete" asks one time more. A dialog with changes asks before it closes.
- **View "Agents"**: the agents of the schedules are in "Working", "Queue" and "Needs attention", with "Log", "Stop" and "Run again". A failed agent stays in "Needs attention" until the next start of its schedule.
- **Notification**: an agent of a schedule that fails.
- **Palette**: "Schedules of `<project>`" and "New schedule in `<project>`".
- **Calendar (G-119)**: the control "List", "Month", "Week" above the tab. The tab opens with the list, and keeps the selected view until the app closes. The arrows and "Today" change the period. The week starts on Monday.
  - A start that occurred has a filled background and the icon of its result, at the time when it occurred. A next start has only a border. The color comes from the name of the schedule.
  - The starts of one schedule in one day (month) or one hour (week) are one entry, for example `288× Logs`. The icon shows the worst result: failed, then skipped. The past shows only the last 50 starts of each schedule, and each start whose card is open. A schedule that is off has no next starts.
  - A click on an entry opens its schedule. A click on a day opens a new schedule for one time, at 09:00, or at the next hour if 09:00 is in the past. A click on an hour uses that hour. A click on the past does nothing.
  - `+N` opens the dialog with all the starts of the day, by hour.
  - The render does not calculate the entries. They change with the data, with the period and each minute.
- `--open schedules`, `schedules-month`, `schedules-week` and `schedule` show the views and the dialog in a screenshot.
