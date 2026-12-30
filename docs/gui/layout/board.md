# Columns and cards

Index: [layout.md](../layout.md).

## Layout: board

- The board, the feed in "Waiting for me" or the list in "To review" is always visible.
  All work on an item happens in a dialog over it (see [Dialogs](../settings/dialogs.md#dialogs)).
- **Column header**: status icon (G-78), name, count in a pill and a "+" button.
  The column has a gradient of the status color at the top.
  "+" opens the New card dialog with the status of that column.
  In a project view with a WIP limit, a 3 px bar under the `doing` header shows the number of cards against the limit, and the count pill is amber when the number of cards in `doing` of the project is at or above the limit; the tooltip is `WIP limit <n>` (P-17).
  The color uses all cards in `doing` of the project, not only the visible cards after the filter.
- **Columns**: the 7 statuses, minimum 235 px wide (G-134).
  A column with no cards after the filter shows only its header (icon, name, count, `+`).
  An empty column other than Todo is 96 px wide and has no collapse button (G-d20261230-7); during a drag, it expands to 235 px while a card is over it.
  Done and Archived are collapsed to a 48 px strip in all projects and views: a status icon and the count, with the name in the tooltip, (the filtered count with a filter; for Archived, all archived cards of the view) in a small pill at the bottom (G-50).
  The strip has a soft background and a border in the status color.
  A click opens the column at the normal width; the "Collapse column" button in its header closes it again.
  Backlog has the same button and the same strip (G-134): `[gui] backlog_collapsed` in `config.toml` keeps the choice for all the boards, and Backlog is open at the start.
  Archived shows only the last 10 cards that went into it, newest first (by `status_at`).
  Under its header, a search field finds older cards: the text matches the title, the ID or a tag (no case), and the column then shows all the matches.
  The board shortcuts (`j`, `n`, `x`…) do not work while this field has the focus.
  A hint under the field tells how it works: `The last 10 archived cards. Search to find older cards.` (more than 10), `Archived cards, newest first.` (10 or less) or `N of M archived cards match.` (with a search) (G-92).
  A right click on Done or Archived, open or collapsed, opens a menu: Done has "Archive N cards" (in a project view, all Done cards of the project, also the cards that the filter hides; in other views, the cards of the column).
  Archived has "Delete N cards" (the cards that the column shows) and, in a project view, "Delete all archived cards (N)" (all archived cards of the project).
  A confirmation dialog shows the count before the action runs (G-58, G-92).
  The cursor keys also open the column when the selection goes into it.
  For Done and Archived, and for a column that the cursor keys open, the choice is only for the session and is not saved.
  During a drag, the strip expands to 235 px while a card is over it, and it receives the drop.
  The board scrolls to the side.
  When the columns do not fit in the window, a scroll bar stays visible at the bottom, and the board scrolls to the column of the selected card (G-122).
  Each column is a `uniform_list` (virtual list, row height 112 px, plus the progress line in Doing).
  Only visible cards render.
  With a grouping, a column shows lanes in a virtual list of lane headers and cards: only the rows in view render (see [Swimlanes](look.md#swimlanes)).
  The project board shows the visible columns in the order of `[gui.columns]` for the project (default: all 7 in the default order).
  A hidden column shows as a thin strip with the status icon and the count, with the name in the tooltip; a click shows the column again and saves `config.toml` (G-30).
  A column hidden in `config.toml` stays hidden.
  The "My tasks" view shows all 7 columns.
  The "Waiting for me" feed has no columns (G-64).
  Hidden columns are skipped by the left/right cursor keys.
- **Card**: a raised surface with a soft shadow; the hover adds a larger shadow (G-78).
  - Line 1: the ID (mono font), the cost of its agents when it is known (P-52; the tooltip has the time and the tokens) and the priority bars (P0 is a red square with `!`).
  - Line 2: the title (without the backticks of Markdown, G-133), at most two lines; the tooltip shows a title that is cut.
  - Line 3:
    - the plan of a card of a plan:
      - the plan icon and `#21`.
      - the tooltip is `Plan #21: <first line of the goal>`, or `Plan #21` in the views of all the projects.
      - it does not shrink, and on a full card the parent and the tags are cut first.
      - a click opens the progress page of the plan, G-179.
      - for the card of the final review of a plan (P-154), the line shows `Review #21` and the tooltip is `Final review of Plan #21: <first line of the goal>`.
    - the tags (each tag has a fixed color from its name, never red, which is the color of P0, G-122; at most two, or one when the card has a plan, code, steps or subtasks, then `+N` with the other tags in its tooltip, G-133; a tag does not shrink, so long tags also go into `+N`).
    - the steps count (for example `2/5` with a checklist icon, only when the task has steps).
    - the subtasks count (for example `1/3` with a tree icon, only for a parent, P-30).
    - the parent of a subtask (for example `api#1` with an arrow icon).
    - the age in the current column (for example `3h`) and the owner.
  A click on a tag or on the priority adds `tag:<tag>` or `priority:P<n>` to the filter box, or removes the term when it is already there (G-33).
  An agent owner shows as a mark with two letters in the color of its CLI, and the tooltip has its name (G-130).
  The owner `human` shows the `User` icon in gray.
  The selected card has a ring and a glow.
  `Awaiting human` cards have an orange bar inside the left edge and an orange tint.
  Cards that wait on unfinished tasks or subtasks are flat, with a dashed border and a gray title, and show a link icon (G-129).
  A card with a code round whose check passed shows a check icon next to the line counts (P-29).
  A card in `review` that the reviewer agent approved shows a green badge icon on a tint of green next to it, always visible; the tooltip is `Approved by the reviewer <agent>` (G-138).
  With 2 or more reviewers, a card in `review` shows the count of approvals there, for example `1/3`; its tooltip has the name, the agent and the state of each reviewer.
  The count and the list in the dialog start with the first review run of the present stay in `review`: a card whose first run waits for a slot shows no `0/3`.
  The badge shows only when all of them approved, and its tooltip has all the names.
  A card in `review` shows Approve and Request changes (check and comment icons), pale without a hover or selection: Approve moves it to Done without opening the dialog; Request changes opens the dialog and puts the focus in the comment box (G-31).
  The card of the final review of a plan (P-154) shows no merge, pull request or revert action.
  A card of a plan with a shared branch goes to the merge queue when you approve it, and the target is the plan branch (P-149, P-152).
  A card with an agent change, comment or work log line newer than the last time you opened it shows a small accent dot before the ID, tooltip "Changed by an agent" (G-43).
  A change of the user does not show the dot.
  Opening the task dialog clears the dot and saves `seen_at`.
  A card in `doing` whose lease is expired (more than 2 h without a signal from the owner agent, P-15) shows a warning-colored clock icon before the age; the tooltip is `No signal from <owner> for <age>`.
  A card in `doing` has one more line (G-109): a thin bar of the finished steps, the current step (`3/5 · Write tests`) and the time of work.
  With no steps, the text is the last line of the work log, or "No progress reported yet" (G-133).
  The time starts at the start of the active run of the workflow, else when the card came into Doing; it updates each minute.
  This card does not show the steps count and the age in its third line.
  A right click on a card opens the same menu as the "…" of the task dialog: "Copy reference", "Copy as Markdown", "Open in floating window", "Send to author" or "Send to reviewer" (only when the workflow has the rule for the card; disabled while a run of the card is active, G-145), "Run agent" and "Copy prompt for" (G-63, G-86).
  Nothing moves by itself.
- **Errors**: a toast at the bottom right with a warning icon in a tinted circle.
  An error closes after 20 s and shows above the dialogs. Other toasts close after 6 s (G-12, G-d20261230-9).
  A confirmation shows the same toast with an information icon, for example "Copied" after a copy or "Moved back `api#3` to todo" after Undo (G-68).
- **Window state**: the position and size of the board window and the last project (`last_view = "project:<key>"`) are in `[gui]` in `config.toml` (G-39, G-159).
  The GUI writes them at quit and uses the bounds at the next start when they cross a display.
  The next start opens the board of that project, also when "All projects" was open.
  A value of an old version, for example `waiting`, opens the first project.
  `--project` and `--open` win over it.
  The scroll of the columns is not kept.
