# New card, merge, pull request, revert

Index: [task-dialog.md](../task-dialog.md).

## New card dialog

Open it with "+" on a column (that status), "New card" in the menu of the arrow beside "Plan with agent" in the header (G-157), `n`, or the palette (status `todo`).
It needs a project board.

- The same fields as the task dialog: title, description, Status, Priority, Human only, Tags, Waits on.
- **Reviewers** (P-142, G-193): the picker of the task dialog, with "Project default" at the start.
  The same warnings show.
  The author is the member that the workflow gives to a card with these tags and this priority.
  The card gets the choice in the transaction that creates it, so no agent starts with other reviewers.
  A reviewer that goes away while the dialog is open does not go to the card.
  If none is left, the card follows the project.
  When the project of the dialog changes, the choice goes back to "Project default".
  The quick create in a column does not have the field.
- The title is required.
  An error shows in the dialog.
- "Add subtask" in the task dialog opens it with the title "New subtask of `<id>`".
  The card goes to the project of the parent.
- "Create card" or `Enter` in a one-line field creates the card.
  The dialog closes and the board selects the new card.

## Merge dialog (P-34, G-108)

`crates/gui/src/app/merge.rs`.
"Approve" of a card with a branch is "Approve and merge…", in the task dialog and on the card.
It opens a dialog:

- The branch, the target (a menu of the local branches), and a summary: commits, files and lines, or the files with a conflict.
  For a plan, a warning shows when the final review is not approved (P-154).
  The human can continue anyway.
- The type ("Merge commit" or "Squash"), the commit message, and "Delete the branch".
  The type and the deletion start with the options of the project (P-d20261231-2).
  A revert card or a merge card has only its own target, and a merge card does not show the type (P-d20261231).
- "Add to queue" (P-67) approves the card and closes the dialog.
  The queue merges it after the cards before it.
- "Approve without merge" only moves the card.
  A drag to Done does the same.
  For a card of a plan with a shared branch, both add the card to the merge queue instead, and the target is the plan branch (P-149, P-152).
  This card does not open the merge dialog or the pull request dialog.
- With a conflict, the main button is "Ask the agent to fix".
- When the project has a check command (P-42), the dialog shows the seconds of the check and "Stop the check".
  After a failure it shows the end of the output, "Ask the agent to fix" and "Merge anyway".
  The merge continues when the user closes the dialog.
- The other cards that have a conflict with this branch or change the same files (P-59).
- A warning when the target is not the base of the next worktrees.

Git runs on a background thread.
The base branch, the merge method and the deletion of the branch are in Settings of the project → Workflow → Limits, when "Worktrees" is selected.

### Merge queue (P-67)

`crates/gui/src/app/merge_queue.rs`.

- "Merge" in the selection bar shows when a selected card has a branch and is in Review.
  The dialog has the cards, one target, the type and "Delete the branches".
  It tells how many selected cards are left out.
  The cards must be from one project.
- In a plan with a shared branch, each card of the plan uses its plan branch as the target and a merge commit (P-149, P-152).
  The other cards use the target and the type that you selected.
- A card in the queue has a merge icon.
  Its tooltip has the place in the queue, "Merging into…", or why the card did not merge (red).
- The task dialog shows the same text with "Remove from queue".
- A notification tells when a card did not merge.

## Merge branches dialog (P-d20261231, G-d20261231)

`crates/gui/src/app/merge_branches.rs`.
Open it with "Merge branches…" in the menu of the arrow beside "Plan with agent", or with the palette.
It makes a [merge card](../../business-rules/code/merge-card.md).

- The source and the target: menus of the local branches.
  The first target is the base branch of the project.
  The first source is the open branch of the repository, when it is not the target.
- "Delete the source branch after the merge" (off).
- "Create card" makes the card in `todo`.
  An error shows in the dialog.
- A note tells if the workflow starts the agent.
- With no repository folder, the settings of the project open.
  Without "Worktrees", an error tells where to select it, and the dialog does not open.

## Pull request dialog (P-92, G-164)

`crates/gui/src/app/request.rs`.
In a project that merges on its git server, "Approve" of a card with a branch is "Approve and open PR…" (GitHub) or "Approve and open MR…" (GitLab).
After the request opens, it is "Push changes…".

- The branch on the server, the target, and the summary of the changes or the conflict.
  For a plan, a warning shows when the final review is not approved (P-154).
  The human can continue anyway.
- "Title", "Text", "Draft" and, on GitLab, "Squash the commits".
  The text starts with the template of the repository, the description of the card and `Closes #<n>`.
- A warning when the target is not the default branch: the issue can stay open.
- After a failed check: the end of the output and "Push anyway".
- The card shows an icon with `#12` or `!12`.
  It is orange when there is a problem.
  The tooltip has the state.
- The task dialog has the section "Pull request" or "Merge request": the state, "Send to agent" when there is a new problem, "Refresh" and "Open in the browser".
- The page of a plan with one agent opens the same dialog.
- A card of a plan with a shared branch has no pull request or merge request.
  It goes to the merge queue (P-149, P-152).

## Revert dialog (P-77)

`crates/gui/src/app/revert.rs`.
"Revert…" of a card in `done` opens a dialog.
Edited fields of the task dialog ask "Discard changes?" first.
The dialogs of the merge, the pull request and the revert ask the same before they close with a text that you changed (G-170).
For a card of a plan with a shared branch, the target is the plan branch (P-149, P-152).
When the merge already has other cards of the plan, Service tells to revert the plan.
"Revert plan…" shows on the progress page when the plan can revert (P-152).

- The title "Revert api#12", the short merge commit, the target, and the counts of files and lines.
- The commit message, with the suggested text of `revert::message`, and an optional "Reason", which becomes a comment on the card.
- The card goes to Backlog.
  Kartaro does not push.
  When the project has a check command, the dialog tells that the check does not run.
- A warning with the cards that wait on this card: they can need the code, and they do not change.
  Another warning when older merges of the card are not reverted: only the last one is.
- With a conflict: at most 8 files and the count of the others. "Send to agent" replaces "Revert" and the commit message.
  It makes a card whose agent reverts and resolves the conflict (P-d20261230-3). The notice is `api#40 reverts api#12`.
- When the target does not have the code any more, there is no new commit and the card only moves.
- The card of the final review of a plan has no merge, pull request or revert action (P-154).
  In its task dialog, "Plan" says "final review", and the card shows no queue or pull request section.

Git runs on a background thread.
The revert continues and saves when the user closes the dialog.
While a folder has the branch of the card open, the dialog shows `the worktree of <id> is still open; try again after it closes` and changes nothing.
After success, the notice is `Reverted api#12 in main`.
After an error, the card stays in `done` and the user can try again.

"Revert plan…" on the page of a plan opens the same dialog (P-94, G-166).
The title is "Revert plan #14".
It shows all the merge commits, the count of the cards that go to Backlog, and the cards and plans that wait on the plan.
A warning shows the count of the archived cards, and tells when an archived plan comes back.
