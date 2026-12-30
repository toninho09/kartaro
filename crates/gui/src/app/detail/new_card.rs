//! The "New card" dialog.
//! Doc: docs/gui/task-dialog/other.md

use kartaro_core::PlanItem;

use super::super::NewCardForm;
use super::super::reviewer_picker::missing_reviewers;
use super::super::widgets::list_value;
use super::*;

impl KartaroApp {
    pub(in crate::app) fn render_new_card(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if self.discard.is_some() {
            return self.render_discard(cx);
        }
        let Some(n) = &self.new_card else { return div().into_any_element() };
        let status = status_menu(
            n.status,
            |this, s, cx| {
                if let Some(n) = &mut this.new_card {
                    n.status = s;
                }
                cx.notify();
            },
            cx,
        );
        let priority = priority_menu(
            n.priority,
            |this, p, cx| {
                if let Some(n) = &mut this.new_card {
                    n.priority = p;
                }
                cx.notify();
            },
            cx,
        );
        let human = Switch::new("new-human").checked(n.human).small().on_click(cx.listener(|this, v: &bool, _, cx| {
            if let Some(n) = &mut this.new_card {
                n.human = *v;
            }
            cx.notify();
        }));
        let error = n.error.clone();
        let reviewers = self.new_card_reviewers(n, cx);
        let properties = v_flex()
            .gap_1()
            .child(property(Lucide::CircleDashed, "Status", status, cx))
            .child(property(Lucide::Flag, "Priority", priority, cx))
            .children(reviewers.map(|field| property(Lucide::Users, "Reviewers", field, cx)))
            .child(property(Lucide::User, "Human only", human.into_any_element(), cx))
            .child(property(Lucide::Tag, "Tags", Input::new(&self.tags_input).small().into_any_element(), cx))
            .child(property(Lucide::Link, "Waits on", self.waits_field(None, cx), cx));
        v_flex()
            .gap_4()
            .pb_2()
            .child(self.task_text(cx))
            .child(v_flex().gap_2().child(section_label("Properties", cx)).child(properties))
            .children(
                error.map(|e| div().text_sm().text_color(crate::theme::text_color(cx.theme().danger, cx)).child(e)),
            )
            .into_any_element()
    }

    /// The reviewers of the new card and their warnings. `None`: the workflow is not there.
    // A new card starts with its correct reviewers.
    fn new_card_reviewers(&self, n: &NewCardForm, cx: &mut Context<Self>) -> Option<AnyElement> {
        let wf = n.workflow.as_ref()?;
        let choice = n.reviewers.as_ref();
        self.new_reviewer_picker.update(cx, |p, _| p.sync(&n.project, wf, choice));
        let team: Vec<_> = self.team_of(&n.project).into_iter().cloned().collect();
        // The card does not exist yet, so the core reads it as a card of a draft.
        let item = PlanItem {
            tags: list_value(&self.tags_input, cx),
            priority: n.priority,
            reviewers: n.reviewers.clone(),
            ..Default::default()
        };
        let name_of = |id| self.member_of(id).map(|m| m.name.clone());
        let missing = missing_reviewers(wf, &team, choice, name_of);
        let warnings = wf.draft_reviewers(&item, &team).warnings;
        let warnings = missing.into_iter().chain(warnings.iter().map(warning_text)).map(warning_line);
        Some(
            v_flex()
                .w_full()
                .py_1()
                .gap_1()
                .child(self.new_reviewer_picker.clone())
                .children(warnings)
                .into_any_element(),
        )
    }

    pub(in crate::app) fn render_new_card_footer(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if self.discard.is_some() {
            return div().into_any_element();
        }
        h_flex()
            .w_full()
            .gap_2()
            .justify_end()
            .child(
                Button::new("card-cancel")
                    .label("Cancel")
                    .ghost()
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| this.try_close_dialog(window, cx))),
            )
            .child(
                Button::new("card-create")
                    .icon(IconName::Plus)
                    .label("Create card")
                    .primary()
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| this.create_card(window, cx))),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use kartaro_core::{CardReviewers, Status};

    use super::NewCardForm;

    #[test]
    fn a_different_project_drops_the_chosen_reviewers() {
        let mut n = NewCardForm {
            status: Status::Todo,
            priority: None,
            human: false,
            parent: None,
            error: None,
            project: "api".into(),
            reviewers: Some(CardReviewers { project: None, members: vec![1] }),
            workflow: None,
        };
        n.set_project("api");
        assert!(n.reviewers.is_some());
        n.set_project("web");
        assert_eq!((n.project.as_str(), n.reviewers.clone()), ("web", None));
        // The first project does not get the old choice again.
        n.set_project("api");
        assert_eq!(n.reviewers, None);
    }
}
