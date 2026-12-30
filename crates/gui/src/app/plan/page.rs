//! The page of a plan (G-113). It takes the place of the board: the header, the notes, the stages,
//! the panel and the footer. Each change of the user saves itself (P-36).
//! Doc: docs/gui/agents/plan-draft.md

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, FocusHandle, FontWeight, Hsla, ScrollHandle, Subscription, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, InputEvent, InputState, TextareaState};
use gpui_component::{ActiveTheme, Disableable, Icon, IconName, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::journal::OrLog;
use kartaro_core::plan::{Change, stages};
use kartaro_core::plan_graph::PlanGraph;
use kartaro_core::prompts::PromptKind;
use kartaro_core::usage::DraftEstimate;
use kartaro_core::{
    AcpRequestKind, Actor, Concurrency, Draft, DraftItem, MAX_PLAN_ITEMS, Plan, PlanItem, PlanState, RuleKind, Status,
    Workflow,
};

use super::super::board::pill;
use super::super::{
    Down, Help, KartaroApp, Left, OpenDetail, Right, Scope, SelectCard, Up, priority_bars, section_label, split_list,
};
use super::budget::{BUDGET_LABELS, BudgetFields, Limits, budget_fields, estimate_text, read_budget};
use super::graph::{Click as GraphClick, GraphLine, GraphNode};
use super::list::plan_number;
use super::{PlansView, cards};
use crate::app::widgets::tooltip_text;
use crate::theme;
use crate::theme::px;

/// The time between the last change and the save.
const SAVE_DELAY: Duration = Duration::from_millis(500);

/// The tab of the panel.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum PlanTab {
    /// The selected card.
    Card,
    /// The goal, the comment on the whole plan and the cards that are gone.
    Plan,
    /// The terminal of the agent.
    Agent,
}

/// The view of a draft of a plan.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::app) enum DraftMode {
    /// The stages and the cards.
    #[default]
    Stages,
    /// The dependency graph.
    Graph,
}

/// The fields of the selected card.
pub(super) struct ItemInputs {
    pub title: Entity<InputState>,
    pub description: Entity<TextareaState>,
    pub tags: Entity<InputState>,
    /// One step on each line.
    pub steps: Entity<TextareaState>,
}

/// The state of the page.
pub(in crate::app) struct PlanPage {
    pub id: i64,
    /// The draft on the screen. A change goes here first, then to the database.
    pub(super) draft: Draft,
    pub(super) estimate: DraftEstimate,
    /// `true` when `draft` has a change that is not in the database.
    dirty: bool,
    /// Grows with each change, so that only the last timer saves.
    change: u64,
    pub(super) selected: usize,
    pub(super) view: DraftMode,
    /// The node to scroll to after the graph renders.
    pending_graph_scroll: Option<(usize, usize)>,
    pub(in crate::app) tab: PlanTab,
    /// The fields, while the user edits the selected card.
    pub(super) edit: Option<ItemInputs>,
    pub(super) comment: Entity<TextareaState>,
    pub(super) notes: Entity<TextareaState>,
    /// The decisions for all the cards.
    pub(super) summary: Entity<TextareaState>,
    card_subs: Vec<Subscription>,
    /// The limits of the plan, for "Create cards" (G-c147).
    budget: BudgetFields,
    _plan_subs: [Subscription; 2],
    status: Status,
    /// The workflow of the project, for the reviewers of the cards. The renders run no SQL (G-67).
    pub(super) workflow: Workflow,
    /// `true` when the workflow starts an agent for a card in Todo.
    starts_agents: bool,
    /// One agent does all the cards (P-72).
    same_agent: bool,
    /// Each card has a worktree, so a plan with one agent has one branch (P-73).
    worktrees: bool,
    /// The revision whose summary of changes the user closed.
    seen: i64,
    pub(super) focus: FocusHandle,
    pub(super) columns_scroll: ScrollHandle,
    /// The scroll position of each stage.
    pub(super) scrolls: Vec<ScrollHandle>,
}

impl PlanPage {
    /// The cards of each stage, as indexes of the draft.
    pub(super) fn grid(&self) -> Vec<Vec<usize>> {
        let mut grid: Vec<Vec<usize>> = Vec::new();
        for (i, stage) in stages(&self.draft.items).into_iter().enumerate() {
            let column = stage.saturating_sub(1);
            if grid.len() <= column {
                grid.resize(column + 1, Vec::new());
            }
            grid[column].push(i);
        }
        grid
    }

    /// The cards of each column of the dependency graph, as indexes of the draft.
    pub(super) fn graph_grid(&self) -> Vec<Vec<usize>> {
        let graph = PlanGraph::from_draft(&self.draft.items);
        let count = graph.columns.iter().flatten().copied().max().unwrap_or(0);
        let mut grid = vec![Vec::new(); count];
        for (i, column) in graph.columns.iter().enumerate() {
            if let Some(column) = column {
                grid[column.saturating_sub(1)].push(i);
            }
        }
        grid
    }

    /// The change of the card `i` in the last draft of the agent. `None` for a card that the user
    /// added, or when the user has an older draft.
    pub(super) fn change_of(&self, plan: &Plan, i: usize) -> Option<Change> {
        let origin = self.draft.items.get(i)?.origin?;
        (self.draft.revision == plan.revision).then(|| plan.changes().0.get(origin - 1).copied())?
    }
}

impl KartaroApp {
    /// Shows the page of the plan `id` in place of the board.
    pub(in crate::app) fn open_plan(&mut self, id: i64, tab: PlanTab, window: &mut Window, cx: &mut Context<Self>) {
        // The main window has the agents and the pages of the plans (G-158).
        if self.in_main(cx, move |app, window, cx| app.open_plan(id, tab, window, cx)) {
            return;
        }
        if self.ask_leave_team(move |this, window, cx| this.open_plan(id, tab, window, cx), window, cx) {
            return;
        }
        if self.plan_page.as_ref().is_some_and(|p| p.id == id) {
            self.terminal_open = None;
            return self.select_plan_tab(tab, window, cx);
        }
        // A change that the database refuses keeps the old page open.
        if !self.close_plan_page(cx) {
            return;
        }
        let Some(plan) = self.plans.iter().find(|p| p.id == id).cloned() else {
            return self.error("the plan is closed", cx);
        };
        let draft = plan.draft();
        let notes = text_area("What must change in the whole plan?", &draft.notes, window, cx);
        let notes_sub = cx.subscribe(&notes, |this, input, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                let text = input.read(cx).value().to_string();
                this.change_plan(cx, |page| page.draft.notes = text);
            }
        });
        let summary = text_area("What must all the agents know?", &draft.summary, window, cx);
        let summary_sub = cx.subscribe(&summary, |this, input, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                let text = input.read(cx).value().to_string();
                this.change_plan(cx, |page| page.draft.summary = text);
            }
        });
        let wf = self.svc.workflow(&plan.project).or_log("read.workflow").unwrap_or_default();
        self.plan_page = Some(PlanPage {
            id,
            draft,
            estimate: self.svc.draft_estimate(&plan.project, 1).or_log("read.draft_estimate").unwrap_or_default(),
            dirty: false,
            change: 0,
            selected: 0,
            view: DraftMode::Stages,
            pending_graph_scroll: None,
            tab,
            edit: None,
            comment: notes.clone(),
            notes,
            summary,
            card_subs: Vec::new(),
            budget: budget_fields(&plan, window, cx),
            _plan_subs: [notes_sub, summary_sub],
            status: Status::Todo,
            starts_agents: wf.rule(RuleKind::Work).enabled,
            same_agent: wf.plan_same_agent,
            worktrees: wf.concurrency == Concurrency::Worktree,
            workflow: wf,
            seen: 0,
            focus: cx.focus_handle(),
            columns_scroll: ScrollHandle::new(),
            scrolls: Vec::new(),
        });
        self.terminal_open = None;
        self.select_plan_card(0, window, cx);
        self.select_plan_tab(tab, window, cx);
    }

    /// Saves the draft and shows the board again. `false`: the save failed and the page stays.
    pub(in crate::app) fn close_plan_page(&mut self, cx: &mut Context<Self>) -> bool {
        let open = self.plan_page.as_ref().is_some_and(|p| self.plans.iter().any(|plan| plan.id == p.id));
        if open && !self.save_plan_page(cx) {
            return false;
        }
        if self.plan_page.take().is_some() {
            self.sync_terminal_visible(cx);
            cx.notify();
        }
        true
    }

    /// Esc: stops the edit of the card, else closes the page.
    pub(in crate::app) fn leave_plan_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &mut self.plan_page else { return };
        if page.edit.take().is_none() {
            self.close_plan_page(cx);
        }
        self.focus_main(window, cx);
        cx.notify();
    }

    /// Gives the focus to the page of the plan or to the board.
    pub(in crate::app) fn focus_main(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.plan_page.as_ref().map_or(&self.board_focus, |p| &p.focus).focus(window, cx);
    }

    /// The terminal that the page shows now.
    pub(in crate::app) fn plan_terminal(&self, cx: &gpui::App) -> Option<u64> {
        let page = self.plan_page.as_ref()?;
        let planning = self.plans.iter().any(|p| p.id == page.id && p.state == PlanState::Planning);
        if page.tab != PlanTab::Agent && !planning {
            return None;
        }
        self.terminal_of_plan(page.id, cx)
    }

    /// The last terminal of the agent of a plan.
    pub(super) fn terminal_of_plan(&self, id: i64, cx: &gpui::App) -> Option<u64> {
        if let Some(chat) = self.chat_of_plan(id) {
            return self.talks.iter().map(|t| t.read(cx)).find(|t| t.session.id == chat).map(|t| t.id);
        }
        let terminals = self.terminals.iter().map(|t| t.read(cx)).filter(|t| t.plan == Some(id)).map(|t| t.id);
        let talks = self.talks.iter().map(|t| t.read(cx)).filter(|t| t.plan() == Some(id)).map(|t| t.id);
        // The last one has the highest ID.
        terminals.chain(talks).max()
    }

    /// The conversation of the project that started the plan (P-105).
    fn chat_of_plan(&self, id: i64) -> Option<i64> {
        self.plans.iter().find(|p| p.id == id)?.chat
    }

    /// The line of the open plan that the conversation `chat` of a project started (P-105).
    pub(in crate::app) fn render_chat_plan(&self, chat: i64, cx: &mut Context<Self>) -> Option<AnyElement> {
        let plan = self.plans.iter().find(|p| p.chat == Some(chat))?;
        let id = plan.id;
        let (color, text) = match plan.state {
            PlanState::Ready if plan.asked.is_some() => (theme::hex(theme::ACCENT), "you asked for changes".into()),
            PlanState::Ready => (theme::question_color(), format!("{} to review", cards(plan.items.len()))),
            PlanState::Failed => (cx.theme().danger, "the agent did not send a draft".into()),
            _ => (theme::hex(theme::ACCENT), "the agent writes the draft".into()),
        };
        let open = Button::new("chat-plan-open")
            .label("Open plan")
            .outline()
            .xsmall()
            .on_click(cx.listener(move |this, _, window, cx| this.open_plan(id, PlanTab::Card, window, cx)));
        Some(note(Lucide::ListOrdered, color, format!("Plan #{id} · {text}"), Some(open)))
    }

    /// `true` when the agent of the plan still runs.
    fn plan_agent_runs(&self, id: i64, cx: &gpui::App) -> bool {
        if let Some(chat) = self.chat_of_plan(id) {
            return self.talks.iter().map(|t| t.read(cx)).any(|t| t.session.id == chat && t.running());
        }
        self.plan_talk(id, cx).is_some()
            || self.terminals.iter().any(|t| t.read(cx).plan == Some(id) && t.read(cx).running())
    }

    pub(super) fn select_plan_tab(&mut self, tab: PlanTab, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &mut self.plan_page else { return };
        page.tab = tab;
        let id = page.id;
        // The view of an ended conversation goes away when it does not show.
        if tab == PlanTab::Agent
            && let Some(chat) = self.chat_of_plan(id)
        {
            self.talk_of_session(chat, cx);
        }
        self.sync_terminal_visible(cx);
        let session = self.plan_terminal(cx).and_then(|id| self.terminal(id, cx));
        match session {
            Some(session) => session.read(cx).focus_handle().clone().focus(window, cx),
            None if self.plan_terminal(cx).is_some_and(|id| self.focus_talk(id, cx)) => {}
            None => self.focus_main(window, cx),
        }
        cx.notify();
    }

    /// Selects the view of a draft.
    pub(in crate::app) fn select_draft_mode(&mut self, mode: DraftMode, cx: &mut Context<Self>) {
        let position = {
            let Some(page) = &mut self.plan_page else { return };
            page.view = mode;
            (mode == DraftMode::Graph)
                .then(|| {
                    page.graph_grid().iter().enumerate().find_map(|(column, rows)| {
                        rows.iter().position(|i| *i == page.selected).map(|row| (column + 1, row))
                    })
                })
                .flatten()
        };
        self.plan_graph.hovered = None;
        if let Some(page) = &mut self.plan_page {
            page.pending_graph_scroll = position;
        }
        cx.notify();
    }

    /// Selects the card `i`: the panel shows it, and the fields close.
    pub(super) fn select_plan_card(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &mut self.plan_page else { return };
        let i = i.min(page.draft.items.len().saturating_sub(1));
        page.selected = i;
        page.edit = None;
        page.card_subs.clear();
        let text = page.draft.items.get(i).map(|d| d.comment.clone()).unwrap_or_default();
        let comment = text_area("What must change in this card?", &text, window, cx);
        let sub = cx.subscribe(&comment, move |this, input, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                let text = input.read(cx).value().to_string();
                this.change_plan_item(cx, i, |d| d.comment = text);
            }
        });
        let Some(page) = &mut self.plan_page else { return };
        page.comment = comment;
        page.card_subs.push(sub);
        if page.view == DraftMode::Graph {
            let position = page
                .graph_grid()
                .iter()
                .enumerate()
                .find_map(|(column, rows)| rows.iter().position(|n| *n == i).map(|row| (column + 1, row)));
            if let Some((column, row)) = position {
                self.plan_graph.scroll_to_node(column, row);
            }
        } else {
            for (column, rows) in page.grid().iter().enumerate() {
                if let Some(row) = rows.iter().position(|n| *n == i) {
                    page.columns_scroll.scroll_to_item(column);
                    if let Some(scroll) = page.scrolls.get(column) {
                        scroll.scroll_to_item(row);
                    }
                }
            }
        }
        cx.notify();
    }

    /// Opens the fields of the selected card.
    pub(super) fn edit_plan_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A second call adds the same subscriptions again.
        let Some(page) = self.plan_page.as_ref().filter(|p| p.edit.is_none()) else { return };
        let i = page.selected;
        let Some(PlanItem { title, description, tags, steps, .. }) = page.draft.items.get(i).map(|d| d.item.clone())
        else {
            return;
        };
        let inputs = ItemInputs {
            title: cx.new(|cx| InputState::new(window, cx).placeholder("Title").default_value(title)),
            description: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(4, 16)
                    .placeholder("What to do and how to check it")
                    .default_value(description)
            }),
            tags: cx
                .new(|cx| InputState::new(window, cx).placeholder("Tags, with commas").default_value(tags.join(", "))),
            steps: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(2, 10)
                    .placeholder("One step on each line")
                    .default_value(steps.join("\n"))
            }),
        };
        inputs.title.update(cx, |s, cx| s.focus(window, cx));
        let subs = [
            cx.subscribe(&inputs.title, move |this, input, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    let text = input.read(cx).value().to_string();
                    this.change_plan_item(cx, i, |d| d.item.title = text);
                }
            }),
            cx.subscribe(&inputs.tags, move |this, input, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    let tags = split_list(&input.read(cx).value());
                    this.change_plan_item(cx, i, |d| d.item.tags = tags);
                }
            }),
            cx.subscribe(&inputs.description, move |this, input, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    let text = input.read(cx).value().to_string();
                    this.change_plan_item(cx, i, |d| d.item.description = text);
                }
            }),
            cx.subscribe(&inputs.steps, move |this, input, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    let text = input.read(cx).value();
                    let steps = text.lines().filter(|l| !l.trim().is_empty()).map(str::to_string).collect();
                    this.change_plan_item(cx, i, |d| d.item.steps = steps);
                }
            }),
        ];
        if let Some(page) = &mut self.plan_page {
            page.tab = PlanTab::Card;
            page.edit = Some(inputs);
            page.card_subs.extend(subs);
        }
        self.sync_terminal_visible(cx);
        cx.notify();
    }

    /// Changes the draft and saves it a moment after the last change.
    pub(super) fn change_plan(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut PlanPage)) {
        let Some(page) = &mut self.plan_page else { return };
        f(page);
        page.dirty = true;
        page.change += 1;
        let (id, change) = (page.id, page.change);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_DELAY).await;
            let _ = this.update(cx, |this, cx| {
                if this.plan_page.as_ref().is_some_and(|p| p.id == id && p.change == change) {
                    this.save_plan_page(cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn change_plan_item(&mut self, cx: &mut Context<Self>, i: usize, f: impl FnOnce(&mut DraftItem)) {
        self.change_plan(cx, |page| {
            if let Some(item) = page.draft.items.get_mut(i) {
                f(item);
            }
        });
    }

    /// Changes the list of the cards, then selects the card `next`.
    pub(super) fn change_plan_list(
        &mut self,
        next: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Vec<DraftItem>),
    ) {
        self.change_plan(cx, |page| f(&mut page.draft.items));
        self.select_plan_card(next, window, cx);
    }

    pub(super) fn add_plan_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(count) = self.plan_page.as_ref().map(|p| p.draft.items.len()) else { return };
        if count >= MAX_PLAN_ITEMS {
            return self.error(format!("a plan has at most {MAX_PLAN_ITEMS} cards"), cx);
        }
        self.change_plan_list(count, window, cx, |items| items.push(DraftItem::default()));
        self.edit_plan_card(window, cx);
    }

    /// Writes the draft in the database. `false` when the write failed: the text stays on the screen.
    pub(in crate::app) fn save_plan_page(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(page) = self.plan_page.as_mut().filter(|p| p.dirty) else { return true };
        // The reload after the write must see the new state.
        page.dirty = false;
        let (id, draft) = (page.id, page.draft.clone());
        let saved = self.write(cx, |svc| {
            let same = svc.plan(id)?.agent_draft() == draft;
            svc.save_draft(&Actor::Human, id, (!same).then_some(&draft))
        });
        if let Some(page) = self.plan_page.as_mut().filter(|_| !saved) {
            page.dirty = true;
        }
        saved
    }

    /// Shows a draft that changed in the database, for example a new draft of the agent.
    fn sync_plan_page(&mut self, plan: &Plan, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.plan_page.as_mut().filter(|p| !p.dirty) else { return };
        let draft = plan.draft();
        if page.draft == draft {
            return;
        }
        let title = page.draft.items.get(page.selected).map(|d| d.item.title.clone());
        let selected = draft.items.iter().position(|d| Some(&d.item.title) == title.as_ref()).unwrap_or(0);
        // The terminal goes away from the screen, so the page takes the focus.
        let leave_terminal =
            page.draft.revision != draft.revision && (page.tab == PlanTab::Agent || plan.revision == 1);
        if leave_terminal {
            page.tab = PlanTab::Card;
        }
        let fields = [(page.notes.clone(), draft.notes.clone()), (page.summary.clone(), draft.summary.clone())];
        page.draft = draft;
        for (field, text) in fields {
            if field.read(cx).value() != text.as_str() {
                field.update(cx, |s, cx| s.set_value(text, window, cx));
            }
        }
        self.select_plan_card(selected, window, cx);
        self.sync_terminal_visible(cx);
        if leave_terminal && !window.has_active_dialog(cx) {
            self.focus_main(window, cx);
        }
    }

    /// Sends the changes and the comments to the agent.
    fn ask_plan_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, draft)) = self.plan_page.as_ref().map(|p| (p.id, p.draft.clone())) else { return };
        let plan = match self.try_write(cx, |svc| svc.ask_plan_changes(&Actor::Human, id, &draft)) {
            Ok(plan) => plan,
            Err(e) => return self.error(e.to_string(), cx),
        };
        if let Some(page) = &mut self.plan_page {
            page.dirty = false;
            page.edit = None;
        }
        let talk = self.plan_talk(id, cx);
        if plan.chat.is_some() {
            self.run_plan(&plan, PromptKind::PlanChanges, true, window, cx);
        } else if self.plan_agent_runs(id, cx) {
            let text = match self.svc.plan_prompt(&self.config, PromptKind::PlanChanges, &plan) {
                Ok(text) => text,
                Err(e) => return self.error(e.to_string(), cx),
            };
            let session = self.terminal_of_plan(id, cx).and_then(|id| self.terminal(id, cx));
            if let Some(talk) = talk {
                self.write(cx, |svc| svc.send_acp(talk, AcpRequestKind::Message, &text));
            } else if let Some(session) = session {
                session.update(cx, |s, cx| s.send_line(&text, cx));
            }
        } else {
            self.run_plan(&plan, PromptKind::PlanChanges, plan.can_continue, window, cx);
        }
        self.select_plan_tab(PlanTab::Agent, window, cx);
    }

    pub(in crate::app) fn confirm_plan_approval(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &self.plan_page else { return };
        if let Some(i) = page.draft.items.iter().position(|d| !d.skip && d.item.title.trim().is_empty()) {
            self.select_plan_card(i, window, cx);
            self.edit_plan_card(window, cx);
            return self.error(format!("Card {} has no title", i + 1), cx);
        }
        let id = page.id;
        if !self.plans.iter().any(|p| p.id == id && p.state == PlanState::Ready) {
            return;
        }
        match read_budget(&page.budget, cx) {
            Ok(budget) => self.approve_plan(id, budget, window, cx),
            Err(hint) => self.error(hint, cx),
        }
    }

    /// Creates the cards that are not left out and shows their progress (P-38).
    // decisions (P-76)
    fn approve_plan(&mut self, id: i64, budget: Limits, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.plan_page.as_ref().filter(|p| p.id == id) else { return };
        let (items, status) = (page.draft.selected(), page.status);
        let (summary, same_agent) = (page.draft.summary.clone(), page.same_agent);
        match self.try_write(cx, |svc| {
            svc.approve_plan_with_budget(&Actor::Human, id, &summary, &items, (status, same_agent), Some(budget))
        }) {
            Ok(tasks) => {
                if let Some(talk) = self.plan_talk(id, cx) {
                    self.send_talk(talk, AcpRequestKind::Close, cx);
                }
                self.close_plan_page(cx);
                let terminals: Vec<u64> = self
                    .terminals
                    .iter()
                    .filter_map(|t| {
                        let session = t.read(cx);
                        (session.plan == Some(id)).then_some(session.id)
                    })
                    .collect();
                for terminal in terminals {
                    self.stop_terminal(terminal, cx);
                }
                if let Some(task) = tasks.first() {
                    self.set_scope(Scope::Project(task.project_id));
                    self.plans_view = Some(PlansView {
                        project: task.project_id,
                        open: Some(id),
                        mode: super::PlansMode::Stages,
                        details: false,
                    });
                    self.reload(cx);
                }
                self.focus_main(window, cx);
                let next = if self.guide_active() { ". \"Getting started\" shows how to continue" } else { "" };
                self.notice(format!("Created {}{next}", cards(tasks.len())), cx);
            }
            Err(e) => self.error(e.to_string(), cx),
        }
    }

    /// Asks, then discards the plan `id`. Its page closes.
    pub(in crate::app) fn ask_discard_plan(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let run = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            let shown = this.plan_page.as_ref().is_some_and(|p| p.id == id);
            if this.write(cx, |svc| svc.discard_plan(&Actor::Human, id)) && shown {
                this.close_plan_page(cx);
                this.focus_main(window, cx);
            }
        };
        let note = "The draft goes away and Kartaro creates no cards. You cannot undo this.";
        self.ask_delete(format!("Discard plan #{id}?"), note, "Discard", run, window, cx);
    }

    /// Moves the selection in the stages.
    fn move_plan_selection(&mut self, dx: isize, dy: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &self.plan_page else { return };
        let grid = match page.view {
            DraftMode::Stages => page.grid(),
            DraftMode::Graph => page.graph_grid(),
        };
        let Some((column, row)) = grid
            .iter()
            .enumerate()
            .find_map(|(c, rows)| rows.iter().position(|i| *i == page.selected).map(|row| (c, row)))
        else {
            return;
        };
        let column = column.saturating_add_signed(dx).min(grid.len() - 1);
        let row = row.saturating_add_signed(dy).min(grid[column].len().saturating_sub(1));
        if let Some(i) = grid[column].get(row).copied() {
            self.select_plan_card(i, window, cx);
        }
    }

    /// The dependency graph of the cards of a draft (G-199).
    fn render_plan_draft_graph(&self, plan: &Plan, cx: &mut Context<Self>) -> AnyElement {
        let Some(page) = &self.plan_page else { return div().into_any_element() };
        let items = &page.draft.items;
        if items.is_empty() {
            let muted = cx.theme().muted_foreground;
            return v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .child(div().text_sm().text_color(muted).child("The plan has no cards."))
                .into_any_element();
        }
        let graph = PlanGraph::from_draft(items);
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let green = theme::hex(theme::GREEN);
        let question = theme::question_color();
        let gray = muted.opacity(0.45);
        let mut rows: HashMap<usize, usize> = HashMap::new();
        let mut nodes = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let Some(column) = graph.columns.get(index).copied().flatten() else { continue };
            let row = {
                let next = rows.entry(column).or_insert(0);
                let row = *next;
                *next += 1;
                row
            };
            let (before, after) = graph.chain(index);
            let mut chain = before;
            chain.extend(after);
            chain.push(index);
            let mark = match page.change_of(plan, index) {
                Some(Change::New) => Some(badge("New", green, cx).into_any_element()),
                Some(Change::Changed(_)) => Some(badge("Changed", question, cx).into_any_element()),
                _ => None,
            };
            let title = if item.item.title.trim().is_empty() {
                "No title".to_string()
            } else {
                crate::app::widgets::plain_title(&item.item.title)
            };
            let member = item.item.member.map(|id| {
                let name = self.active_member(Some(id)).map_or("No member", |m| m.name.as_str());
                pill(name.to_string().into(), muted, cx).max_w(px(96.))
            });
            let priority = item.item.priority.map(|p| priority_bars(p, cx));
            let note = (member.is_some() || priority.is_some()).then(|| {
                h_flex().gap_1p5().min_w_0().overflow_hidden().children(member).children(priority).into_any_element()
            });
            let click: GraphClick = Rc::new(cx.listener(move |this, _, window, cx| {
                this.select_plan_card(index, window, cx);
                this.select_plan_tab(PlanTab::Card, window, cx);
            }));
            nodes.push(GraphNode {
                index,
                column,
                row,
                icon: None,
                reference: (index + 1).to_string(),
                mark,
                title,
                note,
                chain,
                selected: page.selected == index,
                skipped: item.skip,
                click,
            });
        }
        let lines = graph.lines.iter().map(|&(from, to)| GraphLine { from, to, color: gray }).collect();
        self.render_graph(nodes, lines, cx)
    }

    /// The page, when a plan is open. A terminal that is open has priority.
    pub(in crate::app) fn render_plan_page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let id = self.plan_page.as_ref()?.id;
        let Some(plan) = self.plans.iter().find(|p| p.id == id).cloned() else {
            // Another window approved or discarded the plan.
            self.plan_page = None;
            return None;
        };
        self.sync_plan_page(&plan, window, cx);
        let stages = self.plan_page.as_ref()?.grid().len();
        self.plan_page.as_mut()?.scrolls.resize_with(stages, ScrollHandle::new);
        let body = match plan.state {
            PlanState::Planning => self.render_plan_terminal(id, cx),
            PlanState::Failed => self.render_plan_failed(&plan, cx),
            _ => {
                let width = (window.viewport_size().width * 0.36).clamp(px(300.), px(460.));
                let view = self.plan_page.as_ref().map_or(DraftMode::Stages, |p| p.view);
                if view == DraftMode::Graph
                    && let Some((column, row)) = self.plan_page.as_mut().and_then(|p| p.pending_graph_scroll.take())
                {
                    cx.on_next_frame(window, move |this, _, cx| {
                        if this.plan_page.as_ref().is_some_and(|p| p.view == DraftMode::Graph) {
                            this.plan_graph.scroll_to_node(column, row);
                            cx.notify();
                        }
                    });
                }
                let options = [
                    (DraftMode::Stages, ("plan-draft-stages", "Stages")),
                    (DraftMode::Graph, ("plan-draft-graph", "Graph")),
                ];
                let tabs = h_flex().flex_none().px_3().pt_2().child(self.selector(
                    &options,
                    view,
                    Self::select_draft_mode,
                    cx,
                ));
                let area = match view {
                    DraftMode::Stages => self.render_plan_stages(&plan, cx),
                    DraftMode::Graph => self.render_plan_draft_graph(&plan, cx),
                };
                let left = v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(tabs)
                    .child(div().flex_1().min_h_0().w_full().child(area));
                h_flex()
                    .size_full()
                    .items_start()
                    .child(left)
                    .child(
                        div()
                            .w(width)
                            .flex_none()
                            .h_full()
                            .border_l_1()
                            .border_color(cx.theme().border)
                            .child(self.render_plan_panel(&plan, cx)),
                    )
                    .into_any_element()
            }
        };
        let ready = plan.state == PlanState::Ready;
        let header = self.render_plan_header(&plan, cx);
        let intro = self.render_plan_intro(&plan, cx);
        let notes = if ready { self.render_plan_notes(&plan, cx) } else { Vec::new() };
        let estimate = self
            .plan_page
            .as_ref()
            .filter(|_| ready)
            .and_then(|page| estimate_text(page.estimate, page.draft.items.iter().filter(|d| !d.skip).count()));
        let footer = ready.then(|| self.render_plan_footer(&plan, cx));
        let focus = self.plan_page.as_ref()?.focus.clone();
        Some(
            v_flex()
                .id("plan-page")
                .key_context("Plan")
                .track_focus(&focus)
                .flex_1()
                .h_full()
                .min_w_0()
                .on_action(cx.listener(|this, _: &Up, w, cx| this.move_plan_selection(0, -1, w, cx)))
                .on_action(cx.listener(|this, _: &Down, w, cx| this.move_plan_selection(0, 1, w, cx)))
                .on_action(cx.listener(|this, _: &Left, w, cx| this.move_plan_selection(-1, 0, w, cx)))
                .on_action(cx.listener(|this, _: &Right, w, cx| this.move_plan_selection(1, 0, w, cx)))
                .on_action(cx.listener(|this, _: &OpenDetail, w, cx| this.edit_plan_card(w, cx)))
                .on_action(cx.listener(|this, _: &Help, w, cx| this.open_help(w, cx)))
                .on_action(cx.listener(|this, _: &SelectCard, _, cx| {
                    if let Some(i) = this.plan_page.as_ref().map(|p| p.selected) {
                        this.change_plan_item(cx, i, |d| d.skip = !d.skip);
                    }
                }))
                .child(header)
                .child(intro)
                .children(notes)
                .child(div().flex_1().min_h_0().w_full().child(body))
                .children(
                    estimate
                        .map(|text| div().px_4().py_1().text_xs().text_color(cx.theme().muted_foreground).child(text)),
                )
                .children(footer)
                .into_any_element(),
        )
    }

    fn render_plan_header(&self, plan: &Plan, cx: &mut Context<Self>) -> AnyElement {
        let id = plan.id;
        let runs = self.plan_agent_runs(plan.id, cx);
        let question = theme::question_color();
        let accent = theme::hex(theme::ACCENT);
        let (state, color) = match plan.state {
            PlanState::Planning => ("The agent makes the plan".to_string(), accent),
            PlanState::Failed => ("Failed".to_string(), cx.theme().danger),
            _ if plan.asked.is_some() && runs => ("The agent changes the draft".to_string(), accent),
            _ => (format!("Draft {}", self.plan_page.as_ref().map_or(plan.revision, |p| p.draft.revision)), question),
        };
        let row = h_flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .child(
                Button::new("plan-back")
                    .icon(Icon::new(Lucide::ArrowLeft))
                    .ghost()
                    .small()
                    .tooltip("Back (Esc)")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_plan_page(cx);
                        this.focus_main(window, cx);
                    })),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("Plan for {}", plan.project)),
            )
            .child(badge(state, color, cx))
            .child(div().flex_1())
            .child(
                Button::new("plan-page-discard")
                    .label("Discard")
                    .ghost()
                    .small()
                    .on_click(cx.listener(move |this, _, window, cx| this.ask_discard_plan(id, window, cx))),
            );
        super::super::title_bar(row).pl(px(8.)).pr(px(10.)).into_any_element()
    }

    /// The goal and the numbers of the plan.
    fn render_plan_intro(&self, plan: &Plan, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let mut facts = Vec::new();
        if let Some(page) = self.plan_page.as_ref().filter(|_| plan.state == PlanState::Ready) {
            let grid = page.grid();
            let items = &page.draft.items;
            let out = items.iter().filter(|d| d.skip).count();
            let most = grid.iter().map(|rows| rows.iter().filter(|i| !items[**i].skip).count()).max().unwrap_or(0);
            facts.push(cards(items.len()));
            facts.push(if grid.len() == 1 { "1 stage".into() } else { format!("{} stages", grid.len()) });
            facts.push(format!("up to {most} at the same time"));
            if out > 0 {
                facts.push(format!("{out} left out"));
            }
        }
        v_flex()
            .id("plan-goal")
            .flex_none()
            .gap_1()
            .px_4()
            .py_2p5()
            .border_b_1()
            .border_color(border)
            .when(plan.state == PlanState::Ready, |d| {
                d.cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| this.select_plan_tab(PlanTab::Plan, window, cx)))
            })
            .child(
                h_flex()
                    .items_start()
                    .gap_2()
                    .child(plan_number(plan.id, cx))
                    .child(div().flex_1().min_w_0().text_sm().line_clamp(2).text_ellipsis().child(plan.goal.clone())),
            )
            .when(!facts.is_empty(), |d| d.child(div().text_xs().text_color(muted).child(facts.join(" · "))))
            .when(plan.state == PlanState::Ready && self.guide_active(), |d| {
                let text = "This is a draft. Edit a card, clear its checkbox to leave it out, or ask the agent for \
                            changes. \"Create\" puts the cards on the board.";
                d.child(div().text_xs().text_color(theme::hex(theme::ACCENT)).child(text))
            })
            .into_any_element()
    }

    /// The lines between the goal and the stages: a new draft, the changes and the state of the request.
    fn render_plan_notes(&self, plan: &Plan, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(page) = &self.plan_page else { return Vec::new() };
        let accent = theme::hex(theme::ACCENT);
        let (question, warning) = (theme::question_color(), cx.theme().warning);
        let mut notes = Vec::new();
        if plan.asked.is_some() {
            notes.push(if self.plan_agent_runs(plan.id, cx) {
                let see = Button::new("plan-see-agent")
                    .label("Show the agent")
                    .ghost()
                    .xsmall()
                    .on_click(cx.listener(|this, _, window, cx| this.select_plan_tab(PlanTab::Agent, window, cx)));
                note(
                    Lucide::LoaderCircle,
                    accent,
                    "The agent changes the draft. It got your changes and comments.",
                    Some(see),
                )
            } else {
                note(IconName::Info, warning, "The agent stopped before it sent a new draft. Ask again.", None)
            });
        }
        if page.draft.revision < plan.revision {
            let id = plan.id;
            let replace = Button::new("plan-newer").label("Use the new draft").outline().xsmall().on_click(
                cx.listener(move |this, _, _, cx| {
                    if let Some(page) = &mut this.plan_page {
                        page.dirty = false;
                    }
                    this.write(cx, |svc| svc.save_draft(&Actor::Human, id, None));
                }),
            );
            let text = "The agent sent a new draft. You still see your changes of the old draft.";
            notes.push(note(IconName::Info, question, text, Some(replace)));
        } else if plan.asked.is_none() && !plan.previous.is_empty() && page.seen < plan.revision {
            let (changes, removed) = plan.changes();
            let new = changes.iter().filter(|c| **c == Change::New).count();
            let changed = changes.iter().filter(|c| matches!(c, Change::Changed(_))).count();
            let text = format!("New draft: {new} new · {changed} changed · {} removed", removed.len());
            let revision = plan.revision;
            let ok = Button::new("plan-seen").label("Got it").ghost().xsmall().on_click(cx.listener(
                move |this, _, _, cx| {
                    if let Some(page) = &mut this.plan_page {
                        page.seen = revision;
                    }
                    cx.notify();
                },
            ));
            notes.push(note(Lucide::ListOrdered, accent, text, Some(ok)));
        }
        // A card that is left out does not hold the other cards.
        let items = &page.draft.items;
        let free: Vec<String> = items
            .iter()
            .enumerate()
            .filter(|(_, d)| !d.skip)
            .flat_map(|(i, d)| d.item.waits_on.iter().map(move |n| (i + 1, *n)))
            .filter(|(_, n)| items.get(n - 1).is_some_and(|d| d.skip))
            .map(|(i, n)| format!("{i} no longer waits for {n}"))
            .collect();
        if !free.is_empty() {
            notes.push(note(IconName::TriangleAlert, warning, format!("Cards left out: {}", free.join(" · ")), None));
        }
        notes
    }

    fn render_plan_footer(&self, plan: &Plan, cx: &mut Context<Self>) -> AnyElement {
        let Some(page) = &self.plan_page else { return div().into_any_element() };
        let count = page.draft.items.iter().filter(|d| !d.skip).count();
        let first = page.grid().first().map_or(0, |rows| rows.iter().filter(|i| !page.draft.items[**i].skip).count());
        let comments = page.draft.comments();
        // The agent has the last request. When it stopped, the same request can go again.
        let stopped = plan.asked.is_some() && !self.plan_agent_runs(plan.id, cx);
        let news = plan.has_news(&page.draft);
        let can_ask = news || stopped;
        let empty = page.draft.items.iter().filter(|d| !d.skip && d.item.description.trim().is_empty()).count();
        let mut hints = Vec::new();
        if empty > 0 {
            hints.push(format!(
                "{} no description.",
                if empty == 1 { "1 card has".into() } else { format!("{empty} cards have") }
            ));
        }
        let starts = page.starts_agents && page.status == Status::Todo && first > 0;
        if let Some(plans) = plan.held_by() {
            hints.push(format!("The cards start after plan {plans}."));
        } else if starts {
            hints.push(format!("The workflow can start agents for the {} of stage 1.", cards(first)));
        }
        let targets =
            h_flex().gap_1p5().children([Status::Todo, Status::Backlog].into_iter().enumerate().map(|(i, status)| {
                let picked = page.status == status;
                Button::new(("plan-status", i))
                    .label(status.label())
                    .small()
                    .when(picked, |b| b.primary())
                    .when(!picked, |b| b.outline())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(page) = &mut this.plan_page {
                            page.status = status;
                            cx.notify();
                        }
                    }))
            }));
        let mut same_text = String::from(if page.worktrees {
            "The cards start one at a time and continue one conversation. They share one branch, which merges when all of them are done"
        } else {
            "The cards start one at a time and continue one conversation"
        });
        if page.draft.items.iter().any(|d| !d.skip && self.active_member(d.item.member).is_some()) {
            same_text += ". With different members, each member continues its own conversation in its cards";
        }
        let same_agent = div().id("plan-same-agent-row").flex_none().tooltip(tooltip_text(same_text)).child(
            Checkbox::new("plan-same-agent").label("Same agent for all the cards").checked(page.same_agent).on_click(
                cx.listener(|this, on: &bool, _, cx| {
                    if let Some(page) = &mut this.plan_page {
                        page.same_agent = *on;
                        cx.notify();
                    }
                }),
            ),
        );
        let show_final = !page.same_agent && page.worktrees;
        let final_review = show_final.then(|| {
            v_flex()
                .flex_none()
                .gap_1()
                .child(section_label("Final review", cx))
                .child(self.render_plan_final_reviewers(&plan.project, &page.workflow, plan.reviewers.as_ref(), cx))
                .into_any_element()
        });
        let ask = match comments {
            _ if stopped && !news => "Ask again".to_string(),
            0 => "Ask for changes".to_string(),
            _ => format!("Ask for changes ({comments})"),
        };
        let budget =
            h_flex().flex_none().gap_2().children(page.budget.iter().zip(BUDGET_LABELS).map(|(field, label)| {
                v_flex()
                    .gap_1()
                    .child(section_label(label, cx))
                    .child(div().w(px(100.)).child(Input::new(field).small()))
            }));
        // The fields wrap. The hint and the buttons stay together in the last row.
        let fields = h_flex()
            .flex_wrap()
            .items_end()
            .gap_x_4()
            .gap_y_2()
            .child(h_flex().flex_none().gap_2().child(section_label("Create in", cx)).child(targets))
            .child(same_agent)
            .children(page.worktrees.then(|| self.plan_target_menu(plan, &page.workflow.base_branch, cx)))
            .child(self.plan_waits_menu(plan, cx))
            .child(budget)
            .children(final_review);
        let actions = h_flex()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .line_clamp(2)
                    .text_xs()
                    .text_color(theme::text_color(theme::question_color(), cx))
                    .child(hints.join(" ")),
            )
            .child(
                Button::new("plan-ask")
                    .label(ask)
                    .icon(Icon::new(Lucide::MessageSquare))
                    .outline()
                    .small()
                    .disabled(!can_ask)
                    .tooltip(if can_ask {
                        "Send your comments and changes to the agent"
                    } else if plan.asked.is_some() {
                        "The agent has your request. Write a new comment to send more"
                    } else {
                        "Write a comment on a card or on the plan first"
                    })
                    .on_click(cx.listener(|this, _, window, cx| this.ask_plan_changes(window, cx))),
            )
            .child(
                Button::new("plan-approve")
                    .label(format!("Create {}", cards(count)))
                    .primary()
                    .small()
                    .disabled(count == 0)
                    .on_click(cx.listener(|this, _, window, cx| this.confirm_plan_approval(window, cx))),
            );
        v_flex()
            .flex_none()
            .w_full()
            .gap_2()
            .px_4()
            .py_2()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(fields)
            .child(actions)
            .into_any_element()
    }

    fn render_plan_failed(&self, plan: &Plan, cx: &mut Context<Self>) -> AnyElement {
        let id = plan.id;
        let theme = cx.theme();
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_3()
            .child(Icon::new(IconName::TriangleAlert).size(px(28.)).text_color(theme.danger))
            .child(div().text_sm().font_weight(FontWeight::MEDIUM).child("The agent did not send a plan"))
            .child(div().text_sm().text_color(theme.muted_foreground).child(plan.reason.clone()))
            .child(
                h_flex()
                    .gap_2()
                    .when(plan.can_continue && plan.chat.is_none(), |d| {
                        d.child(self.plan_start_over_button(id, cx).small())
                    })
                    .child(self.plan_retry_button(plan, cx).primary().small()),
            )
            .into_any_element()
    }
}

fn text_area(
    placeholder: &'static str,
    text: &str,
    window: &mut Window,
    cx: &mut Context<KartaroApp>,
) -> Entity<TextareaState> {
    let text = text.to_string();
    cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 8).placeholder(placeholder).default_value(text))
}

/// A small rounded text on a tint of its color.
pub(super) fn badge(text: impl Into<gpui::SharedString>, color: Hsla, cx: &gpui::App) -> gpui::Div {
    div()
        .flex_none()
        .px_1p5()
        .rounded_full()
        .bg(color.opacity(0.14))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme::text_color(color, cx))
        .child(text.into())
}

fn note(icon: impl Into<Icon>, color: Hsla, text: impl Into<gpui::SharedString>, action: Option<Button>) -> AnyElement {
    h_flex()
        .flex_none()
        .gap_2()
        .px_4()
        .py_1p5()
        .bg(color.opacity(0.1))
        .child(icon.into().small().text_color(color))
        .child(div().flex_1().min_w_0().text_sm().child(text.into()))
        .children(action)
        .into_any_element()
}
