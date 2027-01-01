//! The dialog that turns the autonomous mode on: the options, and what changes in the project.
//! Doc: docs/gui/agents/coordinator.md

use gpui::prelude::*;
use gpui::{AnyElement, Context, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::Input;
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::config::RunMode;
use kartaro_core::{
    Actor, AgentChoice, Autonomy, ChangeApproval, CoordinatorSettings, CoordinatorSetup, PlanApproval, RuleKind,
};

use crate::app::KartaroApp;
use crate::app::dialogs::{DialogSpec, PendingDiscard};
use crate::app::settings::{Limit, banner, hint, page, rows, setting_row, settings_group};
use crate::theme;
use crate::theme::px;

const START_W: f32 = 680.;

/// The state of the dialog.
pub(super) struct StartForm {
    pub(super) project: String,
    pub(super) settings: CoordinatorSettings,
}

impl KartaroApp {
    pub(in crate::app) fn open_coordinator_start(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let back = self.settings_open;
        if !self.prepare_dialog(PendingDiscard::Coordinator(key.to_string()), window, cx) {
            return;
        }
        let read = self.svc.project(key).and_then(|p| Ok((p.coordinator, self.svc.workflow(key)?)));
        let (mut settings, workflow) = match read {
            Ok(read) => read,
            Err(e) => return self.error(e.to_string(), cx),
        };
        if settings.agent.agent.is_empty() {
            settings.agent = AgentChoice::of(self.config.default_agent());
        }
        if settings.models.is_empty() {
            settings.models = CoordinatorSettings::suggested_models(self.known_choices(key));
        }
        let spec = DialogSpec {
            width: START_W,
            title: |app, _, _| {
                let project = app.coordinator.start.as_ref().map(|f| f.project.clone()).unwrap_or_default();
                div().child(format!("Turn on the autonomous mode: {project}")).into_any_element()
            },
            body: |app, _, cx| app.render_coordinator_start(cx),
            footer: Some(|app, _, cx| app.coordinator_start_buttons(cx)),
        };
        self.open_dialog(spec, window, cx);
        self.settings_return = back;
        for (limit, value, input) in [
            (Limit::DayCost, workflow.day_cost_cents, &self.coordinator.cost),
            (Limit::DayTokens, workflow.day_tokens, &self.coordinator.tokens),
        ] {
            input.update(cx, |s, cx| s.set_value(limit.text(value), window, cx));
        }
        self.coordinator.start = Some(StartForm { project: key.to_string(), settings });
        self.reset_coordinator_model(cx);
        cx.notify();
    }

    /// The agents that the workflow and the team of a project use, with the defaults of their CLIs.
    fn known_choices(&self, key: &str) -> Vec<AgentChoice> {
        let workflow = self.svc.workflow(key).unwrap_or_default();
        let mut choices: Vec<AgentChoice> =
            RuleKind::ALL.into_iter().map(|kind| workflow.rule(kind).choice.clone()).collect();
        choices.extend(workflow.routes.iter().map(|r| r.choice.clone()));
        choices.extend([workflow.reserve, workflow.escalation]);
        choices.extend(self.team_of(key).into_iter().flat_map(|m| [m.choice.clone(), m.reserve.clone()]));
        let used = choices.into_iter().filter(|c| !c.agent.is_empty());
        used.map(|c| self.config.resolve(c, RunMode::Kartaro)).collect()
    }

    pub(in crate::app) fn close_coordinator_start(&mut self) {
        self.coordinator.start = None;
    }

    fn render_coordinator_start(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(form) = &self.coordinator.start else { return div().into_any_element() };
        let settings = &form.settings;
        let agents = self.coordinator_agents(&form.project, settings, cx);
        let rules = self.coordinator_rules(settings, cx);
        let field = |input| div().w(px(130.)).child(Input::new(input).small());
        let budget = [
            hint(
                "At a limit, no new agent starts and the coordinator does not wake up. An empty field is no limit.",
                cx,
            ),
            setting_row("Cost of a day ($)", None, field(&self.coordinator.cost), cx),
            setting_row("Tokens of a day", None, field(&self.coordinator.tokens), cx),
        ];
        let mut lines = vec![
            "Each card works in its own worktree.",
            "The preset \"Automatic\": agents write, review, approve and merge. Cards in Todo start now.",
        ];
        if settings.plans == PlanApproval::Reviewed || settings.changes == ChangeApproval::Others {
            lines.push("An agent reviews the draft of each plan, up to 3 rounds.");
        }
        let project = self.projects.iter().find(|p| p.key == form.project);
        if project.is_some_and(|p| p.paused) {
            lines.push("The project is paused now. Its agents start to work again.");
        }
        lines.push("The coordinator opens in Conversations.");
        let changes = v_flex().py_2().gap_1().children(lines.into_iter().map(|line| {
            h_flex()
                .gap_2()
                .items_start()
                .text_sm()
                .child(div().flex_none().text_color(cx.theme().muted_foreground).child("•"))
                .child(div().flex_1().min_w_0().child(line))
        }));
        let sandbox = project.is_some_and(|p| p.sandbox.on);
        let mut groups = vec![
            settings_group(Icon::new(IconName::Bot), "Coordinator", rows(agents, cx), cx),
            settings_group(Icon::new(Lucide::SlidersHorizontal), "What it decides", rows(rules, cx), cx),
            settings_group(Icon::new(Lucide::Wallet), "Budget", rows(budget, cx), cx),
            settings_group(Icon::new(Lucide::ListOrdered), "What changes in the project", changes, cx),
        ];
        if !sandbox {
            let text = "The sandbox of this project is off. An agent that runs commands can then use the Kartaro CLI as \
                        you, and pass these limits. Turn it on in the page Sandbox of the project.";
            let icon = IconName::TriangleAlert.into();
            groups.insert(0, banner(icon, text.into(), div(), theme::question_color()));
        }
        let body = div().id("coordinator-start").max_h(px(560.)).overflow_y_scroll().pr_2();
        body.child(page(groups)).into_any_element()
    }

    fn coordinator_start_buttons(&self, cx: &mut Context<Self>) -> AnyElement {
        let cancel = Button::new("coordinator-start-cancel").label("Cancel").outline().small();
        let cancel = cancel.on_click(cx.listener(|this, _, window, cx| this.close_dialog_to_settings(window, cx)));
        let start = Button::new("coordinator-start").label("Turn on").icon(IconName::Bot).primary().small();
        let start = start.debug_selector(|| "coordinator-start".into());
        let start = start.on_click(cx.listener(|this, _, window, cx| this.start_coordinator(window, cx)));
        h_flex().w_full().gap_2().justify_end().child(cancel).child(start).into_any_element()
    }

    /// Saves all in one write. The dispatcher starts the conversation.
    fn start_coordinator(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.coordinator.start else { return };
        let (key, settings) = (form.project.clone(), form.settings.clone());
        let read = |limit: Limit, input: &gpui::Entity<_>, cx: &gpui::App| {
            let input: &gpui_component::input::InputState = input.read(cx);
            limit.parse(&input.value())
        };
        let cost = read(Limit::DayCost, &self.coordinator.cost, cx);
        let tokens = read(Limit::DayTokens, &self.coordinator.tokens, cx);
        let (day_cost_cents, day_tokens) = match (cost, tokens) {
            (Ok(cost), Ok(tokens)) => (cost, tokens),
            (Err(hint), _) | (_, Err(hint)) => return self.error(hint, cx),
        };
        let author = self.svc.workflow(&key).and_then(|wf| self.svc.expand_choice(wf.work.choice));
        let author = match author {
            Ok(author) => author,
            Err(e) => return self.error(e.to_string(), cx),
        };
        let autonomy = self.config.autonomy_setup(Autonomy::Automatic, &author);
        let setup = CoordinatorSetup { settings, autonomy, draft_reviewer: None, day_cost_cents, day_tokens };
        if !self.write(cx, |svc| svc.enable_coordinator(&Actor::Human, &key, setup)) {
            return;
        }
        self.settings_return = false;
        window.close_dialog(cx);
        self.notice("The autonomous mode is on", cx);
        if self.project().is_some_and(|p| p.key == key) {
            self.show_coordinator(window, cx);
        }
    }
}
