# Windows of the board and notifications

Index: [system.md](../system.md).

## Board windows

"Open in new window" in the project menu opens the project in an extra board window (G-158).
"New window" in the command palette opens the current view.
Each window has its own view, filter, dialogs and Undo.
A change in one window, or of an agent, shows in all the windows.
The settings are the same in all the windows.
The title of an extra window has the name of its project.

The main window has the terminals and the pages of the plans.
An action of an extra window that needs one of them runs in the main window, and that window comes to the front.
The conversations show in each window.
The main window sends the notifications and the sounds, and it replies to `kartaro open`, to `focus` and to the tray icon.

The close button closes only its window.
On Linux and Windows, when the main window closes and another window is open, the newest of the others becomes the main window: it gets the terminals, the tray icon and the notifications, and the agents continue to work.
The app quits with the last window, and it asks first when terminals run or a text is not saved.
A window with a text that is not saved also asks before it closes (G-171).
"Quit Kartaro" ends all the windows.
On macOS, the close button hides the main window (G-15).
A window with a merge or a revert in progress stays open until the end of that work.
The extra windows do not open again at the next start.

## Floating window

The floating window follows one card in a window of 320×400 px that stays above the other apps (G-48).
Open it with "Open in floating window" in the "…" menu of the task dialog, or with the command palette command "Open in floating window" for the selected card.
It shows the title, the status, the owner, the age of the last change, and the last 20 comments and log lines in time order.
The list updates with each sync of the board and after each change from the GUI.
A click on the title shows the card dialog in the board.
"×" or Escape closes the window.
There is one window: opening another card replaces its content.
The window opens at its last position, also after a restart (`[gui] floating_x`, `floating_y`).
The first time it opens at the center of the display.
On Wayland the desktop selects the position.

## Activity

The bell in the header, to the right of `⌘K`, opens the activity panel (G-44).
It shows the count of the unread items of cards in `awaiting_human` or `review` (G-d20261230-4).
The items are the recent agent activity of the open project, or of all projects in "All projects" (G-159): changes from `task_changes` with `actor_kind = 'agent'` and comments with `author_kind = 'agent'`.
Changes of the user do not show.
The panel shows the last 100 items, newest first, for example `pi moved api#12 Todo→Doing`, `codex commented on api#7` or `pi asks you on api#9`.
The age is at the right of the line and stays visible when the line is cut.

The filter has "All" (default) and "Needs action" (tasks in `awaiting_human` or `review`).
A click on an item opens the task dialog of that task.
A click outside the panel closes it (G-54).
Opening and closing the panel (the bell, a click on an item or a click outside) mark the items of the project as read.
`config.toml` saves the time for each project in `[gui.activity_seen]`.
In "All projects" they mark all items as read and save the time in `[gui] activity_seen_at`.
`make shot ACTIVITY=1` shows the open panel.

![Activity panel](../../images/activity-light.png)

## Notifications

When the event feed shows a task that moved to a status in `[gui] notify_statuses` (default: `awaiting_human`, `review`, G-154), the GUI sends a system notification.
For `awaiting_human`, the title is "<id> asks you" and the text is the first open question.
For `review`, the title is "<id> is ready for review" and the text is the title of the task.
For each other status, the title is "<id> is <status>" and the text is the title of the task.
The GUI does not notify about changes that the user made in the same window.
In an automatic project (P-84), a card that goes to Review gives no notification and no sound.
A card that stops, or a plan that does not merge, gives one with the reason.
A card in Review that waits for its check gives the notification and the sound when the check passes.
In each project, a check that cannot run, or that failed 3 times, gives a notification with the reason (P-d20261229-2).

Settings → Notifications → "Notifications" turns them all off (`[gui] notifications`, G-94).
The groups below it select the statuses and the kinds (G-154).
`[gui] muted_notifications` has the kinds that are off:

| Kind | When |
|---|---|
| `plan_ready` | An agent sent a draft of a plan. |
| `plan_change` | A change to an approved plan waits for your decision (G-c150). |
| `plan_complete` | All the cards of an approved plan are finished and one or more are in `done`. Also when the user moves the last card. |
| `agents_idle` | The agents of the workflow worked in a project, and for 30 s it has no agent at work or in the queue, no card that can start and no merge in the queue. A paused project sends nothing. |
| `schedule_done` | The agent of a schedule ended with no error. A schedule that only creates a card sends nothing. |
| `conversation_waiting` | A conversation needs a permission, an answer or a message, or the agent answered in a conversation of a project (P-89). |
| `card_stopped` | A card of an automatic project stopped (P-84). |
| `agent_failed`, `agent_quiet` | A run failed (G-103), or it is quiet (P-57). |
| `merge_failed` | A card or a plan did not merge. |
| `schedule_failed` | The agent of a schedule failed. |
| `plan_failed` | The agent stopped before it sent a plan. |
| `day_budget` | A project reached its budget of today (P-55). One time for each project and day. |
| `plan_budget` | A plan reaches a cost or token limit (G-c147). |
| `usage_limit` | The CLI of a run is at its usage limit (P-56). The run waits, or the reserve agent continues it (P-95). One time for each CLI and time. |
| `card_conflict` | Two cards change the same files (P-59). One time for each pair, until the GUI stops. |
| `request_problem` | The CI of a pull request failed, a person asks for changes, there is a conflict, or the server closed it (P-93). One time for each problem. |

The GUI must be open.
Its first read of the board sends nothing.

A click on the notification does not open the task (G-26).
The binary has no app bundle; `UNUserNotificationCenter` needs a bundle identifier and aborts without one.
Use the menu bar item to open a task.

The external alerts go to a command of the user, and they have their own events and switches ([settings.md](../settings.md), page "Integrations", P-108).
