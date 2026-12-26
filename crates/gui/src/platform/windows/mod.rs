//! Windows (experimental, A-28).

pub(crate) mod notify;
pub(crate) mod sound;
pub(crate) mod tray_icon;

use gpui::OperatingSystem;

pub(crate) use super::tray as menubar;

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
pub(crate) const SHELL_KEYS: &[&str] = &[
    "ctrl-c", "ctrl-k", "ctrl-q", "ctrl-z", "ctrl-/", "ctrl-1", "ctrl-2", "ctrl-3", "ctrl-4", "ctrl-5", "ctrl-6",
    "ctrl-7", "ctrl-8", "ctrl-9",
];
/// `true` when ctrl-shift-c and ctrl-shift-v copy and paste in a terminal (G-95).
pub(crate) const CTRL_SHIFT_CLIPBOARD: bool = true;
/// The label of the button that shows a folder.
pub(crate) const OPEN_FOLDER: &str = "Open folder";
/// The help of "Statuses that wait for you".
pub(crate) const WAITING_HELP: &str =
    "The tray icon uses this list. The sidebar count and the feed count the open questions.";
/// `true` when the menu bar item has text counters.
pub(crate) const HAS_MENU_BAR: bool = false;
/// `true` when the icon of the app can show a count.
pub(crate) const HAS_DOCK_BADGE: bool = false;
/// The alert templates of the core are for a POSIX shell (P-108).
pub(crate) const HAS_ALERT_TEMPLATES: bool = false;
/// `true` when the system has a global shortcut for Quick add.
pub(crate) const HAS_QUICK_ADD_SHORTCUT: bool = false;
/// `true` when Kartaro can have to draw the buttons of the window (G-115).
pub(crate) const DRAWS_WINDOW_BUTTONS: bool = true;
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

/// The process ID of the PTY child. `None` when the system gives no ID.
pub(crate) fn pty_pid(pty: &alacritty_terminal::tty::Pty) -> Option<u32> {
    pty.child_watcher().pid().map(|pid| pid.get())
}

/// `text` as UTF-16 with a zero at the end.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Puts the window in front of the other windows. After a click on a notification, Windows does not let
/// Kartaro become the active app, and the board opened behind the other windows. A change of the order needs
/// no permission: the window is above all windows for a moment, then it has its usual place, in front.
pub(crate) fn raise(window: &gpui::Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
    };
    let Ok(handle) = HasWindowHandle::window_handle(window) else { return };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else { return };
    let window = handle.hwnd.get();
    // GPUI restores a minimized window later, on its own thread.
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(150));
        for place in [HWND_TOPMOST, HWND_NOTOPMOST] {
            // SAFETY: a handle of a closed window gives an error and no change.
            unsafe { SetWindowPos(window as _, place, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
        }
    });
}
