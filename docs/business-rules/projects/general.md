# Projects, memory, schedules

Index: [projects.md](../projects.md).

## 8. Projects

- `create_project_with` creates a project with its link and its autonomy (P-84, rule 19) in one transaction.
  An error creates nothing.
- An archived project is not in `list_projects` (Service and MCP) and not in the project switcher.
  Its tasks stay in the database.
- `next_task` and task lists without a project ignore the tasks of archived projects.
  A list of the project itself (`list_tasks` with its project) still returns its tasks.
- `resolve_project` still returns an archived project.
- An archive with open questions, reviews or runs needs a confirmation (`--force` in the CLI). It stops the runs (P-d20261230-8).
- `next_task` on an archived project gives: `project '<key>' is archived`.
- The human can unlink a repository. Active runs, worktrees and pending merges block it (P-d20261230-9).
- A new task in an archived project gives: `project '<key>' is archived`.
- `delete_project` needs `force = true` when the project has tasks: `project '<key>' has tasks; delete the tasks first`.
  A delete stops the agents that work on the project (P-96).
  Agents cannot delete projects: `agents cannot delete projects`.
  Delete removes the repositories and the tasks (`ON DELETE CASCADE`) and the files of their attachments and of the copies of their code images.
- A paused project gives no new task to the agents (P-14).
  Only a human pauses or resumes: an agent gives `agents cannot pause or resume a project`.
  `set_paused` records the event `project.paused`.
- `set_project_icon` accepts a name of `PROJECT_ICONS` or an empty string (G-59).
  Another name gives `unknown project icon '<name>'`.
  The event is `project.updated`.
- `set_project_color` accepts a value of `PROJECT_COLORS` or an empty string (G-62).
  Another value gives `unknown project color '<color>'`.
  The event is `project.updated`.
- `set_project_instructions` saves the instructions of the project that the prompts of the agents get (P-69).
  The text is trimmed; an empty text removes them.
  Only a human can change them: an agent gives `agents cannot change the project instructions`.
  A text of more than 8 KiB (8192 bytes) after the trim gives `the project instructions are larger than 8 KiB`.
  The event is `project.updated`.

## 22. Memory of a project

The memory is a list of short notes that each agent of the project reads (P-43).
`crates/core/src/service_memory.rs` has the rules.

- An agent suggests a note with `remember`.
  The note waits for the human, and no agent sees it.
  The human accepts it, changes it or discards it.
- A note of the human is in the memory at once.
  Only the human changes or deletes a note.
- The first task of a project that an agent reads in a connection ends with the memory.
  `get_memory` reads it again.
- "Save to memory" on a line note of a review makes a note of the human.
  A long text loses its end (P-65).
- A discarded suggestion stays in the database (`discarded_at`) and shows nowhere.
  An agent that suggests the same text gets: `the human discarded this note; do not suggest it again`.
- `review_history(reference)` gives the reviewer the notes of the other cards of the project: line notes and comments that start with `Review: changes`, from the last 30 days (P-65, M-32).
  It gives nothing when no `review` run works on the card.
- "Save to memory" on an answered question makes a note from the question and the answer.
- The suggestions of an archived project do not show.

| Cause | Error text |
|---|---|
| The text is empty | `the note is empty` |
| The text is too long | `a note has at most 1000 characters` |
| The project has a note with the same text | `the memory has this note already` |
| 20 suggestions wait | `20 notes wait for the human; do not suggest more now` |
| The accepted notes are larger than 8 KiB | `the memory is full (8 KiB); delete or shorten a note` |
| An agent changes or deletes a note | `only the human can change the memory; suggest a note` |

## 23. Schedules of a project

A schedule creates a card or runs an agent at set times (P-47).
`crates/core/src/schedule.rs` has the types and the times.
`crates/core/src/service_schedule.rs` has the rules.
Only a human changes, starts or stops a schedule: `agents cannot change the schedules`.

**Action**
- Card: a title, a description, tags, a priority, an agent, and `todo` or `backlog`.
  The workflow then handles the card as any other card.
- Agent: a prompt and an agent (empty = the default agent).
  The agent is headless or works in a conversation (P-80), has no card and works in the folder of the project.
  `{project_instructions}` in the prompt becomes the instructions of the project when the agent starts (P-69).
  The other fields, for example `{ref}`, stay as text.
  The database keeps the field.
  When the prompt is empty after this, the start fails: `the prompt cannot be empty`.

**Time**, in the time zone of the machine:
- One time.
  The schedule then goes off.
  A new time turns it on again.
- Days of the week and a time.
- Each 1 to 8760 hours, from a start that the human selects (P-48).
  The times count from this start: a late start, or "Run now", does not move them.
  The start can be in the past.
  The hours are real hours: when the clocks change, the time of day moves.
- A cron expression with 5 fields: minute, hour, day of the month, month, day of the week (0 and 7 = Sunday).
  A field has `*`, numbers, `1-5`, `*/15` or a list.
  With a limit in both day fields, one match is sufficient.
  An expression with no date in the next 5 years is an error.

A local time that does not exist (daylight saving time) moves forward.
A local time that occurs two times starts one time.

**Start**
- The dispatcher of the board and of `kartaro work` starts the schedules.
  When neither runs, nothing starts.
- `fire_due` checks the time and saves the next time in one transaction.
  Two processes cannot start the same time.
- More than 5 minutes late: with "Start late" (`catch_up`), the schedule starts one time, for all the missed times.
  Without it, the start is `skipped`.
- A card of an earlier start is not in `done` or `archived`, or the last agent still works: the start is `skipped`, unless the schedule permits an overlap (`overlap`).
  A deleted card counts as finished.
  A second agent of the same schedule does not go in the queue.
- "Run now" also works when the schedule is off.
  It does not change the next time.
  It gives an error when the last card or agent is not finished and `overlap` is off.
- A paused project gets cards, but starts no agents.
  After the pause, the rule for a late start applies.
  An archived project starts nothing.

**Agents**: an agent of a schedule uses a slot of the workflow (rule 19, "Concurrency"), and starts before the cards.
It does not need a rule of the workflow.
The exit code 0 is `done`, and another end is `failed`.
A failed agent does not start again alone.
When the human stops an agent, its slot is free after the end of its process (P-101).

**Usage limit** (P-56, P-95): a start waits in the queue while its agent is at its usage limit.
With a reserve agent of the member (P-145) or in the workflow of the project, the reserve agent does the work.
An agent that reaches its limit during its work fails.
When the reserve agent can start, the same run goes back to the queue and the reserve agent continues it in the same folder, with a new conversation.
Its prompt tells it to look at the work that is done.
The history shows the agent that did the end of the work.
The mode is the mode of the schedule.
In place of a conversation, the reserve agent uses its own default: a conversation or headless.

**History**: each schedule keeps its last 50 starts, and the starts whose card is open.
A deleted schedule loses its history.
Its cards stay.
A schedule with an agent at work cannot be deleted.
