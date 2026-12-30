//! The questions of an agent and the answers of the human.
//! Doc: docs/business-rules/tasks/lifecycle.md

use super::*;

/// The answer of the question comment `question_id`: the first `answer` comment after it
/// and before the next question comment.
pub fn answer_of(comments: &[Comment], question_id: i64) -> Option<&Comment> {
    let index = comments.iter().position(|c| c.id == question_id)?;
    let rest = &comments[index + 1..];
    let end = rest.iter().position(|c| c.kind == CommentKind::Question).unwrap_or(rest.len());
    rest[..end].iter().find(|c| c.kind == CommentKind::Answer)
}

/// The question comment that the answer comment `answer_id` answers.
/// It is the nearest question comment before it whose answer is this comment.
pub fn question_of(comments: &[Comment], answer_id: i64) -> Option<&Comment> {
    let index = comments.iter().position(|c| c.id == answer_id)?;
    comments[..index]
        .iter()
        .rev()
        .find(|q| q.kind == CommentKind::Question && answer_of(comments, q.id).map(|a| a.id) == Some(answer_id))
}

/// The question of `comments` that waits for an answer, when the task has the status `status`.
/// It is the last `question` comment, with no `answer` comment after it, and with at least one question.
pub fn open_question(status: Status, comments: &[Comment]) -> Option<&Comment> {
    if status != Status::AwaitingHuman {
        return None;
    }
    let last = comments.iter().rposition(|c| c.kind == CommentKind::Question)?;
    if answer_of(comments, comments[last].id).is_some() {
        return None;
    }
    let c = &comments[last];
    (!c.questions.is_empty()).then_some(c)
}

/// Maximum questions in one `ask_human` call.
pub const MAX_QUESTIONS: usize = 4;

/// Maximum options in one question.
pub const MAX_OPTIONS: usize = 4;

/// Maximum characters in a question header.
pub const MAX_HEADER_CHARS: usize = 12;

/// A question of an agent to the human, like the question tool of agent harnesses.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Question {
    /// A short label, for example "Auth". Can be empty.
    #[serde(default)]
    pub header: String,
    pub question: String,
    /// The choices. The human can always type another answer.
    #[serde(default)]
    pub options: Vec<QuestionOption>,
    /// The human can select more than one option.
    #[serde(default)]
    pub multi_select: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct QuestionOption {
    pub label: String,
    #[serde(default)]
    pub description: String,
}

/// The human answer to one question.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    /// The labels of the selected options.
    #[serde(default)]
    pub selected: Vec<String>,
    /// Free text: the "Other" answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other: Option<String>,
}

/// Checks the questions of an `ask_human` call.
pub fn check_questions(questions: &[Question]) -> Result<(), Error> {
    if questions.is_empty() || questions.len() > MAX_QUESTIONS {
        return Err(Error::Invalid(format!("ask 1 to {MAX_QUESTIONS} questions")));
    }
    for (i, q) in questions.iter().enumerate() {
        let n = i + 1;
        if q.question.trim().is_empty() {
            return Err(Error::Invalid(format!("question {n} is empty")));
        }
        if q.header.trim().chars().count() > MAX_HEADER_CHARS {
            return Err(Error::Invalid(format!("header of question {n} is longer than {MAX_HEADER_CHARS} characters")));
        }
        if q.options.len() > MAX_OPTIONS {
            return Err(Error::Invalid(format!("question {n} has more than {MAX_OPTIONS} options")));
        }
        for (j, o) in q.options.iter().enumerate() {
            if o.label.trim().is_empty() {
                return Err(Error::Invalid(format!("question {n} has an empty option label")));
            }
            if q.options[..j].iter().any(|p| p.label.trim() == o.label.trim()) {
                return Err(Error::Invalid(format!("question {n} has the option '{}' two times", o.label.trim())));
            }
        }
        if q.multi_select && q.options.len() < 2 {
            return Err(Error::Invalid(format!("question {n} is multi_select and needs 2 or more options")));
        }
    }
    Ok(())
}

/// Checks the answers against the questions. Returns the answers with trimmed text.
pub fn check_answers(questions: &[Question], answers: &[Answer]) -> Result<Vec<Answer>, Error> {
    if answers.len() != questions.len() {
        return Err(Error::Invalid(format!("give {} answers, one for each question", questions.len())));
    }
    let mut out = Vec::with_capacity(answers.len());
    for (i, (q, a)) in questions.iter().zip(answers).enumerate() {
        let n = i + 1;
        for label in &a.selected {
            if !q.options.iter().any(|o| o.label == *label) {
                return Err(Error::Invalid(format!("question {n} has no option '{label}'")));
            }
        }
        if !q.multi_select && a.selected.len() > 1 {
            return Err(Error::Invalid(format!("question {n} accepts only one option")));
        }
        let other = a.other.as_deref().map(str::trim).filter(|o| !o.is_empty()).map(str::to_string);
        if a.selected.is_empty() && other.is_none() {
            return Err(Error::Invalid(format!("answer question {n}: select an option or type an answer")));
        }
        out.push(Answer { selected: a.selected.clone(), other });
    }
    Ok(out)
}

/// The readable text of the answers, one line for each question: `Header: label1, label2; other text`.
pub fn answer_text(questions: &[Question], answers: &[Answer]) -> String {
    let mut lines = Vec::with_capacity(answers.len());
    for (q, a) in questions.iter().zip(answers) {
        let mut value = a.selected.join(", ");
        if let Some(other) = &a.other {
            if !value.is_empty() {
                value.push_str("; ");
            }
            value.push_str(other);
        }
        let label = if q.header.trim().is_empty() { q.question.trim() } else { q.header.trim() };
        lines.push(if questions.len() == 1 { value } else { format!("{label}: {value}") });
    }
    lines.join("\n")
}
