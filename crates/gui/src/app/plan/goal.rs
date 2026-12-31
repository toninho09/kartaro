//! "Plan with agent…": the dialog that asks for the goal and the agent.
//! Doc: docs/gui/agents/plan-draft.md

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Textarea, TextareaState};
use gpui_component::{ActiveTheme, Disableable, IconName, Sizable, h_flex, v_flex};
use kartaro_core::config::RunMode;
use kartaro_core::{AgentChoice, DraftReviewSettings, Workflow};
use kartaro_core::{DRAFT_ROUNDS_RANGE, journal};

use super::super::dialogs::{DialogSpec, PendingDiscard};
use super::super::reviewer_picker::{ReviewerPicker, ReviewersPicked, single};
use super::super::{AgentMenu, AgentPicker, KartaroApp, section_label};

const GOAL_W: f32 = 520.;

/// The state of the goal dialog.
pub(in crate::app) struct GoalForm {
    pub(super) project: String,
    pub(super) picker: Entity<AgentPicker>,
    pub(super) goal: Entity<TextareaState>,
    /// The review of the draft: on or off, the reviewer and the rounds. The project gives the first value.
    pub(super) review: bool,
    pub(super) review_choice: DraftReviewSettings,
    reviewer: Entity<ReviewerPicker>,
    workflow: Workflow,
}

impl KartaroApp {
    /// "Plan with agent…": asks for the goal and the agent.
    // The dialog is where the human chooses who does each card, before the approval.
    pub(in crate::app) fn open_plan_goal(&mut self, project: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.config.run_agents().is_empty() {
            return self.error("Connect an agent CLI, or show one in Settings > Agents", cx);
        }
        if !matches!(self.svc.repo_path(project), Ok(Some(_))) {
            return self.need_repo(project, window, cx);
        }
        if !self.prepare_dialog(PendingDiscard::PlanGoal(project.to_string()), window, cx) {
            return;
        }
        let spec = DialogSpec {
            width: GOAL_W,
            title: |app, _, _| {
                let project = app.goal_form.as_ref().map(|f| f.project.clone()).unwrap_or_default();
                div().child(format!("Plan with an agent: {project}")).into_any_element()
            },
            body: |app, _, cx| app.render_plan_goal(cx),
            footer: None,
        };
        self.open_dialog(spec, window, cx);
        let goal = cx.new(|cx| {
            TextareaState::new(window, cx).auto_grow(4, 12).placeholder("What do you want to build or change?")
        });
        goal.update(cx, |s, cx| s.focus(window, cx));
        let picker = AgentPicker::with_team(AgentMenu::Agents, window, cx);
        let choice = AgentChoice::of(self.config.default_agent());
        picker.update(cx, |p, cx| p.sync(&choice, Some(RunMode::Kartaro), Some(project), cx));
        let Some(workflow) = journal::found("read.workflow", self.svc.workflow(project)) else { return };
        let reviewer = ReviewerPicker::new(cx, "draft-reviewer-goal");
        cx.subscribe(&reviewer, |this, _, ReviewersPicked(choice), cx| {
            if let Some(form) = &mut this.goal_form {
                let old = &form.review_choice.reviewer;
                form.review_choice.reviewer = match choice.clone() {
                    Some(new) => single(Some(old), new),
                    None => form.workflow.draft_reviewer.clone(),
                };
                cx.notify();
            }
        })
        .detach();
        let review_choice =
            DraftReviewSettings { reviewer: workflow.draft_reviewer.clone(), rounds: workflow.draft_review_rounds };
        self.goal_form = Some(GoalForm {
            project: project.to_string(),
            picker,
            goal,
            review: workflow.draft_review,
            review_choice,
            reviewer,
            workflow,
        });
        cx.notify();
    }

    fn render_plan_goal(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.discard.is_some() {
            return self.render_discard(cx);
        }
        let Some(form) = &self.goal_form else { return div().into_any_element() };
        let muted = cx.theme().muted_foreground;
        let note = "The agent opens in Kartaro, reads the repository of the project and can ask you questions. \
                    It sends a draft. No card is created before you approve the draft.";
        v_flex()
            .gap_4()
            .py_1()
            .child(v_flex().gap_1p5().child(section_label("Goal", cx)).child(Textarea::new(&form.goal)))
            .child(v_flex().gap_1p5().child(section_label("Agent", cx)).child(form.picker.clone()))
            .child(self.render_goal_review(form, cx))
            .child(div().text_xs().text_color(muted).child(note))
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("plan-cancel")
                            .label("Cancel")
                            .outline()
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.try_close_dialog(window, cx))),
                    )
                    .child(
                        Button::new("plan-start")
                            .label("Start the plan")
                            .icon(IconName::Bot)
                            .primary()
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.start_plan(window, cx))),
                    ),
            )
            .into_any_element()
    }

    fn render_goal_review(&self, form: &GoalForm, cx: &mut Context<Self>) -> AnyElement {
        let on = Checkbox::new("plan-review").label("Review the draft with an agent").checked(form.review).on_click(
            cx.listener(|this, on: &bool, _, cx| {
                if let Some(form) = &mut this.goal_form {
                    form.review = *on;
                    cx.notify();
                }
            }),
        );
        let mut block = v_flex().gap_1p5().child(on);
        if form.review {
            form.reviewer.update(cx, |p, _| p.sync(&form.project, &form.workflow, Some(&form.review_choice.reviewer)));
            let rounds = form.review_choice.rounds;
            let step = |id: &'static str, icon: IconName, by: i64, cx: &mut Context<Self>| {
                Button::new(id)
                    .icon(icon)
                    .outline()
                    .xsmall()
                    .disabled(!DRAFT_ROUNDS_RANGE.contains(&(rounds + by)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(form) = &mut this.goal_form {
                            form.review_choice.rounds += by;
                            cx.notify();
                        }
                    }))
            };
            let (less, more) =
                (step("rounds-less", IconName::Minus, -1, cx), step("rounds-more", IconName::Plus, 1, cx));
            let text = if rounds == 1 { "1 round".to_string() } else { format!("{rounds} rounds") };
            block = block
                .child(form.reviewer.clone())
                .child(h_flex().gap_2().child(less).child(div().text_sm().child(text)).child(more));
        }
        block.into_any_element()
    }

    /// Puts the focus back in the goal field.
    pub(in crate::app) fn focus_plan_goal(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = &self.goal_form {
            form.goal.update(cx, |s, cx| s.focus(window, cx));
        }
    }

    /// `true` when the goal dialog has text.
    pub(in crate::app) fn plan_has_changes(&self, cx: &gpui::App) -> bool {
        self.goal_form.as_ref().is_some_and(|f| !f.goal.read(cx).value().trim().is_empty())
    }
}
