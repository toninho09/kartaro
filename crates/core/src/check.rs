//! The check of a project: a shell command that an agent move to review must pass.
//! Doc: docs/business-rules.md

use std::ffi::OsStr;
use std::io::Read;
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant};

use crate::platform;
use crate::sandbox::Policy;

/// The number of output lines that a failure keeps.
pub const TAIL_LINES: usize = 40;

/// How long the output can stay open after the end of the command.
pub(crate) const PIPE_GRACE: Duration = Duration::from_secs(1);

/// The end of the output of a check that stays in memory. A check can write with no limit.
const TAIL_BYTES: usize = 1024 * 1024;

/// Reads a pipe in a thread. A process in another session (a daemon) can keep the pipe open with
/// no end, so the result does not wait for the end of the pipe without a limit.
pub(crate) struct PipeReader {
    /// `None` after `finish`: the thread then drops what it reads. It does not close the pipe, because
    /// that can stop the daemon.
    bytes: Arc<Mutex<Option<Vec<u8>>>>,
    end: mpsc::Receiver<()>,
}

impl PipeReader {
    pub(crate) fn new(pipe: impl Read + Send + 'static) -> Self {
        Self::last(pipe, usize::MAX)
    }

    /// Keeps only the end of the output: `limit` bytes or a little more.
    fn last(mut pipe: impl Read + Send + 'static, limit: usize) -> Self {
        let bytes = Arc::new(Mutex::new(Some(Vec::new())));
        let (done, end) = mpsc::channel::<()>();
        let out = bytes.clone();
        std::thread::spawn(move || {
            // The drop of `done` tells the end of the pipe.
            let _done = done;
            let mut buffer = [0; 8192];
            loop {
                match pipe.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(n) => {
                        if let Some(out) = out.lock().unwrap_or_else(PoisonError::into_inner).as_mut() {
                            out.extend_from_slice(&buffer[..n]);
                            // Half of the bytes go at once, so that each read does not move the rest.
                            if out.len() / 2 > limit {
                                out.drain(..out.len() - limit);
                            }
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
        });
        Self { bytes, end }
    }

    /// The output up to the end of the pipe, or the output after `grace` when the pipe stays open.
    pub(crate) fn finish(self, grace: Duration) -> Vec<u8> {
        let _ = self.end.recv_timeout(grace);
        self.bytes.lock().unwrap_or_else(PoisonError::into_inner).take().unwrap_or_default()
    }
}

/// The end of the report of a check that passed the time limit two times.
const TWICE: &str =
    "\n\nThe check passed the time limit two times. Kartaro ran it again after the first time, with the same result.";

/// The result of one check command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandState {
    /// The command ends with exit code 0 in its time limit.
    Passed,
    /// The command ends with this exit code.
    Failed(i32),
    /// The time limit stopped the command.
    TimedOut,
    /// The command did not start.
    CouldNotStart,
    /// A signal ended the command.
    Signal,
    /// The check stopped before this command.
    NotRun,
    /// A parallel check stopped this command after another command did not pass.
    Stopped,
}

/// The result of one command of a check list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandResult {
    pub command: String,
    pub state: CommandState,
    /// The run time, in seconds.
    pub secs: u32,
    /// The last `TAIL_LINES` lines of the command output.
    pub tail: String,
}

/// The longest command in the text of a check run, in characters.
const COMMAND_CHARS: usize = 120;

/// The result of one run of the check command.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CheckOutcome {
    /// What ran, for the texts: `check` or `setup`.
    pub name: &'static str,
    /// `true` when the command ends with exit code 0 in the time limit.
    pub passed: bool,
    /// The exit code. `None` when the time limit stopped the command or a signal ended it.
    pub exit: Option<i32>,
    /// `true` when the time limit stopped the command.
    pub timed_out: bool,
    /// `true` when the time limit stopped also the second run of the command.
    pub timed_out_again: bool,
    /// The run time, in seconds.
    pub secs: u32,
    /// The last `TAIL_LINES` lines of stdout and stderr together.
    pub tail: String,
    /// The result of each command, in order.
    pub commands: Vec<CommandResult>,
}

impl CheckOutcome {
    /// The first line of a failure, for example `check failed (exit 2, 30 s)`.
    pub fn summary(&self) -> String {
        if self.timed_out {
            format!("{} timed out after {} s", self.name, self.secs)
        } else if self.passed {
            format!("{} passed ({} s)", self.name, self.secs)
        } else {
            match self.exit {
                Some(code) => format!("{} failed (exit {code}, {} s)", self.name, self.secs),
                None => format!("{} failed (stopped by a signal, {} s)", self.name, self.secs),
            }
        }
    }

    /// `true` when at least one command ran.
    pub fn ran(&self) -> bool {
        !self.commands.is_empty()
    }

    /// The summary and the tail, for the setup command.
    pub fn report(&self) -> String {
        let mut text =
            if self.tail.is_empty() { self.summary() } else { format!("{}:\n{}", self.summary(), self.tail) };
        if self.timed_out_again {
            text.push_str(TWICE);
        }
        text
    }
}

/// The text of a check run for the work log, the reply to the agent and the comment.
/// The text has at most `max` bytes. The command lines stay complete. A cut starts at the output.
pub fn log_text(outcome: &CheckOutcome, max: usize) -> String {
    let mut head = String::from(if outcome.passed { "check passed" } else { "check failed" });
    for result in &outcome.commands {
        head.push('\n');
        head.push_str(&command_line(result));
    }
    if outcome.passed {
        return head;
    }
    let failed: Vec<&CommandResult> = outcome.commands.iter().filter(|r| is_failure(r.state)).collect();
    if failed.len() > 1 && failed.iter().any(|r| !r.tail.is_empty()) {
        return multi_failure_log(&head, &failed, max, outcome.timed_out_again);
    }
    let output = output_text(outcome);
    if output.is_empty() {
        return head;
    }
    let full_room = max.saturating_sub(head.len() + 1);
    if output.len() <= full_room {
        return format!("{head}\n{output}");
    }
    let room = full_room.saturating_sub('…'.len_utf8());
    if room == 0 {
        return head;
    }
    let mut start = output.len() - room;
    while start < output.len() && !output.is_char_boundary(start) {
        start += 1;
    }
    format!("{head}\n…{}", &output[start..])
}

/// `true` for a command that did not pass.
fn is_failure(state: CommandState) -> bool {
    !matches!(state, CommandState::Passed | CommandState::NotRun | CommandState::Stopped)
}

/// The log with the output of each failed command, each after a line with its command.
fn multi_failure_log(head: &str, failed: &[&CommandResult], max: usize, timed_out_again: bool) -> String {
    let blocks: Vec<(String, &str)> =
        failed.iter().filter(|r| !r.tail.is_empty()).map(|r| (one_line(&r.command), r.tail.as_str())).collect();
    if blocks.is_empty() {
        return head.to_string();
    }
    let twice = timed_out_again.then(|| TWICE.trim_start_matches('\n'));
    let build = |outputs: Vec<String>| -> String {
        let mut out = String::from(head);
        for (i, ((command, _), output)) in blocks.iter().zip(outputs).enumerate() {
            out.push('\n');
            out.push_str(command);
            out.push('\n');
            out.push_str(&output);
            if twice.is_some() && i + 1 == blocks.len() {
                out.push_str("\n\n");
                out.push_str(twice.unwrap_or_default());
            }
        }
        out
    };
    let full: Vec<String> = blocks.iter().map(|(_, tail)| (*tail).to_string()).collect();
    let full_text = build(full);
    if full_text.len() <= max {
        return full_text;
    }
    // Keep every command line. Divide the remaining room between the outputs.
    let overhead = 1 + blocks.iter().map(|(c, _)| c.len() + 1).sum::<usize>();
    let note = twice.map_or(0, |t| 2 + t.len());
    let room = max.saturating_sub(head.len() + overhead + note);
    if room == 0 {
        return head.to_string();
    }
    let share = room / blocks.len();
    let outputs: Vec<String> = blocks.iter().map(|(_, tail)| keep_end(tail, share)).collect();
    build(outputs)
}

/// Keeps the end of `text` in at most `room` bytes. A cut starts with `…`.
fn keep_end(text: &str, room: usize) -> String {
    if text.len() <= room {
        return text.to_string();
    }
    let room = room.saturating_sub('…'.len_utf8());
    if room == 0 {
        return String::new();
    }
    let mut start = text.len() - room;
    while start < text.len() && !text.is_char_boundary(start) {
        start += 1;
    }
    format!("…{}", &text[start..])
}

/// One line for a command in the text of a check run.
fn command_line(result: &CommandResult) -> String {
    let command = one_line(&result.command);
    match result.state {
        CommandState::Passed => format!("✓ {command}: passed ({} s)", result.secs),
        CommandState::Failed(code) => format!("✗ {command}: failed (exit {code}, {} s)", result.secs),
        CommandState::TimedOut => format!("✗ {command}: timed out after {} s", result.secs),
        CommandState::CouldNotStart | CommandState::Signal => format!("✗ {command}: cannot run"),
        CommandState::NotRun => format!("– {command}: not run"),
        CommandState::Stopped => format!("– {command}: stopped ({} s)", result.secs),
    }
}

/// The first line of a command, with at most `COMMAND_CHARS` characters.
fn one_line(command: &str) -> String {
    let first = command.lines().next().unwrap_or_default().trim();
    if first.chars().count() <= COMMAND_CHARS {
        return first.into();
    }
    let start: String = first.chars().take(COMMAND_CHARS - 1).collect();
    format!("{}…", start.trim_end())
}

/// The output of a failed check, with the note of two time limits.
fn output_text(outcome: &CheckOutcome) -> String {
    let twice = if outcome.timed_out_again { TWICE.trim_start_matches('\n') } else { "" };
    match (outcome.tail.is_empty(), twice.is_empty()) {
        (true, true) => String::new(),
        (false, true) => outcome.tail.clone(),
        (true, false) => twice.into(),
        (false, false) => format!("{}\n\n{twice}", outcome.tail),
    }
}

/// Runs `command` with the shell in `dir`. The command has its own process tree. At the time limit,
/// the function kills the whole tree. Stdout and stderr go to one pipe.
pub fn run(dir: &Path, command: &str, timeout: Duration) -> CheckOutcome {
    run_until(dir, command, timeout, || false).unwrap_or_else(|| error_outcome("stopped".into(), command))
}

/// The same as `run`, but the command ends when `stop` gives `true`. Then the result is `None`.
pub fn run_until(dir: &Path, command: &str, timeout: Duration, stop: impl Fn() -> bool) -> Option<CheckOutcome> {
    run_with(dir, command, &[], None, timeout, stop)
}

/// The same as `run_until`, with more environment variables. With a `sandbox`, the command runs in it
/// (A-41).
pub fn run_with(
    dir: &Path,
    command: &str,
    env: &[(&str, &OsStr)],
    sandbox: Option<&Policy>,
    timeout: Duration,
    stop: impl Fn() -> bool,
) -> Option<CheckOutcome> {
    run_one(dir, command, env, sandbox, timeout, stop, "check")
}

/// Runs the check list in one folder with its mode and its option for a failure.
/// `Stop` ends the run at the first command that does not pass: sequential marks the next commands
/// `NotRun`, and parallel stops the other commands and marks them `Stopped`. `RunAll` runs each
/// command to its end. The full result takes the exit code and the time limit of the first command in
/// list order that failed or reached its time limit. `None` when `stop` gives `true` between or
/// during commands.
pub fn run_commands(
    dir: &Path,
    commands: &[crate::CheckItem],
    mode: crate::CheckMode,
    on_failure: crate::CheckOnFailure,
    sandbox: Option<&Policy>,
    stop: impl Fn() -> bool,
) -> Option<CheckOutcome> {
    match mode {
        crate::CheckMode::Sequential => run_sequential(dir, commands, on_failure, sandbox, stop),
        crate::CheckMode::Parallel => run_parallel(dir, commands, on_failure, sandbox, stop),
    }
}

/// The state of the full result from the first failure in list order. A command that failed or reached
/// its time limit has priority over a command that could not run.
fn full_failure(results: &[CommandResult]) -> Option<&CommandResult> {
    results
        .iter()
        .find(|r| matches!(r.state, CommandState::Failed(_) | CommandState::TimedOut))
        .or_else(|| results.iter().find(|r| matches!(r.state, CommandState::CouldNotStart | CommandState::Signal)))
}

fn full_outcome(results: Vec<CommandResult>, secs: u32) -> CheckOutcome {
    match full_failure(&results) {
        Some(chosen) => CheckOutcome {
            name: "check",
            passed: false,
            exit: match chosen.state {
                CommandState::Failed(code) => Some(code),
                _ => None,
            },
            timed_out: matches!(chosen.state, CommandState::TimedOut),
            timed_out_again: false,
            secs,
            tail: chosen.tail.clone(),
            commands: results,
        },
        None => {
            CheckOutcome { name: "check", passed: true, exit: Some(0), secs, commands: results, ..Default::default() }
        }
    }
}

fn run_sequential(
    dir: &Path,
    commands: &[crate::CheckItem],
    on_failure: crate::CheckOnFailure,
    sandbox: Option<&Policy>,
    stop: impl Fn() -> bool,
) -> Option<CheckOutcome> {
    let mut results = Vec::with_capacity(commands.len());
    let mut total_secs = 0u32;
    for (i, item) in commands.iter().enumerate() {
        if stop() {
            return None;
        }
        let timeout = Duration::from_secs(item.timeout_s.max(1) as u64);
        let out = run_one(dir, &item.command, &[], sandbox, timeout, &stop, "check")?;
        total_secs = total_secs.saturating_add(out.secs);
        let mut result = out.commands.first().cloned().unwrap_or(CommandResult {
            command: item.command.clone(),
            state: CommandState::CouldNotStart,
            secs: out.secs,
            tail: String::new(),
        });
        if !out.passed && on_failure == crate::CheckOnFailure::RunAll {
            result.tail = out.tail.clone();
        }
        results.push(result);
        if !out.passed && on_failure == crate::CheckOnFailure::Stop {
            for rest in &commands[i + 1..] {
                results.push(CommandResult {
                    command: rest.command.clone(),
                    state: CommandState::NotRun,
                    secs: 0,
                    tail: String::new(),
                });
            }
            return Some(CheckOutcome { secs: total_secs, commands: results, ..out });
        }
    }
    if on_failure == crate::CheckOnFailure::RunAll {
        return Some(full_outcome(results, total_secs));
    }
    Some(CheckOutcome {
        name: "check",
        passed: true,
        exit: Some(0),
        secs: total_secs,
        commands: results,
        ..Default::default()
    })
}

enum ParallelResult {
    Done(CheckOutcome),
    Stopped { command: String, secs: u32 },
    HumanStopped,
}

fn run_parallel(
    dir: &Path,
    commands: &[crate::CheckItem],
    on_failure: crate::CheckOnFailure,
    sandbox: Option<&Policy>,
    stop: impl Fn() -> bool,
) -> Option<CheckOutcome> {
    if stop() {
        return None;
    }
    let started = Instant::now();
    let human_stop = AtomicBool::new(false);
    let failure_stop = AtomicBool::new(false);
    let (tx, rx) = mpsc::channel::<(usize, ParallelResult)>();
    let mut results: Vec<Option<CommandResult>> = (0..commands.len()).map(|_| None).collect();
    // The failure that is first in list order, with its index.
    let mut chosen_failure: Option<(usize, CheckOutcome)> = None;
    let mut human_stopped = false;
    std::thread::scope(|scope| {
        for (i, item) in commands.iter().enumerate() {
            let tx = tx.clone();
            let human_stop = &human_stop;
            let failure_stop = &failure_stop;
            scope.spawn(move || {
                let command_start = Instant::now();
                let timeout = Duration::from_secs(item.timeout_s.max(1) as u64);
                let stop = || human_stop.load(Ordering::Relaxed) || failure_stop.load(Ordering::Relaxed);
                let result = match run_one(dir, &item.command, &[], sandbox, timeout, stop, "check") {
                    Some(out) => ParallelResult::Done(out),
                    None if human_stop.load(Ordering::Relaxed) => ParallelResult::HumanStopped,
                    None => ParallelResult::Stopped {
                        command: item.command.clone(),
                        secs: command_start.elapsed().as_secs() as u32,
                    },
                };
                let _ = tx.send((i, result));
            });
        }
        drop(tx);
        let mut remaining = commands.len();
        while remaining > 0 {
            if !human_stopped && stop() {
                human_stopped = true;
                human_stop.store(true, Ordering::Relaxed);
            }
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok((i, result)) => {
                    remaining -= 1;
                    match result {
                        ParallelResult::Done(out) => {
                            let mut command = out.commands.first().cloned().unwrap_or(CommandResult {
                                command: commands[i].command.clone(),
                                state: CommandState::CouldNotStart,
                                secs: out.secs,
                                tail: String::new(),
                            });
                            if !out.passed && on_failure == crate::CheckOnFailure::RunAll {
                                command.tail = out.tail.clone();
                            }
                            results[i] = Some(command);
                            if !out.passed
                                && on_failure == crate::CheckOnFailure::Stop
                                && chosen_failure.as_ref().is_none_or(|(first, _)| i < *first)
                                && !human_stopped
                            {
                                chosen_failure = Some((i, out));
                                failure_stop.store(true, Ordering::Relaxed);
                            }
                        }
                        ParallelResult::Stopped { command, secs } => {
                            results[i] = Some(CommandResult {
                                command,
                                state: CommandState::Stopped,
                                secs,
                                tail: String::new(),
                            });
                        }
                        ParallelResult::HumanStopped => {}
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    });
    if human_stopped {
        return None;
    }
    let secs = started.elapsed().as_secs() as u32;
    let commands = commands
        .iter()
        .enumerate()
        .map(|(i, item)| {
            results[i].clone().unwrap_or(CommandResult {
                command: item.command.clone(),
                state: CommandState::NotRun,
                secs: 0,
                tail: String::new(),
            })
        })
        .collect();
    if on_failure == crate::CheckOnFailure::Stop {
        return Some(match chosen_failure {
            Some((_, out)) => CheckOutcome { secs, commands, ..out },
            None => CheckOutcome { name: "check", passed: true, exit: Some(0), secs, commands, ..Default::default() },
        });
    }
    Some(full_outcome(commands, secs))
}

fn run_one(
    dir: &Path,
    command: &str,
    env: &[(&str, &OsStr)],
    sandbox: Option<&Policy>,
    timeout: Duration,
    stop: impl Fn() -> bool,
    name: &'static str,
) -> Option<CheckOutcome> {
    let start = Instant::now();
    if let Err(e) = platform::shell_ready() {
        return Some(error_outcome(format!("cannot start the check: {e}"), command));
    }
    let (reader, writer) = match std::io::pipe() {
        Ok(pipe) => pipe,
        Err(e) => return Some(error_outcome(format!("cannot start the check: {e}"), command)),
    };
    let spawned = writer.try_clone().and_then(|stderr| {
        let mut shell = match sandbox {
            Some(policy) => platform::sandbox_command(policy, &["sh", "-c", command].map(Into::into))?,
            None => platform::shell_command(command),
        };
        platform::spawn_tree(
            shell.envs(env.iter().copied()).current_dir(dir).stdin(Stdio::null()).stdout(writer).stderr(stderr),
        )
    });
    let mut child = match spawned {
        Ok(child) => child,
        Err(e) => return Some(error_outcome(format!("cannot start the check: {e}"), command)),
    };
    // The `Command` holds the write ends until it drops. The read ends when all the writers close.
    let output = PipeReader::last(reader, TAIL_BYTES);
    let mut timed_out = false;
    let mut stopped = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if stop() => {
                stopped = true;
                platform::kill_tree(child.id());
                break child.wait().ok();
            }
            Ok(None) if start.elapsed() >= timeout => {
                timed_out = true;
                platform::kill_tree(child.id());
                break child.wait().ok();
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => break None,
        }
    };
    // A process of the tree can keep the pipe open after the shell ends. Kill the tree so the read ends.
    platform::kill_tree(child.id());
    let bytes = output.finish(PIPE_GRACE);
    if stopped {
        return None;
    }
    let exit = if timed_out { None } else { status.and_then(|s| s.code()) };
    let secs = start.elapsed().as_secs() as u32;
    let state = if timed_out {
        CommandState::TimedOut
    } else {
        match exit {
            Some(0) => CommandState::Passed,
            Some(code) => CommandState::Failed(code),
            None => CommandState::Signal,
        }
    };
    let tail = tail(&String::from_utf8_lossy(&bytes), TAIL_LINES);
    Some(CheckOutcome {
        name,
        passed: exit == Some(0),
        exit,
        timed_out,
        timed_out_again: false,
        secs,
        commands: vec![CommandResult { command: command.to_string(), state, secs, tail: tail.clone() }],
        tail,
    })
}

fn error_outcome(text: String, command: &str) -> CheckOutcome {
    CheckOutcome {
        name: "check",
        passed: false,
        exit: None,
        timed_out: false,
        timed_out_again: false,
        secs: 0,
        tail: text,
        commands: vec![CommandResult {
            command: command.to_string(),
            state: CommandState::CouldNotStart,
            secs: 0,
            tail: String::new(),
        }],
    }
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
    fn a_long_output_keeps_its_end() {
        let text = "0123456789".repeat(10_000);
        let bytes = PipeReader::last(std::io::Cursor::new(text.clone().into_bytes()), 1000).finish(PIPE_GRACE);
        assert!(bytes.len() >= 1000 && bytes.len() < 20_000, "{}", bytes.len());
        assert!(text.as_bytes().ends_with(&bytes));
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
    fn a_signal_or_a_missing_folder_is_a_failure() {
        let killed = run(&dir(), "kill -9 $$", Duration::from_secs(10));
        assert!(!killed.passed && killed.summary().starts_with("check failed ("), "{killed:?}");
        let missing = run(&dir().join("kartaro-no-folder"), "true", Duration::from_secs(10));
        assert!(!missing.passed && !missing.tail.is_empty(), "{missing:?}");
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
            assert_eq!(
                run_until(&dir(), "sleep 30 & sleep 30", Duration::from_secs(20), || stop.load(Ordering::Relaxed)),
                None
            );
        });
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_daemon_does_not_block_the_end() {
        // `set -m` puts the child in its own process group, so the kill does not reach it.
        let start = Instant::now();
        let out = run(&dir(), "set -m; sleep 8 & echo done", Duration::from_secs(20));
        assert!(out.passed, "{out:?}");
        assert!(out.tail.contains("done"), "{out:?}");
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    fn list_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("kartaro-check-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn item(command: &str, timeout_s: i64) -> crate::CheckItem {
        crate::CheckItem { command: command.into(), timeout_s }
    }

    #[test]
    fn the_check_list_runs_in_order_and_stops_at_the_first_failure() {
        let dir = list_dir("list-fail");
        let marker = dir.join("third");
        let commands = [
            item("echo one >> order", 10),
            item("echo two >> order; echo bad; exit 2", 10),
            item(&format!("touch '{}'", marker.display()), 10),
        ];
        let out =
            run_commands(&dir, &commands, crate::CheckMode::Sequential, crate::CheckOnFailure::Stop, None, || false)
                .unwrap();
        assert!(!out.passed);
        assert_eq!(out.exit, Some(2));
        assert_eq!(out.tail, "bad");
        assert_eq!(
            out.commands.iter().map(|c| (c.command.as_str(), c.state)).collect::<Vec<_>>(),
            [
                ("echo one >> order", CommandState::Passed),
                ("echo two >> order; echo bad; exit 2", CommandState::Failed(2)),
                (commands[2].command.as_str(), CommandState::NotRun),
            ]
        );
        assert_eq!(std::fs::read_to_string(dir.join("order")).unwrap(), "one\ntwo\n");
        assert!(!marker.exists());

        let commands = [item("true", 10), item("echo ok >> order", 10)];
        let out =
            run_commands(&dir, &commands, crate::CheckMode::Sequential, crate::CheckOnFailure::Stop, None, || false)
                .unwrap();
        assert!(out.passed);
        assert_eq!(out.exit, Some(0));
        assert_eq!(out.commands.iter().map(|c| c.state).collect::<Vec<_>>(), [CommandState::Passed; 2]);
        assert_eq!(std::fs::read_to_string(dir.join("order")).unwrap(), "one\ntwo\nok\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_command_has_its_own_time_limit() {
        let dir = list_dir("list-timeout");
        let commands = [item("true", 10), item("sleep 30", 1), item("true", 10)];
        let start = Instant::now();
        let out =
            run_commands(&dir, &commands, crate::CheckMode::Sequential, crate::CheckOnFailure::Stop, None, || false)
                .unwrap();
        assert!(!out.passed && out.timed_out);
        assert!(start.elapsed() < Duration::from_secs(5));
        assert_eq!(
            out.commands.iter().map(|c| c.state).collect::<Vec<_>>(),
            [CommandState::Passed, CommandState::TimedOut, CommandState::NotRun]
        );
        assert!(out.summary().starts_with("check timed out after"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_stop_between_the_commands_gives_none() {
        let dir = list_dir("list-stop");
        let marker = dir.join("ran");
        let stop = || marker.exists();
        let commands = [item(&format!("touch '{}'", marker.display()), 10), item("echo no > second", 10)];
        assert_eq!(
            run_commands(&dir, &commands, crate::CheckMode::Sequential, crate::CheckOnFailure::Stop, None, stop),
            None
        );
        assert!(!dir.join("second").exists());

        let running = std::sync::atomic::AtomicBool::new(false);
        let commands = [item("sleep 30", 20)];
        let start = Instant::now();
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_millis(200));
                running.store(true, Ordering::Relaxed);
            });
            assert_eq!(
                run_commands(&dir, &commands, crate::CheckMode::Sequential, crate::CheckOnFailure::Stop, None, || {
                    running.load(Ordering::Relaxed)
                }),
                None
            );
        });
        assert!(start.elapsed() < Duration::from_secs(5));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn outcome(passed: bool, tail: &str, commands: Vec<CommandResult>) -> CheckOutcome {
        CheckOutcome {
            name: "check",
            passed,
            exit: passed.then_some(0).or(Some(2)),
            timed_out: false,
            timed_out_again: false,
            secs: commands.iter().map(|c| c.secs).sum(),
            tail: tail.into(),
            commands,
        }
    }

    fn result(command: &str, state: CommandState, secs: u32) -> CommandResult {
        CommandResult { command: command.into(), state, secs, tail: String::new() }
    }

    #[test]
    fn the_text_of_a_passed_run_has_all_commands() {
        let out = outcome(
            true,
            "",
            vec![result("make fmt-check", CommandState::Passed, 3), result("make test", CommandState::Passed, 41)],
        );
        assert_eq!(
            log_text(&out, crate::MAX_TEXT_BYTES),
            "check passed\n✓ make fmt-check: passed (3 s)\n✓ make test: passed (41 s)"
        );
    }

    #[test]
    fn the_text_of_a_run_that_fails_at_the_second_command() {
        let out = outcome(
            false,
            "boom\nerr",
            vec![
                result("make fmt-check", CommandState::Passed, 3),
                result("make test", CommandState::Failed(2), 41),
                result("make deny", CommandState::NotRun, 0),
            ],
        );
        assert_eq!(
            log_text(&out, crate::MAX_TEXT_BYTES),
            "check failed\n✓ make fmt-check: passed (3 s)\n✗ make test: failed (exit 2, 41 s)\n\
             – make deny: not run\nboom\nerr"
        );
    }

    #[test]
    fn the_text_of_a_stopped_command() {
        let out = outcome(
            false,
            "boom",
            vec![
                result("make fmt-check", CommandState::Passed, 3),
                result("make test", CommandState::Failed(2), 41),
                result("make deny", CommandState::Stopped, 12),
            ],
        );
        assert_eq!(
            log_text(&out, crate::MAX_TEXT_BYTES),
            "check failed\n✓ make fmt-check: passed (3 s)\n✗ make test: failed (exit 2, 41 s)\n\
             – make deny: stopped (12 s)\nboom"
        );
    }

    #[test]
    fn two_commands_that_wait_for_each_other_pass_only_in_parallel() {
        let dir = list_dir("parallel-pair");
        let (a, b) = (dir.join("a"), dir.join("b"));
        let commands = [
            item(&format!("touch '{}'; while [ ! -f '{}' ]; do sleep 0.05; done", a.display(), b.display()), 10),
            item(&format!("touch '{}'; while [ ! -f '{}' ]; do sleep 0.05; done", b.display(), a.display()), 10),
        ];
        let out =
            run_commands(&dir, &commands, crate::CheckMode::Parallel, crate::CheckOnFailure::Stop, None, || false)
                .unwrap();
        assert!(out.passed, "{out:?}");
        assert_eq!(out.commands.iter().map(|c| c.state).collect::<Vec<_>>(), [CommandState::Passed; 2]);

        let _ = std::fs::remove_file(&a);
        let _ = std::fs::remove_file(&b);
        let short = [item(&commands[0].command, 1), item(&commands[1].command, 1)];
        let out = run_commands(&dir, &short, crate::CheckMode::Sequential, crate::CheckOnFailure::Stop, None, || false)
            .unwrap();
        assert!(out.timed_out && !out.passed, "{out:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_first_failure_stops_the_other_commands_and_keeps_the_order() {
        let dir = list_dir("parallel-fail");
        let pid_file = dir.join("pid");
        let passed = dir.join("passed");
        let long = format!("echo $$ > '{}'; sleep 30", pid_file.display());
        let fail = format!(
            "while [ ! -f '{}' ] || [ ! -f '{}' ]; do sleep 0.02; done; sleep 0.1; echo bad; exit 2",
            pid_file.display(),
            passed.display()
        );
        let pass = format!("touch '{}'", passed.display());
        let commands = [item(&long, 60), item(&fail, 60), item(&pass, 60)];
        let start = Instant::now();
        let out =
            run_commands(&dir, &commands, crate::CheckMode::Parallel, crate::CheckOnFailure::Stop, None, || false)
                .unwrap();
        assert!(start.elapsed() < std::time::Duration::from_secs(5), "{:?}", start.elapsed());
        assert!(!out.passed);
        assert_eq!((out.exit, out.tail.as_str()), (Some(2), "bad"));
        assert_eq!(
            out.commands.iter().map(|c| (c.command.as_str(), c.state)).collect::<Vec<_>>(),
            [
                (long.as_str(), CommandState::Stopped),
                (fail.as_str(), CommandState::Failed(2)),
                (pass.as_str(), CommandState::Passed),
            ]
        );
        let pid: u32 = std::fs::read_to_string(&pid_file).unwrap().trim().parse().unwrap();
        let end = Instant::now() + std::time::Duration::from_secs(2);
        while platform::process_running(pid) && Instant::now() < end {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(!platform::process_running(pid), "the stopped command still runs");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_time_limit_stops_the_other_commands() {
        let dir = list_dir("parallel-timeout");
        let started = dir.join("started");
        let long = format!("touch '{}'; sleep 30", started.display());
        let slow = format!("while [ ! -f '{}' ]; do sleep 0.02; done; sleep 30", started.display());
        let commands = [item(&long, 60), item(&slow, 1)];
        let start = Instant::now();
        let out =
            run_commands(&dir, &commands, crate::CheckMode::Parallel, crate::CheckOnFailure::Stop, None, || false)
                .unwrap();
        assert!(start.elapsed() < std::time::Duration::from_secs(5), "{:?}", start.elapsed());
        assert!(!out.passed && out.timed_out, "{out:?}");
        assert_eq!(
            out.commands.iter().map(|c| c.state).collect::<Vec<_>>(),
            [CommandState::Stopped, CommandState::TimedOut]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_stop_in_parallel_gives_none() {
        let dir = list_dir("parallel-stop");
        let running = AtomicBool::new(false);
        let commands = [item("sleep 30", 20), item("sleep 30", 20)];
        let start = Instant::now();
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(200));
                running.store(true, Ordering::Relaxed);
            });
            assert_eq!(
                run_commands(&dir, &commands, crate::CheckMode::Parallel, crate::CheckOnFailure::Stop, None, || {
                    running.load(Ordering::Relaxed)
                }),
                None
            );
        });
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_results_of_a_passing_parallel_run_keep_the_order() {
        let dir = list_dir("parallel-order");
        let commands = [item("sleep 0.3", 10), item("true", 10)];
        let out =
            run_commands(&dir, &commands, crate::CheckMode::Parallel, crate::CheckOnFailure::Stop, None, || false)
                .unwrap();
        assert!(out.passed);
        assert_eq!(
            out.commands.iter().map(|c| (c.command.as_str(), c.state)).collect::<Vec<_>>(),
            [("sleep 0.3", CommandState::Passed), ("true", CommandState::Passed)]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_text_of_a_time_limit_and_a_command_that_cannot_run() {
        let timed = outcome(false, "", vec![result("make test", CommandState::TimedOut, 300)]);
        assert_eq!(log_text(&timed, crate::MAX_TEXT_BYTES), "check failed\n✗ make test: timed out after 300 s");
        for state in [CommandState::CouldNotStart, CommandState::Signal] {
            let out = outcome(false, "", vec![result("make test", state, 0)]);
            assert_eq!(log_text(&out, crate::MAX_TEXT_BYTES), "check failed\n✗ make test: cannot run");
        }
    }

    #[test]
    fn a_command_uses_one_short_line() {
        let command = "echo one\necho two";
        let long = "x".repeat(200);
        let out =
            outcome(false, "", vec![result(command, CommandState::Passed, 1), result(&long, CommandState::NotRun, 0)]);
        let text = log_text(&out, crate::MAX_TEXT_BYTES);
        assert_eq!(text.lines().count(), 3, "{text}");
        assert!(text.contains("✓ echo one: passed (1 s)"), "{text}");
        assert!(text.contains(&format!("– {}…: not run", "x".repeat(119))), "{text}");
    }

    #[test]
    fn a_long_output_keeps_the_command_lines_and_its_end() {
        let tail = format!("{}{}", "a".repeat(20_000), "END");
        let out = outcome(
            false,
            &tail,
            vec![
                result("make fmt-check", CommandState::Passed, 3),
                result("make test", CommandState::Failed(2), 41),
                result("make deny", CommandState::NotRun, 0),
            ],
        );
        let text = log_text(&out, crate::MAX_TEXT_BYTES);
        assert!(text.len() <= crate::MAX_TEXT_BYTES, "{}", text.len());
        assert!(text.starts_with("check failed\n✓ make fmt-check: passed (3 s)\n✗ make test: failed (exit 2, 41 s)\n– make deny: not run\n…"), "{text}");
        assert!(text.ends_with("END"), "{text}");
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
    #[test]
    fn run_all_sequential_runs_every_command_and_keeps_both_outputs() {
        let dir = list_dir("run-all-sequential");
        let commands = [item("echo first; exit 2", 10), item("echo good", 10), item("echo third; exit 3", 10)];
        let out =
            run_commands(&dir, &commands, crate::CheckMode::Sequential, crate::CheckOnFailure::RunAll, None, || false)
                .unwrap();
        assert!(!out.passed);
        assert_eq!((out.exit, out.timed_out), (Some(2), false));
        assert_eq!(
            out.commands.iter().map(|c| c.state).collect::<Vec<_>>(),
            [CommandState::Failed(2), CommandState::Passed, CommandState::Failed(3)]
        );
        let text = log_text(&out, crate::MAX_TEXT_BYTES);
        assert!(text.contains("✗ echo first; exit 2: failed (exit 2, "), "{text}");
        assert!(text.contains("✓ echo good: passed ("), "{text}");
        assert!(text.contains("✗ echo third; exit 3: failed (exit 3, "), "{text}");
        assert!(text.contains("\necho first; exit 2\nfirst\necho third; exit 3\nthird"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn run_all_parallel_runs_every_command_and_keeps_both_outputs() {
        let dir = list_dir("run-all-parallel");
        let commands =
            [item("echo first; exit 2", 10), item("sleep 0.2; echo good", 10), item("echo third; exit 3", 10)];
        let out =
            run_commands(&dir, &commands, crate::CheckMode::Parallel, crate::CheckOnFailure::RunAll, None, || false)
                .unwrap();
        assert!(!out.passed);
        assert_eq!((out.exit, out.timed_out), (Some(2), false));
        assert_eq!(
            out.commands.iter().map(|c| c.state).collect::<Vec<_>>(),
            [CommandState::Failed(2), CommandState::Passed, CommandState::Failed(3)]
        );
        let text = log_text(&out, crate::MAX_TEXT_BYTES);
        assert!(text.contains("\necho first; exit 2\nfirst"), "{text}");
        assert!(text.contains("\necho third; exit 3\nthird"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stop_still_ends_the_run_at_the_first_failure() {
        let dir = list_dir("run-stop");
        let marker = dir.join("third");
        let commands =
            [item("echo bad; exit 2", 10), item("echo good", 10), item(&format!("touch '{}'", marker.display()), 10)];
        let out =
            run_commands(&dir, &commands, crate::CheckMode::Sequential, crate::CheckOnFailure::Stop, None, || false)
                .unwrap();
        assert_eq!(out.exit, Some(2));
        assert_eq!(
            out.commands.iter().map(|c| c.state).collect::<Vec<_>>(),
            [CommandState::Failed(2), CommandState::NotRun, CommandState::NotRun]
        );
        assert_eq!(out.tail, "bad");
        assert!(!marker.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_time_limit_does_not_stop_the_other_commands_with_run_all() {
        let dir = list_dir("run-all-timeout");
        let commands = [item("sleep 30", 1), item("echo after", 10)];
        let start = Instant::now();
        let out =
            run_commands(&dir, &commands, crate::CheckMode::Sequential, crate::CheckOnFailure::RunAll, None, || false)
                .unwrap();
        assert!(start.elapsed() < Duration::from_secs(5), "{:?}", start.elapsed());
        assert!(out.timed_out && !out.passed);
        assert_eq!(
            out.commands.iter().map(|c| c.state).collect::<Vec<_>>(),
            [CommandState::TimedOut, CommandState::Passed]
        );

        let started = dir.join("started");
        let long = format!("touch '{}'; sleep 2", started.display());
        let slow = format!("while [ ! -f '{}' ]; do sleep 0.02; done; sleep 30", started.display());
        let commands = [item(&long, 60), item(&slow, 1)];
        let start = Instant::now();
        let out =
            run_commands(&dir, &commands, crate::CheckMode::Parallel, crate::CheckOnFailure::RunAll, None, || false)
                .unwrap();
        assert!(start.elapsed() < Duration::from_secs(5), "{:?}", start.elapsed());
        assert_eq!(
            out.commands.iter().map(|c| c.state).collect::<Vec<_>>(),
            [CommandState::Passed, CommandState::TimedOut]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg_attr(windows, ignore = "the shell of Windows has no exit by a signal")]
    fn a_real_failure_has_priority_over_a_command_that_cannot_run() {
        for mode in [crate::CheckMode::Sequential, crate::CheckMode::Parallel] {
            let dir = list_dir("run-all-priority");
            let commands = [item("kill -9 $$", 10), item("exit 2", 10)];
            let out = run_commands(&dir, &commands, mode, crate::CheckOnFailure::RunAll, None, || false).unwrap();
            assert_eq!((out.exit, out.timed_out), (Some(2), false), "{mode:?} {out:?}");
            assert!(!out.passed);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn two_long_failure_outputs_stay_in_the_limit_and_keep_their_ends() {
        let tail1 = format!("{}END-ONE", "a".repeat(20_000));
        let tail2 = format!("{}END-TWO", "b".repeat(20_000));
        let out = CheckOutcome {
            name: "check",
            passed: false,
            exit: Some(2),
            timed_out: false,
            timed_out_again: false,
            secs: 46,
            tail: tail1.clone(),
            commands: vec![
                result("make fmt", CommandState::Passed, 1),
                CommandResult { command: "make test".into(), state: CommandState::Failed(2), secs: 41, tail: tail1 },
                CommandResult { command: "make deny".into(), state: CommandState::Failed(3), secs: 4, tail: tail2 },
            ],
        };
        let text = log_text(&out, crate::MAX_TEXT_BYTES);
        assert!(text.len() <= crate::MAX_TEXT_BYTES, "{}", text.len());
        assert!(text.contains("✓ make fmt: passed (1 s)"), "{text}");
        assert!(text.contains("✗ make test: failed (exit 2, 41 s)"), "{text}");
        assert!(text.contains("✗ make deny: failed (exit 3, 4 s)"), "{text}");
        assert!(text.contains("\nmake test\n…"), "{text}");
        assert!(text.contains("\nmake deny\n…"), "{text}");
        assert!(text.contains("END-ONE") && text.contains("END-TWO"), "{text}");
        let (one, two) = (text.find("END-ONE").unwrap(), text.find("END-TWO").unwrap());
        assert!(one < text.find("\nmake deny\n").unwrap() && two > text.find("\nmake deny\n").unwrap());
    }
}
