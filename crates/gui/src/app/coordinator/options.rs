//! The options of the autonomous mode: in Settings → Workflow, and in the dialog that turns it on.
//! Doc: docs/gui/agents/coordinator.md

use std::ops::RangeInclusive;

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::switch::Switch;
use gpui_component::{ActiveTheme, Disableable, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::config::RunMode;
use kartaro_core::journal::OrLog;
use kartaro_core::{
    Actor, AgentChoice, AllowedModel, CONTEXT_RANGE, ChangeApproval, CoordinatorSettings, PlanApproval, QuestionPolicy,
    STEERS_RANGE, TeamPolicy,
};

use crate::app::merge::option_menu;
use crate::app::settings::{banner, hint, rows, setting_block, setting_row, settings_group};
use crate::app::{AgentMenu, AgentPicked, AgentPicker, KartaroApp};
use crate::theme;
use crate::theme::px;
use gpui_component::input::{InputState, TextareaState};

use super::CoordinatorView;

impl CoordinatorView {
    pub(in crate::app) fn new(window: &mut Window, cx: &mut Context<KartaroApp>) -> Self {
        let agent = AgentPicker::new(AgentMenu::Agents, window, cx);
        cx.subscribe_in(&agent, window, |this, _, AgentPicked(choice), _, cx| {
            let choice = choice.clone();
            this.change_coordinator(|s| s.agent = choice, cx);
        })
        .detach();
        let limit = |window: &mut Window, cx: &mut Context<KartaroApp>| {
            cx.new(|cx| InputState::new(window, cx).placeholder("No limit"))
        };
        Self {
            status: None,
            project: None,
            tab: Default::default(),
            wait: false,
            notes: Vec::new(),
            decisions: Vec::new(),
            new_note: cx
                .new(|cx| TextareaState::new(window, cx).auto_grow(2, 8).placeholder("A note for the coordinator.")),
            editing: None,
            note_text: cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 8)),
            blocked: None,
            missing: Vec::new(),
            agent,
            model: AgentPicker::of_models(window, cx),
            cost: limit(window, cx),
            tokens: limit(window, cx),
            start: None,
        }
    }
}

/// A number with "-" and "+".
struct Number {
    id: &'static str,
    value: i64,
    unit: &'static str,
    step: i64,
    range: RangeInclusive<i64>,
    set: fn(&mut CoordinatorSettings, i64),
}

impl KartaroApp {
    /// Reads what the page Workflow shows about the mode of the edited project.
    pub(in crate::app) fn reload_coordinator_options(&mut self) {
        let Some(key) = self.edited_project().map(|p| p.key.clone()) else { return };
        // With no agent, the check is only of the folder.
        let blocked = self.svc.check_coordinator_start(&key, &CoordinatorSettings::default());
        self.coordinator.blocked = blocked.err().map(|e| e.to_string());
        self.coordinator.missing =
            self.svc.coordinator_missing(&key).or_log("read.coordinator_missing").unwrap_or_default();
    }

    /// Puts the first values in the row of a new permitted model.
    pub(in crate::app) fn reset_coordinator_model(&mut self, cx: &mut Context<Self>) {
        let project = self.coordinator_key();
        let choice = AgentChoice::of(self.config.default_agent());
        self.coordinator.model.update(cx, |p, cx| p.sync(&choice, Some(RunMode::Kartaro), project.as_deref(), cx));
    }

    /// The project of the open dialog, or the one of the settings.
    fn coordinator_key(&self) -> Option<String> {
        let start = self.coordinator.start.as_ref().map(|f| f.project.clone());
        start.or_else(|| self.edited_project().map(|p| p.key.clone()))
    }

    /// Changes the options in the open dialog, or saves them in the edited project.
    pub(super) fn change_coordinator(
        &mut self,
        change: impl FnOnce(&mut CoordinatorSettings),
        cx: &mut Context<Self>,
    ) -> bool {
        let done = if let Some(form) = &mut self.coordinator.start {
            let mut settings = form.settings.clone();
            change(&mut settings);
            match settings.checked() {
                Ok(settings) => {
                    form.settings = settings;
                    true
                }
                Err(e) => {
                    self.error(e.to_string(), cx);
                    false
                }
            }
        } else {
            let Some(key) = self.edited_project().map(|p| p.key.clone()) else { return false };
            self.write(cx, |svc| {
                let mut settings = svc.project(&key)?.coordinator;
                change(&mut settings);
                svc.set_coordinator(&Actor::Human, &key, settings)
            })
        };
        cx.notify();
        done
    }

    /// The group "Autonomous mode" of the page Workflow.
    pub(in crate::app) fn coordinator_group(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(p) = self.edited_project() else { return div().into_any_element() };
        let (key, settings) = (p.key.clone(), p.coordinator.clone());
        let blocked = self.coordinator.blocked.clone().filter(|_| !settings.on);
        let project = key.clone();
        let switch = Switch::new("coordinator-on").checked(settings.on).disabled(blocked.is_some()).on_click(
            cx.listener(move |this, on: &bool, window, cx| {
                if *on {
                    this.open_coordinator_start(&project, window, cx);
                } else {
                    this.turn_coordinator_off(&project, cx);
                }
            }),
        );
        let text = "You talk to one agent, the coordinator. It makes the team and the plans, approves them, answers \
                    the cards and follows the work.";
        let mut items = vec![setting_row("A coordinator controls the project", Some(text), switch, cx)];
        if let Some(why) = blocked {
            items.push(hint(format!("Not possible now: {why}."), cx));
        }
        if settings.on {
            items.extend(self.coordinator_agents(&key, &settings, cx));
            items.extend(self.coordinator_rules(&settings, cx));
        }
        let mut group = v_flex().gap_2();
        if !self.coordinator.missing.is_empty() {
            let text = format!(
                "The coordinator cannot approve plans. The workflow does not have: {}.",
                self.coordinator.missing.join(", ")
            );
            group = group.child(banner(IconName::TriangleAlert.into(), text, div(), theme::question_color()));
        }
        group.child(settings_group(Icon::new(IconName::Bot), "Autonomous mode", rows(items, cx), cx)).into_any_element()
    }

    /// The agent of the coordinator, the models that it can select, and its reserve agent.
    pub(super) fn coordinator_agents(
        &self,
        project: &str,
        settings: &CoordinatorSettings,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let muted = cx.theme().muted_foreground;
        let picker = self.coordinator.agent.clone();
        picker.update(cx, |p, cx| p.sync(&settings.agent, Some(RunMode::Acp), Some(project), cx));
        let agent = "It works in a conversation. A change starts with the next context.";
        let mut list = v_flex().gap_1p5();
        for (i, model) in settings.models.iter().enumerate() {
            let effort = match model.effort.as_str() {
                "" => "any effort".to_string(),
                effort => format!("effort {effort}"),
            };
            let remove = Button::new(("coordinator-model-remove", i)).icon(IconName::Close).ghost().xsmall();
            let remove = remove.tooltip("Remove").on_click(cx.listener(move |this, _, _, cx| {
                this.change_coordinator(
                    |s| {
                        let gone = s.models.remove(i);
                        // The reserve agent must be in the list.
                        if gone.is(&s.reserve) {
                            s.reserve = AgentChoice::default();
                        }
                    },
                    cx,
                );
            }));
            list = list.child(
                h_flex()
                    .gap_2()
                    .text_sm()
                    .child(div().flex_none().child(format!("{} · {}", self.agent_label(&model.agent), model.model)))
                    .child(div().flex_1().min_w_0().truncate().text_xs().text_color(muted).child(effort))
                    .child(remove),
            );
        }
        if settings.models.is_empty() {
            let text = "No model: the coordinator cannot make members or put them on cards.";
            list = list.child(div().text_xs().text_color(muted).child(text));
        }
        let add = Button::new("coordinator-model-add").label("Add").outline().small();
        let add = add.debug_selector(|| "coordinator-model-add".into());
        let add = add.on_click(cx.listener(|this, _, _, cx| {
            // The fields show the defaults of Settings: the row gets them too. The fields keep their values, so
            // the same model with another effort needs one change only.
            let choice = this.config.resolve(this.coordinator.model.read(cx).choice.clone(), RunMode::Kartaro);
            let model = AllowedModel { agent: choice.agent, model: choice.model, effort: choice.effort };
            this.change_coordinator(|s| s.models.push(model), cx);
        }));
        let model = div().flex_1().min_w_0().child(self.coordinator.model.clone());
        list = list.child(h_flex().gap_2().child(model).child(add));
        let models = "The coordinator selects only these for the team, the plans and the cards. To permit more than \
                      one effort of a model, add one row for each. Your own choices in the workflow do not change.";
        let none = "None: wait for the reset".to_string();
        let mut options = vec![(none.clone(), String::new())];
        options.extend(settings.models.iter().enumerate().map(|(i, m)| (m.text(), i.to_string())));
        let reserve = &settings.reserve;
        let current = settings.models.iter().position(|m| m.is(reserve));
        let label = current.map_or(none, |i| settings.models[i].text());
        let current = current.map(|i| i.to_string()).unwrap_or_default();
        let menu = option_menu(
            "coordinator-reserve",
            Lucide::RefreshCw,
            label,
            options,
            current,
            |this, value, _, cx| {
                this.change_coordinator(
                    |s| {
                        let model = value.parse().ok().and_then(|i: usize| s.models.get(i));
                        s.reserve = model.map_or_else(AgentChoice::default, |m| AgentChoice {
                            model: m.model.clone(),
                            effort: m.effort.clone(),
                            ..AgentChoice::of(m.agent.clone())
                        });
                    },
                    cx,
                );
            },
            cx,
        );
        let reserve = "Continues as the coordinator while its agent is at the usage limit.";
        vec![
            setting_block("Agent of the coordinator", Some(agent), picker, cx),
            setting_block("Permitted models", Some(models), list, cx),
            setting_row("Reserve agent", Some(reserve), menu, cx),
        ]
    }

    /// What the coordinator decides with no human.
    pub(super) fn coordinator_rules(&self, s: &CoordinatorSettings, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let plans = [
            (PlanApproval::Reviewed, "After the reviewer approves"),
            (PlanApproval::Alone, "The coordinator alone"),
            (PlanApproval::Human, "Always you"),
        ];
        let changes = [
            (ChangeApproval::Others, "Its own go to the reviewer"),
            (ChangeApproval::All, "The coordinator decides all"),
            (ChangeApproval::Human, "Always you"),
        ];
        let questions = [
            (QuestionPolicy::Known, "New business rules go to you"),
            (QuestionPolicy::All, "The coordinator answers all"),
            (QuestionPolicy::Human, "Always you"),
        ];
        let team = [
            (TeamPolicy::Edit, "Creates and edits members"),
            (TeamPolicy::Full, "Full control"),
            (TeamPolicy::Suggest, "You confirm each change"),
        ];
        let switch = |id, on: bool, set: fn(&mut CoordinatorSettings, bool), cx: &mut Context<Self>| {
            Switch::new(id).checked(on).on_click(cx.listener(move |this, on: &bool, _, cx| {
                let on = *on;
                this.change_coordinator(|s| set(s, on), cx);
            }))
        };
        let merge = switch("coordinator-merge", s.auto_merge, |s, on| s.auto_merge = on, cx);
        let backlog = switch("coordinator-backlog", s.backlog, |s, on| s.backlog = on, cx);
        let memory = switch("coordinator-memory", s.write_memory, |s, on| s.write_memory = on, cx);
        let keep = switch("coordinator-keep", s.keep_conversation, |s, on| s.keep_conversation = on, cx);
        let keep = div().debug_selector(|| "coordinator-keep".into()).child(keep);
        let steers = Number {
            id: "coordinator-steers",
            value: s.max_steers,
            unit: "",
            step: 1,
            range: STEERS_RANGE,
            set: |s, n| s.max_steers = n,
        };
        let context = Number {
            id: "coordinator-context",
            value: s.context_limit,
            unit: "%",
            step: 5,
            range: CONTEXT_RANGE,
            set: |s, n| s.context_limit = n,
        };
        let (steers, context) = (self.coordinator_number(steers, cx), self.coordinator_number(context, cx));
        let plans = self.policy("coordinator-plans", &plans, s.plans, |s, v| s.plans = v, cx);
        let changes = self.policy("coordinator-changes", &changes, s.changes, |s, v| s.changes = v, cx);
        let questions = self.policy("coordinator-questions", &questions, s.questions, |s, v| s.questions = v, cx);
        let team = self.policy("coordinator-team", &team, s.team, |s, v| s.team = v, cx);
        let row = |label: &'static str, text: &'static str, control: AnyElement, cx: &gpui::App| {
            setting_row(label, Some(text), control, cx)
        };
        vec![
            row("Approve a plan", "The approval creates the cards.", plans, cx),
            row("Change an approved plan", "The proposals of the agents to change the cards.", changes, cx),
            row("Answer the cards", "The questions of the agents that work.", questions, cx),
            row("Change the team", "It never archives a member that you made, except with full control.", team, cx),
            row(
                "Merge into the base branch without you",
                "Off: each plan, and each card with no plan, waits for your merge.",
                merge.into_any_element(),
                cx,
            ),
            row("New starts of a stopped card", "Then the card waits for you.", steers, cx),
            row("Start work from the Backlog", "Off: it does only what you ask for.", backlog.into_any_element(), cx),
            row(
                "Write the memory of the project",
                "Off: it suggests notes, and you accept them.",
                memory.into_any_element(),
                cx,
            ),
            row(
                "Keep the same conversation",
                "On: only you start a new conversation. After an error or a usage limit, the coordinator waits and \
                 continues in the same one. The reserve agent and the limit below have no effect.",
                keep.into_any_element(),
                cx,
            ),
            row(
                "New context at",
                "The coordinator writes its notes, then continues in a new conversation. 0% is off.",
                context,
                cx,
            ),
        ]
    }

    /// A menu with the values of one rule.
    fn policy<T: Copy + PartialEq + 'static>(
        &self,
        id: &'static str,
        options: &[(T, &'static str)],
        current: T,
        set: fn(&mut CoordinatorSettings, T),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let index = options.iter().position(|(value, _)| *value == current).unwrap_or_default();
        let values: Vec<T> = options.iter().map(|(value, _)| *value).collect();
        let labels = options.iter().enumerate().map(|(i, (_, label))| (label.to_string(), i.to_string())).collect();
        option_menu(
            id,
            Lucide::SlidersHorizontal,
            options[index].1.to_string(),
            labels,
            index.to_string(),
            move |this, picked, _, cx| {
                if let Some(value) = picked.parse().ok().and_then(|i: usize| values.get(i).copied()) {
                    this.change_coordinator(|s| set(s, value), cx);
                }
            },
            cx,
        )
    }

    fn coordinator_number(&self, number: Number, cx: &mut Context<Self>) -> AnyElement {
        let Number { id, value, unit, step, range, set } = number;
        let button = |icon: IconName, by: i64, cx: &mut Context<Self>| {
            let next = (value + by).clamp(*range.start(), *range.end());
            Button::new((id, usize::from(by > 0)))
                .icon(icon)
                .outline()
                .xsmall()
                .tooltip(if by > 0 { "More" } else { "Less" })
                .disabled(next == value)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.change_coordinator(|s| set(s, next), cx);
                }))
        };
        let (less, more) = (button(IconName::Minus, -step, cx), button(IconName::Plus, step, cx));
        let text = div().min_w(px(36.)).text_center().text_sm().font_weight(FontWeight::SEMIBOLD);
        h_flex().gap_2().child(less).child(text.child(format!("{value}{unit}"))).child(more).into_any_element()
    }
}
