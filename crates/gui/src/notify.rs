//! macOS notifications. Sending runs on a separate thread, so the UI does not wait.
//! A click on a notification does not open the task. `UNUserNotificationCenter` needs an
//! app bundle with a bundle identifier. Without one it aborts the process (G-26). An
//! unbundled binary sends text-only notifications. The menu bar item opens the task.

use std::sync::Once;

pub fn send(title: String, message: String) {
    static INIT: Once = Once::new();
    std::thread::spawn(move || {
        INIT.call_once(|| {
            // An unbundled binary must borrow a bundle ID to post notifications.
            let id = mac_notification_sys::get_bundle_identifier_or_default("kartaro");
            let _ = mac_notification_sys::set_application(&id);
        });
        let _ = mac_notification_sys::send_notification(&title, None, &message, None);
    });
}
