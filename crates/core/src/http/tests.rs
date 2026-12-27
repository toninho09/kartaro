use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::thread;

use super::*;

const TOKEN: &str = "fake-token-123";

/// A server of one request. It gives the URL (with the fake token in it) and the text of the request.
/// It waits `delay` before it sends `reply`.
fn serve(reply: String, delay: Duration) -> (String, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/bot{TOKEN}/send", listener.local_addr().unwrap());
    let (sender, request) = mpsc::channel();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut got = Vec::new();
        let mut buffer = [0; 4096];
        // A TLS greeting starts with the byte 22 and has no headers.
        while !complete(&got) && got.first() != Some(&22) {
            match stream.read(&mut buffer).unwrap() {
                0 => break,
                n => got.extend_from_slice(&buffer[..n]),
            }
        }
        let _ = sender.send(String::from_utf8_lossy(&got).into_owned());
        thread::sleep(delay);
        // The client can close before the end.
        let _ = stream.write_all(reply.as_bytes());
    });
    (url, request)
}

/// `true` when the headers and the body of `Content-Length` are there.
fn complete(request: &[u8]) -> bool {
    let text = String::from_utf8_lossy(request);
    let Some((head, body)) = text.split_once("\r\n\r\n") else { return false };
    let length = head.lines().find_map(|line| line.to_lowercase().strip_prefix("content-length:")?.trim().parse().ok());
    body.len() >= length.unwrap_or(0)
}

fn reply(status: &str, headers: &str, body: &str) -> String {
    format!("HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
}

/// Without the proxy of the environment, which is not for a local server.
fn client(timeout: Duration) -> Client {
    Client::with(timeout, None)
}

fn get(reply: String) -> Result<Reply, HttpError> {
    let (url, _request) = serve(reply, Duration::ZERO);
    client(TIMEOUT).get(&url, &[])
}

fn no_token(error: HttpError) {
    let text = format!("{error} {error:?}");
    assert!(!text.contains(TOKEN) && !text.contains("127.0.0.1"), "{text}");
}

#[test]
fn a_get_and_a_post_send_their_headers_and_body() {
    let (url, request) = serve(reply("200 OK", "", "fine é"), Duration::ZERO);
    let got = client(TIMEOUT).get(&url, &[("Authorization", "Bearer x")]).unwrap();
    assert_eq!(got, Reply { status: 200, body: "fine é".into(), retry_after: None });
    let request = request.recv().unwrap().to_lowercase();
    assert!(request.starts_with("get /bot") && request.contains("authorization: bearer x"), "{request}");

    let json = serde_json::json!({ "text": "hi" });
    for (payload, kind, body) in [
        (Payload::Json(&json), "application/json", r#"{"text":"hi"}"#),
        (Payload::Text("hi é"), "text/plain; charset=utf-8", "hi é"),
    ] {
        let (url, request) = serve(reply("200 OK", "", ""), Duration::ZERO);
        assert_eq!(client(TIMEOUT).post(&url, &[("Title", "t")], payload).unwrap().status, 200);
        let request = request.recv().unwrap();
        assert!(request.to_lowercase().contains(&format!("content-type: {kind}")), "{request}");
        assert!(request.to_lowercase().contains("title: t") && request.ends_with(body), "{request}");
    }
}

#[test]
fn an_error_status_is_a_reply() {
    let got = get(reply("404 Not Found", "", "no chat")).unwrap();
    assert_eq!((got.status, got.body.as_str()), (404, "no chat"));
    let got = get(reply("429 Too Many Requests", "Retry-After: 7\r\n", "")).unwrap();
    assert_eq!((got.status, got.retry_after), (429, Some(Duration::from_secs(7))));
}

#[test]
fn retry_after_can_be_a_date() {
    assert_eq!(wait("Sun, 06 Nov 1994 08:49:37 GMT"), Some(Duration::ZERO));
    assert!(wait("Thu, 31 Dec 2099 00:00:00 GMT").unwrap() > Duration::from_secs(1_000_000));
    assert_eq!(wait("soon"), None);
}

#[test]
fn a_redirect_is_not_followed() {
    let (target, request) = serve(reply("200 OK", "", "moved"), Duration::ZERO);
    let got = get(reply("302 Found", &format!("Location: {target}\r\n"), "")).unwrap();
    assert_eq!(got.status, 302);
    assert!(request.recv_timeout(Duration::from_millis(200)).is_err());
}

#[test]
fn a_slow_server_ends_at_the_time_limit() {
    let (url, _request) = serve(reply("200 OK", "", ""), Duration::from_secs(5));
    let error = client(Duration::from_millis(300)).get(&url, &[]).unwrap_err();
    assert_eq!(error, HttpError::TimedOut);
    no_token(error);
}

#[test]
fn a_closed_port_is_no_connection() {
    let address = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let url = format!("http://{address}/bot{TOKEN}");
    let error = client(TIMEOUT).post(&url, &[], Payload::Text("x")).unwrap_err();
    assert_eq!(error, HttpError::NoConnection);
    no_token(error);
}

#[test]
fn a_large_reply_is_an_error() {
    let limit = MAX_REPLY_BYTES as usize;
    assert_eq!(get(reply("200 OK", "", &"a".repeat(limit - 1))).unwrap().body.len(), limit - 1);
    let error = get(reply("200 OK", "", &"a".repeat(limit + 1))).unwrap_err();
    assert_eq!(error, HttpError::Other);
    no_token(error);
}

#[test]
fn a_server_without_tls_is_a_tls_error() {
    let (url, _request) = serve(reply("200 OK", "", ""), Duration::ZERO);
    let error = client(TIMEOUT).get(&url.replace("http:", "https:"), &[]).unwrap_err();
    assert_eq!(error, HttpError::Tls);
    no_token(error);
}

#[test]
fn a_bad_url_or_reply_has_no_token() {
    for url in [format!("not a url {TOKEN}"), format!("ftp://{TOKEN}/x")] {
        no_token(client(TIMEOUT).get(&url, &[]).unwrap_err());
    }
    no_token(get(format!("{TOKEN} is not HTTP\r\n\r\n")).unwrap_err());
}

#[test]
fn each_error_of_the_library_has_a_kind() {
    use std::io::{Error, ErrorKind};
    for (error, kind) in [
        (ureq::Error::HostNotFound, HttpError::NoConnection),
        (ureq::Error::ConnectionFailed, HttpError::NoConnection),
        (ureq::Error::Tls(TOKEN), HttpError::Tls),
        (ureq::Error::Io(Error::new(ErrorKind::TimedOut, TOKEN)), HttpError::TimedOut),
        (ureq::Error::Io(Error::new(ErrorKind::ConnectionReset, TOKEN)), HttpError::NoConnection),
        (ureq::Error::Io(Error::other(rustls::Error::DecryptError)), HttpError::Tls),
        (ureq::Error::Io(Error::other(TOKEN)), HttpError::Other),
        (ureq::Error::BadUri(TOKEN.into()), HttpError::Other),
    ] {
        let got = classify(error);
        assert_eq!(got, kind);
        no_token(got);
    }
}

#[test]
fn an_unknown_host_is_no_connection() {
    let error = client(TIMEOUT).get(&format!("http://example.invalid/{TOKEN}"), &[]).unwrap_err();
    assert_eq!(error, HttpError::NoConnection);
    no_token(error);
}

#[test]
fn a_socks_proxy_is_used() {
    let address = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let proxy = ureq::Proxy::new(&format!("socks5://{address}")).unwrap();
    // The server works, so only the closed proxy can make the request fail.
    let (url, request) = serve(reply("200 OK", "", ""), Duration::ZERO);
    let error = Client::with(TIMEOUT, Some(proxy)).get(&url, &[]).unwrap_err();
    assert_eq!(error, HttpError::NoConnection);
    assert!(request.try_recv().is_err());
    no_token(error);
}
