//! `fetch_stream` (issue #3896), natively: a body handed over while it is still
//! coming, one that breaks off, and a request cancelled by a drop. The browser's
//! half is `rinch-web`'s `document::worker_services_3896`.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;

use rinch_http::{HttpError, Request, fetch_stream};

use crate::support::block_on::block_on;

/// A server for one request, whose headers have been read when `serve` starts.
fn server<T: Send + 'static>(
    serve: impl FnOnce(TcpStream) -> T + Send + 'static,
) -> (String, JoinHandle<T>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        let mut got = Vec::new();
        let mut buf = [0; 1024];
        while !got.ends_with(b"\r\n\r\n") {
            let n = stream.read(&mut buf).unwrap();
            assert!(n > 0, "the request ended early");
            got.extend_from_slice(&buf[..n]);
        }
        serve(stream)
    });
    (url, handle)
}

const HEAD: &[u8] = b"HTTP/1.1 201 Created\r\nX-A: b\r\nContent-Length: 6\r\n\r\n";

#[test]
fn a_body_is_read_as_it_arrives() {
    let (go, wait) = mpsc::channel::<()>();
    let (url, _server) = server(move |mut s| {
        s.write_all(HEAD).unwrap();
        for piece in [b"one", b"two"] {
            wait.recv().unwrap();
            s.write_all(piece).unwrap();
        }
    });
    block_on(async {
        // Each step is only possible because the one before did not wait for
        // the rest of the body.
        let mut answer = fetch_stream(Request::get(url)).await.unwrap();
        assert_eq!((answer.status, answer.header("x-a")), (201, Some("b")));
        assert!(answer.ok());
        go.send(()).unwrap();
        assert_eq!(answer.chunk().await.unwrap().unwrap(), b"one");
        go.send(()).unwrap();
        assert_eq!(answer.chunk().await.unwrap().unwrap(), b"two");
        assert_eq!(answer.chunk().await.unwrap(), None);
        assert_eq!(answer.chunk().await.unwrap(), None);
    });
}

/// More than is read ahead, so the reading thread waits for room many times.
#[test]
fn a_large_body_arrives_whole() {
    let body: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
    let sent = body.clone();
    let (url, _server) = server(move |mut s| {
        write!(
            s,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
            sent.len()
        )
        .unwrap();
        s.write_all(&sent).unwrap();
    });
    let answer = block_on(async {
        let answer = fetch_stream(Request::get(url)).await.unwrap();
        answer.into_response().await.unwrap()
    });
    assert!(answer.body == body);
}

#[test]
fn a_body_cut_short_is_an_error_and_stays_one() {
    let (url, _server) = server(|mut s| {
        s.write_all(HEAD).unwrap();
        s.write_all(b"one").unwrap();
    });
    block_on(async {
        let mut answer = fetch_stream(Request::get(url)).await.unwrap();
        assert_eq!(answer.chunk().await.unwrap().unwrap(), b"one");
        for _ in 0..2 {
            let next = answer.chunk().await;
            assert!(matches!(next, Err(HttpError::Body(_))), "{next:?}");
        }
    });
}

#[test]
fn a_request_that_fails_says_so() {
    let refused = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}/", listener.local_addr().unwrap())
    };
    let answer = block_on(fetch_stream(Request::get(refused)));
    assert!(matches!(answer, Err(HttpError::Network(_))), "{answer:?}");
}

/// Dropped with the reading thread stopped at a full queue: it lets the
/// connection go, and the server's writes fail.
#[test]
fn dropping_the_answer_closes_the_connection() {
    let (url, server) = server(|mut s| {
        s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000000000000\r\n\r\n")
            .unwrap();
        s.set_write_timeout(Some(Duration::from_secs(20))).unwrap();
        let block = [0; 64 * 1024];
        loop {
            if let Err(e) = s.write_all(&block) {
                return e.kind();
            }
        }
    });
    block_on(async {
        let mut answer = fetch_stream(Request::get(url)).await.unwrap();
        assert!(answer.chunk().await.unwrap().is_some());
        drop(answer);
    });
    let kind = server.join().unwrap();
    // Linux and macOS say broken pipe or reset, Windows aborted.
    use std::io::ErrorKind::{BrokenPipe, ConnectionAborted, ConnectionReset};
    assert!(
        matches!(kind, BrokenPipe | ConnectionReset | ConnectionAborted),
        "{kind:?}: the connection was still open"
    );
}
