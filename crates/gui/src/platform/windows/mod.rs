//! Windows (experimental, A-28).

pub(crate) mod menubar;
pub(crate) mod notify;
pub(crate) mod sound;

use gpui::OperatingSystem;

/// The system whose key names the help shows.
pub(crate) const OS: OperatingSystem = OperatingSystem::Windows;
/// A shortcut of the app, with the main modifier of the system (G-95). It is a macro because
/// `KeyBinding::new` needs a static text and does not read `secondary-`.
macro_rules! primary_key {
    ($key:literal) => {
        concat!("ctrl-", $key)
    };
}
pub(crate) use primary_key;
/// The label of the shortcut of the command palette.
pub(crate) const PALETTE_KEY: &str = "Ctrl+K";
/// The label of the shortcut of Undo.
pub(crate) const UNDO_KEY: &str = "Ctrl+Z";
/// The shortcuts of the app that go to the shell in a terminal (G-95).
pub(crate) const SHELL_KEYS: &[&str] = &["ctrl-c", "ctrl-k", "ctrl-q", "ctrl-z", "ctrl-/"];
/// `true` when ctrl-shift-c and ctrl-shift-v copy and paste in a terminal (G-95).
pub(crate) const CTRL_SHIFT_CLIPBOARD: bool = true;
/// The label of the button that shows a folder.
pub(crate) const OPEN_FOLDER: &str = "Open folder";
/// The help of "Statuses that wait for you".
pub(crate) const WAITING_HELP: &str =
    "The board uses this list. The sidebar count and the feed count the open questions.";
/// `true` when the menu bar item has text counters.
pub(crate) const HAS_MENU_BAR: bool = false;
/// `true` when the icon of the app can show a count.
pub(crate) const HAS_DOCK_BADGE: bool = false;
/// `true` when the system has a global shortcut for Quick add.
pub(crate) const HAS_QUICK_ADD_SHORTCUT: bool = false;
/// `true` when Kartaro can have to draw the buttons of the window (G-115).
pub(crate) const DRAWS_WINDOW_BUTTONS: bool = true;
/// `true` when the system shows notifications and plays sounds.
pub(crate) const HAS_ALERTS: bool = false;
/// `true` when the user selects the shell of the agents (A-28).
pub(crate) const HAS_SHELL_CHOICE: bool = true;

/// The options of a PTY that depend on the system.
pub(crate) fn pty_base() -> alacritty_terminal::tty::Options {
    alacritty_terminal::tty::Options { drain_on_exit: true, escape_args: true, ..Default::default() }
}

/// The program of a PTY. It is the start of a command line, so a path with spaces needs quotes.
pub(crate) fn pty_program(program: String) -> String {
    format!("\"{program}\"")
}
