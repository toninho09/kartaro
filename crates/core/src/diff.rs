//! Splits a patch from `git diff` into one text for each file (M-21).
//!
//! The snapshot uses it for the size limit. The GUI parses and shows the patch with the
//! `Diff` view of gpui-component (G-80).
//! Doc: docs/business-rules/code/review.md

/// Splits `patch` into the text of each file, with the path of the file.
pub fn chunks(patch: &str) -> Vec<(String, &str)> {
    let mut starts: Vec<usize> = Vec::new();
    let mut at = 0;
    for line in patch.split_inclusive('\n') {
        if line.starts_with("diff --git ") {
            starts.push(at);
        }
        at += line.len();
    }
    let mut out = Vec::with_capacity(starts.len());
    for (i, &start) in starts.iter().enumerate() {
        let end = starts.get(i + 1).copied().unwrap_or(patch.len());
        let text = &patch[start..end];
        out.push((chunk_paths(text).0, text));
    }
    out
}

/// A line reference for `file` from `start` to `end` in a patch, when all its lines are in the diff.
/// It uses the new side, or the old side for a line that the change removed. `None` when the file or
/// the lines are not in the diff.
pub fn line_ref(
    patch: &str,
    round_id: i64,
    round: i64,
    file: &str,
    start: u32,
    end: u32,
) -> Option<crate::model::LineRef> {
    use crate::model::Side;
    let chunk = chunks(patch).into_iter().find(|(p, _)| p == file).map(|(_, text)| text)?;
    let lines = hunk_lines(chunk);
    let collect = |side: Side| -> Option<String> {
        let mut code = Vec::new();
        for number in start..=end {
            let text = lines.iter().find(|(s, n, _)| *s == side && *n == number).map(|(_, _, t)| *t)?;
            code.push(text);
        }
        Some(code.join("\n"))
    };
    let (side, code) = match collect(Side::New) {
        Some(code) => (Side::New, code),
        None => (Side::Old, collect(Side::Old)?),
    };
    Some(crate::model::LineRef {
        round_id,
        round,
        path: file.to_string(),
        start,
        start_side: side,
        line: end,
        side,
        code,
    })
}

/// The lines of the hunks of one file chunk, with the side and the line number.
fn hunk_lines(chunk: &str) -> Vec<(crate::model::Side, u32, &str)> {
    use crate::model::Side;
    let mut out = Vec::new();
    let mut in_hunk = false;
    let mut old = 0u32;
    let mut new = 0u32;
    for line in chunk.lines() {
        if line.starts_with("@@ ") {
            if let Some((old_start, new_start)) = hunk_start(line) {
                old = old_start;
                new = new_start;
                in_hunk = true;
            }
            continue;
        }
        if !in_hunk {
            continue;
        }
        if line.starts_with("diff --git ") {
            break;
        }
        if line.starts_with('\\') {
            continue;
        }
        if let Some(text) = line.strip_prefix('+') {
            out.push((Side::New, new, text));
            new += 1;
        } else if let Some(text) = line.strip_prefix('-') {
            out.push((Side::Old, old, text));
            old += 1;
        } else if let Some(text) = line.strip_prefix(' ') {
            out.push((Side::Old, old, text));
            out.push((Side::New, new, text));
            old += 1;
            new += 1;
        }
    }
    out
}

/// The first old and new line numbers of a hunk header: `@@ -1,2 +3,4 @@`.
fn hunk_start(line: &str) -> Option<(u32, u32)> {
    let rest = line.strip_prefix("@@ -")?;
    let old = rest.split([',', ' ']).next()?.parse().ok()?;
    let plus = rest.find(" +")?;
    let new = rest[plus + 2..].split([',', ' ']).next()?.parse().ok()?;
    Some((old, new))
}

/// The new path and the old path (when it is different) of one file chunk.
fn chunk_paths(chunk: &str) -> (String, Option<String>) {
    let mut lines = chunk.lines();
    let header = lines.next().unwrap_or_default().trim_start_matches("diff --git ");
    let (mut from, mut to) = (None, None);
    for line in lines {
        if line.starts_with("@@") {
            break;
        }
        if let Some(p) = line.strip_prefix("rename from ").or_else(|| line.strip_prefix("copy from ")) {
            from = Some(unquote(p));
        } else if let Some(p) = line.strip_prefix("rename to ").or_else(|| line.strip_prefix("copy to ")) {
            to = Some(unquote(p));
        } else if let Some(p) = line.strip_prefix("+++ ").and_then(|p| side_path(p, "b/")) {
            to.get_or_insert(p);
        } else if let Some(p) = line.strip_prefix("--- ").and_then(|p| side_path(p, "a/")) {
            from.get_or_insert(p);
        }
    }
    // Without a rename, the header is `a/<path> b/<path>` with the same path two times.
    let same = || {
        let half = header.len().saturating_sub(1) / 2;
        header.get(..half).and_then(|p| side_path(p, "a/")).unwrap_or_else(|| header.to_string())
    };
    let path = to.unwrap_or_else(same);
    let old = from.filter(|f| *f != path);
    (path, old)
}

/// The path of a `---` or `+++` line without its prefix. Git adds a tab after a path with a space.
/// `None` for `/dev/null`.
fn side_path(text: &str, prefix: &str) -> Option<String> {
    unquote(text.strip_suffix('\t').unwrap_or(text)).strip_prefix(prefix).map(String::from)
}

/// The path that git wrote. Git puts a path with `"`, `\` or a control character in quotes, with
/// the escapes of C.
fn unquote(text: &str) -> String {
    let Some(inner) = text.strip_prefix('"').and_then(|t| t.strip_suffix('"')) else { return text.to_string() };
    let mut out = Vec::with_capacity(inner.len());
    let mut bytes = inner.bytes().peekable();
    while let Some(b) = bytes.next() {
        if b != b'\\' {
            out.push(b);
            continue;
        }
        match bytes.next() {
            Some(b'a') => out.push(7),
            Some(b'b') => out.push(8),
            Some(b't') => out.push(b'\t'),
            Some(b'n') => out.push(b'\n'),
            Some(b'v') => out.push(11),
            Some(b'f') => out.push(12),
            Some(b'r') => out.push(b'\r'),
            // One byte as three octal digits.
            Some(d @ b'0'..=b'7') => {
                let mut value = u32::from(d - b'0');
                for _ in 0..2 {
                    if let Some(d) = bytes.next_if(|d| (b'0'..=b'7').contains(d)) {
                        value = value * 8 + u32::from(d - b'0');
                    }
                }
                out.push(value as u8);
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATCH: &str = "diff --git a/src/a.rs b/src/a.rs
index 1..2 100644
--- a/src/a.rs
+++ b/src/a.rs
@@ -1,2 +1,2 @@
 one
-two
+TWO
diff --git a/old name.txt b/new name.txt
similarity index 90%
rename from old name.txt
rename to new name.txt
diff --git a/logo.png b/logo.png
index 1..2 100644
Binary files a/logo.png and b/logo.png differ
";

    #[test]
    fn chunks_keep_the_text_and_the_path_of_each_file() {
        let chunks = chunks(PATCH);
        assert_eq!(
            chunks.iter().map(|(p, _)| p.as_str()).collect::<Vec<_>>(),
            ["src/a.rs", "new name.txt", "logo.png"]
        );
        assert_eq!(chunks.iter().map(|(_, t)| *t).collect::<String>(), PATCH);
        assert_eq!(chunk_paths(chunks[1].1).1.as_deref(), Some("old name.txt"));
    }

    #[test]
    fn git_quotes_a_path_with_the_escapes_of_c() {
        assert_eq!(unquote("plain"), "plain");
        assert_eq!(unquote(r#""a\tb\n\"c\\\303\251""#), "a\tb\n\"c\\é");
        assert_eq!(unquote(r#""\a\b\v\f\r""#), "\u{7}\u{8}\u{b}\u{c}\r");
    }
}
