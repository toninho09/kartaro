//! Notifications. There are none on Windows yet, and Settings does not show them.

/// Posts no notification.
pub fn post(_: &str, _: &str) -> Result<(), String> {
    Err("Kartaro has no notifications on Windows yet".into())
}
