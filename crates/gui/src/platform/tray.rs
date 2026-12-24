//! The tray icon of Linux (G-101) and Windows (G-127): the content, the commands and the windows of the app.
//! It is the other side of `macos/menubar.rs` and gives the same functions. These systems have no Dock badge
//! and no global shortcut in Kartaro. `tray_icon` of each system draws the icon and its menu.

use gpui::{AnyWindowHandle, App, Bounds, DisplayId, Global, Pixels, Size, WeakEntity};
use kartaro_core::Status;
use kartaro_core::config::MenuBarFormat;

use crate::app::KartaroApp;
use crate::app::palette::Cmd;
use crate::app::windows::{self, HandOver};
use crate::platform;
use crate::platform::tray_icon::TrayIcon;

/// The maximum number of cards in the menu.
pub(crate) const MAX_CARDS: usize = 20;
/// The color of the dot on the icon when something waits for the user (RGBA).
const DOT: [u8; 4] = [239, 68, 68, 255];

/// A card that waits for the user.
#[derive(Clone, PartialEq, Eq)]
pub struct WaitingCard {
    /// The text of the item: the reference, the reason and the title.
    pub text: String,
    /// The reference of the task.
    pub reference: String,
}

/// How the macOS item and the Dock show the counts. The tray icon has no text and no badge.
#[allow(dead_code)]
pub struct Look {
    pub format: MenuBarFormat,
    pub counters: bool,
    pub badge: bool,
}

/// What the tray icon shows.
#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct Shown {
    cards: Vec<WaitingCard>,
    /// One counter for each status that waits for the user, in board order.
    counts: Vec<(Status, usize)>,
    /// The ID and the name of each terminal that rang the bell (G-88).
    bells: Vec<(u64, String)>,
}

impl Shown {
    fn cards_total(&self) -> usize {
        self.counts.iter().map(|(_, count)| count).sum()
    }

    pub(super) fn waits(&self) -> bool {
        self.cards_total() + self.bells.len() > 0
    }

    /// The names and the counts of the statuses with cards, for example `Review: 2`.
    pub(super) fn tooltip(&self) -> String {
        let visible = self.counts.iter().filter(|(_, count)| *count > 0);
        visible.map(|(s, count)| format!("{}: {count}", s.label())).collect::<Vec<_>>().join(", ")
    }

    /// The text and the command of each line of the menu, above "Show Kartaro".
    pub(super) fn lines(&self) -> Vec<(String, Option<MenuCmd>)> {
        let mut lines: Vec<_> =
            self.bells.iter().map(|(id, name)| (format!("{name} · needs you"), Some(MenuCmd::Terminal(*id)))).collect();
        for card in self.cards.iter().take(MAX_CARDS) {
            lines.push((card.text.clone(), Some(MenuCmd::Card(card.reference.clone()))));
        }
        if !self.waits() {
            lines.push(("No cards wait for you".into(), None));
        }
        if self.cards_total() > MAX_CARDS {
            lines.push((format!("… and {} more", self.cards_total() - MAX_CARDS), None));
        }
        lines
    }
}

/// A command of the menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum MenuCmd {
    Card(String),
    Terminal(u64),
    Show,
    Quit,
}

/// The icon without and with the dot (RGBA), from the PNG in the binary.
pub(super) fn icons() -> Option<[image::RgbaImage; 2]> {
    let plain = image::load_from_memory(include_bytes!("../../assets/tray.png")).ok()?.to_rgba8();
    let width = plain.width() as f32;
    let mut dotted = plain.clone();
    // The dot is in the top right corner. Its diameter is a third of the icon.
    let radius = width / 6.;
    for (x, y, pixel) in dotted.enumerate_pixels_mut() {
        if (x as f32 + 0.5 - (width - radius)).hypot(y as f32 + 0.5 - radius) <= radius {
            pixel.0 = DOT;
        }
    }
    Some([plain, dotted])
}

/// The tray icon and the windows of the app.
pub struct MenuBar {
    app: WeakEntity<KartaroApp>,
    /// The board window.
    pub main: AnyWindowHandle,
    /// The small Quick add window, when it is open.
    pub popup: Option<AnyWindowHandle>,
    icon: TrayIcon,
    /// The values of the last `update`. A new call with the same values changes nothing.
    shown: Option<Shown>,
}

impl Global for MenuBar {}

impl MenuBar {
    /// Linux does not give the position of the icon, so a small window opens at the center of the display.
    pub fn popup_bounds(&self, _: Size<Pixels>, _: &App) -> Option<(Option<DisplayId>, Bounds<Pixels>)> {
        None
    }
}

/// Creates the tray icon. `main` is the handle of the board window.
pub fn init(app: WeakEntity<KartaroApp>, main: AnyWindowHandle, cx: &mut App) {
    if cx.has_global::<MenuBar>() {
        return;
    }
    let (commands, clicks) = async_channel::unbounded();
    cx.set_global(MenuBar { app, main, popup: None, icon: TrayIcon::start(commands), shown: None });
    cx.on_app_quit(|cx| {
        cx.global::<MenuBar>().icon.remove();
        async {}
    })
    .detach();
    cx.spawn(async move |cx| {
        while let Ok(cmd) = clicks.recv().await {
            cx.update(|cx| dispatch(cmd, cx));
        }
    })
    .detach();
}

/// Runs a command of the menu.
fn dispatch(cmd: MenuCmd, cx: &mut App) {
    if cmd == MenuCmd::Quit {
        // The question about running terminals is in the board window (G-87).
        show(cx);
        return quit_main(cx);
    }
    show(cx);
    close_popup(cx);
    let bar = cx.global::<MenuBar>();
    let (app, main) = (bar.app.clone(), bar.main);
    let _ = main.update(cx, |_, window, cx| {
        app.update(cx, |app, cx| match cmd {
            MenuCmd::Card(reference) => {
                app.run_cmd(Cmd::Inbox, window, cx);
                let _ = app.open_reference(&reference, window, cx);
            }
            MenuCmd::Terminal(id) => app.show_terminal(id, window, cx),
            MenuCmd::Show | MenuCmd::Quit => {}
        })
    });
}

/// The close button quits the app, also with the tray icon: many Linux desktops show no tray, and
/// GPUI cannot hide a window there. With an extra window open, that window becomes the main one (G-158).
pub fn close_main(cx: &mut App) {
    match windows::hand_over(cx) {
        HandOver::Alone => quit_main(cx),
        HandOver::Busy => {}
        HandOver::To(next) => {
            // The small window belongs to the old main window.
            close_popup(cx);
            if cx.has_global::<MenuBar>() {
                let bar = cx.global_mut::<MenuBar>();
                (bar.app, bar.main) = (next.app, next.window);
            }
        }
    }
}

/// Quits the app. With running terminals, the board window asks first (G-87).
fn quit_main(cx: &mut App) {
    let Some(bar) = cx.try_global::<MenuBar>() else {
        return cx.quit();
    };
    let (app, main) = (bar.app.clone(), bar.main);
    let _ = main.update(cx, |_, window, cx| app.update(cx, |app, cx| app.request_quit(window, cx)));
}

/// Sets the dot, the tooltip and the menu of the tray icon.
pub fn update(cards: &[WaitingCard], counts: &[(Status, usize)], bells: &[(u64, String)], _: Look, cx: &mut App) {
    if !cx.has_global::<MenuBar>() {
        return;
    }
    let shown = Shown { cards: cards.to_vec(), counts: counts.to_vec(), bells: bells.to_vec() };
    let bar = cx.global_mut::<MenuBar>();
    if bar.shown.as_ref() != Some(&shown) {
        bar.icon.set(shown.clone());
        bar.shown = Some(shown);
    }
}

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
        let _ = main.update(cx, |_, window, _| {
            window.activate_window();
            platform::raise(window);
        });
    }
}

/// `false`: there is no global shortcut. Wayland gives no direct API for one.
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

#[cfg(test)]
mod tests {
    use super::*;

    fn card(n: usize) -> WaitingCard {
        WaitingCard { text: format!("api#{n} asks you"), reference: format!("api#{n}") }
    }

    #[test]
    fn the_menu_shows_the_bells_then_the_cards() {
        let shown = Shown {
            cards: vec![card(1)],
            counts: vec![(Status::AwaitingHuman, 1), (Status::Review, 0)],
            bells: vec![(7, "claude".into())],
        };
        assert_eq!(
            shown.lines(),
            [
                ("claude · needs you".to_string(), Some(MenuCmd::Terminal(7))),
                ("api#1 asks you".to_string(), Some(MenuCmd::Card("api#1".into()))),
            ]
        );
        assert_eq!(shown.tooltip(), "Awaiting human: 1");
    }

    #[test]
    fn the_menu_has_a_limit_and_a_text_without_cards() {
        assert_eq!(Shown::default().lines(), [("No cards wait for you".to_string(), None)]);
        let shown =
            Shown { cards: (0..MAX_CARDS).map(card).collect(), counts: vec![(Status::Review, 25)], bells: Vec::new() };
        assert_eq!(shown.lines().last(), Some(&("… and 5 more".to_string(), None)));
    }

    #[test]
    fn the_dot_is_only_on_the_second_icon() {
        let [plain, dotted] = icons().unwrap();
        assert_eq!(plain.dimensions(), (64, 64));
        assert_ne!(plain.get_pixel(48, 16).0, DOT);
        assert_eq!(dotted.get_pixel(48, 16).0, DOT);
        assert_eq!(plain.get_pixel(0, 0), dotted.get_pixel(0, 0));
    }
}
