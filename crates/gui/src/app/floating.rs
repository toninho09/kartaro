//! The floating card window: one card in a small window above other apps (G-48).
//! Doc: docs/gui/system/windows-notifications.md

use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, FocusHandle, FontWeight, WeakEntity, Window, WindowBounds, WindowKind, WindowOptions, div,
    point, size,
};
use gpui_component::Root;
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, IconName, Sizable, h_flex, v_flex};
use kartaro_core::journal;
use kartaro_core::{TaskDetail, age, now};

use super::{Close, KartaroApp, avatar, owner_chip, tooltip_text};
use crate::theme::px;
use crate::{menubar, theme};

/// The width of the window.
const W: f32 = 320.;
/// The height of the window.
const H: f32 = 400.;
/// The maximum number of comments and log lines in the list.
const MAX_ITEMS: usize = 20;

/// The small window that follows one card. One window exists at a time: a new card changes
/// its content.
pub(super) struct FloatingWindow {
    app: WeakEntity<KartaroApp>,
    reference: String,
    detail: Option<TaskDetail>,
    focus: FocusHandle,
}

/// Opens the floating window for `reference`, or changes the card of the open window.
pub(crate) fn open(app: WeakEntity<KartaroApp>, reference: &str, cx: &mut App) {
    let existing = app.update(cx, |app, _| app.floating.take()).ok().flatten();
    if let Some((handle, view)) = existing {
        let reference = reference.to_string();
        let alive = handle
            .update(cx, |_, window, cx| {
                view.update(cx, |f, cx| f.set_reference(&reference, cx));
                window.activate_window();
            })
            .is_ok();
        if alive {
            let _ = app.update(cx, |app, _| app.floating = Some((handle, view)));
            return;
        }
    }
    let size = size(px(W), px(H));
    let saved = app.read_with(cx, |app, _| app.config.gui.floating_x.zip(app.config.gui.floating_y)).ok().flatten();
    let bounds = saved
        .and_then(|(x, y)| crate::on_display(Bounds::new(point(gpui::px(x), gpui::px(y)), size), cx))
        .unwrap_or_else(|| Bounds::centered(None, size, cx));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        kind: WindowKind::PopUp,
        is_movable: true,
        ..Default::default()
    };
    let weak = app.clone();
    let reference = reference.to_string();
    cx.open_window(options, move |window, cx| {
        let view = cx.new(|cx| FloatingWindow::new(weak.clone(), reference.clone(), window, cx));
        let handle = window.window_handle();
        let _ = weak.update(cx, |app, _| app.floating = Some((handle, view.clone())));
        cx.new(|cx| Root::new(view, window, cx))
    })
    .detach();
}

impl FloatingWindow {
    fn new(app: WeakEntity<KartaroApp>, reference: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // The next window opens at this position. The app saves the config at quit.
        cx.observe_window_bounds(window, |this, window, cx| {
            let origin = window.bounds().origin;
            let _ = this.app.update(cx, |app, _| {
                app.config.gui.floating_x = Some(f32::from(origin.x));
                app.config.gui.floating_y = Some(f32::from(origin.y));
            });
        })
        .detach();
        let detail =
            app.update(cx, |app, _| journal::found("read.task_detail", app.svc.task_detail(&reference))).ok().flatten();
        Self { app, reference, detail, focus }
    }

    /// Reads the card again. `KartaroApp::reload` calls it with each sync of the board and after
    /// each write of the GUI: a write of this connection does not change `data_version`.
    pub(super) fn sync(&mut self, cx: &mut Context<Self>) {
        let detail =
            self.app.update(cx, |app, _| journal::found("read.task_detail", app.svc.task_detail(&self.reference)));
        self.detail = detail.ok().flatten();
        cx.notify();
    }

    pub(super) fn set_app(&mut self, app: WeakEntity<KartaroApp>) {
        self.app = app;
    }

    fn set_reference(&mut self, reference: &str, cx: &mut Context<Self>) {
        self.reference = reference.to_string();
        self.sync(cx);
    }

    /// Shows the board window with the dialog of the card.
    fn open_in_board(&self, cx: &mut Context<Self>) {
        let Some(app) = self.app.upgrade() else { return };
        if !cx.has_global::<menubar::MenuBar>() {
            return;
        }
        let main = cx.global::<menubar::MenuBar>().main;
        let reference = self.reference.clone();
        crate::menubar::show(cx);
        let _ = main.update(cx, |_, window, cx| {
            app.update(cx, |app, cx| {
                let _ = app.open_reference(&reference, window, cx);
            });
        });
    }
}

impl super::KartaroApp {
    /// Opens the floating window for `reference` (G-48).
    /// `open` updates this entity, so it runs after the current update. A direct call panics.
    pub(super) fn open_floating(&mut self, reference: &str, cx: &mut Context<Self>) {
        // One floating window for the process: the main window has it (G-158).
        let app = self.main_app().unwrap_or_else(|| cx.entity()).downgrade();
        let reference = reference.to_string();
        cx.defer(move |cx| open(app, &reference, cx));
    }
}

impl Render for FloatingWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let background = cx.theme().background;
        let foreground = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let mut root = v_flex()
            .id("floating-card")
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &Close, window, _| window.remove_window()))
            .size_full()
            .bg(background)
            .text_color(foreground);
        let Some(d) = self.detail.as_ref() else {
            return root
                .p_4()
                .child(div().text_sm().text_color(muted).child("This task does not exist anymore."))
                .into_any_element();
        };
        let TaskDetail { task, comment_list, logs, .. } = d;
        let now_ts = now();
        let title = div()
            .id("floating-title")
            .flex_1()
            .min_w_0()
            .truncate()
            .cursor_pointer()
            .text_sm()
            .font_weight(FontWeight::MEDIUM)
            .child(crate::app::widgets::plain_title(&task.title))
            .tooltip(tooltip_text("Open in the board"))
            .on_click(cx.listener(|this, _: &gpui::ClickEvent, _, cx| this.open_in_board(cx)));
        root = root.child(
            h_flex()
                .flex_none()
                .items_center()
                .gap_2()
                .px(px(12.))
                .py(px(8.))
                .border_b_1()
                .border_color(border)
                .child(title)
                .child(
                    Button::new("floating-close")
                        .icon(IconName::Close)
                        .ghost()
                        .xsmall()
                        .tooltip("Close")
                        .on_click(cx.listener(|_, _: &gpui::ClickEvent, window, _| window.remove_window())),
                ),
        );
        let mut meta = h_flex()
            .flex_none()
            .items_center()
            .gap_2()
            .px(px(12.))
            .py(px(8.))
            .child(theme::status_icon(task.status, cx).xsmall())
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme::status_color(task.status, cx))
                    .child(task.status.label()),
            )
            .child(div().text_xs().text_color(muted).child(task.reference.clone()))
            .child(div().text_xs().text_color(muted).child(format!("{} ago", age(task.updated_at, now_ts))));
        if let Some(owner) = task.owner.clone() {
            meta = meta.child(owner_chip(&owner, "floating-owner", cx));
        }
        root = root.child(meta);
        let mut items: Vec<(i64, String, String)> = Vec::new();
        for c in comment_list {
            items.push((c.created_at, c.author.clone(), super::copy::comment_text(c)));
        }
        for l in logs {
            items.push((l.created_at, l.author.clone(), l.body.clone()));
        }
        items.sort_by_key(|(ts, _, _)| *ts);
        let recent = &items[items.len().saturating_sub(MAX_ITEMS)..];
        let mut list =
            v_flex().id("floating-list").flex_1().min_h_0().overflow_y_scroll().px(px(12.)).pb(px(12.)).gap_2();
        if recent.is_empty() {
            list = list.child(div().pt_2().text_xs().text_color(muted).child("No comments or log lines yet."));
        }
        for (i, (ts, author, body)) in recent.iter().enumerate() {
            list = list.child(
                v_flex()
                    .id(("floating-item", i))
                    .gap_0p5()
                    .pt_2()
                    .border_t_1()
                    .border_color(border)
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .text_xs()
                            .text_color(muted)
                            .child(avatar(author, 16., cx))
                            .child(author.clone())
                            .child(format!("· {} ago", age(*ts, now_ts))),
                    )
                    .child(div().text_xs().child(body.clone())),
            );
        }
        root.child(list).into_any_element()
    }
}
