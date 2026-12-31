//! Processes. A process tree is a Unix process group: its ID is the ID of the first process.

use std::io;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};

/// Starts `command` as the first process of a new process tree.
pub fn spawn_tree(command: &mut Command) -> io::Result<Child> {
    command.process_group(0).spawn()
}

/// Asks all the processes of the tree to end.
pub fn ask_tree_to_stop(id: u32) {
    signal_group(id, "TERM");
}

/// Ends all the processes of the tree at once.
pub fn kill_tree(id: u32) {
    signal_group(id, "KILL");
}

/// Sends `signal` to the process group `pgid`. An empty group gives an error that the function ignores.
///
/// It uses the `kill` of the shell with `--`. `/bin/kill -KILL -<pgid>` of procps 4.0.4 (Ubuntu 24.04)
/// reads the group incorrectly and can send the signal to all the processes of the user.
fn signal_group(pgid: u32, signal: &str) {
    let script = format!("kill -s {signal} -- -{pgid}");
    let _ = Command::new("sh").args(["-c", &script]).stderr(Stdio::null()).status();
}

/// A program of a Unix system has no console window of its own.
pub fn leave_console() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::super::super::{all_commands, command_of, process_running, tree_alive};
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn a_program_keeps_its_terminal() {
        assert!(!leave_console());
    }

    #[test]
    fn a_tree_starts_and_stops() {
        let mut child = spawn_tree(Command::new("/bin/sh").args(["-c", "sleep 30; true"])).unwrap();
        let id = child.id();
        assert!(process_running(id) && tree_alive(id));
        assert!(command_of(id).unwrap().contains("sleep 30; true"));
        assert!(all_commands().unwrap().contains("sleep 30; true"));
        ask_tree_to_stop(id);
        // The process is a zombie until `wait`.
        let end = Instant::now() + Duration::from_secs(10);
        while tree_alive(id) {
            assert!(Instant::now() < end, "the tree did not end");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!process_running(id));
        child.wait().unwrap();
        kill_tree(id);
        assert!(!process_running(id));
        assert!(command_of(id).unwrap().trim().is_empty());
    }
}
