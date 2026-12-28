use super::*;

#[track_caller]
fn check(public: bool, addresses: &[&str]) {
    for address in addresses {
        let ip: IpAddr = address.parse().unwrap();
        assert_eq!(is_public(ip), public, "{address}");
    }
}

/// The first and last address of every refused IPv4 range.
#[test]
fn ipv4_refused_ranges() {
    check(
        false,
        &[
            "0.0.0.0",
            "0.255.255.255",
            "10.0.0.0",
            "10.255.255.255",
            "100.64.0.0",
            "100.127.255.255",
            "100.100.100.200",
            "127.0.0.0",
            "127.0.0.1",
            "127.255.255.255",
            "169.254.0.0",
            "169.254.169.254",
            "169.254.255.255",
            "172.16.0.0",
            "172.31.255.255",
            "192.0.0.0",
            "192.0.0.192",
            "192.0.0.255",
            "192.0.2.0",
            "192.0.2.255",
            "192.88.99.0",
            "192.88.99.255",
            "192.168.0.0",
            "192.168.255.255",
            "198.18.0.0",
            "198.19.255.255",
            "198.51.100.0",
            "198.51.100.255",
            "203.0.113.0",
            "203.0.113.255",
            "224.0.0.0",
            "239.255.255.255",
            "240.0.0.0",
            "255.255.255.255",
            "168.63.129.16",
        ],
    );
}

/// The addresses on either side of them.
#[test]
fn ipv4_neighbours_are_public() {
    check(
        true,
        &[
            "1.0.0.0",
            "9.255.255.255",
            "11.0.0.0",
            "100.63.255.255",
            "100.128.0.0",
            "126.255.255.255",
            "128.0.0.0",
            "169.253.255.255",
            "169.255.0.0",
            "172.15.255.255",
            "172.32.0.0",
            "191.255.255.255",
            "192.0.1.0",
            "192.0.1.255",
            "192.0.3.0",
            "192.88.98.255",
            "192.88.100.0",
            "192.167.255.255",
            "192.169.0.0",
            "198.17.255.255",
            "198.20.0.0",
            "198.51.99.255",
            "198.51.101.0",
            "203.0.112.255",
            "203.0.114.0",
            "223.255.255.255",
            "168.63.129.15",
            "168.63.129.17",
        ],
    );
}

#[test]
fn ipv6_refused_ranges() {
    check(
        false,
        &[
            "::",
            "::1",
            // IPv4-compatible, whatever is inside.
            "::7f00:1",
            "::8.8.8.8",
            // An IPv4 address behind the wrong prefix.
            "::fffe:8.8.8.8",
            "::ffff:0:8.8.8.8",
            // NAT64 for local use, and what is beside the well-known prefix.
            "64:ff9b:1::",
            "64:ff9b:1::8.8.8.8",
            "64:ff9b:1:ffff:ffff:ffff:ffff:ffff",
            "64:ff9b:0:0:0:1:8.8.8.8",
            "64:ff9a::8.8.8.8",
            "100::",
            "1fff:ffff:ffff:ffff:ffff:ffff:ffff:ffff",
            // Protocol assignments, with Teredo at its start.
            "2001::",
            "2001:0:808:808::",
            "2001:2::",
            "2001:10::",
            "2001:20::",
            "2001:1ff:ffff:ffff:ffff:ffff:ffff:ffff",
            "2001:db8::",
            "2001:db8:ffff:ffff:ffff:ffff:ffff:ffff",
            // 6to4, around a private and a public address.
            "2002::",
            "2002:7f00:1::",
            "2002:808:808::",
            "2002:ffff:ffff:ffff:ffff:ffff:ffff:ffff",
            "3fff::",
            "3fff:fff:ffff:ffff:ffff:ffff:ffff:ffff",
            "4000::",
            "5f00::",
            "fc00::",
            "fd00:ec2::254",
            "fdff:ffff:ffff:ffff:ffff:ffff:ffff:ffff",
            "fe80::",
            "fe80::a9fe:a9fe",
            "febf:ffff:ffff:ffff:ffff:ffff:ffff:ffff",
            "fec0::",
            "feff:ffff:ffff:ffff:ffff:ffff:ffff:ffff",
            "ff00::",
            "ff02::1",
            "ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff",
        ],
    );
}

#[test]
fn ipv6_neighbours_are_public() {
    check(
        true,
        &[
            "2000::",
            "2000:ffff:ffff:ffff:ffff:ffff:ffff:ffff",
            "2001:200::",
            "2001:db7:ffff:ffff:ffff:ffff:ffff:ffff",
            "2001:db9::",
            "2001:ffff:ffff:ffff:ffff:ffff:ffff:ffff",
            "2003::",
            "2606:4700:4700::1111",
            "3ffe:ffff:ffff:ffff:ffff:ffff:ffff:ffff",
            "3fff:1000::",
            "3fff:ffff:ffff:ffff:ffff:ffff:ffff:ffff",
        ],
    );
}

/// The two forms judged by the IPv4 address inside, for every IPv4 case.
#[test]
fn an_ipv4_address_inside_an_ipv6_one_is_judged_as_itself() {
    for (public, v4) in [
        (false, "0.0.0.0"),
        (false, "10.0.0.1"),
        (false, "100.64.0.1"),
        (false, "127.0.0.1"),
        (false, "169.254.169.254"),
        (false, "172.16.0.1"),
        (false, "192.168.1.1"),
        (false, "255.255.255.255"),
        (true, "8.8.8.8"),
        (true, "172.32.0.0"),
    ] {
        check(
            public,
            &[v4, &format!("::ffff:{v4}"), &format!("64:ff9b::{v4}")],
        );
    }
}

/// Both forms of an ISATAP address, under a public prefix.
#[test]
fn an_isatap_address_is_refused_for_a_refused_ipv4_address() {
    check(
        false,
        &[
            "2606:4700::5efe:10.0.0.5",
            "2606:4700::200:5efe:10.0.0.5",
            "2606:4700::5efe:127.0.0.1",
        ],
    );
    check(
        true,
        &[
            "2606:4700::5efe:8.8.8.8",
            "2606:4700::200:5efe:8.8.8.8",
            // Not ISATAP: a bit beside each of its two words.
            "2606:4700::100:5efe:10.0.0.5",
            "2606:4700::5eff:10.0.0.5",
        ],
    );
}

#[test]
fn nearby_is_this_machine_or_its_ipv6_network() {
    for (nearby, target, source) in [
        (true, "8.8.8.8", "8.8.8.8"),
        (false, "8.8.8.8", "8.8.8.9"),
        (false, "8.8.8.8", "192.168.1.2"),
        (true, "::ffff:8.8.8.8", "8.8.8.8"),
        (true, "8.8.8.8", "::ffff:8.8.8.8"),
        // Two IPv4 addresses do not share a network for being written as IPv6.
        (false, "::ffff:8.8.8.8", "::ffff:8.8.8.9"),
        (true, "2606:4700:1:2::1", "2606:4700:1:2::1"),
        (true, "2606:4700:1:2::", "2606:4700:1:2:ffff:ffff:ffff:ffff"),
        (true, "2606:4700:1:2:ffff:ffff:ffff:ffff", "2606:4700:1:2::"),
        (
            false,
            "2606:4700:1:3::",
            "2606:4700:1:2:ffff:ffff:ffff:ffff",
        ),
        (
            false,
            "2606:4700:1:1:ffff:ffff:ffff:ffff",
            "2606:4700:1:2::",
        ),
        (false, "2606:4700:1:2::1", "fd00::1"),
        (false, "2606:4700:1:2::1", "8.8.8.8"),
        (false, "8.8.8.8", "2606:4700:1:2::1"),
        // This machine's IPv4 address inside an IPv6 one.
        (true, "64:ff9b::8.8.8.8", "8.8.8.8"),
        (true, "64:ff9b::8.8.8.8", "::ffff:8.8.8.8"),
        (false, "64:ff9b::8.8.8.8", "8.8.8.9"),
        (false, "64:ff9b::8.8.8.8", "2606:4700:1:2::1"),
        (true, "2606:4700:1:2:0:5efe:8.8.8.8", "8.8.8.8"),
        (true, "2606:4700:1:2:200:5efe:8.8.8.8", "8.8.8.8"),
        (false, "2606:4700:1:2:0:5efe:8.8.8.8", "8.8.8.9"),
        (true, "2606:4700:1:2:0:5efe:8.8.8.8", "2606:4700:1:2::1"),
        // Nothing is embedded in any other.
        (false, "2606:4700:1:2::8.8.8.8", "8.8.8.8"),
        // Answers that say nothing, or that it stays here.
        (true, "8.8.8.8", "0.0.0.0"),
        (true, "8.8.8.8", "127.0.0.1"),
        (true, "8.8.8.8", "127.1.2.3"),
        (true, "2606:4700:1:2::1", "::"),
        (true, "2606:4700:1:2::1", "::1"),
        (true, "2606:4700:1:2::1", "::ffff:127.0.0.1"),
    ] {
        let [t, s] = [target, source].map(|a| a.parse().unwrap());
        assert_eq!(is_nearby(t, s), nearby, "{target} from {source}");
    }
}

#[test]
fn literal_hosts() {
    for refused in [
        "127.0.0.1",
        "10.0.0.1",
        "[::1]",
        "[::ffff:7f00:1]",
        "[fe80::1]",
        "localhost",
        "LOCALHOST",
        "localhost.",
        "app.localhost",
        "app.localhost.",
    ] {
        assert!(is_refused_literal(refused), "{refused}");
    }
    for allowed in [
        "8.8.8.8",
        "[2606:4700:4700::1111]",
        "example.com",
        "localhost.example.com",
        "notlocalhost",
        // A name that leads to a private address: a browser does not say.
        "printer.local",
        "",
    ] {
        assert!(!is_refused_literal(allowed), "{allowed}");
    }
}
