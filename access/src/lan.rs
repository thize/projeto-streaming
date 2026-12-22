//! Address scope policies shared by discovery, hosts, and native viewers.
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

/// True for private LAN, loopback, CGNAT/Tailscale (100.64.0.0/10), and IPv6 ULA/loopback.
/// Used for automatic local/Tailscale discovery and local interface filtering.
pub fn local(addr: SocketAddr) -> bool {
    match addr.ip() {
        IpAddr::V4(ip) => {
            ip.is_private()
                || ip.is_loopback()
                || (ip.octets()[0] == 100 && (64..128).contains(&ip.octets()[1]))
        }
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local(),
    }
}

/// True for any valid unicast peer IPv4 or IPv6 address (local, Tailscale, or public P2P),
/// rejecting unspecified, broadcast, multicast, link-local, and IPv4-mapped IPv6 addresses.
pub fn routable(addr: SocketAddr) -> bool {
    match addr.ip() {
        IpAddr::V4(ip) => {
            !ip.is_unspecified() && !ip.is_broadcast() && !ip.is_multicast() && !ip.is_link_local()
        }
        IpAddr::V6(ip) => {
            !ip.is_unspecified()
                && !ip.is_multicast()
                && !ip.is_unicast_link_local()
                && ip.to_ipv4_mapped().is_none()
        }
    }
}

pub fn bind_for(remote: SocketAddr) -> SocketAddr {
    match remote {
        SocketAddr::V4(_) => (Ipv4Addr::UNSPECIFIED, 0).into(),
        SocketAddr::V6(_) => (Ipv6Addr::UNSPECIFIED, 0).into(),
    }
}

pub fn destination(raw: &str) -> Option<SocketAddr> {
    let trimmed = raw.trim();
    let unbracketed = trimmed
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .filter(|s| s.contains(':'))
        .unwrap_or(trimmed);
    let addr = unbracketed
        .parse::<IpAddr>()
        .map(|ip| SocketAddr::new(ip, 4343))
        .or_else(|_| trimmed.parse::<SocketAddr>())
        .ok()?;
    (addr.port() != 0 && routable(addr)).then_some(addr)
}

#[test]
fn address_scope_and_ports() {
    for host in [
        "fd12:3456::1",
        "fc00::1",
        "::1",
        "2001:db8::1",
        "2804:14d:5c60::10",
        "[2804:14d:5c60::10]",
        "127.0.0.1",
        "10.0.2.2",
        "100.64.0.1",
        "100.127.255.254",
        "8.8.8.8",
        "203.0.113.42",
    ] {
        let addr = destination(host).unwrap();
        assert_eq!(addr.port(), 4343);
        assert_eq!(addr.is_ipv6(), bind_for(addr).is_ipv6());
        assert_eq!(destination(&addr.to_string()), Some(addr));
    }
    assert_eq!(destination("[fd12::1]:4567").unwrap().port(), 4567);
    assert_eq!(destination("203.0.113.42:4343").unwrap().port(), 4343);
    // `local` stays strict for automatic LAN/Tailscale discovery.
    assert!(local("192.168.1.10:4343".parse().unwrap()));
    assert!(local("100.110.60.42:4343".parse().unwrap()));
    assert!(!local("8.8.8.8:4343".parse().unwrap()));
    assert!(!local("[2001:db8::1]:4343".parse().unwrap()));
    for host in [
        "::",
        "ff02::1",
        "fe80::1",
        "::ffff:127.0.0.1",
        "[::1]:0",
        "[::1]:65536",
        "0.0.0.0",
        "169.254.1.1",
        "224.0.0.1",
        "255.255.255.255",
        "example.org",
    ] {
        assert!(destination(host).is_none(), "{host}");
    }
}
