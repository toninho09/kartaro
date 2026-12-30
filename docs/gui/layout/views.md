# Projects and views

Index: [layout.md](../layout.md).

## Layout: projects and views

- **Organize the projects** (G-93): in the switcher the field "Find a project" filters the projects by name or key (no case).
  With text, a section with no match hides and a collapsed group shows its matches.
  `Enter` opens the first match; the `×` clears the field.
  The projects show in sections: PINNED (only when a project is pinned), one section for each group, then PROJECTS (the projects with no group).
  A pinned project leaves its group while it is pinned.
  The header of a group has a chevron, the name and the count of its projects; a click opens or closes the group.
  A right click on the header opens "Rename…", "Move up", "Move down" and "Delete group" (its projects go to PROJECTS).
  A drop of a project on a section header puts the project in that section; a drop on a group or on PROJECTS also unpins it.
  A drop on a project row reorders the projects and puts the dragged project in the section of the row.
  In a section, the projects keep the order of the board.
  The pins and the groups are in `config.toml`: `[gui] pinned = ["api"]` and `[[gui.groups]]` with `name`, `projects` (keys) and `collapsed`.
  A group name cannot be empty and is unique (`the group name cannot be empty`, `a group with the name '<name>' exists`).
  A key of an archived or deleted project does not show.
  A long list scrolls.
- **Open in new window** (G-158): the project menu opens the project in an extra window, see [Board windows](../system/windows-notifications.md#board-windows).
- **Settings of a project** (G-102): "Settings…" in the project menu opens the dialog "Settings of <name>".
  It has the pages Project, Workflow, Budget, Memory and Columns of Settings, for the project of the menu.
  The board does not change.
- **Delete project** (G-93): "Delete project…" in the project menu or in Settings → Project opens a dialog: `Delete project <name>?`, the count of tasks (`N tasks, their comments and their files go away. This cannot be undone.`) and `Type <key> to confirm.` with a field.
  The "Delete project" button is enabled only when the field text is the key.
  The delete removes the project, its tasks and their files (`Service::delete_project` with `force`), and removes the key from the pins, the groups and the columns of `config.toml`.
  When the deleted project was open, the view goes to the first project.
- **Waiting for me**: a feed of the open questions of the agents in all projects (G-64).
  Only the cards in `awaiting_human` with a question that has no answer are in the feed.
  The order is: terminals that rang the bell, questions, plans, notes of the memory (G-d20261230-2).
  A question in the conversation of a planner or of a reviewer shows only in the item of its plan (P-d20261230-12).
  The newest question is first.
  Each item shows the reference, the project, the agent, the age of the question, the title of the card, the description of the card (Markdown; a long one is collapsed, with "Show more" and "Show less") and the answer form, the same form as the task dialog ([Answer form](../task-dialog/fields.md#task-dialog)).
  **Send answer** writes the answer and the item leaves the feed.
  A click on the title opens the task dialog.
  The search box filters the feed by the card (title, tags, status and the other card fields, not the text of the question).
  The feed is a centered column, at most 760 px wide (G-78).
  The feed has no columns, no "Group by" menu and no "New card" button.
  When no question is open, the feed shows "All clear" and "No question waits for you." under a green check.

![Waiting for me feed](../../images/waiting-light.png)
- **To review** (G-135): the cards in Review of all projects in one list, the oldest first.
  Each row shows the reference, the title, the size of the code, "check passed" when the check of the project passed (else "check pending" or why the check did not pass, P-d20261229-2), the project, the agent, the age in Review, "Request changes" and "Approve".
  The buttons do the same as in the task dialog: "Approve" opens the merge dialog when the workflow made a branch for the card.
  For a card of a plan with a shared branch, "Approve" adds the card to the merge queue and the target is the plan branch (P-149, P-152).
  The card of the final review of a plan (P-154) goes to Done when you approve it.
  It has no merge, pull request or revert action.
  The cursor keys, `Enter`, `Shift+A`, `Shift+R` and the search box work as on the board.
  When the reviewer agent approved the card, the line of the code starts with the seal of the board card and "Approved by <agent>" in green (G-149).
  The rule is the one of G-138.
  A card with no approval shows nothing more.
  With 2 or more reviewers (P-124), the line shows "1 of 3 approved" until all of them approve, then the count, the seal and "Approved by <names of the reviewers>".
  With no card, the view shows "Nothing to review".

![To review](../../images/review-light.png)
- **My tasks**: the tasks of the project, or of all projects, that match `[gui] my_tasks_query` (default: `is:human is:open`).
  The sidebar shows the count.
  An empty query hides the view: no cards and no count.
- **Agents** (G-110): the agents of the project, or of all projects, see [Agents view](../agents/views.md#agents-view-g-110).
  The sidebar shows the number of agents at work, and a red dot when a run failed.
- **Saved filters** (G-85): `[[gui.views]]` in `config.toml`, each with `name` and `query`.
  Each saved filter is a view in the sidebar, as "My tasks".
  The list is the same in each project, and the cards are of the open project (G-159).
  "All projects" shows the cards of all projects.
  The item shows the name, with the count of its tasks and the query as tooltip.
  A right click on the item opens a menu: "Edit…" (a dialog with the name and the query) and "Delete", which asks first (G-162).
  The bookmark button next to the search box opens a menu: "Save current filter…" (a dialog that asks the name; disabled when the search box is empty) and one item for each saved filter.
  A click on an item puts its query in the search box of the current board.
  The name cannot be empty and is unique (`the filter name cannot be empty`, `a filter with the name '<name>' exists`).
