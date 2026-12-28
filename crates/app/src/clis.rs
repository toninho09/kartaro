//! The agent CLIs of this computer and their connection to the tools of the board (G-40).

use std::path::PathBuf;

use kartaro_core::connect::{self, ConnectState, ConnectTarget};
use kartaro_core::platform;

pub const CONNECT_NOTE: &str =
    "Connect the MCP server of Kartaro to the agent CLIs. The status comes from the CLI config files.";

/// One agent CLI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentCli {
    pub target: ConnectTarget,
    /// The path of the CLI on the PATH, or `None` when it is not found.
    pub path: Option<PathBuf>,
    pub state: ConnectState,
}

impl AgentCli {
    pub fn name(&self) -> &'static str {
        self.target.name
    }

    /// The CLI is on the PATH and has the tools of the board.
    pub fn connected(&self) -> bool {
        self.path.is_some() && self.state == ConnectState::Connected
    }

    /// Where the CLI is.
    pub fn place(&self) -> String {
        self.path.as_ref().map_or_else(|| "Not found on PATH".to_string(), |path| path.display().to_string())
    }

    /// The text of the button that connects the CLI.
    pub fn button(&self) -> &'static str {
        if self.state == ConnectState::Connected { "Reconnect" } else { "Connect" }
    }

    /// Gives the CLI the tools of the board. It runs a command of the CLI, so it takes some seconds.
    pub fn connect(&self) -> Result<(), String> {
        let bin = self.path.as_ref().ok_or_else(|| format!("{} is not on the PATH", self.name()))?;
        connect::register(&self.target, bin, &exe(), platform::login_shell_path())
    }
}

/// The program that the CLIs start for the tools of the board.
fn exe() -> String {
    let exe = connect::kartaro_exe().ok();
    exe.as_deref().and_then(|path| path.to_str()).unwrap_or("kartaro").to_string()
}

/// The known CLIs, with their state now. It reads their config files.
pub fn find() -> Vec<AgentCli> {
    let path = platform::login_shell_path();
    let cli = |target: ConnectTarget| AgentCli {
        path: connect::find_on_path(target.bin, path),
        state: connect::state(&target),
        target,
    };
    connect::targets(&exe()).into_iter().map(cli).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_installed_cli_is_connected() {
        let target = connect::targets("kartaro").remove(0);
        let mut cli = AgentCli { target, path: None, state: ConnectState::Connected };
        assert!(!cli.connected());
        assert_eq!((cli.place().as_str(), cli.button()), ("Not found on PATH", "Reconnect"));
        assert_eq!(cli.connect().unwrap_err(), "Claude Code is not on the PATH");
        cli.path = Some("/bin/claude".into());
        assert!(cli.connected());
        assert_eq!(cli.place(), "/bin/claude");
        cli.state = ConnectState::NotConnected;
        assert_eq!((cli.connected(), cli.button(), cli.name()), (false, "Connect", "Claude Code"));
        assert_eq!(find().len(), connect::targets("kartaro").len());
    }
}
