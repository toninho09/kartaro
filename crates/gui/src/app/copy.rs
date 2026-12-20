//! The text that the task dialog copies: the reference and the task as Markdown (G-38).

use kartaro_core::{Comment, TaskDetail};

/// The task as Markdown for a chat with an agent. Empty fields do not appear.
pub(super) fn task_markdown(d: &TaskDetail) -> String {
    let t = &d.task;
    let mut out = format!("# {}\n\n", t.title.trim());
    let mut meta = vec![t.reference.clone(), t.status.label().to_string()];
    if let Some(p) = t.priority {
        meta.push(format!("P{p}"));
    }
    if let Some(o) = &t.owner {
        meta.push(o.clone());
    }
    out.push_str(&meta.join(" · "));
    out.push('\n');
    if !t.tags.is_empty() {
        out.push_str(&format!("Tags: {}\n", t.tags.join(", ")));
    }
    if !t.waits_on.is_empty() {
        out.push_str(&format!("Waits on: {}\n", t.waits_on.join(", ")));
    }
    let description = t.description.trim();
    if !description.is_empty() {
        out.push_str(&format!("\n## Description\n\n{description}\n"));
    }
    let comments: Vec<&Comment> = d.comment_list.iter().filter(|c| !c.body.trim().is_empty()).collect();
    if !comments.is_empty() {
        out.push_str("\n## Comments\n");
        for c in comments {
            out.push_str(&format!("\n- {} · {}: {}", c.author, utc_datetime(c.created_at), c.body.trim()));
        }
        out.push('\n');
    }
    out
}

/// A Unix time as a UTC date and time, for example `2026-12-19 14:03 UTC`.
fn utc_datetime(ts: i64) -> String {
    let days = ts.div_euclid(86_400);
    let secs = ts.rem_euclid(86_400);
    // Civil date from days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    format!("{year:04}-{month:02}-{day:02} {:02}:{:02} UTC", secs / 3_600, (secs % 3_600) / 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kartaro_core::{CommentKind, Status, Task};

    fn task() -> Task {
        Task {
            id: 12,
            reference: "api#12".into(),
            project: "api".into(),
            project_id: 1,
            number: 12,
            title: "Fix login".into(),
            description: "Users see a timeout.".into(),
            status: Status::Doing,
            position: 1.,
            priority: Some(1),
            human: false,
            owner: Some("claude".into()),
            created_by: "human".into(),
            tags: vec!["auth".into(), "bug".into()],
            waits_on: vec!["api#3".into()],
            waiting: false,
            comments: 0,
            created_at: 0,
            updated_at: 0,
            status_at: 0,
            steps: Vec::new(),
            lease_at: None,
        }
    }

    fn comment(author: &str, body: &str, created_at: i64) -> Comment {
        Comment {
            id: 1,
            author: author.into(),
            author_kind: if author == "human" { "human".into() } else { "agent".into() },
            kind: CommentKind::Note,
            body: body.into(),
            questions: Vec::new(),
            answers: Vec::new(),
            created_at,
            edited_at: None,
        }
    }

    #[test]
    fn markdown_without_comments() {
        let detail = TaskDetail {
            task: task(),
            comment_list: Vec::new(),
            blocks: Vec::new(),
            changes: Vec::new(),
            logs: Vec::new(),
            attachments: Vec::new(),
        };
        assert_eq!(
            task_markdown(&detail),
            "# Fix login\n\napi#12 · Doing · P1 · claude\nTags: auth, bug\nWaits on: api#3\n\n## Description\n\nUsers see a timeout.\n"
        );
    }

    #[test]
    fn markdown_skips_empty_fields() {
        let mut t = task();
        t.priority = None;
        t.owner = None;
        t.tags = Vec::new();
        t.waits_on = Vec::new();
        t.description = "  ".into();
        let detail = TaskDetail {
            task: t,
            comment_list: Vec::new(),
            blocks: Vec::new(),
            changes: Vec::new(),
            logs: Vec::new(),
            attachments: Vec::new(),
        };
        assert_eq!(task_markdown(&detail), "# Fix login\n\napi#12 · Doing\n");
    }

    #[test]
    fn markdown_with_comments() {
        let detail = TaskDetail {
            task: task(),
            comment_list: vec![comment("claude", "Hello", 0), comment("human", "Hi", 3_661)],
            blocks: Vec::new(),
            changes: Vec::new(),
            logs: Vec::new(),
            attachments: Vec::new(),
        };
        assert_eq!(
            task_markdown(&detail),
            "# Fix login\n\napi#12 · Doing · P1 · claude\nTags: auth, bug\nWaits on: api#3\n\n## Description\n\nUsers see a timeout.\n\n## Comments\n\n- claude · 1970-01-01 00:00 UTC: Hello\n- human · 1970-01-01 01:01 UTC: Hi\n"
        );
    }
}
