//! The crypto provider of `https://` (#3940). `rustls` chooses none by itself in
//! this program (its feature `custom-provider`, in the dev-dependencies), so a
//! request that did not name one would panic.

use std::io::Write;
use std::sync::{Mutex, mpsc};

use rustls::crypto::CryptoProvider;
use rustls::{CipherSuite, HandshakeKind};

use super::*;
use crate::native::{crypto_provider, test_tls};

type Seen = (Option<CipherSuite>, Option<HandshakeKind>);

/// A server with TLS that closes each connection after one answer, and what it
/// saw of the handshakes.
fn tls_server() -> (Server, String, mpsc::Receiver<Seen>) {
    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    let server = Server::raw(move |s| {
        let mut s = test_tls::accept(s);
        if server::read_head(&mut s).is_none() {
            return;
        }
        let suite = s.conn.negotiated_cipher_suite().map(|s| s.suite());
        let _ = tx.lock().unwrap().send((suite, s.conn.handshake_kind()));
        let _ = s.write_all(&answer("200 OK\r\nConnection: close", b"over TLS"));
        s.conn.send_close_notify();
        let _ = s.flush();
    });
    let url = format!("https://127.0.0.1:{}/", server.address.port());
    (server, url, rx)
}

/// Nor does a request install one: that is the app's to do.
#[test]
fn https_works_with_no_provider_installed_and_installs_none() {
    let (_server, url, _) = tls_server();
    for request in [
        Request::get(&url),
        Request::get(&url).credentials(Credentials::Omit),
        Request::get(&url).timeout(Duration::from_secs(20)),
    ] {
        assert_eq!(body(request), Ok("over TLS".into()));
    }
    assert!(CryptoProvider::get_default().is_none());
}

/// Which saves the second a round trip and the certificate.
#[test]
fn a_second_connection_resumes_the_tls_session_of_the_first() {
    let (_server, url, seen) = tls_server();
    let kinds = [(); 2].map(|()| {
        assert_eq!(body(Request::get(&url)), Ok("over TLS".into()));
        seen.recv().unwrap().1
    });
    assert_eq!(
        kinds,
        [Some(HandshakeKind::Full), Some(HandshakeKind::Resumed)]
    );
}

/// The half of the test below that runs in a child: a process has one provider.
#[test]
fn an_installed_provider_in_the_child() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    // One that can be told from the usual one by what the server sees.
    const ONLY: CipherSuite = CipherSuite::TLS13_CHACHA20_POLY1305_SHA256;
    let mut provider = (*crypto_provider()).clone();
    provider.cipher_suites.retain(|s| s.suite() == ONLY);
    provider.install_default().unwrap();
    let installed = CryptoProvider::get_default().unwrap().clone();

    let (_server, url, seen) = tls_server();
    assert_eq!(body(Request::get(&url)), Ok("over TLS".into()));
    assert_eq!(seen.recv().unwrap().0, Some(ONLY));
    assert!(Arc::ptr_eq(
        &installed,
        CryptoProvider::get_default().unwrap()
    ));
    println!("the child is done");
}

#[test]
fn a_provider_the_app_installed_is_used_and_left_alone() {
    child_running(
        "native::tests::provider::an_installed_provider_in_the_child",
        "",
        "",
    );
}
