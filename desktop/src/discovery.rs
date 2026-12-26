//! Opt-in, IPv4, link-local DNS-SD. Discovery never grants permission or opens a session.
use anyhow::{Result, ensure};
use std::{
    net::{Ipv4Addr, SocketAddr},
    time::Duration,
};
use tokio::{
    net::UdpSocket,
    time::{Instant, timeout_at},
};
const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
const SERVICE: &[u8] = b"\x07_stream\x04_udp\x05local\0";
fn request() -> Vec<u8> {
    let mut bytes = vec![0; 12];
    bytes[5] = 1;
    bytes.extend(SERVICE);
    bytes.extend([0, 12, 128, 1]);
    bytes
}
fn response(ip: Ipv4Addr, port: u16) -> Vec<u8> {
    let label = format!("stream-{:08x}", u32::from(ip));
    let instance = [&[label.len() as u8], label.as_bytes(), SERVICE].concat();
    let host = [&[label.len() as u8], label.as_bytes(), b"\x05local\0"].concat();
    let mut packet = vec![0, 0, 132, 0, 0, 0, 0, 1, 0, 0, 0, 3];
    let mut record = |name: &[u8], kind: u8, value: &[u8]| {
        packet.extend(name);
        packet.extend([0, kind, 0, 1, 0, 0, 0, 30]);
        packet.extend((value.len() as u16).to_be_bytes());
        packet.extend(value);
    };
    record(SERVICE, 12, &instance);
    record(
        &instance,
        33,
        &[&[0u8; 4][..], &port.to_be_bytes(), &host].concat(),
    );
    record(&instance, 16, b"\x03v=1");
    record(&host, 1, &ip.octets());
    packet
}
fn parse(buf: &[u8], ip: Ipv4Addr) -> Option<u16> {
    // Only our own uncompressed DNS-SD records. Never follow pointers or third-party targets.
    let template = response(ip, 0);
    let pos = 12 + SERVICE.len() + 10 + 2 * (16 + SERVICE.len()) + 10 + 4;
    let port = u16::from_be_bytes(buf.get(pos..pos + 2)?.try_into().ok()?);
    (port > 0 && buf.len() == template.len() && buf == response(ip, port)).then_some(port)
}
pub async fn publish(addr: SocketAddr) -> Result<()> {
    let SocketAddr::V4(address) = addr else {
        anyhow::bail!("mDNS exige IPv4")
    };
    let ip = *address.ip();
    ensure!(
        ip.is_private() && address.port() != 0,
        "mDNS exige interface LAN e porta fixa"
    );
    let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::DGRAM, None)?;
    socket.set_reuse_address(true)?;
    socket.set_nonblocking(true)?;
    socket.bind(&SocketAddr::from(([0, 0, 0, 0], 5353)).into())?;
    socket.join_multicast_v4(&GROUP, &ip)?;
    let socket = UdpSocket::from_std(socket.into())?;
    let query = request();
    let answer = response(ip, address.port());
    let mut buffer = [0; 512];
    let mut next = Instant::now();
    loop {
        let (n, from) = crate::nearby::next_packet(&socket, &mut buffer).await?;
        let SocketAddr::V4(peer) = from else { continue };
        if peer.ip().is_private() && buffer[..n] == query && Instant::now() >= next {
            next = Instant::now() + Duration::from_millis(200);
            let _ = socket.send_to(&answer, from).await;
        }
    }
}
pub async fn find(interface: Ipv4Addr) -> Result<()> {
    ensure!(interface.is_private());
    let socket = UdpSocket::bind((interface, 0)).await?;
    socket.set_multicast_ttl_v4(1)?;
    socket.send_to(&request(), (GROUP, 5353)).await?;
    let mut data = [0; 512];
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut known = std::collections::BTreeSet::new();
    while let Ok(Ok((n, peer))) = timeout_at(deadline, socket.recv_from(&mut data)).await {
        if let SocketAddr::V4(addr) = peer
            && addr.port() == 5353
            && addr.ip().is_private()
            && let Some(port) = parse(&data[..n], *addr.ip())
            && known.insert((*addr.ip(), port))
        {
            println!("{}:{port}", addr.ip());
        }
    }
    Ok(())
}
#[test]
fn own_record_only() {
    let ip = Ipv4Addr::new(192, 168, 1, 7);
    let packet = response(ip, 4343);
    assert_eq!(parse(&packet, ip), Some(4343));
    assert!(parse(&packet, Ipv4Addr::LOCALHOST).is_none());
    for n in 0..packet.len() {
        assert!(parse(&packet[..n], ip).is_none())
    }
}
