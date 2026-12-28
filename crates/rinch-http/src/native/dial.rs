//! How the agent opens its connections: as `ureq` does by itself, unless the
//! request running on this thread has a time limit or may reach public
//! addresses only.
//!
//! Such a request gets a TCP connection of its own ([`LimitedTcp`]):
//!
//! - The address check stands right before the connect, on the very address
//!   connected to. A name is looked up once and never again in between, so no
//!   second answer can differ, and every way to a connection passes here: each
//!   redirect, each address of a name. A public address of this machine, or of
//!   its own IPv6 network, is refused there too.
//! - Each read and write waits until the request's deadline at the latest.
//!   `ureq` hands down a *span*, which TLS applies to every one of its reads: a
//!   handshake dripped byte by byte would never time out.
//! - Dropping a streamed request ends its wait ([`Interrupt`]): a time limit may
//!   be a long one. Only a connect in progress goes on, for as long as the
//!   system tries (about two minutes on Linux) or until the deadline.
//! - It is never put in the agent's pool, and the request takes none from it
//!   (`limited.rs` asks for that): a pooled connection was made with no check.

use std::cell::RefCell;
use std::fmt;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{
    Buffers, ChainedConnector, ConnectProxyConnector, ConnectionDetails, Connector,
    DefaultConnector, Either, LazyBuffers, NextTimeout, RustlsConnector, Transport,
};
use ureq::{Error, ProxyProtocol, Timeout};

use super::interrupt::{GivenUp, Interrupt};
use crate::address::{ipv4_inside, is_nearby, is_public};

/// How the request running on this thread connects.
#[derive(Clone)]
pub(super) enum Dial {
    /// As `ureq` does, pool and all.
    Ordinary,
    Limited {
        deadline: Instant,
        public_only: bool,
        interrupt: Interrupt,
    },
}

thread_local! {
    /// Set around `Agent::run`, which resolves and connects on the thread that
    /// calls it.
    static DIAL: RefCell<Option<Dial>> = const { RefCell::new(None) };
}

/// Run `f`, whose requests connect as `dial` says.
pub(super) fn dialling<T>(dial: Dial, f: impl FnOnce() -> T) -> T {
    struct Restore(Option<Dial>);
    impl Drop for Restore {
        fn drop(&mut self) {
            DIAL.set(self.0.take());
        }
    }
    let _restore = Restore(DIAL.replace(Some(dial)));
    f()
}

fn current() -> Option<Dial> {
    DIAL.with_borrow(Clone::clone)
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

fn timed_out() -> Error {
    Error::Timeout(Timeout::Global)
}

/// What is left until `deadline`: an error once nothing is.
fn left_until(deadline: Instant) -> Result<Duration, Error> {
    match deadline.saturating_duration_since(Instant::now()) {
        Duration::ZERO => Err(timed_out()),
        left => Ok(left),
    }
}

// --- names ----------------------------------------------------------------

#[derive(Debug, Default)]
pub(super) struct Names(DefaultResolver);

impl Resolver for Names {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, Error> {
        let Some(Dial::Limited {
            deadline,
            interrupt,
            ..
        }) = current()
        else {
            return self.0.resolve(uri, config, timeout);
        };
        let host_and_port = uri
            .scheme()
            .zip(uri.authority())
            .and_then(|(scheme, authority)| DefaultResolver::host_and_port(scheme, authority))
            .ok_or_else(|| Error::BadUri(format!("{uri} has no host to connect to")))?;
        let mut found = self.empty();
        let answers = lookup_until(deadline, &interrupt, lookup(host_and_port))?;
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
    deadline: Instant,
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
    let answer = rx
        .recv_timeout(left_until(deadline)?)
        .map_err(|_| timed_out())?;
    Ok(answer.ok_or(GivenUp)??)
}

// --- connections ----------------------------------------------------------

/// `ureq`'s own chain (its `DefaultConnector`, without SOCKS, which this crate
/// does not enable) with [`LimitedTcp`] in place of its TCP connections.
type Limited = ChainedConnector<
    (),
    ChainedConnector<(), ChainedConnector<(), (), ConnectProxyConnector>, LimitedTcp>,
    RustlsConnector,
>;

#[derive(Debug)]
pub(super) struct Connections {
    ordinary: DefaultConnector,
    limited: Limited,
}

impl Default for Connections {
    fn default() -> Self {
        Self {
            ordinary: DefaultConnector::default(),
            limited:
                ().chain(ConnectProxyConnector::default())
                    .chain(LimitedTcp)
                    .chain(RustlsConnector::default()),
        }
    }
}

impl Connector for Connections {
    type Out = Box<dyn Transport>;

    fn connect(
        &self,
        details: &ConnectionDetails,
        chained: Option<()>,
    ) -> Result<Option<Self::Out>, Error> {
        match current() {
            Some(Dial::Limited { public_only, .. }) => {
                // The check would see the proxy's address, not the server's.
                if public_only && details.config.proxy().is_some() {
                    return Err(proxy_error("a proxy hides which address is reached"));
                }
                let made = self.limited.connect(details, chained)?;
                Ok(made.map(|transport| Box::new(transport) as Self::Out))
            }
            Some(Dial::Ordinary) => self.ordinary.connect(details, chained),
            // Only a request with options has a configuration of its own. Its
            // limits are lost: refuse, rather than connect without them.
            None if details.request_level => Err(Error::ConnectionFailed),
            None => self.ordinary.connect(details, chained),
        }
    }
}

#[derive(Debug)]
struct LimitedTcp;

impl<In: Transport> Connector<In> for LimitedTcp {
    type Out = Either<In, LimitedStream>;

    fn connect(
        &self,
        details: &ConnectionDetails,
        chained: Option<In>,
    ) -> Result<Option<Self::Out>, Error> {
        // A connection through an HTTP proxy, itself made here.
        if let Some(through_proxy) = chained {
            return Ok(Some(Either::A(through_proxy)));
        }
        let Some(Dial::Limited {
            deadline,
            public_only,
            interrupt,
        }) = current()
        else {
            return Err(Error::ConnectionFailed);
        };
        if let Some(proxy) = details.config.proxy()
            && !matches!(proxy.protocol(), ProxyProtocol::Http | ProxyProtocol::Https)
            && !proxy.is_no_proxy(details.uri)
        {
            return Err(proxy_error("a SOCKS proxy is not supported"));
        }
        // `ureq` gives connecting a part of the time when the caller set none.
        let until = match details.timeout.not_zero() {
            Some(span) if left_until(deadline)? > *span => Instant::now() + *span,
            _ => deadline,
        };
        let stream = Arc::new(connect(&details.addrs, until, public_only, &interrupt)?);
        // Weak: the connection must close with the request, not with this.
        let socket = Arc::downgrade(&stream);
        interrupt.on_give_up(move || {
            if let Some(socket) = socket.upgrade() {
                let _ = socket.shutdown(Shutdown::Both);
            }
        })?;
        if details.config.no_delay() {
            stream.set_nodelay(true)?;
        }
        Ok(Some(Either::B(LimitedStream {
            stream,
            buffers: LazyBuffers::new(
                details.config.input_buffer_size(),
                details.config.output_buffer_size(),
            ),
            deadline,
        })))
    }
}

/// Connect to the first address that answers. With `public_only` the others
/// are passed over, never connected to, and it is an error if none is left.
fn connect(
    addresses: &[SocketAddr],
    until: Instant,
    public_only: bool,
    interrupt: &Interrupt,
) -> Result<TcpStream, Error> {
    let mut failed = if public_only && !addresses.is_empty() {
        Error::Other(Box::new(NotPublic))
    } else {
        Error::HostNotFound
    };
    for address in addresses {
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
        match connect_one(address, left_until(until)?) {
            Ok(stream) => return Ok(stream),
            Err(e) => {
                left_until(until)?;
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
    let address = &super::test_net::route(*address)?;
    TcpStream::connect_timeout(address, wait)
}

fn is_timeout(e: &io::Error) -> bool {
    // A socket's own time limit is `WouldBlock` on Unix.
    matches!(
        e.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
    )
}

/// The most one write hands over. Where the system waits once for each part of
/// a large write, a reader taking a little at a time would stretch the limit:
/// this is the size below which macOS and the BSDs do not split one.
const WRITE_AT_ONCE: usize = if cfg!(any(windows, target_os = "linux", target_os = "android")) {
    usize::MAX
} else {
    2048
};

struct LimitedStream {
    stream: Arc<TcpStream>,
    buffers: LazyBuffers,
    deadline: Instant,
}

impl LimitedStream {
    /// How long the next step may wait: until the deadline, or for the shorter
    /// span `ureq` asks for (its wait for a `100 Continue`).
    fn wait(&self, asked: NextTimeout) -> Result<Duration, Error> {
        let left = left_until(self.deadline)?;
        Ok(asked.not_zero().map_or(left, |span| left.min(*span)))
    }
}

impl Transport for LimitedStream {
    fn buffers(&mut self) -> &mut dyn Buffers {
        &mut self.buffers
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), Error> {
        let mut sent = 0;
        while sent < amount {
            self.stream.set_write_timeout(Some(self.wait(timeout)?))?;
            let end = amount.min(sent.saturating_add(WRITE_AT_ONCE));
            match (&*self.stream).write(&self.buffers.output()[sent..end]) {
                Ok(0) => return Err(io::Error::from(io::ErrorKind::WriteZero).into()),
                Ok(n) => sent += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) if is_timeout(&e) => return Err(Error::Timeout(timeout.reason)),
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, Error> {
        loop {
            self.stream.set_read_timeout(Some(self.wait(timeout)?))?;
            match (&*self.stream).read(self.buffers.input_append_buf()) {
                Ok(n) => {
                    self.buffers.input_appended(n);
                    return Ok(n > 0);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) if is_timeout(&e) => return Err(Error::Timeout(timeout.reason)),
                Err(e) => return Err(e.into()),
            }
        }
    }

    /// Never kept for another request, whose deadline is another.
    fn is_open(&mut self) -> bool {
        false
    }
}

impl fmt::Debug for LimitedStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LimitedStream").finish_non_exhaustive()
    }
}
