//! The page Workflow of the project settings (P-32, G-103).

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputState};
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use gpui_component::switch::Switch;
use gpui_component::{Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::{Actor, Concurrency, RuleKind, Workflow};

use super::{choice, hint, page, rows, setting_block, setting_row, settings_group};
use crate::app::KartaroApp;
use crate::theme::px;

/// The state of the page.
pub(in crate::app) struct WorkflowForm {
    /// The saved workflow of the edited project. The reload of Settings reads it.
    pub saved: Workflow,
    /// The prompt of each rule, in the order of `RuleKind::ALL`.
    prompts: [Entity<InputState>; 3],
    parallel: Entity<InputState>,
    max_runs: Entity<InputState>,
    rounds: Entity<InputState>,
    /// The rule to turn on and the number of its cards. The user must confirm it.
    confirm: Option<(RuleKind, usize)>,
}

impl WorkflowForm {
    pub fn new(window: &mut Window, cx: &mut Context<KartaroApp>) -> Self {
        let mut input = |text: &'static str| cx.new(|cx| InputState::new(window, cx).placeholder(text));
        Self {
            saved: Workflow::default(),
            prompts: RuleKind::ALL.map(|kind| input(kind.default_prompt())),
            parallel: input("2"),
            max_runs: input("5"),
            rounds: input("0"),
            confirm: None,
        }
    }
}

fn index(kind: RuleKind) -> usize {
    RuleKind::ALL.iter().position(|k| *k == kind).unwrap_or(0)
}

impl KartaroApp {
    /// Reads the workflow of the edited project.
    pub(in crate::app) fn reload_workflow(&mut self) {
        let key = self.edited_project().map(|p| p.key.clone());
        self.workflow_form.saved = key.and_then(|key| self.svc.workflow(&key).ok()).unwrap_or_default();
    }

    /// Puts the saved values in the fields, when Settings opens.
    pub(in crate::app) fn refresh_workflow_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reload_workflow();
        let form = &mut self.workflow_form;
        form.confirm = None;
        let wf = &form.saved;
        let mut fields: Vec<_> =
            RuleKind::ALL.iter().map(|k| (form.prompts[index(*k)].clone(), wf.rule(*k).prompt.clone())).collect();
        fields.push((form.parallel.clone(), wf.max_parallel.to_string()));
        fields.push((form.max_runs.clone(), wf.max_runs.to_string()));
        fields.push((form.rounds.clone(), wf.review_rounds.to_string()));
        for (input, value) in fields {
            input.update(cx, |s, cx| s.set_value(value, window, cx));
        }
    }

    /// Changes the workflow of the edited project and saves it.
    fn change_workflow(&mut self, change: impl FnOnce(&mut Workflow), cx: &mut Context<Self>) -> bool {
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

    /// Turns a rule on or off. When cards are ready for it, the user confirms first.
    fn toggle_rule(&mut self, kind: RuleKind, on: bool, cx: &mut Context<Self>) {
        self.workflow_form.confirm = None;
        let Some(key) = self.edited_project().map(|p| p.key.clone()) else { return };
        let count = if on { self.svc.count_rule_cards(&key, kind).unwrap_or_default() } else { 0 };
        if count > 0 {
            self.workflow_form.confirm = Some((kind, count));
            return cx.notify();
        }
        self.change_workflow(|wf| wf.rule_mut(kind).enabled = on, cx);
    }

    fn save_workflow_numbers(&mut self, cx: &mut Context<Self>) {
        let form = &self.workflow_form;
        let read = |input: &Entity<InputState>| input.read(cx).value().trim().parse::<i64>();
        let (Ok(parallel), Ok(max_runs), Ok(rounds)) = (read(&form.parallel), read(&form.max_runs), read(&form.rounds))
        else {
            return self.error("the limits must be numbers", cx);
        };
        let change = |wf: &mut Workflow| {
            (wf.max_parallel, wf.max_runs, wf.review_rounds) = (parallel, max_runs, rounds);
        };
        if self.change_workflow(change, cx) {
            self.notice("Saved the limits", cx);
        }
    }

    fn rule_group(&self, kind: RuleKind, cx: &mut Context<Self>) -> AnyElement {
        let i = index(kind);
        let rule = self.workflow_form.saved.rule(kind).clone();
        let (title, icon, text) = match kind {
            RuleKind::Work => {
                ("Card in Todo", Lucide::Play, "Starts the author when a card is in Todo and waits on no other card.")
            }
            RuleKind::Changes => {
                ("Changes requested", Lucide::Undo2, "Starts the author when a card goes from Review back to Todo.")
            }
            RuleKind::Review => (
                "Card in Review",
                Lucide::ScanSearch,
                "Starts a reviewer. Its verdict is a comment; you approve the card.",
            ),
        };
        let toggle = Switch::new(("rule-on", i))
            .checked(rule.enabled)
            .on_click(cx.listener(move |this, on: &bool, _, cx| this.toggle_rule(kind, *on, cx)));
        let mut items = vec![setting_row("Start an agent", Some(text), toggle, cx)];
        if let Some((_, count)) = self.workflow_form.confirm.filter(|(k, _)| *k == kind) {
            let cards = if count == 1 { "1 card is".to_string() } else { format!("{count} cards are") };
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
            items.push(setting_row(format!("{cards} ready and will start agents now."), None, buttons, cx));
        }

        // The agent of the rule stays in the list when it is hidden (G-104).
        let mut agents = self.config.all_agents();
        agents.retain(|(bin, _)| *bin == rule.agent || !self.config.hidden_agents.contains(bin));
        let label = agents.iter().find(|(bin, _)| *bin == rule.agent).map_or(rule.agent.clone(), |(_, n)| n.clone());
        let weak = cx.entity().downgrade();
        let current = rule.agent.clone();
        let agent =
            Button::new(("rule-agent", i)).label(label).icon(IconName::ChevronDown).outline().small().dropdown_menu(
                move |mut menu, _, _| {
                    for (bin, name) in &agents {
                        let (weak, bin) = (weak.clone(), bin.clone());
                        menu = menu.item(PopupMenuItem::new(name.clone()).checked(bin == current).on_click(
                            move |_, _, cx| {
                                let bin = bin.clone();
                                let _ = weak.update(cx, |this, cx| {
                                    this.change_workflow(|wf| wf.rule_mut(kind).agent = bin, cx);
                                });
                            },
                        ));
                    }
                    menu
                },
            );
        items.push(setting_row("Agent", None, agent, cx));

        let mode = h_flex().gap_1().children([("Terminal", false), ("Headless", true)].map(|(label, headless)| {
            choice((if headless { "rule-headless" } else { "rule-terminal" }, i), label, rule.headless == headless)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.change_workflow(|wf| wf.rule_mut(kind).headless = headless, cx);
                }))
        }));
        items.push(setting_row("Mode", Some("A terminal in Kartaro, or no window and a log file."), mode, cx));

        let prompt = h_flex()
            .gap_2()
            .child(div().flex_1().min_w_0().child(Input::new(&self.workflow_form.prompts[i])))
            .child(Button::new(("rule-prompt", i)).label("Save").outline().small().on_click(cx.listener(
                move |this, _, _, cx| {
                    let text = this.workflow_form.prompts[i].read(cx).value().to_string();
                    if this.change_workflow(|wf| wf.rule_mut(kind).prompt = text, cx) {
                        this.notice("Saved the prompt", cx);
                    }
                },
            )));
        items.push(setting_block("Prompt", Some("{ref} is the card. Empty = the default text."), prompt, cx));
        settings_group(Icon::new(icon), title, rows(items, cx), cx)
    }

    pub(super) fn render_workflow_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(p) = self.edited_project() else { return div().into_any_element() };
        let form = &self.workflow_form;
        let mut notes = v_flex().child(hint(
            "Agents start when cards move. An agent that fails does not start again alone: the card shows the reason.",
            cx,
        ));
        if p.repos.is_empty() {
            notes = notes.child(hint("Link the repository folder on the Project page first.", cx));
        }
        notes = notes.child(hint(
            "A headless agent cannot ask for permissions. Its command on the Agents page must permit file changes.",
            cx,
        ));

        let modes = [
            ("One at a time", Concurrency::Sequential),
            ("Same folder", Concurrency::Parallel),
            ("Worktrees", Concurrency::Worktree),
        ];
        let concurrency = h_flex().gap_1().children(modes.into_iter().enumerate().map(|(i, (label, value))| {
            choice(("concurrency", i), label, form.saved.concurrency == value).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.change_workflow(|wf| wf.concurrency = value, cx);
                },
            ))
        }));
        let number = |input: &Entity<InputState>| div().w(px(64.)).child(Input::new(input));
        let limits = rows(
            [
                setting_block(
                    "Agents at the same time",
                    Some(
                        "Same folder: the agents can change the same files. Worktrees: each card has its own folder and the branch kartaro/<key>-<number>; you merge the branch. The folder goes away when the card is done.",
                    ),
                    concurrency,
                    cx,
                ),
                setting_row(
                    "Maximum agents",
                    Some("For \"Same folder\" and \"Worktrees\"."),
                    number(&form.parallel),
                    cx,
                ),
                setting_row(
                    "Maximum runs of a card",
                    Some("A move by you starts the count again."),
                    number(&form.max_runs),
                    cx,
                ),
                setting_row(
                    "Automatic review rounds",
                    Some("How many times the reviewer sends a card back to the author. 0 = it only comments."),
                    number(&form.rounds),
                    cx,
                ),
                setting_row(
                    "",
                    None,
                    Button::new("save-workflow-limits")
                        .label("Save limits")
                        .outline()
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| this.save_workflow_numbers(cx))),
                    cx,
                ),
            ],
            cx,
        );
        let mut groups = vec![settings_group(Icon::new(Lucide::Workflow), "How it works", notes, cx)];
        groups.extend(RuleKind::ALL.map(|kind| self.rule_group(kind, cx)));
        groups.push(settings_group(Icon::new(Lucide::Gauge), "Limits", limits, cx));
        page(groups)
    }
}
