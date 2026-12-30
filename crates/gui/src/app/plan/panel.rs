//! The panel at the right of the stages (G-113): the selected card, the whole plan, or the terminal
//! of the agent.
//! Doc: docs/gui/agents/plan-draft.md

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, Hsla, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, Textarea};
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use gpui_component::tab::{Tab, TabBar};
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::plan::{Change, DraftItem, can_wait, remove_item, swap_items};
use kartaro_core::{Actor, CardReviewers, Plan, PlanItem, PlanState, Workflow};

use super::super::board::pill;
use super::super::members::warning_line;
use super::super::reviewer_picker::{choice_line, missing_reviewers, summary, warning_text};
use super::super::{KartaroApp, Scope, priority_bars, section_label};
use super::budget::BUDGET_LABELS;
use super::page::{ItemInputs, PlanTab};
use crate::theme;
use crate::theme::px;

const TABS: [(PlanTab, &str); 3] = [(PlanTab::Card, "Card"), (PlanTab::Plan, "Plan"), (PlanTab::Agent, "Agent")];

impl KartaroApp {
    pub(super) fn render_plan_panel(&self, plan: &Plan, cx: &mut Context<Self>) -> AnyElement {
        let Some(page) = &self.plan_page else { return div().into_any_element() };
        let app = cx.entity().downgrade();
        let tabs = TabBar::new("plan-tabs")
            .underline()
            .small()
            .selected_index(TABS.iter().position(|(tab, _)| *tab == page.tab).unwrap_or(0))
            .children(TABS.map(|(_, label)| Tab::new().label(label)))
            .on_click(move |ix: &usize, window, cx| {
                let Some((tab, _)) = TABS.get(*ix) else { return };
                let _ = app.update(cx, |this, cx| this.select_plan_tab(*tab, window, cx));
            });
        let scroll = |id: &'static str, content: AnyElement| {
            div().id(id).size_full().overflow_y_scroll().p_4().child(content).into_any_element()
        };
        let body = match page.tab {
            PlanTab::Card => scroll("plan-panel-card", self.render_plan_card_tab(plan, cx)),
            PlanTab::Plan => scroll("plan-panel-plan", self.render_plan_whole_tab(plan, cx)),
            PlanTab::Agent => self.render_plan_terminal(plan.id, cx),
        };
        v_flex()
            .size_full()
            .child(div().flex_none().px_2().child(tabs))
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }

    /// The terminal of the agent of the plan.
    pub(super) fn render_plan_terminal(&self, id: i64, cx: &mut Context<Self>) -> AnyElement {
        let shown = self.terminal_of_plan(id, cx);
        if let Some(talk) = shown.and_then(|id| self.talk(id, cx)) {
            let header = self.talk_header(&talk, cx).flex_none().px_3().py_1();
            return v_flex().size_full().child(header).child(div().flex_1().min_h_0().child(talk)).into_any_element();
        }
        let Some(session) = shown.and_then(|id| self.terminal(id, cx)) else {
            return div()
                .p_4()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("The terminal of the agent is closed. \"Ask for changes\" starts the agent again.")
                .into_any_element();
        };
        let header = self.terminal_header(&session, "plan", cx).flex_none().px_3().py_1();
        v_flex().size_full().child(header).child(div().flex_1().min_h_0().child(session)).into_any_element()
    }

    fn render_plan_card_tab(&self, plan: &Plan, cx: &mut Context<Self>) -> AnyElement {
        let Some((page, d)) = self.plan_page.as_ref().and_then(|p| Some((p, p.draft.items.get(p.selected)?))) else {
            return div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("The plan has no cards.")
                .into_any_element();
        };
        let i = page.selected;
        let muted = cx.theme().muted_foreground;
        let editing = page.edit.is_some();
        // A move exchanges the card with its neighbor of the same stage.
        let grid = page.grid();
        let stage = grid.iter().position(|rows| rows.contains(&i)).unwrap_or(0);
        let rows = grid.get(stage).cloned().unwrap_or_default();
        let at = rows.iter().position(|n| *n == i).unwrap_or(0);
        let (above, below) = (at.checked_sub(1).map(|n| rows[n]), rows.get(at + 1).copied());
        let app = cx.entity().downgrade();
        let removed = d.clone();
        let menu =
            Button::new("plan-card-menu").icon(IconName::Ellipsis).ghost().small().tooltip("More").dropdown_menu(
                move |mut menu, _, _| {
                    for (label, other) in [("Move up", above), ("Move down", below)] {
                        let (app, card) = (app.clone(), removed.clone());
                        menu = menu.item(PopupMenuItem::new(label).disabled(other.is_none()).on_click(
                            move |_, window, cx| {
                                let Some(other) = other else { return };
                                let card = card.clone();
                                let _ = app.update(cx, |this, cx| {
                                    this.change_plan_list(other, window, cx, |items| {
                                        // The agent can send a new draft while the menu is open.
                                        if items.get(i) == Some(&card) {
                                            swap_items(items, i, other)
                                        }
                                    });
                                });
                            },
                        ));
                    }
                    let (app, removed) = (app.clone(), removed.clone());
                    menu.item(PopupMenuItem::new("Remove the card…").on_click(move |_, window, cx| {
                        let card = removed.clone();
                        let run = move |this: &mut KartaroApp, window: &mut Window, cx: &mut Context<KartaroApp>| {
                            this.change_plan_list(i, window, cx, |items| {
                                // The agent can send a new draft while the question is open.
                                if items.get(i) == Some(&card) {
                                    remove_item(items, i)
                                }
                            });
                        };
                        let heading = format!("Remove card {} from the plan?", i + 1);
                        let note = "Its text goes away. You cannot undo this.";
                        let _ = app.update(cx, |this, cx| this.ask_delete(heading, note, "Remove", run, window, cx));
                    }))
                },
            );
        let top = h_flex()
            .gap_1()
            .child(div().flex_1().text_xs().text_color(muted).child(format!("Card {} · Stage {}", i + 1, stage + 1)))
            .child(if editing {
                Button::new("plan-edit-done").label("Done").outline().small().on_click(cx.listener(
                    |this, _, window, cx| {
                        if let Some(page) = &mut this.plan_page {
                            page.edit = None;
                        }
                        this.focus_main(window, cx);
                        cx.notify();
                    },
                ))
            } else {
                Button::new("plan-edit")
                    .label("Edit")
                    .icon(Icon::new(Lucide::Pencil))
                    .ghost()
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| this.edit_plan_card(window, cx)))
            })
            .child(menu);
        let content = match &page.edit {
            Some(inputs) => self.render_plan_fields(plan, inputs, i, cx),
            None => self.render_plan_reading(plan, i, &d.item, cx),
        };
        let changed = match page.change_of(plan, i) {
            Some(Change::Changed(n)) => plan.previous.get(n).zip(d.origin.and_then(|o| plan.items.get(o - 1))),
            _ => None,
        };
        let changed = changed.map(|(before, after)| {
            let text = |item: &PlanItem, all: &[PlanItem]| {
                let mut text = lines(item, all);
                let member = item.member.and_then(|id| self.member_of(id));
                text.extend(member.map(|m| format!("Member {}", m.name)));
                let team: Vec<_> = self.team_of(&plan.project).into_iter().cloned().collect();
                text.extend(choice_line(&page.workflow, &team, item.reviewers.as_ref()));
                text
            };
            section(
                "What the agent changed",
                diff_lines(&text(before, &plan.previous), &text(after, &plan.items), cx),
                cx,
            )
        });
        v_flex()
            .gap_4()
            .child(top)
            .child(content)
            .children(changed)
            .children(sent_comment(plan.asked.as_ref().map_or("", |asked| asked.comment_on(d)), cx))
            .child(section("Comment for the agent", Textarea::new(&page.comment).into_any_element(), cx))
            .into_any_element()
    }

    /// The card as text.
    fn render_plan_reading(&self, plan: &Plan, i: usize, item: &PlanItem, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let empty = item.title.trim().is_empty();
        let needed: Vec<usize> = self.plan_page.as_ref().map_or(Vec::new(), |p| {
            let items = p.draft.items.iter().enumerate();
            items.filter(|(_, d)| d.item.waits_on.contains(&(i + 1))).map(|(n, _)| n + 1).collect()
        });
        let description = if item.description.trim().is_empty() {
            div().text_sm().text_color(muted).child("No description.").into_any_element()
        } else {
            div()
                .text_sm()
                .child(crate::app::detail::markdown(("plan-description", i), item.description.clone()).selectable(true))
                .into_any_element()
        };
        let steps = v_flex().gap_1().children(item.steps.iter().map(|step| {
            h_flex()
                .items_start()
                .gap_2()
                .text_sm()
                .child(Icon::new(Lucide::Circle).xsmall().mt(px(4.)).text_color(muted))
                .child(div().flex_1().min_w_0().child(step.clone()))
        }));
        v_flex()
            .gap_4()
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        div().text_lg().font_weight(FontWeight::SEMIBOLD).when(empty, |d| d.text_color(muted)).child(
                            if empty { "No title".to_string() } else { crate::app::widgets::plain_title(&item.title) },
                        ),
                    )
                    .when(item.priority.is_some() || !item.tags.is_empty(), |d| {
                        d.child(
                            h_flex()
                                .gap_1p5()
                                .flex_wrap()
                                .children(item.priority.map(|p| priority_bars(p, cx)))
                                .children(item.tags.iter().map(|t| pill(t.clone().into(), theme::tag_color(t), cx))),
                        )
                    }),
            )
            .children(self.shows_member(plan, item).then(|| {
                let name = self.active_member(item.member).map(|_| self.agent_name("", item.member));
                let name = div().text_sm().child(name.unwrap_or_else(|| "No member".into()));
                let content = v_flex().gap_1().child(name).children(self.archived_member_note(item, cx));
                section("Member", content.into_any_element(), cx)
            }))
            .child(section("Reviewers", self.render_plan_reviewers(plan, item, false, cx), cx))
            .child(description)
            .when(!item.steps.is_empty(), |d| d.child(section("Steps", steps.into_any_element(), cx)))
            .when(!item.waits_on.is_empty(), |d| {
                d.child(section("Waits for", self.plan_links("waits", &item.waits_on, cx), cx))
            })
            .when(!needed.is_empty(), |d| d.child(section("Needed by", self.plan_links("needed", &needed, cx), cx)))
            .into_any_element()
    }

    /// The cards at `positions`. A click selects the card.
    fn plan_links(&self, id: &'static str, positions: &[usize], cx: &mut Context<Self>) -> AnyElement {
        let (muted, hover) = (cx.theme().muted_foreground, cx.theme().muted);
        let radius = cx.theme().radius;
        let items = self.plan_page.as_ref().map(|p| p.draft.items.as_slice()).unwrap_or_default();
        v_flex()
            .gap_0p5()
            .children(positions.iter().filter_map(|n| items.get(n - 1).map(|d| (*n, d))).map(|(n, d)| {
                h_flex()
                    .id((id, n))
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded(radius)
                    .cursor_pointer()
                    .hover(move |d| d.bg(hover))
                    .text_sm()
                    .child(div().flex_none().text_xs().text_color(muted).child(n.to_string()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .when(d.skip, |s| s.line_through().text_color(muted))
                            .child(d.item.title.clone()),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| this.select_plan_card(n - 1, window, cx)))
            }))
            .into_any_element()
    }

    /// A project with no team shows no member (P-138).
    fn shows_member(&self, plan: &Plan, item: &PlanItem) -> bool {
        item.member.is_some() || !self.team_of(&plan.project).is_empty()
    }

    /// Why a card with an archived member has no member.
    fn archived_member_note(&self, item: &PlanItem, cx: &gpui::App) -> Option<AnyElement> {
        let member = self.member_of(item.member?).filter(|m| m.archived_at.is_some())?;
        let text = format!("{} is archived. The workflow decides who does the card.", member.name);
        Some(div().text_xs().text_color(cx.theme().muted_foreground).child(text).into_any_element())
    }

    /// The selector of the member of the card: the team and "No member".
    fn render_plan_member(&self, plan: &Plan, i: usize, item: &PlanItem, cx: &mut Context<Self>) -> AnyElement {
        let current = self.active_member(item.member).map(|m| m.id);
        let label = match current {
            Some(id) => self.agent_name("", Some(id)),
            None => "No member".into(),
        };
        let mut options = vec![("No member".to_string(), None)];
        let team = self.team_of(&plan.project);
        options.extend(team.iter().map(|m| (self.agent_name("", Some(m.id)), Some(m.id))));
        let app = cx.entity().downgrade();
        let button = Button::new("plan-member")
            .child(
                h_flex()
                    .gap_1p5()
                    .child(Icon::new(Lucide::CircleUser).xsmall())
                    .child(label)
                    .child(Icon::new(IconName::ChevronDown).xsmall()),
            )
            .outline()
            .small()
            .dropdown_menu(move |mut menu, _, _| {
                for (label, member) in options.clone() {
                    let app = app.clone();
                    let entry = PopupMenuItem::new(label).checked(member == current);
                    menu = menu.item(entry.on_click(move |_, _, cx| {
                        let _ = app.update(cx, |this, cx| this.change_plan_item(cx, i, |d| d.item.member = member));
                    }));
                }
                menu
            });
        v_flex().items_start().gap_1().child(button).children(self.archived_member_note(item, cx)).into_any_element()
    }

    /// The reviewers of the draft card: the picker or, in the reading view, the value. Then the warnings.
    fn render_plan_reviewers(&self, plan: &Plan, item: &PlanItem, edit: bool, cx: &mut Context<Self>) -> AnyElement {
        let Some(page) = &self.plan_page else { return div().into_any_element() };
        let (wf, choice) = (&page.workflow, item.reviewers.as_ref());
        let team: Vec<_> = self.team_of(&plan.project).into_iter().cloned().collect();
        let many = page.draft.items.len() > 1;
        let muted = cx.theme().muted_foreground;
        let value = if edit {
            self.plan_reviewer_picker.update(cx, |p, _| p.sync(&plan.project, wf, choice));
            let apply = many.then(|| {
                Button::new("plan-reviewers-all")
                    .label("Apply to all cards")
                    .outline()
                    .small()
                    .tooltip("Give these reviewers to all the cards that are not left out")
                    .on_click(cx.listener(|this, _, _, cx| this.apply_plan_reviewers(cx)))
            });
            v_flex().items_start().gap_1().child(self.plan_reviewer_picker.clone()).children(apply).into_any_element()
        } else {
            let (label, note) = summary(wf, &team, choice);
            v_flex()
                .gap_1()
                .child(div().text_sm().child(label))
                .children(note.map(|text| div().text_xs().text_color(muted).child(text)))
                .into_any_element()
        };
        let name_of = |id| self.member_of(id).map(|m| m.name.clone());
        let missing = missing_reviewers(wf, &team, choice, name_of);
        let warnings = wf.draft_reviewers(item, &team).warnings;
        let warnings = missing.into_iter().chain(warnings.iter().map(warning_text)).map(warning_line);
        v_flex().gap_1().child(value).children(warnings).into_any_element()
    }

    /// Takes the choice of the picker for the selected card.
    pub(in crate::app) fn set_draft_card_reviewers(&mut self, choice: Option<CardReviewers>, cx: &mut Context<Self>) {
        let Some(i) = self.plan_page.as_ref().map(|p| p.selected) else { return };
        self.change_plan_item(cx, i, |d| d.item.reviewers = choice);
    }

    /// Shows the reviewers of the final review of the plan (P-154).
    pub(in crate::app) fn render_plan_final_reviewers(
        &self,
        project: &str,
        workflow: &Workflow,
        choice: Option<&CardReviewers>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let team: Vec<_> = self.team_of(project).into_iter().cloned().collect();
        self.plan_final_reviewer_picker.update(cx, |p, _| p.sync(project, workflow, choice));
        let name_of = |id| self.member_of(id).map(|m| m.name.clone());
        let warnings = missing_reviewers(workflow, &team, choice, name_of).into_iter().map(warning_line);
        v_flex()
            .flex_none()
            .gap_1()
            .child(self.plan_final_reviewer_picker.clone())
            .children(warnings)
            .into_any_element()
    }

    /// Saves the reviewers of the final review of the open plan (P-154).
    pub(in crate::app) fn set_plan_final_reviewers(&mut self, choice: Option<CardReviewers>, cx: &mut Context<Self>) {
        let id = self.plan_page.as_ref().map(|p| p.id).or_else(|| {
            let view = self.plans_view?;
            (self.scope == Some(Scope::Project(view.project))).then_some(view.open).flatten()
        });
        let Some(id) = id else { return };
        if self.write(cx, |svc| svc.set_plan_reviewers(&Actor::Human, id, choice.as_ref())) {
            self.notice("Final reviewers saved", cx);
        }
    }

    /// Copies the reviewers of the selected card to all the cards that are not left out.
    fn apply_plan_reviewers(&mut self, cx: &mut Context<Self>) {
        let Some(from) = self.plan_page.as_ref().map(|p| p.selected) else { return };
        self.change_plan(cx, |page| apply_reviewers(&mut page.draft.items, from));
        self.notice("Reviewers applied to all the cards", cx);
    }

    /// The fields of the card.
    fn render_plan_fields(&self, plan: &Plan, inputs: &ItemInputs, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let items = self.plan_page.as_ref().map(|p| p.draft.items.as_slice()).unwrap_or_default();
        let Some(item) = items.get(i).map(|d| &d.item) else { return div().into_any_element() };
        let priorities =
            h_flex().gap_1().children([None, Some(0), Some(1), Some(2), Some(3)].into_iter().map(|p: Option<u8>| {
                let picked = item.priority == p;
                Button::new(("plan-priority", p.map_or(9, usize::from)))
                    .label(p.map_or("None".to_string(), |p| format!("P{p}")))
                    .xsmall()
                    .when(picked, |b| b.primary())
                    .when(!picked, |b| b.outline())
                    .on_click(cx.listener(move |this, _, _, cx| this.change_plan_item(cx, i, |d| d.item.priority = p)))
            }));
        // A card that would make a cycle is not in the list.
        let waits = h_flex().gap_1().flex_wrap().children(
            (1..=items.len()).filter(|n| item.waits_on.contains(n) || can_wait(items, i, n - 1)).map(|n| {
                let on = item.waits_on.contains(&n);
                Button::new(("plan-wait", n))
                    .label(n.to_string())
                    .xsmall()
                    .when(on, |b| b.primary())
                    .when(!on, |b| b.outline())
                    .tooltip(items[n - 1].item.title.clone())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.change_plan_item(cx, i, |d| match d.item.waits_on.iter().position(|x| *x == n) {
                            Some(at) => drop(d.item.waits_on.remove(at)),
                            None => d.item.waits_on.push(n),
                        })
                    }))
            }),
        );
        v_flex()
            .gap_3()
            .child(section("Title", Input::new(&inputs.title).into_any_element(), cx))
            .when(self.shows_member(plan, item), |d| {
                d.child(section("Member", self.render_plan_member(plan, i, item, cx), cx))
            })
            .child(section("Reviewers", self.render_plan_reviewers(plan, item, true, cx), cx))
            .child(section("Description", Textarea::new(&inputs.description).into_any_element(), cx))
            .child(section("Steps", Textarea::new(&inputs.steps).into_any_element(), cx))
            .child(section("Tags", Input::new(&inputs.tags).into_any_element(), cx))
            .child(section("Priority", priorities.into_any_element(), cx))
            .when(items.len() > 1, |d| d.child(section("Waits for", waits.into_any_element(), cx)))
            .into_any_element()
    }

    /// The goal, the decisions, the comment on the whole plan and the cards that the last draft does not have.
    fn render_plan_whole_tab(&self, plan: &Plan, cx: &mut Context<Self>) -> AnyElement {
        let Some(page) = &self.plan_page else { return div().into_any_element() };
        let removed = plan.changes().1;
        let gone = v_flex().gap_2().children(removed.iter().filter_map(|n| plan.previous.get(*n)).map(|item| {
            v_flex().child(div().text_sm().line_through().child(item.title.clone())).child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .line_clamp(3)
                    .text_ellipsis()
                    .child(item.description.clone()),
            )
        }));
        let ready = plan.state == PlanState::Ready;
        let limits = ready.then(|| {
            h_flex().flex_wrap().gap_2().children(page.budget.iter().zip(BUDGET_LABELS).map(|(field, label)| {
                v_flex()
                    .gap_1()
                    .child(section_label(label, cx))
                    .child(div().w(px(100.)).child(Input::new(field).small()))
            }))
        });
        // The plan runs a final review when the cards have different conversations on their own branch.
        let final_review = (ready && !page.same_agent && page.worktrees).then(|| {
            let reviewers =
                self.render_plan_final_reviewers(&plan.project, &page.workflow, plan.reviewers.as_ref(), cx);
            section("Final review", reviewers.into_any_element(), cx)
        });
        v_flex()
            .gap_4()
            .child(section("Goal", div().text_sm().child(plan.goal.clone()).into_any_element(), cx))
            .child(section("Decisions for all the cards", Textarea::new(&page.summary).into_any_element(), cx))
            .children(sent_comment(plan.asked.as_ref().map_or("", |asked| asked.notes.trim()), cx))
            .child(section("Comment on the whole plan", Textarea::new(&page.notes).into_any_element(), cx))
            .when(!removed.is_empty(), |d| d.child(section("Removed in the last draft", gone.into_any_element(), cx)))
            .children(limits)
            .children(final_review)
            .into_any_element()
    }
}

/// Gives the reviewers of the card `from` to the cards that are not left out. No other field changes.
fn apply_reviewers(items: &mut [DraftItem], from: usize) {
    let Some(choice) = items.get(from).map(|d| d.item.reviewers.clone()) else { return };
    for d in items.iter_mut().filter(|d| !d.skip) {
        d.item.reviewers = choice.clone();
    }
}

/// The comment that the agent has and did not answer yet.
fn sent_comment(text: &str, cx: &gpui::App) -> Option<AnyElement> {
    let theme = cx.theme();
    let body = div()
        .px_2()
        .py_1p5()
        .rounded(theme.radius)
        .bg(theme.muted)
        .text_sm()
        .text_color(theme.muted_foreground)
        .child(text.to_string())
        .into_any_element();
    (!text.is_empty()).then(|| section("Sent to the agent", body, cx))
}

fn section(label: &'static str, content: AnyElement, cx: &gpui::App) -> AnyElement {
    v_flex().gap_1p5().child(section_label(label, cx)).child(content).into_any_element()
}

/// The text of a card, one fact on each line, to compare two drafts.
fn lines(item: &PlanItem, all: &[PlanItem]) -> Vec<String> {
    let mut lines = vec![item.title.clone()];
    lines.extend(item.priority.map(|p| format!("Priority P{p}")));
    if !item.tags.is_empty() {
        lines.push(format!("Tags {}", item.tags.join(", ")));
    }
    lines.extend(item.waits_on.iter().filter_map(|n| all.get(n - 1)).map(|d| format!("Waits for {}", d.title)));
    lines.extend(item.description.lines().filter(|l| !l.trim().is_empty()).map(str::to_string));
    lines.extend(item.steps.iter().map(|s| format!("Step: {s}")));
    lines
}

/// The lines that are only in `before`, then the lines that are only in `after`.
pub(super) fn diff_lines(before: &[String], after: &[String], cx: &gpui::App) -> AnyElement {
    let row = |sign: &'static str, text: &String, color: Hsla| {
        h_flex()
            .items_start()
            .gap_2()
            .px_2()
            .bg(color.opacity(0.1))
            .child(div().flex_none().text_color(color).child(sign))
            .child(div().flex_1().min_w_0().child(text.clone()))
    };
    let (red, green) = (cx.theme().danger, theme::hex(theme::GREEN));
    v_flex()
        .text_xs()
        .rounded(cx.theme().radius)
        .overflow_hidden()
        .children(before.iter().filter(|l| !after.contains(l)).map(|l| row("−", l, red)))
        .children(after.iter().filter(|l| !before.contains(l)).map(|l| row("+", l, green)))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(title: &str, skip: bool, members: Option<&[i64]>) -> DraftItem {
        let reviewers = members.map(|m| CardReviewers { project: None, members: m.to_vec() });
        DraftItem {
            item: PlanItem { title: title.into(), reviewers, ..Default::default() },
            skip,
            ..Default::default()
        }
    }

    #[test]
    fn all_the_cards_get_only_the_reviewers() {
        let mut items = vec![card("a", false, None), card("b", false, Some(&[1])), card("c", true, Some(&[2]))];
        apply_reviewers(&mut items, 1);
        assert_eq!(items, [card("a", false, Some(&[1])), card("b", false, Some(&[1])), card("c", true, Some(&[2]))]);
        // A card with no choice makes all of them follow the project.
        items[0].item.reviewers = None;
        apply_reviewers(&mut items, 0);
        assert_eq!(items[1], card("b", false, None));
    }
}
