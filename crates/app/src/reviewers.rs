//! The reviewers of one card (P-142): the rows of the menu, the choice and its texts.

use kartaro_core::{CardReviewers, Member, ReviewerWarning, Workflow};

/// One check box of the menu. A member has the negative ID of the member, as in `Workflow::card_reviewers`.
#[derive(Debug, PartialEq, Eq)]
pub struct Row {
    pub id: i64,
    pub label: String,
    pub checked: bool,
    /// The name of the checked reviewer of the project that this member already is.
    pub reviews_as: Option<String>,
}

/// The rows of the reviewers of the project and the rows of the members.
pub fn rows(wf: &Workflow, team: &[Member], choice: Option<&CardReviewers>) -> (Vec<Row>, Vec<Row>) {
    let now = wf.card_reviewers(choice, team);
    let checked = |id: i64| now.iter().any(|r| r.id == id);
    let row = |id, label: &str, reviews_as| Row { id, label: label.to_string(), checked: checked(id), reviews_as };
    let project = wf.reviewers();
    let members = team.iter().map(|m| {
        let same = project.iter().find(|r| checked(r.id) && r.choice.member == Some(m.id));
        row(-m.id, &m.name, same.map(|r| r.label().to_string()))
    });
    let members = members.collect();
    (project.iter().map(|r| row(r.id, r.label(), None)).collect(), members)
}

/// The choice after the human checks or clears the row `id`.
pub fn toggle(wf: &Workflow, team: &[Member], choice: Option<&CardReviewers>, id: i64, on: bool) -> CardReviewers {
    let mut ids: Vec<i64> = wf.card_reviewers(choice, team).iter().map(|r| r.id).filter(|i| *i != id).collect();
    if on {
        ids.push(id);
    }
    let all = wf.reviewers();
    let project: Vec<_> = all.iter().filter(|r| ids.contains(&r.id)).collect();
    // A member that a checked reviewer of the project already is does not stay in the list.
    let members = ids.iter().filter(|i| **i < 0).map(|i| -i);
    let members = members.filter(|m| project.iter().all(|r| r.choice.member != Some(*m))).collect();
    let project = (project.len() < all.len()).then(|| project.iter().map(|r| r.id).collect());
    CardReviewers { project, members }
}

/// The text of the button, and the text next to it.
pub fn summary(wf: &Workflow, team: &[Member], choice: Option<&CardReviewers>) -> (String, Option<String>) {
    match wf.choice_names(choice, team) {
        Some(names) if names.is_empty() => {
            ("No reviewer".into(), Some("No agent reviews this card. It waits for you in Review.".into()))
        }
        Some(names) => (names.join(", "), None),
        None => {
            let list = wf.card_reviewers(None, team);
            let names = list.iter().map(|r| r.label()).collect::<Vec<_>>().join(", ");
            let names = if names.is_empty() { "No review".into() } else { names };
            ("Project default".into(), Some(names))
        }
    }
}

/// The text of a warning of the core about the reviewers of a card.
pub fn warning_text(warning: &ReviewerWarning) -> String {
    match warning {
        ReviewerWarning::AuthorReviews(name) => format!("{name} can review their own work."),
        ReviewerWarning::FewRuns { max_runs, needed } => {
            format!("The limit of {max_runs} runs is less than the {needed} that one round needs.")
        }
        ReviewerWarning::NoReturn => "If a reviewer asks for changes, the card waits for you in Review.".into(),
    }
}

/// The line of a draft of a plan for its reviewers. `None`: the card follows the project.
pub fn choice_line(wf: &Workflow, team: &[Member], choice: Option<&CardReviewers>) -> Option<String> {
    let names = wf.choice_names(choice, team)?;
    Some(format!("Reviewers {}", if names.is_empty() { "none".into() } else { names.join(", ") }))
}

/// The reviewers of a choice that do not exist anymore. `name_of` gives the name of an archived member.
pub fn missing_reviewers(
    wf: &Workflow,
    team: &[Member],
    choice: Option<&CardReviewers>,
    name_of: impl Fn(i64) -> Option<String>,
) -> Vec<String> {
    let Some(choice) = choice else { return Vec::new() };
    let project = wf.reviewers();
    let ids = choice.project.iter().flatten();
    let removed = ids.filter(|id| project.iter().all(|r| r.id != **id));
    let mut found: Vec<String> = removed.map(|_| "A reviewer of the project does not exist anymore.".into()).collect();
    found.dedup();
    for id in choice.members.iter().filter(|id| team.iter().all(|m| m.id != **id)) {
        let name = name_of(*id).unwrap_or_else(|| "A member".into());
        found.push(format!("{name} is archived and does not review this card."));
    }
    found
}

#[cfg(test)]
mod tests {
    use kartaro_core::{AgentChoice, Reviewer};

    use super::*;

    fn member(id: i64, name: &str) -> Member {
        Member {
            id,
            project: "api".into(),
            name: name.into(),
            use_for: String::new(),
            choice: AgentChoice::default(),
            reserve: AgentChoice::default(),
            guideline: String::new(),
            created_at: 0,
            updated_at: 0,
            archived_at: None,
        }
    }

    /// Two reviewers of the project; the second one is the member 7.
    fn workflow(on: bool) -> Workflow {
        let mut wf = Workflow::default();
        wf.review.enabled = on;
        wf.extra_reviewers = vec![Reviewer {
            id: 1,
            name: "Security".into(),
            choice: AgentChoice { member: Some(7), ..Default::default() },
            ..Default::default()
        }];
        wf
    }

    fn choice(project: Option<&[i64]>, members: &[i64]) -> CardReviewers {
        CardReviewers { project: project.map(<[i64]>::to_vec), members: members.to_vec() }
    }

    fn checked(rows: &[Row]) -> Vec<i64> {
        rows.iter().filter(|r| r.checked).map(|r| r.id).collect()
    }

    #[test]
    fn a_draft_tells_which_reviewers_do_not_exist_anymore() {
        let (wf, team) = (workflow(true), [member(3, "Ana")]);
        let old = choice(Some(&[5, 6]), &[3, 4]);
        let found = missing_reviewers(&wf, &team, Some(&old), |_| Some("Bia".into()));
        let gone = "A reviewer of the project does not exist anymore.";
        assert_eq!(found, [gone, "Bia is archived and does not review this card."]);
        assert_eq!(missing_reviewers(&wf, &team, None, |_| None), Vec::<String>::new());
        assert_eq!(choice_line(&wf, &team, Some(&choice(None, &[3]))).unwrap(), "Reviewers Reviewer, Security, Ana");
        assert_eq!(choice_line(&wf, &team, Some(&choice(Some(&[]), &[]))).unwrap(), "Reviewers none");
        assert_eq!(choice_line(&wf, &team, None), None);
    }

    #[test]
    fn a_card_with_no_choice_shows_the_step_of_the_project() {
        let team = [member(3, "Ana")];
        let (project, members) = rows(&workflow(true), &team, None);
        assert_eq!((checked(&project), checked(&members)), (vec![0, 1], vec![]));
        let (project, _) = rows(&workflow(false), &team, None);
        assert_eq!(checked(&project), Vec::<i64>::new());
        assert_eq!(
            summary(&workflow(true), &team, None),
            ("Project default".into(), Some("Reviewer, Security".into()))
        );
        assert_eq!(summary(&workflow(false), &team, None).1, Some("No review".into()));
    }

    #[test]
    fn all_the_reviewers_of_the_project_save_as_all() {
        let (wf, team) = (workflow(true), [member(3, "Ana")]);
        let one = toggle(&wf, &team, None, 0, false);
        assert_eq!(one, choice(Some(&[1]), &[]));
        assert_eq!(toggle(&wf, &team, Some(&one), 0, true), choice(None, &[]));
        // With the step off, a member is the only reviewer.
        assert_eq!(toggle(&workflow(false), &team, None, -3, true), choice(Some(&[]), &[3]));
    }

    #[test]
    fn nothing_checked_saves_as_nobody() {
        let (wf, team) = (workflow(true), []);
        let none = toggle(&wf, &team, Some(&choice(Some(&[1]), &[])), 1, false);
        assert_eq!(none, choice(Some(&[]), &[]));
        assert_eq!(summary(&wf, &team, Some(&none)).0, "No reviewer");
    }

    #[test]
    fn a_member_of_a_checked_reviewer_cannot_be_checked_again() {
        let (wf, team) = (workflow(true), [member(7, "Bia")]);
        let (_, members) = rows(&wf, &team, None);
        assert_eq!((members[0].checked, members[0].reviews_as.as_deref()), (false, Some("Security")));
        // The member goes out of the list when the reviewer of the project comes in.
        let own = choice(Some(&[0]), &[7]);
        assert_eq!(toggle(&wf, &team, Some(&own), 1, true), choice(None, &[]));
    }
}
