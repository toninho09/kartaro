//! The menu "Waits for": the plans that must finish before a card of a plan starts (P-85, G-153).
//! Doc: docs/gui/agents/plan-draft.md

use gpui::prelude::*;
use gpui::{AnyElement, Context, div};
use gpui_component::Sizable;
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::journal::OrLog;
use kartaro_core::{Actor, Plan, PlanProgress};

use super::super::KartaroApp;

/// The length of a goal in the menu, in characters.
const GOAL_LEN: usize = 60;

/// The number and the start of the goal of a plan.
fn item_label(plan: &Plan) -> String {
    let goal = plan.goal.lines().next().unwrap_or_default();
    let mut text: String = goal.chars().take(GOAL_LEN).collect();
    if text.len() < goal.len() {
        text.push('…');
    }
    format!("#{} {text}", plan.id)
}

/// The plans of the menu of `plan`, with `true` for a selected plan. A finished plan shows only when it is
/// selected, because it holds nothing.
fn choices(plan: &Plan, plans: &[PlanProgress]) -> Vec<(i64, String, bool)> {
    plans
        .iter()
        .filter(|p| p.plan.id != plan.id)
        .map(|p| (p, plan.waits_on.iter().any(|w| w.id == p.plan.id)))
        .filter(|(p, picked)| *picked || !p.finished())
        .map(|(p, picked)| (p.plan.id, item_label(&p.plan), picked))
        .collect()
}

impl KartaroApp {
    pub(super) fn plan_waits_menu(&self, plan: &Plan, cx: &mut Context<Self>) -> AnyElement {
        let weak = cx.entity().downgrade();
        let numbers: Vec<_> = plan.waits_on.iter().map(|w| format!("#{}", w.id)).collect();
        let label = if numbers.is_empty() { "No plan".to_string() } else { numbers.join(", ") };
        let plan = plan.clone();
        let menu = Button::new("plan-waits")
            .label(format!("Waits for: {label}"))
            .icon(Lucide::Link)
            .ghost()
            .small()
            .tooltip("The cards start after these plans finish. With worktrees, their code must also be merged")
            .dropdown_menu(move |mut menu, _, cx| {
                let list = weak.update(cx, |this, _| this.plan_choices(&plan)).unwrap_or_default();
                if list.is_empty() {
                    return menu.item(PopupMenuItem::new("The project has no other open plan").disabled(true));
                }
                let picked: Vec<i64> = list.iter().filter(|(_, _, on)| *on).map(|(id, ..)| *id).collect();
                for (other, text, on) in list {
                    let (weak, id) = (weak.clone(), plan.id);
                    let mut waits = picked.clone();
                    if on {
                        waits.retain(|w| *w != other)
                    } else {
                        waits.push(other)
                    }
                    menu = menu.item(PopupMenuItem::new(text).checked(on).on_click(move |_, _, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.write(cx, |svc| svc.set_plan_waits(&Actor::Human, id, &waits));
                            cx.notify();
                        });
                    }));
                }
                menu.scrollable(true)
            });
        div().flex_none().child(menu).into_any_element()
    }

    /// The page of a draft can open with no project in the scope, so the list comes from the database.
    fn plan_choices(&self, plan: &Plan) -> Vec<(i64, String, bool)> {
        let Some(project) = self.projects.iter().find(|p| p.key == plan.project) else { return Vec::new() };
        let plans = self.svc.project_plans(project.id).or_log("read.project_plans").unwrap_or_default();
        choices(plan, &plans)
    }
}

#[cfg(test)]
mod tests {
    use kartaro_core::workflow::AgentChoice;
    use kartaro_core::{PlanItem, Service, Status, TaskUpdate};

    use super::*;

    #[test]
    fn the_menu_has_the_open_plans_and_the_selected_plans() {
        let mut s = Service::open_in_memory().unwrap();
        let project = s.create_project("api", "API").unwrap().id;
        let mut plan = |goal: &str| s.start_plan(&Actor::Human, "api", goal, AgentChoice::of("claude")).unwrap().id;
        let (done, open, me) = (plan("done"), plan(&"g".repeat(70)), plan("me"));
        let items = [PlanItem { title: "a".into(), ..Default::default() }];
        s.propose_plan(&Actor::Agent("claude".into()), done, None, &items).unwrap();
        let card = s.approve_plan(&Actor::Human, done, "", &items, Status::Todo, false).unwrap().remove(0);
        let up = TaskUpdate { status: Some(Status::Done), ..Default::default() };
        s.update_task(&Actor::Human, &card.reference, up).unwrap();
        let list = |s: &Service| choices(&s.plan(me).unwrap(), &s.project_plans(project).unwrap());
        let long = format!("#{open} {}…", "g".repeat(60));
        assert_eq!(list(&s), [(open, long.clone(), false)]);
        s.set_plan_waits(&Actor::Human, me, &[done]).unwrap();
        assert_eq!(list(&s), [(open, long, false), (done, format!("#{done} done"), true)]);
    }
}
