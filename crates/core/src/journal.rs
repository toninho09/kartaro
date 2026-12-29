//! The service log (A-29): the errors, the warnings and the operations of all the Kartaro processes.
//! It is a text file, not a table: it also has the errors of the database, and a new line does not
//! wake the processes that wait for a change. A line never has the text of a card.
//! Doc: docs/architecture/runtime.md

use std::collections::HashMap;
use std::fmt::Display;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// A larger file becomes the old file. There is one old file.
const MAX_BYTES: u64 = 5 * 1024 * 1024;
/// The same warning or error of a process is not written again in this time.
const REPEAT: Duration = Duration::from_secs(60);

/// How important a line is, from the least to the most.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// A read of an agent.
    #[default]
    Debug,
    /// A write, or the start or the end of work.
    Info,
    /// Something failed and Kartaro continued.
    Warn,
    /// An operation failed.
    Error,
}

impl Level {
    /// From the most important one.
    pub const ALL: [Level; 4] = [Level::Error, Level::Warn, Level::Info, Level::Debug];

    pub fn as_str(self) -> &'static str {
        match self {
            Level::Debug => "debug",
            Level::Info => "info",
            Level::Warn => "warn",
            Level::Error => "error",
        }
    }
}

/// One line of the log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The local time with its offset.
    pub at: String,
    pub level: Level,
    /// The part of Kartaro: `gui`, `mcp` or `cli`.
    pub source: String,
    pub pid: u32,
    /// The operation, for example `task.moved`.
    pub op: String,
    /// The card or the project. It can be empty.
    pub reference: String,
    pub text: String,
}

impl Entry {
    fn parse(line: &str) -> Option<Entry> {
        let mut parts = line.splitn(7, '\t');
        let mut next = || parts.next();
        let (at, level, source, pid) = (next()?, next()?, next()?, next()?);
        Some(Entry {
            at: at.into(),
            level: Level::ALL.into_iter().find(|l| l.as_str() == level)?,
            source: source.into(),
            pid: pid.parse().ok()?,
            op: unescape(next()?),
            reference: unescape(next()?),
            text: unescape(next()?),
        })
    }

    /// `true` when a field has `text`, which is in lower case.
    fn has(&self, text: &str) -> bool {
        [&self.op, &self.reference, &self.text, &self.source].iter().any(|f| f.to_lowercase().contains(text))
    }
}

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "\\r").replace('\t', "\\t")
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        out.push(match c {
            '\\' => match chars.next() {
                Some('n') => '\n',
                Some('r') => '\r',
                Some('t') => '\t',
                Some(other) => other,
                None => '\\',
            },
            c => c,
        });
    }
    out
}

/// The folder of the log.
pub fn dir(home: &Path) -> PathBuf {
    home.join("logs")
}

/// The file with the last lines.
pub fn path(home: &Path) -> PathBuf {
    dir(home).join("kartaro.log")
}

fn old_path(home: &Path) -> PathBuf {
    dir(home).join("kartaro.old.log")
}

struct Journal {
    home: PathBuf,
    source: &'static str,
    level: Level,
    /// The time of the last write of each warning and error.
    seen: HashMap<String, Instant>,
    max_bytes: u64,
}

impl Journal {
    fn new(home: &Path, source: &'static str, level: Level) -> Self {
        Self { home: home.into(), source, level, seen: HashMap::new(), max_bytes: MAX_BYTES }
    }

    /// The caller cannot do anything about a failure of the log, so there is no error.
    fn write(&mut self, level: Level, op: &str, reference: &str, text: &str) {
        if level < self.level || (level >= Level::Warn && self.repeats(&format!("{op}\t{reference}\t{text}"))) {
            return;
        }
        let at = jiff::Timestamp::now()
            .to_zoned_datetime(crate::schedule::local_zone())
            .strftime("%Y-%m-%dT%H:%M:%S%.3f%:z");
        let line = format!(
            "{at}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            level.as_str(),
            self.source,
            std::process::id(),
            escape(op),
            escape(reference),
            escape(text)
        );
        let _ = self.append(&line);
    }

    fn repeats(&mut self, key: &str) -> bool {
        self.seen.retain(|_, at| at.elapsed() < REPEAT);
        if self.seen.contains_key(key) {
            return true;
        }
        self.seen.insert(key.into(), Instant::now());
        false
    }

    /// One write for the full line: the lines of two processes do not mix.
    fn append(&self, line: &str) -> std::io::Result<()> {
        // Not `create_dir_all`: a process that ends late does not make a deleted data folder again.
        if let Err(e) = std::fs::create_dir(dir(&self.home))
            && e.kind() != std::io::ErrorKind::AlreadyExists
        {
            return Err(e);
        }
        let mut file = OpenOptions::new().create(true).append(true).open(path(&self.home))?;
        file.write_all(line.as_bytes())?;
        if file.metadata()?.len() > self.max_bytes {
            drop(file);
            self.rotate()?;
        }
        Ok(())
    }

    fn rotate(&self) -> std::io::Result<()> {
        let lock = File::create(dir(&self.home).join("kartaro.lock"))?;
        lock.lock()?;
        // Another process can do it first.
        if path(&self.home).metadata()?.len() > self.max_bytes {
            std::fs::rename(path(&self.home), old_path(&self.home))?;
        }
        Ok(())
    }
}

/// The log of this process. `None`: this process writes no log, for example a test.
static JOURNAL: Mutex<Option<Journal>> = Mutex::new(None);

fn journal() -> MutexGuard<'static, Option<Journal>> {
    JOURNAL.lock().unwrap_or_else(|p| p.into_inner())
}

/// Starts the log of this process. `source` is the part of Kartaro.
pub fn init(home: &Path, source: &'static str, level: Level) {
    // Without the folder there is no log, and the open of the database shows the error.
    let _ = std::fs::create_dir_all(home);
    *journal() = Some(Journal::new(home, source, level));
}

/// Changes the least important level that this process writes.
pub fn set_level(level: Level) {
    if let Some(j) = journal().as_mut() {
        j.level = level;
    }
}

/// `true` when this process writes the lines of `level`.
pub fn writes(level: Level) -> bool {
    journal().as_ref().is_some_and(|j| level >= j.level)
}

/// Writes one line. `reference` is a card or a project, or empty. Do not give the text of a card.
pub fn write(level: Level, op: &str, reference: &str, text: impl Display) {
    if !writes(level) {
        return;
    }
    // The text is ready before the lock: `Display` is code of the caller.
    let text = text.to_string();
    if let Some(j) = journal().as_mut() {
        j.write(level, op, reference, &text);
    }
}

/// Writes each panic of this process, then does what the process did before with a panic.
pub fn log_panics() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        // The thread can hold the lock already. To wait here would block it.
        if let Ok(mut j) = JOURNAL.try_lock()
            && let Some(j) = j.as_mut()
        {
            j.write(Level::Error, "panic", "", &panic.to_string());
        }
        before(panic);
    }));
}

pub fn error(op: &str, reference: &str, text: impl Display) {
    write(Level::Error, op, reference, text);
}

pub fn warn(op: &str, reference: &str, text: impl Display) {
    write(Level::Warn, op, reference, text);
}

pub fn info(op: &str, reference: &str, text: impl Display) {
    write(Level::Info, op, reference, text);
}

pub fn debug(op: &str, reference: &str, text: impl Display) {
    write(Level::Debug, op, reference, text);
}

/// For an error that does not stop the caller.
pub trait OrLog<T> {
    /// The value, or `None` and a warning in the log.
    fn or_log(self, op: &str) -> Option<T>;
}

impl<T, E: Display> OrLog<T> for Result<T, E> {
    fn or_log(self, op: &str) -> Option<T> {
        self.inspect_err(|e| warn(op, "", e)).ok()
    }
}

/// The value of a read. Nothing found is normal and gives no line: another process can delete a card.
pub fn found<T>(op: &str, result: Result<T, crate::Error>) -> Option<T> {
    match result {
        Err(crate::Error::NotFound(_)) => None,
        other => other.or_log(op),
    }
}

/// Removes a file. A file that does not exist is not an error.
pub fn remove_file(file: &Path) {
    if let Err(e) = std::fs::remove_file(file)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        warn("file.remove", "", format!("{}: {e}", file.display()));
    }
}

/// The last `limit` lines, the newest first, of `level` or more important, that have `text` in a field.
pub fn read_last(home: &Path, level: Level, text: &str, limit: usize) -> std::io::Result<Vec<Entry>> {
    let text = text.trim().to_lowercase();
    let mut found = Vec::new();
    for file in [path(home), old_path(home)] {
        let bytes = match std::fs::read(&file) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        let content = String::from_utf8_lossy(&bytes);
        let lines = content.lines().rev().filter_map(Entry::parse);
        found.extend(lines.filter(|e| e.level >= level && e.has(&text)).take(limit - found.len()));
        if found.len() >= limit {
            break;
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kartaro-journal-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn texts(home: &Path, level: Level, text: &str) -> Vec<String> {
        read_last(home, level, text, 100).unwrap().into_iter().map(|e| e.text).collect()
    }

    #[test]
    fn the_level_limits_the_write_and_the_read() {
        let home = home("level");
        let mut j = Journal::new(&home, "gui", Level::Info);
        for (level, text) in [(Level::Debug, "d"), (Level::Info, "i"), (Level::Warn, "w"), (Level::Error, "e")] {
            j.write(level, "op", "api#1", text);
        }
        assert_eq!(texts(&home, Level::Debug, ""), ["e", "w", "i"]);
        assert_eq!(texts(&home, Level::Warn, ""), ["e", "w"]);
        assert_eq!(texts(&home, Level::Debug, "API#1").len(), 3);
        assert!(texts(&home, Level::Debug, "web").is_empty());
        assert_eq!(read_last(&home, Level::Debug, "", 1).unwrap().len(), 1);
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_text_with_control_characters_stays_on_one_line() {
        let home = home("escape");
        let text = "a\tb\nc\r\\n \\";
        Journal::new(&home, "cli", Level::Debug).write(Level::Info, "o\tp", "", text);
        assert_eq!(std::fs::read_to_string(path(&home)).unwrap().lines().count(), 1);
        let entry = read_last(&home, Level::Debug, "", 9).unwrap().remove(0);
        assert_eq!((entry.op.as_str(), entry.text.as_str(), entry.source.as_str()), ("o\tp", text, "cli"));
        assert_eq!(entry.pid, std::process::id());
        assert_eq!(unescape("x\\"), "x\\");
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_repeated_error_shows_one_time() {
        let home = home("repeat");
        let mut j = Journal::new(&home, "gui", Level::Debug);
        for _ in 0..3 {
            j.write(Level::Warn, "op", "", "busy");
            j.write(Level::Info, "op", "", "move");
        }
        j.write(Level::Warn, "op", "api", "busy");
        assert_eq!(texts(&home, Level::Warn, ""), ["busy", "busy"]);
        assert_eq!(texts(&home, Level::Info, "move").len(), 3);
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_large_file_becomes_the_old_file() {
        let home = home("rotate");
        let mut j = Journal::new(&home, "gui", Level::Debug);
        j.max_bytes = 200;
        for i in 0..20 {
            j.write(Level::Info, "op", "", &format!("line {i}"));
        }
        assert!(path(&home).metadata().map_or(0, |m| m.len()) <= 200);
        assert!(old_path(&home).is_file());
        let all = texts(&home, Level::Debug, "");
        assert_eq!(all[0], "line 19");
        assert!(all.len() < 20);
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn writers_at_the_same_time_keep_full_lines() {
        let home = home("parallel");
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    let mut j = Journal::new(&home, "mcp", Level::Debug);
                    (0..50).for_each(|i| j.write(Level::Info, "op", "", &format!("{i}")));
                });
            }
        });
        assert_eq!(read_last(&home, Level::Debug, "", 1000).unwrap().len(), 200);
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn no_file_gives_no_lines() {
        assert!(read_last(&home("none"), Level::Debug, "", 9).unwrap().is_empty());
        let gone = home("gone");
        std::fs::remove_dir_all(&gone).unwrap();
        Journal::new(&gone, "cli", Level::Debug).write(Level::Error, "op", "", "late");
        assert!(!gone.exists());
        // The log of the test process is off.
        assert!(!writes(Level::Error));
    }
}
