//! The limits of a request (issue #3937), natively: redirects refused, a time
//! limit, a size limit. Which addresses are public, and what needs a name or an
//! address that is not this machine's, is tested in `src/address/tests.rs` and
//! `src/native/tests.rs`; the browser's half is `rinch-web`'s
//! `document::http_limits_3937`.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use rinch_core::spawn_local;
use rinch_http::{
    HttpError, Redirects, Request, Response, fetch, fetch_async, fetch_blocking, fetch_stream,
};

use crate::support::block_on::block_on;
use crate::support::main_thread::{init, pumped};
use crate::support::server::{Server, answer, redirect_to};

/// Send `request` in every way there is; all must come to the same.
#[track_caller]
pub(super) fn every_way(request: Request) -> Result<Response, HttpError> {
    init();
    let blocking = fetch_blocking(request.clone());
    let (tx, rx) = mpsc::channel();
    let whole = fetch_async(request.clone());
    spawn_local(async move { tx.send(whole.await).unwrap() });
    let whole = pumped(&rx);
    let streamed = block_on(async { fetch_stream(request.clone()).await?.into_response().await });
    let (tx, rx) = mpsc::channel();
    fetch(request, move |r| tx.send(r).unwrap());
    let called_back = pumped(&rx);
    let said = format!("{blocking:?}");
    assert_eq!(format!("{whole:?}"), said);
    assert_eq!(format!("{streamed:?}"), said);
    assert_eq!(format!("{called_back:?}"), said);
    blocking
}

/// An error as text: `HttpError` cannot be compared.
fn name(e: HttpError) -> String {
    format!("{e:?}")
}

#[track_caller]
fn fails(request: Request, with: HttpError) {
    assert_eq!(every_way(request).err().map(name), Some(name(with)));
}

/// The pieces of a stream, joined, and how it ended.
fn stream(request: Request) -> (Vec<u8>, Option<String>) {
    block_on(async {
        let mut answer = fetch_stream(request).await.unwrap();
        let mut got = Vec::new();
        loop {
            match answer.chunk().await {
                Ok(Some(piece)) => got.extend(piece),
                Ok(None) => return (got, None),
                Err(e) => {
                    let again = answer.chunk().await.unwrap_err();
                    assert_eq!(name(again), name(e.clone()), "it is final");
                    return (got, Some(name(e)));
                }
            }
        }
    })
}

// --- redirects --------------------------------------------------------------

#[test]
fn a_refused_redirect_sends_nothing_to_the_second_address() {
    let second = Server::answering(|_| answer("200 OK", b"second"));
    let to = second.url("/");
    let first = Server::answering(move |head| {
        let code = head.split(['/', ' ']).nth(2).unwrap();
        answer(&format!("{code} Moved\r\nLocation: {to}"), b"")
    });
    for code in [300, 301, 302, 303, 305, 307, 308] {
        let request = Request::get(first.url(&format!("/{code}")));
        fails(request.redirects(Redirects::Refuse), HttpError::Redirected);
    }
    let post = Request::post(first.url("/307")).body_str("x");
    fails(post.redirects(Redirects::Refuse), HttpError::Redirected);
    assert_eq!(second.connections(), 0);

    let followed = fetch_blocking(Request::get(first.url("/302"))).unwrap();
    assert_eq!(followed.text(), "second", "positive control");
    assert_eq!(second.connections(), 1);
}

#[test]
fn an_answer_that_leads_nowhere_is_not_a_redirect() {
    let server = Server::answering(|head| {
        if head.starts_with("GET /304 ") {
            b"HTTP/1.1 304 Not Modified\r\nLocation: /x\r\n\r\n".to_vec()
        } else {
            answer("302 Found", b"no location")
        }
    });
    let get = |path| Request::get(server.url(path)).redirects(Redirects::Refuse);
    assert_eq!(every_way(get("/304")).unwrap().status, 304);
    let nowhere = every_way(get("/302")).unwrap();
    assert_eq!(
        (nowhere.status, nowhere.text().as_str()),
        (302, "no location")
    );
}

/// By curl's rules, whatever the limits.
#[test]
fn redirects_are_followed_alike_with_and_without_limits() {
    let server = Server::answering(|head| {
        let line = head.lines().next().unwrap();
        let (method, rest) = line.split_once(' ').unwrap();
        let path = rest.split(' ').next().unwrap();
        let Some(code) = path.strip_prefix("/to/") else {
            // What the second address is sent.
            let mut lines: Vec<_> = head
                .lines()
                .map(str::to_ascii_lowercase)
                .filter(|l| l.starts_with(['g', 'p', 'd', 'x']) || l.starts_with("auth"))
                .collect();
            lines.sort();
            return answer("200 OK", lines.join("\n").as_bytes());
        };
        match code {
            "loop" => redirect_to("/to/loop"),
            "nowhere" => answer("302 Found", b""),
            _ => answer(
                &format!("{code} Moved\r\nLocation: ../end?{method}#part"),
                b"moved",
            ),
        }
    });
    let methods = [
        Request::get as fn(String) -> Request,
        Request::post,
        Request::put,
        Request::patch,
        Request::delete,
        |url| Request::delete(url).body_str("body"),
    ];
    for path in ["301", "302", "303", "307", "308", "loop", "nowhere"] {
        for new in methods {
            let mut request = new(server.url(&format!("/to/{path}")))
                .header("Authorization", "secret")
                .header("X-Kept", "yes");
            if matches!(request.method.as_str(), "POST" | "PUT" | "PATCH") {
                request = request.body_str("body");
            }
            let said = |r: Request| match fetch_blocking(r) {
                Ok(r) => Ok((r.status, r.text())),
                // The wording of the errors is not a promise.
                Err(HttpError::Network(_)) => Err("network"),
                Err(e) => panic!("{e}"),
            };
            let method = request.method.as_str();
            let keeps_the_method = matches!(path, "307" | "308");
            let follows = path.starts_with('3') && (method == "GET" || !keeps_the_method);
            let expected = if follows {
                {
                    let method = method.to_ascii_lowercase();
                    Ok((200, format!("get /end?{method} http/1.1\nx-kept: yes")))
                }
            } else {
                Err("network")
            };
            for request in [
                request.clone(),
                request.clone().max_response_bytes(1000),
                request.clone().timeout(Duration::from_secs(20)),
            ] {
                assert_eq!(said(request), expected, "{method} {path}");
            }
        }
    }
}

/// What a header says of the body goes with the body, and a `Host` for one
/// server does not reach another.
#[test]
fn a_redirect_leaves_the_headers_behind_that_no_longer_hold() {
    let answered = |head: &str| {
        let head = head.to_ascii_lowercase();
        let of = |name: &str| head.contains(&format!("\r\n{name}: "));
        let host = head.contains("\r\nhost: first.example\r\n");
        format!("{} {} {host}", of("content-type"), of("x-kept"))
    };
    let other = Server::answering(move |head| answer("200 OK", answered(head).as_bytes()));
    let there = other.url("/");
    let server = Server::answering(move |head| match head.split(' ').nth(1).unwrap() {
        "/here" => redirect_to("/end"),
        "/there" => redirect_to(&there),
        _ => answer("200 OK", answered(head).as_bytes()),
    });
    for (path, new, expected) in [
        (
            "/here",
            Request::get as fn(String) -> Request,
            "true true true",
        ),
        ("/here", Request::post, "false true true"),
        ("/there", Request::get, "true true false"),
        ("/there", Request::post, "false true false"),
    ] {
        let request = new(server.url(path))
            .header("Content-Type", "text/plain")
            .header("X-Kept", "yes")
            .header("Host", "first.example");
        for request in [request.clone(), request.max_response_bytes(1000)] {
            assert_eq!(every_way(request).unwrap().text(), expected, "{path}");
        }
    }
}

/// A server names an address nobody can read (#3941). `ureq` would panic on it,
/// on the thread that sends the request, and `fetch` never answer.
#[test]
fn a_redirect_to_an_address_that_cannot_be_read_is_an_error() {
    let server = Server::answering(|_| redirect_to("http://1.2.3.256/"));
    let get = Request::get(server.url("/"));
    for request in [get.clone(), get.max_response_bytes(1000)] {
        let e = every_way(request).unwrap_err();
        assert!(matches!(e, HttpError::Network(_)), "{e:?}");
    }
}

/// The body of a redirect is read to its end, unless it is a long one.
#[test]
fn a_followed_redirect_keeps_its_connection() {
    let server = Server::answering(|head| match head.split(' ').nth(1).unwrap() {
        "/short" => answer("302 Found\r\nLocation: /end", b"moved"),
        "/long" => answer("302 Found\r\nLocation: /end", &vec![b'x'; 1 << 20]),
        _ => answer("200 OK", b"end"),
    });
    let get = |path| {
        fetch_blocking(Request::get(server.url(path)))
            .unwrap()
            .text()
    };
    assert_eq!((get("/short").as_str(), server.connections()), ("end", 1));
    assert_eq!((get("/long").as_str(), server.connections()), ("end", 2));
}

/// Neither the body is sent on nor its length, for which the server would wait.
#[test]
fn a_post_with_a_body_is_followed_without_it() {
    let server = Server::answering(|head| {
        if head.starts_with("POST /form ") {
            redirect_to("/done")
        } else {
            // Not the whole head: another test's cookie may come and go in it.
            let head = head.to_ascii_lowercase();
            let line = head.lines().next().unwrap();
            let length = head.contains("content-length");
            answer("200 OK", format!("{line}, length: {length}").as_bytes())
        }
    });
    let post = Request::post(server.url("/form")).body_str("body");
    for request in [post.clone(), post.max_response_bytes(1000)] {
        let second = every_way(request).unwrap().text();
        assert_eq!(second, "get /done http/1.1, length: false");
    }
}

/// The jar is the agent's, whatever the limits: a cookie set on the way of one
/// request is sent by the next.
#[test]
fn a_request_with_limits_shares_the_cookies() {
    let server = Server::answering(|head| {
        if head.starts_with("GET /set ") {
            return answer("302 Found\r\nLocation: /read\r\nSet-Cookie: k3937=v", b"");
        }
        let has = head.contains("k3937=v");
        answer("200 OK", if has { b"has it" } else { b"has it not" })
    });
    let timed = |path| Request::get(server.url(path)).timeout(Duration::from_secs(20));
    let text = |r| fetch_blocking(r).unwrap().text();
    assert_eq!(text(timed("/read")), "has it not");
    assert_eq!(text(timed("/set")), "has it", "on the redirect itself");
    assert_eq!(text(Request::get(server.url("/read"))), "has it");
    let omit = timed("/read").credentials(rinch_http::Credentials::Omit);
    assert_eq!(text(omit), "has it not");
}

// --- size -------------------------------------------------------------------

fn gzip(data: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

/// One body of `size` bytes, sent in each way a body can be.
fn sized(size: usize) -> Server {
    Server::serving(move |head, s| {
        let body = vec![b'x'; size];
        let path = head.split(' ').nth(1).unwrap();
        let all = match path {
            "/length" => answer("200 OK", &body),
            "/gzip" => answer("200 OK\r\nContent-Encoding: gzip", &gzip(&body)),
            "/chunked" => {
                let mut all = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
                for piece in body.chunks(7) {
                    write!(all, "{:x}\r\n", piece.len()).unwrap();
                    all.extend_from_slice(piece);
                    all.extend_from_slice(b"\r\n");
                }
                all.extend_from_slice(b"0\r\n\r\n");
                all
            }
            // Until the connection closes, with no length at all.
            _ => {
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
                let _ = s.write_all(&body);
                let _ = s.shutdown(std::net::Shutdown::Both);
                return;
            }
        };
        let _ = s.write_all(&all);
    })
}

#[test]
fn a_body_may_have_exactly_the_bytes_allowed() {
    let server = sized(100);
    for path in ["/length", "/gzip", "/chunked", "/close"] {
        let get = |limit| Request::get(server.url(path)).max_response_bytes(limit);
        assert_eq!(every_way(get(100)).unwrap().body, [b'x'; 100], "{path}");
        fails(get(99), HttpError::TooLarge);
        fails(get(0), HttpError::TooLarge);
        assert_eq!(stream(get(100)), (vec![b'x'; 100], None), "{path}");
        let cut = (vec![b'x'; 99], Some(name(HttpError::TooLarge)));
        assert_eq!(stream(get(99)), cut, "{path}: the bytes allowed come first");
    }
    let empty = sized(0);
    let nothing = every_way(Request::get(empty.url("/length")).max_response_bytes(0));
    assert_eq!(nothing.unwrap().body, b"");
}

/// 50 KB on the wire, 50 MB in memory if it were unpacked.
#[test]
fn a_small_answer_that_unpacks_to_a_large_one_is_too_large() {
    let packed = gzip(&vec![0; 50_000_000]);
    assert!(packed.len() < 64 * 1024, "{}", packed.len());
    let server = Server::answering(move |_| answer("200 OK\r\nContent-Encoding: gzip", &packed));
    let request = Request::get(server.url("/")).max_response_bytes(64 * 1024);
    fails(request.clone(), HttpError::TooLarge);
    let (got, end) = stream(request);
    assert_eq!(
        (got.len(), end),
        (64 * 1024, Some(name(HttpError::TooLarge)))
    );
}

/// A body that never ends stops the server's writing: it is not read on.
#[test]
fn an_endless_body_is_cut_off() {
    let (tx, rx) = mpsc::channel();
    let server = Server::serving(move |_, s| {
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
        while s.write_all(&[0; 4096]).is_ok() {}
        let _ = tx.send(());
    });
    let request = Request::get(server.url("/")).max_response_bytes(10_000);
    assert_eq!(
        fetch_blocking(request).err().map(name),
        Some(name(HttpError::TooLarge))
    );
    rx.recv_timeout(Duration::from_secs(20))
        .expect("the connection is closed");
}

/// None of the other limits brings one on the size (#3885).
#[test]
fn a_body_of_any_size_arrives_whole() {
    const SIZE: usize = 11 << 20;
    let server = sized(SIZE);
    let get = Request::get(server.url("/length"));
    for request in [
        get.clone(),
        get.clone().redirects(Redirects::Refuse),
        get.clone().timeout(Duration::from_secs(60)),
        get.max_response_bytes(SIZE as u64),
    ] {
        init();
        let (tx, rx) = mpsc::channel();
        fetch(request.clone(), move |r| tx.send(r).unwrap());
        let called_back = pumped(&rx).unwrap().body;
        let blocking = fetch_blocking(request.clone()).unwrap().body;
        let streamed = stream(request);
        for body in [called_back, blocking, streamed.0] {
            assert!(body.len() == SIZE && body.iter().all(|b| *b == b'x'));
        }
        assert_eq!(streamed.1, None);
    }
}

// --- time -------------------------------------------------------------------

const LIMIT: Duration = Duration::from_millis(300);
/// For a stream whose head must arrive before the time is up, also on a busy
/// machine.
const ROOMY: Duration = Duration::from_secs(3);
/// Far more than `LIMIT`, and far less than a drip would last.
const SOON: Duration = Duration::from_secs(8);

/// Send `bytes` one at a time. Each would restart a limit on a single read.
fn drip(s: &mut TcpStream, bytes: impl Iterator<Item = u8>) {
    for byte in bytes {
        if s.write_all(&[byte]).is_err() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[track_caller]
fn times_out(request: Request) {
    let began = Instant::now();
    fails(request.timeout(LIMIT), HttpError::TimedOut);
    let each = began.elapsed() / 4;
    assert!(each >= LIMIT && each < SOON, "{each:?}");
}

#[test]
fn a_dripping_answer_runs_out_of_time() {
    let server = Server::serving(|head, s| {
        if head.starts_with("GET /head ") {
            drip(
                s,
                b"HTTP/1.1 200 OK\r\nX: "
                    .iter()
                    .copied()
                    .chain([b'x'; 1000]),
            );
        } else {
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\n");
            drip(s, [b'x'; 1000].into_iter());
        }
    });
    times_out(Request::get(server.url("/head")));
    times_out(Request::get(server.url("/body")));

    let (got, end) = stream(Request::get(server.url("/body")).timeout(ROOMY));
    assert_eq!(end, Some(name(HttpError::TimedOut)));
    assert!(!got.is_empty() && got.len() < 1000, "{}", got.len());
}

#[test]
fn a_silent_server_runs_out_of_time() {
    let server = Server::serving(|_, _| std::thread::sleep(SOON));
    times_out(Request::get(server.url("/")));
}

/// A redirect does not begin the time anew.
#[test]
fn redirects_share_one_time_limit() {
    let server = Server::answering(|_| {
        std::thread::sleep(Duration::from_millis(100));
        redirect_to("/again")
    });
    times_out(Request::get(server.url("/")));
}

/// A TLS handshake that comes a byte at a time.
#[test]
fn a_dripping_handshake_runs_out_of_time() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("https://{}/", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            std::thread::spawn(move || {
                // A handshake record of 16 KB: never whole.
                let record = [0x16, 3, 3, 0x40, 0, 2, 0, 0x3f, 0xfc, 3, 3];
                drip(&mut stream, record.into_iter().chain([0; 1000]));
            });
        }
    });
    times_out(Request::get(url));
}

/// A server that does not read what it is sent.
#[test]
fn sending_runs_out_of_time() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    // Accepted by the system, and never by this test.
    let request = Request::post(url).body(vec![0; 16 * 1024 * 1024]);
    times_out(request);
    drop(listener);
}

#[test]
fn no_time_at_all_sends_nothing() {
    let server = Server::answering(|_| answer("200 OK", b""));
    let get = || Request::get(server.url("/"));
    fails(get().timeout(Duration::ZERO), HttpError::TimedOut);
    assert_eq!(server.connections(), 0);
    let answer = every_way(get().timeout(Duration::MAX));
    assert!(answer.unwrap().ok(), "nor is the longest too long");
}

/// The time between two chunks is the app's, and counts: the connection does
/// not wait for it.
#[test]
fn a_stream_nobody_reads_runs_out_of_time() {
    let (tx, rx) = mpsc::channel();
    let server = Server::serving(move |_, s| {
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
        while s.write_all(&[0; 65536]).is_ok() {}
        let _ = tx.send(());
    });
    block_on(async {
        let request = Request::get(server.url("/")).timeout(ROOMY);
        let mut answer = fetch_stream(request).await.unwrap();
        rx.recv_timeout(SOON).expect("the connection is closed");
        // What was read ahead is still there, then the error.
        assert!(answer.chunk().await.unwrap().is_some());
        let end = loop {
            match answer.chunk().await {
                Ok(piece) => assert!(piece.is_some(), "it has no end"),
                Err(e) => break e,
            }
        };
        assert_eq!(name(end), name(HttpError::TimedOut));
    });
}

/// Neither a long limit nor none keeps the thread and the connection of a
/// request that nobody waits for any more, whatever the request is waiting for.
#[test]
fn dropping_a_stream_closes_a_silent_connection() {
    closes_a_silent_connection(Request::get);
    closes_a_silent_connection(|url| Request::get(url).timeout(Duration::MAX));
}

fn closes_a_silent_connection(long: fn(String) -> Request) {
    let (tx, closed) = mpsc::channel();
    let server = Server::serving(move |head, s| {
        if head.starts_with("GET /body ") {
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\n");
        } else {
            tx.send("asked").unwrap();
        }
        tx.send(end_of(s)).unwrap();
    });
    let next = || closed.recv_timeout(SOON).expect("nothing happened");
    let answer = block_on(fetch_stream(long(server.url("/body")))).unwrap();
    drop(answer);
    assert_eq!(next(), "closed", "waiting for the body");

    drop_after(fetch_stream(long(server.url("/head"))), || {
        assert_eq!(next(), "asked");
    });
    assert_eq!(next(), "closed", "waiting for the head");

    // A handshake that is never answered.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("https://{}/", listener.local_addr().unwrap());
    let mut accepted = None;
    drop_after(fetch_stream(long(url)), || {
        accepted = Some(listener.accept().unwrap().0);
    });
    assert_eq!(end_of(&mut accepted.unwrap()), "closed", "during TLS");
}

/// A server that takes the head of a large body and reads no further: the
/// request is held up sending, with more to send than any buffer on the way.
#[test]
fn dropping_a_stream_ends_its_sending() {
    ends_its_sending(|request| request);
    ends_its_sending(|request| request.timeout(Duration::MAX));
}

fn ends_its_sending(long: fn(Request) -> Request) {
    const SIZE: usize = 64 << 20;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let request = long(Request::post(url).body(vec![0; SIZE]));
    let mut accepted = None;
    drop_after(fetch_stream(request), || {
        let mut s = listener.accept().unwrap().0;
        s.read_exact(&mut [0; 1024]).unwrap();
        accepted = Some(s);
    });
    // Reading on makes room, and a request still there would send the rest.
    let mut s = accepted.unwrap();
    s.set_read_timeout(Some(SOON)).unwrap();
    let (mut got, mut buffer) = (1024, vec![0; 1 << 20]);
    let end = loop {
        match s.read(&mut buffer) {
            Ok(0) => break Ok(()),
            Ok(n) => got += n,
            Err(e) => break Err(e.kind()),
        }
    };
    let closed = matches!(end, Ok(()) | Err(std::io::ErrorKind::ConnectionReset));
    assert!(closed && got < SIZE, "{end:?} after {got} bytes");
}

/// Begin `request`, and drop it once `then` returns.
fn drop_after(request: impl Future, then: impl FnOnce()) {
    let mut request = std::pin::pin!(request);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    assert!(request.as_mut().poll(&mut cx).is_pending());
    then();
}

/// Read what comes until the client closes the connection.
fn end_of(s: &mut TcpStream) -> &'static str {
    s.set_read_timeout(Some(SOON)).unwrap();
    let began = Instant::now();
    loop {
        match s.read(&mut [0; 1024]) {
            Ok(0) => return "closed",
            Ok(_) if began.elapsed() < SOON => {}
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => return "closed",
            _ => return "open",
        }
    }
}
