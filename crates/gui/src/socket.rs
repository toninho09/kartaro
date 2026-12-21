//! The Unix socket that receives requests from the CLI, the MCP server and a second GUI, for
//! example `open api#12`, `focus` or `show`.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::OnceLock;
use std::sync::mpsc::{self, Sender as ReplySender};
use std::time::Duration;

use async_channel::Sender;

/// The maximum length of a request line in bytes.
const MAX_REQUEST: u64 = 1024;

/// A request from a client. The GUI sends the reply line on the channel.
pub enum Request {
    /// `open <reference>`: show the task dialog. The reply is `ok` or the error text.
    Open(String, ReplySender<String>),
    /// `focus`: the reply is the reference of the open task dialog, or an empty line.
    Focus(ReplySender<String>),
    /// `show`: bring the board window to the front. The reply is `ok`.
    Show(ReplySender<String>),
}

/// Takes the lock file `$KARTARO_HOME/gui.lock`, so that only one GUI runs on a database.
/// Returns `false` when another GUI holds the lock. The lock stays until the process ends.
/// When the file cannot be opened, the GUI starts anyway.
pub fn lock_instance() -> bool {
    static LOCK: OnceLock<File> = OnceLock::new();
    let path = kartaro_core::db::home_dir().join("gui.lock");
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let Ok(file) = OpenOptions::new().create(true).truncate(false).write(true).open(&path) else {
        return true;
    };
    match file.try_lock() {
        Ok(()) => {
            let _ = LOCK.set(file);
            true
        }
        Err(TryLockError::WouldBlock) => false,
        Err(_) => true,
    }
}

/// Sends `show` to the GUI that listens on the socket. Returns `true` when a GUI replies.
/// A second GUI calls this before it starts, then quits: the first GUI shows its window.
pub fn show_first() -> bool {
    show_first_on(&kartaro_core::db::gui_socket_path())
}

fn show_first_on(path: &std::path::Path) -> bool {
    let Ok(mut stream) = UnixStream::connect(path) else {
        return false;
    };
    // A socket file without a GUI gives no reply. The GUI replies in a moment.
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    if stream.write_all(b"show\n").is_err() {
        return false;
    }
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).is_ok_and(|n| n > 0)
}

/// Binds `$KARTARO_HOME/gui.sock` with mode 0600 and reads one request per connection.
/// The GUI replies on the request channel. An active GUI keeps its socket.
pub fn listen(tx: Sender<Request>) {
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
            let tx = tx.clone();
            std::thread::spawn(move || serve(stream, tx));
        }
    });
}

/// Reads one request line from `stream`, sends it to the GUI, waits for the reply line and
/// writes it back.
fn serve(mut stream: UnixStream, tx: Sender<Request>) {
    // A client that sends no line closes the connection after 2 s. The thread then ends. When the
    // GUI sends no reply in 2 s, the client gets an empty line.
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let Ok(reader_side) = stream.try_clone() else { return };
    let mut line = String::new();
    // A request is one short line. The limit stops a client that sends a line with no end.
    if BufReader::new(reader_side.take(MAX_REQUEST)).read_line(&mut line).is_err() {
        return;
    }
    let (reply_tx, reply_rx) = mpsc::channel();
    let request = match line.trim() {
        "focus" => Request::Focus(reply_tx),
        "show" => Request::Show(reply_tx),
        other => match other.strip_prefix("open ") {
            Some(reference) if !reference.is_empty() => Request::Open(reference.to_string(), reply_tx),
            _ => return,
        },
    };
    let reply = if tx.send_blocking(request).is_ok() {
        reply_rx.recv_timeout(Duration::from_secs(2)).unwrap_or_default()
    } else {
        String::new()
    };
    let _ = writeln!(stream, "{reply}");
    let _ = stream.flush();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(request: &str, reply: Option<&str>) -> String {
        let (mut client, server) = UnixStream::pair().unwrap();
        let (tx, rx) = async_channel::unbounded();
        let thread = std::thread::spawn(move || serve(server, tx));
        client.write_all(request.as_bytes()).unwrap();
        match rx.recv_blocking().unwrap() {
            Request::Open(reference, reply_tx) => {
                assert_eq!(reference, "api#1");
                reply_tx.send(reply.unwrap_or("").into()).unwrap();
            }
            Request::Focus(reply_tx) => reply_tx.send(reply.unwrap_or("").into()).unwrap(),
            Request::Show(reply_tx) => reply_tx.send(reply.unwrap_or("").into()).unwrap(),
        }
        let mut reader = BufReader::new(client);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        thread.join().unwrap();
        line.trim().to_string()
    }

    #[test]
    fn focus_with_an_open_dialog_returns_the_reference() {
        assert_eq!(run("focus\n", Some("api#12")), "api#12");
    }

    #[test]
    fn focus_without_a_dialog_returns_an_empty_line() {
        assert_eq!(run("focus\n", None), "");
    }

    #[test]
    fn open_returns_an_empty_line() {
        assert_eq!(run("open api#1\n", None), "");
    }

    #[test]
    fn show_returns_the_reply() {
        assert_eq!(run("show\n", Some("ok")), "ok");
    }

    #[test]
    fn show_without_a_gui_is_false() {
        // No GUI listens on a path that is not a socket.
        assert!(!show_first_on(&std::env::temp_dir().join(format!("kartaro-no-gui-{}", std::process::id()))));
    }
}
