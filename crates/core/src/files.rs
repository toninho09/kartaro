//! The files of the folder of a conversation (P-127): the list for `@`, its search, and the `@path`
//! mentions of a message.
//! Doc: docs/business-rules/workflow/acp.md

use std::collections::{BTreeSet, HashSet};
use std::path::Path;

use crate::conflicts::names;

/// The maximum number of results of a search.
const RESULTS: usize = 50;

/// The tracked and the new files of `folder`, without the ignored and the deleted ones, and the folders
/// of these files, with `/` at the end. Relative to `folder`. Empty without git.
pub fn list(folder: &Path) -> Vec<String> {
    // It does not take the lock of the index, because the agent uses git in the same folder.
    let args = ["--no-optional-locks", "ls-files", "--cached", "--others", "--exclude-standard", "-z"];
    let mut found = BTreeSet::new();
    for path in names(folder, &args) {
        let path = path.trim_end_matches('/');
        let Ok(meta) = folder.join(path).symlink_metadata() else { continue };
        found.extend(path.match_indices('/').map(|(at, _)| path[..=at].to_string()));
        // A submodule or another repository is a folder.
        found.insert(if meta.is_dir() { format!("{path}/") } else { path.to_string() });
    }
    found.into_iter().collect()
}

/// At most 50 paths of `list` that have the letters of `text` in their order, with no difference of case.
/// First the names that start with `text`, then the names that contain it, then the paths that contain
/// it, then the others. In each part, the shortest path comes first. A `text` that is a folder of the list,
/// with its `/`, gives only the content of the folder.
pub fn search<'a>(list: &'a [String], text: &str) -> Vec<&'a str> {
    let folder = Some(text).filter(|t| t.ends_with('/') && list.iter().any(|path| path == t));
    let text = text.to_lowercase();
    let mut found: Vec<(u8, usize, &str)> = list
        .iter()
        .filter(|path| folder.is_none_or(|f| path.starts_with(f) && *path != f))
        .filter_map(|path| {
            let lower = path.to_lowercase();
            let mut letters = lower.chars();
            if !text.chars().all(|c| letters.any(|l| l == c)) {
                return None;
            }
            let name = lower.trim_end_matches('/').rsplit('/').next().unwrap_or_default();
            let rank = match () {
                () if name.starts_with(&text) => 0,
                () if name.contains(&text) => 1,
                () if lower.contains(&text) => 2,
                () => 3,
            };
            Some((rank, path.chars().count(), path.as_str()))
        })
        .collect();
    found.sort_unstable();
    found.into_iter().take(RESULTS).map(|(_, _, path)| path).collect()
}

/// A mention of a file or a folder of the conversation.
pub(crate) struct Mention {
    /// The path relative to the folder of the conversation.
    pub name: String,
    pub uri: String,
}

/// The files and folders that `text` mentions with `@path` or `@"path with space"`, each one time. A path
/// that does not exist, or that goes out of `folder`, is only text.
pub(crate) fn mentions(folder: &Path, text: &str) -> Vec<Mention> {
    let Ok(root) = folder.canonicalize() else { return Vec::new() };
    let resolve = |path: &str| {
        let full = root.join(path).canonicalize().ok()?;
        let name = full.strip_prefix(&root).ok()?.to_string_lossy().replace('\\', "/");
        let end = if full.is_dir() { "/" } else { "" };
        (!name.is_empty()).then(|| Mention { uri: uri(&folder.join(&name)), name: name + end })
    };
    let mut seen = HashSet::new();
    text.match_indices('@')
        .filter(|(at, _)| text[..*at].chars().next_back().is_none_or(char::is_whitespace))
        .filter_map(|(at, _)| {
            let rest = &text[at + 1..];
            if let Some(quoted) = rest.strip_prefix('"') {
                return resolve(&quoted[..quoted.find('"')?]);
            }
            let mut path = &rest[..rest.find(char::is_whitespace).unwrap_or(rest.len())];
            // The punctuation at the end can be part of the sentence and not of the path.
            loop {
                if let Some(found) = resolve(path) {
                    return Some(found);
                }
                path = path.strip_suffix(|c: char| c.is_ascii_punctuation() && c != '/')?;
            }
        })
        .filter(|m| seen.insert(m.name.clone()))
        .collect()
}

/// The `file://` URI of an absolute path.
fn uri(path: &Path) -> String {
    let path = path.to_string_lossy().replace('\\', "/");
    // A path of Windows starts with the drive.
    let mut uri = String::from(if path.starts_with('/') { "file://" } else { "file:///" });
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/:".contains(&b) {
            uri.push(b as char);
        } else {
            uri.push_str(&format!("%{b:02X}"));
        }
    }
    uri
}

#[cfg(test)]
mod tests;
