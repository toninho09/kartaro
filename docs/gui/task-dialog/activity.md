# Task dialog: runs, actions, activity, code

Index: [task-dialog.md](../task-dialog.md).

## Task dialog: activity

- **Workflow** (G-103): the runs of the card, newest first, with the rule, the agent, the state, the reason and the age.
  "Log" opens the output of a headless run.
  "Stop" stops an active run.
  "Start now" starts a run that waits for a usage limit (P-56).
  "Continue" starts a failed run again in the same conversation and "Start over" with a new one.
  For a run of an author, "Start over" also uses the present agent and model of the card (P-39, P-151).
  When the agent cannot continue, there is only "Try again".
  Under each run are its time, tokens and cost (P-40), and the total of the card when there is more than one run or a conversation of "Run agent" (P-52).
  A run whose agent started in the sandbox has the mark "Sandbox" (G-174).
  It shows the last start of the run, not the option of the project now.
- "Workflow", with 2 or more reviewers on a card in `review` (P-124): before the runs, one line for each reviewer with the name, the agent and the state ("to do", "working", "approved", "asked for changes" or "failed").
  Each reviewer of the present round has its own last run, so "Log", "Stop" and "Try again" work on the run of that reviewer.
- **Conversation** (P-45): the last conversation of "Run agent", with the agent, the state and the age.
  While the agent runs in Kartaro, "Show terminal" goes to its terminal: a closed task dialog does not stop the agent.
  After the end, "Continue" opens the conversation again in a terminal tab of the dialog, and you write the next message.
- **Question** (G-121): when an agent waits for an answer, the answer form is directly below the title (G-d20261230-6).
  Activity shows the open question as "Answer it at the top".
- The actions are at the bottom, under the reply box, and do not scroll (G-121): "Save" on the left, "Comment" on the right.
- A card in `done` that can be reverted has "Revert…" after "Comment" (P-77).
  A card whose merge also has other cards of its plan does not have it (P-87): the page of the plan has "Revert plan…" (P-94).
  It opens the [revert dialog](other.md#revert-dialog-p-77).
  The dialog reads this when it loads or reloads its card.
- "Save" saves title, tags, waits on, parent, description and steps.
  It shows only when one of these fields has a change, with the text "Unsaved changes" (G-136).
  `Enter` in a one-line field also saves.
- "Delete…" is the last item of the "…" menu (G-136).
  A question then opens over the dialog: `Delete api#3?` with "Cancel" and "Delete" (G-162).
  For a parent, the question has the number of its subtasks: the subtasks go too.
  After "Delete", the dialog closes.
- A task in `review` has "Request changes" and "Approve" after "Comment" (G-31).
  `Shift+R` and `Shift+A` do the same when the focus is not in a field (G-136).
  "Approve" is the one button with the accent color; "Save" has only a border (G-121).
  "Approve" moves the task to `done` and closes the dialog.
  "Request changes" requires a comment, or a line note of the human added since the task entered `review` (G-81).
  It saves the comment and moves the task to `todo` in one transaction.
  The move clears the owner; the agent reads the reason in `get_task`.
  Without a comment and a line note, the toast is `Enter a comment or add a line note, then select Request changes.` Both use `Service::update_task` with `Actor::Human`.
- **Timeline** (G-190): before "Activity", the chart of the [timeline of a plan](../agents.md) with only this card.
  It shows when the card started.
  The first row has all the phases of the card, and a diamond at its last Done when the card was delivered.
  Then one row for each phase that the card had, in the order Doing, Awaiting human and Review, so each round of review shows.
  The legend, the tooltips, the line "Now" and the scales "Fit | Hour | Day | Week" are those of the chart.
  The scale of the dialog is its own and stays only in memory.
  The chart has the height of its rows and does not take the vertical scroll of the dialog.
  Kartaro reads it when the dialog reads the card.
- **Activity**: one timeline with an avatar for each entry on a vertical line (G-78).
  The entries are the changes from `update_task`, the lines of the work log and the comments, in the order of the events, oldest first (G-84).
  The first line tells who created the task and when.
  Each entry has the avatar of the author and the age.
  The author of a comment or of a log line uses the same mark as the owner (G-130).
  A change line has the format `status todo→doing by claude · 2h ago`.
  A log line has the chip, the word "logged", the age and the text.
  A question has an orange avatar.
  The text of a note and of a question renders Markdown and task references are links (G-27).
  A `note` comment shows "Edit" and "Delete", pale without a hover.
  "Edit" shows an input with "Save" and "Cancel".
  "Delete" needs two clicks ("Click again to delete").
  An edited comment shows `(edited)` next to the age.
  Question and answer comments do not change.
  A log line has no edit and no delete: the log is append-only.
  The GUI does not write the log; agents (MCP `log`) and the CLI (`kartaro log`) write it (P-16, G-81).
- The reply box is at the bottom of the dialog.
  It does not scroll with the body.
  "Comment" adds a comment.
- With the focus on the dialog (not in a field), `j`/`k` or the up/down arrows show the next or the previous card of the same column.
  Click an empty part of the dialog to move the focus out of a field.

### Code panel

![Code panel](../../images/code-light.png)

When the task has a code round (M-21) or a terminal (G-90), the dialog is wide and the right panel shows (G-80).
The button in the dialog title (`+a −r`, or `Terminal` when the task has no code) hides and shows it.
The wide dialog has the full window height.
Its two sides scroll alone: many comments in the activity do not make the right panel taller, and the panel keeps the dialog height.
Drag the line between the two sides to change their width: the task side starts at 35 % of the dialog and is 360 to 900 px wide, and the right panel is at least 360 px wide (G-136).
In a window less than 1200 px wide, the dialog has the tabs "Task" and "Code" in place of the two sides, and the actions stay at the bottom of the two tabs.
Kartaro does not save the width.

The right panel has tabs (G-90): `Code` (when the task has a code round), then one tab for each terminal of the task (a terminal of "Run agent … In Kartaro"), with the state icon of G-88.
The `+` at the end of the tab bar has one item for each agent: a click runs the agent in Kartaro for the task and selects its tab.
It is disabled for a human-only or finished task.
A terminal tab has a header (state, "Close") and the terminal.
The terminal is the same as in the sidebar TERMINALS: closing the dialog does not stop it, and the task dialog shows it again.
When the main area shows the same terminal, the main area shows `Shown in the task dialog`, because a terminal draws in one place only.
The chosen tab stays when the task opens again; when its terminal is closed, the panel shows `Code`, else the first terminal, else it hides.

- Header: a button that hides or shows the file list (for the session, for more space for the diff, G-122), the round menu (`Round 2 · claude-code · 1h ago`, newest first), the source (`feat/x → main` or `3 commits`), the result of the check (`check passed (30 s)`, `check pending`, the failure, or why Kartaro cannot run it; P-d20261229-2), the counts and Unified / Split.
  For a card in Review, the footer of the dialog shows a check that did not pass too: the human can approve during the check.
  Under it, the commit chips: "All", "Since round N" when Kartaro knows the changes since the last round (P-58), and one chip for each commit (`a1b2c3d subject`).
  "N open notes" lists the open line notes of all the rounds; a click shows the round and the file.
  A new round shows when it comes.
  When a line note has text in edit, the round of the note stays; select the new round in the menu.
- File list: each file with its counts.
  A click scrolls the diff to the file.
  An image file shows a 72 px thumbnail with the label "image"; a click shows the image large in the place of the diff: it fits the area, with "Back to the diff", its path and `Esc` to return (G-83).
  A file that does not show (binary, large, lock file or past 2 MB) is dimmed with "not shown".
  The "Viewed" check in the file header folds the file and adds a check in the list (session only).
- Diff: syntax colors for Rust, TypeScript, TSX, JavaScript, Python, Go, TOML and Markdown.
- Line notes: only in "All".
  A click on the `+` of a line opens a note box with "Add note" and "Cancel".
  For a note on many lines, select text over the lines with the mouse, then click the `+` at the end of the selection (G-82).
  The lines stay selected while the note box is open.
  A selection of more than 50 lines gives the toast "Select at most 50 lines for one note." The note shows under the last line with `lines 10-14`; Activity shows `on <file>:10-14` and all the quoted lines.
  "Add note" saves the note as a comment at once (G-81).
  It shows under its line and in Activity, where "Edit" and "Delete" work as for other comments.
  A note box with text counts as an unsaved change.
  A note with a text moves to the new lines when you click another `+`.
  Add or cancel it before you show another part or round (G-168).
- "Save to memory" on a line note saves its text in the memory of the project (P-65).
- "Resolve" on a line note marks it as resolved, and "Reopen" opens it again (P-58).
  A resolved note is pale and shows who resolved it.
- A note of a review point shows its severity in a label after the author (P-c140): `Blocker` in red, `Major` in orange, `Minor` in amber.
  These are the colors of the priorities.
  A note of a human and an old note have no label.
  A resolved note is pale and shows its label.
- In Activity, a line note shows `on <file>:<line> · round <n> · open` and the quoted line with a green (new side) or red (old side) bar.
- A card shows `+a −r` of the latest round.

![An image of the round, large](../../images/code-image-light.png)
