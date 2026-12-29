//! How the agent looks names up, connects, and waits on its connections.
//!
//! `ureq` has time limits of its own, but none that starts anew whenever
//! something moves in every version this crate takes, and it applies a *span* to
//! every read below TLS, so a handshake dripped byte by byte never runs out of
//! one. The TCP connections are therefore made here ([`OwnTcp`]), and `ureq` is
//! given no limit but the caller's:
//!
//! - Without a time limit of the caller's, looking a name up and connecting (TLS
//!   included) have [`Patience::connect`] each, and after that every single
//!   wait has [`Patience::silence`].
//! - With one, each wait lasts until that deadline at the latest.
//! - For public addresses only, the address check stands right before the
//!   connect, on the very address connected to. A name is looked up once and
//!   never again in between, so no second answer can differ, and every way to a
//!   connection passes here: each redirect, each address of a name. A public
//!   address of this machine, or of its own IPv6 network, is refused there too.
//! - Dropping a streamed request ends its wait ([`Interrupt`]), which may be a
//!   long one. Only a connect in progress goes on, until its time is up or the
//!   system gives up (about two minutes on Linux).
//! - The connection of a request with a deadline or for public addresses only is
//!   never put in the agent's pool, and the request takes none from it
//!   (`exchange.rs` asks for that): a pooled connection was made with no check.

use std::cell::RefCell;
use std::fmt;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread::LocalKey;
use std::time::{Duration, Instant};

use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{
    Buffers, ChainedConnector, ConnectProxyConnector, ConnectionDetails, Connector, Either,
    LazyBuffers, NextTimeout, RustlsConnector, Transport,
};
use ureq::{Error, ProxyProtocol};

use super::interrupt::{GivenUp, Interrupt};
use super::times::{Connecting, Missed, Patience, Until};
use crate::address::{ipv4_inside, is_nearby, is_public};

/// How the request running on this thread connects.
#[derive(Clone)]
pub(super) struct Dial {
    /// The caller's time limit.
    pub(super) deadline: Option<Instant>,
    pub(super) public_only: bool,
    pub(super) patience: Patience,
    pub(super) interrupt: Interrupt,
}

impl Dial {
    /// Whether the request must have a connection of its own.
    pub(super) fn is_apart(&self) -> bool {
        self.deadline.is_some() || self.public_only
    }

    /// Until when a step on the way to a connection may take, begun now.
    fn connecting(&self) -> Until {
        match self.deadline {
            Some(deadline) => Until {
                at: deadline,
                missed: Missed::Deadline,
            },
            None => Until {
                at: Instant::now() + self.patience.connect,
                missed: Missed::Connecting(self.patience.connect),
            },
        }
    }
}

thread_local! {
    /// Set around `Agent::run`, which resolves and connects on the thread that
    /// calls it.
    static DIAL: RefCell<Option<Dial>> = const { RefCell::new(None) };
    /// The connection being made on this thread.
    static CONNECTING: RefCell<Option<Connecting>> = const { RefCell::new(None) };
    /// See [`until`].
    static UNTIL: RefCell<Option<Instant>> = const { RefCell::new(None) };
}

/// Run `f` with `value` in `key`.
fn with_set<V: 'static, T>(
    key: &'static LocalKey<RefCell<Option<V>>>,
    value: V,
    f: impl FnOnce() -> T,
) -> T {
    struct Restore<V: 'static>(&'static LocalKey<RefCell<Option<V>>>, Option<V>);
    impl<V> Drop for Restore<V> {
        fn drop(&mut self) {
            self.0.set(self.1.take());
        }
    }
    let _restore = Restore(key, key.replace(Some(value)));
    f()
}

/// Run `f`, whose requests connect as `dial` says.
pub(super) fn dialling<T>(dial: Dial, f: impl FnOnce() -> T) -> T {
    with_set(&DIAL, dial, f)
}

/// Run `f`, whose waits on a connection without a deadline end at `at`: for what
/// a request can do without. The connection may go to the pool as ever.
pub(super) fn until<T>(at: Instant, f: impl FnOnce() -> T) -> T {
    with_set(&UNTIL, at, f)
}

/// The dial of the request on this thread. Without one its limits were lost:
/// refuse, rather than connect without them.
fn current() -> Result<Dial, Error> {
    DIAL.with_borrow(Clone::clone)
        .ok_or(Error::ConnectionFailed)
}

fn connecting() -> Option<Connecting> {
    CONNECTING.with_borrow(Clone::clone)
}

/// A name that led to no public address, for a request that wants one.
#[derive(Debug)]
pub(super) struct NotPublic;

impl fmt::Display for NotPublic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not a public address")
    }
}

impl std::error::Error for NotPublic {}

/// Why a limited request cannot go through a proxy that stands in its way.
fn proxy_error(why: &'static str) -> Error {
    Error::Io(io::Error::new(io::ErrorKind::Unsupported, why))
}

/// The reader of this error is gone.
impl From<GivenUp> for Error {
    fn from(_: GivenUp) -> Self {
        Error::ConnectionFailed
    }
}

// --- names ----------------------------------------------------------------

#[derive(Debug, Default)]
pub(super) struct Names;

impl Resolver for Names {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        _config: &ureq::config::Config,
        _timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, Error> {
        let dial = current()?;
        // A proxy's name is looked up while connecting.
        let until = connecting().map_or_else(|| dial.connecting(), |c| c.until);
        let host_and_port = uri
            .scheme()
            .zip(uri.authority())
            .and_then(|(scheme, authority)| DefaultResolver::host_and_port(scheme, authority))
            .ok_or_else(|| Error::BadUri(format!("{uri} has no host to connect to")))?;
        let mut found = self.empty();
        let answers = lookup_until(until, &dial.interrupt, lookup(host_and_port))?;
        for address in answers.into_iter().take(MAX_ADDRESSES) {
            found.push(address);
        }
        if found.is_empty() {
            return Err(Error::HostNotFound);
        }
        Ok(found)
    }
}

/// What `ResolvedSocketAddrs` holds; one more would panic.
const MAX_ADDRESSES: usize = 16;

pub(super) type Lookup = Box<dyn FnOnce() -> io::Result<Vec<SocketAddr>> + Send>;

/// The system's answer for a name. It also reads an IPv4 address in every
/// spelling (`0x7f.1`, `2130706433`, `0177.0.0.1`), so what the check sees is
/// the address and never the text.
fn lookup(host_and_port: String) -> Lookup {
    #[cfg(test)]
    if let Some(scripted) = super::test_net::lookup(&host_and_port) {
        return scripted;
    }
    Box::new(move || Ok(host_and_port.to_socket_addrs()?.collect()))
}

/// The system's lookup cannot be interrupted, so it runs on a thread of its
/// own, left behind if it takes too long.
fn lookup_until(
    until: Until,
    interrupt: &Interrupt,
    lookup: Lookup,
) -> Result<Vec<SocketAddr>, Error> {
    // `None`: given up. There is room for both, so neither sender waits.
    let (tx, rx) = mpsc::sync_channel(2);
    let stop = tx.clone();
    interrupt.on_give_up(move || drop(stop.send(None)))?;
    std::thread::Builder::new()
        .name("rinch-http-dns".into())
        .spawn(move || tx.send(Some(lookup())))?;
    // `interrupt` holds a sender, so there is no error but the time's.
    let answer = rx.recv_timeout(until.left()?).map_err(|_| until.missed)?;
    Ok(answer.ok_or(GivenUp)??)
}

// --- connections ----------------------------------------------------------

/// `ureq`'s own chain (its `DefaultConnector`, without SOCKS, which this crate
/// does not enable) with [`OwnTcp`] in place of its TCP connections.
type Chain = ChainedConnector<
    (),
    ChainedConnector<(), ChainedConnector<(), (), ConnectProxyConnector>, OwnTcp>,
    RustlsConnector,
>;

#[derive(Debug)]
pub(super) struct Connections(Chain);

impl Default for Connections {
    fn default() -> Self {
        Self(
            ().chain(ConnectProxyConnector::default())
                .chain(OwnTcp)
                .chain(RustlsConnector::default()),
        )
    }
}

impl Connector for Connections {
    type Out = Box<dyn Transport>;

    fn connect(
        &self,
        details: &ConnectionDetails,
        chained: Option<()>,
    ) -> Result<Option<Self::Out>, Error> {
        let dial = current()?;
        // The check would see the proxy's address, not the server's.
        if dial.public_only && details.config.proxy().is_some() {
            return Err(proxy_error("a proxy hides which address is reached"));
        }
        if connecting().is_some() {
            // The connection to a proxy, a part of the one being made.
            let made = self.0.connect(details, chained)?;
            return Ok(made.map(|transport| Box::new(transport) as Self::Out));
        }
        let connecting = Connecting::new(dial.connecting());
        let made = with_set(&CONNECTING, connecting.clone(), || {
            self.0.connect(details, chained)
        })?;
        Ok(made.map(|transport| {
            Box::new(Connected {
                transport,
                connecting,
            }) as Self::Out
        }))
    }
}

/// A whole connection. The first thing sent on it ends the time for connecting:
/// `ureq` 3.2 leaves the TLS handshake until then.
#[derive(Debug)]
struct Connected<T> {
    transport: T,
    connecting: Connecting,
}

impl<T: Transport> Transport for Connected<T> {
    fn buffers(&mut self) -> &mut dyn Buffers {
        self.transport.buffers()
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), Error> {
        self.transport.transmit_output(amount, timeout)?;
        self.connecting.end();
        Ok(())
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, Error> {
        self.transport.await_input(timeout)
    }

    fn is_open(&mut self) -> bool {
        self.transport.is_open()
    }

    fn is_tls(&self) -> bool {
        self.transport.is_tls()
    }
}

#[derive(Debug)]
struct OwnTcp;

impl<In: Transport> Connector<In> for OwnTcp {
    type Out = Either<In, OwnStream>;

    fn connect(
        &self,
        details: &ConnectionDetails,
        chained: Option<In>,
    ) -> Result<Option<Self::Out>, Error> {
        // A connection through an HTTP proxy, itself made here.
        if let Some(through_proxy) = chained {
            return Ok(Some(Either::A(through_proxy)));
        }
        let dial = current()?;
        let connecting = connecting().ok_or(Error::ConnectionFailed)?;
        // A request without limits passes it by, as `ureq` does, if the name
        // was looked up here.
        if let Some(proxy) = details.config.proxy()
            && !matches!(proxy.protocol(), ProxyProtocol::Http | ProxyProtocol::Https)
            && !proxy.is_no_proxy(details.uri)
            && (dial.is_apart() || details.addrs.is_empty())
        {
            return Err(proxy_error("a SOCKS proxy is not supported"));
        }
        let stream = connect(
            &details.addrs,
            connecting.until,
            dial.public_only,
            &dial.interrupt,
        )?;
        if details.config.no_delay() {
            stream.set_nodelay(true)?;
        }
        let socket = Arc::new(Socket {
            stream,
            user: Mutex::default(),
        });
        socket.used_by(&dial.interrupt)?;
        Ok(Some(Either::B(OwnStream {
            socket,
            buffers: LazyBuffers::new(
                details.config.input_buffer_size(),
                details.config.output_buffer_size(),
            ),
            apart: dial.is_apart(),
            deadline: dial.deadline,
            silence: dial.patience.silence,
            connecting,
            from_pool: false,
            silent: false,
            read_limit: None,
            write_limit: None,
        })))
    }
}

/// A connection, which may serve one request after another. Only the one it
/// serves can end it.
struct Socket {
    stream: TcpStream,
    /// Counts the requests, and the times between them.
    user: Mutex<u64>,
}

impl Socket {
    /// Nobody whom the connection served before can end it any more.
    fn next_user(&self) -> u64 {
        let mut user = self.user.lock().unwrap_or_else(PoisonError::into_inner);
        *user += 1;
        *user
    }

    /// Let `interrupt` end the connection until it serves another request.
    fn used_by(self: &Arc<Self>, interrupt: &Interrupt) -> Result<(), GivenUp> {
        let me = self.next_user();
        // Weak: the connection must close with the request, not with this.
        let socket = Arc::downgrade(self);
        interrupt.on_give_up(move || {
            if let Some(socket) = socket.upgrade() {
                let user = socket.user.lock().unwrap_or_else(PoisonError::into_inner);
                if *user == me {
                    let _ = socket.stream.shutdown(Shutdown::Both);
                }
            }
        })
    }
}

/// Connect to the first address that answers. With `public_only` the others
/// are passed over, never connected to, and it is an error if none is left. One
/// that says nothing has half of the time left, unless it is the last.
fn connect(
    addresses: &[SocketAddr],
    until: Until,
    public_only: bool,
    interrupt: &Interrupt,
) -> Result<TcpStream, Error> {
    let mut failed = if public_only && !addresses.is_empty() {
        Error::Other(Box::new(NotPublic))
    } else {
        Error::HostNotFound
    };
    for (i, address) in addresses.iter().enumerate() {
        interrupt.on_give_up(|| {})?;
        // An IPv4 address in its IPv6 form is connected to, and compared, as
        // what it is.
        let address = &SocketAddr::new(address.ip().to_canonical(), address.port());
        if public_only {
            match is_allowed(address) {
                Ok(true) => {}
                Ok(false) => continue,
                // Most often there is no way to it (IPv6 on an IPv4 network).
                // Unchecked, it is not connected to.
                Err(e) => {
                    failed = Error::Io(e);
                    continue;
                }
            }
        }
        let left = until.left()?;
        let wait = if i + 1 < addresses.len() {
            (left / 2).max(Duration::from_millis(1))
        } else {
            left
        };
        match connect_one(address, wait) {
            Ok(stream) => return Ok(stream),
            Err(e) => {
                until.left()?;
                failed = Error::Io(e);
            }
        }
    }
    Err(failed)
}

/// Whether a request for public addresses only may connect to `address`.
fn is_allowed(address: &SocketAddr) -> io::Result<bool> {
    let ip = address.ip();
    if !is_public(ip) || is_nearby(ip, source_address(address)?) {
        return Ok(false);
    }
    let Some(inside) = ipv4_inside(ip) else {
        return Ok(true);
    };
    match source_address(&SocketAddr::new(inside.into(), address.port())) {
        Ok(source) => Ok(!is_nearby(ip, source)),
        // An IPv6-only network with NAT64. A machine always has a way to its own
        // addresses, so this is none of them.
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NetworkUnreachable | io::ErrorKind::HostUnreachable
            ) =>
        {
            Ok(true)
        }
        Err(e) => Err(e),
    }
}

/// The address the system sends from to reach `target`. Connecting a UDP socket
/// only looks up the way: nothing is sent.
pub(super) fn source_address(target: &SocketAddr) -> io::Result<IpAddr> {
    #[cfg(test)]
    if let Some(scripted) = super::test_net::source(target) {
        return scripted;
    }
    let any = match target {
        SocketAddr::V4(_) => IpAddr::from(Ipv4Addr::UNSPECIFIED),
        SocketAddr::V6(_) => IpAddr::from(Ipv6Addr::UNSPECIFIED),
    };
    let socket = UdpSocket::bind((any, 0))?;
    socket.connect(target)?;
    Ok(socket.local_addr()?.ip())
}

fn connect_one(address: &SocketAddr, wait: Duration) -> io::Result<TcpStream> {
    #[cfg(test)]
    let address = &super::test_net::route(*address, wait)?;
    TcpStream::connect_timeout(address, wait)
}

fn is_timeout(e: &io::Error) -> bool {
    // A socket's own time limit is `WouldBlock` on Unix.
    matches!(
        e.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
    )
}

/// The most one write hands over under a deadline. Where the system waits once for each part of
/// a large write, a reader taking a little at a time would stretch the limit:
/// this is the size below which macOS and the BSDs do not split one.
const WRITE_AT_ONCE: usize = if cfg!(any(windows, target_os = "linux", target_os = "android")) {
    usize::MAX
} else {
    2048
};

/// How often a write looks whether anything moved, in one [`Patience::silence`].
///
/// Elsewhere than on Windows a write that waits says too little: with room for
/// a part it takes that, waits its whole limit for the rest and then answers
/// with the part, as if that had just gone. So each waits for a short time only,
/// and the silence is counted here. A server that stops is thus given up at most
/// a few looks late.
///
/// On Windows a write waits until all of it is taken, and the connection is of
/// no use once its limit has passed: it has the whole silence at once.
const LOOKS: u32 = if cfg!(windows) { 1 } else { 20 };

struct OwnStream {
    socket: Arc<Socket>,
    buffers: LazyBuffers,
    /// Never kept for another request: see [`Dial::is_apart`].
    apart: bool,
    deadline: Option<Instant>,
    silence: Duration,
    connecting: Connecting,
    /// Kept from an earlier request, and not yet used by the next.
    from_pool: bool,
    /// Given up for its silence. It is not waited for again: `rustls` tries a
    /// failed write a second time and says nothing of the first.
    silent: bool,
    /// The socket's own limits, as last set.
    read_limit: Option<Duration>,
    write_limit: Option<Duration>,
}

impl OwnStream {
    /// How long the next step may wait, and what it is called if that passes.
    /// `quiet` is how long nothing has moved already.
    fn wait(&mut self, asked: NextTimeout, quiet: Duration) -> Result<(Duration, Missed), Error> {
        let until = match self.deadline.or(UNTIL.with_borrow(|at| *at)) {
            Some(at) => Some(Until {
                at,
                missed: Missed::Deadline,
            }),
            None => self.connecting.until(),
        };
        let (left, missed) = match until {
            Some(until) => (until.left()?, until.missed),
            None => {
                let missed = Missed::Silence(self.silence);
                self.silent |= quiet >= self.silence;
                if self.silent {
                    return Err(missed.into());
                }
                (self.silence - quiet, missed)
            }
        };
        // `ureq`'s wait for a `100 Continue`.
        Ok(match asked.not_zero() {
            Some(span) if *span < left => (*span, Missed::Asked(asked.reason)),
            _ => (left, missed),
        })
    }

    /// The error for a wait that ran out.
    fn missed(&mut self, missed: Missed) -> Error {
        self.silent |= matches!(missed, Missed::Silence(_));
        missed.into()
    }
}

/// Set a limit of the socket, unless it is `last`.
fn limit(
    last: &mut Option<Duration>,
    wait: Duration,
    set: impl FnOnce(Option<Duration>) -> io::Result<()>,
) -> io::Result<()> {
    if *last == Some(wait) {
        return Ok(());
    }
    match set(Some(wait)) {
        Ok(()) => *last = Some(wait),
        // macOS refuses once the server has closed the connection. What it sent
        // before can still be read, without any wait.
        Err(e) if cfg!(target_vendor = "apple") && e.kind() == io::ErrorKind::InvalidInput => {}
        Err(e) => return Err(e),
    }
    Ok(())
}

impl Transport for OwnStream {
    fn buffers(&mut self) -> &mut dyn Buffers {
        &mut self.buffers
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), Error> {
        if self.from_pool {
            // A request begins by sending its head, on the thread that asks.
            self.socket.used_by(&current()?.interrupt)?;
            self.from_pool = false;
        }
        let at_once = match self.deadline {
            Some(_) => WRITE_AT_ONCE,
            None => usize::MAX,
        };
        let mut sent = 0;
        let mut moved = Instant::now();
        while sent < amount {
            let (mut wait, missed) = self.wait(timeout, moved.elapsed())?;
            let looks = matches!(missed, Missed::Silence(_)) && LOOKS > 1;
            if looks {
                wait = wait.min(self.silence / LOOKS);
            }
            let mut stream = &self.socket.stream;
            limit(&mut self.write_limit, wait, |w| stream.set_write_timeout(w))?;
            let end = amount.min(sent.saturating_add(at_once));
            match stream.write(&self.buffers.output()[sent..end]) {
                Ok(0) => return Err(io::Error::from(io::ErrorKind::WriteZero).into()),
                Ok(n) => {
                    sent += n;
                    moved = Instant::now();
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) if is_timeout(&e) && looks => {}
                Err(e) if is_timeout(&e) => return Err(self.missed(missed)),
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, Error> {
        let began = Instant::now();
        let mut interrupted = false;
        loop {
            let quiet = if interrupted {
                began.elapsed()
            } else {
                Duration::ZERO
            };
            let (wait, missed) = self.wait(timeout, quiet)?;
            let mut stream = &self.socket.stream;
            limit(&mut self.read_limit, wait, |w| stream.set_read_timeout(w))?;
            match stream.read(self.buffers.input_append_buf()) {
                Ok(n) => {
                    self.buffers.input_appended(n);
                    return Ok(n > 0);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => interrupted = true,
                Err(e) if is_timeout(&e) => return Err(self.missed(missed)),
                Err(e) => return Err(e.into()),
            }
        }
    }

    /// Asked when a request is done with the connection, and before the next
    /// takes it.
    fn is_open(&mut self) -> bool {
        if self.apart || self.silent {
            return false;
        }
        self.socket.next_user();
        self.from_pool = true;
        is_idle(&self.socket.stream).unwrap_or(false)
    }
}

/// Whether `stream` is open with nothing to read: what came unasked would be
/// taken for the next answer.
fn is_idle(mut stream: &TcpStream) -> io::Result<bool> {
    stream.set_nonblocking(true)?;
    let nothing = matches!(stream.read(&mut [0]), Err(e) if e.kind() == io::ErrorKind::WouldBlock);
    stream.set_nonblocking(false)?;
    Ok(nothing)
}

impl fmt::Debug for OwnStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OwnStream").finish_non_exhaustive()
    }
}
