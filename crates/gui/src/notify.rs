//! Notifications of the system. Sending runs on a separate thread, so the UI does not wait.
//! A click on a notification does not open the task. `UNUserNotificationCenter` needs an
//! app bundle with a bundle identifier. Without one it aborts the process (G-26). An
//! unbundled binary sends text-only notifications. The menu bar item opens the task.

pub use crate::platform::notify::post;

/// Posts a notification on a separate thread. An error has no effect.
pub fn send(title: String, message: String) {
    std::thread::spawn(move || post(&title, &message));
}
