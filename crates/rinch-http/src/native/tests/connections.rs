//! Connections kept for the next request, and those through a proxy.

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::{Arc, Mutex, mpsc};

use super::defaults::{FAR, LONG, SILENCE, not_connected};
use super::*;
use crate::native::socket::Socket;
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

/// A stream given up while its thread is about to read, with the server waiting
/// for room: the server must hear of it.
#[test]
fn a_stream_given_up_before_a_read_ends_the_servers_wait() {
    let (tx, seen) = mpsc::channel();
    let server = Server::serving(move |_, s| {
        let head = b"HTTP/1.1 200 OK\r\nContent-Length: 1000000000000\r\n\r\n";
        s.write_all(head).unwrap();
        let block = [0; 64 * 1024];
        for wait in [Duration::from_millis(300), LONG] {
            s.set_write_timeout(Some(wait)).unwrap();
            let e = loop {
                if let Err(e) = s.write(&block) {
                    break e.kind();
                }
            };
            tx.send(e).unwrap();
        }
    });
    let interrupt = Interrupt::default();
    let mut answer = open(Request::get(server.url("/")), interrupt.clone()).unwrap();
    let full = seen.recv_timeout(LONG).unwrap();
    assert!(is_wait(full), "{full:?}: the server was to run out of room");

    interrupt.give_up();
    let mut buffer = vec![0; 64 * 1024];
    while answer.body.read(&mut buffer).is_ok_and(|read| read > 0) {}
    drop(answer);
    let end = seen.recv_timeout(LONG).expect("the server still waits");
    assert!(!is_wait(end), "{end:?}: the server was told nothing");
}

/// Whether a write failed for its time limit only.
fn is_wait(kind: std::io::ErrorKind) -> bool {
    use std::io::ErrorKind::{TimedOut, WouldBlock};
    matches!(kind, TimedOut | WouldBlock)
}

/// A server that answers before it has read the request: an app that has seen
/// enough and drops the answer must not cut off what it has sent.
#[test]
fn an_upload_still_on_its_way_arrives_after_the_answer_is_dropped() {
    // More than the server's system takes unread, so a part waits in the client's.
    const SIZE: usize = 300_000;
    let (dropped, is_dropped) = mpsc::channel::<()>();
    let is_dropped = Mutex::new(is_dropped);
    let (tx, arrived) = mpsc::channel();
    let server = Server::raw(move |mut s| {
        s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\n")
            .unwrap();
        // Where the systems hold less, the client gets here only as this reads.
        let _ = is_dropped.lock().unwrap().recv_timeout(SILENCE / 2);
        let mut all = Vec::new();
        let end = s.read_to_end(&mut all).map_err(|e| e.kind());
        let head = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        tx.send((end.map(|_| ()), all.len() - head)).unwrap();
    });
    let interrupt = Interrupt::default();
    let request = Request::post(server.url("/")).body(vec![7; SIZE]);
    let answer = open(request, interrupt.clone()).unwrap();
    interrupt.give_up();
    drop(answer);
    dropped.send(()).unwrap();
    assert_eq!(arrived.recv_timeout(LONG).unwrap(), (Ok(()), SIZE));
}

/// The same with the thread between two reads and the rest of the answer already
/// there: left unread, it would make the close a reset. Windows resets at once.
#[test]
fn an_upload_arrives_with_the_rest_of_the_answer_unread_at_the_drop() {
    if cfg!(windows) {
        return;
    }
    const SIZE: usize = 300_000;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (mut server, _) = listener.accept().unwrap();
    let (dropped, is_dropped) = mpsc::channel::<()>();
    let server = std::thread::spawn(move || {
        server.write_all(b"the rest").unwrap();
        // Where the systems hold less, the client gets here only as this reads.
        let _ = is_dropped.recv_timeout(SILENCE / 2);
        let mut all = Vec::new();
        let end = server.read_to_end(&mut all).map_err(|e| e.kind());
        (end, all.len())
    });
    let interrupt = Interrupt::default();
    let socket = Arc::new(Socket::new(client));
    socket.used_by(&interrupt).unwrap();
    socket.stream().write_all(&vec![7; SIZE]).unwrap();
    // Waits until the rest is there, and takes nothing.
    assert_eq!(socket.stream().peek(&mut [0]).unwrap(), 1);
    interrupt.give_up();
    assert!(socket.read(&mut [0; 64]).is_err(), "it is given up");
    drop(socket);
    let _ = dropped.send(());
    assert_eq!(server.join().unwrap(), (Ok(SIZE), SIZE));
}
