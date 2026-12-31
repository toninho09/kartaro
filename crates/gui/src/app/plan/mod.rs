//! The plan of an agent: the start of the agent and the items in "Waiting for me".
//! `goal` is the dialog of the goal. `page` is the page of a draft, with `stages` and `panel`.
//! `list` is the tab "Plans" of a project, and `progress` the page of a plan with cards.
//! `archive` is the archive of a plan. `waits` selects the plans that a plan waits for.
//! Doc: docs/gui/agents/plan-draft.md
//! Doc: docs/gui/agents/plan-progress.md

mod archive;
mod budget;
mod change;
mod goal;
mod graph;
mod list;
mod options;
mod page;
mod panel;
mod progress;
mod review;
mod roadmap;
mod stages;
mod target;
mod timeline;
mod waits;

pub(in crate::app) use page::note;
pub(in crate::app) use timeline::{ChartRow, Place, chart, period};

use kartaro_core::alert::notice;
use std::collections::HashMap;

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, Icon, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::config::{NotificationKind, RunMode};
use kartaro_core::journal::OrLog;
use kartaro_core::prompts::PromptKind;
use kartaro_core::session::{self, Stores};
use kartaro_core::{
    AcpRequestKind, Actor, Plan, PlanChange, PlanChangeOp, PlanChangeState, PlanState, SessionOwner, ToolProfile,
    connect, db, dispatch, run,
};

use super::KartaroApp;
use crate::theme;
use crate::theme::px;

pub(super) use goal::GoalForm;
pub(in crate::app) use graph::GraphState;
pub(super) use list::{PlansMode, PlansView};
pub(super) use page::{DraftMode, PlanPage, PlanTab};
pub(super) use timeline::Zoom;

impl KartaroApp {
    fn start_plan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.goal_form else { return };
        let (project, goal) = (form.project.clone(), form.goal.read(cx).value().to_string());
        let mut choice = form.picker.read(cx).choice.clone();
        // A member brings its preset. The defaults here would replace it with the default agent.
        if choice.member.is_none() {
            choice = self.config.resolve(choice, RunMode::Kartaro);
        }
        let review = form.review.then(|| form.review_choice.clone());
        let created = self.try_write(cx, |svc| {
            let plan = svc.start_plan(&Actor::Human, &project, &goal, choice)?;
            // Without a reviewer that works, the plan does not stay open.
            if let Err(e) = svc.set_draft_review(&Actor::Human, plan.id, review.as_ref()) {
                svc.discard_plan(&Actor::Human, plan.id)?;
                return Err(e);
            }
            Ok(plan)
        });
        match created {
            Ok(plan) => {
                self.goal_form = None;
                window.close_dialog(cx);
                self.run_plan(&plan, PromptKind::Plan, false, window, cx);
            }
            Err(e) => self.error(e.to_string(), cx),
        }
    }

    /// Opens the agent of the plan in a terminal, on the page of the plan. With `resume`, the agent
    /// continues its conversation.
    fn run_plan(&mut self, plan: &Plan, prompt: PromptKind, resume: bool, window: &mut Window, cx: &mut Context<Self>) {
        // The main window has the agents and the pages of the plans.
        let of = plan.clone();
        if self.in_main(cx, move |app, window, cx| app.run_plan(&of, prompt, resume, window, cx)) {
            return;
        }
        if let Some(chat) = plan.chat {
            return self.ask_plan_chat(plan, chat, prompt, window, cx);
        }
        // With a review, the planner works with no terminal, thus Kartaro can start it again.
        if self.svc.plan_reviewed(plan.id).or_log("read.draft_review").unwrap_or_default() {
            if let Err(e) = self.start_reviewed_planner(plan, prompt) {
                self.end_plan(plan.id, &e, cx);
                return self.error(e, cx);
            }
            self.reload_plans();
            return self.open_plan(plan.id, PlanTab::Agent, window, cx);
        }
        let started = self.start_plan_agent(plan, prompt, resume, cx);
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

    /// Sends the prompt to the conversation that started the plan. One that ended starts again.
    fn ask_plan_chat(
        &mut self,
        plan: &Plan,
        chat: i64,
        prompt: PromptKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = match self.svc.plan_prompt(&self.config, prompt, plan) {
            Ok(text) => text,
            Err(e) => return self.error(e.to_string(), cx),
        };
        let running = self.svc.session(chat).or_log("read.session").is_some_and(|s| s.running);
        if running {
            self.write(cx, |svc| svc.send_acp(chat, AcpRequestKind::Message, &text));
        } else if !self.continue_chat(chat, &text, cx) {
            // `continue_chat` shows its error.
            return self.end_plan(plan.id, "the conversation did not start again", cx);
        }
        self.reload_plans();
        self.open_plan(plan.id, PlanTab::Agent, window, cx);
    }

    fn start_reviewed_planner(&mut self, plan: &Plan, prompt: PromptKind) -> Result<(), String> {
        let text = self.svc.plan_prompt(&self.config, prompt, plan).map_err(|e| e.to_string())?;
        let exe = connect::kartaro_exe().map_err(|e| e.to_string())?;
        dispatch::Dispatcher::new(db::home_dir(), exe, false, None)
            .start_planner(&mut self.svc, &self.config, plan.id, &text)
            .map_err(|e| e.to_string())
    }

    fn start_plan_agent(
        &mut self,
        plan: &Plan,
        prompt: PromptKind,
        resume: bool,
        cx: &mut Context<Self>,
    ) -> Result<Option<u64>, String> {
        let repo = self.svc.repo_path(&plan.project).map_err(|e| e.to_string())?;
        let repo = repo.ok_or("The repository folder does not exist.")?;
        let agent = &plan.choice.agent;
        let mode = RunMode::Kartaro;
        let exe = connect::kartaro_exe().map_err(|e| e.to_string())?;
        let text = self.svc.plan_prompt(&self.config, prompt, plan).map_err(|e| e.to_string())?;
        if self.config.run_mode(&plan.choice, None) == RunMode::Acp {
            let owner = SessionOwner::Plan(plan.id);
            let home = db::home_dir();
            let id = dispatch::start_talk(
                &mut self.svc,
                &home,
                &exe,
                &self.config,
                owner,
                &plan.choice,
                &repo,
                &text,
                resume,
            )
            .map_err(|e| e.to_string())?;
            return Ok(self.talk_of_session(id, cx));
        }
        let sandbox =
            self.svc.sandbox_policy(&plan.project, &repo, agent, &db::home_dir()).map_err(|e| e.to_string())?;
        let template =
            session::with_choice(&self.config.command_for(agent, mode), &plan.choice).map_err(|e| e.to_string())?;
        let owner = SessionOwner::Plan(plan.id);
        let template =
            session::prepare(&mut self.svc, owner, agent, &template, mode, &repo, resume, plan.choice.member)
                .map_err(|e| e.to_string())?;
        // Only a new conversation gets the context of the member. A conversation keeps its member.
        let text =
            if resume { text } else { self.svc.member_prompt(plan.choice.member, &text).map_err(|e| e.to_string())? };
        let member = self.svc.last_session(owner).map_err(|e| e.to_string())?.and_then(|s| s.member);
        let request = run::RunRequest {
            reference: &format!("{}-plan-{}", plan.project, plan.id),
            bin: agent,
            mode,
            template: &template,
            prompt: &text,
            repo: &repo,
            runs: &db::home_dir().join("runs"),
            exe: &exe,
            terminal: self.config.gui.terminal_app,
            session: None,
            setup: false,
            sandbox: sandbox.as_ref(),
            member,
            profile: ToolProfile::of(&self.svc, owner).map_err(|e| e.to_string())?,
        };
        let started = run::start(&request).map_err(|e| e.to_string())?;
        let program = kartaro_core::platform::script_program(&started.script);
        let title = format!("{agent} plan {}", plan.project);
        let id = self.start_terminal(title, &repo, Some(program), Some((plan.project.clone(), None)), cx);
        if let Some(session) = self.terminals.iter().find(|t| Some(t.read(cx).id) == id) {
            session.update(cx, |s, _| s.plan = Some(plan.id));
        }
        Ok(id)
    }

    /// Starts the agent of a plan that failed again. With `resume`, it continues its conversation.
    pub(super) fn retry_plan(&mut self, id: i64, resume: bool, window: &mut Window, cx: &mut Context<Self>) {
        match self.try_write(cx, |svc| svc.retry_plan(&Actor::Human, id)) {
            Ok(plan) => {
                let prompt = if resume { PromptKind::PlanContinue } else { PromptKind::Plan };
                self.run_plan(&plan, prompt, resume, window, cx)
            }
            Err(e) => self.error(e.to_string(), cx),
        }
    }

    /// "Continue", or "Try again" when the agent cannot continue its conversation.
    fn plan_retry_button(&self, plan: &Plan, cx: &mut Context<Self>) -> Button {
        let (id, resume) = (plan.id, plan.can_continue);
        Button::new(("plan-retry", id as u64))
            .label(if resume { "Continue" } else { "Try again" })
            .on_click(cx.listener(move |this, _, window, cx| this.retry_plan(id, resume, window, cx)))
    }

    /// Starts the agent of a failed plan with a new conversation.
    fn plan_start_over_button(&self, id: i64, cx: &mut Context<Self>) -> Button {
        Button::new(("plan-start-over", id as u64))
            .label("Start over")
            .outline()
            .on_click(cx.listener(move |this, _, window, cx| this.retry_plan(id, false, window, cx)))
    }

    fn end_plan(&mut self, id: i64, reason: &str, cx: &mut Context<Self>) {
        self.write(cx, |svc| svc.fail_plan(id, reason));
    }

    /// Marks the plans whose terminal ended. At the start of the app no terminal exists, so the
    /// plans of the last run fail.
    pub(in crate::app) fn fail_stopped_plans(&mut self, cx: &mut Context<Self>) {
        // An extra window does not know the terminals of the plans.
        if self.is_extra() {
            return;
        }
        let mut running: Vec<i64> =
            self.terminals.iter().map(|t| t.read(cx)).filter(|t| t.running()).filter_map(|t| t.plan).collect();
        // A plan whose terminal is closing keeps its running mark until all its processes end.
        // The wait reads the use of the agent before this fails the plan.
        running.extend(self.plan_finishing.iter().copied());
        // The dispatcher ends the planner of a plan with a review: it has no terminal.
        let reviewed = |p: &&Plan| self.svc.plan_reviewed(p.id).or_log("read.draft_review").unwrap_or_default();
        running.extend(self.plans.iter().filter(reviewed).map(|p| p.id));
        // The process of an ACP conversation works without the GUI. The dispatcher ends a dead one.
        let Some(talks) = self.svc.open_talks().or_log("read.open_talks") else { return };
        running.extend(talks.iter().filter_map(|s| match s.owner {
            SessionOwner::Plan(id) => Some(id),
            SessionOwner::Chat(chat) => self.plans.iter().find(|p| p.chat == Some(chat)).map(|p| p.id),
            _ => None,
        }));
        // Before the plans fail, so that "Continue" shows with the failure.
        for s in self.svc.unfinished_sessions().or_log("read.unfinished_sessions").unwrap_or_default() {
            if matches!(s.owner, SessionOwner::Plan(id) if !running.contains(&id)) {
                self.write(cx, |svc| session::finish(svc, &Stores::from_env(), &s, None));
            }
        }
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
        let Some(plans) = self.svc.open_plans().or_log("read.open_plans") else { return };
        // A draft under review is not for the human yet: its notification waits for the end of the review.
        let old = self.plan_revisions.as_ref();
        let revisions: HashMap<i64, i64> = plans
            .iter()
            .map(|p| {
                let running = self.svc.draft_review_running(p.id).or_log("read.draft_review").unwrap_or_default();
                let seen = old.and_then(|old| old.get(&p.id)).copied().unwrap_or_default();
                // The coordinator approves the draft.
                (p.id, if running || self.held.plan(p.id) { seen } else { p.revision })
            })
            .collect();
        if let Some(old) = self.plan_revisions.replace(revisions.clone()) {
            for p in plans.iter().filter(|p| revisions[&p.id] > old.get(&p.id).copied().unwrap_or(0)) {
                let (title, body) = notice::plan_ready(&p.project, p.items.len());
                self.notify_if(NotificationKind::PlanReady, title, body);
            }
        }
        let failed: Vec<_> = plans.iter().filter(|p| p.state == PlanState::Failed && !self.held.plan(p.id)).collect();
        let new = self.alerts.failed_plans.update(failed.iter().map(|p| p.id));
        for p in failed.into_iter().filter(|p| new.contains(&p.id)) {
            let title = notice::plan_failed_title(&p.project);
            self.notify_if(NotificationKind::PlanFailed, title, p.reason.clone());
        }
        self.plans = plans;
        if let Some(page) = &mut self.plan_page
            && let Some(plan) = self.plans.iter().find(|p| p.id == page.id)
            && let Some(wf) = self.svc.workflow(&plan.project).or_log("read.workflow")
        {
            page.workflow = wf;
            page.estimate = self.svc.draft_estimate(&plan.project, 1).or_log("read.draft_estimate").unwrap_or_default();
        }
        let key = self.project().map(|p| p.key.clone());
        self.current_workflow =
            key.and_then(|key| self.svc.workflow(&key).or_log("read.workflow").map(|workflow| (key, workflow)));
        self.plan_asks = self.plans.iter().filter_map(|p| Some((p.id, self.plan_asker(p.id)?))).collect();
        self.load_plan_review();
        self.project_plans = match self.current {
            Some(id) => self.svc.project_plans(id).or_log("read.project_plans").unwrap_or_default(),
            None => Vec::new(),
        };
        self.reload_plan_changes();
        // The charts are on the screen of the tab "Plans" only.
        if self.plans_open() {
            self.load_plan_timelines();
        }
    }

    /// Reads the change proposals and requests of the approved plans. A new proposal sends a notification.
    fn reload_plan_changes(&mut self) {
        self.approved_plans = self.svc.approved_plans().or_log("read.approved_plans").unwrap_or_default();
        self.plan_changes.clear();
        self.plan_change_requests.clear();
        self.plan_change_refusals.clear();
        self.plan_change_blocked.clear();
        let mut pending: Vec<(Plan, PlanChange)> = Vec::new();
        for plan in &self.approved_plans {
            match self.svc.plan_change(plan.id) {
                Ok(Some(change)) if change.state == PlanChangeState::Pending => pending.push((plan.clone(), change)),
                Ok(Some(change)) if change.state == PlanChangeState::Refused => {
                    self.plan_change_refusals.insert(plan.id, change.comment);
                }
                _ => {}
            }
            if let Ok(Some(request)) = self.svc.plan_change_request(plan.id) {
                self.plan_change_requests.insert(plan.id, request);
            }
        }
        let key_of = |plan: &Plan, change: &PlanChange| format!("plan_change:{}:{}", plan.id, change.revision);
        let shown = pending.iter().filter(|(plan, change)| !self.held.plan_change(plan.id, change.revision));
        let new = self.alerts.plan_changes.update(shown.map(|(plan, change)| key_of(plan, change)));
        for (plan, change) in pending {
            if new.contains(&key_of(&plan, &change)) {
                let title = notice::plan_change_title(&plan.project, plan.id);
                self.notify_if(NotificationKind::PlanChange, title, change.reason.clone());
            }
            if self.blocks_approval(&change) {
                self.plan_change_blocked.insert(plan.id);
            }
            self.plan_changes.insert(plan.id, change);
        }
        self.plan_change_errors.retain(|id, _| self.plan_changes.contains_key(id));
    }

    /// True when the proposal changes or removes a card that a person or an agent started.
    fn blocks_approval(&self, change: &PlanChange) -> bool {
        let targets = self.svc.plan_change_targets(change.plan).or_log("read.plan_change_targets").unwrap_or_default();
        change.operations.iter().any(|op| {
            let reference = match op {
                PlanChangeOp::Change { reference, .. } | PlanChangeOp::Remove { reference } => reference,
                PlanChangeOp::Create { .. } => return false,
            };
            targets.iter().any(|t| &t.reference == reference && !t.can_change)
        })
    }

    pub(in crate::app) fn load_plan_timelines(&mut self) {
        let lines = self.current.and_then(|id| self.svc.plan_timelines(id).or_log("read.plan_timelines"));
        self.plan_timelines = lines.unwrap_or_default();
    }

    /// The plans of all the projects that wait for the user: a draft, a plan that failed or a question.
    pub(in crate::app) fn waiting_plans(&self) -> impl Iterator<Item = &Plan> {
        self.plans.iter().filter(|p| p.state != PlanState::Planning || self.plan_asks.contains_key(&p.id))
    }

    /// Opens the progress page of the plan `id` of the project `key`.
    pub(in crate::app) fn open_plan_progress(
        &mut self,
        key: &str,
        id: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let project = self.projects.iter().find(|p| p.key == key).map(|p| p.id);
        let open = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            if let Some(project) = project {
                this.open_project(project, window, cx);
            }
            this.show_plans(Some(id), cx);
        };
        self.leave_team_then(open, window, cx);
    }

    /// The plans in "Waiting for me": the drafts and the plans that failed.
    pub(in crate::app) fn render_plan_items(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let theme = cx.theme();
        let (muted, border, card) = (theme.muted_foreground, theme.border, theme.background);
        let danger = theme.danger;
        let plans = self.waiting_plans().filter(|p| self.in_view(&p.project));
        let mut items: Vec<AnyElement> =
            plans
                .map(|p| {
                    let id = p.id;
                    let ready = p.state != PlanState::Failed;
                    let asks = self.plan_asks.get(&id);
                    let (icon, color, text) = if ready {
                        (
                            Lucide::ListOrdered,
                            theme::question_color(),
                            match (asks, &p.asked) {
                                (Some(text), _) => text.to_string(),
                                (None, Some(_)) => "You asked the agent for changes.".to_string(),
                                (None, None) => format!("A draft of {} waits for you.", cards(p.items.len())),
                            },
                        )
                    } else {
                        (Lucide::ListOrdered, danger, format!("The plan failed: {}", p.reason))
                    };
                    let goal = p.goal.lines().next().unwrap_or_default().to_string();
                    let main = if ready {
                        Button::new(("plan-open", id as u64)).label("Open").primary().on_click(
                            cx.listener(move |this, _, window, cx| this.open_plan(id, PlanTab::Card, window, cx)),
                        )
                    } else {
                        self.plan_retry_button(p, cx)
                    };
                    let over = (!ready && p.can_continue && p.chat.is_none())
                        .then(|| self.plan_start_over_button(id, cx).small());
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
                                cx.listener(move |this, _, window, cx| this.ask_discard_plan(id, window, cx)),
                            ))
                        })
                        .children(over)
                        .child(main.small())
                        .into_any_element()
                })
                .collect();
        // The change proposals of approved plans wait here too.
        for p in &self.approved_plans {
            let Some(change) = self.plan_changes.get(&p.id) else { continue };
            if !self.in_view(&p.project) {
                continue;
            }
            let id = p.id;
            let key = p.project.clone();
            let goal = p.goal.lines().next().unwrap_or_default().to_string();
            let text = format!("A change to plan #{id} waits for you: {}", change.reason);
            let open_key = key.clone();
            items.push(
                h_flex()
                    .id(("plan-change", id as u64))
                    .flex_none()
                    .w_full()
                    .gap_3()
                    .px_4()
                    .py_3()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(border)
                    .bg(card)
                    .child(Icon::new(Lucide::ListOrdered).small().text_color(theme::question_color()))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate()
                                    .child(format!("Plan for {key}: {goal}")),
                            )
                            .child(div().text_xs().text_color(muted).child(text)),
                    )
                    .child(Button::new(("plan-change-open", id as u64)).label("Open").primary().small().on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.open_plan_progress(&open_key, id, window, cx);
                        }),
                    ))
                    .into_any_element(),
            );
        }
        items
    }
}

fn cards(n: usize) -> String {
    if n == 1 { "1 card".into() } else { format!("{n} cards") }
}
