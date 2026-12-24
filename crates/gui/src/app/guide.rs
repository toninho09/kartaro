//! "Getting started" (G-155): the page that takes a new user to the first plan. The steps come from
//! the data: the state of the agent CLIs, the linked folder of the project and its plans.

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex};
use kartaro_core::journal::OrLog;
use kartaro_core::{PlanState, Status};

use super::board::card::{hero_icon, step_badge};
use super::palette::Cmd;
use super::plan::PlanTab;
use super::{KartaroApp, Scope};
use crate::theme;
use crate::theme::px;

/// The number of steps of the guide.
pub(super) const STEPS: usize = 3;

/// The first plan of the project of the guide.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum FirstPlan {
    #[default]
    None,
    /// The newest plan that is not approved, with its state.
    Open(i64, PlanState),
    /// A plan has cards.
    Created,
}

impl FirstPlan {
    /// `plans`: the plans of the project, newest first (`Service::project_plans`).
    fn of(plans: impl IntoIterator<Item = (i64, PlanState)>) -> Self {
        let mut first = FirstPlan::None;
        for (id, state) in plans {
            if state == PlanState::Approved {
                return FirstPlan::Created;
            }
            if first == FirstPlan::None && state != PlanState::Discarded {
                first = FirstPlan::Open(id, state);
            }
        }
        first
    }
}

/// What the guide knows about its project. A reload reads it.
#[derive(Default)]
pub(super) struct GuideState {
    /// The project of the guide. `None`: the newest project.
    pub project_id: Option<i64>,
    /// The key and the name of the project.
    project: Option<(String, String)>,
    /// The project has a folder that exists.
    linked: bool,
    plan: FirstPlan,
}

/// The steps that are done, in order.
fn steps(agent: bool, linked: bool, plan: FirstPlan) -> [bool; STEPS] {
    [agent, linked, plan == FirstPlan::Created]
}

/// `true` when the guide opens by itself: the user made no choice and has no project.
pub(super) fn opens_by_itself(saved: Option<bool>, projects: usize) -> bool {
    saved.is_none() && projects == 0
}

impl KartaroApp {
    /// The guide is in the sidebar until "Skip" or "Finish".
    pub(super) fn guide_active(&self) -> bool {
        self.config.gui.guide_open == Some(true)
    }

    /// Shows the guide. A guide that was closed starts with the project of the board.
    pub(super) fn open_guide(&mut self, cx: &mut Context<Self>) {
        if !self.guide_active() {
            self.guide.project_id = self.project().map(|p| p.id);
            self.config.gui.guide_open = Some(true);
            self.save_config(cx);
        }
        self.hide_terminal(cx);
        self.scope = Some(Scope::Guide);
        self.refresh_agents(cx);
        self.reload(cx);
        cx.notify();
    }

    /// "Skip" and "Finish": the board of the project of the guide takes the place of the guide.
    fn close_guide(&mut self, cx: &mut Context<Self>) {
        self.config.gui.guide_open = Some(false);
        self.save_config(cx);
        // With no project, the reload selects the view.
        self.scope = self.guide.project_id.map(Scope::Project);
        self.reload(cx);
        cx.notify();
    }

    /// Reads the project of the guide, its folder and its plans.
    pub(super) fn reload_guide(&mut self) {
        if !self.guide_active() && self.scope != Some(Scope::Guide) {
            return;
        }
        let saved = self.projects.iter().find(|p| Some(p.id) == self.guide.project_id);
        let project = saved.or_else(|| self.projects.iter().max_by_key(|p| p.id));
        self.guide = match project {
            Some(p) => GuideState {
                project_id: Some(p.id),
                project: Some((p.key.clone(), p.name.clone())),
                linked: self.svc.repo_path(&p.key).or_log("read.repo_path").flatten().is_some(),
                plan: FirstPlan::of(
                    self.svc
                        .project_plans(p.id)
                        .or_log("read.project_plans")
                        .unwrap_or_default()
                        .iter()
                        .map(|p| (p.plan.id, p.plan.state)),
                ),
            },
            None => GuideState::default(),
        };
    }

    fn guide_steps(&self) -> [bool; STEPS] {
        steps(self.agents.iter().any(|a| a.connected()), self.guide.linked, self.guide.plan)
    }

    /// The number of steps that are done.
    pub(super) fn guide_done(&self) -> usize {
        self.guide_steps().into_iter().filter(|done| *done).count()
    }

    pub(super) fn render_guide(&self, cx: &mut Context<Self>) -> AnyElement {
        let done = self.guide_steps();
        let current = done.iter().position(|done| !done);
        let muted = cx.theme().muted_foreground;
        let (title, text) = match current {
            Some(_) => ("Getting started", "One board for you and your agents. Three steps to your first plan."),
            None => ("You are ready", "Your first plan has its cards. This is how the work continues."),
        };
        let agent = self.render_guide_agent(done[0], cx);
        let project = self.render_guide_project(cx);
        let plan = self.render_guide_plan(done[0] && done[1], cx);
        let steps = v_flex()
            .gap_4()
            .child(guide_step(1, "Connect an agent", done[0], current == Some(0), agent, cx))
            .child(guide_step(2, "Create a project", done[1], current == Some(1), project, cx))
            .child(guide_step(3, "Make the first plan", done[2], current == Some(2), plan, cx));
        let next = current.is_none().then(|| self.render_guide_next(cx));
        let close = Button::new("guide-close").small().on_click(cx.listener(|this, _, _, cx| this.close_guide(cx)));
        let close = match current {
            Some(_) => close.label("Skip the guide").ghost(),
            None => close.label("Finish").primary(),
        };
        let theme = cx.theme();
        let content = v_flex()
            .w_full()
            .min_h_full()
            .flex_none()
            .py_6()
            .items_center()
            .justify_center()
            .gap_3()
            .child(hero_icon(Icon::new(gpui_kit_assets::IconName::Rocket)))
            .child(div().mt_2().text_lg().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(div().text_sm().text_color(muted).child(text))
            .child(
                v_flex()
                    .w(px(520.))
                    .max_w_full()
                    .gap_4()
                    .mt_4()
                    .p_5()
                    .rounded(theme.radius_lg)
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.popover)
                    .shadow(theme::card_shadow(cx))
                    .child(steps)
                    .children(next),
            )
            .child(close);
        // The list of the agents can be higher than a small window.
        v_flex().id("guide").size_full().overflow_y_scroll().child(content).into_any_element()
    }

    /// The installed CLIs with "Connect", and the default agent when there is a choice.
    fn render_guide_agent(&self, done: bool, cx: &mut Context<Self>) -> AnyElement {
        // A step that is done is short, so that the next step is on the screen.
        let rows = if done { Vec::new() } else { self.connect_rows(true, cx) };
        let names: Vec<&str> = self.agents.iter().filter(|a| a.connected()).map(|a| a.name()).collect();
        let text = if done {
            format!("Connected: {}.", names.join(", "))
        } else if self.agents.is_empty() {
            "Looking for the agent CLIs…".to_string()
        } else if rows.is_empty() {
            "No agent CLI is on the PATH. Install one, for example Claude Code or Codex, and sign in to it. Then \
             select \"Check again\"."
                .to_string()
        } else {
            "Kartaro found these agent CLIs. \"Connect\" gives them the tools of the board. Start each CLI one time \
             in a terminal to sign in."
                .to_string()
        };
        let installed = self.config.run_agents();
        let default = (installed.len() > 1 && (done || !rows.is_empty())).then(|| {
            v_flex()
                .gap_1()
                .py_2()
                .child(guide_text("Default agent: it makes your plans when you select no other agent.", cx))
                .child(self.default_agent_buttons(installed, cx))
        });
        v_flex()
            .gap_1()
            .child(guide_text(text, cx))
            .children(rows)
            .children(default)
            .child(
                h_flex()
                    .gap_2()
                    .when(!done, |d| {
                        d.child(
                            Button::new("guide-check-agents")
                                .label("Check again")
                                .outline()
                                .small()
                                .on_click(cx.listener(|this, _, _, cx| this.refresh_agents(cx))),
                        )
                    })
                    .child(
                        Button::new("guide-all-agents")
                            .icon(IconName::Bot)
                            .label("All agents…")
                            .ghost()
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.open_settings_agents(window, cx))),
                    ),
            )
            .into_any_element()
    }

    fn render_guide_project(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some((key, name)) = self.guide.project.clone() else {
            return v_flex()
                .gap_2()
                .child(guide_text(
                    "Select the folder of your code. The project gets its name, and the agents that start there \
                     find the board.",
                    cx,
                ))
                .child(guide_text(
                    "You also select how the agents work. Off: you start each agent. Assisted: the agents write and \
                     review, and you approve. Automatic: the agents also approve and merge.",
                    cx,
                ))
                .child(self.project_buttons(cx))
                .into_any_element();
        };
        if self.guide.linked {
            return guide_text(format!("{name} is linked to its folder."), cx).into_any_element();
        }
        v_flex()
            .gap_2()
            .child(guide_text(
                format!("{name} has no repository folder. An agent needs the folder to make a plan: link it in the settings of the project."),
                cx,
            ))
            .child(
                h_flex().child(
                    Button::new("guide-link-folder")
                        .icon(IconName::FolderOpen)
                        .label("Open the project settings…")
                        .primary()
                        .small()
                        .on_click(cx.listener(move |this, _, window, cx| this.open_project_settings(&key, window, cx))),
                ),
            )
            .into_any_element()
    }

    fn render_guide_plan(&self, ready: bool, cx: &mut Context<Self>) -> AnyElement {
        let (text, label, id) = match self.guide.plan {
            FirstPlan::Created => return guide_text("The cards of the plan are on the board.", cx).into_any_element(),
            FirstPlan::Open(id, PlanState::Planning) => (
                "The agent reads your code and makes the plan. It can ask you questions in its terminal.",
                "Show the agent",
                Some((id, PlanTab::Agent)),
            ),
            FirstPlan::Open(id, PlanState::Failed) => {
                ("The agent stopped before it sent a plan.", "Open the plan", Some((id, PlanTab::Agent)))
            }
            FirstPlan::Open(id, _) => (
                "The draft is ready. Read the cards, then create them. No agent works on them before that.",
                "Review the draft",
                Some((id, PlanTab::Card)),
            ),
            FirstPlan::None if !ready => {
                return guide_text("First connect an agent and link the folder of a project.", cx).into_any_element();
            }
            FirstPlan::None => (
                "Write what you want to build or change. The agent reads the code and sends a draft with the cards. \
                 You approve the draft.",
                "Plan with agent…",
                None,
            ),
        };
        let key = self.guide.project.as_ref().map(|(key, _)| key.clone()).unwrap_or_default();
        let button = Button::new("guide-plan").label(label).primary().small().on_click(cx.listener(
            move |this, _, window, cx| match id {
                Some((id, tab)) => this.open_plan(id, tab, window, cx),
                None => this.open_plan_goal(&key, window, cx),
            },
        ));
        v_flex().gap_2().child(guide_text(text, cx)).child(h_flex().child(button)).into_any_element()
    }

    /// Where the user finds the work after the first plan.
    fn render_guide_next(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut rows = Vec::new();
        if let Some(id) = self.guide.project_id {
            rows.push(("Board", "The cards and their status.", Cmd::Project(id)));
        }
        rows.push(("Waiting for me", "The questions of the agents and the drafts of the plans.", Cmd::Inbox));
        rows.push(("To review", "The cards that wait for your approval.", Cmd::Review));
        let border = cx.theme().border;
        v_flex()
            .gap_1()
            .pt_4()
            .border_t_1()
            .border_color(border)
            .children(rows.into_iter().enumerate().map(|(i, (label, text, cmd))| {
                h_flex()
                    .gap_3()
                    .child(
                        div().w(px(130.)).flex_none().child(
                            Button::new(("guide-next", i)).label(label).outline().small().on_click(
                                cx.listener(move |this, _, window, cx| this.run_cmd(cmd.clone(), window, cx)),
                            ),
                        ),
                    )
                    .child(div().flex_1().min_w_0().child(guide_text(text, cx)))
            }))
            .into_any_element()
    }

    /// "Open a repository…" and "Project without a repository", for the guide and the empty board.
    pub(super) fn project_buttons(&self, cx: &mut Context<Self>) -> AnyElement {
        h_flex()
            .gap_2()
            .flex_wrap()
            .child(
                Button::new("empty-open-repository")
                    .icon(IconName::FolderOpen)
                    .label("Open a repository…")
                    .primary()
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| this.open_repository(window, cx))),
            )
            .child(
                Button::new("empty-new-project")
                    .label("Project without a repository")
                    .ghost()
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| this.show_project_form(window, cx))),
            )
            .into_any_element()
    }
}

fn guide_text(text: impl Into<gpui::SharedString>, cx: &gpui::App) -> gpui::Div {
    div().text_xs().text_color(cx.theme().muted_foreground).child(text.into())
}

/// One step: a check when it is done, else its number. Only the current step is not dimmed.
fn guide_step(n: u32, title: &'static str, done: bool, current: bool, body: AnyElement, cx: &gpui::App) -> AnyElement {
    let green = theme::status_color(Status::Done, cx);
    let badge = if done {
        div()
            .size(px(24.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(green.opacity(0.15))
            .child(Icon::new(IconName::Check).xsmall().text_color(green))
            .into_any_element()
    } else {
        step_badge(n, cx).into_any_element()
    };
    h_flex()
        .items_start()
        .gap_3()
        .when(!done && !current, |d| d.opacity(0.6))
        .child(badge)
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(title))
                .child(body),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_user_has_no_step() {
        assert_eq!(steps(false, false, FirstPlan::of([])), [false; STEPS]);
        assert_eq!(steps(true, false, FirstPlan::None), [true, false, false]);
    }

    #[test]
    fn the_newest_open_plan_is_the_first_plan() {
        for state in [PlanState::Planning, PlanState::Ready, PlanState::Failed] {
            let plan = FirstPlan::of([(3, PlanState::Discarded), (2, state), (1, PlanState::Failed)]);
            assert_eq!(plan, FirstPlan::Open(2, state));
            assert_eq!(steps(true, true, plan), [true, true, false]);
        }
        assert_eq!(FirstPlan::of([(1, PlanState::Discarded)]), FirstPlan::None);
    }

    #[test]
    fn an_approved_plan_ends_the_guide() {
        let plan = FirstPlan::of([(2, PlanState::Planning), (1, PlanState::Approved)]);
        assert_eq!(steps(true, true, plan), [true; STEPS]);
    }

    #[test]
    fn the_guide_opens_only_for_a_new_user() {
        assert!(opens_by_itself(None, 0));
        assert!(!opens_by_itself(None, 1));
        assert!(!opens_by_itself(Some(true), 0));
        assert!(!opens_by_itself(Some(false), 0));
    }
}
