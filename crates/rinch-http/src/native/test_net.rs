//! Names and public addresses for the unit tests, which run on a machine of
//! their own: a name answers what a test wrote down for it, and a connection to
//! a public address goes to a server of the test.
//!
//! It stands below the address check, which sees the public address, and exists
//! only in this crate's own unit tests: an app's build of it, a debug build or
//! one of the app's tests included, has none of this.

use std::collections::{HashMap, VecDeque};
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::Duration;

use super::dial::Lookup;
use super::times::Patience;

/// The tests run at once, and a request may run on any thread: each test has
/// names and addresses no other uses.
#[derive(Default)]
struct Net {
    names: HashMap<String, VecDeque<Vec<SocketAddr>>>,
    stuck: Vec<String>,
    routes: HashMap<SocketAddr, SocketAddr>,
    sources: HashMap<SocketAddr, Result<IpAddr, io::ErrorKind>>,
    dialled: Vec<SocketAddr>,
    silent: Vec<SocketAddr>,
    patience: HashMap<String, Patience>,
}

static NET: LazyLock<Mutex<Net>> = LazyLock::new(Mutex::default);

fn net() -> MutexGuard<'static, Net> {
    NET.lock().unwrap_or_else(|e| e.into_inner())
}

/// `name` (with its port) answers with each of `answers` in turn, and with
/// nothing after the last.
pub(super) fn name(name: &str, answers: &[&[SocketAddr]]) {
    let answers = answers.iter().map(|a| a.to_vec()).collect();
    net().names.insert(name.into(), answers);
}

/// The lookup of `name` takes a minute.
pub(super) fn stuck_name(name: &str) {
    net().stuck.push(name.into());
}

/// How many answers `name` has left.
pub(super) fn answers_left(name: &str) -> usize {
    net().names[name].len()
}

/// A connection to `public` goes to `server`.
pub(super) fn public_server(public: SocketAddr, server: SocketAddr) {
    net().routes.insert(public, server);
}

/// This machine reaches `target` from `source`, or knows no way to it.
pub(super) fn reached_from(target: SocketAddr, source: Option<IpAddr>) {
    let source = source.ok_or(io::ErrorKind::NetworkUnreachable);
    net().sources.insert(target, source);
}

/// The system does not say from where it reaches `target`.
pub(super) fn no_answer_from(target: SocketAddr) {
    net()
        .sources
        .insert(target, Err(io::ErrorKind::PermissionDenied));
}

/// A machine behind a router, unless the test said otherwise. A target on this
/// machine is left to the system.
pub(super) fn source(target: &SocketAddr) -> Option<io::Result<IpAddr>> {
    if target.ip().is_loopback() {
        return None;
    }
    Some(match net().sources.get(target) {
        Some(source) => source.map_err(io::Error::from),
        None => Ok(IpAddr::from([192, 168, 1, 2])),
    })
}

/// Nothing answers a connection to `address`.
pub(super) fn silent(address: SocketAddr) {
    net().silent.push(address);
}

/// A request to `authority`, wherever a redirect takes it, has `patience`.
pub(super) fn set_patience(authority: &str, patience: Patience) {
    net().patience.insert(authority.into(), patience);
}

pub(super) fn patience(url: &str) -> Option<Patience> {
    let authority = url.split('/').nth(2)?;
    net().patience.get(authority).copied()
}

/// How often a connection to `address` was begun.
pub(super) fn dialled(address: SocketAddr) -> usize {
    net().dialled.iter().filter(|a| **a == address).count()
}

/// Every address with `port` that a connection was begun to.
pub(super) fn dialled_at_port(port: u16) -> Vec<SocketAddr> {
    let net = net();
    let at_port = net.dialled.iter().filter(|a| a.port() == port);
    at_port.copied().collect()
}

pub(super) fn lookup(host_and_port: &str) -> Option<Lookup> {
    let mut net = net();
    if net.stuck.iter().any(|name| name == host_and_port) {
        return Some(Box::new(|| {
            std::thread::sleep(Duration::from_secs(60));
            Ok(Vec::new())
        }));
    }
    let answers = net.names.get_mut(host_and_port)?;
    let answer = answers.pop_front().unwrap_or_default();
    Some(Box::new(move || Ok(answer)))
}

/// Where a connection to `address` really goes. One that is neither this
/// machine nor a test's is refused, so nothing leaves it. A silent one takes
/// `wait`.
pub(super) fn route(address: SocketAddr, wait: Duration) -> io::Result<SocketAddr> {
    let mut net = net();
    net.dialled.push(address);
    if net.silent.contains(&address) {
        drop(net);
        std::thread::sleep(wait);
        return Err(io::ErrorKind::TimedOut.into());
    }
    match net.routes.get(&address) {
        Some(server) => Ok(*server),
        None if address.ip().is_loopback() => Ok(address),
        None => Err(io::ErrorKind::ConnectionRefused.into()),
    }
}
