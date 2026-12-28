//! The archive of a plan (P-82): the button, the confirmation and the two actions (G-150).

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_app::plans::archive_text;
use kartaro_core::{Actor, PlanProgress};

use super::super::KartaroApp;
use super::super::dialogs::{CONFIRM_W, DialogSpec};
use super::list::PlansView;
use crate::theme;

impl KartaroApp {
    /// "Archive" or "Unarchive" of an approved plan. `label`: with its text, else only the icon.
    pub(super) fn archive_button(&self, p: &PlanProgress, label: bool, cx: &mut Context<Self>) -> Button {
        let (id, archived) = (p.plan.id, p.plan.archived);
        let (icon, text, tooltip) = if archived {
            (Lucide::ArchiveRestore, "Unarchive", "Unarchive plan")
        } else {
            (Lucide::Archive, "Archive", "Archive plan")
        };
        Button::new(("plan-archive", id as u64))
            .icon(icon)
            .ghost()
            .xsmall()
            .tooltip(tooltip)
            .when(label, |b| b.label(text))
            .on_click(cx.listener(move |this, _, window, cx| {
                // The row under the button opens the plan.
                cx.stop_propagation();
                if archived {
                    this.unarchive_plan(id, cx);
                } else {
                    this.open_archive_confirm(id, window, cx);
                }
            }))
    }

    fn open_archive_confirm(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        self.archive_confirm = Some(id);
        let spec = DialogSpec {
            width: CONFIRM_W,
            title: |_, _, _| Self::title_part("Confirm"),
            body: |app, _, cx| app.render_archive_confirm(cx),
            footer: None,
        };
        self.open_dialog(spec, window, cx);
    }

    fn render_archive_confirm(&self, cx: &mut Context<Self>) -> AnyElement {
        let plan = self.archive_confirm.and_then(|id| self.project_plans.iter().find(|p| p.plan.id == id));
        let Some(p) = plan else { return div().into_any_element() };
        let id = p.plan.id;
        let (note, warning) = archive_text(p);
        let question = theme::question_color();
        v_flex()
            .gap_4()
            .py_2()
            .child(div().text_base().font_weight(FontWeight::MEDIUM).child(format!("Archive plan #{id}?")))
            .child(div().text_sm().text_color(cx.theme().muted_foreground).child(note))
            .children(
                warning.map(|text| {
                    div().p_2().rounded(cx.theme().radius).bg(question.opacity(0.14)).text_sm().child(text)
                }),
            )
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("plan-archive-cancel")
                            .label("Cancel")
                            .ghost()
                            .small()
                            .on_click(cx.listener(|_, _, window, cx| window.close_dialog(cx))),
                    )
                    .child(Button::new("plan-archive-confirm").label("Archive").primary().small().on_click(
                        cx.listener(move |this, _, window, cx| {
                            window.close_dialog(cx);
                            this.archive_plan(id, cx);
                        }),
                    )),
            )
            .into_any_element()
    }

    fn archive_plan(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.write(cx, |svc| svc.archive_plan(&Actor::Human, id)) {
            // From the progress page, go back to the list.
            if let Some(view) = self.plans_view.filter(|v| v.open == Some(id)) {
                self.plans_view = Some(PlansView { open: None, ..view });
            }
            self.notice(format!("Archived plan #{id}"), cx);
        }
    }

    fn unarchive_plan(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.write(cx, |svc| svc.unarchive_plan(&Actor::Human, id)) {
            self.notice(format!("Unarchived plan #{id}"), cx);
        }
    }
}
