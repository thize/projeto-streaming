//! Local-only address policy shared by discovery and native viewers.
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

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

pub fn bind_for(remote: SocketAddr) -> SocketAddr {
    match remote {
        SocketAddr::V4(_) => (Ipv4Addr::UNSPECIFIED, 0).into(),
        SocketAddr::V6(_) => (Ipv6Addr::UNSPECIFIED, 0).into(),
    }
}

pub fn destination(raw: &str) -> Option<SocketAddr> {
    let addr = raw
        .parse::<IpAddr>()
        .map(|ip| SocketAddr::new(ip, 4343))
        .or_else(|_| raw.parse::<SocketAddr>())
        .ok()?;
    (addr.port() != 0 && local(addr)).then_some(addr)
}

#[test]
fn address_scope_and_ports() {
    for host in [
        "fd12:3456::1",
        "fc00::1",
        "::1",
        "127.0.0.1",
        "10.0.2.2",
        "100.64.0.1",
        "100.127.255.254",
    ] {
        let addr = destination(host).unwrap();
        assert_eq!(addr.port(), 4343);
        assert_eq!(addr.is_ipv6(), bind_for(addr).is_ipv6());
        assert_eq!(destination(&addr.to_string()), Some(addr));
    }
    assert_eq!(destination("[fd12::1]:4567").unwrap().port(), 4567);
    for host in [
        "::",
        "ff02::1",
        "fe80::1",
        "2001:db8::1",
        "::ffff:127.0.0.1",
        "[::1]:0",
        "[::1]:65536",
        "0.0.0.0",
        "100.128.0.1",
        "8.8.8.8",
        "example.org",
    ] {
        assert!(destination(host).is_none(), "{host}");
    }
}
