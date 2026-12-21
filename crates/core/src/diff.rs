//! Splits a patch from `git diff` into one text for each file (M-21).
//!
//! The snapshot uses it for the size limit. The GUI parses and shows the patch with the
//! `Diff` view of gpui-component (G-80).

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
            from = Some(p.to_string());
        } else if let Some(p) = line.strip_prefix("rename to ").or_else(|| line.strip_prefix("copy to ")) {
            to = Some(p.to_string());
        } else if let Some(p) = line.strip_prefix("+++ b/") {
            to.get_or_insert_with(|| p.to_string());
        } else if let Some(p) = line.strip_prefix("--- a/") {
            from.get_or_insert_with(|| p.to_string());
        }
    }
    // Without a rename, the header is `a/<path> b/<path>` with the same path two times.
    let same = || {
        let half = header.len().saturating_sub(1) / 2;
        header.get(2..half).unwrap_or(header).to_string()
    };
    let path = to.unwrap_or_else(same);
    let old = from.filter(|f| *f != path);
    (path, old)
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
}
