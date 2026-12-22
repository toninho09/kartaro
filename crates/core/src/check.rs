//! The check of a project (P-29): a shell command that an agent move to review must pass.

use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The number of output lines that a failure keeps.
pub const TAIL_LINES: usize = 40;

/// The result of one run of the check command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckOutcome {
    /// `true` when the command ends with exit code 0 in the time limit.
    pub passed: bool,
    /// The exit code. `None` when the time limit stopped the command or a signal ended it.
    pub exit: Option<i32>,
    /// `true` when the time limit stopped the command.
    pub timed_out: bool,
    /// The run time, in seconds.
    pub secs: u32,
    /// The last `TAIL_LINES` lines of stdout and stderr together.
    pub tail: String,
}

impl CheckOutcome {
    /// The first line of a failure, for example `check failed (exit 2, 30 s)`.
    pub fn summary(&self) -> String {
        if self.timed_out {
            format!("check timed out after {} s", self.secs)
        } else if self.passed {
            format!("check passed ({} s)", self.secs)
        } else {
            match self.exit {
                Some(code) => format!("check failed (exit {code}, {} s)", self.secs),
                None => format!("check failed (stopped by a signal, {} s)", self.secs),
            }
        }
    }

    /// The summary and the tail, for the work log and the reply to the agent.
    pub fn report(&self) -> String {
        if self.tail.is_empty() { self.summary() } else { format!("{}:\n{}", self.summary(), self.tail) }
    }
}

/// Runs `sh -c <command>` in `dir`. The command runs in its own process group. At the time limit,
/// the function kills the whole group. Stdout and stderr go to one pipe.
pub fn run(dir: &Path, command: &str, timeout: Duration) -> CheckOutcome {
    run_until(dir, command, timeout, &AtomicBool::new(false)).unwrap_or_else(|| error_outcome("stopped".into()))
}

/// The same as `run`, but `stop` ends the command. Then the result is `None`.
pub fn run_until(dir: &Path, command: &str, timeout: Duration, stop: &AtomicBool) -> Option<CheckOutcome> {
    let start = Instant::now();
    let (mut reader, writer) = match std::io::pipe() {
        Ok(pipe) => pipe,
        Err(e) => return Some(error_outcome(format!("cannot start the check: {e}"))),
    };
    let spawned = writer.try_clone().and_then(|stderr| {
        Command::new("sh")
            .arg("-c")
            .arg(command)
            .current_dir(dir)
            .stdin(Stdio::null())
            .stdout(writer)
            .stderr(stderr)
            .process_group(0)
            .spawn()
    });
    let mut child = match spawned {
        Ok(child) => child,
        Err(e) => return Some(error_outcome(format!("cannot start the check: {e}"))),
    };
    // The `Command` holds the write ends until it drops. The read ends when all the writers close.
    let output = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = reader.read_to_end(&mut bytes);
        bytes
    });
    let mut timed_out = false;
    let mut stopped = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if stop.load(Ordering::Relaxed) => {
                stopped = true;
                kill_group(child.id());
                break child.wait().ok();
            }
            Ok(None) if start.elapsed() >= timeout => {
                timed_out = true;
                kill_group(child.id());
                break child.wait().ok();
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => break None,
        }
    };
    // A process of the group can keep the pipe open after the shell ends. Kill the group so the read ends.
    kill_group(child.id());
    let bytes = output.join().unwrap_or_default();
    if stopped {
        return None;
    }
    let exit = if timed_out { None } else { status.and_then(|s| s.code()) };
    Some(CheckOutcome {
        passed: exit == Some(0),
        exit,
        timed_out,
        secs: start.elapsed().as_secs() as u32,
        tail: tail(&String::from_utf8_lossy(&bytes), TAIL_LINES),
    })
}

/// Sends `SIGKILL` to the process group `pgid`. An empty group gives an error that the function ignores.
///
/// It uses the `kill` of the shell with `--`. `/bin/kill -KILL -<pgid>` of procps 4.0.4 (Ubuntu 24.04)
/// reads the group incorrectly and can send the signal to all the processes of the user.
fn kill_group(pgid: u32) {
    let script = format!("kill -s KILL -- -{pgid}");
    let _ = Command::new("sh").args(["-c", &script]).stderr(Stdio::null()).status();
}

fn error_outcome(text: String) -> CheckOutcome {
    CheckOutcome { passed: false, exit: None, timed_out: false, secs: 0, tail: text }
}

/// The last `n` lines of `text`, without the empty lines at the end.
fn tail(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text.trim_end().lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir() -> std::path::PathBuf {
        std::env::temp_dir()
    }

    #[test]
    fn pass_and_fail() {
        let ok = run(&dir(), "echo hello", Duration::from_secs(10));
        assert!(ok.passed, "{ok:?}");
        assert_eq!(ok.exit, Some(0));
        assert_eq!(ok.tail, "hello");
        let bad = run(&dir(), "echo out; echo err >&2; exit 2", Duration::from_secs(10));
        assert!(!bad.passed);
        assert_eq!(bad.exit, Some(2));
        assert_eq!(bad.tail, "out\nerr");
        assert!(bad.summary().starts_with("check failed (exit 2, "), "{}", bad.summary());
    }

    #[test]
    fn keeps_the_last_lines() {
        let out = run(&dir(), "seq 1 100", Duration::from_secs(10));
        let lines: Vec<&str> = out.tail.lines().collect();
        assert_eq!(lines.len(), TAIL_LINES);
        assert_eq!(lines.last(), Some(&"100"));
    }

    #[test]
    fn a_stop_ends_the_command() {
        let stop = AtomicBool::new(false);
        let start = Instant::now();
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_millis(200));
                stop.store(true, Ordering::Relaxed);
            });
            assert_eq!(run_until(&dir(), "sleep 30 & sleep 30", Duration::from_secs(20), &stop), None);
        });
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn time_limit_kills_the_group() {
        let start = Instant::now();
        let out = run(&dir(), "sleep 30 & sleep 30", Duration::from_millis(300));
        assert!(out.timed_out);
        assert!(!out.passed);
        assert!(start.elapsed() < Duration::from_secs(5));
        assert!(out.summary().starts_with("check timed out after"));
    }
}
