//! The macOS menu bar item and the Dock badge. Both show how many cards wait for the user.

use gpui::{App, AsyncApp, Global, WeakEntity};
use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSCellImagePosition, NSImage, NSMenu, NSMenuItem, NSStatusBar, NSStatusBarButton, NSStatusItem,
    NSVariableStatusItemLength,
};
use objc2_foundation::NSString;

use crate::app::KartaroApp;
use crate::app::palette::Cmd;

/// The maximum number of cards in the menu.
const MAX_CARDS: usize = 20;
/// The SF Symbol of the item.
const ICON: &str = "checklist";
/// The tag of the "Show Kartaro" item.
const TAG_SHOW: isize = -1;
/// The tag of the "Quit Kartaro" item.
const TAG_QUIT: isize = -2;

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
    /// The reference of the task of each card item, in the order of the items.
    cmds: Vec<String>,
}

impl Global for MenuBar {}

/// Creates the menu bar item.
pub fn init(app: WeakEntity<KartaroApp>, cx: &mut App) {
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

    let target = Target::new(mtm, cx.to_async(), app);
    cx.set_global(MenuBar { _item: item, button, menu, target, cmds: Vec::new() });
}

/// Sets the count and makes the menu. `waiting` has the text of each card and the
/// reference of the task.
pub fn update(waiting: &[(String, String)], cx: &mut App) {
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
    for (i, (text, reference)) in waiting.iter().take(MAX_CARDS).enumerate() {
        add_item(&bar.menu, &bar.target, text, i as isize, mtm);
        bar.cmds.push(reference.clone());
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
    show(cx);
    let MenuCmd::Card(i) = cmd else {
        return;
    };
    let Some(app) = app.upgrade() else {
        return;
    };
    let Some(window) = cx.windows().into_iter().next() else {
        return;
    };
    let reference = cx.global::<MenuBar>().cmds.get(i).cloned();
    let _ = window.update(cx, |_, window, cx| {
        app.update(cx, |app, cx| {
            app.run_cmd(Cmd::Inbox, window, cx);
            if let Some(reference) = reference {
                app.open_reference(&reference, window, cx);
            }
        });
    });
}

/// Shows the app: the hidden window comes back and gets the focus.
pub fn show(cx: &mut App) {
    if let Some(mtm) = MainThreadMarker::new() {
        NSApplication::sharedApplication(mtm).unhide(None);
    }
    cx.activate(true);
    for window in cx.windows() {
        let _ = window.update(cx, |_, window, _| window.activate_window());
    }
}
