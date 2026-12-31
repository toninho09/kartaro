//! The reviewers of one card: a button with a menu of check boxes, first the reviewers of the
//! project, then the members of the team. Each change sends `ReviewersPicked`. The core decides which
//! reviewers a choice gives (`Workflow::card_reviewers`).
//! Doc: docs/gui/task-dialog/fields.md

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, EventEmitter, WeakEntity, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::popover::Popover;
use gpui_component::{ActiveTheme, Disableable, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::{CardReviewers, Member, ReviewerWarning, Workflow};

use super::KartaroApp;
use crate::theme::px;

/// The human chose the reviewers of a card. `None`: the card follows the project.
pub(super) struct ReviewersPicked(pub Option<CardReviewers>);

/// The review of a plan draft has one reviewer: a new check box replaces the old one.
pub(super) fn single(old: Option<&CardReviewers>, mut new: CardReviewers) -> CardReviewers {
    let count = new.project.as_ref().map_or(0, Vec::len) + new.members.len();
    if let Some(old) = old.filter(|_| count > 1) {
        if let Some(ids) = &mut new.project {
            ids.retain(|id| !old.project.as_ref().is_some_and(|o| o.contains(id)));
        }
        new.members.retain(|id| !old.members.contains(id));
    }
    new
}

pub(super) struct ReviewerPicker {
    app: WeakEntity<KartaroApp>,
    prefix: &'static str,
    project: String,
    workflow: Workflow,
    choice: Option<CardReviewers>,
    open: bool,
}

impl EventEmitter<ReviewersPicked> for ReviewerPicker {}

/// One check box of the menu. A member has the negative ID of the member, as in `Workflow::card_reviewers`.
#[derive(Debug, PartialEq, Eq)]
struct Row {
    id: i64,
    label: String,
    checked: bool,
    /// The name of the checked reviewer of the project that this member already is.
    reviews_as: Option<String>,
}

/// The rows of the reviewers of the project and the rows of the members.
fn rows(wf: &Workflow, team: &[Member], choice: Option<&CardReviewers>) -> (Vec<Row>, Vec<Row>) {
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
fn toggle(wf: &Workflow, team: &[Member], choice: Option<&CardReviewers>, id: i64, on: bool) -> CardReviewers {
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
pub(super) fn summary(wf: &Workflow, team: &[Member], choice: Option<&CardReviewers>) -> (String, Option<String>) {
    match wf.choice_names(choice, team) {
        Some(names) if names.is_empty() => {
            ("No reviewer".into(), Some("No agent reviews this card. It waits for you in Review.".into()))
        }
        Some(names) => (names.join(", "), None),
        None => {
            let list = wf.card_reviewers(None, team);
            let names = list.iter().map(|r| r.label()).collect::<Vec<_>>().join(", ");
            let names = if names.is_empty() { "No review".into() } else { format!("Uses: {names}") };
            ("Project default".into(), Some(names))
        }
    }
}

/// The text of a warning of the core about the reviewers of a card.
pub(super) fn warning_text(warning: &ReviewerWarning) -> String {
    match warning {
        ReviewerWarning::AuthorReviews(name) => format!("{name} can review their own work."),
        ReviewerWarning::FewRuns { max_runs, needed } => {
            format!("The limit of {max_runs} runs is less than the {needed} that one round needs.")
        }
        ReviewerWarning::NoReturn => "If a reviewer asks for changes, the card waits for you in Review.".into(),
    }
}

/// The line of a draft of a plan for its reviewers. `None`: the card follows the project.
pub(super) fn choice_line(wf: &Workflow, team: &[Member], choice: Option<&CardReviewers>) -> Option<String> {
    let names = wf.choice_names(choice, team)?;
    Some(format!("Reviewers {}", if names.is_empty() { "none".into() } else { names.join(", ") }))
}

/// The reviewers of a choice that do not exist anymore. `name_of` gives the name of an archived member.
pub(super) fn missing_reviewers(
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

impl ReviewerPicker {
    pub(super) fn new(cx: &mut Context<KartaroApp>, prefix: &'static str) -> Entity<Self> {
        let app = cx.weak_entity();
        cx.new(|_| Self {
            app,
            prefix,
            project: String::new(),
            workflow: Workflow::default(),
            choice: None,
            open: false,
        })
    }

    fn id(&self, slot: u64) -> (&'static str, u64) {
        (self.prefix, slot)
    }

    /// Shows the choice of a card of the project. The caller reads the workflow: a render runs no SQL.
    pub(super) fn sync(&mut self, project: &str, workflow: &Workflow, choice: Option<&CardReviewers>) {
        // The menu of one card does not stay open on a different project.
        if self.project != project {
            self.open = false;
            self.project = project.to_string();
        }
        self.workflow = workflow.clone();
        self.choice = choice.cloned();
    }

    fn team(&self, cx: &gpui::App) -> Vec<Member> {
        let Some(app) = self.app.upgrade() else { return Vec::new() };
        app.read(cx).team_of(&self.project).into_iter().cloned().collect()
    }

    fn choose(&mut self, choice: Option<CardReviewers>, cx: &mut Context<Self>) {
        self.choice = choice.clone();
        cx.emit(ReviewersPicked(choice));
        cx.notify();
    }

    fn render_row(&self, row: Row, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let id = row.id;
        let label = match &row.reviews_as {
            Some(reviewer) => format!("{} · reviews as {reviewer}", row.label),
            None => row.label,
        };
        div().px_2().py_1().child(
            Checkbox::new(self.id((id as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) & (u64::MAX >> 1)))
                .label(label)
                .checked(row.checked)
                .disabled(row.reviews_as.is_some())
                .on_click(cx.listener(move |this, on: &bool, _, cx| {
                    let team = this.team(cx);
                    let next = toggle(&this.workflow, &team, this.choice.as_ref(), id, *on);
                    this.choose(Some(next), cx);
                })),
        )
    }

    fn render_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let team = self.team(cx);
        let (project, members) = rows(&self.workflow, &team, self.choice.as_ref());
        let muted = cx.theme().muted_foreground;
        let title = |text: &'static str| div().px_2().pt_2().text_xs().text_color(muted).child(text);
        let follows = self.workflow.choice_names(self.choice.as_ref(), &team).is_none();
        let default = Button::new(self.id(u64::MAX))
            .ghost()
            .small()
            .w_full()
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(div().flex_1().child("Project default"))
                    .when(follows, |d| d.child(Icon::new(IconName::Check).xsmall())),
            )
            .on_click(cx.listener(|this, _, _, cx| this.choose(None, cx)));
        let mut list = v_flex().id(self.id(u64::MAX - 1)).max_h(px(320.)).overflow_y_scroll().child(title("Project"));
        for row in project {
            list = list.child(self.render_row(row, cx));
        }
        if !members.is_empty() {
            list = list.child(title("Team"));
            for row in members {
                list = list.child(self.render_row(row, cx));
            }
        }
        v_flex().w(px(280.)).gap_1().child(default).child(list).into_any_element()
    }
}

impl Render for ReviewerPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (label, note) = summary(&self.workflow, &self.team(cx), self.choice.as_ref());
        let trigger = Button::new(self.id(u64::MAX - 2)).outline().small().child(
            h_flex()
                .gap_1p5()
                .min_w_0()
                .child(Icon::new(Lucide::Users).xsmall())
                .child(div().max_w(px(230.)).truncate().child(label))
                .child(Icon::new(IconName::ChevronDown).xsmall()),
        );
        let (weak, menu) = (cx.weak_entity(), cx.weak_entity());
        let button = Popover::new(self.id(u64::MAX - 3))
            .p_1()
            .open(self.open)
            .on_open_change(move |open, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.open = *open;
                    cx.notify();
                });
            })
            .trigger(trigger)
            .content(move |_, _, cx| {
                menu.update(cx, |this, cx| this.render_menu(cx)).unwrap_or_else(|_| div().into_any_element())
            });
        let muted = cx.theme().muted_foreground;
        v_flex()
            .w_full()
            .gap_1()
            .child(h_flex().child(button))
            .children(note.map(|text| div().text_xs().text_color(muted).child(text)))
    }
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
            created_by: String::new(),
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
            ("Project default".into(), Some("Uses: Reviewer, Security".into()))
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
