//! Linux: the terminal apps and the signal of a change (inotify).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use super::spawn_tree;
use crate::Error;
use crate::config::TerminalApp;

/// The path of this program. After a new build or an update, Linux adds ` (deleted)` to the path of the old
/// file. The new file is at the path without this text.
pub fn current_exe() -> std::io::Result<PathBuf> {
    std::env::current_exe().map(without_deleted)
}

fn without_deleted(exe: PathBuf) -> PathBuf {
    match exe.to_str().and_then(|path| path.strip_suffix(" (deleted)")) {
        Some(path) if !exe.exists() => path.into(),
        _ => exe,
    }
}

/// The login shell when `SHELL` has no value.
pub(super) const DEFAULT_SHELL: &str = "/bin/sh";

/// The apps that Settings shows. `Terminal` is the default terminal of the desktop (G-95).
pub const TERMINAL_APPS: &[TerminalApp] = &[TerminalApp::Terminal, TerminalApp::Ghostty];

/// The programs that Kartaro can use, and what does not work without them.
pub(crate) const OPTIONAL_PROGRAMS: &[(&str, &str)] =
    &[("notify-send", "notifications"), ("canberra-gtk-play", "sounds")];

/// The terminals of Linux and the arguments before the script. The first one that exists opens.
const LINUX_TERMINALS: &[(&str, &[&str])] = &[
    ("xdg-terminal-exec", &[]),
    ("ptyxis", &["--"]),
    ("gnome-terminal", &["--"]),
    ("konsole", &["-e"]),
    ("xfce4-terminal", &["-x"]),
    ("kitty", &[]),
    ("alacritty", &["-e"]),
    ("foot", &[]),
    ("wezterm", &["start", "--"]),
    ("ghostty", &["-e"]),
    ("xterm", &["-e"]),
];

/// Opens a window of the terminal app that runs the script (G-95).
pub fn open_terminal(app: TerminalApp, script: &Path) -> Result<(), Error> {
    let chosen = std::env::var("TERMINAL").unwrap_or_default();
    open_first(&terminal_list(app, &chosen), app, script)
}

/// The terminals to try, in order. `Terminal` is `chosen` (`$TERMINAL`), then `LINUX_TERMINALS`.
fn terminal_list(app: TerminalApp, chosen: &str) -> Vec<(&str, &'static [&'static str])> {
    if app == TerminalApp::Ghostty {
        return vec![("ghostty", &["-e"])];
    }
    let mut list = LINUX_TERMINALS.to_vec();
    if !chosen.is_empty() {
        let name = Path::new(chosen).file_name().unwrap_or_default();
        let known = LINUX_TERMINALS.iter().find(|(bin, _)| name == *bin);
        list.insert(0, (chosen, known.map_or(&["-e"], |(_, args)| args)));
    }
    list
}

/// Opens the first terminal of `list` that exists. The terminal runs until the user closes it,
/// so the function does not wait for its end.
fn open_first(list: &[(&str, &[&str])], app: TerminalApp, script: &Path) -> Result<(), Error> {
    for (bin, args) in list {
        let mut command = Command::new(bin);
        command.args(*args).arg(script).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        match spawn_tree(&mut command) {
            Ok(mut child) => {
                std::thread::spawn(move || child.wait());
                return Ok(());
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(Error::Invalid(format!("cannot open {bin}: {e}"))),
        }
    }
    Err(Error::Invalid(format!("cannot open {}: no terminal app found", app.label())))
}

/// The signal of a write in the data folder: inotify.
pub(crate) struct ChangeSignal(Option<rustix::fd::OwnedFd>);

impl ChangeSignal {
    /// `db_path` is `None` for a database in memory.
    pub(crate) fn new(db_path: Option<&Path>) -> Self {
        Self(db_path.and_then(Path::parent).and_then(|dir| inotify(dir).ok()))
    }

    /// The time between two checks. With inotify it is only for a lost signal. Without inotify (the
    /// user has too many watches), the check is each 100 ms.
    pub(crate) fn interval(&self) -> Duration {
        if self.0.is_some() { Duration::from_secs(5) } else { Duration::from_millis(100) }
    }

    /// `true` when a file changed before the end of `time`.
    pub(crate) fn wait(&mut self, time: Duration) -> bool {
        use rustix::event::{PollFd, PollFlags, Timespec, poll};
        let Some(fd) = &self.0 else {
            std::thread::sleep(time);
            return false;
        };
        let timeout = Timespec { tv_sec: time.as_secs() as i64, tv_nsec: time.subsec_nanos().into() };
        if !matches!(poll(&mut [PollFd::new(fd, PollFlags::IN)], Some(&timeout)), Ok(1..)) {
            return false;
        }
        // The content of the events has no use. The read makes the signal quiet again.
        let mut bytes = [0u8; 4096];
        while matches!(rustix::io::read(fd, &mut bytes), Ok(1..)) {}
        true
    }
}

/// Watches the folder, not the `-wal` file: SQLite can delete this file and make it again.
fn inotify(dir: &Path) -> rustix::io::Result<rustix::fd::OwnedFd> {
    use rustix::fs::inotify::{CreateFlags, WatchFlags, add_watch, init};
    let fd = init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC)?;
    add_watch(&fd, dir, WatchFlags::MODIFY | WatchFlags::ONLYDIR)?;
    Ok(fd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_with_a_new_file_keeps_its_path() {
        assert_eq!(without_deleted("/no/such/kartaro (deleted)".into()), PathBuf::from("/no/such/kartaro"));
        assert_eq!(without_deleted("/no/such/kartaro".into()), PathBuf::from("/no/such/kartaro"));
        let real = std::env::temp_dir().join(format!("kartaro-{} (deleted)", std::process::id()));
        std::fs::write(&real, "").unwrap();
        assert_eq!(without_deleted(real.clone()), real);
        std::fs::remove_file(real).unwrap();
    }

    #[test]
    fn terminal_variable_comes_first() {
        assert_eq!(terminal_list(TerminalApp::Terminal, ""), LINUX_TERMINALS);
        assert_eq!(terminal_list(TerminalApp::Ghostty, "kitty"), [("ghostty", &["-e"] as &[&str])]);
        // A known terminal keeps its arguments, also with a path. Another one gets `-e`.
        let list = terminal_list(TerminalApp::Terminal, "/opt/bin/wezterm");
        assert_eq!(list[0], ("/opt/bin/wezterm", &["start", "--"] as &[&str]));
        assert_eq!(list[1..], *LINUX_TERMINALS);
        assert_eq!(terminal_list(TerminalApp::Terminal, "myterm")[0], ("myterm", &["-e"] as &[&str]));
    }

    #[test]
    fn opens_the_first_terminal_that_exists() {
        let dir = std::env::temp_dir().join(format!("kartaro-run-t-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("opened");
        let missing: (&str, &[&str]) = ("/no/such/terminal", &["-e"]);
        // `touch` stands for the terminal: it gets the path as the script.
        open_first(&[missing, ("touch", &["--"])], TerminalApp::Terminal, &file).unwrap();
        for _ in 0..100 {
            if file.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(file.exists());
        let err = open_first(&[missing], TerminalApp::Ghostty, &file).unwrap_err();
        assert_eq!(err.to_string(), "cannot open Ghostty: no terminal app found");
        // A folder is not a program: the error is not "not found".
        let folder = dir.to_string_lossy();
        let err = open_first(&[(&folder, &[])], TerminalApp::Terminal, &file).unwrap_err();
        assert!(err.to_string().starts_with(&format!("cannot open {folder}: ")), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
