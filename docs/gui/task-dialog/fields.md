# Task dialog: fields

Index: [task-dialog.md](../task-dialog.md).

## Task dialog

![Task dialog](../../images/task-light.png)

Open it with `Enter` or a click on a card.

- Title: status pill (icon and name in the status color, G-78), ID and name of the project.
  The "…" button in this row has "Copy reference" (`api#12`), "Copy as Markdown" (G-38) and "Open in floating window" (G-48).
  It also has "Send to reviewer" for a card in `review`, or "Send to author" for a card in `todo` or `doing`, when the rule of the workflow is on (G-145).
  A click puts a new run of the workflow in the queue and does not move the card.
  The item is disabled while a run of the card is active.
  The Markdown has the title as `# Title`; a line `ID · Status · Priority · Owner`; `Tags:` and `Waits on:` when they exist; `## Description` when the description is not empty; and `## Comments` with `- author · YYYY-MM-DD HH:MM UTC: text` for each comment.
  The export includes steps, questions, answers and the work log.
  Empty fields do not appear.
  After a copy, a toast shows "Copied".
  The same menu has "Run agent" (G-86) with one submenu for each agent: Claude Code, Codex, Antigravity CLI, Gemini CLI, OpenCode, Pi and the custom agent of Settings (G-89).
  The submenu of an agent has "In terminal", "In Kartaro" (G-87) and "Headless".
  The items are disabled for a human-only or finished task.
  A click writes a script in `runs/` of the data folder and starts the command in the linked repo folder (A-21); without a folder, the toast is `Link the repository folder first`.
  A terminal run opens a window of the terminal app.
  A Kartaro run opens a terminal with the title `<bin> <ref>` in a tab of the task dialog (G-90); it uses the "In terminal" command.
  From the card menu or the palette, the task dialog opens first.
  When the app is not installed, the toast shows the error of the launcher, for example `cannot open Ghostty: …`.
  A headless run has no window and continues after the GUI quits: the output goes to `runs/<id>-<time>.log`, the work log gets `run of <bin> started (headless), log: <path>`, and at the end `kartaro log` adds `run of <bin> ended (exit <code>), log: <path>`.
  The agent claims the task itself.
  "Run agent" in the right-click menu of a project in the sidebar (G-91) has the same submenu for each agent, with "In terminal" and "In Kartaro" only.
  The agent starts in the repo folder with no prompt: `{prompt}` and the flag in front of it go out of the command (`gemini -i {prompt}` runs `gemini`).
  A headless run needs a prompt, thus the project menu has no "Headless".
  A Kartaro run opens the terminal `<bin> <key>` in the main area.
  The same menu has "Copy prompt for" with one item per agent of the board (G-46): a click copies the prompt of the agent with `{ref}` replaced by the task reference and shows the toast "Prompt copied for pi".
- Title (large text) and description fields.
  A long title wraps, and the field grows to 6 lines, then it scrolls.
  `Enter` in the title saves.
  A title is one line: "Save" and "Create" change a line break to a space.
  The description has Edit and Preview, as a segmented control: Edit shows the input; Preview shows the rendered Markdown (headings, lists, inline code, code blocks with a background, links, emphasis).
  Code blocks have no syntax highlight.
  Links open in the browser: only `http`, `https` and `mailto` links open, in all the Markdown texts, because an agent can write a link to a local file or to an app.
  The dialog opens in Preview when the description is not empty.
  The inputs stay plain text.
  A task reference in the text (`api#12`, pattern `[a-z][a-z0-9_-]*#[0-9]+`) is a link in the style of the `Blocks` links; a click opens that task dialog.
  `#12` alone stays text (G-27).
- **Attachments**: under the description, the attached files, oldest first, with a 72 px thumbnail for images (or a file icon), the name, the size and the local path (tooltip with the full path) "Show in folder" and "Delete", which asks first (G-162).
  "Open", or a click on the thumbnail, opens the file in the app of the system.
  A type that can start a program has no "Open", only "Show in folder" (G-196).
  A paste or a drop of an image or file on the description or the comment box copies the file to `files/` and inserts `![name](../path)` for an image or `[name](../path)` for another file at the cursor in that field.
  A file larger than 10 MB shows a toast (P-19).
- **Properties**: "Agent" (P-41) shows when the project has a workflow: the agent fields (P-44), with "By the workflow" for no agent of its own.
  Each label has an icon (G-78).
  The fields, in this order:
  - Status (menu with the status icons).
  - Priority (menu: None, P0–P3; the value shows the priority bars).
  - Owner with "Release".
  - Human only (switch).
  - Tags.
  - Waits on (`api#3, api#7`).
  - Steps.
  - Plan (only for a card of a plan, G-178: a link with the number of the plan, the first line of its goal and `card 2 of 5`; the tooltip has the full goal).
  - Parent (`api#3`; only for a task with no subtasks, P-30).
  - Subtasks (only for a task with no parent: the finished count, one link with the status icon for each subtask, and "Add subtask", which opens the New card dialog for a subtask).
  - Blocks (only when tasks wait on this one).
  In `review` with the right panel open, one line shows the status, the priority, the owner and the tags, and "Show properties" shows all the fields for the session (G-136).
  The owner uses the same mark as the card, with its name (G-130).
  Status, priority, "Release" and "Human only" save at once.
  A click on the Plan link closes the dialog and opens the progress page of the plan, also for a finished or archived plan.
  If the card is in another project, the window changes to that project.
  An open terminal or draft page closes first; when the draft cannot be saved, its page stays.
  With unsaved changes, the dialog asks first.
  The IDs under Waits on and in Blocks are links.
  A click opens the dialog of that task, also when that task is not on the board.
- **Agent with a team** (P-138): "Agent" also offers the [members of the team](../agents/views.md#members-of-the-team-in-the-agent-fields-p-138).
  The runs, the reviewers and the conversation of the card name the member, with the CLI.
- **Reviewers** (P-142, G-191, `app/reviewer_picker.rs`): below "Agent".
  It always shows, also when all the steps of the workflow are off.
  A button opens a menu that stays open while you check the boxes: "Project default", then the reviewers of the project, then the active members of the team.
  The button shows "Project default", the names, or "No reviewer".
  Under the button, "Project default" has "Uses:" and the names that review now, or "No review".
  "No reviewer" tells that the card waits for you in Review.
  - With no choice, the reviewers of the project are checked when the step "Reviewer" is on.
    When the step is off, they are not checked.
  - All the reviewers of the project saves "all", also the new ones.
    A smaller set saves the list.
    No box saves "no reviewer".
    "Project default" removes the choice.
  - A member that already reviews through a checked reviewer of the project is disabled: `Ana · reviews as Security`.
  - Each change saves at once and has Undo.
    More than 8 reviewers gives the error of the core.
  - Warnings come from `Service::card_reviewers` and do not stop the choice: the member of the card can review their own work, the limit of runs is too small for one round, or a request for changes does not go back to an agent.
  - For a card in `review`, a line tells that a change applies to the next review round (P-143).
- **Steps**: one checkbox for each step, a field and "Add" for a new step, and an "×" button to remove a step.
  `Enter` in the step field adds the step.
  The changes save with "Save"; the GUI sends the whole list.
