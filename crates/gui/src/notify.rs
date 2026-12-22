//! Notifications of the system. Sending runs on a separate thread, so the UI does not wait.
//! A click on a notification does not open the task. `UNUserNotificationCenter` needs an
//! app bundle with a bundle identifier. Without one it aborts the process (G-26). An
//! unbundled binary sends text-only notifications. The menu bar item opens the task.

/// Posts a notification on a separate thread. An error has no effect.
pub fn send(title: String, message: String) {
    std::thread::spawn(move || post(&title, &message));
}

/// Posts a notification and waits for the result. Do not call it on the UI thread.
/// Linux: `notify-send` (libnotify) posts the notification. Without it there is none (G-95).
#[cfg(not(target_os = "macos"))]
pub fn post(title: &str, message: &str) -> Result<(), String> {
    let out = std::process::Command::new("notify-send")
        .args(["--app-name=Kartaro", "--", title, &escape_body(message)])
        .output()
        .map_err(|e| format!("notify-send: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    Err(format!("notify-send: {}", String::from_utf8_lossy(&out.stderr).trim()))
}

/// `notify-send` reads backslash escapes in the body, and the desktop reads markup in it.
/// The title is plain text.
#[cfg(not(target_os = "macos"))]
fn escape_body(text: &str) -> String {
    text.replace('\\', r"\\").replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Posts a notification and waits for the result. Do not call it on the UI thread.
#[cfg(target_os = "macos")]
pub fn post(title: &str, message: &str) -> Result<(), String> {
    use std::sync::Once;
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        // An unbundled binary must borrow a bundle ID to post notifications.
        let id = mac_notification_sys::get_bundle_identifier_or_default("kartaro");
        let _ = mac_notification_sys::set_application(&id);
    });
    mac_notification_sys::send_notification(title, None, message, None).map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(all(test, not(target_os = "macos")))]
mod tests {
    use super::escape_body;

    #[test]
    fn body_shows_the_text_as_it_is() {
        assert_eq!(escape_body(r"Vec<T> & C:\new"), r"Vec&lt;T&gt; &amp; C:\\new");
    }
}
