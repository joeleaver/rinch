//! Native TLS-path test (the main-thread stand-in is `common::init`).

use crate::common;

use std::cell::{Cell, RefCell};
use std::net::TcpListener;
use std::rc::Rc;
use std::thread;
use std::time::Duration;

use common::pump_until;
use rinch_ws::connect;

/// The `wss://` path must reach a real TLS handshake and report failures through
/// `on_error`, and not panic: on the connection's worker thread that is a silent
/// hang, with neither `on_error` nor `on_open`.
///
/// `rustls` panics when it is left to choose a crypto provider and cannot. In
/// this program it never can (`custom-provider` in the dev-dependencies), as in
/// an app with none or with two in its build; `rinch-http` is in it as well, whose
/// `ureq` turned on another provider from 3.6 on (#3940).
///
/// This drives the handshake against a plain-TCP listener that answers with
/// garbage. A handshake that succeeds is in `src/native/tests.rs`, whose
/// certificate only the unit tests can trust.
#[test]
fn wss_handshake_failure_is_reported_not_panicked() {
    let _main = common::init();

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            use std::io::Write;
            // Not a TLS ServerHello — the handshake must fail *after* rustls has
            // successfully resolved its crypto provider.
            let _ = stream.write_all(b"not a tls handshake\r\n\r\n");
            thread::sleep(Duration::from_millis(300));
        }
    });

    let ws = connect(format!("wss://127.0.0.1:{}/", addr.port())).expect("wss url is accepted");
    let err: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let opened = Rc::new(Cell::new(false));

    let e = err.clone();
    ws.on_error(move |x| *e.borrow_mut() = Some(format!("{x:?}")));
    let o = opened.clone();
    ws.on_open(move || o.set(true));

    assert!(
        pump_until(
            || err.borrow().is_some() || opened.get(),
            Duration::from_secs(10)
        ),
        "a failed wss handshake must surface via on_error, not hang"
    );
    assert!(
        !opened.get(),
        "the handshake cannot succeed against garbage"
    );
    assert!(
        err.borrow().is_some(),
        "on_error must fire (a worker-thread panic would leave this None)"
    );
    assert!(rustls::crypto::CryptoProvider::get_default().is_none());
}

/// The same of `rinch-http` in the same program, whichever is first, and neither
/// installs a provider for the process.
#[test]
fn https_beside_wss_fails_as_an_error_too() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("https://{}/", listener.local_addr().unwrap());
    thread::spawn(move || {
        use std::io::Write;
        let (mut stream, _) = listener.accept().unwrap();
        let _ = stream.write_all(b"not a tls handshake\r\n\r\n");
        thread::sleep(Duration::from_millis(300));
    });
    let e = rinch_http::fetch_blocking(rinch_http::Request::get(url)).unwrap_err();
    assert!(matches!(e, rinch_http::HttpError::Network(_)), "{e:?}");
    assert!(rustls::crypto::CryptoProvider::get_default().is_none());
}
