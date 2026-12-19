//! The macOS menu bar item and the Dock badge. Both show how many cards wait for the user.
//! A card that asks the user opens a small window under the item (`answer_window.rs`).

use gpui::{AnyWindowHandle, App, AsyncApp, Bounds, DisplayId, Global, Pixels, Size, WeakEntity, point, px, size};
use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSCellImagePosition, NSImage, NSMenu, NSMenuItem, NSScreen, NSStatusBar, NSStatusBarButton,
    NSStatusItem, NSVariableStatusItemLength, NSWindow,
};
use objc2_foundation::NSString;

use crate::app::KartaroApp;
use crate::app::palette::Cmd;
use crate::app::{answer_window, question};

/// The maximum number of cards in the menu.
pub(crate) const MAX_CARDS: usize = 20;
/// The SF Symbol of the item.
const ICON: &str = "checklist";
/// The tag of the "Show Kartaro" item.
const TAG_SHOW: isize = -1;
/// The tag of the "Quit Kartaro" item.
const TAG_QUIT: isize = -2;
/// The class name that GPUI gives to a normal window on macOS.
const GPUI_WINDOW: &[u8] = b"GPUIWindow";

/// A card of the menu.
#[derive(Clone)]
pub struct WaitingCard {
    /// The text of the item: the reference, the reason and the title.
    pub text: String,
    /// The reference of the task.
    pub reference: String,
    /// The card asks the user, so a click opens the small answer window.
    pub asks: bool,
}

/// A command of the menu. A card item has the index of the card in `MenuBar::cmds`.
#[derive(Clone, Copy, Debug, PartialEq)]
enum MenuCmd {
    Card(usize),
    Show,
    Quit,
}

struct TargetIvars {
    /// The GPUI context.
    cx: AsyncApp,
    /// The board view.
    app: WeakEntity<KartaroApp>,
}

define_class!(
    // The object that receives the clicks of the menu items.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "KartaroMenuBarTarget"]
    #[ivars = TargetIvars]
    struct Target;

    impl Target {
        #[unsafe(method(menuItemClicked:))]
        fn menu_item_clicked(&self, sender: &NSMenuItem) {
            let cmd = match sender.tag() {
                TAG_SHOW => MenuCmd::Show,
                TAG_QUIT => MenuCmd::Quit,
                i => MenuCmd::Card(i as usize),
            };
            let cx = self.ivars().cx.clone();
            let app = self.ivars().app.clone();
            // GPUI runs this closure when the App is not borrowed.
            cx.spawn(async move |cx| cx.update(|cx| dispatch(cmd, app, cx))).detach();
        }
    }
);

impl Target {
    fn new(mtm: MainThreadMarker, cx: AsyncApp, app: WeakEntity<KartaroApp>) -> Retained<Self> {
        let this = Target::alloc(mtm).set_ivars(TargetIvars { cx, app });
        // SAFETY: `init` is the designated initializer of `NSObject`.
        unsafe { msg_send![super(this), init] }
    }
}

/// The menu bar item. GPUI stores it as a global, so it lives as long as the app.
pub struct MenuBar {
    /// Keeps the item in the menu bar.
    _item: Retained<NSStatusItem>,
    button: Retained<NSStatusBarButton>,
    menu: Retained<NSMenu>,
    target: Retained<Target>,
    /// The cards of the menu, in the order of the items.
    cmds: Vec<WaitingCard>,
    /// The board window.
    pub main: AnyWindowHandle,
    /// The AppKit window of the board. GPUI has no API to hide one window, so the close
    /// button hides this one. `None` when the window is not found: then the close button
    /// hides the full app.
    main_window: Option<Retained<NSWindow>>,
    /// The small answer window, when it is open.
    pub popup: Option<AnyWindowHandle>,
}

impl Global for MenuBar {}

/// Creates the menu bar item. `main` is the handle of the board window.
pub fn init(app: WeakEntity<KartaroApp>, main: AnyWindowHandle, cx: &mut App) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
    let Some(button) = item.button(mtm) else {
        return;
    };
    let menu = NSMenu::new(mtm);
    menu.setAutoenablesItems(false);
    item.setMenu(Some(&menu));

    if let Some(image) = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(ICON),
        Some(&NSString::from_str("Kartaro")),
    ) {
        button.setImage(Some(&image));
        button.setImagePosition(NSCellImagePosition::ImageLeft);
    }

    let main_window =
        NSApplication::sharedApplication(mtm).windows().iter().find(|w| w.class().name().to_bytes() == GPUI_WINDOW);
    let target = Target::new(mtm, cx.to_async(), app);
    cx.set_global(MenuBar { _item: item, button, menu, target, cmds: Vec::new(), main, main_window, popup: None });
}

/// Hides the board window. The item in the menu bar stays (G-15).
pub fn hide_main(cx: &mut App) {
    if !cx.has_global::<MenuBar>() {
        return;
    }
    let window = cx.global_mut::<MenuBar>().main_window.clone();
    match window {
        Some(window) => window.orderOut(None),
        None => cx.hide(),
    }
}

/// Sets the count and makes the menu.
pub fn update(waiting: &[WaitingCard], cx: &mut App) {
    if !cx.has_global::<MenuBar>() {
        return;
    }
    let bar = cx.global_mut::<MenuBar>();
    let count = waiting.len();
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };

    let count_text = count.to_string();
    bar.button.setTitle(&NSString::from_str(if count == 0 { "" } else { &count_text }));
    let badge = (count > 0).then(|| NSString::from_str(&count_text));
    NSApplication::sharedApplication(mtm).dockTile().setBadgeLabel(badge.as_deref());

    bar.menu.removeAllItems();
    bar.cmds.clear();
    for (i, card) in waiting.iter().take(MAX_CARDS).enumerate() {
        add_item(&bar.menu, &bar.target, &card.text, i as isize, mtm);
        bar.cmds.push(card.clone());
    }
    if count == 0 {
        add_disabled(&bar.menu, "No cards wait for you", mtm);
    }
    if count > MAX_CARDS {
        add_disabled(&bar.menu, &format!("… and {} more", count - MAX_CARDS), mtm);
    }
    bar.menu.addItem(&NSMenuItem::separatorItem(mtm));
    add_item(&bar.menu, &bar.target, "Show Kartaro", TAG_SHOW, mtm);
    add_item(&bar.menu, &bar.target, "Quit Kartaro", TAG_QUIT, mtm);
}

/// Adds an item that sends `tag` to the target.
fn add_item(menu: &NSMenu, target: &Target, title: &str, tag: isize, mtm: MainThreadMarker) {
    // SAFETY: `mtm` shows that this is the main thread. `target` lives in the
    // global `MenuBar`, so it is alive when the item sends its action.
    let item = unsafe {
        let item = NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            Some(sel!(menuItemClicked:)),
            &NSString::from_str(""),
        );
        item.setTarget(Some(target));
        item
    };
    item.setTag(tag);
    menu.addItem(&item);
}

/// Adds an item without an action.
fn add_disabled(menu: &NSMenu, title: &str, mtm: MainThreadMarker) {
    // SAFETY: `mtm` shows that this is the main thread.
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            None,
            &NSString::from_str(""),
        )
    };
    item.setEnabled(false);
    menu.addItem(&item);
}

/// Runs a command of the menu.
fn dispatch(cmd: MenuCmd, app: WeakEntity<KartaroApp>, cx: &mut App) {
    if cmd == MenuCmd::Quit {
        cx.quit();
        return;
    }
    let MenuCmd::Card(i) = cmd else {
        return show(cx);
    };
    let Some(card) = cx.global::<MenuBar>().cmds.get(i).cloned() else {
        return;
    };
    if card.asks && open_answer(&app, &card.reference, cx) {
        return;
    }
    open_in_app(app, Some(card.reference), cx);
}

/// Opens the small answer window for the open question of the task `reference`.
/// Returns `false` when the task has no open question or when the window cannot open.
fn open_answer(app: &WeakEntity<KartaroApp>, reference: &str, cx: &mut App) -> bool {
    let Some(app) = app.upgrade() else {
        return false;
    };
    let Some(d) = app.read_with(cx, |app, _| app.detail_of(reference)) else {
        return false;
    };
    let Some(c) = question::open_question(&d) else {
        return false;
    };
    answer_window::open(&app, &d, c, cx).is_ok()
}

/// Closes the small answer window, when it is open.
pub fn close_popup(cx: &mut App) {
    if !cx.has_global::<MenuBar>() {
        return;
    }
    let popup = cx.global_mut::<MenuBar>().popup.take();
    if let Some(popup) = popup {
        let _ = popup.update(cx, |_, window, _| window.remove_window());
    }
}

/// Shows the app and opens the dialog of the task `reference`. The small answer window closes.
pub fn open_in_app(app: WeakEntity<KartaroApp>, reference: Option<String>, cx: &mut App) {
    show(cx);
    close_popup(cx);
    let Some(app) = app.upgrade() else {
        return;
    };
    if !cx.has_global::<MenuBar>() {
        return;
    }
    let main = cx.global::<MenuBar>().main;
    let _ = main.update(cx, |_, window, cx| {
        app.update(cx, |app, cx| {
            app.run_cmd(Cmd::Inbox, window, cx);
            if let Some(reference) = &reference {
                app.open_reference(reference, window, cx);
            }
        })
    });
}

/// Shows the app: a hidden window comes back and gets the focus.
pub fn show(cx: &mut App) {
    if let Some(mtm) = MainThreadMarker::new() {
        NSApplication::sharedApplication(mtm).unhide(None);
    }
    cx.activate(true);
    // The small answer window keeps its state: only the board window gets the focus.
    let popup = cx.try_global::<MenuBar>().and_then(|bar| bar.popup);
    for window in cx.windows() {
        if Some(window) != popup {
            let _ = window.update(cx, |_, window, _| window.activate_window());
        }
    }
}

impl MenuBar {
    /// The bounds of the small answer window of this size: under the item, on the screen of
    /// the item, with the display of that screen. The origin is from the top left corner of
    /// the screen, as GPUI wants it. Returns `None` without the window of the item or a screen.
    pub fn popup_bounds(&self, wanted: Size<Pixels>, cx: &App) -> Option<(Option<DisplayId>, Bounds<Pixels>)> {
        let mtm = MainThreadMarker::new()?;
        let item = self.button.window()?.frame();
        let screens = NSScreen::screens(mtm);
        let middle = objc2_foundation::NSPoint { x: item.origin.x + item.size.width / 2., y: item.origin.y };
        // The point is in the frame when it is between the two edges on each axis.
        let screen = screens
            .iter()
            .map(|s| s.frame())
            .find(|f| {
                middle.x >= f.origin.x
                    && middle.x < f.origin.x + f.size.width
                    && middle.y >= f.origin.y
                    && middle.y < f.origin.y + f.size.height
            })
            .or_else(|| NSScreen::mainScreen(mtm).map(|s| s.frame()))?;
        // AppKit has the origin at the bottom left corner of the screen. GPUI wants the top left.
        let width = f64::from(wanted.width);
        let max_x = (screen.size.width - width).max(0.);
        let x = (middle.x - screen.origin.x - width / 2.).clamp(0., max_x);
        let y = screen.size.height - (item.origin.y - screen.origin.y);
        let bounds = Bounds { origin: point(px(x as f32), px(y as f32)), size: wanted };
        let display = cx
            .displays()
            .into_iter()
            .find(|d| d.bounds().size == size(px(screen.size.width as f32), px(screen.size.height as f32)))
            .map(|d| d.id());
        Some((display, bounds))
    }
}
