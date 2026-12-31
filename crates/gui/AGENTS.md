# GUI crate

The GPUI front-end. It renders the board and calls the core `Service`; it holds no business rule.

## Rules

- Keep the app state, the start, the navigation and the main render in `app.rs`. Put each area (writes, reads, Undo, filter, one view) in its own file in `app/`. One file per area keeps the main file small.
- Get colors, text colors and agent marks only through the helpers in `theme.rs` (`text_color`, `agent_mark`, `status_color`). Do not hardcode a color in a view: one table per theme keeps the two themes consistent.
- The two themes live in `themes/kartaro.json` ("Kartaro Light", "Kartaro Dark"); the user selects Light, Dark or System. Add a new color to the theme files, not to view code.
- Show an error as a toast at the bottom right, not as a bar across the board.
- Open Settings, New project and task details as modal dialogs. Only one dialog shows at a time: a new dialog closes the open one. The board stays visible behind the dialog.
