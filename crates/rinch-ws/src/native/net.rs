//! The connection under the WebSocket: TCP, TLS, and signals.
//!
//! `tungstenite::connect` would do most of this, but it leaves the choice of a
//! crypto provider to `rustls` (see [`crypto_provider`]) and its stream passes an
//! interrupted read or write on as an error (see [`Steady`]).

use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustls::crypto::CryptoProvider;
use rustls::{ClientConfig, RootCertStore};
use tungstenite::client::uri_mode;
use tungstenite::error::{TlsError, UrlError};
use tungstenite::handshake::HandshakeError;
use tungstenite::handshake::client::{Request, Response};
use tungstenite::stream::{MaybeTlsStream, Mode, NoDelay};
use tungstenite::{Connector, Error, WebSocket, client_tls_with_config};

pub(super) type Socket = WebSocket<MaybeTlsStream<Steady>>;

/// Connect and shake hands. A redirect is an error: a browser never follows one
/// for a WebSocket, and the headers, an `Authorization` among them, are meant
/// for this server.
pub(super) fn open(request: Request) -> Result<(Socket, Response), Error> {
    let uri = request.uri();
    let mode = uri_mode(uri)?;
    let host = uri.host().ok_or(Error::Url(UrlError::NoHostName))?;
    // An IPv6 address.
    let host = host
        .strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(host);
    let (port, tls) = match mode {
        Mode::Plain => (80, None),
        Mode::Tls => (443, Some(Connector::Rustls(Arc::new(tls_config()?)))),
    };
    let tcp = (host, uri.port_u16().unwrap_or(port))
        .to_socket_addrs()?
        .find_map(|address| TcpStream::connect(address).ok())
        .ok_or_else(|| Error::Url(UrlError::UnableToConnect(uri.to_string())))?;
    tcp.set_nodelay(true)?;
    client_tls_with_config(request, Steady::new(tcp), None, tls).map_err(|e| match e {
        HandshakeError::Failure(e) => e,
        // Without a time limit yet, no read or write gives up.
        HandshakeError::Interrupted(_) => Error::Io(io::ErrorKind::WouldBlock.into()),
    })
}

fn tls_config() -> Result<ClientConfig, Error> {
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    #[cfg(test)]
    roots.add(super::tests::certificate()).unwrap();
    Ok(ClientConfig::builder_with_provider(crypto_provider())
        .with_safe_default_protocol_versions()
        .map_err(TlsError::Rustls)?
        .with_root_certificates(roots)
        .with_no_client_auth())
}

/// What does the cryptography of TLS: the provider the app installed for its
/// process, if it did, and `ring` otherwise.
///
/// It is always named. Left to choose, `rustls` panics in an app that has two
/// providers in its build, or installs one for the whole process, which is the
/// app's to do. `rinch-http` has the same function: the crates share no code.
///
/// `rustls` deprecates its `ring` for having no post-quantum key exchange; an
/// app that needs one installs `aws-lc-rs`. The reasons for `ring` are in
/// `docs/internals/dependencies.md`, "TLS and its crypto provider".
#[allow(deprecated)]
pub(super) fn crypto_provider() -> Arc<CryptoProvider> {
    CryptoProvider::get_default()
        .cloned()
        .unwrap_or_else(|| Arc::new(rustls::crypto::ring::default_provider()))
}

/// A stream that a signal does not end (#3884).
///
/// A signal that arrives while a read or write waits can end that with
/// [`Interrupted`](io::ErrorKind::Interrupted): one with a handler, and on Linux
/// also stopping the process and letting it go on, if the wait has a time limit.
/// It says nothing about the connection, so the call is made again. `tungstenite`
/// and `rustls` do not do so everywhere.
pub(super) struct Steady<S = TcpStream> {
    stream: S,
    /// The longest a read waits, once there is a limit.
    pub(super) read_wait: Option<Duration>,
}

impl<S> Steady<S> {
    pub(super) fn new(stream: S) -> Self {
        Self {
            stream,
            read_wait: None,
        }
    }
}

impl Steady {
    /// Let a read wait for `wait` at most.
    pub(super) fn set_read_wait(&mut self, wait: Duration) {
        if self.stream.set_read_timeout(Some(wait)).is_ok() {
            self.read_wait = Some(wait);
        }
    }
}

impl<S: Read> Read for Steady<S> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let began = Instant::now();
        loop {
            match self.stream.read(buffer) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {
                    // Signals may come so often that no wait ever ends by itself,
                    // and what is to be sent goes out between two reads.
                    if self.read_wait.is_some_and(|wait| began.elapsed() >= wait) {
                        return Err(io::ErrorKind::WouldBlock.into());
                    }
                }
                done => return done,
            }
        }
    }
}

impl<S: Write> Write for Steady<S> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        again(|| self.stream.write(bytes))
    }

    fn flush(&mut self) -> io::Result<()> {
        again(|| self.stream.flush())
    }
}

/// Call `step` until no signal interrupts it.
fn again<T>(mut step: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    loop {
        match step() {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            done => return done,
        }
    }
}

impl NoDelay for Steady {
    fn set_nodelay(&mut self, nodelay: bool) -> io::Result<()> {
        self.stream.set_nodelay(nodelay)
    }
}
