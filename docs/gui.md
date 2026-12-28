# GUI

![Board, dark theme](images/board-dark.png)

Code:
- `crates/gui/src/lib.rs`: window start, assets, themes.
- `crates/gui/src/app.rs`: state and the main render. `app/start.rs` (start), `navigation.rs`, `keys.rs` (shortcuts), `widgets.rs` (small shared elements).
- `crates/gui/src/app/actions.rs` (writes), `reload.rs` (watcher and reads), `undo.rs`, `prefs.rs` (changes of `config.toml`), `filter_box.rs`, `header.rs` (header, toast, celebration), `bench.rs` (G-107).
- `crates/gui/src/app/`: views. `sidebar.rs`, `switcher.rs` (the project switcher, G-159), `projects.rs` (pins, groups, project search and delete, G-93), `board.rs` (the parts are in `board/`: `card.rs`, `column.rs`, `lanes.rs`), `inbox.rs` (the "Waiting for me" feed), `review.rs` (the list "To review", G-135), `detail.rs` (task dialog; the parts are in `detail/`: `agent.rs`, `attachments.rs`, `new_card.rs`, `fields.rs`, `menus.rs`, `text.rs`), `dialogs.rs` (dialog frame and the "Settings" and "New project" dialogs), `settings.rs` (the body of the Settings dialog), `palette.rs`, `guide.rs` (the guide "Getting started", G-155), `answer_window.rs` (the small answer window of the menu bar item), `quick_add.rs` (the small Quick add window).
- `crates/gui/src/theme.rs`: themes, status and priority colors, extra icons. Colors: `crates/app/src/palette.rs` and `crates/app/themes/kartaro.json` (A-47).
- `crates/gui/src/platform/`: the code and the constants for one system (A-27). `macos/menubar.rs`: the menu bar item and the Dock badge. `tray.rs`: the content and the commands of the tray icon of Linux and Windows. `tray_icon.rs` of each of the two: the icon and its menu (G-101, G-127). `notify.rs` and `sound.rs` of each system post a notification and play a sound.
- `crates/gui/src/notify.rs`, `sound.rs`: send a notification and play a sound, the same on all systems.
- `crates/app/src/`: what a web interface needs too, with no GPUI (A-45). `board.rs` (the views, the read of the cards after a write, the lanes), `overview.rs` (the numbers next to the board), `runs.rs` (the work of the agents on the cards), `conversation.rs` (the event file of a conversation), `notices.rs` (the notifications and the sounds of a change), `undo.rs` (the stack of Undo), `merge.rs`, `request.rs` and `revert.rs` (the steps of the dialogs), `agents.rs` (the start of an agent for a card, a project, a plan or a conversation), `worker.rs` (the steps of the dispatcher and the wait for a change), `filter.rs`, `reviewers.rs`, `projects.rs`, `costs.rs`, `guide.rs`, `copy.rs`, `text.rs`.
- `crates/gui/src/terminal.rs`: the terminal view (PTY, input, selection, scroll). `terminal/paint.rs` draws the grid, `terminal/keys.rs` makes the bytes of the keys and the paste. `crates/gui/src/app/terminals.rs`: the terminals in the sidebar, the main area and the dialogs (G-87).

Libraries: `gpui` 0.3.0, `gpui_platform` 0.3.0 (features `font-kit` and `runtime_shaders`), `gpui-component` 1.0.0 (inputs, buttons, menus, theme), `gpui-kit-assets` 1.0.0 (Lucide icons), `objc2-app-kit` 0.3.2 (menu bar item, Dock badge), `ksni` 0.3.9 (tray icon on Linux).

## Files

Read only the file of the area that you change.

| File | Sections |
|---|---|
| [gui/layout.md](gui/layout.md) | Layout, Themes, Swimlanes, Colors, Tooltips, Empty state, Getting started, Narrow window |
| [gui/settings.md](gui/settings.md) | Dialogs, Settings, New project |
| [gui/task-dialog.md](gui/task-dialog.md) | Task dialog, Code panel, New card dialog, Merge dialog (P-34, G-108), Pull request dialog (P-92, G-164), Revert dialog (P-77, P-94) |
| [gui/input.md](gui/input.md) | Mouse, Selection, Keyboard, Command palette, Drag and drop, Undo, Quick add |
| [gui/agents.md](gui/agents.md) | Workflow, Terminals, Sync with agents, Agents view (G-110), Plan with an agent (P-35, G-113), Memory of a project (P-43), Costs of a project (P-52, G-123), Schedules of a project (P-47, G-118, G-119) |
| [gui/system.md](gui/system.md) | Floating window, Activity, Notifications, Sounds and celebration, Linux, Windows, Menu bar and Dock, Orders from the CLI, Screenshots, Start time |
