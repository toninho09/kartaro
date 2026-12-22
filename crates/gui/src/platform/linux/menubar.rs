//! The Linux side of `platform/macos/menubar.rs` (G-95): the tray icon (G-101). It uses StatusNotifierItem over
//! D-Bus. Linux has no Dock badge and no global shortcut. This module also keeps the board window
//! and the small window, and gives the same functions.

use std::sync::mpsc;

use gpui::{AnyWindowHandle, App, Bounds, DisplayId, Global, Pixels, Size, WeakEntity};
use kartaro_core::Status;
use kartaro_core::config::MenuBarFormat;
use ksni::blocking::TrayMethods;
use ksni::menu::StandardItem;

use crate::app::KartaroApp;
use crate::app::palette::Cmd;

/// The maximum number of cards in the menu.
pub(crate) const MAX_CARDS: usize = 20;
/// The color of the dot on the icon when something waits for the user (ARGB).
const DOT: [u8; 4] = [255, 239, 68, 68];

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
struct Shown {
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

    fn waits(&self) -> bool {
        self.cards_total() + self.bells.len() > 0
    }

    /// The names and the counts of the statuses with cards, for example `Review: 2`.
    fn tooltip(&self) -> String {
        let visible = self.counts.iter().filter(|(_, count)| *count > 0);
        visible.map(|(s, count)| format!("{}: {count}", s.label())).collect::<Vec<_>>().join(", ")
    }

    /// The text and the command of each line of the menu, above "Show Kartaro".
    fn lines(&self) -> Vec<(String, Option<MenuCmd>)> {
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
enum MenuCmd {
    Card(String),
    Terminal(u64),
    Show,
    Quit,
}

/// The tray icon. `ksni` calls it on its own thread, so a click goes to GPUI on a channel.
struct Tray {
    shown: Shown,
    /// The icon without and with the dot.
    icons: [Vec<ksni::Icon>; 2],
    commands: async_channel::Sender<MenuCmd>,
}

impl Tray {
    fn item(&self, label: &str, cmd: Option<MenuCmd>) -> ksni::MenuItem<Self> {
        StandardItem {
            // One underscore marks an access key. Two show one underscore.
            label: label.replace('_', "__"),
            enabled: cmd.is_some(),
            activate: Box::new(move |tray: &mut Self| {
                if let Some(cmd) = &cmd {
                    let _ = tray.commands.try_send(cmd.clone());
                }
            }),
            ..Default::default()
        }
        .into()
    }
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "kartaro".into()
    }

    fn title(&self) -> String {
        "Kartaro".into()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.icons[usize::from(self.shown.waits())].clone()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip { title: "Kartaro".into(), description: self.shown.tooltip(), ..Default::default() }
    }

    /// A left click shows the board window.
    fn activate(&mut self, _: i32, _: i32) {
        let _ = self.commands.try_send(MenuCmd::Show);
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        let mut menu: Vec<_> = self.shown.lines().into_iter().map(|(text, cmd)| self.item(&text, cmd)).collect();
        menu.push(ksni::MenuItem::Separator);
        menu.push(self.item("Show Kartaro", Some(MenuCmd::Show)));
        menu.push(self.item("Quit Kartaro", Some(MenuCmd::Quit)));
        menu
    }
}

/// The icon without and with the dot, from the PNG in the binary.
fn icons() -> [Vec<ksni::Icon>; 2] {
    let Ok(image) = image::load_from_memory(include_bytes!("../../../assets/tray.png")) else {
        return Default::default();
    };
    let image = image.to_rgba8();
    let (width, height) = image.dimensions();
    let plain: Vec<u8> = image.pixels().flat_map(|p| [p[3], p[0], p[1], p[2]]).collect();
    let mut dotted = plain.clone();
    // The dot is in the top right corner. Its diameter is a third of the icon.
    let radius = width as f32 / 6.;
    for (i, pixel) in dotted.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = ((i as u32 % width) as f32 + 0.5, (i as u32 / width) as f32 + 0.5);
        if (x - (width as f32 - radius)).hypot(y - radius) <= radius {
            *pixel = DOT;
        }
    }
    [plain, dotted].map(|data| vec![ksni::Icon { width: width as i32, height: height as i32, data }])
}

/// Shows the tray icon on its own thread, because D-Bus calls can block. The thread ends when the
/// app drops the sender. Without D-Bus there is no icon.
fn start_tray(commands: async_channel::Sender<MenuCmd>) -> mpsc::Sender<Shown> {
    let (tx, rx) = mpsc::channel::<Shown>();
    std::thread::spawn(move || {
        let tray = Tray { shown: Shown::default(), icons: icons(), commands };
        // The icon shows also when the tray of the desktop starts after Kartaro.
        let handle = match tray.assume_sni_available(true).spawn() {
            Ok(handle) => handle,
            Err(e) => return eprintln!("kartaro: no tray icon: {e}"),
        };
        while let Ok(shown) = rx.recv() {
            handle.update(|tray| tray.shown = shown);
        }
    });
    tx
}

/// The tray icon and the windows of the app.
pub struct MenuBar {
    app: WeakEntity<KartaroApp>,
    /// The board window.
    pub main: AnyWindowHandle,
    /// The small Quick add window, when it is open.
    pub popup: Option<AnyWindowHandle>,
    tray: mpsc::Sender<Shown>,
    /// The values of the last `update`. A new call with the same values changes nothing.
    shown: Option<Shown>,
}

impl Global for MenuBar {}

impl MenuBar {
    /// The desktop does not give the position of the icon, so a small window opens at the center
    /// of the display.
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
    cx.set_global(MenuBar { app, main, popup: None, tray: start_tray(commands), shown: None });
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
        return close_main(cx);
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

/// The close button quits the app, also with the tray icon: many desktops show no tray, and
/// GPUI cannot hide a window on Linux. With running terminals, the board window asks first (G-87).
pub fn close_main(cx: &mut App) {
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
        let _ = bar.tray.send(shown.clone());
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
        let [plain, dotted] = icons();
        assert_eq!(plain[0].data.len(), (plain[0].width * plain[0].height * 4) as usize);
        let top_right = (plain[0].width as usize * 16 + 48) * 4;
        assert_ne!(plain[0].data[top_right..top_right + 4], DOT);
        assert_eq!(dotted[0].data[top_right..top_right + 4], DOT);
        assert_eq!(plain[0].data[..4], dotted[0].data[..4]);
    }
}
