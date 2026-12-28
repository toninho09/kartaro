//! The review of a card by the human.

use kartaro_core::{HUMAN, ReviewerProgress, Task, TaskDetail};

use crate::marks::approved_count;

/// The error of "Request changes" with no reason.
pub const NO_REASON: &str = "Enter a comment or add a line note, then select Request changes.";

/// The size of the last code round and its check.
pub fn code_text(t: &Task) -> String {
    let Some((added, removed)) = t.code_stat else { return "No code".into() };
    let check = if t.checked { " · check passed" } else { "" };
    format!("+{added} −{removed}{check}")
}

/// `true` when the task has a line note of the human since it entered its status. The note is the reason of
/// "Request changes", so a comment is not necessary (G-81).
pub fn has_note(d: &TaskDetail) -> bool {
    d.comment_list.iter().any(|c| c.note.is_some() && c.author_kind == HUMAN && c.created_at >= d.task.status_at)
}

/// The agents that approved the card, and `true` when all of them did. With more reviewers, the text has their
/// names; before all of them approve, it has the count.
pub fn approval_line(agents: Option<&[String]>, progress: Option<&[ReviewerProgress]>) -> Option<(String, bool)> {
    match (agents, progress) {
        (Some(agents), progress) => {
            let names = progress.map(|list| list.iter().map(|r| r.name.clone()).collect::<Vec<_>>());
            Some((format!("Approved by {}", names.unwrap_or_else(|| agents.to_vec()).join(", ")), true))
        }
        (None, Some(list)) => Some((format!("{} of {} approved", approved_count(list), list.len()), false)),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::task;

    #[test]
    fn tells_the_code_of_a_card() {
        let mut t = task(1, None, None, &[]);
        assert_eq!(code_text(&t), "No code");
        t.code_stat = Some((24, 6));
        assert_eq!(code_text(&t), "+24 −6");
        t.checked = true;
        assert_eq!(code_text(&t), "+24 −6 · check passed");
    }

    #[test]
    fn tells_who_approved() {
        assert_eq!(approval_line(None, None), None);
        let agents = ["claude".to_string(), "codex".to_string()];
        assert_eq!(approval_line(Some(&agents), None), Some(("Approved by claude, codex".into(), true)));
        assert_eq!(approval_line(None, Some(&[])), Some(("0 of 0 approved".into(), false)));
    }
}
