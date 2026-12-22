//! Notifications of macOS.

/// Posts a notification and waits for the result. Do not call it on the UI thread.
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
