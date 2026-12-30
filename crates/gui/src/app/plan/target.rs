//! The menu "Target": the branch where a plan starts and merges (P-d20261230).
//! Doc: docs/gui/agents/plan-draft.md

use gpui::prelude::*;
use gpui::{AnyElement, Context, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputState};
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use gpui_component::{ActiveTheme, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::journal::OrLog;
use kartaro_core::{Actor, Plan, merge};

use super::super::KartaroApp;
use crate::theme::px;

/// The name of the base branch of the project in the menu.
fn base_label(base: &str) -> String {
    if base.is_empty() { "base branch".into() } else { format!("{base} (base branch)") }
}

/// The branches of the menu: the branches of the repository and the selected one, which can be new.
fn choices(mut branches: Vec<String>, base: &str, target: &str) -> Vec<String> {
    branches.retain(|b| b != base || b == target);
    if !target.is_empty() && !branches.iter().any(|b| b == target) {
        branches.insert(0, target.into());
    }
    branches
}

impl KartaroApp {
    /// The target of the plan `id`, when it is not the base branch of the project.
    pub(in crate::app) fn plan_target(&self, id: i64) -> Option<String> {
        self.svc.plan(id).or_log("read.plan").map(|p| p.target_branch).filter(|t| !t.is_empty())
    }

    pub(super) fn plan_target_menu(&self, plan: &Plan, base: &str, cx: &mut Context<Self>) -> AnyElement {
        let weak = cx.entity().downgrade();
        let (id, project, target) = (plan.id, plan.project.clone(), plan.target_branch.clone());
        let base = base.to_string();
        let label = if target.is_empty() { base_label(&base) } else { target.clone() };
        let menu = Button::new("plan-target")
            .label(format!("Target: {label}"))
            .icon(Lucide::GitBranch)
            .ghost()
            .small()
            .tooltip("The plan starts at this branch and merges into it")
            .dropdown_menu(move |menu, _, cx| {
                let branches = weak
                    .update(cx, |this, _| this.svc.repo_path(&project).or_log("read.repo_path").flatten())
                    .ok()
                    .flatten()
                    .map(|repo| merge::targets(&repo))
                    .unwrap_or_default();
                let mut menu = menu.scrollable(true).max_h(px(320.));
                let options = choices(branches, &base, &target).into_iter().map(|b| (b.clone(), b));
                for (label, value) in std::iter::once((base_label(&base), String::new())).chain(options) {
                    let weak = weak.clone();
                    let item = PopupMenuItem::new(label).checked(value == target);
                    menu = menu.item(item.on_click(move |_, _, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.write(cx, |svc| svc.set_plan_target(&Actor::Human, id, &value));
                            cx.notify();
                        });
                    }));
                }
                let weak = weak.clone();
                menu.separator().item(PopupMenuItem::new("New branch…").on_click(move |_, window, cx| {
                    // A menu gives the focus back after its click, so the dialog opens after it.
                    let weak = weak.clone();
                    window.defer(cx, move |window, cx| {
                        let _ = weak.update(cx, |this, cx| this.open_plan_target(id, window, cx));
                    });
                }))
            });
        div().flex_none().child(menu).into_any_element()
    }

    /// The dialog with the name of a new target branch.
    pub(in crate::app) fn open_plan_target(&self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("feat/my-feature"));
        let field = name.clone();
        let app = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let (app, input) = (app.clone(), name.clone());
            let save =
                Button::new("save-plan-target").label("Select").primary().small().on_click(move |_, window, cx| {
                    let branch = input.read(cx).value().trim().to_string();
                    let _ = app.update(cx, |this, cx| {
                        if branch.is_empty() {
                            this.error("Write the name of the branch", cx);
                        } else if this.write(cx, |svc| svc.set_plan_target(&Actor::Human, id, &branch)) {
                            window.close_dialog(cx);
                        }
                    });
                });
            let cancel = Button::new("cancel-plan-target")
                .label("Cancel")
                .ghost()
                .small()
                .on_click(|_, window, cx| window.close_dialog(cx));
            dialog.title(format!("New target branch of plan #{id}")).w(px(420.)).on_ok(|_, _, _| false).child(
                v_flex()
                    .gap_4()
                    .text_sm()
                    .child(
                        div()
                            .text_color(cx.theme().muted_foreground)
                            .child("\"Create cards\" makes this branch at the base branch of the project."),
                    )
                    .child(Input::new(&name).small())
                    .child(h_flex().gap_2().justify_end().child(cancel).child(save)),
            )
        });
        // `open_dialog` focuses the dialog. Focus the name after it.
        field.update(cx, |input, cx| input.focus(window, cx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_has_the_base_one_time_and_the_new_branch() {
        let branches = || vec!["dev".to_string(), "main".into()];
        assert_eq!(choices(branches(), "main", ""), ["dev"]);
        assert_eq!(choices(branches(), "main", "dev"), ["dev"]);
        assert_eq!(choices(branches(), "main", "feat/x"), ["feat/x", "dev"]);
        assert_eq!(choices(branches(), "", ""), ["dev", "main"]);
    }
}
