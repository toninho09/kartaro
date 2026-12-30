//! The code rounds of a task, their files and the line notes.
//! Doc: docs/business-rules/code/review.md

use super::*;

/// What an agent gives for the code of a task (M-21).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodeSpec {
    /// Only these commits, also on a branch with other work.
    Commits(Vec<String>),
    /// The commits of `branch` after `base`.
    Branch { branch: String, base: String },
}

/// One changed file of a code round.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeFile {
    pub path: String,
    /// The old path of a renamed file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    pub added: u32,
    pub removed: u32,
    /// `false` when the patch does not hold the file: a binary file, a large file, a lock file,
    /// or a file after the size limit of the round.
    pub shown: bool,
    /// The file name of the copy of an image in the `files/` directory (M-22). `None` for a file
    /// that is not an image, and for an image past a limit of the round.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
}

/// The bytes of an image file of a code round. The service writes the copy to `files/`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeImage {
    pub path: String,
    pub bytes: Vec<u8>,
}

/// One commit of a code round.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CodeCommit {
    pub sha: String,
    pub subject: String,
    pub author: String,
    pub committed_at: i64,
}

/// The code that `repo::snapshot` reads from a repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeSnapshot {
    pub branch: Option<String>,
    pub base: Option<String>,
    /// The commits, oldest first, each with its patch.
    pub commits: Vec<(CodeCommit, String)>,
    pub files: Vec<CodeFile>,
    /// The patch of all the commits together. `None` when the commits are not one chain.
    pub patch: Option<String>,
    /// The images of the round, in the order of `files`.
    pub images: Vec<CodeImage>,
    /// The commits before and at the end of the code. `None` when the commits are not one chain.
    pub range: Option<(String, String)>,
    /// The changes since the last round (`repo::since`). `None`: not known.
    pub since: Option<String>,
}

impl CodeSnapshot {
    /// The added and removed lines of all the files.
    pub fn stat(&self) -> (u32, u32) {
        self.files.iter().fold((0, 0), |(a, r), f| (a + f.added, r + f.removed))
    }
}

/// The code change of an update.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::large_enum_variant, reason = "an update has one value and does not live long")]
pub enum CodeChange {
    /// Add this snapshot as the next round.
    Round(CodeSnapshot),
    /// No code: the move to `review` skips the code rule.
    None,
}

/// One code round of a task: the code that one send gave (M-21).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CodeRound {
    #[serde(skip)]
    pub id: i64,
    /// 1 for the first round of the task.
    pub round: i64,
    pub author: String,
    pub author_kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    pub commits: Vec<CodeCommit>,
    pub files: Vec<CodeFile>,
    pub added: u32,
    pub removed: u32,
    /// `true` when the round has one patch of all the commits together.
    #[serde(skip)]
    pub combined: bool,
    /// `true` when Kartaro knows the changes since the last round (P-58).
    #[serde(skip)]
    pub since: bool,
    pub created_at: i64,
    /// The seconds of the check that passed before the move to review (P-29). `None` = no check.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check_secs: Option<u32>,
    /// The check after the move to review, when it did not pass (P-d20261229-2).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check: Option<RoundCheck>,
}

/// The state of the check that Kartaro runs after the move to review. `CodeRound::check_secs` has a passed check.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RoundCheck {
    /// The check waits or runs.
    Pending,
    /// The check failed, with its summary.
    Failed(String),
    /// Kartaro cannot run the check, with the reason.
    Error(String),
}

impl RoundCheck {
    pub(crate) const PENDING: &str = "pending";
    pub(crate) const FAILED: &str = "failed";
    pub(crate) const ERROR: &str = "error";

    pub(crate) fn from_db(state: &str, note: &str) -> Option<Self> {
        match state {
            Self::PENDING => Some(Self::Pending),
            Self::FAILED => Some(Self::Failed(note.into())),
            Self::ERROR => Some(Self::Error(note.into())),
            _ => None,
        }
    }

    /// For example `check pending`.
    pub fn text(&self) -> String {
        match self {
            Self::Pending => "check pending".into(),
            Self::Failed(summary) => summary.clone(),
            Self::Error(reason) => format!("cannot run the check: {reason}"),
        }
    }
}

/// The patches of one code round, for the diff view.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CodePatches {
    /// The patch of all the commits together. `None` when the commits are not one chain.
    pub combined: Option<String>,
    /// The patch of each commit, in the order of `CodeRound::commits`.
    pub commits: Vec<String>,
    /// The changes since the last round, without the changes that a rebase brought (P-58).
    pub since: Option<String>,
}

/// The side of a diff line: the old file or the new file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Old,
    New,
}

impl Side {
    pub fn as_str(self) -> &'static str {
        match self {
            Side::Old => "old",
            Side::New => "new",
        }
    }

    pub fn parse(s: &str) -> Side {
        if s == "old" { Side::Old } else { Side::New }
    }
}

/// The code lines of a line note: one line, or a range from `start` to `line`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct LineRef {
    #[serde(skip)]
    pub round_id: i64,
    /// The number of the round. A write ignores it and reads it from `round_id`.
    pub round: i64,
    pub path: String,
    /// The first line of the range. It is `line` for a note on one line.
    pub start: u32,
    pub start_side: Side,
    /// The last line. The note shows under it.
    pub line: u32,
    pub side: Side,
    /// The text of the code lines, one line for each code line.
    pub code: String,
}

impl LineRef {
    /// `true` when the note is on more than one code line.
    pub fn is_range(&self) -> bool {
        self.start != self.line || self.start_side != self.side
    }

    /// The lines of the note: `42` for one line, `10-14` for a range.
    pub fn lines(&self) -> String {
        if self.is_range() { format!("{}-{}", self.start, self.line) } else { self.line.to_string() }
    }
}

/// A note on one code line, before it is saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineNote {
    pub at: LineRef,
    pub body: String,
}

/// How important a point of a review is. It is a guide for the author (P-c139).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Blocker,
    Major,
    Minor,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Blocker => "blocker",
            Severity::Major => "major",
            Severity::Minor => "minor",
        }
    }

    pub fn parse(s: &str) -> Option<Severity> {
        match s {
            "blocker" => Some(Severity::Blocker),
            "major" => Some(Severity::Major),
            "minor" => Some(Severity::Minor),
            _ => None,
        }
    }
}

/// One defect that a reviewer found in the code (P-c139).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewPoint {
    pub file: String,
    /// The first line of the point.
    pub line: u32,
    /// The last line of a point on a range.
    pub end_line: Option<u32>,
    pub severity: Severity,
    pub text: String,
}

/// The limit of the line notes in one update.
pub const MAX_NOTES: usize = 200;

/// The limit of the code lines that one line note quotes.
pub const MAX_NOTE_LINES: usize = 50;

/// The maximum size of one image of a code round: 5 MB (M-22).
pub const MAX_CODE_IMAGE_BYTES: usize = 5 * 1024 * 1024;

/// The maximum size of all the images of one code round: 20 MB (M-22).
pub const MAX_CODE_ROUND_IMAGE_BYTES: usize = 20 * 1024 * 1024;

/// The maximum size of the changes since a code round that `get_task` shows to a reviewer: 32 KiB (P-c141).
/// Over the limit, the reply names the command to read the changes.
pub const MAX_CHANGES_BYTES: usize = 32 * 1024;

/// The changes of the code rounds after the one that a reviewer read last (P-c141).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangesSince {
    /// The number of the code round that the reviewer read last.
    pub base_round: i64,
    /// The number of the latest code round of the card.
    pub last_round: i64,
    /// The changes of the rounds after the base. `None` when Kartaro does not know all of them, or when
    /// they are over `MAX_CHANGES_BYTES`.
    pub text: Option<String>,
    /// The size of the changes in bytes.
    pub bytes: usize,
    /// `true` when Kartaro knows the changes and they are over the limit.
    pub too_large: bool,
    /// The command that reads the changes, when the rounds have their commits. `from` is the last commit
    /// of the base round and `to` the last commit of the latest round.
    pub command: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_state_of_a_check_has_a_text() {
        let text = |state, note| RoundCheck::from_db(state, note).map(|c| c.text());
        assert_eq!(text(RoundCheck::PENDING, "").as_deref(), Some("check pending"));
        assert_eq!(
            text(RoundCheck::FAILED, "check failed (exit 1, 2 s)").as_deref(),
            Some("check failed (exit 1, 2 s)")
        );
        assert_eq!(text(RoundCheck::ERROR, "no sandbox").as_deref(), Some("cannot run the check: no sandbox"));
        assert_eq!(text("", ""), None);
    }

    #[test]
    fn a_severity_reads_its_own_text() {
        for severity in [Severity::Blocker, Severity::Major, Severity::Minor] {
            assert_eq!(Severity::parse(severity.as_str()), Some(severity));
        }
        assert_eq!(Severity::parse("other"), None);
    }
}
