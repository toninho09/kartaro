//! The questions of the agents: the form of an open question, and an answered question.

use kartaro_core::{Answer, Comment, Error, Question, answer_note};
use maud::{Html, html};
use serde_json::json;

use crate::markdown::{Links, render};
use crate::ui::icon;

/// The form of the open question `c` of a card. The core checks the answers. `place` is the part of the page:
/// the dialog of a card can show the same question over the list.
pub(crate) fn form(reference: &str, c: &Comment, place: &str, links: &Links) -> Html {
    let id = c.id;
    html! {
        form.answer id={ "answer-" (place) "-" (id) } data-post="/do/answer" {
            input type="hidden" name="card" value=(reference);
            input type="hidden" name="question" value=(id);
            (fields(&c.questions, &[], &format!("answer:{id}"), links))
            p { button.button.primary { (icon("check")) "Send answer" } }
        }
    }
}

/// The options and the field of each question. `other` tells the questions that accept another answer: no value is
/// yes. `draft` starts the key of the texts that the human did not send.
pub(crate) fn fields(questions: &[Question], other: &[bool], draft: &str, links: &Links) -> Html {
    html! {
            @for (i, q) in questions.iter().enumerate() {
                fieldset {
                    legend { (title(q, links)) }
                    @for (j, option) in q.options.iter().enumerate() {
                        label.option {
                            // The options of one question have one name, so the browser permits one of them.
                            input type=(if q.multi_select { "checkbox" } else { "radio" })
                                name=(if q.multi_select { format!("option-{i}-{j}") } else { format!("option-{i}") })
                                value=(j);
                            span {
                                (option.label)
                                @if !option.description.is_empty() { small.muted { (option.description) } }
                            }
                        }
                    }
                    @if q.options.is_empty() || other.get(i).copied().unwrap_or(true) {
                        @let label = if q.options.is_empty() { "Your answer" } else { "Other answer" };
                        input name={ "other-" (i) } placeholder={ (label) "…" } aria-label=(label) autocomplete="off"
                            data-draft={ (draft) ":" (i) };
                    }
                }
            }
    }
}

/// The answers of the form, in the order of the questions. A value that is not an option of the question is an
/// error: the page can be older than the question.
pub(crate) fn answers(questions: &[Question], fields: &[(String, String)]) -> Result<Vec<Answer>, Error> {
    let read = |(i, q): (usize, &Question)| {
        let one = format!("option-{i}");
        let many = format!("option-{i}-");
        let mut selected = Vec::new();
        for (_, value) in fields.iter().filter(|(name, _)| *name == one || name.starts_with(&many)) {
            let option = value.parse().ok().and_then(|j: usize| q.options.get(j));
            let option = option.ok_or_else(|| Error::Invalid("The question has no such option.".into()))?;
            selected.push(option.label.clone());
        }
        let other = fields.iter().find(|(name, _)| *name == format!("other-{i}")).map(|(_, text)| text.trim());
        Ok(Answer { selected, other: other.filter(|text| !text.is_empty()).map(String::from) })
    };
    questions.iter().enumerate().map(read).collect()
}

/// An answered question of a card.
pub(crate) fn answered(project: &str, c: &Comment, answer: Option<&Comment>, links: &Links) -> Html {
    let own = |i: usize| answer.and_then(|a| a.answers.get(i));
    // The human can keep the answer for the later tasks (P-43).
    let keep = |q: &Question, own: &Answer| {
        let note = json!({ "project": project, "text": answer_note(q, own) });
        html! {
            button.button.quiet type="button" title="All the agents of the project read it"
                data-post="/do/note" data-values=(note.to_string()) { (icon("book-open")) "Save to memory" }
        }
    };
    html! {
        @for (i, q) in c.questions.iter().enumerate() {
            div.answered { (chosen(q, own(i), links)) @if let Some(own) = own(i) { (keep(q, own)) } }
        }
    }
}

/// The answered questions of a conversation.
pub(crate) fn with_answers<'a>(
    questions: &[Question],
    answer: impl Fn(usize) -> Option<&'a Answer>,
    links: &Links,
) -> Html {
    html! { @for (i, q) in questions.iter().enumerate() { div.answered { (chosen(q, answer(i), links)) } } }
}

/// The options of a question, with a mark on the selected ones.
fn chosen(q: &Question, own: Option<&Answer>, links: &Links) -> Html {
    html! {
        (title(q, links))
        p.line {
            @for option in &q.options {
                @let chosen = own.is_some_and(|a| a.selected.contains(&option.label));
                span.choice.chosen[chosen] { @if chosen { (icon("check")) } (option.label) }
            }
            @if let Some(other) = own.and_then(|a| a.other.as_ref()) { span.choice.chosen { (icon("check")) (other) } }
        }
    }
}

fn title(q: &Question, links: &Links) -> Html {
    html! {
        div.question {
            span.question-mark aria-hidden="true" { "?" }
            @if !q.header.is_empty() { span.pill.question-header { (q.header) } }
            (render(&q.question, links))
        }
    }
}

#[cfg(test)]
mod tests {
    use kartaro_core::QuestionOption;

    use super::*;

    fn question(options: &[&str], multi_select: bool) -> Question {
        let option = |label: &&str| QuestionOption { label: label.to_string(), description: String::new() };
        Question {
            question: "Which?".into(),
            options: options.iter().map(option).collect(),
            multi_select,
            ..Default::default()
        }
    }

    fn fields(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect()
    }

    #[test]
    fn reads_the_answers_in_the_order_of_the_questions() {
        let questions = [question(&["Red", "Blue"], false), question(&["A", "B", "C"], true), question(&[], false)];
        let sent = fields(&[
            ("card", "api#1"),
            ("option-1-2", "2"),
            ("option-1-0", "0"),
            ("option-0", "1"),
            ("other-2", " x "),
        ]);
        let read = answers(&questions, &sent).unwrap();
        assert_eq!(read[0], Answer { selected: vec!["Blue".into()], other: None });
        assert_eq!(read[1], Answer { selected: vec!["C".into(), "A".into()], other: None });
        assert_eq!(read[2], Answer { selected: vec![], other: Some("x".into()) });
    }

    #[test]
    fn an_option_that_does_not_exist_is_an_error() {
        let questions = [question(&["Red"], false)];
        for value in ["1", "-1", "Red", ""] {
            assert!(answers(&questions, &fields(&[("option-0", value)])).is_err(), "{value}");
        }
        assert_eq!(answers(&questions, &fields(&[("other-0", "  ")])).unwrap(), [Answer::default()]);
    }
}
