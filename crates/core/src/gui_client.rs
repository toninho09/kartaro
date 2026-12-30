//! Sends a request to the GUI that runs now. The CLI, the MCP server and a second GUI use it.
//! Doc: docs/architecture/runtime.md

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::time::Duration;

use crate::platform::ipc::Stream;

/// The result of one request.
#[derive(Debug, PartialEq, Eq)]
pub enum Reply {
    /// The reply line of the GUI, without the spaces at its ends. It can be empty.
    Line(String),
    /// No GUI listens on the socket.
    NoGui,
    /// A GUI listens on the socket, but it sends no line in 2 s.
    NoReply,
}

/// Sends `request` (one line, without the line end) to the GUI socket `path` and reads the reply line.
pub fn request(path: &Path, request: &str) -> Reply {
    let Ok(mut stream) = Stream::connect(path) else { return Reply::NoGui };
    if stream.set_read_timeout(Some(Duration::from_secs(2))).is_err() {
        return Reply::NoGui;
    }
    if stream.write_all(format!("{request}\n").as_bytes()).is_err() {
        return Reply::NoReply;
    }
    let mut line = String::new();
    // A timeout is an error. The end of the stream (0 bytes) is also no reply.
    match BufReader::new(stream).read_line(&mut line) {
        Ok(n) if n > 0 => Reply::Line(line.trim().to_string()),
        _ => Reply::NoReply,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::platform::ipc;

    #[test]
    fn a_request_gets_a_line_or_the_reason() {
        let dir = std::env::temp_dir().join(format!("kartaro-client-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("gui.sock");
        assert_eq!(request(&path, "focus"), Reply::NoGui);
        let listener = ipc::bind(&path).unwrap();
        let server = std::thread::spawn(move || {
            for reply in ["api#1\n", "\n", ""] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut line = String::new();
                BufReader::new(stream.try_clone().unwrap()).read_line(&mut line).unwrap();
                assert_eq!(line, "focus\n");
                stream.write_all(reply.as_bytes()).unwrap();
            }
        });
        assert_eq!(request(&path, "focus"), Reply::Line("api#1".into()));
        assert_eq!(request(&path, "focus"), Reply::Line(String::new()));
        assert_eq!(request(&path, "focus"), Reply::NoReply);
        server.join().unwrap();
        // The file of a GUI that ended does not stop a new one.
        // A process that another test starts at that moment has a copy of the listener until its `exec`, and
        // then there is no reply. macOS cannot make a socket that a child does not inherit in one step, so
        // there the process can keep the copy until its end.
        let end = Instant::now() + Duration::from_secs(10);
        let mut reply = request(&path, "focus");
        while reply == Reply::NoReply && !cfg!(target_os = "macos") && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
            reply = request(&path, "focus");
        }
        assert!(reply == Reply::NoGui || cfg!(target_os = "macos") && reply == Reply::NoReply, "{reply:?}");
        assert!(ipc::bind(&path).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
