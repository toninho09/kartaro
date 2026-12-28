//! Short texts that each interface shows.

use kartaro_core::{Attachment, Task};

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

/// One part of a text: Markdown text, or a task reference `key#number`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Segment {
    Text(String),
    Reference(String),
}

/// Splits `text` at task references. The pattern is `[a-z][a-z0-9_-]*#[0-9]+`.
/// `#12` alone and `api#` stay text. Punctuation after a reference stays text.
pub fn segments(text: &str) -> Vec<Segment> {
    let bytes = text.as_bytes();
    let mut parts = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_lowercase() {
            let mut j = i + 1;
            while j < bytes.len() {
                let b = bytes[j];
                if !(b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-') {
                    break;
                }
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'#' {
                let mut k = j + 1;
                while k < bytes.len() && bytes[k].is_ascii_digit() {
                    k += 1;
                }
                if k > j + 1 {
                    if start < i {
                        parts.push(Segment::Text(text[start..i].to_string()));
                    }
                    parts.push(Segment::Reference(text[i..k].to_string()));
                    start = k;
                    i = k;
                    continue;
                }
            }
        }
        i += 1;
    }
    if start < bytes.len() {
        parts.push(Segment::Text(text[start..].to_string()));
    }
    parts
}

/// `true` for a link to the web or to an email address. Other links can start a local file or an app.
pub fn safe_link(url: &str) -> bool {
    url.split_once(':').is_some_and(|(scheme, _)| {
        ["http", "https", "mailto"].iter().any(|allowed| scheme.eq_ignore_ascii_case(allowed))
    })
}

/// The Markdown reference of an attachment: an image or a link.
pub fn attachment_markdown(a: &Attachment) -> String {
    if a.mime.starts_with("image/") {
        format!("![{}]({})", a.name, a.file)
    } else {
        format!("[{}]({})", a.name, a.file)
    }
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

    #[test]
    fn only_web_and_email_links_open() {
        for url in ["https://example.com", "HTTP://example.com", "mailto:a@example.com"] {
            assert!(safe_link(url), "{url}");
        }
        for url in ["file:///tmp/x.command", "ssh://host", "vscode://file/x", "/tmp/x", "docs/a.md", ""] {
            assert!(!safe_link(url), "{url}");
        }
    }

    #[test]
    fn splits_task_references() {
        assert_eq!(segments("api#12"), [Segment::Reference("api#12".into())]);
        assert_eq!(segments("#12"), [Segment::Text("#12".into())]);
        assert_eq!(segments("api#"), [Segment::Text("api#".into())]);
        assert_eq!(segments("x_y-1#7"), [Segment::Reference("x_y-1#7".into())]);
        assert_eq!(segments("api#12,"), [Segment::Reference("api#12".into()), Segment::Text(",".into())]);
        assert_eq!(
            segments("See api#3 and web#4."),
            [
                Segment::Text("See ".into()),
                Segment::Reference("api#3".into()),
                Segment::Text(" and ".into()),
                Segment::Reference("web#4".into()),
                Segment::Text(".".into()),
            ]
        );
    }
}
