# GUI: Page "Team"

Index: [agents.md](../agents.md).
Code: `team/` in `crates/gui/src/app/`.

## Page "Team" of a project (G-d20261229-2)

The page has the members of the project, their work, their memory and their cost ([rule 30](../../business-rules/projects/team.md)).
It is below "Conversations" in the sidebar, with no count.
The palette has "Team of `<project>`".
"All projects" has no page "Team".

- A project with no active member shows a text that tells what a team is, and "New member".
- Each active member has one card: the name, "when to use", the agent, the work of now (or "Idle"), the number of notes and the cost.
  With many works, the card shows the first one and "and 2 more".
  A click opens the page of the member.
- The time range (7 days, 30 days or All; 30 days at the start) applies to the cost and to the quality only.
- "Archived (n)" is closed at the start.
- A read occurs only at a reload, while the page is open (G-67).
  The page reads the team again when another window or a member changes it.
- `Esc` goes back one level: the form or the note in edit mode, the member, the list, the board.
- The project opens again with this page, also with the open member (G-195).

## Page of a member (`team/member.rs`)

The top has "Edit" and "Archive", or "Restore" for an archived member, whose page is read only.
The sections are:

1. "Preset": the agent, the reserve agent and the guideline.
2. "Working now".
3. "Memory".
4. "Cost and quality": all the work of the member, then the approved cards with the rule of the page "Costs" (P-66).
5. "Recent work": the last 20 works.

A click on a work opens its card, its plan, its conversation or the page "Schedules".

The name of a member opens this page from the view "Agents" and from the runs, the reviewers and the conversation in the task dialog.
A dialog with a text that is not saved asks first.
The chip on a card of the board is not a link.

## Form (`team/form.rs`, P-136)

- "New member" and "Edit" open the form on the page.
  It has the name, "when to use", the fields of the agent (P-44), the same fields for "Reserve agent" ("None: use the one of the project" by default) and the guideline.
  A line tells that changes apply to the next new conversations.
- An error of the core shows in the form, and the text stays.
- "Archive" first shows the uses of the member (cards, workflow rules, "Agents by card", reviewers, schedules) and the cards where an agent of the member runs now. That agent continues until its end (G-d20261230-5).
  With a card in the list, it also says that a card with the member as reviewer ignores the member until the restore (P-142).

## Memory (`team/memory.rs`, P-137)

- Each note has its author and its age, and the section shows the space in use of 8 KiB.
  The human adds, changes and deletes notes.
- "History" is closed at the start and shows each change: who, when, the action, the old text and the new text.
  "Copy old text" copies the old text; there is no undo.
- The memory of an archived member is read only.
- A new read keeps the text in the fields.
  If the member changes the note in edit mode, the editor tells that "Save" replaces the new text.
  If the member deletes it, the text can become a new note.
- The notes are not in "Waiting for me" and give no notification.

## Text that is not saved

A form or a note with a change asks "Discard changes?" before the page closes: with the sidebar, the palette, `Esc`, a change of project, a terminal, a plan or another member.
A dialog above the page does not ask, because the page stays.
The close of the window asks too (G-171).
