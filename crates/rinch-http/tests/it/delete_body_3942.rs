//! A `DELETE` with a body (issue #3942), natively: the body is sent, as a
//! browser does, and a `DELETE` without one is as it always was on the wire.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::time::Duration;

use rinch_http::{HttpError, Request};

use super::limits_3937::every_way;
use crate::support::server::{answer, redirect_to};

/// A server that reports each request whole, its head in lower case, and
/// answers it with what `answer` makes of its path. One connection each.
fn server(answer: fn(&str) -> Vec<u8>) -> (String, mpsc::Receiver<(String, Vec<u8>)>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let (head, body) = read_request(&mut stream);
            let reply = answer(head.split(' ').nth(1).unwrap_or_default());
            if tx.send((head, body)).is_err() {
                return;
            }
            let _ = stream.write_all(&reply);
        }
    });
    (url, rx)
}

/// One request, with what its head announces of a body and anything that comes
/// right after.
fn read_request(stream: &mut TcpStream) -> (String, Vec<u8>) {
    let mut head = Vec::new();
    let mut byte = [0];
    while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).is_ok_and(|n| n == 1) {
        head.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&head).to_ascii_lowercase();
    let length = head
        .lines()
        .find_map(|l| l.strip_prefix("content-length: ")?.parse().ok())
        .unwrap_or(0);
    let mut body = vec![0; length];
    stream.read_exact(&mut body).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_millis(10)))
        .unwrap();
    let mut more = [0; 1024];
    let extra = stream.read(&mut more).unwrap_or(0);
    body.extend_from_slice(&more[..extra]);
    (head, body)
}

/// `request` as it is, and with a limit, which takes another path.
fn with_and_without_limits(request: Request) -> [Request; 2] {
    [request.clone(), request.max_response_bytes(1000)]
}

/// The header lines that say something of a body's length.
fn lengths(head: &str) -> Vec<&str> {
    head.lines()
        .filter(|l| l.starts_with("content-length") || l.starts_with("transfer-encoding"))
        .collect()
}

#[test]
fn a_delete_sends_its_body_if_it_has_one() {
    let (url, seen) = server(|_| answer("200 OK\r\nConnection: close", b"done"));
    let delete = Request::delete(url);
    let json = r#"{"id":7}"#;
    for (request, length, sent) in [
        (delete.clone(), None, ""),
        (delete.clone().body_str(""), Some("content-length: 0"), ""),
        (delete.body_str(json), Some("content-length: 8"), json),
    ] {
        for request in with_and_without_limits(request) {
            assert_eq!(every_way(request).unwrap().text(), "done");
            let requests: Vec<_> = seen.try_iter().collect();
            assert_eq!(requests.len(), 4, "one for each way");
            for (head, body) in requests {
                assert!(head.starts_with("delete / "), "{head}");
                assert_eq!(lengths(&head), Vec::from_iter(length), "{head}");
                assert_eq!(body, sent.as_bytes());
            }
        }
    }
}

/// `ureq`'s rules, which are not a browser's: see `Redirects::Follow`.
#[test]
fn a_redirected_delete_leaves_its_body_behind() {
    let (url, seen) = server(|path| match path.strip_prefix("/to/") {
        Some(code) => {
            let found = String::from_utf8(redirect_to("/end")).unwrap();
            let status = format!("{code} Moved\r\nConnection: close");
            found.replace("302 Found", &status).into_bytes()
        }
        None => answer("200 OK\r\nConnection: close", b"end"),
    });
    for code in [301, 302, 303, 307, 308] {
        let delete = Request::delete(format!("{url}/to/{code}")).body_str("body");
        for request in with_and_without_limits(delete) {
            let result = every_way(request);
            let requests: Vec<_> = seen.try_iter().collect();
            let (first, second): (Vec<_>, Vec<_>) = requests
                .iter()
                .partition(|(head, _)| head.starts_with("delete /to/"));
            assert_eq!(first.len(), 4, "{code}");
            assert!(first.iter().all(|(_, body)| body == b"body"), "{code}");
            if code >= 307 {
                assert!(matches!(result, Err(HttpError::Network(_))), "{code}");
                assert_eq!(second.len(), 0, "{code}");
                continue;
            }
            assert_eq!(result.unwrap().text(), "end", "{code}");
            assert_eq!(second.len(), 4, "{code}");
            for (head, body) in second {
                assert!(head.starts_with("get /end "), "{code}: {head}");
                assert_eq!(lengths(head), Vec::<&str>::new(), "{code}");
                assert!(body.is_empty(), "{code}");
            }
        }
    }
}
