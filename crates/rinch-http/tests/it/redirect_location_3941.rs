//! Where a `Location` leads natively, and the connection a redirect leaves (issue
//! #3941). What becomes of the request on the way is in `limits_3937.rs`.

use std::io::Write;
use std::net::{Shutdown, TcpStream};
use std::time::{Duration, Instant};

use rinch_http::{HttpError, Request, fetch_blocking};

use crate::limits_3937::every_way;
use crate::support::server::{Server, answer};

/// A server whose `/` redirects to `location`, byte by byte what it is, and that
/// answers any other address with the address.
fn leading_to(location: &[u8]) -> Server {
    let mut head = b"302 Found\r\nLocation: ".to_vec();
    head.extend_from_slice(location);
    Server::answering(move |asked| match asked.split(' ').nth(1).unwrap() {
        "/" => [b"HTTP/1.1 ", &head[..], b"\r\nContent-Length: 0\r\n\r\n"].concat(),
        path => answer("200 OK", path.as_bytes()),
    })
}

/// With a limit and without.
fn both(get: Request) -> [Request; 2] {
    [get.clone(), get.max_response_bytes(1000)]
}

/// Some servers do not encode it. The expected addresses are what Chrome 159
/// asks for, also where the bytes are not UTF-8.
#[test]
fn a_location_with_raw_bytes_is_followed() {
    for (location, expected) in [
        ("/caf\u{e9}/\u{65e5}".as_bytes(), "/caf%C3%A9/%E6%97%A5"),
        ("/x?q=\u{e9}".as_bytes(), "/x?q=%C3%A9"),
        ("/a%20b/\u{e9}#\u{e9}".as_bytes(), "/a%20b/%C3%A9"),
        (b"/caf\xe9?q=\xe9", "/caf%E9?q=%E9"),
    ] {
        let server = leading_to(location);
        for request in both(Request::get(server.url("/"))) {
            assert_eq!(every_way(request).unwrap().text(), expected);
        }
    }
}

/// A host is not percent-encoded but mapped: here from full-width digits.
#[test]
fn a_raw_host_is_followed_too() {
    let end = Server::answering(|_| answer("200 OK", b"the end"));
    let port = end.address.port();
    let wide = "\u{ff11}\u{ff12}\u{ff17}.0.0.\u{ff11}";
    let server = leading_to(format!("http://{wide}:{port}/").as_bytes());
    for request in both(Request::get(server.url("/"))) {
        assert_eq!(every_way(request).unwrap().text(), "the end");
    }
}

/// `ureq` would panic on the first (#3941), on the thread that sends the
/// request, and `fetch` never answer. The request was fine, so none is an
/// `InvalidRequest`.
#[test]
fn a_redirect_to_an_address_of_no_use_is_a_network_error() {
    for location in [
        &b"http://1.2.3.256/"[..],
        b"http://caf\xe9.example/",
        b"http://",
        b"mailto:a",
        b"data:,hi",
        b"file:///x",
        b"ftp://127.0.0.1/",
    ] {
        let server = leading_to(location);
        for request in both(Request::get(server.url("/"))) {
            let e = every_way(request).unwrap_err();
            assert!(
                matches!(&e, HttpError::Network(why) if why.contains("a bad address")),
                "{e:?}"
            );
        }
    }
}

/// An empty `Location`, or only a fragment, is the same address again.
#[test]
fn a_redirect_to_the_same_address_is_followed_as_far_as_any() {
    for location in ["", "#part"] {
        let server = leading_to(location.as_bytes());
        for request in both(Request::get(server.url("/"))) {
            let e = every_way(request).unwrap_err();
            let HttpError::Network(why) = &e else {
                panic!("{e:?}");
            };
            assert!(why.contains("too many redirects"), "{why}");
            assert!(why.ends_with(&server.url("/")), "it says where: {why}");
        }
        // It may answer otherwise the second time.
        let asked = std::sync::atomic::AtomicBool::new(false);
        let head = format!("302 Found\r\nLocation: {location}");
        let server = Server::answering(move |_| {
            match asked.swap(true, std::sync::atomic::Ordering::Relaxed) {
                false => answer(&head, b""),
                true => answer("200 OK", b"now"),
            }
        });
        let got = fetch_blocking(Request::get(server.url("/"))).unwrap();
        assert_eq!(got.text(), "now", "{location:?}");
    }
}

fn chunk(size: usize) -> String {
    format!("{size:x}\r\n{}\r\n", "x".repeat(size))
}

/// Send a redirect to `/end` whose body begins with `body`.
fn chunked(s: &mut TcpStream, body: &str) {
    let head = "302 Found\r\nLocation: /end\r\nTransfer-Encoding: chunked";
    let _ = s.write_all(format!("HTTP/1.1 {head}\r\n\r\n{body}").as_bytes());
}

/// The body of a redirect is read to its end, unless it is a long one or takes
/// its time.
#[test]
fn a_followed_redirect_keeps_its_connection() {
    // Far longer than such a body is waited for.
    const LONG: Duration = Duration::from_secs(20);
    let server = Server::serving(|head, s| {
        const MOVED: &str = "302 Found\r\nLocation: /end";
        let whole = |size| format!("{}0\r\n\r\n", chunk(size));
        match head.split(' ').nth(1).unwrap() {
            "/short" => drop(s.write_all(&answer(MOVED, b"moved"))),
            "/long" => drop(s.write_all(&answer(MOVED, &[b'x'; 1 << 20]))),
            "/chunked" => chunked(s, &whole(5)),
            "/chunked-16k" => chunked(s, &whole(16 * 1024)),
            "/chunked-long" => chunked(s, &whole(1 << 16)),
            "/stalls" => {
                chunked(s, &chunk(5));
                std::thread::sleep(LONG);
                let _ = s.shutdown(Shutdown::Both);
            }
            // A little at a time, without end.
            "/drips" => {
                chunked(s, "");
                let began = Instant::now();
                while began.elapsed() < LONG && s.write_all(chunk(1).as_bytes()).is_ok() {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
            _ => drop(s.write_all(&answer("200 OK", b"end"))),
        }
    });
    let mut connections = 1;
    for (path, is_kept) in [
        ("/short", true),
        ("/chunked", true),
        ("/chunked-16k", true),
        ("/long", false),
        ("/chunked-long", false),
        ("/stalls", false),
        ("/drips", false),
    ] {
        let began = Instant::now();
        let got = fetch_blocking(Request::get(server.url(path))).unwrap();
        assert_eq!(got.text(), "end", "{path}");
        assert!(began.elapsed() < LONG / 2, "{path}: {:?}", began.elapsed());
        connections += usize::from(!is_kept);
        assert_eq!(server.connections(), connections, "{path}");
    }
}
