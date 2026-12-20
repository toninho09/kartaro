//! The Unix socket that receives requests from the CLI and the MCP server, for example
//! `open api#12` or `focus`.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::mpsc::{self, Sender as ReplySender};
use std::time::Duration;

use async_channel::Sender;

/// A request from a client. The GUI sends the reply line on the channel.
pub enum Request {
    /// `open <reference>`: show the task dialog. The reply is an empty line.
    Open(String, ReplySender<String>),
    /// `focus`: the reply is the reference of the open task dialog, or an empty line.
    Focus(ReplySender<String>),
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
    // A client that sends no line closes the connection after 2 s. The thread then ends.
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let Ok(reader_side) = stream.try_clone() else { return };
    let mut line = String::new();
    if BufReader::new(reader_side).read_line(&mut line).is_err() {
        return;
    }
    let (reply_tx, reply_rx) = mpsc::channel();
    let request = match line.trim() {
        "focus" => Request::Focus(reply_tx),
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
}
