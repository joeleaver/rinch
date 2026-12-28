//! An HTTPS server for the unit tests, and the trust in its certificate. Like
//! `test_net.rs` it exists only in this crate's own unit tests.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, LazyLock};

use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use rustls::{ServerConfig, ServerConnection, StreamOwned};
use ureq::tls::{Certificate, RootCerts};

/// The addresses the certificate is for.
pub(super) const TLS_SERVERS: [&str; 6] = [
    "93.184.21.1",
    "93.184.21.2",
    "93.184.21.3",
    "93.184.21.4",
    "93.184.21.5",
    "127.0.0.1",
];

struct Identity {
    certificate: CertificateDer<'static>,
    server: Arc<ServerConfig>,
}

static IDENTITY: LazyLock<Identity> = LazyLock::new(|| {
    let made = rcgen::generate_simple_self_signed(TLS_SERVERS.map(String::from)).unwrap();
    let certificate = made.cert.der().clone();
    let key = PrivatePkcs8KeyDer::from(made.signing_key.serialize_der());
    let server = ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![certificate.clone()], key.into())
        .unwrap();
    Identity {
        certificate,
        server: Arc::new(server),
    }
});

/// Deprecated for having no post-quantum key exchange, which a test on this
/// machine does without.
#[allow(deprecated)]
fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// What the agents of the tests trust.
pub(super) fn roots() -> RootCerts {
    RootCerts::new_with_certs(&[Certificate::from_der(&IDENTITY.certificate).to_owned()])
}

/// The server's end of `stream`, a connection to one of [`TLS_SERVERS`].
pub(super) fn accept(stream: TcpStream) -> StreamOwned<ServerConnection, TcpStream> {
    StreamOwned::new(
        ServerConnection::new(IDENTITY.server.clone()).unwrap(),
        stream,
    )
}

/// A connection with or without TLS.
pub(super) trait Connection: Read + Write + Send {}
impl<T: Read + Write + Send> Connection for T {}

/// [`accept`], if the server is one with TLS.
pub(super) fn accept_if(tls: bool, stream: TcpStream) -> Box<dyn Connection> {
    if tls {
        Box::new(accept(stream))
    } else {
        Box::new(stream)
    }
}

/// Pass on what comes from either side to the other, until one is done.
pub(super) fn tunnel(a: &TcpStream, b: &TcpStream) {
    let pass = |mut from: &TcpStream, mut to: &TcpStream| {
        let _ = io::copy(&mut from, &mut to);
        let _ = to.shutdown(std::net::Shutdown::Both);
    };
    std::thread::scope(|s| {
        s.spawn(|| pass(a, b));
        pass(b, a);
    });
}
