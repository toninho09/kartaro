//! Notifications with `notify-send`.

/// Posts a notification and waits for the result. Do not call it on the UI thread.
/// Linux: `notify-send` (libnotify) posts the notification. Without it there is none (G-95).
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
fn escape_body(text: &str) -> String {
    text.replace('\\', r"\\").replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::escape_body;

    #[test]
    fn body_shows_the_text_as_it_is() {
        assert_eq!(escape_body(r"Vec<T> & C:\new"), r"Vec&lt;T&gt; &amp; C:\\new");
    }
}
