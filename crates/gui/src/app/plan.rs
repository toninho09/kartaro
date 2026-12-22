//! The plan of an agent (P-35, G-111): the goal dialog, the draft and its items in "Waiting for me".

use std::collections::HashMap;

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, FontWeight, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputState, Textarea, TextareaState};
use gpui_component::{ActiveTheme, Disableable, Icon, IconName, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::config::RunMode;
use kartaro_core::plan::{self, remove_item, swap_items};
use kartaro_core::prompts::PromptKind;
use kartaro_core::{Actor, Plan, PlanItem, PlanState, RuleKind, Status, connect, db, run};

use super::dialogs::{DialogSpec, PendingDiscard};
use super::{KartaroApp, priority_bars, section_label, split_list};
use crate::notify;
use crate::theme;
use crate::theme::px;

const GOAL_W: f32 = 520.;
const DRAFT_W: f32 = 760.;
/// The height of the draft dialog without the list of cards.
const DRAFT_REST: f32 = 330.;

/// The state of the goal dialog.
pub(super) struct GoalForm {
    project: String,
    agent: String,
    goal: Entity<TextareaState>,
}

/// The fields of the open card of the draft.
struct ItemInputs {
    title: Entity<InputState>,
    description: Entity<TextareaState>,
    tags: Entity<InputState>,
    /// One step on each line.
    steps: Entity<TextareaState>,
}

/// The state of the draft dialog.
pub(super) struct DraftForm {
    id: i64,
    project: String,
    goal: String,
    revision: i64,
    items: Vec<PlanItem>,
    /// The draft of the agent, to find the changes of the user.
    base: Vec<PlanItem>,
    open: Option<(usize, ItemInputs)>,
    status: Status,
    /// `true` when the workflow starts an agent for a card in Todo.
    starts_agents: bool,
}

/// The item in the form that the fields give back. An item with no change stays equal.
fn clean(item: &PlanItem) -> PlanItem {
    let line = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    PlanItem {
        title: line(&item.title),
        description: item.description.replace("\r\n", "\n"),
        tags: split_list(&item.tags.join(", ")),
        steps: item.steps.iter().map(|s| line(s)).filter(|s| !s.is_empty()).collect(),
        ..item.clone()
    }
}

impl ItemInputs {
    fn new(item: &PlanItem, window: &mut Window, cx: &mut Context<KartaroApp>) -> Self {
        let (title, tags) = (item.title.clone(), item.tags.join(", "));
        let (description, steps) = (item.description.clone(), item.steps.join("\n"));
        Self {
            title: cx.new(|cx| InputState::new(window, cx).default_value(title)),
            description: cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 10).default_value(description)),
            tags: cx.new(|cx| InputState::new(window, cx).placeholder("Tags, with commas").default_value(tags)),
            steps: cx.new(|cx| {
                TextareaState::new(window, cx).auto_grow(2, 8).placeholder("One step on each line").default_value(steps)
            }),
        }
    }
}

impl DraftForm {
    fn new(plan: &Plan, starts_agents: bool) -> Self {
        let items: Vec<PlanItem> = plan.items.iter().map(clean).collect();
        Self {
            id: plan.id,
            project: plan.project.clone(),
            goal: plan.goal.clone(),
            revision: plan.revision,
            base: items.clone(),
            items,
            open: None,
            status: Status::Todo,
            starts_agents,
        }
    }

    /// The cards with the text of the open fields.
    fn current(&self, cx: &gpui::App) -> Vec<PlanItem> {
        let mut items = self.items.clone();
        if let Some((i, inputs)) = &self.open
            && let Some(item) = items.get_mut(*i)
        {
            *item = clean(&PlanItem {
                title: inputs.title.read(cx).value().to_string(),
                description: inputs.description.read(cx).value().to_string(),
                tags: split_list(&inputs.tags.read(cx).value()),
                steps: inputs.steps.read(cx).value().lines().map(str::to_string).collect(),
                ..item.clone()
            });
        }
        items
    }

    fn changed(&self, cx: &gpui::App) -> bool {
        self.current(cx) != self.base
    }
}

impl KartaroApp {
    /// "Plan with agent…": asks for the goal and the agent.
    pub(super) fn open_plan_goal(&mut self, project: &str, window: &mut Window, cx: &mut Context<Self>) {
        let agents = self.config.run_agents();
        let Some((agent, _)) = agents.first().cloned() else {
            return self.error("Show an agent in Settings > Agents first", cx);
        };
        if !matches!(self.svc.repo_path(project), Ok(Some(_))) {
            return self.error("Link the repository folder first", cx);
        }
        if window.has_active_dialog(cx) && self.has_unsaved_changes(cx) {
            return self.open_discard(PendingDiscard::Close, window, cx);
        }
        let spec = DialogSpec {
            width: GOAL_W,
            title: |app, _, _| {
                let project = app.goal_form.as_ref().map(|f| f.project.clone()).unwrap_or_default();
                div().child(format!("Plan with an agent: {project}")).into_any_element()
            },
            body: |app, _, cx| app.render_plan_goal(cx),
            footer: None,
        };
        self.open_dialog(spec, window, cx);
        let goal = cx.new(|cx| {
            TextareaState::new(window, cx).auto_grow(4, 12).placeholder("What do you want to build or change?")
        });
        goal.update(cx, |s, cx| s.focus(window, cx));
        self.goal_form = Some(GoalForm { project: project.to_string(), agent, goal });
        cx.notify();
    }

    fn render_plan_goal(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(form) = &self.goal_form else { return div().into_any_element() };
        let muted = cx.theme().muted_foreground;
        let agents = h_flex().gap_1p5().flex_wrap().children(self.config.run_agents().into_iter().enumerate().map(
            |(i, (bin, name))| {
                let picked = form.agent == bin;
                Button::new(("plan-agent", i))
                    .label(name)
                    .small()
                    .when(picked, |b| b.primary())
                    .when(!picked, |b| b.outline())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(form) = &mut this.goal_form {
                            form.agent = bin.clone();
                            cx.notify();
                        }
                    }))
            },
        ));
        let note = "The agent opens in a terminal, reads the repository of the project and can ask you questions. \
                    It sends a draft. No card is created before you approve the draft.";
        v_flex()
            .gap_4()
            .py_1()
            .child(v_flex().gap_1p5().child(section_label("Goal", cx)).child(Textarea::new(&form.goal)))
            .child(v_flex().gap_1p5().child(section_label("Agent", cx)).child(agents))
            .child(div().text_xs().text_color(muted).child(note))
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("plan-cancel")
                            .label("Cancel")
                            .outline()
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.try_close_dialog(window, cx))),
                    )
                    .child(
                        Button::new("plan-start")
                            .label("Start the plan")
                            .icon(IconName::Bot)
                            .primary()
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.start_plan(window, cx))),
                    ),
            )
            .into_any_element()
    }

    fn start_plan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.goal_form else { return };
        let (project, agent, goal) = (form.project.clone(), form.agent.clone(), form.goal.read(cx).value().to_string());
        match self.try_write(cx, |svc| svc.start_plan(&Actor::Human, &project, &goal, &agent)) {
            Ok(plan) => {
                self.goal_form = None;
                window.close_dialog(cx);
                self.run_plan(&plan, window, cx);
            }
            Err(e) => self.error(e.to_string(), cx),
        }
    }

    /// Opens the agent of the plan in a terminal.
    fn run_plan(&mut self, plan: &Plan, window: &mut Window, cx: &mut Context<Self>) {
        let started = self.start_plan_agent(plan, cx);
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

    fn start_plan_agent(&mut self, plan: &Plan, cx: &mut Context<Self>) -> Result<Option<u64>, String> {
        let repo = self.svc.repo_path(&plan.project).map_err(|e| e.to_string())?;
        let repo = repo.ok_or("The repository folder does not exist.")?;
        let request = run::RunRequest {
            reference: &format!("{}-plan-{}", plan.project, plan.id),
            bin: &plan.agent,
            mode: RunMode::Kartaro,
            template: &self.config.command_for(&plan.agent, RunMode::Kartaro),
            prompt: &plan::prompt(self.config.prompt(PromptKind::Plan), plan),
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

    fn end_plan(&mut self, id: i64, reason: &str, cx: &mut Context<Self>) {
        self.write(cx, |svc| svc.fail_plan(id, reason));
    }

    /// Marks the plans whose terminal ended. At the start of the app no terminal exists, so the
    /// plans of the last run fail.
    pub(super) fn fail_stopped_plans(&mut self, cx: &mut Context<Self>) {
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
    pub(super) fn reload_plans(&mut self) {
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
    }

    /// The number of plans that wait for the user.
    pub(super) fn waiting_plans(&self) -> usize {
        self.plans.iter().filter(|p| p.state != PlanState::Planning).count()
    }

    /// The plan of a terminal, when its draft is ready.
    pub(super) fn ready_plan(&self, id: Option<i64>) -> Option<i64> {
        self.plans.iter().find(|p| Some(p.id) == id && p.state == PlanState::Ready).map(|p| p.id)
    }

    /// The plans in "Waiting for me": the drafts and the plans that failed.
    pub(super) fn render_plan_items(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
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
                        format!("A draft of {} cards waits for you.", p.items.len()),
                    )
                } else {
                    (Lucide::ListOrdered, danger, format!("The plan failed: {}", p.reason))
                };
                let goal = p.goal.lines().next().unwrap_or_default().to_string();
                let main = if ready {
                    Button::new(("plan-open", id as u64))
                        .label("Open draft")
                        .primary()
                        .on_click(cx.listener(move |this, _, window, cx| this.open_draft(id, window, cx)))
                } else {
                    Button::new(("plan-retry", id as u64)).label("Try again").on_click(cx.listener(
                        move |this, _, window, cx| match this.try_write(cx, |svc| svc.retry_plan(&Actor::Human, id)) {
                            Ok(plan) => this.run_plan(&plan, window, cx),
                            Err(e) => this.error(e.to_string(), cx),
                        },
                    ))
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

    pub(super) fn open_draft(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let plan = match self.svc.plan(id) {
            Ok(plan) => plan,
            Err(e) => return self.error(e.to_string(), cx),
        };
        if window.has_active_dialog(cx) && self.has_unsaved_changes(cx) {
            return self.open_discard(PendingDiscard::Close, window, cx);
        }
        let spec = DialogSpec {
            width: DRAFT_W,
            title: |_, _, _| div().child("Draft of the plan").into_any_element(),
            body: |app, window, cx| app.render_draft(window, cx),
            footer: None,
        };
        self.open_dialog(spec, window, cx);
        let starts = self.svc.workflow(&plan.project).is_ok_and(|wf| wf.rule(RuleKind::Work).enabled);
        self.draft = Some(DraftForm::new(&plan, starts));
        cx.notify();
    }

    /// `true` when the goal dialog has text or the user changed the draft.
    pub(super) fn plan_has_changes(&self, cx: &gpui::App) -> bool {
        self.goal_form.as_ref().is_some_and(|f| !f.goal.read(cx).value().trim().is_empty())
            || self.draft.as_ref().is_some_and(|d| d.changed(cx))
    }

    /// Changes the draft: `f` gets the cards with the text of the open fields. The fields close.
    fn edit_draft(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Vec<PlanItem>)) {
        let Some(draft) = &mut self.draft else { return };
        draft.items = draft.current(cx);
        draft.open = None;
        f(&mut draft.items);
        cx.notify();
    }

    /// Opens the fields of the card `i`, or closes them.
    fn toggle_draft_item(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let was_open = self.draft.as_ref().and_then(|d| d.open.as_ref()).is_some_and(|(open, _)| *open == i);
        self.edit_draft(cx, |_| {});
        if was_open {
            return;
        }
        let Some(item) = self.draft.as_ref().and_then(|d| d.items.get(i)).cloned() else { return };
        let inputs = ItemInputs::new(&item, window, cx);
        if let Some(draft) = &mut self.draft {
            draft.open = Some((i, inputs));
        }
    }

    /// Changes a value of the open card that is not a text field. The fields stay open.
    fn change_open_item(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut PlanItem)) {
        if let Some(draft) = &mut self.draft
            && let Some((i, _)) = &draft.open
            && let Some(item) = draft.items.get_mut(*i)
        {
            f(item);
            cx.notify();
        }
    }

    fn approve_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = &self.draft else { return };
        let (id, items, status, project) = (draft.id, draft.current(cx), draft.status, draft.project.clone());
        match self.try_write(cx, |svc| svc.approve_plan(&Actor::Human, id, &items, status)) {
            Ok(tasks) => {
                self.draft = None;
                window.close_dialog(cx);
                self.notice(format!("Created {} in {project}", cards(tasks.len())), cx);
            }
            Err(e) => self.error(e.to_string(), cx),
        }
    }

    fn render_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(draft) = &self.draft else { return div().into_any_element() };
        // The agent sent a newer draft. It replaces the draft only when the user changed nothing.
        let newer = self.plans.iter().find(|p| p.id == draft.id && p.revision > draft.revision).cloned();
        if let Some(plan) = newer.as_ref().filter(|_| !draft.changed(cx)) {
            self.draft = Some(DraftForm::new(plan, draft.starts_agents));
            return self.render_draft(window, cx);
        }
        let muted = cx.theme().muted_foreground;
        let current = draft.current(cx);
        let count = current.len();
        let id = draft.id;
        let height = (window.viewport_size().height - px(DRAFT_REST)).max(px(160.));
        let list = v_flex()
            .id("draft-items")
            .gap_2()
            .max_h(height)
            .min_h_0()
            .overflow_y_scroll()
            .children((0..count).map(|i| self.render_draft_item(i, &current, cx)));
        let new_draft = newer.map(|plan| {
            h_flex()
                .gap_2()
                .p_2()
                .rounded(cx.theme().radius)
                .bg(theme::question_color().opacity(0.12))
                .child(Icon::new(IconName::Info).small().text_color(theme::question_color()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .child("The agent sent a new draft. Your changes are still here."),
                )
                .child(Button::new("draft-newer").label("Replace my changes").outline().small().on_click(cx.listener(
                    move |this, _, _, cx| {
                        let starts = this.draft.as_ref().is_some_and(|d| d.starts_agents);
                        this.draft = Some(DraftForm::new(&plan, starts));
                        cx.notify();
                    },
                )))
        });
        let targets =
            h_flex().gap_1p5().children([Status::Todo, Status::Backlog].into_iter().enumerate().map(|(i, status)| {
                let picked = draft.status == status;
                Button::new(("draft-status", i))
                    .label(status.label())
                    .small()
                    .when(picked, |b| b.primary())
                    .when(!picked, |b| b.outline())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(draft) = &mut this.draft {
                            draft.status = status;
                            cx.notify();
                        }
                    }))
            }));
        let starts = draft.starts_agents && draft.status == Status::Todo;
        let terminal = self.terminals.iter().map(|t| t.read(cx)).find(|t| t.plan == Some(id)).map(|t| t.id);
        v_flex()
            .gap_3()
            .py_1()
            .child(div().text_sm().text_color(muted).line_clamp(2).child(format!("{}: {}", draft.project, draft.goal)))
            .children(new_draft)
            .child(list)
            .child(h_flex().gap_2().child(section_label("Create in", cx)).child(targets).when(starts, |d| {
                d.child(
                    div()
                        .text_xs()
                        .text_color(theme::question_color())
                        .child("The workflow starts agents for these cards."),
                )
            }))
            .child(
                h_flex()
                    .gap_2()
                    .child(Button::new("draft-discard").label("Discard the plan").ghost().small().on_click(
                        cx.listener(move |this, _, window, cx| {
                            if this.write(cx, |svc| svc.discard_plan(&Actor::Human, id)) {
                                this.draft = None;
                                window.close_dialog(cx);
                            }
                        }),
                    ))
                    .child(div().flex_1())
                    .children(terminal.map(|terminal| {
                        Button::new("draft-terminal")
                            .label("Ask for changes")
                            .icon(Lucide::SquareTerminal)
                            .outline()
                            .small()
                            .tooltip("Open the terminal of the agent")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                // With changes in the draft, the dialog asks first and stays open.
                                if this.plan_has_changes(cx) {
                                    return this.try_close_dialog(window, cx);
                                }
                                window.close_dialog(cx);
                                this.show_terminal(terminal, window, cx);
                            }))
                    }))
                    .child(
                        Button::new("draft-approve")
                            .label(format!("Create {}", cards(count)))
                            .primary()
                            .small()
                            .disabled(count == 0)
                            .on_click(cx.listener(|this, _, window, cx| this.approve_draft(window, cx))),
                    ),
            )
            .into_any_element()
    }

    fn render_draft_item(&self, i: usize, items: &[PlanItem], cx: &mut Context<Self>) -> AnyElement {
        let item = &items[i];
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let open = self.draft.as_ref().and_then(|d| d.open.as_ref()).filter(|(n, _)| *n == i).map(|(_, inputs)| inputs);
        let mut facts = Vec::new();
        if !item.waits_on.is_empty() {
            let list = item.waits_on.iter().map(usize::to_string).collect::<Vec<_>>().join(", ");
            facts.push(format!("after {list}"));
        }
        if !item.steps.is_empty() {
            facts.push(format!("{} steps", item.steps.len()));
        }
        facts.extend(item.tags.iter().map(|t| format!("#{t}")));
        let button = |name: &'static str, icon: IconName, tip: &'static str| {
            Button::new((name, i)).icon(icon).ghost().xsmall().tooltip(tip)
        };
        let title = if item.title.is_empty() { "No title".to_string() } else { item.title.clone() };
        let header =
            h_flex()
                .gap_2()
                .child(
                    h_flex()
                        .id(("draft-item", i))
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, window, cx| this.toggle_draft_item(i, window, cx)))
                        .child(div().w(px(22.)).flex_none().text_xs().text_color(muted).child((i + 1).to_string()))
                        .children(item.priority.map(|p| priority_bars(p, cx)))
                        .child(div().min_w_0().truncate().text_sm().font_weight(FontWeight::MEDIUM).child(title))
                        .child(div().flex_1())
                        .child(div().flex_none().text_xs().text_color(muted).child(facts.join(" · "))),
                )
                .child(button("draft-up", IconName::ArrowUp, "Move up").disabled(i == 0).on_click(
                    cx.listener(move |this, _, _, cx| this.edit_draft(cx, |items| swap_items(items, i, i - 1))),
                ))
                .child(button("draft-down", IconName::ArrowDown, "Move down").disabled(i + 1 == items.len()).on_click(
                    cx.listener(move |this, _, _, cx| this.edit_draft(cx, |items| swap_items(items, i, i + 1))),
                ))
                .child(
                    button("draft-remove", IconName::Close, "Remove the card").on_click(
                        cx.listener(move |this, _, _, cx| this.edit_draft(cx, |items| remove_item(items, i))),
                    ),
                );
        let fields = open.map(|inputs| {
            let label = |text: &'static str| div().text_xs().text_color(muted).child(text);
            let priorities = h_flex().gap_1().children([None, Some(0), Some(1), Some(2), Some(3)].into_iter().map(
                |p: Option<u8>| {
                    let picked = item.priority == p;
                    Button::new(("draft-set-priority", p.map_or(9, usize::from)))
                        .label(p.map_or("None".to_string(), |p| format!("P{p}")))
                        .xsmall()
                        .when(picked, |b| b.primary())
                        .when(!picked, |b| b.outline())
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.change_open_item(cx, |item| item.priority = p)),
                        )
                },
            ));
            let waits = h_flex().gap_1().flex_wrap().children((1..=items.len()).filter(|n| *n != i + 1).map(|n| {
                let on = item.waits_on.contains(&n);
                let tip = items[n - 1].title.clone();
                Button::new(("draft-wait", n))
                    .label(n.to_string())
                    .xsmall()
                    .when(on, |b| b.primary())
                    .when(!on, |b| b.outline())
                    .tooltip(tip)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.change_open_item(cx, |item| match item.waits_on.iter().position(|x| *x == n) {
                            Some(at) => drop(item.waits_on.remove(at)),
                            None => item.waits_on.push(n),
                        })
                    }))
            }));
            v_flex()
                .gap_2()
                .pt_2()
                .child(Input::new(&inputs.title).small())
                .child(Textarea::new(&inputs.description))
                .child(label("Steps"))
                .child(Textarea::new(&inputs.steps))
                .child(label("Tags"))
                .child(Input::new(&inputs.tags).small())
                .child(h_flex().gap_2().child(label("Priority")).child(priorities))
                .when(items.len() > 1, |d| d.child(h_flex().gap_2().child(label("Waits for")).child(waits)))
        });
        v_flex()
            .id(("draft-card", i))
            .flex_none()
            .w_full()
            .px_3()
            .py_2()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(border)
            .child(header)
            .children(fields)
            .into_any_element()
    }
}

fn cards(n: usize) -> String {
    if n == 1 { "1 card".into() } else { format!("{n} cards") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clean_item_does_not_change_again() {
        let item = PlanItem {
            title: " A \n title ".into(),
            description: "a\r\nb".into(),
            steps: vec!["one\ntwo".into(), " ".into()],
            tags: vec!["db".into(), "ui".into()],
            waits_on: vec![2],
            priority: Some(1),
        };
        let once = clean(&item);
        assert_eq!((once.title.as_str(), once.steps.len(), once.waits_on.len()), ("A title", 1, 1));
        assert_eq!(clean(&once), once);
    }
}
