//! Notifications of the system. Sending runs on a separate thread, so the UI does not wait.
//! A click on a notification does not open the task. `UNUserNotificationCenter` needs an
//! app bundle with a bundle identifier. Without one it aborts the process (G-26). An
//! unbundled binary sends text-only notifications. The menu bar item opens the task.

use kartaro_app::notices::Notice;
use kartaro_core::journal::OrLog;

pub use crate::platform::notify::post;

/// Posts each notification, in the order of the list.
pub fn send_all(list: Vec<Notice>) {
    for notice in list {
        send(notice.title, notice.body);
    }
}

/// Posts a notification on a separate thread. An error goes in the service log.
pub fn send(title: String, message: String) {
    std::thread::spawn(move || post(&title, &message).or_log("notification"));
}
