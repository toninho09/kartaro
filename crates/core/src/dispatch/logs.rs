//! The output files of the runs.

use super::*;

pub fn runs_dir(home: &Path) -> PathBuf {
    home.join("runs")
}

/// The output of a headless run.
pub fn log_path(home: &Path, id: i64) -> PathBuf {
    runs_dir(home).join(format!("{}.log", run_stem(id)))
}

/// The output of an agent of a schedule.
pub fn schedule_log_path(home: &Path, id: i64) -> PathBuf {
    runs_dir(home).join(format!("{}.log", schedule_stem(id)))
}

/// The name of the files of a run, with no extension.
pub(super) fn run_stem(id: i64) -> String {
    format!("run-{id}")
}

pub(super) fn schedule_stem(id: i64) -> String {
    format!("schedule-{id}")
}

/// The bytes that `last_output` reads at the end of a log.
const TAIL_BYTES: u64 = 8 * 1024;

/// The last line with text in the output of a headless run, with no terminal codes.
pub fn last_output(home: &Path, id: i64) -> Option<String> {
    last_output_in(&log_path(home, id))
}

/// `last_output` for the log file `log`.
pub fn last_output_in(log: &Path) -> Option<String> {
    let mut file = File::open(log).ok()?;
    let size = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(size.saturating_sub(TAIL_BYTES))).ok()?;
    let mut bytes = Vec::new();
    file.take(TAIL_BYTES).read_to_end(&mut bytes).ok()?;
    last_line(&String::from_utf8_lossy(&bytes))
}

/// The text of a log with no terminal codes. A carriage return starts the line again.
pub fn plain_text(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                // CSI: the parameters, then one final character.
                Some('[') => {
                    chars.by_ref().find(|c| ('@'..='~').contains(c));
                }
                // OSC: ends with BEL or ESC \.
                Some(']') => {
                    let mut last = ' ';
                    chars.by_ref().find(|&c| {
                        let end = c == '\u{7}' || (last == '\u{1b}' && c == '\\');
                        last = c;
                        end
                    });
                }
                _ => {}
            },
            '\r' => plain.push('\n'),
            c if c == '\n' || !c.is_control() => plain.push(c),
            _ => plain.push(' '),
        }
    }
    plain
}

/// The last line with text, at most 200 characters.
pub(super) fn last_line(text: &str) -> Option<String> {
    let plain = plain_text(text);
    let line = plain.lines().rev().map(str::trim).find(|l| !l.is_empty())?;
    Some(line.chars().take(200).collect())
}
