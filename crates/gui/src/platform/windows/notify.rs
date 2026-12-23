//! Notifications of Windows. The tray icon posts them, so the program needs no installer and no app ID.

/// Posts a notification. A click on it shows the board window.
pub fn post(title: &str, message: &str) -> Result<(), String> {
    super::tray_icon::notify(title, message)
}
