//! Which addresses [`Request::public_addresses_only`](crate::Request::public_addresses_only)
//! allows.
//!
//! This is a security boundary: it decides what content the app did not write
//! can reach on the user's own network. So it allows what is known to be public
//! and refuses the rest, rather than the other way round.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Whether `ip` is an address on the public internet.
///
/// A global address *inside* the user's network (most IPv6 hosts have one)
/// looks like any other; [`is_nearby`] finds the nearest of them.
pub(crate) fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_public_v4(ip),
        IpAddr::V6(ip) => is_public_v6(ip),
    }
}

/// IPv4 has no block set aside for global unicast, so this refuses what the IANA
/// special-purpose registry lists, but for three blocks it calls globally
/// reachable (192.31.196.0/24, 192.52.193.0/24 and 192.175.48.0/24). The few
/// global addresses in 192.0.0.0/24 serve network equipment, not web servers.
fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    let refused = matches!(
        (a, b, c),
        (0, ..)                       // "this network", with the unspecified address
            | (10, ..)                // private
            | (100, 64..=127, _)      // shared by a provider's customers
            | (127, ..)               // loopback
            | (169, 254, _)           // link-local, with the clouds' metadata service
            | (172, 16..=31, _)       // private
            | (192, 0, 0)             // protocol assignments
            | (192, 0, 2)             // documentation
            | (192, 88, 99)           // 6to4 relays, withdrawn
            | (192, 168, _)           // private
            | (198, 18..=19, _)       // benchmarking
            | (198, 51, 100)          // documentation
            | (203, 0, 113)           // documentation
            | (224..=255, ..) // multicast, reserved, broadcast
    );
    // Azure's metadata and DNS service: in a public block, but answered by the
    // virtual machine's own host and by nothing on the internet.
    !refused && ip != Ipv4Addr::new(168, 63, 129, 16)
}

/// Global unicast is 2000::/3; everything outside it is refused: loopback,
/// unspecified, link-local, site-local, unique-local, multicast,
/// IPv4-compatible and the local-use NAT64 block 64:ff9b:1::/48 among it. Two
/// forms outside it stand for an IPv4 address and are judged by that one.
fn is_public_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_public_v4(v4);
    }
    let s = ip.segments();
    if is_nat64(ip) {
        return is_public_v4(last_half(ip));
    }
    let refused = matches!(
        (s[0], s[1]),
        (0x2001, 0x0000..=0x01ff)     // protocol assignments: Teredo, benchmarking, ORCHID
            | (0x2001, 0x0db8)        // documentation
            | (0x2002, _)             // 6to4, which carries an IPv4 address
            | (0x3fff, 0x0000..=0x0fff) // documentation
    );
    let isatap_to_refused = is_isatap(ip) && !is_public_v4(last_half(ip));
    s[0] & 0xe000 == 0x2000 && !refused && !isatap_to_refused
}

/// NAT64's well-known prefix (RFC 6052): how an IPv6-only network with DNS64
/// names every IPv4 server.
fn is_nat64(ip: Ipv6Addr) -> bool {
    ip.segments()[..6] == [0x64, 0xff9b, 0, 0, 0, 0]
}

/// ISATAP carries IPv6 to the IPv4 address at the end of the address
/// (`…:0:5efe:a.b.c.d`, or `…:200:5efe:…`), under any prefix.
fn is_isatap(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    s[4] & !0x0200 == 0 && s[5] == 0x5efe
}

/// The last 32 bits, where these forms carry an IPv4 address.
fn last_half(ip: Ipv6Addr) -> Ipv4Addr {
    let [.., a, b, c, d] = ip.octets();
    Ipv4Addr::new(a, b, c, d)
}

/// The IPv4 address a packet to `ip` ends up at, in every form [`is_public`]
/// allows: mapped, NAT64 and ISATAP. (6to4 and Teredo are refused whole.)
#[cfg(any(not(target_arch = "wasm32"), test))]
pub(crate) fn ipv4_inside(ip: IpAddr) -> Option<Ipv4Addr> {
    match ip {
        IpAddr::V4(_) => None,
        IpAddr::V6(ip) if is_nat64(ip) || is_isatap(ip) => Some(last_half(ip)),
        IpAddr::V6(ip) => ip.to_ipv4_mapped(),
    }
}

/// Whether `target`, a public address, is this machine or next to it.
///
/// `source` is the address the system sends from to reach `target`, or to reach
/// the [`ipv4_inside`] it. For an address of this machine that is the address
/// itself. In IPv6 every device of a home has a public address, and those on one
/// network share their first 64 bits.
///
/// A source that is loopback stays on this machine, and an unspecified one says
/// nothing: both count as near.
#[cfg(any(not(target_arch = "wasm32"), test))]
pub(crate) fn is_nearby(target: IpAddr, source: IpAddr) -> bool {
    let (target, source) = (target.to_canonical(), source.to_canonical());
    if source.is_unspecified() || source.is_loopback() {
        return true;
    }
    match (target, source) {
        (IpAddr::V6(target), IpAddr::V6(source)) => {
            target.segments()[..4] == source.segments()[..4]
        }
        (target, source) => target == source || ipv4_inside(target).is_some_and(|v4| v4 == source),
    }
}

/// Whether the host of a URL, as a browser's URL parser writes it, names an
/// address that is not public. A browser says no more than this: the address a
/// name leads to is not told to the page.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn is_refused_literal(hostname: &str) -> bool {
    let v6 = hostname
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'));
    if let Ok(ip) = v6.unwrap_or(hostname).parse::<IpAddr>() {
        return !is_public(ip);
    }
    let name = hostname.strip_suffix('.').unwrap_or(hostname);
    let last = name.rsplit('.').next().unwrap_or(name);
    last.eq_ignore_ascii_case("localhost")
}

#[cfg(test)]
mod tests;
