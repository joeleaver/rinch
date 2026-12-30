//! Public addresses only, and what else needs names and addresses that are not
//! this machine's (`test_net.rs`). The limits that a server on this machine
//! shows are in `tests/it/limits_3937.rs`.

use std::net::{SocketAddr, ToSocketAddrs};
use std::process::Command;
use std::time::{Duration, Instant};

use super::test_net::{
    answers_left, dialled, dialled_at_port, name, no_answer_from, public_server, reached_from,
    stuck_name,
};
use super::*;
use crate::{Redirects, fetch_async, fetch_stream};
use block_on::block_on;
use main_thread::{init, pumped};
use server::{Server, answer, redirect_to};

/// Which connection a request goes out on.
mod connections;
/// Requests that set no limits (#3885, #3889).
mod defaults;
/// What does the cryptography.
mod provider;

#[path = "../../tests/it/support/block_on.rs"]
mod block_on;
#[path = "../../tests/it/support/main_thread.rs"]
mod main_thread;
#[path = "../../tests/it/support/server.rs"]
mod server;

const NOT_ALLOWED: Result<String, HttpError> = Err(HttpError::AddressNotAllowed);

fn ok(body: &str) -> Vec<u8> {
    answer("200 OK", body.as_bytes())
}

fn at(address: &str) -> SocketAddr {
    address.parse().unwrap()
}

/// The body of the answer to `request`.
fn body(request: Request) -> Result<String, HttpError> {
    fetch_blocking(request).map(|r| r.text())
}

fn public_only(url: &str) -> Request {
    Request::get(url).public_addresses_only()
}

/// A server at the public address `address`.
fn public(address: &str, serve: impl Fn(&str) -> Vec<u8> + Send + Sync + 'static) -> Server {
    let server = Server::answering(serve);
    public_server(at(address), server.address);
    server
}

#[test]
fn a_public_address_is_reached_by_name_and_by_number() {
    let server = public("93.184.1.1:80", |_| ok("public"));
    name("a.test:80", &[&[at("93.184.1.1:80")]]);
    assert_eq!(body(public_only("http://a.test/")), Ok("public".into()));
    assert_eq!(body(public_only("http://93.184.1.1/")), Ok("public".into()));
    assert_eq!(server.connections(), 2);
}

/// Every way to send a request, for a public name with a private address.
#[test]
fn a_name_that_leads_to_a_private_address_is_refused_before_any_connection() {
    let server = Server::answering(|_| ok("private"));
    let here = [server.address];
    let host = format!("b.test:{}", server.address.port());
    name(&host, &[&here[..]; 5]);
    let url = format!("http://{host}/");

    assert_eq!(body(public_only(&url)), NOT_ALLOWED);
    init();
    let (tx, rx) = std::sync::mpsc::channel();
    let whole = fetch_async(public_only(&url));
    rinch_core::spawn_local(async move { tx.send(whole.await).unwrap() });
    assert_eq!(pumped(&rx).map(|r| r.text()), NOT_ALLOWED);
    let streamed = block_on(fetch_stream(public_only(&url)));
    assert_eq!(streamed.map(|r| r.status).err(), NOT_ALLOWED.err());
    let omitted = public_only(&url).credentials(Credentials::Omit);
    assert_eq!(body(omitted), NOT_ALLOWED);
    assert_eq!(server.connections(), 0);

    assert_eq!(answers_left(&host), 1, "each looked the name up");
}

#[test]
fn of_a_mixed_answer_only_the_public_addresses_are_tried() {
    let private = Server::answering(|_| ok("private"));
    let _public = public("93.184.2.1:80", |_| ok("public"));
    let silent = at("93.184.2.2:80");
    name(
        "c.test:80",
        &[
            &[private.address, silent, at("93.184.2.1:80")],
            &[at("93.184.2.1:80"), private.address],
            // The public one does not answer: no reason to try the other.
            &[silent, private.address],
        ],
    );
    let get = || body(public_only("http://c.test/"));
    assert_eq!(get(), Ok("public".into()));
    assert_eq!(get(), Ok("public".into()));
    assert!(matches!(get(), Err(HttpError::Network(_))));
    assert_eq!(dialled(silent), 2);
    assert_eq!(private.connections(), 0);
}

/// The answer that was checked is the one connected to; a later one is checked
/// anew.
#[test]
fn a_name_that_changes_its_answer_gains_nothing() {
    let private = Server::answering(|_| ok("private"));
    let public = public("93.184.3.1:80", |_| ok("public"));
    name("d.test:80", &[&[at("93.184.3.1:80")], &[private.address]]);
    assert_eq!(body(public_only("http://d.test/")), Ok("public".into()));
    assert_eq!(answers_left("d.test:80"), 1, "one lookup for one request");
    assert_eq!(body(public_only("http://d.test/")), NOT_ALLOWED);
    assert_eq!((public.connections(), private.connections()), (1, 0));
}

#[test]
fn a_redirect_to_a_private_address_is_refused() {
    let private = Server::answering(|_| ok("private"));
    let direct = private.url("/");
    let port = private.address.port();
    let _public = public("93.184.4.1:80", move |head| {
        if head.starts_with("GET /by-name ") {
            redirect_to(&format!("http://e2.test:{port}/"))
        } else if head.starts_with("GET /next ") {
            redirect_to("/end")
        } else if head.starts_with("GET /end ") {
            ok("end")
        } else {
            redirect_to(&direct)
        }
    });
    name(&format!("e2.test:{port}"), &[&[private.address]]);
    for path in ["", "by-name"] {
        let url = format!("http://93.184.4.1/{path}");
        assert_eq!(body(public_only(&url)), NOT_ALLOWED, "{path}");
    }
    assert_eq!(private.connections(), 0);
    let next = public_only("http://93.184.4.1/next");
    assert_eq!(body(next), Ok("end".into()), "a public one is followed");
}

/// This machine's own public address, and its neighbours' in IPv6, by name, by
/// number and by a redirect.
#[test]
fn a_public_address_close_by_is_refused() {
    let own = at("93.184.6.1:80");
    let own_v6 = at("[2606:4700:6:1::1]:80");
    let neighbour = at("[2606:4700:6:1::2]:80");
    let far = at("[2606:4700:6:2::1]:80");
    let near = Server::answering(|_| ok("near"));
    for address in [own, own_v6, neighbour] {
        public_server(address, near.address);
    }
    reached_from(own, Some(own.ip()));
    for address in [own_v6, neighbour, far] {
        reached_from(address, Some(own_v6.ip()));
    }
    let _far = public("[2606:4700:6:2::1]:80", |head| {
        if head.starts_with("GET /near ") {
            redirect_to("http://[2606:4700:6:1::2]/")
        } else {
            ok("far")
        }
    });
    name("h.test:80", &[&[own, neighbour], &[own, neighbour, far]]);

    for host in [
        "93.184.6.1",
        "[::ffff:93.184.6.1]",
        "[2606:4700:6:1::1]",
        "[2606:4700:6:1::2]",
    ] {
        let url = format!("http://{host}/");
        assert_eq!(body(public_only(&url)), NOT_ALLOWED, "{host}");
    }
    assert_eq!(body(public_only("http://h.test/")), NOT_ALLOWED);
    assert_eq!(body(public_only("http://h.test/")), Ok("far".into()));
    let redirected = public_only("http://[2606:4700:6:2::1]/near");
    assert_eq!(body(redirected), NOT_ALLOWED);
    assert_eq!(near.connections(), 0);
}

/// This machine's own IPv4 address, reached over IPv6 by a NAT64 gateway or an
/// ISATAP router.
#[test]
fn this_machine_inside_an_ipv6_address_is_refused() {
    let near = Server::answering(|_| ok("near"));
    let own = at("93.184.8.1:80");
    reached_from(own, Some(own.ip()));
    for host in ["[64:ff9b::93.184.8.1]", "[2606:4700:8::5efe:93.184.8.1]"] {
        public_server(at(&format!("{host}:80")), near.address);
        let got = body(public_only(&format!("http://{host}/")));
        assert_eq!(got, NOT_ALLOWED, "{host}");
    }
    assert_eq!(near.connections(), 0);

    // Another's is allowed: also where IPv4 has no way out, so that it cannot
    // be this machine's, but not where the question fails otherwise.
    let _far = public("[64:ff9b::93.184.8.2]:80", |_| ok("far"));
    let far = || body(public_only("http://[64:ff9b::93.184.8.2]/"));
    assert_eq!(far(), Ok("far".into()));
    reached_from(at("93.184.8.2:80"), None);
    assert_eq!(far(), Ok("far".into()));
    no_answer_from(at("93.184.8.2:80"));
    assert!(matches!(far(), Err(HttpError::Network(_))));
    assert_eq!(dialled(at("[64:ff9b::93.184.8.2]:80")), 2);
}

/// A source address that says nothing, or that the way ends on this machine.
#[test]
fn a_useless_source_address_is_a_refusal() {
    let near = Server::answering(|_| ok("near"));
    for (host, source) in [
        ("93.184.9.1", "0.0.0.0"),
        ("93.184.9.2", "127.0.0.1"),
        ("[2606:4700:9::1]", "::"),
        ("[2606:4700:9::2]", "::1"),
    ] {
        let address = at(&format!("{host}:80"));
        public_server(address, near.address);
        reached_from(address, Some(source.parse().unwrap()));
        let got = body(public_only(&format!("http://{host}/")));
        assert_eq!(got, NOT_ALLOWED, "{host}");
    }
    assert_eq!(near.connections(), 0);
}

/// Without a source address there is nothing to compare: not connected to, and
/// the next address is tried.
#[test]
fn an_address_with_no_way_to_it_is_passed_over() {
    let (v6, v4) = (at("[2606:4700:7::1]:80"), at("93.184.7.1:80"));
    let _public = public("93.184.7.1:80", |_| ok("public"));
    reached_from(v6, None);
    name("i.test:80", &[&[v6, v4], &[v6]]);
    assert_eq!(body(public_only("http://i.test/")), Ok("public".into()));
    let alone = body(public_only("http://i.test/"));
    assert!(matches!(alone, Err(HttpError::Network(_))));
    assert_eq!(dialled(v6), 0);
}

/// The system's own answer, for the one target every machine has a way to.
#[test]
fn this_machine_reaches_itself_from_its_own_address() {
    let here = at("127.0.0.1:9");
    assert_eq!(dial::source_address(&here).unwrap(), here.ip());
}

/// However an address is written, it is the address that is checked, and no
/// spelling of a private one is connected to. Every system reads an address
/// parsed by `std` and `localhost` the same way, so those are refused. The other
/// spellings are the system's to read: one may be refused, or not be found
/// (Windows does not read `127.1`), or be a public address that the system
/// really reads there (macOS reads `0177.0.0.1` as 177.0.0.1).
#[test]
fn no_spelling_of_a_private_address_is_allowed() {
    let server = Server::answering(|_| ok("private"));
    let port = server.address.port();
    // The system would ask a name server for these two.
    for host in ["localhost.", "127.0.0.1."] {
        name(&format!("{host}:{port}"), &[&[server.address]]);
    }
    let everywhere = [
        "127.0.0.1",
        "127.0.0.1.",
        "localhost",
        "localhost.",
        "LOCALHOST",
        "[::1]",
        "[0:0:0:0:0:0:0:1]",
        "[::]",
        "[::ffff:127.0.0.1]",
        "[::ffff:7f00:1]",
        "[64:ff9b::127.0.0.1]",
        "[fe80::1]",
        "169.254.169.254",
        "10.0.0.1",
        "user:secret@127.0.0.1",
    ];
    // With the one public reading a system may have of each.
    let the_systems = [
        ("127.1", None),
        ("2130706433", None),
        ("0x7f000001", None),
        ("0x7f.0.0.1", None),
        ("0177.0.0.1", Some("177.0.0.1")),
        ("0", None),
    ];
    let mut wrong = Vec::new();
    let mut public_readings = Vec::new();
    for host in everywhere {
        let got = body(public_only(&format!("http://{host}:{port}/")));
        if got != NOT_ALLOWED {
            wrong.push(format!("{host}: {got:?}"));
        }
    }
    for (host, public) in the_systems {
        let got = body(public_only(&format!("http://{host}:{port}/")));
        let read: Vec<_> = (host, port)
            .to_socket_addrs()
            .map(Iterator::collect)
            .unwrap_or_default();
        let public = public
            .map(|ip| SocketAddr::new(ip.parse().unwrap(), port))
            .filter(|address| read.contains(address));
        let right = match (&got, public) {
            // Passed on to that address, where the tests' network ends it.
            (Err(HttpError::Network(_)), Some(address)) => {
                public_readings.push(address);
                true
            }
            (Err(HttpError::Network(_)), None) => read.is_empty(),
            _ => got == NOT_ALLOWED && public.is_none(),
        };
        if !right {
            wrong.push(format!(
                "{host}: {got:?}, which the system reads as {read:?}"
            ));
        }
    }
    // Whatever each request said: nothing else was so much as tried.
    let tried = dialled_at_port(port);
    if tried != public_readings {
        wrong.push(format!(
            "connected to {tried:?}, not only {public_readings:?}"
        ));
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert_eq!(server.connections(), 0);
}

/// A connection made without the check must not serve a request that wants it,
/// and one made for a deadline must not serve another request.
#[test]
fn a_connection_of_its_own_is_not_shared() {
    let server = Server::answering(|_| ok("here"));
    let url = server.url("/");
    let plain = || body(Request::get(url.clone()));
    assert_eq!(plain(), Ok("here".into()));
    assert_eq!(plain(), Ok("here".into()));
    assert_eq!(server.connections(), 1, "positive control: it is pooled");

    assert_eq!(body(public_only(&url)), NOT_ALLOWED);
    let timed = Request::get(url.clone()).timeout(Duration::from_secs(20));
    assert_eq!(body(timed), Ok("here".into()));
    assert_eq!(server.connections(), 2);
    assert_eq!(plain(), Ok("here".into()));
    assert_eq!(server.connections(), 3, "the timed one was not kept");
    let sized = Request::get(url.clone()).max_response_bytes(4);
    assert_eq!(body(sized), Ok("here".into()));
    assert_eq!(server.connections(), 3, "a size needs none of its own");
}

#[test]
fn a_lookup_that_hangs_does_not_outlast_the_time_limit() {
    stuck_name("f.test:80");
    let began = Instant::now();
    let request = Request::get("http://f.test/").timeout(Duration::from_millis(200));
    assert_eq!(body(request), Err(HttpError::TimedOut));
    assert!(began.elapsed() < Duration::from_secs(10));
}

/// A lookup can outlast any wait; the thread of a dropped stream does not.
#[test]
fn dropping_a_stream_ends_its_wait_for_a_name() {
    stuck_name("g.test:80");
    let get = Request::get("http://g.test/");
    for request in [get.clone(), get.timeout(Duration::MAX)] {
        let interrupt = Interrupt::default();
        let (tx, rx) = std::sync::mpsc::channel();
        let i = interrupt.clone();
        std::thread::spawn(move || tx.send(open(request, i).is_err()));
        let waits = rx.recv_timeout(Duration::from_millis(300));
        assert!(waits.is_err(), "positive control: it is waiting");
        interrupt.give_up();
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)), Ok(true));
    }
}

/// Limits that were lost on the way are an error, not a request without them.
#[test]
fn a_request_with_its_own_configuration_and_no_limits_does_not_connect() {
    let server = Server::answering(|_| ok("here"));
    let sent = agent()
        .get(server.url("/"))
        .config()
        .max_redirects(0)
        .build()
        .call();
    assert!(matches!(sent, Err(ureq::Error::ConnectionFailed)));
    assert_eq!(server.connections(), 0);
}

// --- proxies from the environment -------------------------------------------

const CHILD: &str = "RINCH_HTTP_TEST_PROXY_CHILD";

/// Run [`in_the_child`] with `proxy`.
fn child(target: &str, proxy: &str) {
    child_running("native::tests::in_the_child", target, proxy);
}

/// Run `test` in a process with `proxy` in its environment: the agent reads it
/// once, and a variable set here would be every test's.
fn child_running(test: &str, target: &str, proxy: &str) {
    let mut child = Command::new(std::env::current_exe().unwrap());
    child
        .args([test, "--exact", "--nocapture"])
        .env(CHILD, target);
    for variable in ["ALL_PROXY", "HTTPS_PROXY", "HTTP_PROXY", "NO_PROXY"] {
        child.env_remove(variable);
        child.env_remove(variable.to_lowercase());
    }
    if !proxy.is_empty() {
        child.env("ALL_PROXY", proxy);
    }
    let output = child.output().unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{said}");
    assert!(said.contains("the child is done"), "it did not run: {said}");
}

/// The half of the proxy tests that runs in the child. By itself it is nothing.
#[test]
fn in_the_child() {
    let Ok(target) = std::env::var(CHILD) else {
        return;
    };
    let timed = Request::get(target.clone()).timeout(Duration::from_secs(20));
    if std::env::var("ALL_PROXY").unwrap().starts_with("socks") {
        assert!(matches!(body(timed), Err(HttpError::Network(_))));
    } else {
        let plain = body(Request::get(target.clone()));
        assert_eq!(plain, Ok("proxied".into()), "positive control");
        assert_eq!(body(timed), Ok("proxied".into()));
    }
    // Reached directly, or not at all.
    let _public = public("93.184.5.1:80", |_| ok("direct"));
    let direct = body(public_only("http://93.184.5.1/"));
    assert_eq!(direct, Ok("direct".into()));
    assert_eq!(body(public_only(&target)), NOT_ALLOWED);
    println!("the child is done");
}

#[test]
fn a_proxy_does_not_get_round_the_address_check() {
    let target = Server::answering(|_| ok("target"));
    let proxy = Server::answering(|head| {
        if head.starts_with("CONNECT ") {
            b"HTTP/1.1 200 OK\r\n\r\n".to_vec()
        } else {
            ok("proxied")
        }
    });
    child(&target.url("/"), &proxy.url(""));
    assert_eq!(proxy.connections(), 2, "the two without the address check");
    assert_eq!(target.connections(), 0);
}

#[test]
fn a_time_limit_fails_rather_than_pass_by_a_socks_proxy() {
    let (target, proxy) = (
        Server::answering(|_| ok("target")),
        Server::answering(|_| ok("proxy")),
    );
    child(&target.url("/"), &format!("socks5://{}", proxy.address));
    assert_eq!((target.connections(), proxy.connections()), (0, 0));
}

// --- addresses that ureq cannot read -----------------------------------------

/// `ureq`'s cookie jar panics on these, which a server may send.
#[test]
fn an_address_the_cookie_jar_cannot_read_is_an_error() {
    let limited = |url: &str| Request::get(url).max_response_bytes(10);
    let url = "http://1.2.3.256/";
    assert!(matches!(
        body(limited(url)),
        Err(HttpError::InvalidRequest(_))
    ));
    assert!(matches!(
        body(Request::get(url)),
        Err(HttpError::InvalidRequest(_))
    ));
    // In a `Location` too (#3941).
    let server = Server::answering(move |_| redirect_to(url));
    for request in [limited(&server.url("/")), Request::get(server.url("/"))] {
        assert!(matches!(body(request), Err(HttpError::Network(_))));
    }
    let refused = limited(&server.url("/")).redirects(Redirects::Refuse);
    assert_eq!(body(refused), Err(HttpError::Redirected));
}
