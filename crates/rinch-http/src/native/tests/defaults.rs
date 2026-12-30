//! What a request has that sets no limits: any size, any time in all, and not
//! for ever where nothing happens. The waits are the real ones made short
//! (`test_net::set_patience`).

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;

use super::*;
use crate::native::test_net::{set_patience, silent};
use crate::native::test_tls::{TLS_SERVERS, accept_if};
use crate::native::times::Patience;

/// Long enough for a busy machine between two steps of [`STEP`].
pub(super) const SILENCE: Duration = Duration::from_millis(1500);
const STEP: Duration = Duration::from_millis(150);
const STEPS: usize = 25;
/// Far longer than any wait here, and far shorter than the real ones.
pub(super) const LONG: Duration = Duration::from_secs(20);

const QUIET: Patience = Patience {
    connect: LONG,
    silence: SILENCE,
};
pub(super) const FAR: Patience = Patience {
    connect: SILENCE,
    silence: LONG,
};

type Outcome = Result<Vec<u8>, HttpError>;
type Way = (&'static str, fn(Request) -> Outcome);

const WAYS: [Way; 4] = [
    ("fetch_blocking", |r| fetch_blocking(r).map(|r| r.body)),
    ("fetch", |r| {
        init();
        let (tx, rx) = mpsc::channel();
        fetch(r, move |r| tx.send(r).unwrap());
        pumped(&rx).map(|r| r.body)
    }),
    ("fetch_async", |r| {
        init();
        let (tx, rx) = mpsc::channel();
        let whole = fetch_async(r);
        rinch_core::spawn_local(async move { tx.send(whole.await).unwrap() });
        pumped(&rx).map(|r| r.body)
    }),
    ("fetch_stream", |r| {
        block_on(async { fetch_stream(r).await?.into_response().await }).map(|r| r.body)
    }),
];

/// Send `request` in every way, with none of the limits and with each that says
/// nothing of size or time, all at once: how each ended, and after how long.
fn every_way(request: Request) -> Vec<(String, Outcome, Duration)> {
    let variants = [
        ("plain", request.clone()),
        ("refusing", request.clone().redirects(Redirects::Refuse)),
        ("sized", request.clone().max_response_bytes(u64::MAX)),
        ("public", request.public_addresses_only()),
    ];
    let (tx, rx) = mpsc::channel();
    for (variant, request) in variants {
        for (way, send) in WAYS {
            let (tx, request) = (tx.clone(), request.clone());
            std::thread::spawn(move || {
                let began = Instant::now();
                let outcome = send(request);
                tx.send((format!("{way}, {variant}"), outcome, began.elapsed()))
            });
        }
    }
    let next = |_| rx.recv_timeout(LONG).expect("one never ended");
    (0..WAYS.len() * 4).map(next).collect()
}

/// A server at a public address, so that `public_addresses_only` reaches it.
fn patient(
    address: &str,
    patience: Patience,
    serve: impl Fn(&str, &mut TcpStream) + Send + Sync + 'static,
) -> (Server, Request) {
    let server = Server::serving(serve);
    public_server(at(&format!("{address}:80")), server.address);
    set_patience(address, patience);
    (server, Request::get(format!("http://{address}/")))
}

fn drip(s: &mut TcpStream, bytes: &[u8]) {
    for byte in bytes {
        std::thread::sleep(STEP);
        if s.write_all(&[*byte]).is_err() {
            return;
        }
    }
}

#[test]
fn a_slow_answer_that_keeps_moving_arrives_whole() {
    let (_server, request) = patient("93.184.20.1", QUIET, |_, s| {
        let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {STEPS}\r\n\r\n");
        drip(s, &[b'x'; STEPS]);
    });
    for (way, outcome, took) in every_way(request) {
        assert_eq!(outcome, Ok(vec![b'x'; STEPS]), "{way}");
        assert!(took > SILENCE * 2, "{way}: {took:?}: it was not slow");
    }
}

#[track_caller]
fn given_up(request: Request, is_right: fn(&HttpError) -> bool) {
    for (way, outcome, took) in every_way(request) {
        let e = outcome.expect_err(&way);
        assert!(is_right(&e), "{way}: {e:?}");
        assert!(took >= SILENCE, "{way}: {took:?}");
    }
}

#[test]
fn a_server_that_never_answers_is_given_up() {
    let (_server, request) = patient("93.184.20.2", QUIET, |_, _| std::thread::sleep(LONG * 2));
    given_up(
        request,
        |e| matches!(e, HttpError::Network(why) if why.contains("nothing arrived")),
    );
}

#[test]
fn an_answer_that_stops_halfway_is_given_up() {
    let (_server, request) = patient("93.184.20.3", QUIET, |_, s| {
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nxxx");
        std::thread::sleep(LONG * 2);
    });
    given_up(
        request,
        |e| matches!(e, HttpError::Body(why) if why.contains("nothing arrived")),
    );
}

/// More than any buffer on the way takes in.
const LARGE: usize = 24 << 20;

/// A server for one request, with TLS at one of [`TLS_SERVERS`], that reads
/// `LARGE` bytes in pieces of `piece`, waiting before each.
fn slow_reader(address: &str, piece: usize, wait: Duration) -> Request {
    let tls = TLS_SERVERS.contains(&address);
    let (scheme, port) = if tls { ("https", 443) } else { ("http", 80) };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    public_server(
        at(&format!("{address}:{port}")),
        listener.local_addr().unwrap(),
    );
    set_patience(address, QUIET);
    std::thread::spawn(move || {
        for s in listener.incoming() {
            let mut s = accept_if(tls, s.unwrap());
            std::thread::spawn(move || {
                // The head shows that TLS is through.
                server::read_head_only(&mut s)?;
                let mut piece = vec![0; piece];
                for _ in 0..LARGE / piece.len() {
                    std::thread::sleep(wait);
                    s.read_exact(&mut piece).ok()?;
                }
                s.write_all(&ok("taken")).ok()?;
                std::io::copy(&mut s, &mut std::io::sink()).ok()
            });
        }
    });
    Request::post(format!("{scheme}://{address}/")).body(vec![0; LARGE])
}

/// Also where nothing at all moves for most of the time allowed, again and
/// again.
#[test]
fn a_slow_upload_that_keeps_moving_arrives_whole() {
    for (address, piece, wait) in [
        ("93.184.20.4", 1 << 20, STEP),
        ("93.184.20.11", 6 << 20, SILENCE * 2 / 3),
        ("93.184.21.1", 6 << 20, SILENCE * 2 / 3),
    ] {
        let request = slow_reader(address, piece, wait);
        for request in [request.clone(), request.public_addresses_only()] {
            let began = Instant::now();
            assert_eq!(body(request), Ok("taken".into()), "{address}");
            let took = began.elapsed();
            assert!(took > SILENCE * 2, "{address}: {took:?}: it was not slow");
        }
    }
}

/// How late an upload that stopped may be given up: before the second silence
/// is over. On Windows before the third: it has been seen there to take one
/// more part a second or more after the server stopped reading, which starts
/// the silence anew.
const STALLED: Duration = SILENCE.saturating_mul(if cfg!(windows) { 3 } else { 2 });

/// After one silence, not after one for each part that the system took before.
#[test]
fn an_upload_that_stops_is_given_up() {
    for address in ["93.184.20.5", "93.184.21.2"] {
        let request = slow_reader(address, 1 << 20, LONG * 2);
        for request in [request.clone(), request.public_addresses_only()] {
            let began = Instant::now();
            let e = body(request).unwrap_err();
            let took = began.elapsed();
            assert!(
                // Of a failed write under TLS `ureq` 3.6 keeps only the kind.
                matches!(&e, HttpError::Network(why)
                    if why.contains("could be sent") || why.contains("timed out")),
                "{address}: {e:?}"
            );
            assert!(took >= SILENCE && took < STALLED, "{address}: {took:?}");
        }
    }
}

/// The time the app takes is not the server's silence.
#[test]
fn a_stream_may_be_read_slowly() {
    let (_server, request) = patient("93.184.20.6", QUIET, |_, s| {
        let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {LARGE}\r\n\r\n");
        let _ = s.write_all(&vec![0; LARGE]);
    });
    for request in [request.clone(), request.public_addresses_only()] {
        let got = block_on(async {
            let mut answer = fetch_stream(request).await.unwrap();
            let mut got = answer.chunk().await.unwrap().unwrap().len();
            std::thread::sleep(SILENCE * 2);
            while let Some(piece) = answer.chunk().await.unwrap() {
                got += piece.len();
            }
            got
        });
        assert_eq!(got, LARGE);
    }
}

pub(super) fn not_connected(e: &HttpError) -> bool {
    matches!(e, HttpError::Network(why) if why.contains("not connected"))
}

#[test]
fn a_name_that_is_not_found_in_time_is_given_up() {
    stuck_name("m.test:80");
    set_patience("m.test", FAR);
    given_up(Request::get("http://m.test/"), not_connected);
}

#[test]
fn an_address_that_does_not_answer_is_given_up() {
    let address = at("93.184.20.7:80");
    silent(address);
    set_patience("93.184.20.7", FAR);
    given_up(Request::get("http://93.184.20.7/"), not_connected);
}

/// The first address of a name does not use up the time of the next.
#[test]
fn a_silent_address_leaves_time_for_the_next() {
    let _server = public("93.184.20.8:80", |_| ok("second"));
    let first = at("93.184.20.9:80");
    silent(first);
    name("n.test:80", &[&[first, at("93.184.20.8:80")]]);
    set_patience("n.test", FAR);
    assert_eq!(body(Request::get("http://n.test/")), Ok("second".into()));
    assert_eq!(dialled(first), 1);
}

/// TLS is a part of connecting, whichever version of `ureq` begins it when.
#[test]
fn a_dripping_handshake_is_given_up() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = "93.184.20.10";
    public_server(
        at(&format!("{address}:443")),
        listener.local_addr().unwrap(),
    );
    set_patience(address, FAR);
    std::thread::spawn(move || {
        for s in listener.incoming() {
            let mut s = s.unwrap();
            // A handshake record of 16 KB: never whole.
            let head = [0x16, 3, 3, 0x40, 0, 2, 0, 0x3f, 0xfc, 3, 3];
            std::thread::spawn(move || {
                let _ = s.write_all(&head);
                drip(&mut s, &[0; 1000]);
            });
        }
    });
    given_up(Request::get(format!("https://{address}/")), not_connected);
}

/// A finished stream that is still held, on a connection that serves the next
/// request by now, does not end that one when it goes.
#[test]
fn a_finished_stream_does_not_end_the_next_request() {
    let (asked, heard) = mpsc::channel();
    let (go, wait) = mpsc::channel::<()>();
    let wait = std::sync::Mutex::new(wait);
    let server = Server::serving(move |head, s| {
        if head.starts_with("GET /second ") {
            asked.send(()).unwrap();
            wait.lock().unwrap().recv().unwrap();
        }
        let _ = s.write_all(&ok("whole"));
    });
    let mut first = block_on(fetch_stream(Request::get(server.url("/first")))).unwrap();
    while block_on(first.chunk()).unwrap().is_some() {}
    let url = server.url("/second");
    let second = std::thread::spawn(move || body(Request::get(url)));
    heard.recv_timeout(LONG).unwrap();
    drop(first);
    go.send(()).unwrap();
    assert_eq!(second.join().unwrap(), Ok("whole".into()));
    assert_eq!(server.connections(), 1, "positive control: it was the same");
}

/// The other way round: a request on a connection kept from an earlier one ends
/// when it is dropped.
#[test]
fn dropping_a_stream_closes_a_connection_from_the_pool() {
    let (tx, closed) = mpsc::channel();
    let server = Server::serving(move |head, s| {
        if head.starts_with("GET /silent ") {
            tx.send(false).unwrap();
            s.set_read_timeout(Some(LONG)).unwrap();
            tx.send(matches!(s.read(&mut [0]), Ok(0))).unwrap();
        } else {
            let _ = s.write_all(&ok("first"));
        }
    });
    assert_eq!(body(Request::get(server.url("/"))), Ok("first".into()));
    {
        let request = fetch_stream(Request::get(server.url("/silent")));
        let mut request = std::pin::pin!(request);
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(request.as_mut().poll(&mut cx).is_pending());
        assert_eq!(closed.recv_timeout(LONG), Ok(false), "it was asked");
    }
    assert_eq!(closed.recv_timeout(LONG * 2), Ok(true));
    assert_eq!(server.connections(), 1, "positive control: it was the same");
}
