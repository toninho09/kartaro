# Views of the agents

Index: [agents.md](../agents.md).

## Members of the team in the agent fields (P-138)

`app/agent_picker.rs` and `app/members.rs`.
A project with no team looks as before.

- The menu of the agent fields shows the empty choice (when there is one), then the active members (`Ana · Claude Code`), then the CLIs.
  These places have it: the agent of a card, the stages and the reviewers, "Agents by card", the schedules (card and agent) and a new conversation and the plan dialog (the planner).
  The reserve agent, Settings → Agents and the page "Team" do not.
- With a member, the fields of the profile, the model and the effort are hidden.
  A short text shows the preset: the CLI, then the profile, the model and the effort.
- The members are in memory and a reload reads them.
  The render runs no SQL (G-67).
- The warning "Ana can review their own work." shows below the reviewers when a member reviews (the stage is on) and is also the author of the stage "Author" or of a row of "Agents by card".
  The same warning shows below the agent of a card whose member reviews.
  It does not stop a save.
- A member shows by name with the CLI as the second text: on the card (a chip, the tooltip has the CLI), in the runs and the reviewers of the task dialog, in the view "Agents", in the conversations, and in the list and the calendar of the schedules.
  An old run of an archived member keeps the name.
  In the view "Agents" and in the task dialog, the name opens the [page of the member](team.md).
  With the reserve agent, the CLI is the one that works.
  A past start in the calendar has the member of its run, also a run that creates a card; when an entry has many runs, it is the run that gives the state.
- "Run agent" of a card with a member runs as the member when the CLI is the one of the member (P-133).

## Sync with agents

See [architecture.md](../../architecture/runtime.md#change-detection).
The GUI waits for a change of the database (A-24) and reloads the projects, the menu bar item, the counts, the activity, and the open task.
After a write, the GUI changes only the cards of the tasks in the events of the write, of the tasks that wait on them and of their parents (G-142), when the view is one project with no filter (G-66).
A filter, the views "My tasks" and "Waiting for me", an event of a project, a deleted task, a new parent, and a cursor that is too old read the full board.
The result is the same.
The full read costs more time.

A render runs no SQL (G-67).
The reload reads the agent names for the "Copy prompt for" prompts.
Settings reads its lists of projects when it opens and at each reload while it is open.
The menu bar item changes only when its cards, its counters or its format change.

## Agents view (G-110)

`crates/gui/src/app/agents.rs`.
The view has no filter box and no columns.
An empty section does not show:

| Section | Rows | Buttons |
|---|---|---|
| Needs attention | Runs that failed or wait for an answer; terminals that ask or rang the bell | "Continue", "Start over", "Try again", "Answer", "Terminal" |
| Working | Active runs (a quiet run shows `no activity for 20m`, P-57), the terminals and the headless agents of "Run agent" (G-120), and the cards in Doing of other agents ("external", at most 50) | "Stop", "Log", "Terminal" |
| Queue | The cards that the workflow does not start yet, with the reason. The projects keep their order. In a project, the rows have the start order. The next card of a project has the label `next` | None |
| Recent | The last 20 ended runs | "Log" |
| Usage (P-40) | For each agent CLI: the cards, how many came back from review, the time, the tokens and the cost | "7 days", "30 days" |

A row has the card (a click opens it), the last output line, the rule, the agent and the time.
The rule, the agent, the time and the buttons are in columns with a fixed width (G-133).
A headless run reads the end of its log.
A terminal reads its screen.
An external agent shows the progress text of its card (G-109), or for how long it gave no signal.
The view reads the output each second on a background thread, only while it is open.
"Stop" sends `SIGTERM` to the agent and its children, then `SIGKILL` after `stop_grace_s` (P-50).
A run shows "finishing" when its card is complete and its process still works (P-51).
An external agent has no "Stop": Kartaro does not control its process.

## Memory of a project (P-43)

`crates/gui/src/app/memory.rs`.
"Waiting for me" shows each suggestion of an agent after the questions, and the counter of the sidebar includes it.
"Edit" opens the text in its row, and "Save" accepts it.
An answered question in the task dialog has "Save to memory".

## Costs of a project (P-52, G-123)

`crates/gui/src/app/costs.rs`.
The page "Costs" is below "Schedules" in the sidebar.
The UI shows an agent by its name, for example "Claude Code"; a cost with `+` has the tooltip "Some conversations do not report the cost.".
`Esc` goes back to the board.
The palette has "Costs of `<project>`", and `--open costs` shows the page in a screenshot.

- **Range**: "7 days", "30 days" (at the start) or "All".
  It changes all the page.
- **Total**: the cost, the time, the tokens and the number of conversations.
  There is one bar for each day, or for each month with "All".
  The tooltip of a bar has its cost.
  Two lines show the highest cost and its half (G-133).
- **Lists**: by source (workflow, plans, "Run agent", conversations, schedules), by agent, by plan, and the 10 cards with the highest cost.
  A click opens the plan or the card.
- **Many reviewers** (P-124): each reviewer that works on a card has its own row, and the counts of the agents count each one.
  As with one run, a run that waits in the queue also counts.
  The card menu item "Send to reviewer" is disabled while one of them works.
- **Quality** (P-66): for each agent and model, the number of cards, the cards approved the first time, the returns, the failed checks, the reviewed cards, the cost of a card and the cost of an hour of work.
  The costs have only the runs of that agent and model (P-d20261229).
  The menu shows only the cards with one tag.
- The list of the plans and the cards in a plan show their cost too.

## Schedules of a project (P-47, G-118, G-119)

`crates/gui/src/app/schedules/` has the views: `mod.rs` (the tab, the list and the rows of the view "Agents"), `form.rs` (the dialog) and `calendar.rs` (the month and the week).

- **Page "Schedules"**: in the sidebar, with "Board", "Plans", "Conversations", "Team" and "Costs".
  The count is the number of schedules that are on.
  A row has the time, the next start, the action, the last start, "Run now", "Edit" and a switch.
  "History" shows the last 10 starts, with "Open" for a card and "Log" for an agent.
  `Esc` goes back to the board.
- **Dialog**: the name (empty = the title of the card), the action, the time and the two options of rule 23.
  "One time" and the start of "Interval" have a field that opens a calendar with a time (`date_field.rs`).
  The `DatePicker` of the library is not used: its calendar has a fixed width, and the days go out of it when the zoom is not 100%.
  "One time" does not permit the days before today.
  "Days" has a time field.
  The next 3 starts show below the time.
  An error shows above the buttons.
  "Delete" asks first (G-162).
  A dialog with changes asks before it closes.
- **View "Agents"**: the agents of the schedules are in "Working", "Queue" and "Needs attention", with "Log", "Stop" and "Run again".
  A failed agent stays in "Needs attention" until the next start of its schedule.
- **Notification**: an agent of a schedule that fails, or that ends with no error (G-154).
- **Palette**: "Schedules of `<project>`" and "New schedule in `<project>`".
- **Calendar (G-119)**: the control "List", "Month", "Week" above the tab.
  The tab opens with the list, and keeps the selected view until the app closes.
  The arrows and "Today" change the period.
  The week starts on Monday.
  - A start that occurred has a filled background and the icon of its result, at the time when it occurred.
    A next start has only a border.
    The color comes from the name of the schedule.
  - The starts of one schedule in one day (month) or one hour (week) are one entry, for example `288× Logs`.
    The icon shows the worst result: failed, then skipped.
    The past shows only the last 50 starts of each schedule, and each start whose card is open.
    A schedule that is off has no next starts.
  - A click on an entry opens its schedule.
    A click on a day opens a new schedule for one time, at 09:00, or at the next hour if 09:00 is in the past.
    A click on an hour uses that hour.
    A click on the past does nothing.
  - `+N` opens the dialog with all the starts of the day, by hour.
  - The render does not calculate the entries.
    They change with the data, with the period and each minute.
- `--open schedules`, `schedules-month`, `schedules-week` and `schedule` show the views and the dialog in a screenshot.
