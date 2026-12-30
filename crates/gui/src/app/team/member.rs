//! The page of one member: the preset, the work, the memory, the cost and the quality.
//! Doc: docs/gui/agents/team.md

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, SharedString, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, IconName, Sizable, h_flex, v_flex};
use kartaro_core::{Actor, Member, MemberWork, PlanState, WorkOwner, age, now};

use crate::app::KartaroApp;
use crate::app::costs::{clickable, cost_row, group};
use crate::app::plan::PlanTab;
use crate::app::workflow::run_icon;

/// The reference of the card and the title of a work.
pub(super) fn work_title(work: &MemberWork) -> String {
    let title = work.title.lines().next().unwrap_or_default();
    match &work.owner {
        WorkOwner::Run(reference, _) | WorkOwner::Task(reference) => {
            format!("{reference}  {}", crate::app::widgets::plain_title(title))
        }
        _ => title.to_string(),
    }
}

/// The kind of a work.
fn work_kind(owner: &WorkOwner) -> &'static str {
    match owner {
        WorkOwner::Run(_, rule) => rule.as_str(),
        WorkOwner::Task(_) => "run agent",
        WorkOwner::Plan(_) => "plan",
        WorkOwner::Schedule(_) => "schedule",
        WorkOwner::Chat(_) => "conversation",
    }
}

/// A section: a title and a box.
pub(super) fn section(title: &'static str, content: AnyElement) -> AnyElement {
    let title = div().px_1().text_sm().font_weight(FontWeight::SEMIBOLD).child(title);
    v_flex().flex_none().gap_2().child(title).child(content).into_any_element()
}

impl KartaroApp {
    pub(super) fn member_page(&self, m: &Member, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let works = self.team.works.get(&m.id).cloned().unwrap_or_default();
        let list = |works: &[MemberWork], empty: &'static str, cx: &mut Context<Self>| {
            let mut rows: Vec<_> = works.iter().enumerate().map(|(i, w)| self.work_row(i, w, cx)).collect();
            if rows.is_empty() {
                let muted = cx.theme().muted_foreground;
                rows.push(div().px_3().py_2().text_sm().text_color(muted).child(empty).into_any_element());
            }
            group(rows, cx)
        };
        let mut page = vec![self.member_top(m, cx), section("Preset", self.member_preset_box(m, cx))];
        // An archived member does no new work.
        if m.archived_at.is_none() || !works.current.is_empty() {
            page.push(section("Working now", list(&works.current, "Idle", cx)));
        }
        page.push(self.render_member_memory(m, cx));
        page.push(self.member_costs_section(m.id, cx));
        page.push(section("Recent work", list(&works.recent, "No work yet", cx)));
        page
    }

    /// The way back, the name and the buttons of the member.
    fn member_top(&self, m: &Member, cx: &mut Context<Self>) -> AnyElement {
        let id = m.id;
        let back = Button::new("member-back").label("Team").icon(IconName::ArrowLeft).ghost().small();
        let back = back.on_click(cx.listener(|this, _, window, cx| {
            let list = |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                this.team.memory.stop_edit();
                this.team.member = None;
                this.reload_team();
                cx.notify();
            };
            this.leave_team_then(list, window, cx);
        }));
        let buttons = if m.archived_at.is_some() {
            let restore = Button::new("member-restore").label("Restore").outline().small();
            h_flex().child(restore.on_click(cx.listener(move |this, _, _, cx| {
                this.write(cx, |svc| svc.restore_member(&Actor::Human, id));
                cx.notify();
            })))
        } else {
            let archive = Button::new("member-archive").label("Archive").outline().small();
            let edit = Button::new("member-edit").label("Edit").outline().small();
            h_flex()
                .gap_1()
                .child(archive.on_click(cx.listener(move |this, _, w, cx| this.ask_archive_member(id, w, cx))))
                // The form takes the place of the notes.
                .child(edit.on_click(cx.listener(move |this, _, w, cx| {
                    this.leave_team_then(move |this, w, cx| this.edit_member(Some(id), w, cx), w, cx)
                })))
        };
        let muted = cx.theme().muted_foreground;
        let archived = m.archived_at.map(|_| div().text_xs().text_color(muted).child("Archived"));
        v_flex()
            .flex_none()
            .gap_2()
            .child(h_flex().child(back))
            .child(
                h_flex()
                    .gap_3()
                    .child(crate::app::widgets::avatar(&m.name, 32., cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_lg()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .truncate()
                                    .child(SharedString::from(m.name.clone())),
                            )
                            .when(!m.use_for.is_empty(), |d| {
                                d.child(div().text_sm().text_color(muted).child(m.use_for.clone()))
                            })
                            .children(archived),
                    )
                    .child(buttons.flex_none()),
            )
            .into_any_element()
    }

    fn member_preset_box(&self, m: &Member, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let row = |label: &'static str, text: String| {
            h_flex()
                .gap_3()
                .px_3()
                .py_2()
                .items_start()
                .text_sm()
                .child(div().flex_none().w_24().text_color(muted).child(label))
                .child(div().flex_1().min_w_0().child(SharedString::from(text)))
                .into_any_element()
        };
        let mut rows = vec![row("Agent", self.member_agent_text(&m.choice))];
        let reserve = !m.reserve.agent.is_empty();
        rows.push(row(
            "Reserve",
            if reserve { self.member_agent_text(&m.reserve) } else { "The one of the project".into() },
        ));
        rows.push(row("Guideline", if m.guideline.is_empty() { "None".into() } else { m.guideline.clone() }));
        group(rows, cx)
    }

    fn member_costs_section(&self, id: i64, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let mut rows = Vec::new();
        match self.team.costs.get(&id) {
            Some(spent) => {
                let label = if spent.cost.is_some() { "All the work" } else { "All the work, cost not reported" };
                rows.push(cost_row(label.into(), spent, cx).into_any_element());
            }
            None => {
                let empty = div().px_3().py_2().text_sm().text_color(muted).child("No agent ran in this time");
                rows.push(empty.into_any_element());
            }
        }
        if let Some(q) = self.team.quality.get(&id) {
            let costs = v_flex()
                .flex_none()
                .items_end()
                .children(q.card_cost().map(|c| div().text_sm().child(c)))
                .children(q.hour_cost().map(|c| div().text_xs().text_color(muted).child(c)));
            let facts = v_flex()
                .flex_1()
                .min_w_0()
                .child(div().text_sm().child("Approved cards"))
                .child(div().text_xs().text_color(muted).child(q.text()));
            rows.push(h_flex().gap_3().px_3().py_2().child(facts).child(costs).into_any_element());
        }
        let title = h_flex()
            .px_1()
            .justify_between()
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child("Cost and quality"))
            .child(self.team_ranges(cx));
        let note = "The approvals belong to the last author. The cost is what the CLI reports; with a subscription it is not a bill.";
        v_flex()
            .flex_none()
            .gap_2()
            .child(title)
            .child(group(rows, cx))
            .child(div().px_1().text_xs().text_color(muted).child(note))
            .into_any_element()
    }

    /// One work. A click opens its card, its plan, its schedule or its conversation.
    fn work_row(&self, index: usize, work: &MemberWork, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let time = match work.ended_at {
            Some(end) => format!("{} ago", age(end, now())),
            None if work.state.active() => age(work.started_at, now()),
            None => "open".into(),
        };
        let list = if work.state.active() { "current" } else { "recent" };
        let row = h_flex()
            .id(SharedString::from(format!("member-work-{list}-{index}")))
            .gap_3()
            .px_3()
            .py_2()
            .child(div().flex_none().child(run_icon(work.state, cx)))
            .child(div().flex_1().min_w_0().text_sm().truncate().child(work_title(work)))
            .child(div().flex_none().text_xs().text_color(muted).child(work_kind(&work.owner)))
            .child(div().flex_none().w_16().text_right().text_xs().text_color(muted).child(time));
        // A discarded plan has no page.
        if matches!(&work.owner, WorkOwner::Plan(id) if !self.project_plans.iter().any(|p| p.plan.id == *id)) {
            return row.into_any_element();
        }
        let owner = work.owner.clone();
        clickable(row, cx)
            .on_click(cx.listener(move |this, _, window, cx| this.open_work(owner.clone(), window, cx)))
            .into_any_element()
    }

    fn open_work(&mut self, owner: WorkOwner, window: &mut Window, cx: &mut Context<Self>) {
        match owner {
            // A dialog opens above the page.
            WorkOwner::Run(reference, _) | WorkOwner::Task(reference) => {
                let _ = self.open_reference(&reference, window, cx);
            }
            WorkOwner::Schedule(id) => self.open_schedule(Some(id), None, window, cx),
            WorkOwner::Chat(id) => self.show_chats(Some(id), window, cx),
            WorkOwner::Plan(id) => {
                let found = self.project_plans.iter().find(|p| p.plan.id == id);
                match found.map(|p| p.plan.state == PlanState::Approved) {
                    Some(true) => self.leave_team_then(move |this, _, cx| this.show_plans(Some(id), cx), window, cx),
                    Some(false) => self.open_plan(id, PlanTab::Card, window, cx),
                    None => {}
                }
            }
        }
    }
}
