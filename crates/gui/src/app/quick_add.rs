//! The small Quick add window: a title and a project. `Enter` puts the card in Backlog (G-28).
//! The global shortcut opens it; it closes after the card is made, with Escape, or on a click outside.
//! Doc: docs/gui/input.md

use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, Entity, FocusHandle, FontWeight, SharedString, Subscription, WeakEntity, Window,
    WindowBounds, WindowKind, WindowOptions, div, linear_color_stop, linear_gradient, size,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use gpui_component::{ActiveTheme, Icon, IconName, Root, Sizable, h_flex, v_flex};
use kartaro_core::journal::OrLog;
use kartaro_core::{Actor, NewTask, Project, Status};

use super::{Close, KartaroApp};
use crate::theme::px;
use crate::{menubar, theme};

/// The width of the window.
const W: f32 = 420.;
/// The height of the window.
const H: f32 = 168.;

/// Opens the Quick add window. A small window that is open already closes first.
pub(crate) fn open(app: WeakEntity<KartaroApp>, cx: &mut App) {
    menubar::close_popup(cx);
    let popup_bounds = match cx.has_global::<menubar::MenuBar>() {
        true => cx.global::<menubar::MenuBar>().popup_bounds(size(px(W), px(H)), cx),
        false => None,
    };
    let (display_id, window_bounds) = match popup_bounds {
        Some((display_id, bounds)) => (display_id, bounds),
        None => (None, Bounds::centered(None, size(px(W), px(H)), cx)),
    };
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(window_bounds)),
        titlebar: None,
        kind: WindowKind::PopUp,
        display_id,
        is_movable: false,
        ..Default::default()
    };
    cx.open_window(options, move |window, cx| {
        let view = cx.new(|cx| QuickAddWindow::new(app.clone(), window, cx));
        if cx.has_global::<menubar::MenuBar>() {
            cx.global_mut::<menubar::MenuBar>().popup = Some(window.window_handle());
        }
        cx.new(|cx| Root::new(view, window, cx))
    })
    .detach();
}

/// The Quick add window: the title field, the project selector and "Add".
struct QuickAddWindow {
    app: WeakEntity<KartaroApp>,
    title: Entity<InputState>,
    /// The projects that are not archived.
    projects: Vec<Project>,
    project_id: Option<i64>,
    error: Option<SharedString>,
    focus: FocusHandle,
    was_active: bool,
    _subs: Vec<Subscription>,
}

impl QuickAddWindow {
    fn new(app: WeakEntity<KartaroApp>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (projects, default_id) = app
            .update(cx, |app, _| {
                let projects = app.svc.list_projects().or_log("read.list_projects").unwrap_or_default();
                let current = app.project().map(|p| p.id);
                let default = current
                    .filter(|id| projects.iter().any(|p| p.id == *id))
                    .or_else(|| projects.first().map(|p| p.id));
                (projects, default)
            })
            .unwrap_or_default();
        let title = cx.new(|cx| InputState::new(window, cx).placeholder("Task title"));
        let subs = vec![
            cx.subscribe_in(&title, window, |this, _, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.add(window, cx);
                }
            }),
            // A click outside of the window takes the focus: close.
            cx.observe_window_activation(window, |this, window, _| {
                if window.is_window_active() {
                    this.was_active = true;
                } else if this.was_active {
                    window.remove_window();
                }
            }),
        ];
        // The window must become active: the close on a click outside needs one activation first.
        window.activate_window();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        title.update(cx, |state, cx| state.focus(window, cx));
        Self {
            app,
            title,
            projects,
            project_id: default_id,
            error: None,
            focus,
            was_active: window.is_window_active(),
            _subs: subs,
        }
    }

    /// Creates the card in Backlog for the selected project, then closes the window.
    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.title.read(cx).value().trim().to_string();
        if title.is_empty() {
            self.error = Some("Enter a title".into());
            cx.notify();
            return;
        }
        let Some(key) = self.project().map(|p| p.key.clone()) else {
            self.error = Some("No project to add the card to".into());
            cx.notify();
            return;
        };
        let new = NewTask { title, status: Some(Status::Backlog), ..Default::default() };
        // `try_write` makes the board again, so that the new card is visible at once.
        let result = self.app.update(cx, |app, cx| {
            app.try_write(cx, |svc| svc.create_task(&Actor::Human, &key, new)).map_err(|e| e.to_string())
        });
        match result {
            Ok(Ok(_)) => window.remove_window(),
            Ok(Err(e)) => {
                self.error = Some(e.into());
                cx.notify();
            }
            Err(_) => window.remove_window(),
        }
    }

    /// The selected project.
    fn project(&self) -> Option<&Project> {
        self.projects.iter().find(|p| Some(p.id) == self.project_id)
    }
}

impl Render for QuickAddWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        // The selector shows the name of each project (the key is the value).
        let current_name =
            self.project().map(|p| SharedString::from(p.name.clone())).unwrap_or_else(|| "No project".into());
        let weak = cx.entity().downgrade();
        let projects = self.projects.clone();
        let selector = Button::new("quick-project")
            .child(
                // A long name stops with an ellipsis, so the title "Quick add" stays visible.
                h_flex()
                    .gap_1()
                    .child(div().max_w(px(220.)).truncate().child(current_name))
                    .child(Icon::new(IconName::ChevronDown).xsmall()),
            )
            .outline()
            .small()
            .dropdown_menu(move |mut menu, _, _| {
                for p in &projects {
                    let weak = weak.clone();
                    let id = p.id;
                    menu = menu.item(PopupMenuItem::new(p.name.clone()).on_click(move |_, _, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.project_id = Some(id);
                            cx.notify();
                        });
                    }));
                }
                menu
            });
        v_flex()
            .id("quick-add")
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &Close, window, _| window.remove_window()))
            .size_full()
            .bg(t.background)
            .p_4()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .size(px(22.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(6.))
                            .bg(linear_gradient(
                                135.,
                                linear_color_stop(theme::hex(theme::ACCENT), 0.),
                                linear_color_stop(theme::hex(theme::VIOLET), 1.),
                            ))
                            .child(Icon::new(IconName::Plus).xsmall().text_color(gpui::white())),
                    )
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child("Quick add"))
                    .child(div().flex_1())
                    .child(selector),
            )
            .child(Input::new(&self.title).small())
            .when_some(self.error.clone(), |d, e| {
                d.child(div().text_xs().text_color(crate::theme::text_color(t.danger, cx)).child(e))
            })
            .child(
                h_flex().justify_end().child(
                    Button::new("quick-add-card")
                        .icon(IconName::Plus)
                        .label("Add")
                        .primary()
                        .small()
                        .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
                ),
            )
    }
}
