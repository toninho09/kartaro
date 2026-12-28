//! macOS: the terminal apps and the signal of a change.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use crate::Error;
use crate::config::TerminalApp;

/// The path of this program.
pub use std::env::current_exe;

/// The login shell when `SHELL` has no value.
pub(super) const DEFAULT_SHELL: &str = "/bin/zsh";

/// The apps that Settings shows.
pub const TERMINAL_APPS: &[TerminalApp] = &[TerminalApp::Terminal, TerminalApp::Iterm2, TerminalApp::Ghostty];

/// The programs that Kartaro can use, and what does not work without them.
pub(crate) const OPTIONAL_PROGRAMS: &[(&str, &str)] = &[];

/// Opens a window of the terminal app that runs the script.
pub fn open_terminal(app: TerminalApp, script: &Path) -> Result<(), Error> {
    launch(&mut terminal_command(app, script), app)
}

fn terminal_command(app: TerminalApp, script: &Path) -> Command {
    match app {
        TerminalApp::Terminal => {
            let mut c = Command::new("open");
            c.args(["-a", "Terminal"]).arg(script);
            c
        }
        TerminalApp::Iterm2 => {
            // iTerm2 divides the command at the spaces, as a shell does.
            let path = super::posix_script::quote(&script.to_string_lossy()).replace('\\', "\\\\").replace('"', "\\\"");
            let mut c = Command::new("osascript");
            c.args([
                "-e",
                &format!("tell application \"iTerm2\" to create window with default profile command \"{path}\""),
            ]);
            c
        }
        TerminalApp::Ghostty => {
            let mut c = Command::new("open");
            c.args(["-na", "Ghostty", "--args", "-e"]).arg(script);
            c
        }
    }
}

/// Starts the launcher of a terminal run (`open` or `osascript`) and waits for its end. The
/// launcher exits with 0 when the terminal app opens. Else the error has the text of the launcher.
fn launch(command: &mut Command, app: TerminalApp) -> Result<(), Error> {
    let cannot = |text: String| Error::Invalid(format!("cannot open {}: {text}", app.label()));
    let out = command.output().map_err(|e| cannot(e.to_string()))?;
    let text = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if out.status.success() {
        Ok(())
    } else if text.is_empty() {
        Err(cannot(out.status.to_string()))
    } else {
        Err(cannot(text))
    }
}

/// The signal of a write in the data folder. There is none here, so the caller checks at a short interval.
pub(crate) struct ChangeSignal;

impl ChangeSignal {
    pub(crate) fn new(_: Option<&Path>) -> Self {
        Self
    }

    /// The time between two checks.
    pub(crate) fn interval(&self) -> Duration {
        Duration::from_millis(100)
    }

    /// Sleeps for `time`. It never gives a signal.
    pub(crate) fn wait(&mut self, time: Duration) -> bool {
        std::thread::sleep(time);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_terminal_app_gets_the_script() {
        let words = |app| {
            let command = terminal_command(app, Path::new("/a b/run-1.sh"));
            let words = std::iter::once(command.get_program()).chain(command.get_args());
            words.map(|word| word.to_str().unwrap().to_string()).collect::<Vec<_>>()
        };
        assert_eq!(words(TerminalApp::Terminal), ["open", "-a", "Terminal", "/a b/run-1.sh"]);
        assert_eq!(words(TerminalApp::Ghostty), ["open", "-na", "Ghostty", "--args", "-e", "/a b/run-1.sh"]);
        let iterm = words(TerminalApp::Iterm2);
        assert_eq!(iterm[..2], ["osascript", "-e"]);
        assert!(iterm[2].ends_with(r#"with default profile command "'/a b/run-1.sh'""#), "{}", iterm[2]);
    }

    #[test]
    fn launcher_error_has_its_text() {
        let mut ok = Command::new("/usr/bin/true");
        launch(&mut ok, TerminalApp::Ghostty).unwrap();
        // A launcher that fails gives its stderr, for example when the app is not installed.
        let mut bad = Command::new("/bin/sh");
        bad.args(["-c", "echo 'no such app' >&2; exit 1"]);
        let err = launch(&mut bad, TerminalApp::Ghostty).unwrap_err();
        assert_eq!(err.to_string(), "cannot open Ghostty: no such app");
        // A launcher with no output gives its exit status.
        let mut quiet = Command::new("/bin/sh");
        quiet.args(["-c", "exit 3"]);
        let err = launch(&mut quiet, TerminalApp::Iterm2).unwrap_err();
        assert_eq!(err.to_string(), "cannot open iTerm2: exit status: 3");
    }
}
