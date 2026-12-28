//! The first commit of a folder with no commit (P-106): what the human reads and confirms. The rules are in
//! `kartaro_core::first_commit`.

use std::path::Path;

use kartaro_core::first_commit::{self, Alert, AlertReason, FolderState, LARGE_FILE_BYTES, Preview};

/// The list of the first commit shows at most this number of files.
pub const MAX_ROWS: usize = 200;

/// The end of the read for "Initialize repository".
pub enum Listed {
    /// The folder got commits from outside.
    Ready,
    Files(Preview),
}

/// The end of "Create first commit".
pub enum Committed {
    Done,
    /// The files are not the confirmed files.
    Changed(Preview),
    Failed(String),
}

/// The files of the first commit of `dir`.
pub fn list(dir: &Path) -> Result<Listed, String> {
    let text = |e: kartaro_core::Error| e.to_string();
    if first_commit::folder_state(dir).map_err(text)? == FolderState::Ready {
        return Ok(Listed::Ready);
    }
    first_commit::preview(dir).map(Listed::Files).map_err(text)
}

/// Makes the first commit of `dir` with the confirmed `files`.
pub fn commit(dir: &Path, files: &[String]) -> Committed {
    let Err(e) = first_commit::start(dir, files) else { return Committed::Done };
    match first_commit::preview(dir) {
        Ok(preview) if preview.files != files => Committed::Changed(preview),
        _ => Committed::Failed(e.to_string()),
    }
}

/// What the agents cannot do in a folder with no commit.
pub fn warning_text(state: Option<FolderState>) -> &'static str {
    match state {
        Some(FolderState::NoCommits) => {
            "This repository has no commits: the agents work in the folder, one at a time, with no diff, merge or revert."
        }
        _ => "This folder has no git: the agents work in it, one at a time, with no diff, merge or revert.",
    }
}

pub fn alert_text(alert: &Alert) -> String {
    match alert.reason {
        AlertReason::Secret => format!("{}: possible secret", alert.path),
        AlertReason::Large => format!("{}: larger than {} MB", alert.path, LARGE_FILE_BYTES / (1024 * 1024)),
        AlertReason::Generated { files: 1 } => format!("{}/: generated folder, 1 file", alert.path),
        AlertReason::Generated { files } => format!("{}/: generated folder, {files} files", alert.path),
    }
}

pub fn count_text(files: usize) -> String {
    match files {
        1 => "The first commit gets 1 file".into(),
        n => format!("The first commit gets {n} files"),
    }
}

/// The line below the list when it does not show all the files.
pub fn hidden_text(files: usize) -> Option<String> {
    let hidden = files.checked_sub(MAX_ROWS).filter(|n| *n > 0)?;
    Some(format!("and {hidden} more"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_texts() {
        let alert = |reason| alert_text(&Alert { path: "x".into(), reason });
        assert_eq!(alert(AlertReason::Secret), "x: possible secret");
        assert_eq!(alert(AlertReason::Large), "x: larger than 10 MB");
        assert_eq!(alert(AlertReason::Generated { files: 1 }), "x/: generated folder, 1 file");
        assert_eq!(alert(AlertReason::Generated { files: 3 }), "x/: generated folder, 3 files");
        assert_eq!(hidden_text(MAX_ROWS), None);
        assert_eq!(hidden_text(MAX_ROWS + 5).as_deref(), Some("and 5 more"));
        assert_eq!(count_text(1), "The first commit gets 1 file");
        assert_eq!(count_text(2), "The first commit gets 2 files");
        assert!(warning_text(Some(FolderState::NoCommits)).starts_with("This repository has no commits"));
        assert!(warning_text(Some(FolderState::NoRepository)).starts_with("This folder has no git"));
    }
}
