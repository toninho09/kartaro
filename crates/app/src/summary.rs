//! The state of the git work in the dialogs of a merge, a pull request and a revert, line by line. An interface
//! only draws the lines.

use kartaro_core::check::CheckOutcome;

use crate::text::count;

/// The conflict files that a dialog shows.
const FILES_SHOWN: usize = 8;

/// The meaning of a line. An interface gives it an icon and a color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Wait,
    Good,
    Bad,
    Warning,
    /// Another card changes the same files. `real`: git cannot merge the two branches.
    OtherCard {
        real: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    State(Mark, String),
    /// Work that continues, with its seconds until now.
    Working(String, u64),
    /// A file of the line before it.
    File(String),
    /// More about the line before it.
    Detail(String),
    /// What the human can do now. It has a space before it.
    Next(String),
    /// The end of the output of a check.
    Output(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub lines: Vec<Line>,
    /// The human can start the work.
    pub ready: bool,
    /// Git cannot do the work because of a conflict.
    pub conflict: bool,
}

impl Summary {
    pub(crate) fn state(&mut self, mark: Mark, text: impl Into<String>) {
        self.lines.push(Line::State(mark, text.into()));
    }

    /// The conflict files, with `text` as their title.
    pub(crate) fn conflict(&mut self, text: String, files: &[String]) {
        self.conflict = true;
        self.state(Mark::Bad, text);
        self.lines.extend(files.iter().take(FILES_SHOWN).cloned().map(Line::File));
        if files.len() > FILES_SHOWN {
            self.lines.push(Line::Detail(format!("and {} more", files.len() - FILES_SHOWN)));
        }
    }

    pub(crate) fn failed(&mut self, text: String, outcome: &CheckOutcome) {
        self.state(Mark::Bad, text);
        if !outcome.tail.is_empty() {
            self.lines.push(Line::Output(outcome.tail.clone()));
        }
    }
}

/// The text of a merge with no conflict.
pub(crate) fn clean(commits: usize, files: usize, added: usize, removed: usize) -> String {
    format!("No conflict. {}, {}, +{added} −{removed}", count(commits, "commit"), count(files, "file"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_list_of_files_has_an_end() {
        let files: Vec<String> = (1..=10).map(|n| format!("f{n}")).collect();
        let mut s = Summary::default();
        s.conflict("Conflict".into(), &files);
        assert_eq!(s.lines.len(), 10);
        assert_eq!((&s.lines[1], &s.lines[9]), (&Line::File("f1".into()), &Line::Detail("and 2 more".into())));
        assert!(s.conflict && !s.ready);
        assert_eq!(clean(1, 2, 3, 4), "No conflict. 1 commit, 2 files, +3 −4");
    }
}
