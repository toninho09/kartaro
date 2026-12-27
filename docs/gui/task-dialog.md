# GUI: Task dialog

Index: [gui.md](../gui.md).

## Task dialog

![Task dialog](../images/task-light.png)

Open it with `Enter` or a click on a card.

- Title: status pill (icon and name in the status color, G-78), ID and name of the project. The "…" button in this row has "Copy reference" (`api#12`), "Copy as Markdown" (G-38) and "Open in floating window" (G-48). It also has "Send to reviewer" for a card in `review`, or "Send to author" for a card in `todo` or `doing`, when the rule of the workflow is on (G-145). A click puts a new run of the workflow in the queue and does not move the card. The item is disabled while a run of the card is active. The Markdown has the title as `# Title`; a line `ID · Status · Priority · Owner`; `Tags:` and `Waits on:` when they exist; `## Description` when the description is not empty; and `## Comments` with `- author · YYYY-MM-DD HH:MM UTC: text` for each comment. The export includes steps, questions, answers and the work log. Empty fields do not appear. After a copy, a toast shows "Copied". The same menu has "Run agent" (G-86) with one submenu for each agent: Claude Code, Codex, Antigravity CLI, Gemini CLI, OpenCode, Pi and the custom agent of Settings (G-89). The submenu of an agent has "In terminal", "In Kartaro" (G-87) and "Headless". The items are disabled for a human-only or finished task. A click writes a script in `runs/` of the data folder and starts the command in the linked repo folder (A-21); without a folder, the toast is `Link the repository folder first`. A terminal run opens a window of the terminal app. A Kartaro run opens a terminal with the title `<bin> <ref>` in a tab of the task dialog (G-90); it uses the "In terminal" command. From the card menu or the palette, the task dialog opens first. When the app is not installed, the toast shows the error of the launcher, for example `cannot open Ghostty: …`. A headless run has no window and continues after the GUI quits: the output goes to `runs/<id>-<time>.log`, the work log gets `run of <bin> started (headless), log: <path>`, and at the end `kartaro log` adds `run of <bin> ended (exit <code>), log: <path>`. The agent claims the task itself. "Run agent" in the right-click menu of a project in the sidebar (G-91) has the same submenu for each agent, with "In terminal" and "In Kartaro" only. The agent starts in the repo folder with no prompt: `{prompt}` and the flag in front of it go out of the command (`gemini -i {prompt}` runs `gemini`). A headless run needs a prompt, thus the project menu has no "Headless". A Kartaro run opens the terminal `<bin> <key>` in the main area. The same menu has "Copy prompt for" with one item per agent of the board (G-46): a click copies the prompt of the agent with `{ref}` replaced by the task reference and shows the toast "Prompt copied for pi".
- Title (large text) and description fields. A long title wraps, and the field grows to 6 lines, then it scrolls. `Enter` in the title saves. A title is one line: "Save" and "Create" change a line break to a space. The description has Edit and Preview, as a segmented control: Edit shows the input; Preview shows the rendered Markdown (headings, lists, inline code, code blocks with a background, links, emphasis). Code blocks have no syntax highlight. Links open in the browser: only `http`, `https` and `mailto` links open, in all the Markdown texts, because an agent can write a link to a local file or to an app. The dialog opens in Preview when the description is not empty. The inputs stay plain text. A task reference in the text (`api#12`, pattern `[a-z][a-z0-9_-]*#[0-9]+`) is a link in the style of the `Blocks` links; a click opens that task dialog. `#12` alone stays text (G-27).
- **Attachments**: under the description, the attached files, oldest first, with a 72 px thumbnail for images (or a file icon), the name, the size and the local path (tooltip with the full path) "Show in folder" and "Delete", which asks first (G-162). "Open", or a click on the thumbnail, opens the file in the app of the system. A type that can start a program has no "Open", only "Show in folder" (G-196). A paste or a drop of an image or file on the description or the comment box copies the file to `files/` and inserts `![name](path)` for an image or `[name](path)` for another file at the cursor in that field. A file larger than 10 MB shows a toast (P-19).
- **Properties**: "Agent" (P-41) shows when the project has a workflow: the agent fields (P-44), with "By the workflow" for no agent of its own. Each label has an icon (G-78). Status (menu with the status icons), Priority (menu: None, P0–P3; the value shows the priority bars), Owner with "Release", Human only (switch), Tags, Waits on (`api#3, api#7`), Steps, Plan (only for a card of a plan, G-178: a link with the number of the plan, the first line of its goal and `card 2 of 5`; the tooltip has the full goal), Parent (`api#3`; only for a task with no subtasks, P-30), Subtasks (only for a task with no parent: the finished count, one link with the status icon for each subtask, and "Add subtask", which opens the New card dialog for a subtask), Blocks (only when tasks wait on this one). In `review` with the right panel open, one line shows the status, the priority, the owner and the tags, and "Show properties" shows all the fields for the session (G-136). The owner uses the same mark as the card, with its name (G-130). Status, priority, "Release" and "Human only" save at once. A click on the Plan link closes the dialog and opens the progress page of the plan, also for a finished or archived plan. If the card is in another project, the window changes to that project. An open terminal or draft page closes first; when the draft cannot be saved, its page stays. With unsaved changes, the dialog asks first. The IDs under Waits on and in Blocks are links. A click opens the dialog of that task, also when that task is not on the board.
- **Agent with a team** (P-138): "Agent" also offers the [members of the team](agents.md#members-of-the-team-in-the-agent-fields-p-138). The runs, the reviewers and the conversation of the card name the member, with the CLI.
- **Reviewers** (P-142, G-191, `app/reviewer_picker.rs`): below "Agent". It always shows, also when all the steps of the workflow are off. A button opens a menu that stays open while you check the boxes: "Project default", then the reviewers of the project, then the active members of the team. The button shows "Project default", the names, or "No reviewer". Under the button, "Project default" has the names that review now, or "No review". "No reviewer" tells that the card waits for you in Review.
  - With no choice, the reviewers of the project are checked when the step "Reviewer" is on. When the step is off, they are not checked.
  - All the reviewers of the project saves "all", also the new ones. A smaller set saves the list. No box saves "no reviewer". "Project default" removes the choice.
  - A member that already reviews through a checked reviewer of the project is disabled: `Ana · reviews as Security`.
  - Each change saves at once and has Undo. More than 8 reviewers gives the error of the core.
  - Warnings come from `Service::card_reviewers` and do not stop the choice: the member of the card can review their own work, the limit of runs is too small for one round, or a request for changes does not go back to an agent.
  - For a card in `review`, a line tells that a change applies to the next review round (P-143).
- **Steps**: one checkbox for each step, a field and "Add" for a new step, and an "×" button to remove a step. `Enter` in the step field adds the step. The changes save with "Save"; the GUI sends the whole list.
- **Workflow** (G-103): the runs of the card, newest first, with the rule, the agent, the state, the reason and the age. "Log" opens the output of a headless run. "Stop" stops an active run. "Start now" starts a run that waits for a usage limit (P-56). "Continue" starts a failed run again in the same conversation and "Start over" with a new one (P-39). When the agent cannot continue, there is only "Try again". Under each run are its time, tokens and cost (P-40), and the total of the card when there is more than one run or a conversation of "Run agent" (P-52). A run whose agent started in the sandbox has the mark "Sandbox" (G-174). It shows the last start of the run, not the option of the project now.
- "Workflow", with 2 or more reviewers on a card in `review` (P-124): before the runs, one line for each reviewer with the name, the agent and the state ("to do", "working", "approved", "asked for changes" or "failed"). Each reviewer of the present round has its own last run, so "Log", "Stop" and "Try again" work on the run of that reviewer.
- **Conversation** (P-45): the last conversation of "Run agent", with the agent, the state and the age. While the agent runs in Kartaro, "Show terminal" goes to its terminal: a closed task dialog does not stop the agent. After the end, "Continue" opens the conversation again in a terminal tab of the dialog, and you write the next message.
- **Question** (G-121): when an agent waits for an answer, the answer form is the first thing in the dialog, above the title field. Activity shows the open question as "Answer it at the top".
- The actions are at the bottom, under the reply box, and do not scroll (G-121): "Save" on the left, "Comment" on the right.
- A card in `done` that can be reverted has "Revert…" after "Comment" (P-77). A card whose merge also has other cards of its plan does not have it (P-87): the page of the plan has "Revert plan…" (P-94). It opens the [revert dialog](#revert-dialog-p-77). The dialog reads this when it loads or reloads its card.
- "Save" saves title, tags, waits on, parent, description and steps. It shows only when one of these fields has a change, with the text "Unsaved changes" (G-136). `Enter` in a one-line field also saves.
- "Delete…" is the last item of the "…" menu (G-136). A question then opens over the dialog: `Delete api#3?` with "Cancel" and "Delete" (G-162). For a parent, the question has the number of its subtasks: the subtasks go too. After "Delete", the dialog closes.
- A task in `review` has "Request changes" and "Approve" after "Comment" (G-31). `Shift+R` and `Shift+A` do the same when the focus is not in a field (G-136). "Approve" is the one button with the accent color; "Save" has only a border (G-121). "Approve" moves the task to `done` and closes the dialog. "Request changes" requires a comment, or a line note of the human added since the task entered `review` (G-81). It saves the comment and moves the task to `todo` in one transaction. The move clears the owner; the agent reads the reason in `get_task`. Without a comment and a line note, the toast is `Enter a comment or add a line note, then select Request changes.` Both use `Service::update_task` with `Actor::Human`.
- **Timeline** (G-190): before "Activity", the chart of the [timeline of a plan](agents.md) with only this card. It shows when the card started. The first row has all the phases of the card, and a diamond at its last Done when the card was delivered. Then one row for each phase that the card had, in the order Doing, Awaiting human and Review, so each round of review shows. The legend, the tooltips, the line "Now" and the scales "Fit | Hour | Day | Week" are those of the chart. The scale of the dialog is its own and stays only in memory. The chart has the height of its rows and does not take the vertical scroll of the dialog. Kartaro reads it when the dialog reads the card.
- **Activity**: one timeline with an avatar for each entry on a vertical line (G-78). The entries are the changes from `update_task`, the lines of the work log and the comments, in the order of the events, oldest first (G-84). The first line tells who created the task and when. Each entry has the avatar of the author and the age. The author of a comment or of a log line uses the same mark as the owner (G-130). A change line has the format `status todo→doing by claude · 2h ago`. A log line has the chip, the word "logged", the age and the text. A question has an orange avatar. The text of a note and of a question renders Markdown and task references are links (G-27). A `note` comment shows "Edit" and "Delete" on hover. "Edit" shows an input with "Save" and "Cancel". "Delete" needs two clicks ("Click again to delete"). An edited comment shows `(edited)` next to the age. Question and answer comments do not change. A log line has no edit and no delete: the log is append-only. The GUI does not write the log; agents (MCP `log`) and the CLI (`kartaro log`) write it (P-16, G-81).
- The reply box is at the bottom of the dialog. It does not scroll with the body. "Comment" adds a comment.
- With the focus on the dialog (not in a field), `j`/`k` or the up/down arrows show the next or the previous card of the same column. Click an empty part of the dialog to move the focus out of a field.

### Code panel

![Code panel](../images/code-light.png)

When the task has a code round (M-21) or a terminal (G-90), the dialog is wide and the right panel shows (G-80). The button in the dialog title (`+a −r`, or `Terminal` when the task has no code) hides and shows it. The wide dialog has the full window height. Its two sides scroll alone: many comments in the activity do not make the right panel taller, and the panel keeps the dialog height. Drag the line between the two sides to change their width: the task side starts at 35 % of the dialog and is 360 to 900 px wide, and the right panel is at least 360 px wide (G-136). In a window less than 1200 px wide, the dialog has the tabs "Task" and "Code" in place of the two sides, and the actions stay at the bottom of the two tabs. Kartaro does not save the width.

The right panel has tabs (G-90): `Code` (when the task has a code round), then one tab for each terminal of the task (a terminal of "Run agent … In Kartaro"), with the state icon of G-88. The `+` at the end of the tab bar has one item for each agent: a click runs the agent in Kartaro for the task and selects its tab. It is disabled for a human-only or finished task. A terminal tab has a header (state, "Close") and the terminal. The terminal is the same as in the sidebar TERMINALS: closing the dialog does not stop it, and the task dialog shows it again. When the main area shows the same terminal, the main area shows `Shown in the task dialog`, because a terminal draws in one place only. The chosen tab stays when the task opens again; when its terminal is closed, the panel shows `Code`, else the first terminal, else it hides.

- Header: a button that hides or shows the file list (for the session, for more space for the diff, G-122), the round menu (`Round 2 · claude-code · 1h ago`, newest first), the source (`feat/x → main` or `3 commits`), the counts and Unified / Split. Under it, the commit chips: "All", "Since round N" when Kartaro knows the changes since the last round (P-58), and one chip for each commit (`a1b2c3d subject`). "N open notes" lists the open line notes of all the rounds; a click shows the round and the file. A new round shows when it comes. When a line note has text in edit, the round of the note stays; select the new round in the menu.
- File list: each file with its counts. A click scrolls the diff to the file. An image file shows a 72 px thumbnail with the label "image"; a click shows the image large in the place of the diff: it fits the area, with "Back to the diff", its path and `Esc` to return (G-83). A file that does not show (binary, large, lock file or past 2 MB) is dimmed with "not shown". The "Viewed" check in the file header folds the file and adds a check in the list (session only).
- Diff: syntax colors for Rust, TypeScript, TSX, JavaScript, Python, Go, TOML and Markdown.
- Line notes: only in "All". A click on the `+` of a line opens a note box with "Add note" and "Cancel". For a note on many lines, select text over the lines with the mouse, then click the `+` at the end of the selection (G-82). The lines stay selected while the note box is open. A selection of more than 50 lines gives the toast "Select at most 50 lines for one note." The note shows under the last line with `lines 10-14`; Activity shows `on <file>:10-14` and all the quoted lines. "Add note" saves the note as a comment at once (G-81). It shows under its line and in Activity, where "Edit" and "Delete" work as for other comments. A note box with text counts as an unsaved change. A note with a text moves to the new lines when you click another `+`. Add or cancel it before you show another part or round (G-168).
- "Save to memory" on a line note saves its text in the memory of the project (P-65).
- "Resolve" on a line note marks it as resolved, and "Reopen" opens it again (P-58). A resolved note is pale and shows who resolved it.
- In Activity, a line note shows `on <file>:<line> · round <n> · open` and the quoted line with a green (new side) or red (old side) bar.
- A card shows `+a −r` of the latest round.

![An image of the round, large](../images/code-image-light.png)

## New card dialog

Open it with "+" on a column (that status), "New card" in the menu of the arrow beside "Plan with agent" in the header (G-157), `n`, or the palette (status `todo`). It needs a project board.

- The same fields as the task dialog: title, description, Status, Priority, Human only, Tags, Waits on.
- **Reviewers** (P-142, G-193): the picker of the task dialog, with "Project default" at the start. The same warnings show. The author is the member that the workflow gives to a card with these tags and this priority. The card gets the choice in the transaction that creates it, so no agent starts with other reviewers. A reviewer that goes away while the dialog is open does not go to the card. If none is left, the card follows the project. When the project of the dialog changes, the choice goes back to "Project default". The quick create in a column does not have the field.
- The title is required. An error shows in the dialog.
- "Add subtask" in the task dialog opens it with the title "New subtask of `<id>`". The card goes to the project of the parent.
- "Create card" or `Enter` in a one-line field creates the card. The dialog closes and the board selects the new card.

## Merge dialog (P-34, G-108)

`crates/gui/src/app/merge.rs`; the steps are in `crates/app/src/merge.rs`. "Approve" of a card with a branch is "Approve and merge…", in the task dialog and on the card. It opens a dialog:

- The branch, the target (a menu of the local branches), and a summary: commits, files and lines, or the files with a conflict.
- The type ("Merge commit" or "Squash"), the commit message, and "Delete the branch" (on).
- "Add to queue" (P-67) approves the card and closes the dialog. The queue merges it after the cards before it.
- "Approve without merge" only moves the card. A drag to Done does the same.
- With a conflict, the main button is "Ask the agent to fix".
- When the project has a check command (P-42), the dialog shows the seconds of the check and "Stop the check". After a failure it shows the end of the output, "Ask the agent to fix" and "Merge anyway". The merge continues when the user closes the dialog.
- The other cards that have a conflict with this branch or change the same files (P-59).
- A warning when the target is not the base of the next worktrees.

Git runs on a background thread. The base branch is in Settings of the project → Workflow → Limits, when "Worktrees" is selected.

### Merge queue (P-67)

`crates/gui/src/app/merge_queue.rs`.

- "Merge" in the selection bar shows when a selected card has a branch and is in Review. The dialog has the cards, one target, the type and "Delete the branches". It tells how many selected cards are left out. The cards must be from one project.
- A card in the queue has a merge icon. Its tooltip has the place in the queue, "Merging into…", or why the card did not merge (red).
- The task dialog shows the same text with "Remove from queue".
- A notification tells when a card did not merge.

## Pull request dialog (P-92, G-164)

`crates/gui/src/app/request.rs`; the steps are in `crates/app/src/request.rs`. In a project that merges on its git server, "Approve" of a card with a branch is "Approve and open PR…" (GitHub) or "Approve and open MR…" (GitLab). After the request opens, it is "Push changes…".

- The branch on the server, the target, and the summary of the changes or the conflict.
- "Title", "Text", "Draft" and, on GitLab, "Squash the commits". The text starts with the template of the repository, the description of the card and `Closes #<n>`.
- A warning when the target is not the default branch: the issue can stay open.
- After a failed check: the end of the output and "Push anyway".
- The card shows an icon with `#12` or `!12`. It is orange when there is a problem. The tooltip has the state.
- The task dialog has the section "Pull request" or "Merge request": the state, "Send to agent" when there is a new problem, "Refresh" and "Open in the browser".
- The page of a plan with one agent opens the same dialog.

## Revert dialog (P-77)

`crates/gui/src/app/revert.rs`; the steps are in `crates/app/src/revert.rs`. "Revert…" of a card in `done` opens a dialog. Edited fields of the task dialog ask "Discard changes?" first. The dialogs of the merge, the pull request and the revert ask the same before they close with a text that you changed (G-170).

- The title "Revert api#12", the short merge commit, the target, and the counts of files and lines.
- The commit message, with the suggested text of `revert::message`, and an optional "Reason", which becomes a comment on the card.
- The card goes to Backlog. Kartaro does not push. When the project has a check command, the dialog tells that the check does not run.
- A warning with the cards that wait on this card: they can need the code, and they do not change. Another warning when older merges of the card are not reverted: only the last one is.
- With a conflict: at most 8 files and the count of the others, and "Revert" is disabled.
- When the target does not have the code any more, there is no new commit and the card only moves.

Git runs on a background thread. The revert continues and saves when the user closes the dialog. While a folder has the branch of the card open, the dialog shows `the worktree of <id> is still open; try again after it closes` and changes nothing. After success, the notice is `Reverted api#12 in main`. After an error, the card stays in `done` and the user can try again.

"Revert plan…" on the page of a plan opens the same dialog (P-94, G-166). The title is "Revert plan #14". It shows all the merge commits, the count of the cards that go to Backlog, and the cards and plans that wait on the plan. A warning shows the count of the archived cards, and tells when an archived plan comes back.
