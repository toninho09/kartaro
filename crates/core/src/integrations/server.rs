//! A local server for the tests of the services.
//! Doc: none

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;

#[derive(Debug, Clone)]
pub struct Request {
    pub method: String,
    pub path: String,
    /// The request line and the headers, in lower case.
    pub head: String,
    pub body: String,
}

impl Request {
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.body).unwrap()
    }
}

pub type Requests = Arc<Mutex<Vec<Request>>>;

/// Gives the base URL and the requests. `answer` gives the status, the more headers and the body of the
/// reply to each request.
pub fn serve(answer: impl Fn(&Request) -> (u16, String, String) + Send + 'static) -> (String, Requests) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let requests = Requests::default();
    let seen = requests.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let request = read(&mut stream);
            let (status, headers, body) = answer(&request);
            seen.lock().unwrap().push(request);
            let length = body.len();
            let reply = format!("HTTP/1.1 {status} x\r\n{headers}Content-Length: {length}\r\nConnection: close");
            let _ = stream.write_all(format!("{reply}\r\n\r\n{body}").as_bytes());
        }
    });
    (base, requests)
}

fn read(stream: &mut impl Read) -> Request {
    let mut got = Vec::new();
    let mut buffer = [0; 4096];
    loop {
        let n = stream.read(&mut buffer).unwrap();
        got.extend_from_slice(&buffer[..n]);
        let text = String::from_utf8_lossy(&got);
        let Some((head, body)) = text.split_once("\r\n\r\n") else {
            assert!(n > 0, "a request with no end of the headers");
            continue;
        };
        let head = head.to_lowercase();
        let length = head.lines().find_map(|line| line.strip_prefix("content-length:")?.trim().parse().ok());
        if body.len() >= length.unwrap_or(0) {
            let mut line = text.split(' ');
            let (method, path) = (line.next().unwrap().to_string(), line.next().unwrap().to_string());
            return Request { method, path, head, body: body.to_string() };
        }
        assert!(n > 0, "a request with a short body");
    }
}
