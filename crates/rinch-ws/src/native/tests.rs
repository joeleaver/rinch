//! TLS with its crypto provider (#3940), and signals (#3884).

use std::cell::RefCell;
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::Command;
use std::sync::{Arc, LazyLock, mpsc};
use std::time::{Duration, Instant};

use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use rustls::{CipherSuite, ServerConfig, ServerConnection, StreamOwned};
use tungstenite::Message;
use tungstenite::client::IntoClientRequest;

use super::net::{self, Steady, crypto_provider};

// --- TLS --------------------------------------------------------------------
//
// `rustls` chooses no provider by itself in this program (its feature
// `custom-provider`, in the dev-dependencies), so a connection that did not name
// one would panic.

static IDENTITY: LazyLock<(CertificateDer<'static>, Arc<ServerConfig>)> = LazyLock::new(|| {
    let made = rcgen::generate_simple_self_signed(["127.0.0.1".into()]).unwrap();
    let certificate = made.cert.der().clone();
    let key = PrivatePkcs8KeyDer::from(made.signing_key.serialize_der());
    let server = ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![certificate.clone()], key.into())
        .unwrap();
    (certificate, Arc::new(server))
});

/// The server's own, whatever the process has: it tells what the client chose.
#[allow(deprecated)]
fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// The certificate of the server below, which the tests trust.
pub(super) fn certificate() -> CertificateDer<'static> {
    IDENTITY.0.clone()
}

/// Send a message over `wss://` and get it back. Returns the cipher suite the
/// server saw.
fn echo_over_tls() -> Option<CipherSuite> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("wss://{}/", listener.local_addr().unwrap());
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let (tcp, _) = listener.accept().unwrap();
        let tls = ServerConnection::new(IDENTITY.1.clone()).unwrap();
        let mut socket = tungstenite::accept(StreamOwned::new(tls, tcp)).unwrap();
        let suite = socket.get_ref().conn.negotiated_cipher_suite();
        tx.send(suite.map(|s| s.suite())).unwrap();
        let message = socket.read().unwrap();
        socket.send(message).unwrap();
        // Until the client has gone.
        let _ = socket.read();
    });
    let (mut socket, _) = net::open(url.into_client_request().unwrap()).unwrap();
    super::set_read_wait(&mut socket, Duration::from_secs(20));
    socket.send(Message::Text("over TLS".into())).unwrap();
    assert_eq!(socket.read().unwrap(), Message::Text("over TLS".into()));
    rx.recv().unwrap()
}

/// Nor does a connection install one: that is the app's to do.
#[test]
fn wss_works_with_no_provider_installed_and_installs_none() {
    assert!(echo_over_tls().is_some());
    assert!(CryptoProvider::get_default().is_none());
}

const CHILD: &str = "RINCH_WS_TEST_CHILD";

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
    assert_eq!(echo_over_tls(), Some(ONLY));
    assert!(Arc::ptr_eq(
        &installed,
        CryptoProvider::get_default().unwrap()
    ));
    println!("the child is done");
}

#[test]
fn a_provider_the_app_installed_is_used_and_left_alone() {
    let child = Command::new(std::env::current_exe().unwrap())
        .args([
            "native::tests::an_installed_provider_in_the_child",
            "--exact",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&child.stdout);
    assert!(
        child.status.success() && said.contains("the child is done"),
        "{said}\n{}",
        String::from_utf8_lossy(&child.stderr)
    );
}

// --- signals ----------------------------------------------------------------

/// A stream that answers with what it was given, in order: how many bytes, or
/// an error.
#[derive(Default)]
struct Scripted(RefCell<VecDeque<io::Result<usize>>>);

impl Scripted {
    fn new(steps: impl IntoIterator<Item = io::Result<usize>>) -> Steady<Self> {
        Steady::new(Self(RefCell::new(steps.into_iter().collect())))
    }

    fn step(&self) -> io::Result<usize> {
        self.0.borrow_mut().pop_front().expect("one step too many")
    }
}

impl Read for Scripted {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        self.step()
    }
}

impl Write for Scripted {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        self.step()
    }

    fn flush(&mut self) -> io::Result<()> {
        self.step().map(drop)
    }
}

/// And any other error is passed on.
#[test]
fn an_interrupted_read_write_or_flush_is_made_again() {
    let steps = || {
        let is = |kind: io::ErrorKind| Err(kind.into());
        Scripted::new([
            is(io::ErrorKind::Interrupted),
            is(io::ErrorKind::Interrupted),
            Ok(3),
            is(io::ErrorKind::Interrupted),
            is(io::ErrorKind::WouldBlock),
        ])
    };
    let blocked = io::ErrorKind::WouldBlock;
    let mut s = steps();
    assert_eq!(s.read(&mut [0; 8]).unwrap(), 3);
    assert_eq!(s.read(&mut [0; 8]).unwrap_err().kind(), blocked);
    let mut s = steps();
    assert_eq!(s.write(&[0; 8]).unwrap(), 3);
    assert_eq!(s.write(&[0; 8]).unwrap_err().kind(), blocked);
    let mut s = steps();
    s.flush().unwrap();
    assert_eq!(s.flush().unwrap_err().kind(), blocked);
}

/// Interrupted so many times, a millisecond apart, before a byte arrives.
struct Signals(u32);

impl Read for Signals {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        std::thread::sleep(Duration::from_millis(1));
        match self.0.checked_sub(1) {
            Some(left) => {
                self.0 = left;
                Err(io::ErrorKind::Interrupted.into())
            }
            None => Ok(1),
        }
    }
}

/// What is to be sent goes out between two reads, so signals must not make one
/// last for ever.
#[test]
fn a_read_that_is_always_interrupted_ends_when_its_wait_does() {
    let wait = Duration::from_millis(50);
    let mut s = Steady::new(Signals(2000));
    s.read_wait = Some(wait);
    let began = Instant::now();
    let e = s.read(&mut [0; 8]).expect_err("it waited for all of them");
    assert_eq!(e.kind(), io::ErrorKind::WouldBlock);
    assert!(began.elapsed() >= wait, "{:?}", began.elapsed());

    let mut s = Steady::new(Signals(3));
    s.read_wait = Some(Duration::from_secs(60));
    assert_eq!(s.read(&mut [0; 8]).unwrap(), 1, "there was time left");

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let tcp = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let mut s = Steady::new(tcp);
    s.set_read_wait(wait);
    assert_eq!(s.read_wait, Some(wait), "a connection has the bound");
}
