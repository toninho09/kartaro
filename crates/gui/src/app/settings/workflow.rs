//! The page Workflow of the project settings (P-32, G-103, G-105): the diagram of `workflow_flow`,
//! the options of the selected stage, and the limits.

use std::ops::RangeInclusive;

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, FontWeight, Hsla, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Textarea, TextareaState};
use gpui_component::switch::Switch;
use gpui_component::{ActiveTheme, Disableable, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::{Actor, Concurrency, PARALLEL_RANGE, ROUNDS_RANGE, RUNS_RANGE, RuleKind, Workflow, merge};

use super::workflow_flow::{stage_icon, stage_name};
use super::{choice, page, rows, setting_block, settings_group};
use crate::app::KartaroApp;
use crate::app::merge::branch_menu;
use crate::theme;
use crate::theme::px;

/// The state of the page.
pub(in crate::app) struct WorkflowForm {
    /// The saved workflow of the edited project. The reload of Settings reads it.
    pub saved: Workflow,
    /// The prompt of each rule, in the order of `RuleKind::ALL`.
    prompts: [Entity<TextareaState>; 3],
    /// The stage of the diagram that shows its options.
    pub selected: RuleKind,
    prompt_open: bool,
    /// The branches of the repository, for the base of the worktrees.
    branches: Vec<String>,
    /// The rule to turn on and the number of its cards. The user must confirm it.
    confirm: Option<(RuleKind, usize)>,
}

impl WorkflowForm {
    pub fn new(window: &mut Window, cx: &mut Context<KartaroApp>) -> Self {
        Self {
            saved: Workflow::default(),
            prompts: RuleKind::ALL.map(|_| cx.new(|cx| TextareaState::new(window, cx))),
            selected: RuleKind::Work,
            prompt_open: false,
            branches: Vec::new(),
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
        let key = self.edited_project().map(|p| p.key.clone());
        let repo = key.and_then(|key| self.svc.repo_path(&key).ok().flatten());
        let form = &mut self.workflow_form;
        form.branches = repo.map(|repo| merge::targets(&repo)).unwrap_or_default();
        form.confirm = None;
        for kind in RuleKind::ALL {
            let value = self.workflow_form.saved.rule(kind).prompt.clone();
            self.set_rule_prompt(kind, value, window, cx);
        }
        self.select_stage(RuleKind::Work, cx);
    }

    /// Makes the prompt field of a rule. An empty field shows the default prompt.
    fn set_rule_prompt(&mut self, kind: RuleKind, value: String, window: &mut Window, cx: &mut Context<Self>) {
        let default = self.config.prompt(kind.prompt_kind()).to_string();
        self.workflow_form.prompts[index(kind)] =
            cx.new(|cx| TextareaState::new(window, cx).auto_grow(4, 12).placeholder(default).default_value(value));
    }

    /// Shows a changed default prompt in the empty prompt fields of the rules.
    pub(super) fn refresh_rule_defaults(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for kind in RuleKind::ALL {
            if self.workflow_form.prompts[index(kind)].read(cx).value().is_empty() {
                self.set_rule_prompt(kind, String::new(), window, cx);
            }
        }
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

    /// Turns a rule on or off and selects its stage. When cards are ready, the user confirms first.
    pub(super) fn toggle_rule(&mut self, kind: RuleKind, on: bool, cx: &mut Context<Self>) {
        self.workflow_form.confirm = None;
        if self.workflow_form.selected != kind {
            self.select_stage(kind, cx);
        }
        let Some(key) = self.edited_project().map(|p| p.key.clone()) else { return };
        let count = if on { self.svc.count_rule_cards(&key, kind).unwrap_or_default() } else { 0 };
        if count > 0 {
            self.workflow_form.confirm = Some((kind, count));
            return cx.notify();
        }
        self.change_workflow(|wf| wf.rule_mut(kind).enabled = on, cx);
    }

    /// The name of an agent in the UI.
    pub(super) fn agent_label(&self, bin: &str) -> String {
        self.config.all_agents().into_iter().find(|(b, _)| b == bin).map_or(bin.to_string(), |(_, name)| name)
    }

    /// The options of the selected stage.
    fn stage_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let kind = self.workflow_form.selected;
        let i = index(kind);
        let rule = self.workflow_form.saved.rule(kind).clone();
        let text = match kind {
            RuleKind::Work => {
                "Starts when a card is in Todo and waits on no other card. Writes the code and moves the card to Review."
            }
            RuleKind::Changes => {
                "Starts when a card goes from Review back to Todo. Reads the comments and changes the code."
            }
            RuleKind::Review => {
                "Starts when a card goes to Review. Reads the code and writes a comment. You approve the card."
            }
        };
        let mut items = Vec::new();

        // The agent of the rule stays in the list when it is hidden (G-104).
        let mut agents = self.config.all_agents();
        agents.retain(|(bin, _)| *bin == rule.agent || !self.config.hidden_agents.contains(bin));
        if !agents.iter().any(|(bin, _)| *bin == rule.agent) {
            agents.push((rule.agent.clone(), rule.agent.clone()));
        }
        let agent = h_flex().gap_1p5().flex_wrap().children(agents.into_iter().enumerate().map(|(n, (bin, name))| {
            choice(("rule-agent", n), name, bin == rule.agent).on_click(cx.listener(move |this, _, _, cx| {
                this.change_workflow(|wf| wf.rule_mut(kind).agent = bin.clone(), cx);
            }))
        }));
        items.push(setting_block("Agent", None, agent, cx));

        let modes = [("Terminal", Lucide::SquareTerminal, false), ("Headless", Lucide::FileText, true)];
        let mode = h_flex().gap_1p5().children(modes.into_iter().enumerate().map(|(n, (label, icon, headless))| {
            choice(("rule-mode", n), label, rule.headless == headless).icon(Icon::new(icon)).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.change_workflow(|wf| wf.rule_mut(kind).headless = headless, cx);
                },
            ))
        }));
        let where_text = if rule.headless {
            "No window. The output goes to a log file."
        } else {
            "A terminal in Kartaro. You can talk to the agent."
        };
        items.push(setting_block("Opens in", Some(where_text), mode, cx));

        let open = self.workflow_form.prompt_open;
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
            let save = Button::new("rule-prompt").label("Save").outline().small().on_click(cx.listener(
                move |this, _, _, cx| {
                    let text = this.workflow_form.prompts[i].read(cx).value().to_string();
                    if this.change_workflow(|wf| wf.rule_mut(kind).prompt = text, cx) {
                        this.notice("Saved the prompt", cx);
                    }
                },
            ));
            prompt = prompt.child(Textarea::new(&self.workflow_form.prompts[i])).child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("{ref} is the card. Empty = the text of Settings → Prompts."),
                    )
                    .child(save),
            );
        }
        items.push(prompt.into_any_element());

        let accent = theme::hex(theme::ACCENT);
        let confirm = self.workflow_form.confirm.filter(|(k, _)| *k == kind).map(|(_, count)| {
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
            banner(Icon::new(stage_icon(kind)), format!("{cards} ready and will start agents now."), buttons, accent)
        });
        let permissions = rule.headless.then(|| {
            let button = Button::new("open-agents").label("Open Agents settings").outline().small();
            banner(
                IconName::TriangleAlert.into(),
                "A headless agent cannot ask for permissions. Its command must permit file changes.".into(),
                button.on_click(cx.listener(|this, _, window, cx| this.open_settings_agents(window, cx))),
                theme::question_color(),
            )
        });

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
                "Each card has its own folder and branch. You merge it when you approve.",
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
            Button::new((id, (by + 1) as usize))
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
                            .w(px(28.))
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
                button.on_click(cx.listener(|this, _, _, cx| this.pick_repo_folder(cx))),
                theme::question_color(),
            ));
        }
        groups.push(self.flow_diagram(&p.key, cx));
        groups.push(self.stage_panel(cx));

        let rounds = if wf.review_rounds == 0 {
            "The reviewer only comments."
        } else {
            "The reviewer can send a card back this many times."
        };
        let steppers = [
            Stepper {
                id: "max-parallel",
                label: "Maximum agents",
                text: "At the same time.",
                field: |wf| &mut wf.max_parallel,
                range: PARALLEL_RANGE,
                disabled: wf.concurrency == Concurrency::Sequential,
            },
            Stepper {
                id: "max-runs",
                label: "Runs of a card",
                text: "Your move starts the count again.",
                field: |wf| &mut wf.max_runs,
                range: RUNS_RANGE,
                disabled: false,
            },
            Stepper {
                id: "review-rounds",
                label: "Review rounds",
                text: rounds,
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
            let menu = branch_menu(
                "base-branch",
                label,
                options,
                value,
                |this, branch, cx| {
                    this.change_workflow(|wf| wf.base_branch = branch, cx);
                },
                cx,
            );
            let text = "A new worktree starts here. A card waits until the code of its dependencies is here.";
            setting_block("Base branch", Some(text), h_flex().child(menu), cx)
        });
        let limits = rows(
            [
                Some(self.concurrency_cards(cx)),
                base,
                Some(h_flex().gap_4().py_3().items_start().children(steppers).into_any_element()),
            ]
            .into_iter()
            .flatten(),
            cx,
        );
        groups.push(settings_group(Icon::new(Lucide::Gauge), "Limits", limits, cx));
        page(groups)
    }
}

/// One number of the limits.
struct Stepper {
    id: &'static str,
    label: &'static str,
    text: &'static str,
    field: fn(&mut Workflow) -> &mut i64,
    range: RangeInclusive<i64>,
    disabled: bool,
}

/// A line of text on a color, with its action on the right.
fn banner(icon: Icon, text: String, action: impl IntoElement, color: Hsla) -> AnyElement {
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
