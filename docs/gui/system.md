# GUI: System integration

Index: [gui.md](../gui.md).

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
It shows the unread count.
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

![Activity panel](../images/activity-light.png)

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

The external alerts go to a command of the user, and they have their own events and switches ([settings.md](settings.md), page "Integrations", P-108).

## Sounds and celebration

The sounds are off by default.
Settings → Notifications → "Sounds" turns them on (`[gui] sounds`, G-42).
The GUI plays macOS system sounds: "Pop" when an agent moves a task to `awaiting_human`, "Glass" when an agent moves a task to `review`, and "Blow" when the lease of a task in `doing` expires.
A change keeps the owner: a move with no agent owner and a move that the user makes in the GUI do not play a sound.
A lease expiry plays one sound.
The GUI tests the lease expiry on each poll tick, without a change of the database.

When a move of the user empties the `review` column of the board, the window shows 1.5 s of confetti.
The count of the column has no filter from the search box: a card that the search box hides is still in `review` (G-69).
The confetti is drawn with a GPUI `canvas`; there is no image file and no new dependency.
The celebration is off by default (G-117).
Settings → Appearance → "Celebration" turns it on (`[gui] celebrations`, G-42).

## Linux

The GUI runs on Wayland and X11 (G-95).
The differences from macOS:

- `ctrl` replaces `cmd` in the shortcuts.
  In a terminal, `ctrl-c`, `ctrl-k`, `ctrl-q`, `ctrl-z` and `ctrl-/` go to the shell.
  `ctrl-shift-c` copies and `ctrl-shift-v` pastes.
- There is no menu bar item, no Dock badge, no small answer window and no global shortcut.
  Settings does not show their options.
- A tray icon replaces the menu bar item (G-101).
  A red dot shows that something waits for you.
  The tooltip gives the count of each status.
  The menu has the terminals and the cards that wait for you (up to 20), **Show Kartaro** and **Quit Kartaro**.
  A click on a card opens the board on the task.
  KDE Plasma and most desktops show the icon.
  GNOME needs the extension "AppIndicator and KStatusNotifierItem Support".
- The close button quits the app, also with the tray icon.
  With running terminals, Kartaro asks first (G-87).
- When the desktop draws no window frame (GNOME on Wayland), the header shows the window buttons.
  It always has "Minimize" and "Maximize", also when the desktop setting has only "Close" (the default of GNOME, G-115).
  A tiling desktop that does not permit them shows only "Close".
- The notifications use `notify-send`.
  The sounds use `canberra-gtk-play`.
  Without these programs there is no notification or no sound.
- "Run agent" in a terminal window opens `$TERMINAL`, or the first known terminal app that is installed.
- GPUI 0.3 cannot save a window image on Linux, so the X server gives the pixels (T-18).
  `make shot` and `make docs-shots` use X11, also in a Wayland session (XWayland).
  The screenshot shortcut works only when the board uses X11.

## Windows

The support is experimental (A-28).
The differences from macOS:

- `ctrl` replaces `cmd` in the shortcuts, as on Linux.
  The terminal has the same rules for `ctrl`.
- The tray icon (G-127) has a red dot when a card or a terminal waits for you.
  The tooltip gives the counts.
  A left click shows the board.
  A right click opens a menu with the same lines as on Linux.
  Windows can put a new icon behind the arrow of the task bar: drag it to the task bar to see it always.
- The tray icon posts the notifications.
  A click on a notification shows the board in front, but Windows does not give it the keyboard before you click it.
  "Do not disturb" of Windows hides them.
- The sounds are events of the sound settings of Windows: `Notification.IM` for a question, `Notification.Default` for a review, and `SystemExclamation` for a lease that expired.
- There is no global shortcut yet.
  Settings does not show its option.
- The close button quits the app.
  With running terminals, Kartaro asks first (G-87).
- Settings → Agents → **Shell** selects Git Bash or PowerShell 7 for the agents and the check commands.
  "New terminal" opens Windows PowerShell.
- "Run agent" in a terminal window opens Windows Terminal, or a console window without it.

## Menu bar and Dock

This section is for macOS.

Kartaro has an item in the macOS menu bar (G-15): the kanban symbol and one counter for each status of `[gui] waiting_statuses` that has cards, in board order (G-75).
A status with no cards gives no counter.
The tooltip of the item gives the name of each status, for example "Awaiting human: 2, Review: 5".
`[gui] menubar_format` gives the text of the counters: `code` (the default) shows a code and the number, for example `A2 R5 ✓3` (`B`, `T`, `D`, `A`, `R` and `X` for Backlog, Todo, Doing, Awaiting human, Review and Archived, and `✓` for Done); `name` shows the name and the number, for example `Awaiting human 2 · Review 5 · Done 3`; `number` shows only the numbers, for example `2 · 5 · 3`.
The symbol is the template PNG in `crates/gui/assets/menubar.png`, so it follows the light and dark menu bar (G-61).
The total of the counters is the badge of the Dock icon.
Settings → Notifications turns off the counters (`[gui] menubar_counters`; the symbol stays) and the badge (`[gui] dock_badge`) (G-94).
Kartaro makes the item after the first frame of the board window.
The Dock icon is the PNG in `crates/gui/assets/icon.png` (G-60): the accent square with the kanban symbol.
The binary has no app bundle, so `menubar::set_app_icon` sets the icon with `NSApplication::setApplicationIconImage`.

The menu of the item shows the cards that wait for you, up to 20.
Each line has the reference, the reason ("asks you", "is ready for review") and the title.
A click on a card with the status `awaiting_human` opens a small window under the item (G-17).
A click on a card of another status opens the "Waiting for me" view and the task dialog of that card.

- **Show Kartaro**: shows the window.
- **Quit Kartaro**: quits the app (the same as ⌘Q).
  With running terminals, the board window shows and asks first (G-87).

The small answer window has the reference, the project, the title and the answer form of the first open question of the card, the same form as the task dialog.
**Send answer** writes the answer and closes the window.
`Esc` or a click outside of the window closes it.
**Open in Kartaro** closes the window and opens the "Waiting for me" view with the task dialog.
The window does not need the board window: the board window can stay hidden.

The close button hides the board window.
It does not quit the app and the app stays active.
The item in the menu bar stays.
A click on the Dock icon or on **Show Kartaro** shows the window again.
When the list `waiting_statuses` is empty, or when no status of the list has cards, the item shows only the symbol.
The view "Waiting for me" does not use the list (G-64).

## Orders from the CLI

The GUI binds `$KARTARO_HOME/gui.sock` at start with mode 0600 (A-16).
The socket takes one text line per connection and replies one line: `open <reference>`, `focus` and `show`.
A request line has a maximum of 1024 bytes.
The GUI holds a lock on `$KARTARO_HOME/gui.lock` while it runs.
A second `kartaro` process cannot take the lock: it sends `show` on the socket and quits, also when the first GUI does not reply in time.
The first GUI does the same as for a click on the Dock icon: it comes to the front (G-65).

For `open <reference>`, the GUI shows the board window when it is hidden (G-15), opens the task dialog through `open_reference` (a task outside the board included), and brings the window to the front.
An old socket file gives a failed connection: the CLI then starts the GUI.

## Screenshots

Builds with the `screenshot` feature can save a PNG of the window.
On macOS, GPUI draws the frame to an image (`Window::render_to_image`), so the screen recording permission is not necessary.
On Linux, `crates/gui/src/x11_shot.rs` reads the window from the X server (T-18).

- `cmd-shift-s` saves `screenshots/kartaro-<unix time>.png` in the current directory and shows a notification.
- `kartaro --screenshot <path> [--project <key>] [--open <id>|settings|settings-agents|workflow|git-server|issues|request|plan|plan-page|plan-page-graph|plan-approval|plan-progress|plan-timeline|plan-graph|plan-change|plan-change-request|plan-change-working|plan-change-error|plan-revert|plans|plans-timeline|costs|chats|chat|schedules|schedules-month|schedules-week|schedule|agents|new-project|help|quick-add|my-tasks|waiting|review|switcher|palette|terminal|<id>@<image path>] [--theme <theme>]` saves one PNG, then quits.
  It does not send `show` to an open GUI (G-74).
  `<id>@<path>` opens the task and shows the image `path` of its code round large.
  With `quick-add`, the capture takes the quick-add window.
- `make shot`, `make docs-shots`: see [development.md](../development.md#screenshots).

## Start time

`kartaro --timing` prints the time from process start to the first frame.
