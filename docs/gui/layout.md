# GUI: Board layout

Index: [gui.md](../gui.md).

## Layout

```
┌──────────┬────────────────────────────────────────────────────┐
│ ● ● ●    │ API               [Filter…] [Plan with agent ▾] ⌘K │
│ Kartaro  ├───────┬──────┬───────┬──────────┬──────┬──────┬────┤
│ Waiting 2│Backlog│ Todo │ Doing │ Awaiting │Review│ Done │Clos│
│ Projects │ cards │      │       │  human   │      │      │ed  │
│ + New    │       │      │       │          │      │      │    │
│ Settings │       │      │       │          │      │      │    │
└──────────┴───────┴──────┴───────┴──────────┴──────┴──────┴────┘
```

- **Title bar**: integrated (G-10). The macOS window buttons sit on the sidebar. The header row moves the window.
- **Header**: the icon and the name of the view (the sidebar shows the project, G-159), the search box (with the `/` key hint when it is empty), the bookmark menu of the saved filters, the "Member" menu (G-189, only on the board of a project with active members), the "Group" menu, "Plan with agent" with an arrow that opens a menu with "New card" (G-157), the pause button, "⌘K" as a key cap and the bell with a bubble that shows the count of unread activity (G-78). In a project the pause button sits left of "⌘K": it shows the `Pause` icon when the agents run and the `Play` icon when the project is paused, with the tooltip "Pause agents" or "Resume agents" (P-14). With the caret right after a prefix (for example `tag:` or `status:`), the search box shows up to 8 matching values under it (G-35, [search.md](../search.md#autocomplete)). `↑`/`↓` move in the list, `Tab` or `Enter` complete the value and add a space, `Esc` closes the list (a second `Esc` clears the focus). With terms in the filter, a row under the header shows one chip per term with an `×` that removes the term, and a count next to the search box shows `"<filtered> of <total> cards"` (G-36). The total is the cards of the view without the filter.
- **"Member" menu** (G-189): it has the active members of the project, with a mark on the selected ones, and "All members", which clears the selection. A click selects or removes one member. The selection is the text of the search box: one group such as `member:Ana OR member:"Ana Maria"`. The other terms do not change. When you type or remove the term, the menu shows the new selection. A negated term and a term in an `OR` group with other terms are not a selection. When the text has more than one group of `member:` terms, a menu click makes them one group. The button shows "Member", the name of the member (short when it is long) or, for example, "2 members". A member with `"` in the name is not in the menu, because the search syntax cannot write it. The menu is not in "All projects", a saved filter, "Waiting for me", "To review" or a project with no active member; the typed term works there. See [search.md](../search.md).
- **Sidebar** (220 px, G-159): it shows one project. From the top:
  - The **project switcher**: the mark and the name of the project. The mark is a square with a gradient of the project color, with the icon of the project or the first letter of its key. A paused project shows a `Pause` icon. The count in the question color is the number of things that wait for you in the **other** projects: open questions, plans, notes of the memory and terminals that rang the bell.
  - "Getting started", until the user closes the guide (G-155).
  - The pages of the project: "Board" with the count of the open cards, "Plans" with the plans that are not finished, "Conversations" with a dot when an answer is not seen, and no count (G-175), "Schedules" with the schedules that are on, and "Costs".
  - "Waiting for me" with the count of what waits for you in the question color (G-64), "To review" with the cards in Review (G-135), "My tasks" and "Agents" (G-110). In a project they show only that project.
  - FILTERS: one item for each saved filter with its count (G-85).
  - TERMINALS: the open terminals of the project and "New terminal" (G-87).
  - "Project settings" (G-102) and "Settings" at the bottom.
  - The counts are pills (G-78). The active item has an accent tint and a bar on the left.
- **All projects** (G-159): the first item of the switcher. The sidebar then has "Waiting for me", "To review", "My tasks", "Agents", the filters and the terminals of all the projects, and no pages. It opens with "Waiting for me".
- **Project switcher** (G-159): a click on the project, or `p`, opens a panel with the focus in "Find a project". It has "All projects", the projects that are not archived and "New project". Each project shows what waits for you, its cards in Review and its number key (`Ctrl+1` to `Ctrl+9`, `⌘1` to `⌘9` on macOS). The number keys use the order of the panel with no search. A project opens with the page that it had when you left it (G-195): a conversation, a plan, a terminal, Schedules, Costs or a view such as "To review". The first time, or when that page does not exist anymore, it opens with its board (or with the list, for a plan or a conversation that is gone from its page). The number of the open project shows its board. Each window has its own memory, and Kartaro keeps it only while it runs. `Esc` or a click outside closes the panel. A right click on a project opens a menu (G-62): "Open in new window" (G-158), "Settings…" (G-102), "Rename…", "Pin" or "Unpin", "Move to group" (each group, "New group…", "No group"), "Plan with agent…" (P-35), "Run agent" (G-91), "Icon" (Letter and the 12 icons), "Color" (From key and the 8 colors) and "Delete project…" (G-93).

![Project switcher](../images/switcher-dark.png)

- **Organize the projects** (G-93): in the switcher the field "Find a project" filters the projects by name or key (no case). With text, a section with no match hides and a collapsed group shows its matches. `Enter` opens the first match; the `×` clears the field. The projects show in sections: PINNED (only when a project is pinned), one section for each group, then PROJECTS (the projects with no group). A pinned project leaves its group while it is pinned. The header of a group has a chevron, the name and the count of its projects; a click opens or closes the group. A right click on the header opens "Rename…", "Move up", "Move down" and "Delete group" (its projects go to PROJECTS). A drop of a project on a section header puts the project in that section; a drop on a group or on PROJECTS also unpins it. A drop on a project row reorders the projects and puts the dragged project in the section of the row. In a section, the projects keep the order of the board. The pins and the groups are in `config.toml`: `[gui] pinned = ["api"]` and `[[gui.groups]]` with `name`, `projects` (keys) and `collapsed`. A group name cannot be empty and is unique (`the group name cannot be empty`, `a group with the name '<name>' exists`). A key of an archived or deleted project does not show. A long list scrolls.
- **Open in new window** (G-158): the project menu opens the project in an extra window, see [Board windows](system.md#board-windows).
- **Settings of a project** (G-102): "Settings…" in the project menu opens the dialog "Settings of <name>". It has the pages Project, Workflow, Budget, Memory and Columns of Settings, for the project of the menu. The board does not change.
- **Delete project** (G-93): "Delete project…" in the project menu or in Settings → Project opens a dialog: `Delete project <name>?`, the count of tasks (`N tasks, their comments and their files go away. This cannot be undone.`) and `Type <key> to confirm.` with a field. The "Delete project" button is enabled only when the field text is the key. The delete removes the project, its tasks and their files (`Service::delete_project` with `force`), and removes the key from the pins, the groups and the columns of `config.toml`. When the deleted project was open, the view goes to the first project.
- **Waiting for me**: a feed of the open questions of the agents in all projects (G-64). Only the cards in `awaiting_human` with a question that has no answer are in the feed. The newest question is first. Each item shows the reference, the project, the agent, the age of the question, the title of the card, the description of the card (Markdown) and the answer form, the same form as the task dialog ([Answer form](task-dialog.md#task-dialog)). **Send answer** writes the answer and the item leaves the feed. A click on the title opens the task dialog. The search box filters the feed by the card (title, tags, status and the other card fields, not the text of the question). The feed is a centered column, at most 760 px wide (G-78). The feed has no columns, no "Group" menu and no "New card" button. When no question is open, the feed shows "All clear" and "No question waits for you." under a green check.

![Waiting for me feed](../images/waiting-light.png)
- **To review** (G-135): the cards in Review of all projects in one list, the oldest first. Each row shows the reference, the title, the size of the code, "check passed" when the check of the project passed (else "check pending" or why the check did not pass, P-d20261229-2), the project, the agent, the age in Review, "Request changes" and "Approve". The buttons do the same as in the task dialog: "Approve" opens the merge dialog when the workflow made a branch for the card. For a card of a plan with a shared branch, "Approve" adds the card to the merge queue and the target is the plan branch (P-149, P-152). The card of the final review of a plan (P-154) goes to Done when you approve it. It has no merge, pull request or revert action. The cursor keys, `Enter`, `Shift+A`, `Shift+R` and the search box work as on the board. When the reviewer agent approved the card, the line of the code starts with the seal of the board card and "Approved by <agent>" in green (G-149). The rule is the one of G-138. A card with no approval shows nothing more. With 2 or more reviewers (P-124), the line shows "1 of 3 approved" until all of them approve, then the count, the seal and "Approved by <names of the reviewers>". With no card, the view shows "Nothing to review".

![To review](../images/review-light.png)
- **My tasks**: the tasks of the project, or of all projects, that match `[gui] my_tasks_query` (default: `is:human is:open`). The sidebar shows the count. An empty query hides the view: no cards and no count.
- **Agents** (G-110): the agents of the project, or of all projects, see [Agents view](agents.md#agents-view-g-110). The sidebar shows the number of agents at work, and a red dot when a run failed.
- **Saved filters** (G-85): `[[gui.views]]` in `config.toml`, each with `name` and `query`. Each saved filter is a view in the sidebar, as "My tasks". The list is the same in each project, and the cards are of the open project (G-159). "All projects" shows the cards of all projects. The item shows the name, with the count of its tasks and the query as tooltip. A right click on the item opens a menu: "Edit…" (a dialog with the name and the query) and "Delete", which asks first (G-162). The bookmark button next to the search box opens a menu: "Save current filter…" (a dialog that asks the name; disabled when the search box is empty) and one item for each saved filter. A click on an item puts its query in the search box of the current board. The name cannot be empty and is unique (`the filter name cannot be empty`, `a filter with the name '<name>' exists`).
- The board, the feed in "Waiting for me" or the list in "To review" is always visible. All work on an item happens in a dialog over it (see [Dialogs](settings.md#dialogs)).
- **Column header**: status icon (G-78), name, count in a pill and a "+" button. The column has a gradient of the status color at the top. "+" opens the New card dialog with the status of that column. In a project view with a WIP limit, a 3 px bar under the `doing` header shows the number of cards against the limit, and the count pill is amber when the number of cards in `doing` of the project is at or above the limit; the tooltip is `WIP limit <n>` (P-17). The color uses all cards in `doing` of the project, not only the visible cards after the filter.
- **Columns**: the 7 statuses, minimum 235 px wide (G-134). A column with no cards after the filter shows only its header (icon, name, count, `+`). The header sets the width, at least 120 px, so the name shows in full (G-34, G-79); during a drag, an empty column expands to 235 px while a card is over it. Done and Archived are collapsed to a 48 px strip in all projects and views: a status icon, the name in a vertical stack of letters and the count (the filtered count with a filter; for Archived, all archived cards of the view) in a small pill at the bottom (G-50). The strip has a soft background and a border in the status color. A click opens the column at the normal width; the "Collapse column" button in its header closes it again. Backlog has the same button and the same strip (G-134): `[gui] backlog_collapsed` in `config.toml` keeps the choice for all the boards, and Backlog is open at the start. Archived shows only the last 10 cards that went into it, newest first (by `status_at`). Under its header, a search field finds older cards: the text matches the title, the ID or a tag (no case), and the column then shows all the matches. The board shortcuts (`j`, `n`, `x`…) do not work while this field has the focus. A hint under the field tells how it works: `The last 10 archived cards. Search to find older cards.` (more than 10), `Archived cards, newest first.` (10 or less) or `N of M archived cards match.` (with a search) (G-92). A right click on Done or Archived, open or collapsed, opens a menu: Done has "Archive N cards" (in a project view, all Done cards of the project, also the cards that the filter hides; in other views, the cards of the column). Archived has "Delete N cards" (the cards that the column shows) and, in a project view, "Delete all archived cards (N)" (all archived cards of the project). A confirmation dialog shows the count before the action runs (G-58, G-92). The cursor keys also open the column when the selection goes into it. For Done and Archived, and for a column that the cursor keys open, the choice is only for the session and is not saved. During a drag, the strip expands to 235 px while a card is over it, and it receives the drop. The board scrolls to the side. When the columns do not fit in the window, a scroll bar stays visible at the bottom, and the board scrolls to the column of the selected card (G-122). Each column is a `uniform_list` (virtual list, row height 92 px, and 116 px in Doing). Only visible cards render. With a grouping, a column shows lanes in a virtual list of lane headers and cards: only the rows in view render (see [Swimlanes](#swimlanes)). The project board shows the visible columns in the order of `[gui.columns]` for the project (default: all 7 in the default order). A hidden column shows as a thin strip with the status icon, the count and the name in a vertical stack of letters; a click shows the column again and saves `config.toml` (G-30). A column hidden in `config.toml` stays hidden. The "My tasks" view shows all 7 columns. The "Waiting for me" feed has no columns (G-64). Hidden columns are skipped by the left/right cursor keys.
- **Card**: a raised surface with a soft shadow; the hover adds a larger shadow (G-78). Line 1 the ID (mono font), the cost of its agents when it is known (P-52; the tooltip has the time and the tokens) and the priority bars (P0 is a red square with `!`), line 2 the title (without the backticks of Markdown, G-133), line 3 the plan of a card of a plan (the plan icon and `#21`; the tooltip is `Plan #21: <first line of the goal>`, or `Plan #21` in the views of all the projects; it does not shrink, and on a full card the parent and the tags are cut first; a click opens the progress page of the plan, G-179; for the card of the final review of a plan (P-154), the line shows `Review #21` and the tooltip is `Final review of Plan #21: <first line of the goal>`), the tags (each tag has a fixed color from its name, never red, which is the color of P0, G-122; at most two, or one when the card has a plan, code, steps or subtasks, then `+N` with the other tags in its tooltip, G-133), the steps count (for example `2/5` with a checklist icon, only when the task has steps), the subtasks count (for example `1/3` with a tree icon, only for a parent, P-30), the parent of a subtask (for example `api#1` with an arrow icon), the age in the current column (for example `3h`) and the owner. A click on a tag or on the priority adds `tag:<tag>` or `priority:P<n>` to the filter box, or removes the term when it is already there (G-33). An agent owner shows as a mark with two letters in the color of its CLI, and the tooltip has its name (G-130). The owner `human` shows the `User` icon in gray. The selected card has a ring and a glow. `Awaiting human` cards have an orange bar inside the left edge and an orange tint. Cards that wait on unfinished tasks or subtasks are flat, with a dashed border and a gray title, and show a link icon (G-129). A card with a code round whose check passed shows a check icon next to the line counts (P-29). A card in `review` that the reviewer agent approved shows a green badge icon on a tint of green next to it, always visible; the tooltip is `Approved by the reviewer <agent>` (G-138). With 2 or more reviewers, a card in `review` shows the count of approvals there, for example `1/3`; its tooltip has the name, the agent and the state of each reviewer. The count and the list in the dialog start with the first review run of the present stay in `review`: a card whose first run waits for a slot shows no `0/3`. The badge shows only when all of them approved, and its tooltip has all the names. A card in `review` shows Approve and Request changes (check and comment icons) on hover or when it is the selected card: Approve moves it to Done without opening the dialog; Request changes opens the dialog and puts the focus in the comment box (G-31). The card of the final review of a plan (P-154) shows no merge, pull request or revert action. A card of a plan with a shared branch goes to the merge queue when you approve it, and the target is the plan branch (P-149, P-152). A card with an agent change, comment or work log line newer than the last time you opened it shows a small accent dot before the ID, tooltip "Changed by an agent" (G-43). A change of the user does not show the dot. Opening the task dialog clears the dot and saves `seen_at`. A card in `doing` whose lease is expired (more than 2 h without a signal from the owner agent, P-15) shows a warning-colored clock icon before the age; the tooltip is `No signal from <owner> for <age>`. A card in `doing` has one more line (G-109): a thin bar of the finished steps, the current step (`3/5 · Write tests`) and the time of work. With no steps, the text is the last line of the work log, or "No progress reported yet" (G-133). The time starts at the start of the active run of the workflow, else when the card came into Doing; it updates each minute. This card does not show the steps count and the age in its third line. A right click on a card opens the same menu as the "…" of the task dialog: "Copy reference", "Copy as Markdown", "Open in floating window", "Send to author" or "Send to reviewer" (only when the workflow has the rule for the card; disabled while a run of the card is active, G-145), "Run agent" and "Copy prompt for" (G-63, G-86). Nothing moves by itself.
- **Errors**: a toast at the bottom right with a warning icon in a tinted circle. It closes after 6 s (G-12). A confirmation shows the same toast with an information icon, for example "Copied" after a copy or "Moved back `api#3` to todo" after Undo (G-68).
- **Window state**: the position and size of the board window and the last project (`last_view = "project:<key>"`) are in `[gui]` in `config.toml` (G-39, G-159). The GUI writes them at quit and uses the bounds at the next start when they cross a display. The next start opens the board of that project, also when "All projects" was open. A value of an old version, for example `waiting`, opens the first project. `--project` and `--open` win over it. The scroll of the columns is not kept.

## Themes

- Light, Dark and System (G-09). The default is System: it follows the appearance of the desktop and changes with it.
- Change it in Settings → Appearance, or with the palette commands "Theme: Light", "Theme: Dark", "Theme: System".
- The GUI saves the choice in `config.toml` (see [architecture.md](../architecture.md#config-file)).
- **Zoom** (G-98): Settings → Appearance has "−", the percent and "+". `cmd-=` and `cmd--` change the zoom by 10%, and `cmd-0` or a click on the percent gives 100%. The limits are 80% and 200%. The zoom changes all the windows and the terminals at once, and the GUI saves it in `config.toml` (`[gui] zoom`). An open quick add or answer window keeps its window size until it opens again.
- `kartaro --theme <light|dark|system>` uses a theme for one run and does not save it.

![Board, light theme](../images/board-light.png)

## Swimlanes

The "Group" menu of the header groups the cards of each column into lanes (G-29):

- **None** (default): no lanes.
- **Priority**: P0, P1, P2, P3, No priority.
- **Owner**: You (owner `human`), then each agent in alphabetical order, then Unassigned.
- **Tag**: each tag of the visible cards in alphabetical order, then No tag. A card with two tags shows in the two lanes.

A lane that has no card does not show. The lane header has the name and the count of the cards in the lane. A card with two tags counts in each of its lanes. Cards keep the order of the column inside a lane. Drag and drop still works in the column. The choice is not saved: the next start shows None. The grouped column is one virtual list (G-70): the lane headers and the cards are its rows, and only the rows in view render. The cursor keys scroll to the selected card in its lane.

![Swimlanes by priority](../images/group-light.png)

## Colors (G-129, G-130, G-131)

- A color on a tint of the same color, or on a card, uses `theme::text_color(base, cx)` for its text. The table `TEXT_COLORS` has a text color for each base color and theme, with a contrast of 4.5:1 or more. A test checks each pair. Icons, bars and tints keep the base color.
- The accent color is only for the interaction: the selection, the focus, the unread dot, links and the main button. Review is cyan, the work of an agent is amber (as Doing) and the human is gray.
- `theme::agent_mark(name)` gives the two letters and the color of an agent: Claude Code `CC`, Codex `CX`, Gemini CLI `GE`, OpenCode `OC`, Pi `PI`, Antigravity CLI `AG`, Cursor CLI `CU`, Command Code `CM`, Copilot CLI `CP`, Junie `JU`, Grok `GK`. `claude` and `claude-code` have the same mark. Another agent has the first two letters of its name and a fixed color from its name. No mark is red or has the color of a status.

## Tooltips

A hover over some parts of the board and the task dialog shows a short text (G-41):

- The mark of an agent: `Agent: claude`. The user icon: `Human`.
- `+N` after the tags of a card: the other tags.
- "Request changes" and "Approve": the shortcut.
- The link icon of a card that waits: `Waits on api#3, api#7`.
- The age in the column: `3h in doing`.
- A card with an expired lease: `No signal from claude for 3h`.
- The `doing` column header in a project with a WIP limit: `WIP limit 3`.
- The unread dot on a card: `Changed by an agent`.
- "+" on a column: `New card`. "Plan with agent" in the header: `Plan with agent`. "⌘K": `Command palette`.
- A tag chip: `Filter by tag:api`. The priority: `Priority P1`.
- The card title: the full title, only when the line is cut.

## Empty state

With no projects and the guide closed, the board shows "No projects yet" with "Open a repository…", "Project without a repository" and "Open the guide" (G-155). "Open a repository…" opens the New project dialog and the folder dialog. The folder gives the name and the key (G-141).

A project with no cards shows "Plan with agent…" in the Todo column (G-111).

With a filter that matches no card, the board shows "No card matches the filter" and a "Clear filter" button in the center. "Clear filter" empties the search box (G-36). The same message shows in the "Waiting for me" feed when the filter matches no item.

## Getting started (G-155)

![Getting started](../images/guide-dark.png)

`crates/gui/src/app/guide.rs`. The guide takes the place of the board and has three steps. The steps come from the data, not from the clicks:

| Step | Done when |
|---|---|
| Connect an agent | One CLI on the `PATH` is `Connected`. Kartaro does not test the sign-in of the CLI. |
| Create a project | The project has a repository folder that exists. |
| Make the first plan | The project has an approved plan with cards. |

- **Start**: the guide opens by itself when there is no project (also no archived project). A user with projects does not see it.
- **Sidebar**: "Getting started" shows the count of the steps, for example `1/3`, until "Skip the guide" or "Finish". `guide_open` saves the choice, so the guide stays after a restart.
- **Agent**: one line for each installed CLI with "Connect", as in Settings → Agents, "Check again" and the default agent. When the step is done, only the names show.
- **Project**: a project that you create from the guide stays in the guide. A project with no folder gets a button to its settings.
- **Plan**: "Plan with agent…" opens the dialog of the goal. Then the step shows the state of the plan: "Show the agent", "Review the draft" or "Open the plan". The page of a draft has one line of help while the guide is open.
- **End**: "You are ready" shows the board, "Waiting for me" and "To review".
- **Open it again**: "Getting started" in the command palette, or the button in the dialog Keyboard shortcuts. It uses the current project, else the newest project.

## Narrow window

When the window is less than 1200 px wide at 100% zoom, the header shows less: "Plan with agent" has only its icon and its arrow, the group button has a short text and the `Ctrl+K` button is hidden. The controls of the header never cover the window buttons. The task dialog shows the task and the code in two tabs (G-136).

## While you were away (P-68)

`crates/gui/src/app/away.rs`. An absence is 30 minutes with no key and no mouse in the main window, or with the app closed.

- The top of "Waiting for me" of "All projects" shows the finished cards, the failures, the cost of the agents and the cards to review. A click opens the card. Each group shows 8 cards at most.
- A line above a board has the counts, "Show" and "Dismiss".
- The digest stays until "Dismiss", also after a restart. A new absence before that makes its time longer. With nothing to show, there is no digest.
- `away.json` in the data folder has the last use and the open period. The app writes it one time each minute at most.
