//! The macOS menu bar item and the Dock badge. The item shows one counter for each status that
//! waits for the user (G-75). The Dock badge shows the total.
//! A card that asks the user opens a small window under the item (`answer_window.rs`).

use gpui::{AnyWindowHandle, App, AsyncApp, Bounds, DisplayId, Global, Pixels, Size, WeakEntity, point, px};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{AllocAnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSCellImagePosition, NSImage, NSMenu, NSMenuItem, NSScreen, NSStatusBar, NSStatusBarButton,
    NSStatusItem, NSVariableStatusItemLength, NSWindow,
};
use objc2_foundation::{NSData, NSNumber, NSSize, NSString, ns_string};

use crate::app::KartaroApp;
use crate::app::palette::Cmd;
use crate::app::{answer_window, question};
use kartaro_core::Status;
use kartaro_core::config::MenuBarFormat;

/// The maximum number of cards in the menu.
pub(crate) const MAX_CARDS: usize = 20;
/// The tag of the "Show Kartaro" item.
const TAG_SHOW: isize = -1;
/// The tag of the "Quit Kartaro" item.
const TAG_QUIT: isize = -2;
/// The class name that GPUI gives to a normal window on macOS.
const GPUI_WINDOW: &[u8] = b"GPUIWindow";

/// A card of the menu.
#[derive(Clone, PartialEq, Eq)]
pub struct WaitingCard {
    /// The text of the item: the reference, the reason and the title.
    pub text: String,
    /// The reference of the task.
    pub reference: String,
}

/// The values of one `update`: the cards of the menu, one counter for each status that waits for
/// the user, and the format of the counters.
type Shown = (Vec<WaitingCard>, Vec<(Status, usize)>, Vec<(u64, String)>, Look);

/// How the item and the Dock show the counts (G-75, G-94).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Look {
    pub format: MenuBarFormat,
    /// Show the text counters next to the icon.
    pub counters: bool,
    /// Show the count on the Dock icon.
    pub badge: bool,
}

/// The prefix of the represented object of a terminal item: `terminal:<id>` (G-88).
const TERMINAL_PREFIX: &str = "terminal:";

/// A command of the menu. A card item has the reference of the task. The reference is in the
/// `representedObject` of the item, so a new menu between the click and the command causes no error.
#[derive(Clone, Debug, PartialEq)]
enum MenuCmd {
    Card(String),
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
                _ => {
                    let object = sender.representedObject();
                    let Some(reference) = object.and_then(|o| o.downcast::<NSString>().ok()) else { return };
                    MenuCmd::Card(reference.to_string())
                }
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
    /// The board window.
    pub main: AnyWindowHandle,
    /// The AppKit window of the board. GPUI has no API to hide one window, so the close
    /// button hides this one. `None` when the window is not found: then the close button
    /// hides the full app.
    main_window: Option<Retained<NSWindow>>,
    /// The small answer window, when it is open.
    pub popup: Option<AnyWindowHandle>,
    /// The cards, the counters and the format of the last `update`. A new call with the same
    /// values changes nothing.
    shown: Option<Shown>,
}

impl Global for MenuBar {}

/// Creates the menu bar item. `main` is the handle of the board window.
pub fn init(app: WeakEntity<KartaroApp>, main: AnyWindowHandle, cx: &mut App) {
    if cx.has_global::<MenuBar>() {
        return;
    }
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    set_app_icon(mtm);
    let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
    let Some(button) = item.button(mtm) else {
        return;
    };
    let menu = NSMenu::new(mtm);
    menu.setAutoenablesItems(false);
    item.setMenu(Some(&menu));

    if let Some(image) = image_from_png(include_bytes!("../../../assets/menubar.png")) {
        // A template image follows the light and dark menu bar (G-61).
        image.setTemplate(true);
        image.setSize(NSSize::new(18., 18.));
        button.setImage(Some(&image));
        button.setImagePosition(NSCellImagePosition::ImageLeft);
    }

    let main_window =
        NSApplication::sharedApplication(mtm).windows().iter().find(|w| w.class().name().to_bytes() == GPUI_WINDOW);
    let target = Target::new(mtm, cx.to_async(), app);
    cx.set_global(MenuBar { _item: item, button, menu, target, main, main_window, popup: None, shown: None });
}

/// An image from the PNG bytes in the binary. `None` when the data is not a PNG.
fn image_from_png(bytes: &'static [u8]) -> Option<Retained<NSImage>> {
    // SAFETY: the bytes live for the whole program, and the length is the size of the array.
    let data = unsafe { NSData::initWithBytes_length(NSData::alloc(), bytes.as_ptr().cast(), bytes.len()) };
    NSImage::initWithData(NSImage::alloc(), &data)
}

/// Sets the Dock icon of the app from the PNG in `assets/icon.png` (G-60).
fn set_app_icon(mtm: MainThreadMarker) {
    let Some(image) = image_from_png(include_bytes!("../../../assets/icon.png")) else {
        return;
    };
    // SAFETY: the caller is on the main thread, and the image lives until the call returns.
    unsafe { NSApplication::sharedApplication(mtm).setApplicationIconImage(Some(&image)) };
}

/// Hides the board window. The item in the menu bar stays (G-15).
pub fn close_main(cx: &mut App) {
    if !cx.has_global::<MenuBar>() {
        return;
    }
    let window = cx.global_mut::<MenuBar>().main_window.clone();
    match window {
        Some(window) => window.orderOut(None),
        None => cx.hide(),
    }
}

/// Sets the counters, the Dock badge and the menu. `counts` has one counter for each status that
/// waits for the user, in board order. A call with the values of the last call changes nothing.
/// `bells` has the ID and the name of each terminal that rang the bell (G-88): the badge counts
/// them and the menu has one item for each.
pub fn update(waiting: &[WaitingCard], counts: &[(Status, usize)], bells: &[(u64, String)], look: Look, cx: &mut App) {
    if !cx.has_global::<MenuBar>() {
        return;
    }
    let same = cx
        .global::<MenuBar>()
        .shown
        .as_ref()
        .is_some_and(|(cards, shown, b, f)| cards == waiting && shown == counts && b == bells && *f == look);
    if same {
        return;
    }
    let bar = cx.global_mut::<MenuBar>();
    let count: usize = counts.iter().map(|(_, status_count)| status_count).sum();
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };

    let (title, tooltip) = counters(counts, look.format);
    let title = if look.counters { title } else { String::new() };
    bar.button.setTitle(&NSString::from_str(&title));
    bar.button.setToolTip(Some(&NSString::from_str(&tooltip)));
    let total = count + bells.len();
    let badge = (look.badge && total > 0).then(|| NSString::from_str(&total.to_string()));
    NSApplication::sharedApplication(mtm).dockTile().setBadgeLabel(badge.as_deref());

    bar.menu.removeAllItems();
    for (id, name) in bells {
        let object = NSString::from_str(&format!("{TERMINAL_PREFIX}{id}"));
        add_item(&bar.menu, &bar.target, &format!("{name} · needs you"), 0, Some(&object), mtm);
    }
    for card in waiting.iter().take(MAX_CARDS) {
        add_item(&bar.menu, &bar.target, &card.text, 0, Some(&NSString::from_str(&card.reference)), mtm);
    }
    if total == 0 {
        add_disabled(&bar.menu, "No cards wait for you", mtm);
    }
    if count > MAX_CARDS {
        add_disabled(&bar.menu, &format!("… and {} more", count - MAX_CARDS), mtm);
    }
    bar.menu.addItem(&NSMenuItem::separatorItem(mtm));
    add_item(&bar.menu, &bar.target, "Show Kartaro", TAG_SHOW, None, mtm);
    add_item(&bar.menu, &bar.target, "Quit Kartaro", TAG_QUIT, None, mtm);
    bar.shown = Some((waiting.to_vec(), counts.to_vec(), bells.to_vec(), look));
}

/// The title and the tooltip of the item. The title has one counter for each status with cards,
/// in board order. A status with no cards gives no counter (G-75). The tooltip gives the name of
/// each status of the title.
fn counters(counts: &[(Status, usize)], format: MenuBarFormat) -> (String, String) {
    let visible: Vec<(Status, usize)> = counts.iter().copied().filter(|(_, count)| *count > 0).collect();
    let title = match format {
        MenuBarFormat::Code => {
            visible.iter().map(|(s, count)| format!("{}{count}", code(*s))).collect::<Vec<_>>().join(" ")
        }
        MenuBarFormat::Name => {
            visible.iter().map(|(s, count)| format!("{} {count}", s.label())).collect::<Vec<_>>().join(" · ")
        }
        MenuBarFormat::Number => visible.iter().map(|(_, count)| count.to_string()).collect::<Vec<_>>().join(" · "),
    };
    let tooltip = visible.iter().map(|(s, count)| format!("{}: {count}", s.label())).collect::<Vec<_>>().join(", ");
    (title, tooltip)
}

/// The code of a status in the `code` format. `Doing` and `Done` start with the same letter,
/// so `Done` is a check mark.
fn code(status: Status) -> &'static str {
    match status {
        Status::Backlog => "B",
        Status::Todo => "T",
        Status::Doing => "D",
        Status::AwaitingHuman => "A",
        Status::Review => "R",
        Status::Done => "✓",
        Status::Archived => "X",
    }
}

/// Adds an item that sends `tag` to the target. `object` is the `representedObject` of the item.
fn add_item(menu: &NSMenu, target: &Target, title: &str, tag: isize, object: Option<&NSString>, mtm: MainThreadMarker) {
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
        let object: Option<&AnyObject> = object.map(|o| &***o);
        item.setRepresentedObject(object);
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
        // With running terminals, the board window asks first (G-87).
        let running = app.upgrade().map(|a| a.read(cx).running_terminals(cx)).unwrap_or(0);
        if running == 0 {
            return cx.quit();
        }
        show(cx);
        let main = cx.global::<MenuBar>().main;
        let _ = main.update(cx, |_, window, cx| app.update(cx, |app, cx| app.request_quit(window, cx)));
        return;
    }
    let MenuCmd::Card(reference) = cmd else {
        return show(cx);
    };
    // A terminal item shows the terminal (G-88).
    if let Some(id) = reference.strip_prefix(TERMINAL_PREFIX).and_then(|id| id.parse::<u64>().ok()) {
        show(cx);
        close_popup(cx);
        let main = cx.global::<MenuBar>().main;
        let _ = main.update(cx, |_, window, cx| app.update(cx, |app, cx| app.show_terminal(id, window, cx)));
        return;
    }
    // A card that waits for the human opens the small answer window (G-44).
    let asks = app
        .upgrade()
        .and_then(|app| app.read_with(cx, |app, _| app.detail_of(&reference)))
        .is_some_and(|d| d.task.status == Status::AwaitingHuman);
    if asks && open_answer(&app, &reference, cx) {
        return;
    }
    open_in_app(app, Some(reference), cx);
}

/// Opens the small answer window for the open question of the task `reference`.
/// Returns `false` when the task has no open question or when the window cannot open.
fn open_answer(weak: &WeakEntity<KartaroApp>, reference: &str, cx: &mut App) -> bool {
    let Some(app) = weak.upgrade() else {
        return false;
    };
    let Some(d) = app.read_with(cx, |app, _| app.detail_of(reference)) else {
        return false;
    };
    let Some(c) = question::open_question(&d) else {
        return false;
    };
    answer_window::open(weak.clone(), &d, c, cx).is_ok()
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
            // A card opens over the project of the window (G-159).
            match &reference {
                Some(reference) => {
                    let _ = app.open_reference(reference, window, cx);
                }
                None => app.run_cmd(Cmd::AllProjects, window, cx),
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
    let main = cx.try_global::<MenuBar>().map(|bar| bar.main);
    // The main window is the last one, so it is in front: the cards open there.
    let mut windows = cx.windows();
    windows.sort_by_key(|window| Some(*window) == main);
    for window in windows {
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
            .find(|screen| {
                let f = screen.frame();
                middle.x >= f.origin.x
                    && middle.x < f.origin.x + f.size.width
                    && middle.y >= f.origin.y
                    && middle.y < f.origin.y + f.size.height
            })
            .or_else(|| NSScreen::mainScreen(mtm))?;
        let display = screen
            .deviceDescription()
            .objectForKey(ns_string!("NSScreenNumber"))
            .and_then(|number| number.downcast::<NSNumber>().ok())
            .map(|number| DisplayId::new(u64::from(number.unsignedIntValue())))
            .filter(|id| cx.displays().iter().any(|display| display.id() == *id));
        let screen = screen.frame();
        // AppKit has the origin at the bottom left corner of the screen. GPUI wants the top left.
        let width = f64::from(wanted.width);
        let max_x = (screen.size.width - width).max(0.);
        let x = (middle.x - screen.origin.x - width / 2.).clamp(0., max_x);
        let y = screen.size.height - (item.origin.y - screen.origin.y);
        let bounds = Bounds { origin: point(px(x as f32), px(y as f32)), size: wanted };
        Some((display, bounds))
    }
}

// ------------------------------------------------------------ global shortcut

use std::ffi::c_void;
use std::sync::Mutex;

use async_channel::Sender;

/// Carbon modifier bits: Command, Shift, Option and Control.
const MODIFIER_CMD: u32 = 0x0100;
const MODIFIER_SHIFT: u32 = 0x0200;
const MODIFIER_OPTION: u32 = 0x0800;
const MODIFIER_CONTROL: u32 = 0x1000;

/// Carbon event class `keyb` and event kind `kEventHotKeyPressed`.
const K_EVENT_CLASS_KEYBOARD: u32 = 0x6B65_7962;
const K_EVENT_HOT_KEY_PRESSED: u32 = 5;
/// The signature of the one hotkey of Kartaro: `KRTQ`.
const HOT_KEY_SIGNATURE: u32 = 0x4B52_5451;
const NO_ERR: i32 = 0;

type EventHandlerCallRef = *mut c_void;
type EventRef = *mut c_void;
type EventTargetRef = *mut c_void;
type EventHandlerRef = *mut c_void;
type EventHotKeyRef = *mut c_void;
type OSStatus = i32;

#[repr(C)]
struct EventTypeSpec {
    event_class: u32,
    event_kind: u32,
}

#[repr(C)]
struct EventHotKeyID {
    signature: u32,
    id: u32,
}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    #[link_name = "GetApplicationEventTarget"]
    fn get_application_event_target() -> EventTargetRef;
    #[link_name = "InstallEventHandler"]
    fn install_event_handler(
        target: EventTargetRef,
        handler: Option<extern "C" fn(EventHandlerCallRef, EventRef, *mut c_void) -> OSStatus>,
        num_types: usize,
        types: *const EventTypeSpec,
        user_data: *mut c_void,
        out_handler: *mut EventHandlerRef,
    ) -> OSStatus;
    #[link_name = "RegisterEventHotKey"]
    fn register_event_hot_key(
        key_code: u32,
        modifiers: u32,
        id: EventHotKeyID,
        target: EventTargetRef,
        options: u32,
        out_reference: *mut EventHotKeyRef,
    ) -> OSStatus;
    #[link_name = "UnregisterEventHotKey"]
    fn unregister_event_hot_key(reference: EventHotKeyRef) -> OSStatus;
    fn TISCopyCurrentKeyboardLayoutInputSource() -> *const c_void;
    fn TISGetInputSourceProperty(source: *const c_void, property: *const c_void) -> *const c_void;
    static kTISPropertyUnicodeKeyLayoutData: *const c_void;
    fn LMGetKbdType() -> u8;
    fn UCKeyTranslate(
        layout: *const u8,
        code: u16,
        action: u16,
        modifiers: u32,
        keyboard_type: u32,
        options: u32,
        dead_keys: *mut u32,
        capacity: usize,
        length: *mut usize,
        text: *mut u16,
    ) -> OSStatus;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(value: *const c_void);
    fn CFDataGetBytePtr(data: *const c_void) -> *const u8;
}

/// The receiver of each press of the registered hotkey. `None` until `set_quick_add` runs.
static HOTKEY_TX: Mutex<Option<Sender<()>>> = Mutex::new(None);
/// The active hotkey as a pointer value. `0` when no shortcut is registered.
static HOTKEY_REF: Mutex<usize> = Mutex::new(0);
/// The Carbon event handler as a pointer value. Installed one time.
static HOTKEY_HANDLER: Mutex<usize> = Mutex::new(0);

/// A shortcut that Carbon can register.
struct Shortcut {
    key: String,
    key_code: u16,
    modifiers: u32,
}

/// `true` when `text` is a shortcut that `set_quick_add` can register.
pub(crate) fn is_valid_shortcut(text: &str) -> bool {
    parse_shortcut(text).is_some()
}

/// Makes the channel of the Quick add shortcut and registers the shortcut.
pub(crate) fn quick_add_channel(shortcut: Option<&str>) -> async_channel::Receiver<()> {
    let (tx, rx) = async_channel::unbounded();
    if let Ok(mut guard) = HOTKEY_TX.lock() {
        *guard = Some(tx);
    }
    let _ = register(shortcut);
    rx
}

/// Registers `shortcut` for the Quick add channel. `None` or a bad shortcut unregisters.
/// Returns `false` when the shortcut is not registered: the key is not on the keyboard layout,
/// or another app has the shortcut. Then no shortcut is active.
pub(crate) fn set_quick_add(shortcut: Option<&str>) -> bool {
    register(shortcut)
}

/// Registers `shortcut` with Carbon, after it unregisters the old hotkey.
/// Returns `true` when `shortcut` is `None` or the registration succeeds.
fn register(shortcut: Option<&str>) -> bool {
    let old = HOTKEY_REF.lock().map(|mut g| std::mem::replace(&mut *g, 0)).unwrap_or(0);
    if old != 0 {
        // SAFETY: the reference came from `register_event_hot_key` and is not unregistered before this call.
        unsafe { unregister_event_hot_key(old as EventHotKeyRef) };
    }
    let Some(shortcut) = shortcut else { return true };
    let Some(shortcut) = parse_shortcut(shortcut) else { return false };
    if MainThreadMarker::new().is_none() {
        return false;
    }
    let code = if shortcut.key.chars().count() == 1 && shortcut.key != " " {
        let Some(code) = layout_key_code(&shortcut.key) else { return false };
        code
    } else {
        shortcut.key_code
    };
    // SAFETY: `MainThreadMarker` shows the main thread, which Carbon needs.
    unsafe {
        ensure_event_handler();
        let mut reference: EventHotKeyRef = std::ptr::null_mut();
        let id = EventHotKeyID { signature: HOT_KEY_SIGNATURE, id: 1 };
        let status = register_event_hot_key(
            u32::from(code),
            shortcut.modifiers,
            id,
            get_application_event_target(),
            0,
            &mut reference,
        );
        if status != NO_ERR {
            return false;
        }
        if let Ok(mut guard) = HOTKEY_REF.lock() {
            *guard = reference as usize;
        }
        true
    }
}

/// Installs the Carbon handler for hotkey presses one time.
fn ensure_event_handler() {
    let Ok(mut handler) = HOTKEY_HANDLER.lock() else { return };
    if *handler != 0 {
        return;
    }
    let spec = EventTypeSpec { event_class: K_EVENT_CLASS_KEYBOARD, event_kind: K_EVENT_HOT_KEY_PRESSED };
    let mut reference: EventHandlerRef = std::ptr::null_mut();
    // SAFETY: this runs on the main thread and the types are the C types that Carbon gives.
    let status = unsafe {
        install_event_handler(
            get_application_event_target(),
            Some(hotkey_pressed),
            1,
            &spec,
            std::ptr::null_mut(),
            &mut reference,
        )
    };
    if status == NO_ERR {
        *handler = reference as usize;
    }
}

/// Carbon calls this function on the main thread when the hotkey is pressed.
extern "C" fn hotkey_pressed(_call: EventHandlerCallRef, _event: EventRef, _user: *mut c_void) -> OSStatus {
    if let Ok(guard) = HOTKEY_TX.lock()
        && let Some(tx) = guard.as_ref()
    {
        let _ = tx.try_send(());
    }
    NO_ERR
}

/// Parses a shortcut such as `cmd-shift-k`, `ctrl-alt-space` or `cmd-f2`.
fn parse_shortcut(text: &str) -> Option<Shortcut> {
    let mut parts: Vec<&str> = text.split('-').map(str::trim).filter(|p| !p.is_empty()).collect();
    let key = parts.pop()?;
    if parts.is_empty() {
        return None;
    }
    let mut modifiers = 0u32;
    for m in parts {
        match m.to_ascii_lowercase().as_str() {
            "cmd" | "command" => modifiers |= MODIFIER_CMD,
            "ctrl" | "control" => modifiers |= MODIFIER_CONTROL,
            "alt" | "option" | "opt" => modifiers |= MODIFIER_OPTION,
            "shift" => modifiers |= MODIFIER_SHIFT,
            _ => return None,
        }
    }
    if modifiers & (MODIFIER_CMD | MODIFIER_CONTROL | MODIFIER_OPTION) == 0 {
        return None;
    }
    let key = match key.to_ascii_lowercase().as_str() {
        "equal" => "=",
        "minus" => "-",
        "bracketright" => "]",
        "bracketleft" => "[",
        "quote" => "'",
        "semicolon" => ";",
        "backslash" => "\\",
        "comma" => ",",
        "slash" => "/",
        "period" => ".",
        "grave" => "`",
        _ => key,
    }
    .to_ascii_lowercase();
    let key_code = if key.chars().count() == 1 { 0 } else { key_code(&key)? };
    Some(Shortcut { key, key_code, modifiers })
}

/// Finds an unmodified character in the active macOS keyboard layout.
fn layout_key_code(key: &str) -> Option<u16> {
    // SAFETY: the caller runs on the main thread. The source owns the layout data until release.
    unsafe {
        let source = TISCopyCurrentKeyboardLayoutInputSource();
        if source.is_null() {
            return None;
        }
        let data = TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData);
        let result = if data.is_null() {
            None
        } else {
            let layout = CFDataGetBytePtr(data);
            let keyboard = u32::from(LMGetKbdType());
            (0..128).find(|&code| {
                let mut text = [0u16; 8];
                let mut length = 0;
                let mut dead_keys = 0;
                let result = UCKeyTranslate(
                    layout,
                    code,
                    3,
                    0,
                    keyboard,
                    1,
                    &mut dead_keys,
                    text.len(),
                    &mut length,
                    text.as_mut_ptr(),
                );
                result == 0 && key.encode_utf16().eq(text[..length.min(text.len())].iter().copied())
            })
        };
        CFRelease(source);
        result
    }
}

/// The virtual key code of a named non-character key.
fn key_code(key: &str) -> Option<u16> {
    Some(match key {
        "return" | "enter" => 36,
        "tab" => 48,
        "space" => 49,
        "backspace" | "delete" => 51,
        "escape" | "esc" => 53,
        "f1" => 122,
        "f2" => 120,
        "f3" => 99,
        "f4" => 118,
        "f5" => 96,
        "f6" => 97,
        "f7" => 98,
        "f8" => 100,
        "f9" => 101,
        "f10" => 109,
        "f11" => 103,
        "f12" => 111,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counters_follow_the_format_and_hide_a_zero() {
        let counts = vec![(Status::AwaitingHuman, 2), (Status::Review, 0), (Status::Done, 5)];
        assert_eq!(
            counters(&counts, MenuBarFormat::Code),
            ("A2 ✓5".to_string(), "Awaiting human: 2, Done: 5".to_string())
        );
        assert_eq!(counters(&counts, MenuBarFormat::Name).0, "Awaiting human 2 · Done 5");
        assert_eq!(counters(&counts, MenuBarFormat::Number).0, "2 · 5");
    }

    #[test]
    fn counters_are_empty_without_cards() {
        let counts = vec![(Status::Review, 0), (Status::Done, 0)];
        assert_eq!(counters(&counts, MenuBarFormat::Code), (String::new(), String::new()));
    }

    #[test]
    fn each_status_has_its_code() {
        let codes: Vec<&str> = Status::ALL.into_iter().map(code).collect();
        assert_eq!(codes, ["B", "T", "D", "A", "R", "✓", "X"]);
    }

    #[test]
    fn parses_shortcuts() {
        let s = parse_shortcut("cmd-shift-k").unwrap();
        assert_eq!(s.key, "k");
        assert_eq!(s.modifiers, MODIFIER_CMD | MODIFIER_SHIFT);
        assert!(is_valid_shortcut("ctrl-alt-space"));
        assert!(is_valid_shortcut("option-f2"));
        assert!(!is_valid_shortcut("k"));
        assert!(!is_valid_shortcut("shift-k"));
        assert!(!is_valid_shortcut("cmd-unknown"));
    }
}
