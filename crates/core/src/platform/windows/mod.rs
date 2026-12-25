//! Windows (experimental, A-28).

mod fs;
pub mod ipc;
mod process;
mod shell;

use std::path::Path;
use std::process::Command;
use std::time::Duration;

pub use fs::*;
pub use process::*;
pub use shell::*;

use crate::Error;
use crate::config::TerminalApp;

/// The path of this program.
pub use std::env::current_exe;

/// The apps that Settings shows. `Terminal` is Windows Terminal, or the console of the system.
pub const TERMINAL_APPS: &[TerminalApp] = &[TerminalApp::Terminal];

/// The programs that Kartaro can use, and what does not work without them.
pub(crate) const OPTIONAL_PROGRAMS: &[(&str, &str)] = &[];

/// Opens a window of Windows Terminal that runs the script. Without Windows Terminal, the script gets a
/// console window.
pub fn open_terminal(app: TerminalApp, script: &Path) -> Result<(), Error> {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Threading::CREATE_NEW_CONSOLE;
    let (program, args) = script_program(script);
    let mut command = match crate::connect::find_on_path("wt", login_shell_path()) {
        // Windows Terminal reads `;` as the start of a new command.
        Some(terminal) => {
            let mut command = Command::new(terminal);
            command.args(["new-tab", "--"]);
            command.args([&program].into_iter().chain(&args).map(|word| word.replace(';', "\\;")));
            command
        }
        None => {
            let mut command = Command::new(program);
            command.args(args).creation_flags(CREATE_NEW_CONSOLE);
            command
        }
    };
    command.spawn().map(|_| ()).map_err(|e| Error::Invalid(format!("cannot open {}: {e}", app.label())))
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
