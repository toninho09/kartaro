# Dialogs and New project

Index: [settings.md](../settings.md).

## Dialogs

The task, "New card", "Settings" and "New project" open as modal dialogs over the board (G-13, G-14).

- Only one dialog shows at a time.
  A new dialog closes the open dialog first.
  The questions before a delete, before the stop of a terminal and before the quit are different: they open over the open dialog, which keeps its fields (G-162, G-168).
  `Enter` in a field does not close a dialog, unless the field has an action that closes it (G-168).
  Settings shows "Discard changes?" before it closes with a text that is not saved (G-171).
  The palette does not open while a dialog shows.
- `Esc`, the close button or a click outside closes a dialog.
  A closed dialog does not save its fields; click "Save" first to keep the changes.
  When an agent changed the same field at the same time, "Save" replaces its text with no message (P-49).
  When a field is edited, the dialog asks first (G-37).
- When a field differs from its loaded value, the dialog does not close at once (G-37).
  The task dialog fields are title, description, tags, `waits_on` and steps.
  Text in the reply box, in the log box, in the field of a new step or in a comment in edit also counts.
  The "New card" dialog shows the question only when the title or the description has text, "New project" only when the name or the key has text, and "Plan with agent…" only when the goal has text.
  "Approve" closes the task dialog, so it asks too.
  A field edit is a difference from the loaded value; the immediate property changes (status, priority, owner, human only) are not fields here.
  When an agent changes a field that you did not edit, the open dialog shows the new value.
  A field with your edit keeps your text.
- The question is a "Discard changes?" layer inside the same dialog, with "Discard" and "Keep editing".
  "Keep editing" is the default button and `Enter` keeps editing.
  `Esc` closes the layer and keeps editing.
  "Discard" closes the dialog and drops the fields.
  The `Cancel` button of the "New card" dialog uses the same rule.
- With edited fields, `j`/`k` or the up/down arrows show the same layer before they show another card of the column.
  "Discard" shows the other card at the new selection.

### Import issues (G-165)

`crates/gui/src/app/issues.rs`.
"Import issues…" is in the menu of a project and in the palette, only when Kartaro knows the git server of the project: from its settings, or from a remote on `github.com` or `gitlab.com`.
The dialog lists the open issues of the git server, page by page, with the filters "Search", "Label", "Assignee" and "Milestone".
A click on an issue shows its text.
An issue that has a card shows the ID of the card.
"Import" makes the cards in Backlog (P-91).
When the read fails, the dialog shows a short text with the repository path, and the tooltip has the error of the server.

### New project

Sidebar "New project", the guide "Getting started" (G-155) or the empty state button opens it.

- **Name**: required.
  It shows in the sidebar.
- **Key**: the GUI makes it from the name (`key_from_name` in `crates/core/src/model.rs`): lowercase ASCII words joined with `-`, accents removed.
  For example "Public API Gateway" gives `public-api-gateway`.
  The user can change it.
  After a change, the key does not follow the name.
  When the user clears the key, it follows the name again.
  Task IDs use the key, for example `public-api-gateway#12`.
- **Repository folder** (optional, G-96): "Choose folder…" opens the folder dialog of the system.
  The name of the folder fills the name and the key, when the user did not type a different name (G-141).
  "Create project" creates the project and links the folder in one transaction, with the same rule as Settings → "Link repository folder…".
  When the link fails (for example the repository is in another project), the GUI creates no project and shows the error.
- **Folder with no git** (G-173): when the folder has no git or no commits, a warning below it tells that the agents work in the folder, one at a time, with no diff, merge or revert.
  "Initialize repository" makes the first commit ([rules](../../business-rules/projects/services.md#27-first-commit-of-a-folder)).
  - With no file for the commit, Kartaro makes an empty commit at once.
  - With files, the dialog shows them in place of the form: the alerts on top (possible secret, large file, generated folder), then the number of files and the list, with "Back" and "Create first commit".
    The list draws 200 files and tells how many more there are.
    The alert area and the list scroll.
    The alerts do not stop the commit.
    "Back" changes nothing, and the next "Initialize repository" reads the folder again.
  - When the files changed before the commit, the dialog shows the new list and asks again.
  - A refused folder or a git error shows below the button.
    "Create project" then creates the project with no git.
  - After the commit, the warning goes away and the fields keep their text.
    During `git init` and the commit, "Create project", "Clear" and "Choose folder…" are disabled.
    "Clear", another folder and a new dialog remove the warning, the list and the error.
- **How the agents work** (G-152): "Off", "Assisted" or "Automatic" (P-84).
  None is selected at the start, and the project needs one: `Select how the agents work.`.
  Notes below tell that no agent CLI is installed, that the repository is not linked, or, for "Automatic", that the code merges with no look of a human and that the cost has no limit.
  "Automatic" also has a checkbox that turns on "Skip permissions" (P-79) for the agents that need it.
  It is off at the start.
- `Enter` in a field or "Create project" creates the project, closes the dialog and shows the new board.
  From the guide, the guide stays.
  An error (for example a key that exists) shows in the dialog.
