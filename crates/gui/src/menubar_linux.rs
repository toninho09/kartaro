//! The Linux side of `menubar.rs` (G-95). Linux has no menu bar item, no Dock badge and no global
//! shortcut. This module keeps the board window and the small window, and gives the same functions.

use gpui::{AnyWindowHandle, App, Bounds, DisplayId, Global, Pixels, Size, WeakEntity};
use kartaro_core::Status;
use kartaro_core::config::MenuBarFormat;

use crate::app::KartaroApp;

/// The maximum number of cards that wait for the user in `update`. No menu shows them here.
pub(crate) const MAX_CARDS: usize = 0;

/// A card that waits for the user. The macOS menu shows it.
#[allow(dead_code)]
pub struct WaitingCard {
    pub text: String,
    pub reference: String,
}

/// How the macOS item and the Dock show the counts.
#[allow(dead_code)]
pub struct Look {
    pub format: MenuBarFormat,
    pub counters: bool,
    pub badge: bool,
}

/// The windows of the app.
pub struct MenuBar {
    app: WeakEntity<KartaroApp>,
    /// The board window.
    pub main: AnyWindowHandle,
    /// The small Quick add window, when it is open.
    pub popup: Option<AnyWindowHandle>,
}

impl Global for MenuBar {}

impl MenuBar {
    /// There is no item, so a small window opens at the center of the display.
    pub fn popup_bounds(&self, _: Size<Pixels>, _: &App) -> Option<(Option<DisplayId>, Bounds<Pixels>)> {
        None
    }
}

/// Keeps the handle of the board window.
pub fn init(app: WeakEntity<KartaroApp>, main: AnyWindowHandle, cx: &mut App) {
    if !cx.has_global::<MenuBar>() {
        cx.set_global(MenuBar { app, main, popup: None });
    }
}

/// The close button quits the app: no item can show a hidden window again. With running
/// terminals, the board window asks first (G-87).
pub fn close_main(cx: &mut App) {
    let Some(bar) = cx.try_global::<MenuBar>() else {
        return cx.quit();
    };
    let (app, main) = (bar.app.clone(), bar.main);
    let _ = main.update(cx, |_, window, cx| app.update(cx, |app, cx| app.request_quit(window, cx)));
}

/// Does nothing: there is no item and no badge.
pub fn update(_: &[WaitingCard], _: &[(Status, usize)], _: &[(u64, String)], _: Look, _: &mut App) {}

/// Closes the small window, when it is open.
pub fn close_popup(cx: &mut App) {
    if !cx.has_global::<MenuBar>() {
        return;
    }
    if let Some(popup) = cx.global_mut::<MenuBar>().popup.take() {
        let _ = popup.update(cx, |_, window, _| window.remove_window());
    }
}

/// Brings the board window to the front.
pub fn show(cx: &mut App) {
    cx.activate(true);
    if let Some(main) = cx.try_global::<MenuBar>().map(|bar| bar.main) {
        let _ = main.update(cx, |_, window, _| window.activate_window());
    }
}

/// `false`: Wayland gives no direct API for a global shortcut.
pub(crate) fn is_valid_shortcut(_: &str) -> bool {
    false
}

/// A closed channel: no shortcut sends to it.
pub(crate) fn quick_add_channel(_: Option<&str>) -> async_channel::Receiver<()> {
    async_channel::unbounded().1
}

/// Returns `true` only for `None`, because no shortcut can be registered.
pub(crate) fn set_quick_add(shortcut: Option<&str>) -> bool {
    shortcut.is_none()
}
