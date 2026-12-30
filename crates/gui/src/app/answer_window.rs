//! The small window under the menu bar item. It has the answer form of one card, so the user
//! answers without the board window (G-17). The window closes after the answer, with the
//! Escape key, or when the user clicks outside of it.
//! Doc: docs/gui/system/platforms.md

use gpui::prelude::*;
use gpui::{
    App, Context, Entity, FocusHandle, FontWeight, SharedString, Subscription, WeakEntity, Window, WindowBounds,
    WindowKind, WindowOptions, div, size,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, Root, Sizable, h_flex, v_flex};
use kartaro_core::{Comment, Status, Task, TaskDetail};

use super::{Close, KartaroApp, question::AnswerForm, question::AnswerFormEvent};
use crate::theme::px;
use crate::{menubar, theme};

/// The width of the window.
const W: f32 = 440.;
/// The height of the window.
const H: f32 = 560.;

/// The small window: a header, then the answer form of the open question.
pub(super) struct AnswerWindow {
    /// The board view. It writes the answer.
    app: WeakEntity<KartaroApp>,
    reference: SharedString,
    project: SharedString,
    status: Status,
    title: SharedString,
    form: Entity<AnswerForm>,
    /// The keyboard focus of the window. The Escape key closes the window from here.
    focus: FocusHandle,
    /// The window was active. The first loss of the focus after that closes the window.
    was_active: bool,
    _subs: Vec<Subscription>,
}

/// Opens the small window for the open question `c` of the task `d`. The window replaces the
/// small window that is open. `Err` has the reason when the window cannot open.
pub(crate) fn open(app: WeakEntity<KartaroApp>, d: &TaskDetail, c: &Comment, cx: &mut App) -> Result<(), String> {
    menubar::close_popup(cx);
    let bounds = match cx.has_global::<menubar::MenuBar>() {
        true => cx.global::<menubar::MenuBar>().popup_bounds(size(px(W), px(H)), cx),
        false => None,
    };
    let Some((display_id, bounds)) = bounds else {
        return Err("the item of the menu bar has no screen".into());
    };
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        // No title bar: the view draws the header.
        titlebar: None,
        // The window stays above the windows of the other apps and does not hide the app of
        // the user.
        kind: WindowKind::PopUp,
        display_id,
        is_movable: false,
        ..Default::default()
    };
    let (t, c) = (d.task.clone(), c.clone());
    cx.open_window(options, move |window, cx| {
        let view = cx.new(|cx| AnswerWindow::new(app.clone(), &t, &c, window, cx));
        cx.global_mut::<menubar::MenuBar>().popup = Some(window.window_handle());
        cx.new(|cx| Root::new(view, window, cx))
    })
    .detach();
    Ok(())
}

impl AnswerWindow {
    fn new(app: WeakEntity<KartaroApp>, t: &Task, c: &Comment, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let form = cx.new(|cx| AnswerForm::new(app.clone(), &t.reference, c, window, cx));
        let subs = vec![
            // The answer is in the database: close.
            cx.subscribe_in(&form, window, |_, _, AnswerFormEvent::Sent, window, _| window.remove_window()),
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
        Self {
            app,
            reference: t.reference.clone().into(),
            project: t.project.clone().into(),
            status: t.status,
            title: t.title.clone().into(),
            form,
            focus,
            was_active: window.is_window_active(),
            _subs: subs,
        }
    }
}

impl Render for AnswerWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = theme::status_icon(self.status, cx).small();
        let t = cx.theme();
        v_flex()
            .id("answer")
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &Close, window, _| window.remove_window()))
            .size_full()
            .bg(t.background)
            .p_4()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .text_sm()
                    .child(status)
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .font_family(t.mono_font_family.clone())
                            .child(self.reference.clone()),
                    )
                    .child(div().text_color(t.muted_foreground).child(self.project.clone()))
                    .child(div().flex_1())
                    .child(Button::new("open").label("Open in Kartaro").small().ghost().on_click(cx.listener(
                        |this, _, window, cx| {
                            window.remove_window();
                            menubar::open_in_app(this.app.clone(), Some(this.reference.to_string()), cx);
                        },
                    ))),
            )
            .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(self.title.clone()))
            .child(div().id("form").flex_1().min_h_0().overflow_y_scroll().child(self.form.clone()))
    }
}
