//! The tray icon with `Shell_NotifyIconW` (G-127). A hidden window on its own thread gets the clicks, so an
//! open menu does not stop the board.
//! Doc: docs/gui/system/platforms.md

use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use image::imageops::{FilterType, resize};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_LARGE_ICON, NIIF_NOSOUND, NIIF_USER, NIM_ADD,
    NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NIN_BALLOONUSERCLICK, NIN_SELECT, NOTIFYICON_VERSION_4, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIcon, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DispatchMessageW,
    GetMessageW, GetSystemMetrics, HICON, MF_GRAYED, MF_SEPARATOR, MF_STRING, MSG, PostMessageW, RegisterClassW,
    RegisterWindowMessageW, SM_CXICON, SM_CXSMICON, SetForegroundWindow, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    TrackPopupMenu, WM_APP, WM_CONTEXTMENU, WM_NULL, WNDCLASSW, WS_OVERLAPPED,
};

use super::wide;
use crate::platform::tray::{self, MenuCmd, Shown};

/// The message of the icon: a click, or a click on a notification.
const WM_ICON: u32 = WM_APP + 1;
/// `Shared::shown` changed.
const WM_REFRESH: u32 = WM_APP + 2;
/// `NIN_SELECT` from the keyboard.
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;

/// The values that the thread of the icon, the GUI and the notifications use.
struct Shared {
    /// The hidden window. 0 before its start.
    window: AtomicIsize,
    /// The small icon without and with the dot, and the large icon of a notification.
    icons: [AtomicIsize; 3],
    /// The message that Explorer sends when it starts again: the icon is then gone.
    taskbar_created: AtomicU32,
    shown: Mutex<Shown>,
    commands: async_channel::Sender<MenuCmd>,
}

static SHARED: OnceLock<Shared> = OnceLock::new();

pub(crate) struct TrayIcon;

impl TrayIcon {
    pub(in crate::platform) fn start(commands: async_channel::Sender<MenuCmd>) -> Self {
        let shared = Shared {
            window: AtomicIsize::new(0),
            icons: Default::default(),
            taskbar_created: AtomicU32::new(0),
            shown: Mutex::default(),
            commands,
        };
        if SHARED.set(shared).is_ok() {
            std::thread::spawn(run);
        }
        Self
    }

    pub(in crate::platform) fn set(&self, shown: Shown) {
        let Some(shared) = SHARED.get() else { return };
        *shared.shown() = shown;
        // SAFETY: a message to a window of this process. Before the start of the window, the message goes to
        // the calling thread and has no effect: the new icon reads `shown`.
        unsafe { PostMessageW(shared.window(), WM_REFRESH, 0, 0) };
    }

    /// Windows keeps the icon of a process that ended until the pointer is over it.
    pub(in crate::platform) fn remove(&self) {
        if let Some(shared) = SHARED.get() {
            shared.send(NIM_DELETE, &shared.data(0));
        }
    }
}

impl Shared {
    fn window(&self) -> HWND {
        self.window.load(Ordering::Acquire) as HWND
    }

    fn icon(&self, index: usize) -> HICON {
        self.icons[index].load(Ordering::Acquire) as HICON
    }

    fn shown(&self) -> MutexGuard<'_, Shown> {
        self.shown.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn data(&self, flags: u32) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.window(),
            uID: 1,
            uFlags: flags,
            uCallbackMessage: WM_ICON,
            ..Default::default()
        }
    }

    fn send(&self, message: u32, data: &NOTIFYICONDATAW) -> bool {
        // SAFETY: `data` has its size, and it lives until the call returns.
        unsafe { Shell_NotifyIconW(message, data) != 0 }
    }

    /// Adds the icon (`NIM_ADD`) or changes it (`NIM_MODIFY`).
    fn draw(&self, message: u32) {
        let mut data = self.data(NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP);
        let shown = self.shown();
        data.hIcon = self.icon(usize::from(shown.waits()));
        let counts = shown.tooltip();
        drop(shown);
        copy(&mut data.szTip, &if counts.is_empty() { "Kartaro".into() } else { format!("Kartaro\n{counts}") });
        let done = self.send(message, &data);
        if message == NIM_ADD && done {
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            self.send(NIM_SETVERSION, &data);
        }
    }

    /// Shows the menu at the point and sends the command of the selected line.
    fn menu(&self, x: i32, y: i32) {
        let mut lines = self.shown().lines();
        let cards = lines.len();
        lines.push(("Show Kartaro".into(), Some(MenuCmd::Show)));
        lines.push(("Quit Kartaro".into(), Some(MenuCmd::Quit)));
        // SAFETY: the menu lives until `DestroyMenu`, and each text until its call returns.
        let picked = unsafe {
            let menu = CreatePopupMenu();
            for (i, (text, cmd)) in lines.iter().enumerate() {
                if i == cards {
                    AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
                }
                let flags = if cmd.is_some() { MF_STRING } else { MF_STRING | MF_GRAYED };
                AppendMenuW(menu, flags, i + 1, wide(&label(text)).as_ptr());
            }
            // Without the two extra calls, a click outside of the menu does not close it.
            SetForegroundWindow(self.window());
            let picked =
                TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, x, y, 0, self.window(), std::ptr::null());
            PostMessageW(self.window(), WM_NULL, 0, 0);
            DestroyMenu(menu);
            picked
        };
        // 0: the user selected nothing.
        let line = usize::try_from(picked).ok().and_then(|n| n.checked_sub(1)).and_then(|i| lines.into_iter().nth(i));
        if let Some((_, Some(cmd))) = line {
            let _ = self.commands.try_send(cmd);
        }
    }
}

/// Posts a notification with the icon. The sounds of Kartaro are separate, so it has no sound.
pub(super) fn notify(title: &str, message: &str) -> Result<(), String> {
    let shared = SHARED.get().filter(|s| !s.window().is_null()).ok_or("the tray icon did not start")?;
    let mut data = shared.data(NIF_INFO);
    copy(&mut data.szInfoTitle, title);
    // An empty text removes the notification.
    copy(&mut data.szInfo, if message.is_empty() { " " } else { message });
    data.dwInfoFlags = NIIF_USER | NIIF_LARGE_ICON | NIIF_NOSOUND;
    data.hBalloonIcon = shared.icon(2);
    if shared.send(NIM_MODIFY, &data) { Ok(()) } else { Err("Windows did not accept the notification".into()) }
}

/// The text of a line of the menu. One `&` marks an access key, and a tab starts a second column.
fn label(text: &str) -> String {
    text.replace('&', "&&").replace('\t', " ")
}

/// Copies `text` to a field with a fixed size. A text that is too long ends with `…`.
fn copy(field: &mut [u16], text: &str) {
    let max = field.len() - 1;
    let mut units: Vec<u16> = text.encode_utf16().collect();
    if units.len() > max {
        units.truncate(max - 1);
        // Half of a character is not valid.
        if units.last().is_some_and(|u| (0xD800..0xDC00).contains(u)) {
            units.pop();
        }
        units.push(0x2026);
    }
    field[..units.len()].copy_from_slice(&units);
    field[units.len()] = 0;
}

/// An icon of `size` pixels from the RGBA image.
fn icon(image: &image::RgbaImage, size: i32) -> HICON {
    let side = size.max(1) as u32;
    let image = resize(image, side, side, FilterType::Triangle);
    let colors: Vec<u8> = image.pixels().flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
    // The mask has one bit for each pixel, in rows of 16 bits. The alpha of the colors has the shape.
    let mask = vec![0u8; (side.div_ceil(16) * 2 * side) as usize];
    // SAFETY: the two buffers have the size of the icon.
    unsafe { CreateIcon(std::ptr::null_mut(), size, size, 1, 32, mask.as_ptr(), colors.as_ptr()) }
}

/// Makes the hidden window and the icon, then reads the messages until the process ends.
fn run() {
    let (Some(shared), Some([plain, dotted])) = (SHARED.get(), tray::icons()) else { return };
    let class = wide("KartaroTray");
    // SAFETY: the class name lives until the end of the thread. `on_message` has the correct type.
    unsafe {
        let (small, large) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CXICON));
        for (slot, icon) in shared.icons.iter().zip([icon(&plain, small), icon(&dotted, small), icon(&plain, large)]) {
            slot.store(icon as isize, Ordering::Release);
        }
        shared.taskbar_created.store(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()), Ordering::Release);
        let instance = GetModuleHandleW(std::ptr::null());
        let info = WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: instance,
            lpszClassName: class.as_ptr(),
            ..Default::default()
        };
        RegisterClassW(&info);
        // Explorer sends `TaskbarCreated` only to a top level window, so this is not a message window.
        let none = std::ptr::null_mut();
        let name = class.as_ptr();
        let window = CreateWindowExW(0, name, name, WS_OVERLAPPED, 0, 0, 0, 0, none, none, instance, std::ptr::null());
        if window.is_null() {
            return eprintln!("kartaro: no tray icon: {}", std::io::Error::last_os_error());
        }
        shared.window.store(window as isize, Ordering::Release);
        shared.draw(NIM_ADD);
        let mut message = MSG::default();
        while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
            DispatchMessageW(&message);
        }
    }
}

unsafe extern "system" fn on_message(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let Some(shared) = SHARED.get() else {
        // SAFETY: the values are from Windows.
        return unsafe { DefWindowProcW(window, message, wparam, lparam) };
    };
    match message {
        WM_REFRESH => shared.draw(NIM_MODIFY),
        // The low word is the event. The point is in `wparam`, and it can be negative.
        WM_ICON => match lparam as u32 & 0xFFFF {
            NIN_SELECT | NIN_KEYSELECT | NIN_BALLOONUSERCLICK => {
                let _ = shared.commands.try_send(MenuCmd::Show);
            }
            WM_CONTEXTMENU => shared.menu(i32::from(wparam as i16), i32::from((wparam >> 16) as i16)),
            _ => {}
        },
        _ if message != 0 && message == shared.taskbar_created.load(Ordering::Acquire) => shared.draw(NIM_ADD),
        // SAFETY: the values are from Windows.
        _ => return unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copied(text: &str) -> String {
        let mut field = [7u16; 6];
        copy(&mut field, text);
        String::from_utf16(&field[..field.iter().position(|u| *u == 0).unwrap()]).unwrap()
    }

    #[test]
    fn a_long_text_ends_with_an_ellipsis() {
        assert_eq!(copied("olá"), "olá");
        assert_eq!(copied("12345"), "12345");
        assert_eq!(copied("123456"), "1234…");
        assert_eq!(copied("123😀4"), "123…", "no half of a character");
    }

    #[test]
    fn a_line_of_the_menu_shows_the_text_as_it_is() {
        assert_eq!(label("api#1 R&D\tnow"), "api#1 R&&D now");
    }
}
