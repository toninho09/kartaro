//! Saved filters (G-85): one list in `[[gui.views]]`. Each filter is a view of all projects in the
//! sidebar and an item of the bookmark menu next to the filter box.
//! Doc: docs/gui/layout/views.md

use gpui::prelude::*;
use gpui::{AnyElement, Context, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::Input;
use gpui_component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_component::{Icon, Sizable, h_flex, v_flex};

use super::dialogs::DialogSpec;
use super::{KartaroApp, Scope};

const VIEW_W: f32 = 440.;

impl KartaroApp {
    /// The query of a view with a filter: My tasks or a saved filter. `None` for the other views.
    // decisions (G-23)
    pub(super) fn cross_query(&self) -> Option<String> {
        match self.scope {
            Some(Scope::MyTasks) => self.config.gui.my_tasks_query(),
            Some(Scope::View(i)) => self.config.gui.views.get(i).map(|v| v.query.clone()),
            _ => None,
        }
    }

    /// Opens the dialog of a saved filter. `old` is the name of the filter to change; `None` saves a new one.
    pub(super) fn open_view_dialog(
        &mut self,
        old: Option<String>,
        query: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = old.clone().unwrap_or_default();
        self.view_name_input.update(cx, |s, cx| s.set_value(name, window, cx));
        self.view_query_input.update(cx, |s, cx| s.set_value(query, window, cx));
        self.view_edit = Some(old);
        let spec = DialogSpec {
            width: VIEW_W,
            title: |app, _, _| {
                let text = if matches!(app.view_edit, Some(Some(_))) { "Change filter" } else { "Save filter" };
                div().child(text).into_any_element()
            },
            body: |app, _, cx| app.render_view_dialog(cx),
            footer: None,
        };
        self.open_dialog(spec, window, cx);
    }

    fn render_view_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .gap_3()
            .py_1()
            .child(div().text_sm().child("Name"))
            .child(Input::new(&self.view_name_input))
            .child(div().text_sm().child("Query"))
            .child(Input::new(&self.view_query_input))
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("view-cancel")
                            .label("Cancel")
                            .ghost()
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.try_close_dialog(window, cx))),
                    )
                    .child(
                        Button::new("view-save")
                            .label("Save")
                            .primary()
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.save_view(window, cx))),
                    ),
            )
            .into_any_element()
    }

    /// Saves the filter of the dialog in `config.toml`.
    pub(super) fn save_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(old) = self.view_edit.clone() else { return };
        let name = self.view_name_input.read(cx).value().to_string();
        let query = self.view_query_input.read(cx).value().to_string();
        if let Err(e) = self.config.gui.save_view(old.as_deref(), &name, &query) {
            self.error(e.to_string(), cx);
            return;
        }
        self.save_config(cx);
        self.view_edit = None;
        self.close_dialog_to_settings(window, cx);
        self.reload(cx);
        cx.notify();
    }

    /// Moves the saved filter `index` up (`delta` < 0) or down in the sidebar (G-94).
    /// The current view keeps its filter.
    pub(super) fn move_view(&mut self, index: usize, delta: isize, cx: &mut Context<Self>) {
        let views = &mut self.config.gui.views;
        let Some(to) = index.checked_add_signed(delta).filter(|to| *to < views.len()) else { return };
        views.swap(index, to);
        self.scope = match self.scope {
            Some(Scope::View(i)) if i == index => Some(Scope::View(to)),
            Some(Scope::View(i)) if i == to => Some(Scope::View(index)),
            other => other,
        };
        self.save_config(cx);
        self.reload(cx);
        cx.notify();
    }

    /// Deletes the saved filter `index`. The view of the filter goes to My tasks.
    pub(super) fn ask_delete_view(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let heading = format!("Delete the filter \u{201c}{name}\u{201d}?");
        let run = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| this.delete_view(&name, cx);
        self.ask_delete(heading, "The cards stay. You cannot undo this.", "Delete", run, window, cx);
    }

    fn delete_view(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(index) = self.config.gui.views.iter().position(|v| v.name == name) else { return };
        self.config.gui.views.remove(index);
        self.scope = match self.scope {
            Some(Scope::View(i)) if i == index => Some(Scope::MyTasks),
            Some(Scope::View(i)) if i > index => Some(Scope::View(i - 1)),
            other => other,
        };
        self.save_config(cx);
        self.reload(cx);
        cx.notify();
    }

    /// Puts the query of the saved filter `index` in the filter box of the current board.
    pub(super) fn apply_view(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(query) = self.config.gui.views.get(index).map(|v| v.query.clone()) else { return };
        // `set_value` sends no change event, so this function reloads the board.
        self.search.update(cx, |s, cx| s.set_value(query, window, cx));
        self.reload(cx);
        cx.notify();
    }

    /// The bookmark button next to the filter box: "Save current filter…" and the saved filters.
    pub(super) fn render_views_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let weak = cx.entity().downgrade();
        let query = self.search.read(cx).value().trim().to_string();
        let names: Vec<String> = self.config.gui.views.iter().map(|v| v.name.clone()).collect();
        Button::new("saved-filters")
            .icon(Icon::new(gpui_kit_assets::IconName::Bookmark))
            .outline()
            .small()
            .tooltip("Saved filters")
            .dropdown_menu(move |mut menu: PopupMenu, _, _| {
                let save = weak.clone();
                let save_query = query.clone();
                menu = menu.item(PopupMenuItem::new("Save current filter…").disabled(query.is_empty()).on_click(
                    move |_, window, cx| {
                        let query = save_query.clone();
                        let _ = save.update(cx, |this, cx| this.open_view_dialog(None, query, window, cx));
                    },
                ));
                if !names.is_empty() {
                    menu = menu.separator();
                }
                for (i, name) in names.iter().enumerate() {
                    let weak = weak.clone();
                    menu = menu.item(PopupMenuItem::new(name.clone()).on_click(move |_, window, cx| {
                        let _ = weak.update(cx, |this, cx| this.apply_view(i, window, cx));
                    }));
                }
                menu
            })
    }
}

/// The context menu of a saved filter in the sidebar: Change, Delete.
pub(super) fn view_menu(
    mut menu: PopupMenu,
    name: String,
    query: String,
    app: gpui::WeakEntity<KartaroApp>,
) -> PopupMenu {
    let edit = app.clone();
    let delete = name.clone();
    menu = menu.item(PopupMenuItem::new("Edit…").on_click(move |_, window, cx| {
        let (name, query) = (name.clone(), query.clone());
        let _ = edit.update(cx, |this, cx| this.open_view_dialog(Some(name), query, window, cx));
    }));
    menu.item(PopupMenuItem::new("Delete…").on_click(move |_, window, cx| {
        let _ = app.update(cx, |this, cx| this.ask_delete_view(delete.clone(), window, cx));
    }))
}
