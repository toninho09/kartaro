//! The Unix socket that receives orders from the CLI, for example `kartaro open api#12`.

use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};

use async_channel::Sender;

/// Binds `$KARTARO_HOME/gui.sock` with mode 0600 and reads one order per connection.
/// An order `open <reference>` goes to `tx`. An active GUI keeps its socket.
pub fn listen(tx: Sender<String>) {
    let path = kartaro_core::db::gui_socket_path();
    if UnixStream::connect(&path).is_ok() {
        // Another GUI is active.
        return;
    }
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::remove_file(&path);
    let Ok(listener) = UnixListener::bind(&path) else {
        return;
    };
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            if let Some(reference) = read_open(stream) {
                let _ = tx.send_blocking(reference);
            }
        }
    });
}

/// Reads one line from the connection and closes it. Returns the reference of `open <reference>`.
fn read_open(stream: UnixStream) -> Option<String> {
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).ok()?;
    let reference = line.trim().strip_prefix("open ")?;
    (!reference.is_empty()).then(|| reference.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn reads_the_open_order() {
        let (mut writer, reader) = UnixStream::pair().unwrap();
        writer.write_all(b"open api#1\n").unwrap();
        assert_eq!(read_open(reader).as_deref(), Some("api#1"));
    }

    #[test]
    fn ignores_other_lines() {
        let (mut writer, reader) = UnixStream::pair().unwrap();
        writer.write_all(b"hello\n").unwrap();
        assert_eq!(read_open(reader), None);
    }
}
