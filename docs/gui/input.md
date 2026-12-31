# GUI: Mouse, keyboard and commands

Index: [gui.md](../gui.md).

## Mouse

The user can do all work with the mouse.
The keyboard and the palette are shortcuts.

| Work | Control |
|---|---|
| Change the project | The project at the top of the sidebar, then a project or "All projects" (G-159). |
| Create a project | "New project" in the project switcher: type the name (the key comes from the name), then "Create project". |
| Link a repository | "Choose folder…" in the New project dialog, or Settings → "Link repository folder…": the folder dialog of the system. The GUI links the git remote of that folder (or `path:<folder>` when it has no remote). |
| Let agents finish tasks | Settings → "Agents can finish" switch. |
| Set the WIP limit | Settings → "WIP limit for doing" number, then "Save". 0 = no limit. |
| Change the theme | Settings → Light / Dark / System. |
| Show the views | Sidebar "Waiting for me" or "My tasks"; the palette has "Go to Waiting for me" and "Go to My tasks". |
| Change the "My tasks" query | Settings → "My tasks" query field, then "Save". |
| Set the Quick add shortcut | Settings → "Quick add" shortcut field, then "Save". |
| Add a card | "+" on a column, or "New card" in the menu of the arrow beside "Plan with agent": the New card dialog. |
| Merge a branch into another | "Merge branches…" in the menu of the arrow beside "Plan with agent": the Merge branches dialog. |
| Open a task | Click the card (a plain click also clears the selection). |
| See the activity of the agents | Bell in the header, to the right of `⌘K`. |
| Select several cards | Cmd-click a card to add or remove it. Shift-click a card selects the range in the column from the cursor. Press `x` to add or remove the focused card. `Esc` or "×" in the selection bar clears the selection. |
| Batch actions | Header selection bar: "Move to", "Tag", "Priority", "Delete" (asks first), "×" to clear. Drag a selected card to move all selected cards. |
| Move a task | Drag the card, or the Status menu in the task dialog. |
| Release a task | "Release" next to the owner in the task dialog. |
| Edit a task | Task dialog fields, then "Save". |
| Open the plan of a card | Click the plan mark (`#21`) of the card. It does not open the task or change the selected card (G-179). A batch selection clears, because the board is no longer on the screen. |
| Filter by tag or priority | Click a tag or the priority of a card: the filter box gets `tag:<tag>` or `priority:P<n>`, or loses the term when it is already there (G-33). |
| Approve a review task | Task dialog "Approve", or the check button on the card (hover or selected). The task goes to Done. A card of a plan with a shared branch goes to the merge queue and the target is the plan branch (P-149, P-152). |
| Request changes on a review task | Enter a comment in the task dialog. Select "Request changes" to save the comment and move the task to Todo. |
| Priority, human only | Priority menu and "Human only" switch. They save at once. |
| Delete a task | Task dialog "…" menu, "Delete…", then "Delete" in the question (G-162). |
| Answer a question | The form in the feed "Waiting for me", in the task dialog, or in Activity: options, "Other answer…", then "Send answer". |
| Comment | The text area at the bottom, then "Comment". |
| Close a dialog | "×" at the top, `Esc` or a click outside. |
| Close an error | "×" on the toast. |

### Selection

Cmd-click a card to add or remove it from the batch selection.
Shift-click a card selects the range in that column from the cursor to the clicked card.
The key `x` adds or removes the focused card.
`Esc` or the "×" button of the selection bar clears the selection.
A plain click clears the selection and opens the task.

![Selection bar](../images/select-light.png)

A selected card has a blue border and a check mark.
While there is a selection, the header shows the selection bar: "N selected", "Move to" (status menu), "Tag", "Priority" (None, P0–P3), "Delete" and "×".
The search box and "Plan with agent" hide while the selection is active.

- **Move to** moves all selected cards to the end of the column of the status.
  A drag of a selected card moves all selected cards as one block to the drop place, in board order.
  The drop clears the selection.
- **Tag** opens a dialog with one tag field and "Add tag" / "Remove tag".
  It adds the tag to or removes the tag from all selected cards.
  Each card is one `Service::toggle_tag` transaction, so an edit of the tags of an agent at the same time is not lost.
  The input stays plain text.
- **Priority** sets the priority of all selected cards.
- **Delete** asks `Delete N cards?` (G-162).
  Then it deletes the selected cards.
- Each card of a batch is one `Service::update_task` or `delete_task` call with `Actor::Human`: one transaction and one event per card (A-03).
  A batch action is not atomic as a whole.
  One `cmd-z` reverts the last batch move or field edit.
  It skips cards that changed since the batch.

## Keyboard

| Key | Action |
|---|---|
| `h` `j` `k` `l` or arrows | Move the selection. |
| `Enter` | Open the task dialog. |
| `n` | Open the New card dialog (status `todo`). |
| `/` | Focus the search box. |
| `m` | Palette with "Move to ..." commands. |
| `i` | Show "Waiting for me". |
| `r` | Show "To review" (G-135). |
| `u` | Show "My tasks". |
| `a` | Show "Agents". |
| `p` | Open the project switcher. `Enter` opens the first match (G-159). |
| `cmd-1` … `cmd-9` | Open a project with its last page, in the order of the switcher (G-195). The number of the open project shows its board. They do nothing when a dialog is open (G-159). |
| `Shift+A` | Approve the selected card in Review (G-135). For a card of a plan with a shared branch, it adds the card to the merge queue (P-149, P-152). |
| `Shift+R` | Request changes for the selected card in Review: it opens the dialog with the focus in the comment box. |
| `cmd-z` | Undo the last human change of a card (move or field edit). |
| `x` | Add or remove the focused card from the batch selection. |
| `cmd-k` | Command palette. |
| `?` or `cmd-/` | Keyboard shortcuts dialog. |
| `cmd-=`, `cmd--`, `cmd-0` | Zoom in, zoom out, normal size (G-98). |
| `Esc` | Close the palette or the dialog, or clear the batch selection. |
| `cmd-q` | Quit. With running terminals, a dialog asks first (G-87). |

In the "Waiting for me" feed, the keys of the cards have no effect: the arrows, `Enter`, `m` and `x`.
In "All projects", `n` shows the toast "select a project first" (G-64).

`?` or `cmd-/` opens the "Keyboard shortcuts" dialog.
It has four sections: Board, Task dialog (`j`/`k` or the arrows show the next or the previous card, `Shift+A` approves, `Shift+R` requests changes), Palette (`up`/`down` and `Enter`) and General.
The palette also has the item "Keyboard shortcuts".
`Esc` closes the dialog.

![Keyboard shortcuts dialog](../images/help-light.png)

## Command palette

Type to filter.
`up`/`down` select, `Enter` runs.
A click outside the palette closes it.
The list scrolls, and it has a title for each group: the selected card, "Go to", "Create", "Project" and "App" (G-132).

From 2 characters, the group "Cards" shows up to 8 cards of all the projects that match the text.
An ID, for example `api#12`, finds that card.
`Enter` opens it.

- Move the selected card to a status.
- Release the card (move to `todo`, clear the owner).
- Toggle human-only.
- Set or clear the priority.

The palette does not show a command that changes nothing: the current status, the current priority, or "Release" for a card with no owner.
- Switch project (opens the project switcher), and Go to All projects, which opens "Overview" (G-159, G-d20261229-3).
- Go to a project, to "Waiting for me", to "To review", to "My tasks" or to "Agents".
- Open view `<name>` and Apply filter `<name>` for each saved filter (G-85).
- Run agent: `<CLI> in terminal`, `<CLI> in Kartaro` or `<CLI> headless` for the selected card (G-86, G-87).
- New terminal, and Go to terminal `<name>` for each open terminal (G-87).
- Move project up / Move project down (the current project, in its section of the switcher).
- Plan with agent in `<project>` (P-35).
- Plans of `<project>` (P-38), and Settings of `<project>` (G-102).
- Conversations of `<project>`, and New conversation in `<project>` (P-89).
- Schedules of `<project>`, and New schedule in `<project>` (P-47).
- Merge branches in `<project>` (P-d20261231).
- New card.
- Undo last change.
- Toggle `agents_can_finish` of the current project.
- Pause agents in `<project>` or Resume agents in `<project>` (the current project).
- Theme: Light, Dark or System.
- Settings.

![Command palette](../images/palette-light.png)

## Drag and drop

- Drag a card to another column or to a new place in the same column.
- A drop on a card puts the dragged card before it.
  A line above the card shows the drop place.
- A drop on the empty part of a column moves the card to that column.
- The new `position` is the middle value between the neighbours.
- Drag a project row in the project switcher to reorder the projects.
  A drop on a row puts the project before it.
  A drop below the last project moves it to the end.
  Archived projects do not count in the order.

## Undo

`cmd-z` or "Undo last change" in the palette reverts the last human change of a card: a move (status and position) or a field edit (title, description, tags, priority, waits on, human-only).
The stack keeps all changes of the session, newest last.
Each undo is a normal `Service::update_task` with `Actor::Human` and records an event.

An undo runs only when the card still has the values that the change set.
If an agent moved the card or changed the same field since, the undo does nothing and shows "api#12 moved since; nothing to undo" (or "changed since").
A move undo shows "Moved back api#12 to Todo"; an edit undo shows "Restored api#12".

## Quick add

The global shortcut from `[gui] quick_add_shortcut` opens a small window in the style of the answer window (G-28).
It has a title field, a project selector and an "Add" button.
`Enter` or "Add" makes the card in the project and closes the window.
The new card has the status `backlog`.
`Esc` or a click outside of the window closes it without a card.

![Quick add window](../images/quick-add-light.png)

The default project is the current project.
The selector shows the name of each project and changes it for this window.
An error shows in the window and the window stays open.
The shortcut is off by default.
Settings → "Quick add" sets it.
The field shows the keys as key caps (for example ⌘ ⇧ K).
A click on the field starts the record: the field shows "Press the keys…" and the next key combination with cmd, ctrl or alt becomes the shortcut.
`Esc` cancels the record.
`Backspace` clears the shortcut.
"Clear" turns it off (G-57).
