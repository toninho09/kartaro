//! "Minimize" and "Maximize" when the desktop does not show them (G-115). GNOME shows only
//! "Close" by default, and `TitleBar` uses the setting of the desktop.
//! Doc: docs/gui/system/platforms.md

use gpui::prelude::*;
use gpui::{App, Decorations, MouseButton, WindowButton, WindowButtonLayout, WindowControls, div};
use gpui::{RenderOnce, Window};
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, h_flex};

use crate::theme::px;

/// The buttons that `TitleBar` does not draw. It goes at the end of the title bar.
#[derive(IntoElement)]
pub(super) struct MissingButtons;

/// The buttons that the window manager permits and `layout` does not have.
fn missing(layout: Option<&WindowButtonLayout>, can: &WindowControls) -> Vec<WindowButton> {
    // Without a setting, `TitleBar` draws all the buttons.
    let Some(layout) = layout else { return Vec::new() };
    let shown = |b: WindowButton| layout.left.iter().chain(&layout.right).any(|s| *s == Some(b));
    [(WindowButton::Minimize, can.minimize), (WindowButton::Maximize, can.maximize)]
        .into_iter()
        .filter(|(b, can)| *can && !shown(*b))
        .map(|(b, _)| b)
        .collect()
}

impl RenderOnce for MissingButtons {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // With a frame of the desktop, the frame has the buttons.
        let own_frame =
            crate::platform::DRAWS_WINDOW_BUTTONS && matches!(window.window_decorations(), Decorations::Client { .. });
        let layout = cx.button_layout();
        let buttons = if own_frame { missing(layout.as_ref(), &window.window_controls()) } else { Vec::new() };
        let (hover, active) = (cx.theme().secondary_hover, cx.theme().secondary_active);
        h_flex().flex_none().h_full().children(buttons.into_iter().map(|button| {
            let minimize = button == WindowButton::Minimize;
            let (id, icon) = match (minimize, window.is_maximized()) {
                (true, _) => ("window-minimize", IconName::WindowMinimize),
                (_, true) => ("window-restore", IconName::WindowRestore),
                _ => ("window-maximize", IconName::WindowMaximize),
            };
            div()
                .id(id)
                .flex()
                .items_center()
                .justify_center()
                .w(px(34.))
                .h_full()
                .hover(|s| s.bg(hover))
                .active(|s| s.bg(active))
                // A press on the title bar moves the window.
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    if minimize { window.minimize_window() } else { window.zoom_window() }
                })
                .child(Icon::new(icon).small())
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_missing_buttons_show() {
        use WindowButton::{Close, Maximize, Minimize};
        let can = WindowControls { minimize: true, maximize: true, ..Default::default() };
        let gnome = WindowButtonLayout { left: [None; 3], right: [Some(Close), None, None] };
        assert_eq!(missing(Some(&gnome), &can), [Minimize, Maximize]);
        let left = WindowButtonLayout { left: [Some(Close), Some(Minimize), None], right: [None; 3] };
        assert_eq!(missing(Some(&left), &can), [Maximize]);
        // A tiling desktop permits no such button.
        let tiling = WindowControls { minimize: false, maximize: false, ..can };
        assert!(missing(Some(&gnome), &tiling).is_empty());
        assert!(missing(None, &can).is_empty());
    }
}
