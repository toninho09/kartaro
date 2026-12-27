//! Short texts that each interface shows.

use kartaro_core::Task;

/// Splits a comma separated list. Empty items are removed.
pub fn split_list(text: &str) -> Vec<String> {
    text.split(',').map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect()
}

/// A title without the Markdown marks of its code words: `` `ring` `` shows as `ring` (G-133).
/// A mark with no pair stays.
pub fn plain_title(title: &str) -> String {
    let parts: Vec<&str> = title.split('`').collect();
    match parts.as_slice() {
        [start @ .., last] if parts.len().is_multiple_of(2) => format!("{}`{last}", start.concat()),
        _ => parts.concat(),
    }
}

/// The text of a title field on one line. The field wraps, so a paste can put line breaks in it.
pub fn one_line(text: &str) -> String {
    text.lines().map(str::trim).filter(|line| !line.is_empty()).collect::<Vec<_>>().join(" ")
}

/// Formats a count with `,` between thousands: `1234` → `1,234` (G-36).
pub fn format_number(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A count with its noun: `1 card`, `2 cards`.
pub fn count(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

/// The text of the progress line: the first open step, else the last line of the work log (G-109).
pub fn progress_text(t: &Task) -> Option<String> {
    if t.steps.is_empty() {
        let line = t.last_log.as_deref()?.lines().map(str::trim).find(|l| !l.is_empty())?;
        return Some(line.to_string());
    }
    let done = t.steps.iter().filter(|s| s.done).count();
    let count = format!("{done}/{}", t.steps.len());
    Some(match t.steps.iter().find(|s| !s.done) {
        Some(step) => format!("{count} · {}", step.text),
        None => count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::task;

    #[test]
    fn one_line_joins_the_lines() {
        assert_eq!(one_line(" Fix the\r\n\n  login \n"), "Fix the login");
        assert_eq!(one_line("a  b"), "a  b");
        assert_eq!(one_line(" \n "), "");
    }

    #[test]
    fn plain_title_removes_only_pairs() {
        assert_eq!(plain_title("Upgrade `ring` to 0.17"), "Upgrade ring to 0.17");
        assert_eq!(plain_title("`a` and `b`"), "a and b");
        assert_eq!(plain_title("A lone ` mark"), "A lone ` mark");
        assert_eq!(plain_title("`a` and ` b"), "a and ` b");
        assert_eq!(plain_title("no code"), "no code");
        assert_eq!(plain_title(""), "");
    }

    #[test]
    fn formats_counts_with_commas() {
        assert_eq!(format_number(0), "0");
        assert_eq!(format_number(999), "999");
        assert_eq!(format_number(1234), "1,234");
        assert_eq!(format_number(6009), "6,009");
        assert_eq!(format_number(1234567), "1,234,567");
    }

    #[test]
    fn progress_text_uses_the_steps_then_the_log() {
        let mut t = task(1, None, None, &[]);
        assert_eq!(progress_text(&t), None);
        t.last_log = Some("\n  make test: ok \nmore".into());
        assert_eq!(progress_text(&t).as_deref(), Some("make test: ok"));
        let step = |text: &str, done| kartaro_core::Step { text: text.into(), done };
        t.steps = vec![step("Read", true), step("Write tests", false), step("Fix", false)];
        assert_eq!(progress_text(&t).as_deref(), Some("1/3 · Write tests"));
        t.steps.iter_mut().for_each(|s| s.done = true);
        assert_eq!(progress_text(&t).as_deref(), Some("3/3"));
    }
}
