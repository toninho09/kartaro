//! The Sidebar page of Settings (G-94): the saved filters (G-85) and the project groups (G-93).
//! Doc: docs/gui/settings/general.md

use gpui::prelude::*;
use gpui::{AnyElement, Context, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, Disableable, Icon, IconName, Sizable, h_flex, v_flex};

use super::{hint, page, rows, settings_group};
use crate::app::KartaroApp;
use crate::app::dialogs::PendingDiscard;

impl KartaroApp {
    /// Opens a dialog in the place of Settings. A text that is not saved asks first.
    fn open_from_settings(&mut self, pending: PendingDiscard, window: &mut Window, cx: &mut Context<Self>) {
        let edited = self.has_unsaved_changes(cx);
        self.open_discard(pending, window, cx);
        if !edited {
            self.discard_changes(window, cx);
        }
    }

    pub(super) fn render_sidebar_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let gui = &self.config.gui;

        let mut filters = Vec::new();
        let count = gui.views.len();
        for (i, v) in gui.views.iter().enumerate() {
            let (name, query, delete) = (v.name.clone(), v.query.clone(), v.name.clone());
            let buttons = h_flex()
                .gap_0p5()
                .child(
                    icon_button(("view-up", i), IconName::ArrowUp, "Move up", i == 0)
                        .on_click(cx.listener(move |this, _, _, cx| this.move_view(i, -1, cx))),
                )
                .child(
                    icon_button(("view-down", i), IconName::ArrowDown, "Move down", i + 1 == count)
                        .on_click(cx.listener(move |this, _, _, cx| this.move_view(i, 1, cx))),
                )
                .child(icon_button(("view-edit", i), gpui_kit_assets::IconName::Pencil, "Change…", false).on_click(
                    cx.listener(move |this, _, window, cx| {
                        let pending = PendingDiscard::View(name.clone(), query.clone());
                        this.open_from_settings(pending, window, cx);
                    }),
                ))
                .child(icon_button(("view-delete", i), IconName::Delete, "Delete", false).on_click(
                    cx.listener(move |this, _, window, cx| this.ask_delete_view(delete.clone(), window, cx)),
                ));
            filters.push(item_row(
                Icon::new(gpui_kit_assets::IconName::Bookmark),
                v.name.clone(),
                v.query.clone(),
                buttons,
                cx,
            ));
        }
        if filters.is_empty() {
            filters.push(hint("No saved filter. Type a search on a board, then click the bookmark icon.", cx));
        }

        let mut groups = Vec::new();
        let count = gui.groups.len();
        for (i, g) in gui.groups.iter().enumerate() {
            let name = g.name.clone();
            let (up, down, rename, delete) = (name.clone(), name.clone(), name.clone(), name.clone());
            let buttons = h_flex()
                .gap_0p5()
                .child(
                    icon_button(("group-up", i), IconName::ArrowUp, "Move up", i == 0)
                        .on_click(cx.listener(move |this, _, _, cx| this.move_group(&up, -1, cx))),
                )
                .child(
                    icon_button(("group-down", i), IconName::ArrowDown, "Move down", i + 1 == count)
                        .on_click(cx.listener(move |this, _, _, cx| this.move_group(&down, 1, cx))),
                )
                .child(icon_button(("group-rename", i), gpui_kit_assets::IconName::Pencil, "Rename…", false).on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.open_from_settings(PendingDiscard::Group(Some(rename.clone())), window, cx);
                    }),
                ))
                .child(
                    icon_button(("group-delete", i), IconName::Delete, "Delete (the projects stay)", false)
                        .on_click(cx.listener(move |this, _, window, cx| this.ask_remove_group(&delete, window, cx))),
                );
            let projects = match g.projects.len() {
                1 => "1 project".to_string(),
                n => format!("{n} projects"),
            };
            groups.push(item_row(IconName::Folder.into(), name, projects, buttons, cx));
        }
        if groups.is_empty() {
            groups.push(hint("No group. A group puts projects together in the project switcher.", cx));
        }
        let groups = v_flex().child(rows(groups, cx)).child(h_flex().py_2().child(
            Button::new("new-group").icon(IconName::Plus).label("New group…").outline().small().on_click(cx.listener(
                |this, _, window, cx| {
                    this.open_from_settings(PendingDiscard::Group(None), window, cx);
                },
            )),
        ));

        page([
            settings_group(Icon::new(gpui_kit_assets::IconName::Bookmark), "Saved filters", rows(filters, cx), cx),
            settings_group(IconName::Folder.into(), "Project groups", groups, cx),
            div()
                .text_xs()
                .text_color(muted)
                .child("A right click on a project in the project switcher pins it or moves it to a group.")
                .into_any_element(),
        ])
    }
}

/// A small icon button with a tooltip.
fn icon_button(id: impl Into<gpui::ElementId>, icon: impl Into<Icon>, tooltip: &'static str, disabled: bool) -> Button {
    Button::new(id).icon(icon).ghost().xsmall().tooltip(tooltip).disabled(disabled)
}

/// One row of a list: an icon, a name and a muted detail, then the buttons.
fn item_row(icon: Icon, name: String, detail: String, buttons: impl IntoElement, cx: &gpui::App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    h_flex()
        .gap_2()
        .py_1p5()
        .items_center()
        .child(icon.small().text_color(muted))
        .child(div().text_sm().flex_none().child(name))
        .child(div().flex_1().min_w_0().truncate().text_xs().text_color(muted).child(detail))
        .child(buttons)
        .into_any_element()
}
