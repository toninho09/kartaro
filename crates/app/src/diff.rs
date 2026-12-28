//! The files and the lines of a patch, for an interface that draws them itself. The core makes each patch
//! (`repo.rs`): the prefixes are always `a/` and `b/`, and there is no combined diff.

use std::ops::Range;

use kartaro_core::Side;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Same,
    Removed,
    Added,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub change: Change,
    /// The number of the line in the old file. `None` for an added line.
    pub old: Option<u32>,
    /// The number of the line in the new file. `None` for a removed line.
    pub new: Option<u32>,
    pub text: String,
}

impl Line {
    /// The number of the line on one side.
    pub fn number(&self, side: Side) -> Option<u32> {
        if side == Side::Old { self.old } else { self.new }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    /// The line that starts with `@@`.
    pub header: String,
    pub lines: Vec<Line>,
}

impl Hunk {
    /// The rows of a view with the two sides, as indexes in `lines`: a removed line is next to the added line that
    /// replaces it.
    pub fn pairs(&self) -> Vec<(Option<usize>, Option<usize>)> {
        let (mut rows, mut removed, mut added) = (Vec::new(), Vec::new(), Vec::new());
        let flush = |rows: &mut Vec<_>, removed: &mut Vec<_>, added: &mut Vec<_>| {
            for i in 0..removed.len().max(added.len()) {
                rows.push((removed.get(i).copied(), added.get(i).copied()));
            }
            removed.clear();
            added.clear();
        };
        for (i, line) in self.lines.iter().enumerate() {
            match line.change {
                Change::Removed => removed.push(i),
                Change::Added => added.push(i),
                Change::Same => {
                    flush(&mut rows, &mut removed, &mut added);
                    rows.push((Some(i), Some(i)));
                }
            }
        }
        flush(&mut rows, &mut removed, &mut added);
        rows
    }
}

/// What the patch does with a file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FileChange {
    #[default]
    Changed,
    Added,
    Removed,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileDiff {
    /// The new path, or the old one of a file that the patch removes.
    pub path: String,
    /// The old path of a file with a new name.
    pub renamed_from: Option<String>,
    pub change: FileChange,
    pub hunks: Vec<Hunk>,
}

impl FileDiff {
    pub fn lines(&self) -> impl Iterator<Item = &Line> {
        self.hunks.iter().flat_map(|h| &h.lines)
    }

    /// The code from one line to another, for the quote of a line note. The two ends on one side give only the
    /// lines of that side. `None`: the patch does not show these lines.
    pub fn quote(&self, start: (Side, u32), end: (Side, u32)) -> Option<Vec<&str>> {
        let lines: Vec<&Line> = self.lines().collect();
        let at = |(side, number): (Side, u32)| lines.iter().position(|l| l.number(side) == Some(number));
        let own = lines.get(at(start)?..=at(end)?)?;
        let shown = own.iter().filter(|l| start.0 != end.0 || l.number(start.0).is_some());
        Some(shown.map(|l| l.text.as_str()).collect())
    }
}

/// The bytes that are different in a line and in the line that replaces it. `None`: the lines have no text in
/// common, so all of it is different.
pub fn changed(old: &str, new: &str) -> Option<(Range<usize>, Range<usize>)> {
    let same = |a: &mut dyn Iterator<Item = char>, b: &mut dyn Iterator<Item = char>| {
        a.zip(b).take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum::<usize>()
    };
    let start = same(&mut old.chars(), &mut new.chars());
    let end = same(&mut old[start..].chars().rev(), &mut new[start..].chars().rev());
    let common = [&old[..start], &old[old.len() - end..]];
    common.iter().any(|text| !text.trim().is_empty()).then(|| (start..old.len() - end, start..new.len() - end))
}

/// Reads a patch. The error has the line of the patch that is not correct.
pub fn parse(patch: &str) -> Result<Vec<FileDiff>, String> {
    let mut files: Vec<FileDiff> = Vec::new();
    // The next numbers of the open hunk, and the lines that each side still has.
    let (mut old, mut new, mut old_left, mut new_left) = (0, 0, 0, 0);
    for (i, line) in patch.lines_with_cr().enumerate() {
        let wrong = || format!("line {} of the patch is not correct", i + 1);
        // The counts of the hunk tell its end, so a removed line `-- x` is not the header `--- x`.
        if old_left > 0 || new_left > 0 {
            let (change, text) = match line.as_bytes().first() {
                Some(b'-') => (Change::Removed, &line[1..]),
                Some(b'+') => (Change::Added, &line[1..]),
                Some(b' ') => (Change::Same, &line[1..]),
                None => (Change::Same, line),
                // "\ No newline at end of file" is not a line of the file.
                Some(b'\\') => continue,
                // A hunk that ends too early: the line starts the next part.
                Some(_) => {
                    (old_left, new_left) = (0, 0);
                    header(&mut files, line).ok_or_else(wrong)?;
                    continue;
                }
            };
            let (has_old, has_new) = (change != Change::Added, change != Change::Removed);
            if has_old && old_left == 0 || has_new && new_left == 0 {
                return Err(wrong());
            }
            let hunk = files.last_mut().and_then(|f| f.hunks.last_mut()).ok_or_else(wrong)?;
            hunk.lines.push(Line {
                change,
                old: has_old.then_some(old),
                new: has_new.then_some(new),
                text: text.to_string(),
            });
            (old, old_left) = (old + u32::from(has_old), old_left - u32::from(has_old));
            (new, new_left) = (new + u32::from(has_new), new_left - u32::from(has_new));
        } else if line.starts_with("@@ ") {
            ((old, old_left), (new, new_left)) = ranges(line).ok_or_else(wrong)?;
            let file = files.last_mut().ok_or_else(wrong)?;
            file.hunks.push(Hunk { header: line.to_string(), lines: Vec::new() });
        } else {
            header(&mut files, line).ok_or_else(wrong)?;
        }
    }
    if files.is_empty() && !patch.trim().is_empty() {
        return Err("the text is not a patch".into());
    }
    Ok(files)
}

/// The lines of a text without their `\n`. `str::lines` also removes the `\r`, which is a part of the file.
trait LinesWithCr {
    fn lines_with_cr(&self) -> impl Iterator<Item = &str>;
}

impl LinesWithCr for str {
    fn lines_with_cr(&self) -> impl Iterator<Item = &str> {
        self.split_inclusive('\n').map(|line| line.strip_suffix('\n').unwrap_or(line))
    }
}

/// Reads one line before the hunks of a file. `None`: the line has a path that is not correct.
fn header(files: &mut Vec<FileDiff>, line: &str) -> Option<()> {
    if let Some(paths) = line.strip_prefix("diff --git ") {
        // A file with a new name has its paths in the next lines.
        files.push(FileDiff { path: same_path(paths).unwrap_or_default(), ..Default::default() });
        return Some(());
    }
    let Some(file) = files.last_mut() else { return Some(()) };
    // Git ends a path that has a space with a tab.
    let path = |text: &str| unquoted(text.trim_end_matches('\t'));
    if let Some(from) = line.strip_prefix("rename from ") {
        file.renamed_from = Some(path(from)?);
    } else if let Some(to) = line.strip_prefix("rename to ") {
        file.path = path(to)?;
    } else if line.starts_with("new file mode ") {
        file.change = FileChange::Added;
    } else if line.starts_with("deleted file mode ") {
        file.change = FileChange::Removed;
    } else if let Some(new) = line.strip_prefix("+++ ").map(path) {
        // `/dev/null` for a file that the patch removes: the path of `diff --git` stays.
        if let Some(new) = new?.strip_prefix("b/") {
            file.path = new.to_string();
        }
    }
    Some(())
}

/// The path of `a/x b/x`. `None`: the two paths are different.
fn same_path(paths: &str) -> Option<String> {
    let (old, new) = if paths.starts_with('"') {
        let end = paths.match_indices("\" ").map(|(i, _)| i + 1).find(|i| unquoted(&paths[..*i]).is_some())?;
        (unquoted(&paths[..end])?, unquoted(&paths[end + 1..])?)
    } else {
        // The two paths have the same length, so the space between them is in the middle.
        let middle = paths.len() / 2;
        (paths.get(..middle)?.to_string(), paths.get(middle + 1..)?.to_string())
    };
    let old = old.strip_prefix("a/")?;
    (new.strip_prefix("b/")? == old).then(|| old.to_string())
}

/// A path as Git writes it: in quotes with escapes when it has a control character, a quote or a backslash.
fn unquoted(text: &str) -> Option<String> {
    let Some(text) = text.strip_prefix('"') else { return Some(text.to_string()) };
    let (mut bytes, mut out) = (text.strip_suffix('"')?.bytes().peekable(), Vec::new());
    while let Some(b) = bytes.next() {
        out.push(match b {
            b'"' => return None,
            b'\\' => match bytes.next()? {
                b'a' => 7,
                b'b' => 8,
                b't' => b'\t',
                b'n' => b'\n',
                b'v' => 11,
                b'f' => 12,
                b'r' => b'\r',
                own @ (b'"' | b'\\') => own,
                digit @ b'0'..=b'3' => {
                    let mut value = digit - b'0';
                    for _ in 0..2 {
                        value = value * 8 + bytes.next().filter(|d| (b'0'..=b'7').contains(d))? - b'0';
                    }
                    value
                }
                _ => return None,
            },
            b => b,
        });
    }
    String::from_utf8(out).ok()
}

/// The first line and the number of lines of each side in `@@ -1,2 +3,4 @@`.
fn ranges(line: &str) -> Option<((u32, u32), (u32, u32))> {
    let (ranges, _) = line.strip_prefix("@@ -")?.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    let range = |text: &str| {
        let (start, count) = text.split_once(',').unwrap_or((text, "1"));
        let (start, count): (u32, u32) = (start.parse().ok()?, count.parse().ok()?);
        start.checked_add(count).map(|_| (start, count))
    };
    Some((range(old)?, range(new)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATCH: &str = "diff --git a/src/a.rs b/src/a.rs\nindex 1..2 100644\n--- a/src/a.rs\n+++ b/src/a.rs\n\
        @@ -1,4 +1,5 @@ fn main() {\n one\n-two\n-- three\n+2\n+++ 3\n+4\n four\n\
        @@ -20 +21 @@\n-x\r\n+y\r\n\\ No newline at end of file\n";

    fn shown(file: &FileDiff) -> Vec<(Option<u32>, Option<u32>, &str)> {
        file.lines().map(|l| (l.old, l.new, l.text.as_str())).collect()
    }

    #[test]
    fn the_lines_have_their_numbers() {
        let files = parse(PATCH).unwrap();
        assert_eq!((files.len(), files[0].path.as_str(), files[0].hunks.len()), (1, "src/a.rs", 2));
        assert_eq!(files[0].hunks[0].header, "@@ -1,4 +1,5 @@ fn main() {");
        let lines = [
            (Some(1), Some(1), "one"),
            (Some(2), None, "two"),
            // A line of the file that looks like a header.
            (Some(3), None, "- three"),
            (None, Some(2), "2"),
            (None, Some(3), "++ 3"),
            (None, Some(4), "4"),
            (Some(4), Some(5), "four"),
            (Some(20), None, "x\r"),
            (None, Some(21), "y\r"),
        ];
        assert_eq!(shown(&files[0]), lines);
        assert_eq!(parse("").unwrap(), []);
    }

    #[test]
    fn a_removed_line_is_next_to_the_line_that_replaces_it() {
        let files = parse(PATCH).unwrap();
        let hunk = &files[0].hunks[0];
        let text = |i: Option<usize>| i.map_or("", |i| hunk.lines[i].text.as_str()).to_string();
        let rows: Vec<_> = hunk.pairs().into_iter().map(|(a, b)| (text(a), text(b))).collect();
        let want = [("one", "one"), ("two", "2"), ("- three", "++ 3"), ("", "4"), ("four", "four")];
        assert_eq!(rows, want.map(|(a, b)| (a.to_string(), b.to_string())));
    }

    #[test]
    fn the_different_part_of_a_line() {
        let parts = |old: &str, new: &str| {
            changed(old, new).map(|(a, b)| (old[a].to_string(), new[b].to_string())).unwrap_or(("-".into(), "-".into()))
        };
        for (old, new, want) in [
            ("version = \"0.9.0\"", "version = \"1.0.0\"", ("0.9", "1.0")),
            ("let é = 1;", "let è = 1;", ("é", "è")),
            ("a(b)", "a(b, b)", ("", ", b")),
            ("aa", "aaa", ("", "a")),
            ("same", "same", ("", "")),
            // Only the indent is the same.
            ("  one", "  two", ("-", "-")),
            ("", "a", ("-", "-")),
        ] {
            assert_eq!(parts(old, new), (want.0.to_string(), want.1.to_string()), "{old} {new}");
        }
    }

    #[test]
    fn a_quote_has_the_lines_of_its_side() {
        let file = &parse(PATCH).unwrap()[0];
        let quote = |a, b| file.quote(a, b).map(|q| q.join("|"));
        assert_eq!(quote((Side::New, 1), (Side::New, 3)).unwrap(), "one|2|++ 3");
        assert_eq!(quote((Side::Old, 1), (Side::Old, 3)).unwrap(), "one|two|- three");
        assert_eq!(quote((Side::Old, 3), (Side::New, 2)).unwrap(), "- three|2");
        assert_eq!(quote((Side::New, 4), (Side::New, 4)).unwrap(), "4");
        // Lines in the wrong order, and lines that the patch does not show.
        for (a, b) in
            [((Side::New, 3), (Side::New, 1)), ((Side::New, 10), (Side::New, 21)), ((Side::Old, 1), (Side::Old, 9))]
        {
            assert_eq!(quote(a, b), None, "{a:?} {b:?}");
        }
    }

    #[test]
    fn the_paths_of_each_type_of_change() {
        let patch = "diff --git a/old name.rs b/new.rs\nsimilarity index 90%\nrename from old name.rs\nrename to new.rs\n\
            diff --git a/my file.txt b/my file.txt\nnew file mode 100644\n--- /dev/null\n+++ b/my file.txt\t\n@@ -0,0 +1 @@\n+a\n\
            diff --git a/gone.rs b/gone.rs\ndeleted file mode 100644\n--- a/gone.rs\n+++ /dev/null\n@@ -1 +0,0 @@\n-a\n\
            diff --git \"a/q\\\"\\303\\251\\t.rs\" \"b/q\\\"\\303\\251\\t.rs\"\nold mode 100644\nnew mode 100755\n\
            diff --git a/x.png b/x.png\nBinary files a/x.png and b/x.png differ\n";
        let files = parse(patch).unwrap();
        let paths: Vec<_> = files.iter().map(|f| (f.path.as_str(), f.renamed_from.as_deref())).collect();
        let want = [
            ("new.rs", Some("old name.rs")),
            ("my file.txt", None),
            ("gone.rs", None),
            ("q\"é\t.rs", None),
            ("x.png", None),
        ];
        assert_eq!(paths, want);
        let changes: Vec<_> = files.iter().map(|f| f.change).collect();
        let (same, added, removed) = (FileChange::Changed, FileChange::Added, FileChange::Removed);
        assert_eq!(changes, [same, added, removed, same, same]);
        assert_eq!(shown(&files[1]), [(None, Some(1), "a")]);
        assert_eq!(shown(&files[2]), [(Some(1), None, "a")]);
    }

    #[test]
    fn a_patch_that_is_not_correct_gives_its_line() {
        let start = "diff --git a/a b/a\n--- a/a\n+++ b/a\n";
        for (patch, line) in [
            (format!("{start}@@ x @@\n"), 4),
            (format!("{start}@@ -1,2 +1 @@\n a\n+b\n"), 6),
            ("@@ -1 +1 @@\n-a\n+b\n".to_string(), 1),
            (format!("{start}@@ -4294967295,2 +1 @@\n a\n"), 4),
            ("diff --git a/a b/b\nrename from \"a\\9\"\n".to_string(), 2),
        ] {
            assert_eq!(parse(&patch).unwrap_err(), format!("line {line} of the patch is not correct"), "{patch}");
        }
        assert_eq!(parse("hello").unwrap_err(), "the text is not a patch");
        // A hunk that ends too early keeps its lines, and the next file is correct.
        let files = parse(&format!("{start}@@ -1,9 +1,9 @@\n a\ndiff --git a/b b/b\n")).unwrap();
        assert_eq!((files.len(), files[0].lines().count(), files[1].path.as_str()), (2, 1, "b"));
    }
}
