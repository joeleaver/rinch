//! Connections kept for the next request, and those through a proxy.

use std::io::Write;
use std::net::{Shutdown, TcpStream};
use std::sync::{Mutex, mpsc};

use super::defaults::{FAR, LONG, SILENCE, not_connected};
use super::*;
use crate::native::test_net::set_patience;
use crate::native::test_tls;

/// A connection that the server did something to after the first request was
/// done with it: `then` is that. The next request must not be sent on it.
#[track_caller]
fn is_not_used_again(then: fn(&mut TcpStream)) {
    let (go, wait) = mpsc::channel::<()>();
    let (done, is_done) = mpsc::channel::<()>();
    let wait = Mutex::new(wait);
    let server = Server::serving(move |head, s| {
        if head.starts_with("GET /first ") {
            let _ = s.write_all(&ok("first"));
            wait.lock().unwrap().recv().unwrap();
            then(s);
            done.send(()).unwrap();
        } else {
            let _ = s.write_all(&ok("second"));
        }
    });
    let get = |path| body(Request::get(server.url(path)));
    assert_eq!(get("/first"), Ok("first".into()));
    go.send(()).unwrap();
    is_done.recv_timeout(LONG).unwrap();
    assert_eq!(get("/second"), Ok("second".into()));
    assert_eq!(server.connections(), 2);
    assert_eq!(get("/third"), Ok("second".into()));
    assert_eq!(server.connections(), 2, "positive control: a good one is");
}

#[test]
fn a_connection_the_server_closed_is_not_used_again() {
    is_not_used_again(|s| s.shutdown(Shutdown::Both).unwrap());
}

/// They would be taken for the answer.
#[test]
fn a_connection_with_bytes_nobody_asked_for_is_not_used_again() {
    is_not_used_again(|s| s.write_all(&ok("unasked")).unwrap());
}

/// The connection of a finished stream is no longer the stream's while it waits
/// for the next request.
#[test]
fn a_finished_stream_does_not_close_the_connection_it_left() {
    let server = Server::answering(|_| ok("whole"));
    let mut first = block_on(fetch_stream(Request::get(server.url("/")))).unwrap();
    while block_on(first.chunk()).unwrap().is_some() {}
    drop(first);
    assert_eq!(body(Request::get(server.url("/"))), Ok("whole".into()));
    assert_eq!(server.connections(), 1);
}

/// Where the proxy of the test below gets no answer for the client.
const UNANSWERED: &str = "93.184.21.5";

/// The half of the test below that runs in a child, which has the proxy, and
/// the server, whose certificate is trusted only in the process that made it.
#[test]
fn https_through_a_proxy_in_the_child() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let server = Server::raw(|s| {
        let mut s = test_tls::accept(s);
        while server::read_head(&mut s).is_some() {
            let _ = s.write_all(&ok("over TLS"));
        }
    });
    let get = |host: &str| body(Request::get(format!("https://{host}/")));
    assert_eq!(get(&server.address.to_string()), Ok("over TLS".into()));
    assert_eq!(server.connections(), 1);

    // Reaching the server is a part of connecting, whatever the proxy has been
    // sent by then.
    set_patience(UNANSWERED, FAR);
    let began = Instant::now();
    let e = get(UNANSWERED).unwrap_err();
    assert!(not_connected(&e), "{e:?}");
    let took = began.elapsed();
    assert!(took >= SILENCE && took < LONG, "{took:?}");
    println!("the child is done");
}

#[test]
fn https_through_a_proxy() {
    let proxy = Server::serving(|head, s| {
        let to = head.strip_prefix("CONNECT ").unwrap();
        let to = to.split(' ').next().unwrap();
        if to == format!("{UNANSWERED}:443") {
            std::thread::sleep(LONG * 2);
        }
        let server = TcpStream::connect(to).unwrap();
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\n\r\n");
        test_tls::tunnel(s, &server);
    });
    child_running(
        "native::tests::connections::https_through_a_proxy_in_the_child",
        "",
        &proxy.url(""),
    );
    assert_eq!(proxy.connections(), 2);
}
