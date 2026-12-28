//! "Getting started" (G-155): the page that takes a new user to the first plan. The steps come from
//! the data: the state of the agent CLIs, the linked folder of the project and its plans.

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex};
use kartaro_app::clis::AgentCli;
use kartaro_app::guide::{self, FirstPlan, Guide, STEPS};
use kartaro_core::{PlanState, Status};

use super::board::card::{hero_icon, step_badge};
use super::palette::Cmd;
use super::plan::PlanTab;
use super::{KartaroApp, Scope};
use crate::theme;
use crate::theme::px;

/// What the guide knows about its project. A reload reads it.
#[derive(Default)]
pub(super) struct GuideState {
    /// The project of the guide. `None`: the newest project.
    pub project_id: Option<i64>,
    guide: Guide,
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
        self.refresh_agents(cx);
        self.open_view(Scope::Guide, cx);
    }

    /// "Skip" and "Finish": the board of the project of the guide takes the place of the guide.
    fn close_guide(&mut self, cx: &mut Context<Self>) {
        self.config.gui.guide_open = Some(false);
        self.save_config(cx);
        // With no project, the reload selects the view.
        self.scope = None;
        if let Some(id) = self.guide.project_id {
            self.set_scope(Scope::Project(id));
        }
        self.reload(cx);
        cx.notify();
    }

    /// Reads the project of the guide, its folder and its plans.
    pub(super) fn reload_guide(&mut self) {
        if !self.guide_active() && self.scope != Some(Scope::Guide) {
            return;
        }
        let guide = Guide::read(&self.svc, &self.projects, self.guide.project_id);
        self.guide = GuideState { project_id: guide.project.as_ref().map(|p| p.id), guide };
    }

    fn agent_clis(&self) -> Vec<AgentCli> {
        self.agents.iter().map(|row| row.cli.clone()).collect()
    }

    fn guide_steps(&self) -> [bool; STEPS] {
        self.guide.guide.steps(&self.agent_clis())
    }

    /// The number of steps that are done.
    pub(super) fn guide_done(&self) -> usize {
        self.guide_steps().into_iter().filter(|done| *done).count()
    }

    pub(super) fn render_guide(&self, cx: &mut Context<Self>) -> AnyElement {
        let done = self.guide_steps();
        let current = done.iter().position(|done| !done);
        let muted = cx.theme().muted_foreground;
        let (title, text) = guide::heading(current.is_none());
        let agent = self.render_guide_agent(done[0], cx);
        let project = self.render_guide_project(cx);
        let plan = self.render_guide_plan(done[0] && done[1], cx);
        let steps = v_flex()
            .gap_4()
            .child(guide_step(1, guide::NAMES[0], done[0], current == Some(0), agent, cx))
            .child(guide_step(2, guide::NAMES[1], done[1], current == Some(1), project, cx))
            .child(guide_step(3, guide::NAMES[2], done[2], current == Some(2), plan, cx));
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
        let text = if self.agents.is_empty() {
            "Looking for the agent CLIs…".to_string()
        } else {
            guide::agent_text(&self.agent_clis())
        };
        let installed = self.config.run_agents();
        let default = (installed.len() > 1 && (done || !rows.is_empty())).then(|| {
            v_flex()
                .gap_1()
                .py_2()
                .child(guide_text(guide::DEFAULT_AGENT, cx))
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
        let Some((key, name)) = self.guide.guide.project.as_ref().map(|p| (p.key.clone(), p.name.clone())) else {
            return v_flex()
                .gap_2()
                .children(guide::NEW_PROJECT.map(|text| guide_text(text, cx)))
                .child(self.project_buttons(cx))
                .into_any_element();
        };
        if self.guide.guide.linked {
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
        let plan = self.guide.guide.plan;
        let (text, label) = guide::plan_text(plan, ready);
        let Some(label) = label else { return guide_text(text, cx).into_any_element() };
        let id = match plan {
            FirstPlan::Open(id, PlanState::Planning | PlanState::Failed) => Some((id, PlanTab::Agent)),
            FirstPlan::Open(id, _) => Some((id, PlanTab::Card)),
            _ => None,
        };
        let key = self.guide.guide.project.as_ref().map(|p| p.key.clone()).unwrap_or_default();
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
            rows.push(("Board", guide::BOARD_TEXT, Cmd::Project(id)));
        }
        rows.push(("Waiting for me", guide::INBOX_TEXT, Cmd::Inbox));
        rows.push(("To review", guide::REVIEW_TEXT, Cmd::Review));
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
