# Window, sidebar, project switcher

Index: [layout.md](../layout.md).

## Layout

```
┌──────────┬────────────────────────────────────────────────────┐
│ ● ● ●    │ API               [Filter…] [Plan with agent ▾] ⌘K │
│ Kartaro  ├───────┬──────┬───────┬──────────┬──────┬──────┬────┤
│ Waiting 2│Backlog│ Todo │ Doing │ Awaiting │Review│ Done │Clos│
│ Projects │ cards │      │       │  human   │      │      │ed  │
│ + New    │       │      │       │          │      │      │    │
│ Settings │       │      │       │          │      │      │    │
└──────────┴───────┴──────┴───────┴──────────┴──────┴──────┴────┘
```

- **Title bar**: integrated (G-10).
  The macOS window buttons sit on the sidebar.
  The header row moves the window.
- **Header**: the icon and the name of the view (the sidebar shows the project, G-159), the search box (with the `/` key hint when it is empty), the bookmark menu of the saved filters, the "Member" menu (G-189, only on the board of a project with active members), the "Group" menu, "Plan with agent" with an arrow that opens a menu with "New card" (G-157), the pause button, "⌘K" as a key cap and the bell with a bubble that shows the count of unread activity (G-78).
  In a project the pause button sits left of "⌘K": it shows the `Pause` icon when the agents run and the `Play` icon when the project is paused, with the tooltip "Pause agents" or "Resume agents" (P-14).
  With the caret right after a prefix (for example `tag:` or `status:`), the search box shows up to 8 matching values under it (G-35, [search.md](../../search.md#autocomplete)).
  `↑`/`↓` move in the list, `Tab` or `Enter` complete the value and add a space, `Esc` closes the list (a second `Esc` clears the focus).
  With terms in the filter, a row under the header shows one chip per term with an `×` that removes the term, and a count next to the search box shows `"<filtered> of <total> cards"` (G-36).
  The total is the cards of the view without the filter.
- **"Filter by member" menu** (G-189): it has the active members of the project, with a mark on the selected ones, and "All members", which clears the selection.
  A click selects or removes one member.
  The selection is the text of the search box: one group such as `member:Ana OR member:"Ana Maria"`.
  The other terms do not change.
  When you type or remove the term, the menu shows the new selection.
  A negated term and a term in an `OR` group with other terms are not a selection.
  When the text has more than one group of `member:` terms, a menu click makes them one group.
  The button shows "Filter by member" ("Member" in a narrow window), the name of the member (short when it is long) or, for example, "2 members".
  A member with `"` in the name is not in the menu, because the search syntax cannot write it.
  The menu is not in "All projects", a saved filter, "Waiting for me", "To review" or a project with no active member; the typed term works there.
  See [search.md](../../search.md).
- **Sidebar** (220 px, G-159): it shows one project.
  From the top:
  - The **project switcher**: the mark and the name of the project.
    The mark is a square with a gradient of the project color, with the icon of the project or the first letter of its key.
    A paused project shows a `Pause` icon.
    The "+N other" pill in the question color is the number of things that wait for you in the **other** projects: open questions, plans, notes of the memory and terminals that rang the bell.
  - "Getting started", until the user closes the guide (G-155).
  - The pages of the project: "Board" with the count of the open cards, "Plans" with the plans that are not finished, "Conversations" with a dot when an answer is not seen, and no count (G-175), "Team" with no count, "Schedules" with the schedules that are on, and "Costs".
  - "Waiting for me" with the count of what waits for you in the question color (G-64), "To review" with the cards in Review (G-135), "My tasks" and "Agents" (G-110).
    In a project they show only that project.
  - FILTERS: one item for each saved filter with its count (G-85).
  - TERMINALS: the open terminals of the project and "New terminal" (G-87).
  - "Project settings" (G-102) and "Settings" at the bottom.
  - The counts are pills (G-78).
    The active item has an accent tint and a bar on the left.
- **All projects** (G-159): the first item of the switcher.
  The sidebar then has "Overview", "Waiting for me", "To review", "My tasks", "Agents", the filters and the terminals of all the projects, and no pages.
  It opens with "Overview" ([overview.md](overview.md)).
- **Project switcher** (G-159): a click on the project, or `p`, opens a panel with the focus in "Find a project".
  It has "All projects", the projects that are not archived and "New project".
  Each project shows what waits for you, its cards in Review and its number key (`Ctrl+1` to `Ctrl+9`, `⌘1` to `⌘9` on macOS).
  The number keys use the order of the panel with no search.
  A project opens with the page that it had when you left it (G-195): a conversation, a plan, a terminal, Team, Schedules, Costs or a view such as "To review".
  The first time, or when that page does not exist anymore, it opens with its board (or with the list, for a plan or a conversation that is gone from its page).
  The number of the open project shows its board.
  Each window has its own memory, and Kartaro keeps it only while it runs.
  `Esc` or a click outside closes the panel.
  A right click on a project opens a menu (G-62): "Open in new window" (G-158), "Settings…" (G-102), "Rename…", "Pin" or "Unpin", "Move to group" (each group, "New group…", "No group"), "Plan with agent…" (P-35), "Run agent" (G-91), "Icon" (Letter and the 12 icons), "Color" (From key and the 8 colors) and "Delete project…" (G-93).

![Project switcher](../../images/switcher-dark.png)
