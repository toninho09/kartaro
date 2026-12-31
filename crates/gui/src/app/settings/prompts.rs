//! The Prompts page of Settings: the default prompts and the prompt of each agent.
//! Doc: docs/gui/settings/agents.md

use gpui::prelude::*;
use gpui::{AnyElement, Context, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputState, Textarea, TextareaState};
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::prompts::PromptKind;

use super::agents::name_cell;
use super::{differs, hint, page, rows, settings_group};
use crate::app::KartaroApp;

/// The name of a prompt and the text that tells when Kartaro uses it.
fn describe(kind: PromptKind) -> (&'static str, &'static str) {
    match kind {
        PromptKind::Task => ("Work on a card", "For \"Run agent\" and \"Copy prompt for\". {ref} is the card."),
        PromptKind::Work => ("Author", "For a new card in Todo. {ref} is the card."),
        PromptKind::Changes => ("Changes", "For a card that comes back from Review. {ref} is the card."),
        PromptKind::Review => (
            "Reviewer",
            "For a card in Review. {ref} is the card. The agent must call review_task to give its verdict.",
        ),
        PromptKind::Resume => (
            "Start over",
            "Goes after the prompt when an agent starts again on a card with a new conversation. {ref} is the card.",
        ),
        PromptKind::Continue => {
            ("Continue", "For an agent that continues its conversation after a stop or an answer. {ref} is the card.")
        }
        PromptKind::DraftReview => (
            "Review a plan",
            "For the agent that reviews the draft of a plan. {plan} is the number of the plan, {goal} is your goal. The agent must call review_plan.",
        ),
        PromptKind::PlanContinue => (
            "Continue a plan",
            "For an agent that continues its conversation before it sent a plan. {plan} is the number of the plan.",
        ),
        PromptKind::PlanChanges => (
            "Changes to a plan",
            "For \"Ask for changes\" on the page of a plan. {plan} is the number of the plan. The agent must call get_plan and propose_plan.",
        ),
        PromptKind::Plan => (
            "Plan with agent",
            "{goal} is your goal, {plan} is the number of the plan, {project} is the project. The agent must call propose_plan.",
        ),
        PromptKind::Coordinator => (
            "Coordinator",
            "For the agent of the autonomous mode, at the start of each conversation. {project} is the project. The options, the notes and the state of the board come after it.",
        ),
    }
}

impl KartaroApp {
    pub(super) fn render_prompts_page(&self, cx: &mut Context<Self>) -> AnyElement {
        use PromptKind::*;
        let general = self.prompt_rows(&[Task], cx);
        let workflow = self.prompt_rows(&[Work, Changes, Review, Resume, Continue], cx);
        let plan = self.prompt_rows(&[Plan, DraftReview, PlanChanges, PlanContinue, Coordinator], cx);
        let mut groups = vec![
            self.render_restore_prompts(cx),
            hint(
                "{project_instructions} becomes the instructions from the Project page of the project; it disappears when they are empty.",
                cx,
            ),
            hint(
                "{moves} becomes the moves that the agent can do, with the settings of the project. Only for \"Author\", \"Changes\", \"Reviewer\" and \"Continue\".",
                cx,
            ),
            settings_group(IconName::Bot.into(), "Cards", general, cx),
            settings_group(
                Icon::new(Lucide::Workflow),
                "Workflow",
                v_flex()
                    .child(hint("A project can have its own text in its Workflow page. That text wins.", cx))
                    .child(workflow),
                cx,
            ),
            settings_group(Icon::new(Lucide::ListOrdered), "Plans", plan, cx),
        ];
        if !self.prompt_inputs.is_empty() {
            let mut agents = vec![hint("A text for one agent, in place of \"Work on a card\". {ref} is the card.", cx)];
            for (i, (agent, input)) in self.prompt_inputs.iter().enumerate() {
                let name = agent.clone();
                agents.push(
                    h_flex()
                        .gap_2()
                        .py_1p5()
                        .items_center()
                        .child(name_cell(agent.clone()))
                        .child(div().flex_1().min_w_0().child(Input::new(input)))
                        .child(
                            Button::new(("save-agent-prompt", i))
                                .label("Save")
                                .outline()
                                .small()
                                .on_click(cx.listener(move |this, _, _, cx| this.save_agent_prompt(i, &name, cx))),
                        )
                        .into_any_element(),
                );
            }
            groups.push(settings_group(Icon::new(Lucide::MessageSquare), "For one agent", rows(agents, cx), cx));
        }
        page(groups)
    }

    /// "Restore all defaults" at the top of the page. It asks first, because the texts of the user go away.
    fn render_restore_prompts(&self, cx: &mut Context<Self>) -> AnyElement {
        let text = "The texts that Kartaro gives to the agents.";
        let restore = Button::new("restore-prompts").label("Restore all defaults…").outline().small();
        let restore = restore.on_click(cx.listener(|this, _, window, cx| {
            let note = "This deletes all your texts on this page, also the texts for one agent. The texts of the \
                        projects stay. You cannot undo this.";
            this.ask_delete("Restore all the default prompts?", note, "Restore all", Self::restore_prompts, window, cx);
        }));
        h_flex()
            .gap_2()
            .child(div().flex_1().min_w_0().text_xs().text_color(cx.theme().muted_foreground).child(text))
            .child(restore)
            .into_any_element()
    }

    /// Deletes the texts of the user: the default prompts and the prompts for one agent.
    // "Restore default" asks only when the project has a saved prompt text.
    fn restore_prompts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.config.prompts.clear();
        self.config.agent_prompts.clear();
        self.save_config(cx);
        self.refresh_prompt_inputs(window, cx);
        self.refresh_rule_defaults(window, cx);
        self.notice("Restored the default prompts", cx);
        cx.notify();
    }

    fn prompt_rows(&self, kinds: &[PromptKind], cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let mut items = Vec::new();
        for &kind in kinds {
            let i = kind as usize;
            let Some(input) = self.default_prompt_inputs.get(i) else { continue };
            let (label, note) = describe(kind);
            let custom = self.config.prompts.contains_key(kind.as_str());
            let row = v_flex()
                .gap_1p5()
                .py_2()
                .child(
                    h_flex()
                        .gap_2()
                        .child(div().text_sm().child(label))
                        .when(custom, |d| d.child(div().text_xs().text_color(muted).child("Your text"))),
                )
                .child(Textarea::new(input))
                .child(
                    h_flex()
                        .gap_2()
                        .child(div().flex_1().min_w_0().text_xs().text_color(muted).child(note))
                        .child(Button::new(("reset-prompt", i)).label("Restore default").ghost().small().on_click(
                            cx.listener(move |this, _, window, cx| {
                                let run = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                                    this.save_default_prompt(kind, "", window, cx)
                                };
                                if !custom {
                                    return run(this, window, cx);
                                }
                                let heading = format!("Restore the default of \u{201c}{label}\u{201d}?");
                                let note = "Your text goes away. You cannot undo this.";
                                this.ask_delete(heading, note, "Restore", run, window, cx);
                            }),
                        ))
                        .child(Button::new(("save-prompt", i)).label("Save").outline().small().on_click(cx.listener(
                            move |this, _, window, cx| {
                                let text = this.default_prompt_inputs[i].read(cx).value().to_string();
                                this.save_default_prompt(kind, &text, window, cx);
                            },
                        ))),
                );
            items.push(row.into_any_element());
        }
        rows(items, cx)
    }

    /// Saves a default prompt in `config.toml`. An empty text gives the text of Kartaro again.
    fn save_default_prompt(&mut self, kind: PromptKind, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(e) = self.config.set_prompt(kind, text) {
            return self.error(e.to_string(), cx);
        }
        self.save_config(cx);
        let restore = text.trim().is_empty();
        let text = self.config.prompt(kind).to_string();
        self.default_prompt_inputs[kind as usize].update(cx, |s, cx| s.set_value(text, window, cx));
        self.refresh_rule_defaults(window, cx);
        self.notice(if restore { "Restored the default prompt" } else { "Saved the prompt" }, cx);
        cx.notify();
    }

    /// `true` when a text of the page Prompts is not saved.
    pub(super) fn prompts_have_changes(&self, cx: &gpui::App) -> bool {
        let own = |agent: &str| self.config.agent_prompts.get(agent).map_or("", String::as_str);
        PromptKind::ALL
            .iter()
            .zip(&self.default_prompt_inputs)
            .any(|(kind, input)| input.read(cx).value().trim() != self.config.prompt(*kind).trim())
            || self.prompt_inputs.iter().any(|(agent, input)| differs(input, own(agent), cx))
    }

    /// Loads the fields: the default prompts, and one prompt for each agent of the board.
    pub(in crate::app) fn refresh_prompt_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.default_prompt_inputs = PromptKind::ALL
            .map(|kind| {
                let text = self.config.prompt(kind).to_string();
                cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 12).default_value(text))
            })
            .into();
        self.prompt_inputs = self
            .agent_names
            .iter()
            .map(|agent| {
                let text = self.config.agent_prompts.get(agent).cloned().unwrap_or_default();
                let input = cx.new(|cx| {
                    InputState::new(window, cx).placeholder("The text of \"Work on a card\"").default_value(text)
                });
                (agent.clone(), input)
            })
            .collect();
    }

    /// Saves the prompt of the agent at `index` in `config.toml`.
    fn save_agent_prompt(&mut self, index: usize, agent: &str, cx: &mut Context<Self>) {
        let Some((_, input)) = self.prompt_inputs.get(index) else { return };
        let text = input.read(cx).value().trim().to_string();
        if text.is_empty() {
            self.config.agent_prompts.remove(agent);
        } else {
            self.config.agent_prompts.insert(agent.to_string(), text);
        }
        self.save_config(cx);
        self.notice("Saved the prompt", cx);
        cx.notify();
    }
}
