//! The text that the task dialog copies: the reference and the task as Markdown (G-38).
//! Doc: docs/gui/task-dialog/fields.md

use kartaro_core::{Comment, CommentKind, TaskDetail, civil_time};

/// The task as Markdown for a chat with an agent. Empty fields do not appear.
// decisions (G-116)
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
    if !t.waits_on_plans.is_empty() {
        out.push_str(&format!("Waits on: {}\n", t.plans_text()));
    }
    let description = t.description.trim();
    if !description.is_empty() {
        out.push_str(&format!("\n## Description\n\n{description}\n"));
    }
    if !t.steps.is_empty() {
        out.push_str("\n## Steps\n\n");
        for step in &t.steps {
            out.push_str(&format!(
                "- [{}] {}\n",
                match step.done {
                    true => 'x',
                    false => ' ',
                },
                step.text
            ));
        }
    }
    let comments: Vec<&Comment> = d
        .comment_list
        .iter()
        .filter(|c| !c.body.trim().is_empty() || !c.questions.is_empty() || !c.answers.is_empty())
        .collect();
    if !comments.is_empty() {
        out.push_str("\n## Comments\n");
        for c in comments {
            // An answer comment shows the selected options, one list for each question.
            let text = match c.kind {
                CommentKind::Answer => {
                    let lists: Vec<String> = c
                        .answers
                        .iter()
                        .map(|a| {
                            let mut s = a.selected.join(", ");
                            if let Some(other) = a.other.as_deref().filter(|o| !o.is_empty()) {
                                if !s.is_empty() {
                                    s.push_str("; ");
                                }
                                s.push_str(other);
                            }
                            s
                        })
                        .collect();
                    format!("Answer: {}", lists.join(" | "))
                }
                _ => c.body.trim().to_string(),
            };
            out.push_str(&format!("\n- {} · {}: {text}", c.author, utc_datetime(c.created_at)));
            // A question shows its options; the answer comment after it marks the selected options.
            let answer = kartaro_core::answer_of(&d.comment_list, c.id);
            for (qi, q) in c.questions.iter().enumerate() {
                let header = match q.header.is_empty() {
                    true => String::new(),
                    false => format!("{}: ", q.header),
                };
                out.push_str(&format!("\n  - {header}{}", q.question));
                let a = answer.and_then(|a| a.answers.get(qi));
                for o in &q.options {
                    let chosen = a.is_some_and(|a| a.selected.contains(&o.label));
                    out.push_str(&format!(
                        "\n    - [{}] {}",
                        match chosen {
                            true => 'x',
                            false => ' ',
                        },
                        o.label
                    ));
                }
                if let Some(other) = a.and_then(|a| a.other.as_deref()) {
                    out.push_str(&format!("\n    - Other: {other}"));
                }
            }
        }
        out.push('\n');
    }
    if !d.logs.is_empty() {
        out.push_str("\n## Work log\n");
        for l in &d.logs {
            out.push_str(&format!("\n- {} · {}: {}", l.author, utc_datetime(l.created_at), l.body));
        }
        out.push('\n');
    }
    out
}

/// The text of a comment for a list: the body, then each question with its options, or the answer.
/// A question or an answer comment can have an empty body.
pub(super) fn comment_text(c: &Comment) -> String {
    let mut text = c.body.trim().to_string();
    for q in &c.questions {
        if !text.is_empty() {
            text.push('\n');
        }
        let header = match q.header.is_empty() {
            true => String::new(),
            false => format!("{}: ", q.header),
        };
        text.push_str(&header);
        text.push_str(&q.question);
        for o in &q.options {
            text.push_str(&format!("\n  • {}", o.label));
        }
    }
    for a in &c.answers {
        if !text.is_empty() {
            text.push('\n');
        }
        let mut s = a.selected.join(", ");
        if let Some(other) = a.other.as_deref().filter(|o| !o.is_empty()) {
            if !s.is_empty() {
                s.push_str("; ");
            }
            s.push_str(other);
        }
        text.push_str(&format!("Answer: {s}"));
    }
    text
}

/// A Unix time as a UTC date and time, for example `2026-12-19 14:03 UTC`.
fn utc_datetime(ts: i64) -> String {
    let (year, month, day, hour, minute, _) = civil_time(ts);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02} UTC")
}

#[cfg(test)]
mod tests;
