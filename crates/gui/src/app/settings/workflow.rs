//! The page Workflow of the project settings: the diagram of `workflow_flow`,
//! the options of the selected stage, and the limits.
//! Doc: docs/gui/settings/project.md

use std::ops::RangeInclusive;

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, FontWeight, Hsla, SharedString, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Enter, Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_component::switch::Switch;
use gpui_component::{ActiveTheme, Disableable, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::config::RunMode;
use kartaro_core::journal::OrLog;
use kartaro_core::merge::MergeKind;
use kartaro_core::workflow::ESCALATION_ROUNDS_RANGE;
use kartaro_core::{
    Actor, AgentChoice, Autonomy, Concurrency, DRAFT_ROUNDS_RANGE, PARALLEL_RANGE, ROUNDS_RANGE, RUNS_RANGE, Route,
    RuleKind, Workflow, merge,
};

use super::super::reviewer_picker::{ReviewerPicker, ReviewersPicked, single};
use super::budget::Limit;
use super::reviewers::{ReviewerForm, stage_fields};
use super::workflow_flow::{stage_icon, stage_name};
use super::{choice, hint, page, rows, setting_block, setting_row, settings_group};
use crate::app::autonomy::{autonomy_cards, autonomy_name};
use crate::app::merge::option_menu;
use crate::app::{AgentMenu, AgentPicked, AgentPicker, KartaroApp};
use crate::theme;
use crate::theme::px;

/// The state of the page.
pub(in crate::app) struct WorkflowForm {
    /// The saved workflow of the edited project. The reload of Settings reads it.
    pub saved: Workflow,
    /// The prompt of each rule, in the order of `RuleKind::ALL`.
    prompts: [Entity<TextareaState>; 3],
    /// The default prompt of each rule when its field got its text.
    defaults: [String; 3],
    /// The stage of the diagram that shows its options.
    pub selected: RuleKind,
    pub(super) prompt_open: bool,
    pub(super) reviewers: ReviewerForm,
    /// The branches of the repository, for the base of the worktrees.
    branches: Vec<String>,
    /// The agent of the selected stage.
    stage_picker: Entity<AgentPicker>,
    /// The reserve agent.
    // The reserve agent is for all the stages, so its field is not in the options of one stage.
    reserve_picker: Entity<AgentPicker>,
    // The escalation agent sits next to the reserve agent, so the human sees when it starts.
    escalation_picker: Entity<AgentPicker>,
    /// The reviewer of the drafts of the plans.
    draft_picker: Entity<ReviewerPicker>,
    /// The fields of a new row in "Agents by card".
    route: Route,
    route_tag: Entity<InputState>,
    route_picker: Entity<AgentPicker>,
    /// The cards in Todo that each saved route selects.
    route_cards: Vec<usize>,
    /// The fields of the budgets and of the time, in the order of `Limit::ALL`.
    pub(super) limits: [Entity<InputState>; 5],
    /// The rule to turn on and the number of its cards. The user must confirm it.
    confirm: Option<(RuleKind, usize)>,
    /// The preset and the number of cards that it starts. The user must confirm it.
    setup: Option<(Autonomy, usize)>,
}

impl WorkflowForm {
    pub fn new(window: &mut Window, cx: &mut Context<KartaroApp>) -> Self {
        let stage_picker = AgentPicker::with_team(AgentMenu::OrEmpty("Default agent"), window, cx);
        cx.subscribe_in(&stage_picker, window, |this, _, AgentPicked(choice), _, cx| {
            let (kind, choice) = (this.workflow_form.selected, choice.clone());
            let id = this.shown_reviewer();
            this.change_workflow(|wf| *stage_fields(wf, kind, id).0 = choice, cx);
        })
        .detach();
        let draft_picker = ReviewerPicker::new(cx, "draft-reviewer-settings");
        cx.subscribe(&draft_picker, |this, _, ReviewersPicked(choice), cx| {
            let choice = choice.clone();
            this.change_workflow(
                |wf| {
                    wf.draft_reviewer = match choice {
                        Some(new) => single(Some(&wf.draft_reviewer), new),
                        None => Workflow::default().draft_reviewer,
                    };
                },
                cx,
            );
        })
        .detach();
        let reserve_picker = AgentPicker::new(AgentMenu::OrEmpty("None: wait for the reset"), window, cx);
        cx.subscribe_in(&reserve_picker, window, |this, _, AgentPicked(choice), _, cx| {
            let choice = choice.clone();
            this.change_workflow(|wf| wf.reserve = choice, cx);
        })
        .detach();
        let escalation_picker = AgentPicker::new(AgentMenu::OrEmpty("None: off"), window, cx);
        cx.subscribe_in(&escalation_picker, window, |this, _, AgentPicked(choice), _, cx| {
            let choice = choice.clone();
            this.change_workflow(|wf| wf.escalation = choice, cx);
        })
        .detach();
        Self {
            saved: Workflow::default(),
            prompts: RuleKind::ALL.map(|_| cx.new(|cx| TextareaState::new(window, cx))),
            defaults: Default::default(),
            selected: RuleKind::Work,
            prompt_open: false,
            reviewers: ReviewerForm::default(),
            branches: Vec::new(),
            stage_picker,
            reserve_picker,
            escalation_picker,
            draft_picker,
            route: Route::default(),
            route_tag: cx.new(|cx| InputState::new(window, cx).placeholder("Any tag")),
            route_picker: AgentPicker::with_team(AgentMenu::Agents, window, cx),
            route_cards: Vec::new(),
            confirm: None,
            setup: None,
            limits: Limit::ALL.map(|limit| {
                let input = cx.new(|cx| InputState::new(window, cx).placeholder("No limit"));
                cx.subscribe_in(&input, window, move |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } => this.save_limit(limit, false, window, cx),
                    InputEvent::Blur => this.save_limit(limit, true, window, cx),
                    _ => {}
                })
                .detach();
                input
            }),
        }
    }
}

fn index(kind: RuleKind) -> usize {
    RuleKind::ALL.iter().position(|k| *k == kind).unwrap_or(0)
}

/// The text of a prompt field: the text of the project, or the default.
pub(super) fn field_prompt<'a>(saved: &'a str, default: &'a str) -> &'a str {
    if saved.trim().is_empty() { default } else { saved }
}

/// The text to save. The default saves as empty, thus the project follows a later change of the default.
fn stored_prompt(text: &str, default: &str) -> String {
    if text.trim() == default.trim() { String::new() } else { text.trim().to_string() }
}

/// `true` when a field must show a new default: no text of the project and no edit.
fn follows_default(saved: &str, field: &str, old_default: &str) -> bool {
    saved.trim().is_empty() && field.trim() == old_default.trim()
}

/// The name of the mode of a stage. `None`: the default of the agent.
pub(super) fn mode_name(mode: Option<RunMode>) -> &'static str {
    match mode {
        None => "Default",
        Some(RunMode::Acp) => "Conversation",
        Some(RunMode::Headless) => "Headless",
        Some(_) => "Terminal",
    }
}

impl KartaroApp {
    /// Reads the workflow of the edited project.
    pub(in crate::app) fn reload_workflow(&mut self) {
        let key = self.edited_project().map(|p| p.key.clone());
        let saved = key.as_ref().and_then(|key| self.svc.workflow(key).or_log("read.workflow")).unwrap_or_default();
        self.workflow_form.saved = saved;
        let cards = key.and_then(|key| self.svc.count_route_cards(&key).or_log("read.count_route_cards"));
        self.workflow_form.route_cards = cards.unwrap_or_default();
        self.reload_coordinator_options();
    }

    /// `true` when a prompt of a stage or the tag of a new route is not saved.
    pub(super) fn workflow_has_changes(&self, cx: &gpui::App) -> bool {
        let form = &self.workflow_form;
        let prompt = |kind: RuleKind| form.prompts[index(kind)].read(cx).value();
        let unsaved = |kind: RuleKind| {
            let shown = field_prompt(&form.saved.rule(kind).prompt, self.config.prompt(kind.prompt_kind()));
            prompt(kind).trim() != shown.trim()
        };
        RuleKind::ALL.iter().any(|kind| unsaved(*kind))
            || form.reviewers.has_changes(&form.saved, self.config.prompt(RuleKind::Review.prompt_kind()), cx)
            || !form.route_tag.read(cx).value().trim().is_empty()
    }

    /// Puts the saved values in the fields, when Settings opens.
    pub(in crate::app) fn refresh_workflow_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reload_workflow();
        let key = self.edited_project().map(|p| p.key.clone());
        let repo = key.and_then(|key| self.svc.repo_path(&key).or_log("read.repo_path").flatten());
        let form = &mut self.workflow_form;
        form.branches = repo.map(|repo| merge::targets(&repo)).unwrap_or_default();
        form.confirm = None;
        form.setup = None;
        form.reviewers = ReviewerForm::default();
        self.reviewer_fields(window, cx);
        for kind in RuleKind::ALL {
            let value = self.workflow_form.saved.rule(kind).prompt.clone();
            self.set_rule_prompt(kind, value, window, cx);
        }
        for limit in Limit::ALL {
            self.show_limit(limit, window, cx);
        }
        self.clear_route(window, cx);
        self.reset_coordinator_model(cx);
        self.select_stage(RuleKind::Work, cx);
    }

    /// Makes the prompt field of a rule, with the text of the project or the default.
    fn set_rule_prompt(&mut self, kind: RuleKind, value: String, window: &mut Window, cx: &mut Context<Self>) {
        let default = self.config.prompt(kind.prompt_kind()).to_string();
        let text = field_prompt(&value, &default).to_string();
        self.workflow_form.prompts[index(kind)] =
            cx.new(|cx| TextareaState::new(window, cx).auto_grow(4, 12).default_value(text));
        self.workflow_form.defaults[index(kind)] = default;
    }

    /// Shows a changed default prompt in the fields that have no text of the project and no edit.
    pub(super) fn refresh_rule_defaults(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let old = self.workflow_form.defaults.clone();
        let form = &mut self.workflow_form;
        let review = &old[index(RuleKind::Review)];
        let saved = &form.saved;
        form.reviewers.prompts.retain(|id, field| {
            let own = saved.extra_reviewers.iter().find(|r| r.id == *id).map_or("", |r| r.prompt.as_str());
            !follows_default(own, &field.read(cx).value(), review)
        });
        for kind in RuleKind::ALL {
            let own = self.workflow_form.saved.rule(kind).prompt.clone();
            let field = self.workflow_form.prompts[index(kind)].read(cx).value();
            if follows_default(&own, &field, &old[index(kind)]) {
                self.set_rule_prompt(kind, own, window, cx);
            }
        }
        // Also for the fields that did not change. "Save" and "Restore default" can put the new default in them.
        self.workflow_form.defaults = RuleKind::ALL.map(|kind| self.config.prompt(kind.prompt_kind()).to_string());
        self.reviewer_fields(window, cx);
    }

    /// Shows the options of a stage. The prompt is open when the user wrote one.
    pub(super) fn select_stage(&mut self, kind: RuleKind, cx: &mut Context<Self>) {
        let form = &mut self.workflow_form;
        if form.confirm.is_some_and(|(k, _)| k != kind) {
            form.confirm = None;
        }
        form.selected = kind;
        form.prompt_open = !form.saved.rule(kind).prompt.is_empty();
        cx.notify();
    }

    /// Changes the workflow of the edited project and saves it.
    pub(super) fn change_workflow(&mut self, change: impl FnOnce(&mut Workflow), cx: &mut Context<Self>) -> bool {
        let Some(key) = self.edited_project().map(|p| p.key.clone()) else { return false };
        let saved = self.write(cx, |svc| {
            let mut wf = svc.workflow(&key)?;
            change(&mut wf);
            svc.set_workflow(&Actor::Human, &key, wf)
        });
        self.reload_workflow();
        cx.notify();
        saved
    }

    /// Turns a rule on or off and selects its stage. When cards are ready, the user confirms first.
    pub(super) fn toggle_rule(&mut self, kind: RuleKind, on: bool, cx: &mut Context<Self>) {
        self.workflow_form.confirm = None;
        if self.workflow_form.selected != kind {
            self.select_stage(kind, cx);
        }
        let Some(key) = self.edited_project().map(|p| p.key.clone()) else { return };
        let count = match on.then(|| self.svc.count_rule_cards(&key, kind)).transpose() {
            Ok(count) => count.unwrap_or_default(),
            // Without the count, the user cannot confirm.
            Err(e) => return self.error(e.to_string(), cx),
        };
        if count > 0 {
            self.workflow_form.confirm = Some((kind, count));
            return cx.notify();
        }
        self.change_workflow(|wf| wf.rule_mut(kind).enabled = on, cx);
    }

    /// Selects a preset. When cards are ready, the user confirms first.
    fn pick_autonomy(&mut self, mode: Autonomy, _: &mut Window, cx: &mut Context<Self>) {
        self.workflow_form.confirm = None;
        self.workflow_form.setup = None;
        let Some(p) = self.edited_project() else { return };
        let (key, saved) = (p.key.clone(), &self.workflow_form.saved);
        if saved.autonomy(p.agents_can_finish) == Some(mode) {
            return cx.notify();
        }
        // A stage that is on started its cards already.
        let count = RuleKind::ALL
            .into_iter()
            .filter(|kind| mode != Autonomy::Off && !saved.rule(*kind).enabled)
            .try_fold(0, |sum, kind| self.svc.count_rule_cards(&key, kind).map(|n| sum + n));
        match count {
            Ok(0) => self.save_autonomy(mode, cx),
            Ok(count) => {
                self.workflow_form.setup = Some((mode, count));
                cx.notify();
            }
            Err(e) => self.error(e.to_string(), cx),
        }
    }

    fn save_autonomy(&mut self, mode: Autonomy, cx: &mut Context<Self>) {
        self.workflow_form.setup = None;
        let Some(key) = self.edited_project().map(|p| p.key.clone()) else { return };
        let author = match self.svc.expand_choice(self.workflow_form.saved.work.choice.clone()) {
            Ok(author) => author,
            Err(e) => return self.error(e.to_string(), cx),
        };
        let setup = self.config.autonomy_setup(mode, &author);
        if self.write(cx, |svc| svc.set_autonomy(&Actor::Human, &key, &setup)) {
            self.notice(format!("Autonomy: {}", autonomy_name(mode)), cx);
        }
        self.reload_workflow();
        cx.notify();
    }

    /// The presets, the question before agents start, and the note about the permissions.
    fn autonomy_group(&self, agents_can_finish: bool, cx: &mut Context<Self>) -> AnyElement {
        let form = &self.workflow_form;
        let current = form.saved.autonomy(agents_can_finish);
        let text = match current {
            None => "Custom: you changed the settings below. A preset keeps your agents, prompts and budgets.",
            Some(_) => "A preset changes the settings below. It keeps your agents, prompts and budgets.",
        };
        let mut group =
            v_flex().gap_2().child(autonomy_cards(current, false, Self::pick_autonomy, cx)).child(hint(text, cx));
        if let Some((mode, count)) = form.setup {
            let confirm = Button::new("setup-confirm").label("Turn on").primary().small();
            let cancel = Button::new("setup-cancel").label("Cancel").ghost().small();
            let buttons = h_flex()
                .gap_2()
                .child(confirm.on_click(cx.listener(move |this, _, _, cx| this.save_autonomy(mode, cx))))
                .child(cancel.on_click(cx.listener(|this, _, _, cx| {
                    this.workflow_form.setup = None;
                    cx.notify();
                })));
            let accent = theme::hex(theme::ACCENT);
            group = group.child(banner(Icon::new(Lucide::Rocket), ready_text(count), buttons, accent));
        }
        if current == Some(Autonomy::Automatic) {
            let (can, cannot) = self.asking_agents(&form.saved);
            if !can.is_empty() || !cannot.is_empty() {
                let names = self.agent_names(&[can.clone(), cannot].concat());
                let text = format!("{names} can stop to ask for permissions, and the card then waits for you.");
                let button = (!can.is_empty()).then(|| {
                    let label = format!("Skip permissions of {}", self.agent_names(&can));
                    let button = Button::new("autonomy-skip").label(label).outline().small();
                    button
                        .tooltip("They run all commands with no question, in all the projects")
                        .on_click(cx.listener(move |this, _, _, cx| this.skip_permissions_of(&can, cx)))
                });
                let buttons = h_flex().children(button);
                group = group.child(banner(IconName::TriangleAlert.into(), text, buttons, theme::question_color()));
            }
        }
        group.into_any_element()
    }

    /// The note of a headless stage. Kartaro can propose a command for some CLIs. An agent that
    /// skips the permissions needs no note.
    fn permissions_banner(&self, choice: AgentChoice, cx: &mut Context<Self>) -> Option<AnyElement> {
        // A choice of a member has no agent until the core fills it.
        let choice = self.svc.expand_choice(choice.clone()).unwrap_or(choice);
        let agent = self.config.resolve(choice, RunMode::Headless).agent;
        if self.config.skips_permissions(&agent, RunMode::Headless) {
            return None;
        }
        let mut text = "A headless agent cannot ask for permissions. Its command must permit file changes.".to_string();
        if self.config.can_skip_permissions(&agent) {
            text += " If you trust it, select \"Skip permissions\" in Agents settings.";
        }
        let mut buttons = h_flex().gap_2();
        if self.config.proposed_headless(&agent).is_some() {
            text += &format!(
                " Kartaro can permit file changes, all git commands and its own tools for {}, in all the projects.",
                self.agent_label(&agent)
            );
            buttons = buttons.child(Button::new("permit-headless").label("Permit").outline().small().on_click(
                cx.listener(move |this, _, window, cx| {
                    this.config.permit_headless(&agent);
                    this.save_config(cx);
                    this.refresh_commands_of(&agent, window, cx);
                    cx.notify();
                }),
            ));
        }
        let open = Button::new("open-agents").label("Open Agents settings").ghost().small();
        let open = open.on_click(cx.listener(|this, _, window, cx| this.open_settings_agents(window, cx)));
        Some(banner(IconName::TriangleAlert.into(), text, buttons.child(open), theme::question_color()))
    }

    /// Empties the fields of a new route.
    fn clear_route(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut agent = self.workflow_form.saved.work.choice.agent.clone();
        if agent.is_empty() {
            agent = self.config.default_agent();
        }
        let project = self.edited_project().map(|p| p.key.clone());
        let form = &mut self.workflow_form;
        form.route = Route::default();
        form.route_tag.update(cx, |s, cx| s.set_value("", window, cx));
        form.route_picker.update(cx, |p, cx| p.sync(&AgentChoice::of(agent), None, project.as_deref(), cx));
    }

    fn add_route(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut route = self.workflow_form.route.clone();
        route.tag = self.workflow_form.route_tag.read(cx).value().to_string();
        route.choice = self.workflow_form.route_picker.read(cx).choice.clone();
        if self.change_workflow(|wf| wf.routes.push(route), cx) {
            self.clear_route(window, cx);
        }
    }

    /// The labels and the values of a menu of agents. `current` stays in the list when it is hidden
    /// or not installed.
    pub(in crate::app) fn agent_options(&self, current: &str) -> Vec<(String, String)> {
        let shown = self.config.run_agents();
        let mut agents = self.config.all_agents();
        agents.retain(|agent| agent.0 == current || shown.contains(agent));
        if !current.is_empty() && !agents.iter().any(|(bin, _)| bin == current) {
            agents.push((current.to_string(), current.to_string()));
        }
        agents.into_iter().map(|(bin, name)| (name, bin)).collect()
    }

    /// "Agents by card": the saved routes in their order, then the fields of a new one.
    fn routes_group(&self, cx: &mut Context<Self>) -> AnyElement {
        let form = &self.workflow_form;
        let muted = cx.theme().muted_foreground;
        let count = form.saved.routes.len();
        let mut items = vec![hint(
            "The first row that matches a card selects the author. Without a match, the agent of the stage works. \
             An agent selected on the card always wins. The reviewer does not change.",
            cx,
        )];
        for (i, route) in form.saved.routes.iter().enumerate() {
            let mut when = Vec::new();
            if !route.tag.is_empty() {
                when.push(format!("#{}", route.tag));
            }
            when.extend(route.priority.map(|p| format!("P{p}")));
            let cards = form.route_cards.get(i).copied().unwrap_or(0);
            let mut agent = self.agent_name(&route.choice.agent, route.choice.member);
            if !route.choice.options().is_empty() {
                agent += &format!(" · {}", route.choice.options());
            }
            let up = Button::new(("route-up", i)).icon(IconName::ArrowUp).ghost().xsmall().tooltip("Move up");
            let up = up.disabled(i == 0).on_click(cx.listener(move |this, _, _, cx| {
                this.change_workflow(
                    |wf| {
                        if i < wf.routes.len() {
                            wf.routes.swap(i - 1, i)
                        }
                    },
                    cx,
                );
            }));
            let down = Button::new(("route-down", i)).icon(IconName::ArrowDown).ghost().xsmall().tooltip("Move down");
            let down = down.disabled(i + 1 == count).on_click(cx.listener(move |this, _, _, cx| {
                this.change_workflow(
                    |wf| {
                        if i + 1 < wf.routes.len() {
                            wf.routes.swap(i, i + 1)
                        }
                    },
                    cx,
                );
            }));
            let remove = Button::new(("route-remove", i)).icon(IconName::Close).ghost().xsmall().tooltip("Remove");
            let removed = route.clone();
            let remove = remove.on_click(cx.listener(move |this, _, window, cx| {
                let route = removed.clone();
                let run = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                    this.change_workflow(
                        |wf| {
                            if wf.routes.get(i) == Some(&route) {
                                drop(wf.routes.remove(i))
                            }
                        },
                        cx,
                    );
                };
                let note = "Its cards go to the next row that matches, or to the agent of the stage.";
                this.ask_delete("Remove the row of \u{201c}Agents by card\u{201d}?", note, "Remove", run, window, cx);
            }));
            items.push(
                h_flex()
                    .gap_2()
                    .py_1p5()
                    .text_sm()
                    .child(div().w(px(150.)).flex_none().truncate().child(when.join(" and ")))
                    .child(Icon::new(IconName::ArrowRight).xsmall().text_color(muted))
                    .child(div().flex_1().min_w_0().truncate().child(agent))
                    .child(div().flex_none().text_xs().text_color(muted).child(format!("{cards} in Todo")))
                    .child(h_flex().flex_none().child(up).child(down).child(remove))
                    .into_any_element(),
            );
        }
        let route = &form.route;
        let priority = route.priority.map_or("Any priority".to_string(), |p| format!("P{p}"));
        let mut priorities = vec![("Any priority".to_string(), String::new())];
        priorities.extend((0..=3).map(|p| (format!("P{p}"), p.to_string())));
        let priority = option_menu(
            "route-priority",
            Lucide::Flag,
            priority,
            priorities,
            route.priority.map(|p| p.to_string()).unwrap_or_default(),
            |this, value, _, cx| {
                this.workflow_form.route.priority = value.parse().ok();
                cx.notify();
            },
            cx,
        );
        let add = Button::new("route-add").label("Add").outline().small();
        items.push(
            h_flex()
                .gap_2()
                .py_2()
                // Without this, Enter closes the dialog and the text is lost.
                .on_action(cx.listener(|this, _: &Enter, window, cx| this.add_route(window, cx)))
                .child(div().w(px(110.)).flex_none().child(Input::new(&form.route_tag).small()))
                .child(priority)
                .child(div().flex_1().min_w_0().child(form.route_picker.clone()))
                .child(add.on_click(cx.listener(|this, _, window, cx| this.add_route(window, cx))))
                .into_any_element(),
        );
        settings_group(Icon::new(Lucide::Tag), "Agents by card", rows(items, cx), cx)
    }

    /// The agent of a stage: its profile, or the name of the CLI.
    pub(in crate::app) fn choice_label(&self, choice: &AgentChoice) -> String {
        if choice.member.is_some() {
            return self.agent_name(&choice.agent, choice.member);
        }
        match (choice.agent.is_empty(), choice.profile.is_empty()) {
            (true, _) => self.agent_label(&self.config.default_agent()),
            (_, true) => self.agent_label(&choice.agent),
            _ => format!("{} · {}", self.agent_label(&choice.agent), choice.profile),
        }
    }

    /// The name of an agent in the UI.
    pub(in crate::app) fn agent_label(&self, bin: &str) -> String {
        self.config.all_agents().into_iter().find(|(b, _)| b == bin).map_or(bin.to_string(), |(_, name)| name)
    }

    /// The options of the selected stage.
    fn stage_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let kind = self.workflow_form.selected;
        let i = index(kind);
        let reviewer = self.shown_reviewer();
        // The fields of the stage, or of the selected reviewer.
        let mut shown = self.workflow_form.saved.clone();
        let mut rule = shown.rule(kind).clone();
        let (choice_of, mode_of, prompt_of) = stage_fields(&mut shown, kind, reviewer);
        (rule.choice, rule.mode, rule.prompt) = (choice_of.clone(), *mode_of, prompt_of.clone());
        let text = match kind {
            RuleKind::Work => {
                "Starts when a card is in Todo and waits on no other card. Writes the code and moves the card to Review."
            }
            RuleKind::Changes => {
                "Starts when a card goes from Review back to Todo. Reads the comments and changes the code."
            }
            RuleKind::Review => "Starts when a card goes to Review. Reads the code and writes a comment.",
        };
        let mut items = Vec::new();

        if kind == RuleKind::Changes {
            let switch = Switch::new("keep-conversation").checked(self.workflow_form.saved.keep_conversation).on_click(
                cx.listener(|this, on: &bool, _, cx| {
                    let on = *on;
                    this.change_workflow(|wf| wf.keep_conversation = on, cx);
                }),
            );
            let text = "The agent that did the work gets the changes. Kartaro closes its terminal first. \
                        Without a conversation to continue, the agent of Author starts a new one.";
            items.push(setting_row("Continue the conversation", Some(text), switch, cx));
        }

        if kind == RuleKind::Review {
            let switch = Switch::new("auto-approve").checked(self.workflow_form.saved.auto_approve).on_click(
                cx.listener(|this, on: &bool, _, cx| {
                    let on = *on;
                    this.change_workflow(|wf| wf.auto_approve = on, cx);
                }),
            );
            let text = if self.workflow_form.saved.extra_reviewers.is_empty() {
                "When the reviewer approves, Kartaro merges the card into the base branch and moves it to Done. \
                 It does not push. Off: you approve."
            } else {
                "When all the reviewers approve, Kartaro merges the card into the base branch and moves it to Done. \
                 It does not push. Off: you approve."
            };
            items.push(setting_row("Approve automatically", Some(text), switch, cx));
            items.push(self.reviewers_block(cx));
        }

        if kind == RuleKind::Work {
            let switch = Switch::new("plan-same-agent").checked(self.workflow_form.saved.plan_same_agent).on_click(
                cx.listener(|this, on: &bool, _, cx| {
                    let on = *on;
                    this.change_workflow(|wf| wf.plan_same_agent = on, cx);
                }),
            );
            let text = "The first value for a new plan. You can change it when you create the cards. \
                        One agent does the cards one at a time, in one conversation.";
            items.push(setting_row("Same agent for the cards of a plan", Some(text), switch, cx));
        }

        // The changes have no agent of their own when they continue the conversation.
        if self.workflow_form.saved.agent_rule(kind) == kind {
            let mode = self.config.run_mode(&self.member_preset(&rule.choice), rule.mode);
            let project = self.edited_project().map(|p| p.key.clone());
            let picker = &self.workflow_form.stage_picker;
            picker.update(cx, |p, cx| p.sync(&rule.choice, Some(mode), project.as_deref(), cx));
            let agent_text =
                "The profile is an agent that you made in the CLI. It keeps its own model, unless you select one.";
            items.push(setting_block("Agent", Some(agent_text), picker.clone(), cx));
        }

        let modes = [
            (Lucide::Settings2, None),
            (Lucide::SquareTerminal, Some(RunMode::Kartaro)),
            (Lucide::MessageSquare, Some(RunMode::Acp)),
            (Lucide::FileText, Some(RunMode::Headless)),
        ];
        let mode = h_flex().gap_1p5().children(modes.into_iter().enumerate().map(|(n, (icon, mode))| {
            choice(("rule-mode", n), mode_name(mode), rule.mode == mode).icon(Icon::new(icon)).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.change_workflow(|wf| *stage_fields(wf, kind, reviewer).1 = mode, cx);
                },
            ))
        }));
        let where_text = match rule.mode {
            None => "The default of the agent, from Agents settings: a terminal or a conversation.",
            Some(RunMode::Headless) => "No window. The output goes to a log file.",
            Some(RunMode::Acp) => "A conversation in Kartaro (ACP). You answer the permission requests there.",
            Some(_) => "A terminal in Kartaro. You can talk to the agent.",
        };
        items.push(setting_block("Opens in", Some(where_text), mode, cx));

        let open = self.workflow_form.prompt_open;
        let extra = self.workflow_form.reviewers.prompts.get(&reviewer).filter(|_| reviewer != 0);
        let prompt_field = extra.unwrap_or(&self.workflow_form.prompts[i]).clone();
        let mut prompt = v_flex().gap_1p5().py_2().child(
            h_flex()
                .gap_2()
                .child(
                    Button::new("prompt-toggle")
                        .label("Customize prompt")
                        .icon(if open { IconName::ChevronDown } else { IconName::ChevronRight })
                        .ghost()
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.workflow_form.prompt_open ^= true;
                            cx.notify();
                        })),
                )
                .child(div().text_xs().text_color(cx.theme().muted_foreground).child(if rule.prompt.is_empty() {
                    "Default text"
                } else {
                    "Your text"
                })),
        );
        if open {
            let field = prompt_field.clone();
            let save = Button::new("rule-prompt").label("Save").outline().small().on_click(cx.listener(
                move |this, _, window, cx| {
                    let default = this.config.prompt(kind.prompt_kind()).to_string();
                    let text = stored_prompt(&field.read(cx).value(), &default);
                    if this.change_workflow(|wf| *stage_fields(wf, kind, reviewer).2 = text.clone(), cx) {
                        let shown = field_prompt(&text, &default).to_string();
                        field.update(cx, |s, cx| s.set_value(shown, window, cx));
                        this.notice("Saved the prompt", cx);
                    }
                },
            ));
            let default = self.config.prompt(kind.prompt_kind());
            let changed = !rule.prompt.is_empty() || prompt_field.read(cx).value().trim() != default.trim();
            let restore = changed.then(|| {
                let field = prompt_field.clone();
                let own = !rule.prompt.is_empty();
                Button::new("rule-prompt-reset").label("Restore default").ghost().small().on_click(cx.listener(
                    move |this, _, window, cx| {
                        let field = field.clone();
                        let run = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                            if own {
                                let empty = |wf: &mut Workflow| stage_fields(wf, kind, reviewer).2.clear();
                                if !this.change_workflow(empty, cx) {
                                    return;
                                }
                                this.notice("Restored the default prompt", cx);
                            }
                            let default = this.config.prompt(kind.prompt_kind()).to_string();
                            field.update(cx, |s, cx| s.set_value(default, window, cx));
                            cx.notify();
                        };
                        if !own {
                            return run(this, window, cx);
                        }
                        let note = "The text of the project goes away. You cannot undo this.";
                        this.ask_delete("Restore the default prompt?", note, "Restore", run, window, cx);
                    },
                ))
            });
            prompt = prompt.child(Textarea::new(&prompt_field)).child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().min_w_0().text_xs().text_color(cx.theme().muted_foreground).child(
                        "{ref} is the card. {project_instructions} is the instructions from the Project \
                                 page; it disappears when they are empty. {moves} is the moves that the agent can do with the \
                                 settings of the project. The default text is the one of Settings → Prompts.",
                    ))
                    .children(restore)
                    .child(save),
            );
        }
        items.push(prompt.into_any_element());

        let accent = theme::hex(theme::ACCENT);
        let confirm = self.workflow_form.confirm.filter(|(k, _)| *k == kind).map(|(_, count)| {
            let buttons = h_flex()
                .gap_2()
                .child(Button::new("rule-confirm").label("Turn on").primary().small().on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.workflow_form.confirm = None;
                        this.change_workflow(|wf| wf.rule_mut(kind).enabled = true, cx);
                    },
                )))
                .child(Button::new("rule-cancel").label("Cancel").ghost().small().on_click(cx.listener(
                    |this, _, _, cx| {
                        this.workflow_form.confirm = None;
                        cx.notify();
                    },
                )));
            banner(Icon::new(stage_icon(kind)), ready_text(count), buttons, accent)
        });
        let permissions = (rule.mode == Some(RunMode::Headless))
            .then(|| {
                let own = self.workflow_form.saved.agent_rule(kind);
                let choice =
                    if own == kind { rule.choice.clone() } else { self.workflow_form.saved.rule(own).choice.clone() };
                self.permissions_banner(choice, cx)
            })
            .flatten();

        let t = cx.theme();
        v_flex()
            .rounded(t.radius_lg)
            .border_1()
            .border_color(t.border)
            .bg(t.muted.opacity(0.5))
            .overflow_hidden()
            .child(
                h_flex()
                    .gap_3()
                    .px_3()
                    .py_2p5()
                    .border_b_1()
                    .border_color(t.border)
                    .child(
                        div()
                            .size(px(30.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(8.))
                            .bg(accent.opacity(0.14))
                            .child(Icon::new(stage_icon(kind)).small().text_color(accent)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(stage_name(kind)))
                            .child(div().text_xs().text_color(t.muted_foreground).child(text)),
                    )
                    .child(
                        Switch::new(("rule-on", i))
                            .checked(rule.enabled)
                            .on_click(cx.listener(move |this, on: &bool, _, cx| this.toggle_rule(kind, *on, cx))),
                    ),
            )
            .child(
                v_flex()
                    .px_3()
                    .py_1()
                    .children(confirm.map(|b| div().py_2().child(b)))
                    .child(rows(items, cx))
                    .children(permissions.map(|b| div().pb_2().child(b))),
            )
            .into_any_element()
    }

    /// The three choices of `Concurrency`, one card for each.
    fn concurrency_cards(&self, cx: &mut Context<Self>) -> AnyElement {
        let current = self.workflow_form.saved.concurrency;
        let accent = theme::hex(theme::ACCENT);
        let (border, muted, muted_fg, radius, background) = {
            let t = cx.theme();
            (t.border, t.muted, t.muted_foreground, t.radius_lg, t.background)
        };
        let options = [
            ("One at a time", Lucide::ListOrdered, Concurrency::Sequential, "The next card waits for its turn."),
            ("Same folder", Lucide::Layers, Concurrency::Parallel, "Agents can change the same files."),
            (
                "Worktrees",
                Lucide::GitBranch,
                Concurrency::Worktree,
                "Each card has its own folder and branch. It merges when the card is approved.",
            ),
        ];
        h_flex()
            .gap_2()
            .py_2()
            .items_stretch()
            .children(options.into_iter().enumerate().map(|(i, (label, icon, value, text))| {
                let picked = current == value;
                v_flex()
                    .id(("concurrency", i))
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .p_3()
                    .rounded(radius)
                    .border_1()
                    .cursor_pointer()
                    .border_color(if picked { accent } else { border })
                    .bg(if picked { accent.opacity(0.1) } else { background })
                    .when(!picked, |d| d.hover(move |d| d.bg(muted)))
                    .child(Icon::new(icon).small().text_color(if picked { accent } else { muted_fg }))
                    .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(label))
                    .child(div().text_xs().text_color(muted_fg).child(text))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.change_workflow(|wf| wf.concurrency = value, cx);
                    }))
            }))
            .into_any_element()
    }

    /// A number with "-" and "+". Each click saves.
    fn stepper(&self, stepper: Stepper, cx: &mut Context<Self>) -> AnyElement {
        let Stepper { id, label, text, field, range, disabled } = stepper;
        let value = *field(&mut self.workflow_form.saved.clone());
        let step = |name: &'static str, icon: IconName, by: i64, cx: &mut Context<Self>| {
            let range = range.clone();
            Button::new((id, usize::from(by > 0)))
                .icon(icon)
                .outline()
                .xsmall()
                .tooltip(name)
                .disabled(disabled || !range.contains(&(value + by)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let range = range.clone();
                    this.change_workflow(
                        move |wf| {
                            let number = field(wf);
                            *number = (*number + by).clamp(*range.start(), *range.end());
                        },
                        cx,
                    );
                }))
        };
        let (less, more) = (step("Less", IconName::Minus, -1, cx), step("More", IconName::Plus, 1, cx));
        let muted = cx.theme().muted_foreground;
        v_flex()
            .flex_1()
            .min_w_0()
            .gap_1p5()
            .when(disabled, |d| d.opacity(0.5))
            .child(div().text_sm().child(label))
            .child(
                h_flex()
                    .gap_2()
                    .child(less)
                    .child(
                        div()
                            .min_w(px(28.))
                            .text_center()
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(value.to_string()),
                    )
                    .child(more),
            )
            .child(div().text_xs().text_color(muted).child(text))
            .into_any_element()
    }

    pub(super) fn render_workflow_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(p) = self.edited_project() else { return div().into_any_element() };
        let wf = &self.workflow_form.saved;
        let mut groups = Vec::new();
        if p.repos.is_empty() {
            let button = Button::new("workflow-link-repo").label("Link repository folder…").outline().small();
            groups.push(banner(
                IconName::Folder.into(),
                "Agents need the folder of the repository.".into(),
                button.on_click(cx.listener(|this, _, window, cx| this.pick_repo_folder(window, cx))),
                theme::question_color(),
            ));
        }
        groups.push(self.autonomy_group(p.agents_can_finish, cx));
        groups.push(self.coordinator_group(cx));
        groups.push(self.flow_diagram(&p.key, cx));
        groups.push(self.stage_panel(cx));
        groups.push(self.routes_group(cx));

        let rounds = if wf.review_rounds == 0 {
            "The reviewer only comments."
        } else {
            "The reviewer can send a card back this many times."
        };
        let steppers = [
            Stepper {
                id: "max-parallel",
                label: "Maximum agents",
                text: "At the same time.".into(),
                field: |wf| &mut wf.max_parallel,
                range: PARALLEL_RANGE,
                disabled: wf.concurrency == Concurrency::Sequential,
            },
            Stepper {
                id: "max-runs",
                label: "Runs of a card",
                text: "Your move starts the count again.".into(),
                field: |wf| &mut wf.max_runs,
                range: RUNS_RANGE,
                disabled: false,
            },
            Stepper {
                id: "review-rounds",
                label: "Review rounds",
                text: rounds.into(),
                field: |wf| &mut wf.review_rounds,
                range: ROUNDS_RANGE,
                disabled: false,
            },
        ];
        let steppers = steppers.map(|s| self.stepper(s, cx));
        let base = (wf.concurrency == Concurrency::Worktree).then(|| {
            let current = "The current branch of the repository";
            let mut options = vec![(current.to_string(), String::new())];
            options.extend(self.workflow_form.branches.iter().map(|b| (b.clone(), b.clone())));
            let value = wf.base_branch.clone();
            let label = if value.is_empty() { current.to_string() } else { value.clone() };
            let menu = option_menu(
                "base-branch",
                Lucide::GitBranch,
                label,
                options,
                value,
                |this, branch, _, cx| {
                    this.change_workflow(|wf| wf.base_branch = branch, cx);
                },
                cx,
            );
            let text = "A new worktree starts here. A card waits until the code of its dependencies is here.";
            setting_block("Base branch", Some(text), h_flex().child(menu), cx)
        });
        let merge_options = (wf.concurrency == Concurrency::Worktree).then(|| self.merge_options(cx));
        let reserve = {
            let picker = &self.workflow_form.reserve_picker;
            picker.update(cx, |picker, cx| picker.sync(&wf.reserve, None, Some(&p.key), cx));
            let text = "Continues the work when an agent is at its usage limit. It gets the branch, the log and \
                        the notes, but not the conversation. The reserve agent of a member comes first.";
            setting_block("Reserve agent", Some(text), picker.clone(), cx)
        };
        let escalation = {
            let picker = &self.workflow_form.escalation_picker;
            picker.update(cx, |picker, cx| picker.sync(&wf.escalation, None, Some(&p.key), cx));
            let mut controls = v_flex().gap_2().child(picker.clone());
            if !wf.escalation.agent.is_empty() {
                let n = wf.escalation_rounds;
                let requests = if n == 1 { "request" } else { "requests" };
                controls = controls.child(
                    self.stepper(
                        Stepper {
                            id: "escalation-rounds",
                            label: "Requests for changes",
                            text: format!(
                                "After {n} {requests} for changes, this agent starts work in a new conversation."
                            )
                            .into(),
                            field: |wf| &mut wf.escalation_rounds,
                            range: ESCALATION_ROUNDS_RANGE,
                            disabled: false,
                        },
                        cx,
                    ),
                );
                if n > wf.review_rounds {
                    controls =
                        controls.child(div().text_xs().text_color(theme::question_color()).child(
                            "The escalation agent cannot start. The card stops at the review round limit first.",
                        ));
                }
            }
            setting_block("Escalation agent", None, controls, cx)
        };
        let limits = rows(
            [
                Some(self.concurrency_cards(cx)),
                base,
                merge_options,
                Some(h_flex().gap_4().py_3().items_start().children(steppers).into_any_element()),
                Some(reserve),
                Some(escalation),
            ]
            .into_iter()
            .flatten(),
            cx,
        );
        groups.push(settings_group(Icon::new(Lucide::Gauge), "Limits", limits, cx));
        groups.push(self.draft_review_group(&p.key, cx));
        page(groups)
    }

    /// The method of the merge and the deletion of the branch after it.
    fn merge_options(&self, cx: &mut Context<Self>) -> AnyElement {
        let wf = &self.workflow_form.saved;
        let names = [(MergeKind::Merge, "Merge commit"), (MergeKind::Squash, "Squash")];
        let name = names.iter().find(|(kind, _)| *kind == wf.merge_kind).map_or("", |(_, name)| name);
        let method = option_menu(
            "merge-method",
            Lucide::GitMerge,
            name.into(),
            names.map(|(kind, name)| (name.to_string(), kind.as_str().to_string())).into(),
            wf.merge_kind.as_str().into(),
            |this, value, _, cx| {
                let squash = value == MergeKind::Squash.as_str();
                let kind = if squash { MergeKind::Squash } else { MergeKind::Merge };
                this.change_workflow(|wf| wf.merge_kind = kind, cx);
            },
            cx,
        );
        let delete =
            Switch::new("delete-branch").checked(wf.delete_branch).on_click(cx.listener(|this, on: &bool, _, cx| {
                let on = *on;
                this.change_workflow(|wf| wf.delete_branch = on, cx);
            }));
        let method_text = "The first value of the merge dialog, and the method of an automatic merge.";
        let delete_text = "Deletes the branch of the card or the plan when its worktree closes. You can change it \
                           for one merge.";
        v_flex()
            .child(setting_row("Merge method", Some(method_text), method, cx))
            .child(setting_row("Delete the branch after the merge", Some(delete_text), delete, cx))
            .into_any_element()
    }

    /// The automatic review of the drafts of the plans.
    fn draft_review_group(&self, project: &str, cx: &mut Context<Self>) -> AnyElement {
        let wf = &self.workflow_form.saved;
        let switch =
            Switch::new("draft-review").checked(wf.draft_review).on_click(cx.listener(|this, on: &bool, _, cx| {
                let on = *on;
                this.change_workflow(|wf| wf.draft_review = on, cx);
            }));
        let text = "The first value for a new plan. An agent reviews the first draft, and the planner answers, \
                    before you see it.";
        let mut items = vec![setting_row("Review the draft with an agent", Some(text), switch, cx)];
        if wf.draft_review {
            let picker = &self.workflow_form.draft_picker;
            picker.update(cx, |p, _| p.sync(project, wf, Some(&wf.draft_reviewer)));
            items.push(setting_block("Reviewer", None, picker.clone(), cx));
            let rounds = Stepper {
                id: "draft-rounds",
                label: "Rounds",
                text: "The most reviews of one draft.".into(),
                field: |wf| &mut wf.draft_review_rounds,
                range: DRAFT_ROUNDS_RANGE,
                disabled: false,
            };
            items.push(h_flex().py_3().child(self.stepper(rounds, cx)).into_any_element());
        }
        settings_group(Icon::new(Lucide::ListOrdered), "Plans", rows(items, cx), cx)
    }
}

/// The question before a change that starts agents.
fn ready_text(count: usize) -> String {
    let cards = if count == 1 { "1 card is".to_string() } else { format!("{count} cards are") };
    format!("{cards} ready and will start agents now.")
}

/// One number of the limits.
struct Stepper {
    id: &'static str,
    label: &'static str,
    text: SharedString,
    field: fn(&mut Workflow) -> &mut i64,
    range: RangeInclusive<i64>,
    disabled: bool,
}

/// A line of text on a color, with its action on the right.
pub(in crate::app) fn banner(icon: Icon, text: String, action: impl IntoElement, color: Hsla) -> AnyElement {
    h_flex()
        .gap_3()
        .px_3()
        .py_2()
        .rounded(px(8.))
        .border_1()
        .border_color(color.opacity(0.35))
        .bg(color.opacity(0.1))
        .child(icon.small().text_color(color))
        .child(div().flex_1().min_w_0().text_sm().child(text))
        .child(div().flex_none().child(action))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_with_no_text_of_the_project_shows_the_default() {
        assert_eq!(field_prompt("", "Default"), "Default");
        assert_eq!(field_prompt("Own", "Default"), "Own");
    }

    #[test]
    fn the_default_saves_as_empty() {
        assert_eq!(stored_prompt("Default\n", "Default"), "");
        assert_eq!(stored_prompt("  ", "Default"), "");
        assert_eq!(stored_prompt("Own\n", "Default"), "Own");
    }

    #[test]
    fn only_a_field_with_no_text_and_no_edit_follows_a_new_default() {
        assert!(follows_default("", "Old", "Old"));
        assert!(!follows_default("", "Old and an edit", "Old"));
        assert!(!follows_default("Own", "Own", "Old"));
    }
}
