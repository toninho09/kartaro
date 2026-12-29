//! Linux: what the system knows of the processes. The program `ps` gives it.

use std::io;
use std::process::{Command, Stdio};

/// `true` when a process with the state `stat` of `ps` works. A zombie (`Z`) already ended,
/// but it stays in the process table until its parent collects it, and `kill -0` still succeeds.
fn working(stat: &str) -> bool {
    !stat.starts_with('Z')
}

/// `true` while the process `pid` exists and is not a zombie.
pub fn process_running(pid: u32) -> bool {
    let Ok(out) = Command::new("ps").args(["-o", "stat=", "-p", &pid.to_string()]).output() else { return true };
    out.status.success() && String::from_utf8_lossy(&out.stdout).lines().any(|line| working(line.trim()))
}

/// `true` while the process tree `pgid` has a process that is not a zombie.
pub fn tree_alive(pgid: u32) -> bool {
    // Not `kill -0 --`: the dash shell (Ubuntu) reads the `--` as a process and fails.
    let script = format!("kill -s 0 -- -{pgid}");
    let exists = Command::new("sh").args(["-c", &script]).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
    if !exists {
        return false;
    }
    let Ok(out) = Command::new("ps").args(["-eo", "pgid=,stat="]).output() else { return true };
    if !out.status.success() {
        return true;
    }
    String::from_utf8_lossy(&out.stdout).lines().any(|line| {
        let mut cols = line.split_whitespace();
        let (Some(g), Some(stat)) = (cols.next(), cols.next()) else { return false };
        g.parse::<u32>().ok() == Some(pgid) && working(stat)
    })
}

/// The command line of the process `pid`. It is empty when there is no such process. An error tells
/// that the system gives no answer, so the caller decides what that means.
pub fn command_of(pid: u32) -> io::Result<String> {
    let out = Command::new("ps").args(["-ww", "-o", "args=", "-p", &pid.to_string()]).output()?;
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The command lines of all the processes. `None` when the system gives no list.
pub fn all_commands() -> Option<String> {
    let out = Command::new("ps").args(["-ww", "-A", "-o", "args="]).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}
