# Themes, swimlanes, colors, states

Index: [layout.md](../layout.md).

## Themes

- Light, Dark and System (G-09).
  The default is System: it follows the appearance of the desktop and changes with it.
- Change it in Settings → Appearance, or with the palette commands "Theme: Light", "Theme: Dark", "Theme: System".
- The GUI saves the choice in `config.toml` (see [architecture.md](../../architecture/config.md#config-file)).
- **Zoom** (G-98): Settings → Appearance has "−", the percent and "+".
  `cmd-=` and `cmd--` change the zoom by 10%, and `cmd-0` or a click on the percent gives 100%.
  The limits are 80% and 200%.
  The zoom changes all the windows and the terminals at once, and the GUI saves it in `config.toml` (`[gui] zoom`).
  An open quick add or answer window keeps its window size until it opens again.
- `kartaro --theme <light|dark|system>` uses a theme for one run and does not save it.

![Board, light theme](../../images/board-light.png)

## Swimlanes

The "Group by" menu of the header groups the cards of each column into lanes (G-29):

- **None** (default): no lanes.
- **Priority**: P0, P1, P2, P3, No priority.
- **Owner**: You (owner `human`), then each agent in alphabetical order, then Unassigned.
- **Tag**: each tag of the visible cards in alphabetical order, then No tag.
  A card with two tags shows in the two lanes.

A lane that has no card does not show.
The lane header has the name and the count of the cards in the lane.
A card with two tags counts in each of its lanes.
Cards keep the order of the column inside a lane.
Drag and drop still works in the column.
The choice is not saved: the next start shows None.
The grouped column is one virtual list (G-70): the lane headers and the cards are its rows, and only the rows in view render.
The cursor keys scroll to the selected card in its lane.

![Swimlanes by priority](../../images/group-light.png)

## Colors (G-129, G-130, G-131)

- A color on a tint of the same color, or on a card, uses `theme::text_color(base, cx)` for its text.
  The table `TEXT_COLORS` has a text color for each base color and theme, with a contrast of 4.5:1 or more.
  A test checks each pair.
  Icons, bars and tints keep the base color.
- The accent color is only for the interaction: the selection, the focus, the unread dot, links and the main button.
  Review is cyan, the work of an agent is amber (as Doing) and the human is gray.
- `theme::agent_mark(name)` gives the two letters and the color of an agent: Claude Code `CC`, Codex `CX`, Gemini CLI `GE`, OpenCode `OC`, Pi `PI`, Antigravity CLI `AG`, Cursor CLI `CU`, Command Code `CM`, Copilot CLI `CP`, Junie `JU`, Grok `GK`.
  `claude` and `claude-code` have the same mark.
  Another agent has the first two letters of its name and a fixed color from its name.
  No mark is red or has the color of a status.

## Tooltips

A hover over some parts of the board and the task dialog shows a short text (G-41):

- The mark of an agent: `Agent: claude`.
  The user icon: `Human`.
- `+N` after the tags of a card: the other tags.
- "Request changes" and "Approve": the shortcut.
- The link icon of a card that waits: `Waits on api#3, api#7`.
- The age in the column: `3h in doing`.
- A card with an expired lease: `No signal from claude for 3h`.
- The `doing` column header in a project with a WIP limit: `WIP limit 3`.
- The unread dot on a card: `Changed by an agent`.
- "+" on a column: `New card`.
  "Plan with agent" in the header: `Plan with agent`.
  "⌘K": `Command palette`.
- A tag chip: `Filter by tag:api`.
  The priority: `Priority P1`.
- The card title: the full title, only when the line is cut.

## Empty state

With no projects and the guide closed, the board shows "No projects yet" with "Open a repository…", "Project without a repository" and "Open the guide" (G-155).
"Open a repository…" opens the New project dialog and the folder dialog.
The folder gives the name and the key (G-141).

A project with no cards shows the button "Plan" (tooltip "Plan with agent…") in the Todo column (G-111). In a wide window, the pause button of the header shows "Pause" or "Paused".

With a filter that matches no card, the board shows "No card matches the filter" and a "Clear filter" button in the center.
"Clear filter" empties the search box (G-36).
The same message shows in the "Waiting for me" feed when the filter matches no item.

## Getting started (G-155)

![Getting started](../../images/guide-dark.png)

`crates/gui/src/app/guide.rs`.
The guide takes the place of the board and has three steps.
The steps come from the data, not from the clicks:

| Step | Done when |
|---|---|
| Connect an agent | One CLI on the `PATH` is `Connected`. Kartaro does not test the sign-in of the CLI. |
| Create a project | The project has a repository folder that exists. |
| Make the first plan | The project has an approved plan with cards. |

- **Start**: the guide opens by itself when there is no project (also no archived project).
  A user with projects does not see it.
- **Sidebar**: "Getting started" shows the count of the steps, for example `1/3`, until "Skip the guide" or "Finish".
  `guide_open` saves the choice, so the guide stays after a restart.
- **Agent**: one line for each installed CLI with "Connect", as in Settings → Agents, "Check again" and the default agent.
  When the step is done, only the names show.
- **Project**: a project that you create from the guide stays in the guide.
  A project with no folder gets a button to its settings.
- **Plan**: "Plan with agent…" opens the dialog of the goal.
  Then the step shows the state of the plan: "Show the agent", "Review the draft" or "Open the plan".
  The page of a draft has one line of help while the guide is open.
- **End**: "You are ready" shows the board, "Waiting for me" and "To review".
- **Open it again**: "Getting started" in the command palette, or the button in the dialog Keyboard shortcuts.
  It uses the current project, else the newest project.

## Narrow window

When the window is less than 1200 px wide at 100% zoom, the header shows less: "Plan with agent" shows as "Plan" with its icon and its arrow, the group button has a short text and the `Ctrl+K` button is hidden.
The controls of the header never cover the window buttons.
The task dialog shows the task and the code in two tabs (G-136).

## While you were away (P-68)

`crates/gui/src/app/away.rs`.
An absence is 30 minutes with no key and no mouse in the main window, or with the app closed.

- The top of "Overview" of "All projects" shows the finished cards, the failures, the cost of the agents and the cards to review.
  A click opens the card.
  Each group shows 8 cards at most.
- A line above a board has the counts, "Show" and "Dismiss".
- The digest stays until "Dismiss", also after a restart.
  A new absence before that makes its time longer.
  With nothing to show, there is no digest.
- `away.json` in the data folder has the last use and the open period.
  The app writes it one time each minute at most.
