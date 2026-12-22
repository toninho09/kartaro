//! The plan of an agent (P-35, P-36, G-113): the start of the agent and the items in "Waiting for me".
//! `goal` is the dialog of the goal. `page` is the page of a draft, with `stages` and `panel`.
//! `list` is the tab "Plans" of a project, and `progress` the page of a plan with cards (P-38).

mod goal;
mod list;
mod page;
mod panel;
mod progress;
mod stages;

use std::collections::HashMap;

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, Icon, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::config::RunMode;
use kartaro_core::prompts::PromptKind;
use kartaro_core::{Actor, Plan, PlanState, connect, db, plan, run};

use super::KartaroApp;
use crate::notify;
use crate::theme;
use crate::theme::px;

pub(super) use goal::GoalForm;
pub(super) use list::PlansView;
pub(super) use page::{PlanPage, PlanTab};

impl KartaroApp {
    fn start_plan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.goal_form else { return };
        let (project, agent, goal) = (form.project.clone(), form.agent.clone(), form.goal.read(cx).value().to_string());
        match self.try_write(cx, |svc| svc.start_plan(&Actor::Human, &project, &goal, &agent)) {
            Ok(plan) => {
                self.goal_form = None;
                window.close_dialog(cx);
                self.run_plan(&plan, PromptKind::Plan, window, cx);
            }
            Err(e) => self.error(e.to_string(), cx),
        }
    }

    /// Opens the agent of the plan in a terminal, on the page of the plan. `prompt` is `Plan` or `PlanChanges`.
    fn run_plan(&mut self, plan: &Plan, prompt: PromptKind, window: &mut Window, cx: &mut Context<Self>) {
        let started = self.start_plan_agent(plan, prompt, cx);
        match started {
            Ok(Some(id)) => self.show_terminal(id, window, cx),
            // `start_terminal` shows its error.
            Ok(None) => self.end_plan(plan.id, "cannot start the terminal", cx),
            Err(e) => {
                self.end_plan(plan.id, &e, cx);
                self.error(e, cx);
            }
        }
    }

    fn start_plan_agent(
        &mut self,
        plan: &Plan,
        prompt: PromptKind,
        cx: &mut Context<Self>,
    ) -> Result<Option<u64>, String> {
        let repo = self.svc.repo_path(&plan.project).map_err(|e| e.to_string())?;
        let repo = repo.ok_or("The repository folder does not exist.")?;
        let request = run::RunRequest {
            reference: &format!("{}-plan-{}", plan.project, plan.id),
            bin: &plan.agent,
            mode: RunMode::Kartaro,
            template: &self.config.command_for(&plan.agent, RunMode::Kartaro),
            prompt: &plan::prompt(self.config.prompt(prompt), plan),
            repo: &repo,
            runs: &db::home_dir().join("runs"),
            exe: &connect::kartaro_exe().unwrap_or_else(|_| "kartaro".into()),
            terminal: self.config.gui.terminal_app,
        };
        let started = run::start(&request).map_err(|e| e.to_string())?;
        let program = ("/bin/sh".to_string(), vec![started.script.to_string_lossy().to_string()]);
        let title = format!("{} plan {}", plan.agent, plan.project);
        let id = self.start_terminal(title, &repo, Some(program), Some((plan.project.clone(), None)), cx);
        if let Some(session) = self.terminals.iter().find(|t| Some(t.read(cx).id) == id) {
            session.update(cx, |s, _| s.plan = Some(plan.id));
        }
        Ok(id)
    }

    /// Starts the agent of a plan that failed again.
    pub(super) fn retry_plan(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        match self.try_write(cx, |svc| svc.retry_plan(&Actor::Human, id)) {
            Ok(plan) => self.run_plan(&plan, PromptKind::Plan, window, cx),
            Err(e) => self.error(e.to_string(), cx),
        }
    }

    fn end_plan(&mut self, id: i64, reason: &str, cx: &mut Context<Self>) {
        self.write(cx, |svc| svc.fail_plan(id, reason));
    }

    /// Marks the plans whose terminal ended. At the start of the app no terminal exists, so the
    /// plans of the last run fail.
    pub(in crate::app) fn fail_stopped_plans(&mut self, cx: &mut Context<Self>) {
        let running: Vec<i64> =
            self.terminals.iter().map(|t| t.read(cx)).filter(|t| t.running()).filter_map(|t| t.plan).collect();
        let stopped: Vec<i64> = self
            .plans
            .iter()
            .filter(|p| p.state == PlanState::Planning && !running.contains(&p.id))
            .map(|p| p.id)
            .collect();
        for id in stopped {
            self.end_plan(id, "the terminal closed before the agent sent a plan", cx);
        }
    }

    /// Reads the open plans. A new draft sends a notification.
    pub(in crate::app) fn reload_plans(&mut self) {
        let Ok(plans) = self.svc.open_plans() else { return };
        let revisions: HashMap<i64, i64> = plans.iter().map(|p| (p.id, p.revision)).collect();
        if let Some(old) = self.plan_revisions.replace(revisions)
            && self.config.gui.notifications
        {
            for p in plans.iter().filter(|p| p.revision > old.get(&p.id).copied().unwrap_or(0)) {
                notify::send(
                    format!("The plan for {} is ready", p.project),
                    format!("{} cards to review", p.items.len()),
                );
            }
        }
        self.plans = plans;
        self.project_plans = match self.scope {
            Some(super::Scope::Project(id)) => self.svc.project_plans(id).unwrap_or_default(),
            _ => Vec::new(),
        };
    }

    /// The number of plans that wait for the user.
    pub(in crate::app) fn waiting_plans(&self) -> usize {
        self.plans.iter().filter(|p| p.state != PlanState::Planning).count()
    }

    /// The plans in "Waiting for me": the drafts and the plans that failed.
    pub(in crate::app) fn render_plan_items(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let theme = cx.theme();
        let (muted, border, card) = (theme.muted_foreground, theme.border, theme.background);
        let danger = theme.danger;
        let plans = self.plans.iter().filter(|p| p.state != PlanState::Planning);
        plans
            .map(|p| {
                let id = p.id;
                let ready = p.state == PlanState::Ready;
                let (icon, color, text) = if ready {
                    (
                        Lucide::ListOrdered,
                        theme::question_color(),
                        match &p.asked {
                            Some(_) => "You asked the agent for changes.".to_string(),
                            None => format!("A draft of {} waits for you.", cards(p.items.len())),
                        },
                    )
                } else {
                    (Lucide::ListOrdered, danger, format!("The plan failed: {}", p.reason))
                };
                let goal = p.goal.lines().next().unwrap_or_default().to_string();
                let main = if ready {
                    Button::new(("plan-open", id as u64))
                        .label("Open")
                        .primary()
                        .on_click(cx.listener(move |this, _, window, cx| this.open_plan(id, PlanTab::Card, window, cx)))
                } else {
                    Button::new(("plan-retry", id as u64))
                        .label("Try again")
                        .on_click(cx.listener(move |this, _, window, cx| this.retry_plan(id, window, cx)))
                };
                h_flex()
                    .id(("plan", id as u64))
                    .flex_none()
                    .w_full()
                    .gap_3()
                    .px_4()
                    .py_3()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(border)
                    .bg(card)
                    .child(Icon::new(icon).small().text_color(color))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate()
                                    .child(format!("Plan for {}: {goal}", p.project)),
                            )
                            .child(div().text_xs().text_color(muted).child(text)),
                    )
                    .when(!ready, |d| {
                        d.child(Button::new(("plan-discard", id as u64)).label("Discard").ghost().small().on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.write(cx, |svc| svc.discard_plan(&Actor::Human, id));
                            }),
                        ))
                    })
                    .child(main.small())
                    .into_any_element()
            })
            .collect()
    }
}

fn cards(n: usize) -> String {
    if n == 1 { "1 card".into() } else { format!("{n} cards") }
}
