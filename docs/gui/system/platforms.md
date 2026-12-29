# Sounds, systems, menu bar and start

Index: [system.md](../system.md).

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
- `make shot`, `make docs-shots`: see [development.md](../../development.md#screenshots).

## Start time

`kartaro --timing` prints the time from process start to the first frame.
