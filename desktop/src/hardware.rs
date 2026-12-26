//! Hardware address of the network card, so that a paired client can wake this computer later.
use std::net::{IpAddr, SocketAddr, UdpSocket};

/// Address of the card that reaches `peer`. Virtual networks have none, so the card that reaches
/// the internet is the second choice.
pub fn address_for(peer: SocketAddr) -> Option<[u8; 6]> {
    [peer, SocketAddr::from(([192, 0, 2, 1], 9))]
        .into_iter()
        .filter_map(local_ip)
        .find_map(card)
        .filter(|mac| mac[0] & 1 == 0 && mac.iter().any(|b| *b != 0))
}

/// Connecting a UDP socket only picks the route. Nothing is sent.
fn local_ip(peer: SocketAddr) -> Option<IpAddr> {
    let socket = UdpSocket::bind(stream_access::lan::bind_for(peer)).ok()?;
    socket.connect(peer).ok()?;
    Some(socket.local_addr().ok()?.ip())
}

pub fn text(mac: [u8; 6]) -> String {
    mac.map(|b| format!("{b:02x}")).join(":")
}

#[cfg(windows)]
fn card(ip: IpAddr) -> Option<[u8; 6]> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
        GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows_sys::Win32::Networking::WinSock::{
        AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6,
    };
    // The list is made of structures that need the alignment of a pointer.
    let mut list = vec![0u64; 8192];
    let mut size = (list.len() * 8) as u32;
    // SAFETY: `size` is the size of the buffer, which outlives every pointer read below.
    unsafe {
        let first = list.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
        if GetAdaptersAddresses(
            u32::from(AF_UNSPEC),
            flags,
            std::ptr::null(),
            first,
            &raw mut size,
        ) != 0
        {
            return None;
        }
        let mut next = first.cast_const();
        while let Some(adapter) = next.as_ref() {
            let mut unicast = adapter.FirstUnicastAddress.cast_const();
            while let Some(entry) = unicast.as_ref() {
                let address = entry.Address.lpSockaddr;
                let own = match address.as_ref().map(|a| a.sa_family) {
                    Some(AF_INET) => Some(IpAddr::from(
                        (*address.cast::<SOCKADDR_IN>())
                            .sin_addr
                            .S_un
                            .S_addr
                            .to_ne_bytes(),
                    )),
                    Some(AF_INET6) => Some(IpAddr::from(
                        (*address.cast::<SOCKADDR_IN6>()).sin6_addr.u.Byte,
                    )),
                    _ => None,
                };
                if own == Some(ip) {
                    return (adapter.PhysicalAddressLength == 6)
                        .then(|| adapter.PhysicalAddress[..6].try_into().ok())
                        .flatten();
                }
                unicast = entry.Next;
            }
            next = adapter.Next;
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn card(ip: IpAddr) -> Option<[u8; 6]> {
    use std::ffi::CStr;
    let mut first = std::ptr::null_mut();
    // SAFETY: the list is only read before `freeifaddrs`, and each address is read as the family
    // it declares. `sdl_data` holds the name followed by the hardware address.
    unsafe {
        if libc::getifaddrs(&raw mut first) != 0 {
            return None;
        }
        let entries = || {
            std::iter::successors(first.cast_const().as_ref(), |entry| {
                entry.ifa_next.cast_const().as_ref()
            })
            .filter(|entry| !entry.ifa_addr.is_null())
        };
        let name = entries()
            .find(|entry| {
                let address = entry.ifa_addr;
                match i32::from((*address).sa_family) {
                    libc::AF_INET => {
                        let own = (*address.cast::<libc::sockaddr_in>()).sin_addr.s_addr;
                        ip == IpAddr::from(own.to_ne_bytes())
                    }
                    libc::AF_INET6 => {
                        ip == IpAddr::from(
                            (*address.cast::<libc::sockaddr_in6>()).sin6_addr.s6_addr,
                        )
                    }
                    _ => false,
                }
            })
            .map(|entry| CStr::from_ptr(entry.ifa_name));
        let mac = name.and_then(|name| {
            entries()
                .filter(|entry| {
                    i32::from((*entry.ifa_addr).sa_family) == libc::AF_LINK
                        && CStr::from_ptr(entry.ifa_name) == name
                })
                .find_map(|entry| {
                    let link = entry.ifa_addr.cast::<libc::sockaddr_dl>();
                    if (*link).sdl_alen != 6 {
                        return None;
                    }
                    let start = (&raw const (*link).sdl_data)
                        .cast::<u8>()
                        .add(usize::from((*link).sdl_nlen));
                    Some(std::array::from_fn(|i| *start.add(i)))
                })
        });
        libc::freeifaddrs(first);
        mac
    }
}

#[cfg(target_os = "linux")]
fn card(ip: IpAddr) -> Option<[u8; 6]> {
    use std::ffi::CStr;
    let name = unsafe {
        let mut first = std::ptr::null_mut();
        if libc::getifaddrs(&mut first) != 0 {
            return None;
        }
        let mut entry = first;
        let mut found = None;
        while let Some(current) = entry.as_ref() {
            let address = current.ifa_addr;
            if !address.is_null() {
                let own = match i32::from((*address).sa_family) {
                    libc::AF_INET => {
                        let raw = (*address.cast::<libc::sockaddr_in>()).sin_addr.s_addr;
                        Some(IpAddr::from(raw.to_ne_bytes()))
                    }
                    libc::AF_INET6 => Some(IpAddr::from(
                        (*address.cast::<libc::sockaddr_in6>()).sin6_addr.s6_addr,
                    )),
                    _ => None,
                };
                if own == Some(ip) {
                    found = CStr::from_ptr(current.ifa_name)
                        .to_str()
                        .ok()
                        .map(str::to_owned);
                    break;
                }
            }
            entry = current.ifa_next;
        }
        libc::freeifaddrs(first);
        found
    }?;
    parse_address(&std::fs::read_to_string(format!("/sys/class/net/{name}/address")).ok()?)
}

/// `aa:bb:cc:dd:ee:ff`, as sysfs writes it. Loopback and tunnels have no card to wake.
#[cfg(any(test, target_os = "linux"))]
fn parse_address(text: &str) -> Option<[u8; 6]> {
    let mut parts = text.trim().split(':');
    let mut mac = [0; 6];
    for byte in &mut mac {
        *byte = u8::from_str_radix(parts.next()?, 16).ok()?;
    }
    (parts.next().is_none() && mac != [0; 6] && mac[0] & 1 == 0).then_some(mac)
}

#[test]
fn a_sysfs_address_is_read() {
    assert_eq!(
        parse_address("02:ab:00:01:02:03\n"),
        Some([2, 0xab, 0, 1, 2, 3])
    );
    assert_eq!(parse_address("00:00:00:00:00:00"), None);
    assert_eq!(parse_address("02:ab:00"), None);
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn card(_ip: IpAddr) -> Option<[u8; 6]> {
    None
}

#[test]
fn the_card_address_can_wake() {
    // A machine without a network, or on a virtual one, has none.
    if let Some(mac) = address_for("127.0.0.1:4343".parse().unwrap()) {
        assert_eq!(text(mac).len(), 17);
        assert!(mac[0] & 1 == 0);
    }
    assert_eq!(text([2, 0xab, 0, 1, 2, 3]), "02:ab:00:01:02:03");
}
