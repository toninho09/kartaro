//! The menu "Waits for": the plans that must finish before a card of a plan starts (P-85, G-153).

use gpui::prelude::*;
use gpui::{AnyElement, Context, div};
use gpui_component::Sizable;
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit_assets::IconName as Lucide;
use kartaro_app::plans::{NO_OTHER_PLAN, WAITS_TIP, wait_choices, waits_label};
use kartaro_core::journal::OrLog;
use kartaro_core::{Actor, Plan};

use super::super::KartaroApp;

impl KartaroApp {
    pub(super) fn plan_waits_menu(&self, plan: &Plan, cx: &mut Context<Self>) -> AnyElement {
        let weak = cx.entity().downgrade();
        let label = waits_label(plan);
        let plan = plan.clone();
        let menu =
            Button::new("plan-waits").label(label).icon(Lucide::Link).ghost().small().tooltip(WAITS_TIP).dropdown_menu(
                move |mut menu, _, cx| {
                    let list = weak.update(cx, |this, _| this.plan_choices(&plan)).unwrap_or_default();
                    if list.is_empty() {
                        return menu.item(PopupMenuItem::new(NO_OTHER_PLAN).disabled(true));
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
                },
            );
        div().flex_none().child(menu).into_any_element()
    }

    /// The page of a draft can open with no project in the scope, so the list comes from the database.
    fn plan_choices(&self, plan: &Plan) -> Vec<(i64, String, bool)> {
        let Some(project) = self.projects.iter().find(|p| p.key == plan.project) else { return Vec::new() };
        let plans = self.svc.project_plans(project.id).or_log("read.project_plans").unwrap_or_default();
        wait_choices(plan, &plans)
    }
}
