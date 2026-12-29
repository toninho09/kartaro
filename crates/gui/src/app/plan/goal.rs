//! "Plan with agent…": the dialog that asks for the goal and the agent.
//! Doc: docs/gui/agents/plan-draft.md

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Textarea, TextareaState};
use gpui_component::{ActiveTheme, IconName, Sizable, h_flex, v_flex};
use kartaro_core::AgentChoice;
use kartaro_core::config::RunMode;

use super::super::dialogs::{DialogSpec, PendingDiscard};
use super::super::{AgentMenu, AgentPicker, KartaroApp, section_label};

const GOAL_W: f32 = 520.;

/// The state of the goal dialog.
pub(in crate::app) struct GoalForm {
    pub(super) project: String,
    pub(super) picker: Entity<AgentPicker>,
    pub(super) goal: Entity<TextareaState>,
}

impl KartaroApp {
    /// "Plan with agent…": asks for the goal and the agent.
    // decisions (P-139)
    pub(in crate::app) fn open_plan_goal(&mut self, project: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.config.run_agents().is_empty() {
            return self.error("Connect an agent CLI, or show one in Settings > Agents", cx);
        }
        if !matches!(self.svc.repo_path(project), Ok(Some(_))) {
            return self.error("Link the repository folder first", cx);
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
        self.goal_form = Some(GoalForm { project: project.to_string(), picker, goal });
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
