//! Guest authentication. A fresh SPAKE2 exchange is scoped to one QUIC connection.
//! Nothing derived from the password is persisted by the protocol.
pub mod lan;
pub mod pad;
pub mod profile;
pub mod quality;
pub mod sequence;
use anyhow::{Result, ensure};
use hmac::{Hmac, Mac};
use quinn::Connection;
use sha2::Sha256;
use spake2::{Ed25519Group, Identity, Password, Spake2};
use std::time::Duration;
type Tag = Hmac<Sha256>;

pub fn valid(password: &str) -> bool {
    (12..=128).contains(&password.len()) && password.bytes().all(|b| b.is_ascii_graphic())
}
pub fn valid_pin(pin: &str) -> bool {
    pin.len() == 4 && pin.bytes().all(|b| b.is_ascii_digit())
}
pub fn valid_host_password(password: &str) -> bool {
    (4..=128).contains(&password.len())
        && password == password.trim()
        && !password.bytes().any(|b| b.is_ascii_control())
}
pub const PIN_EXPORTER_LABEL: &[u8] = b"EXPORTER-stream-pin-v1";
pub const PW_EXPORTER_LABEL: &[u8] = b"EXPORTER-stream-hostpw-v1";
pub fn export_binding(c: &Connection, label: &[u8]) -> Result<[u8; 32]> {
    let mut binding = [0; 32];
    c.export_keying_material(&mut binding, label, b"")
        .map_err(|_| anyhow::anyhow!("canal indisponível"))?;
    Ok(binding)
}
pub fn pair_tag(key: &[u8], role: &[u8], binding: &[u8; 32]) -> [u8; 32] {
    tag(key, role, binding).finalize().into_bytes().into()
}
pub fn verify_pair_tag(key: &[u8], role: &[u8], binding: &[u8; 32], proof: &[u8; 32]) -> bool {
    tag(key, role, binding).verify_slice(proof).is_ok()
}
pub fn spake2_pin_start_client(pin: &str) -> Result<(Spake2<Ed25519Group>, Vec<u8>)> {
    ensure!(valid_pin(pin), "O PIN deve ter exatamente 4 dígitos");
    Ok(Spake2::<Ed25519Group>::start_a(
        &Password::new(pin.as_bytes()),
        &Identity::new(b"stream-pin-client-v1"),
        &Identity::new(b"stream-pin-host-v1"),
    ))
}
pub fn spake2_pin_host_step(pin: &str, msg_a: &[u8]) -> Result<(Vec<u8>, Vec<u8>)> {
    ensure!(valid_pin(pin), "O PIN deve ter exatamente 4 dígitos");
    let (state, msg_b) = Spake2::<Ed25519Group>::start_b(
        &Password::new(pin.as_bytes()),
        &Identity::new(b"stream-pin-client-v1"),
        &Identity::new(b"stream-pin-host-v1"),
    );
    let key = state
        .finish(msg_a)
        .map_err(|_| anyhow::anyhow!("sessão inválida"))?;
    Ok((msg_b, key))
}
pub fn spake2_pw_start_client(password: &str) -> Result<(Spake2<Ed25519Group>, Vec<u8>)> {
    ensure!(
        valid_host_password(password),
        "A senha deve ter de 4 a 128 caracteres"
    );
    Ok(Spake2::<Ed25519Group>::start_a(
        &Password::new(password.as_bytes()),
        &Identity::new(b"stream-hostpw-client-v1"),
        &Identity::new(b"stream-hostpw-host-v1"),
    ))
}
pub fn spake2_pw_host_step(password: &str, msg_a: &[u8]) -> Result<(Vec<u8>, Vec<u8>)> {
    ensure!(
        valid_host_password(password),
        "A senha deve ter de 4 a 128 caracteres"
    );
    let (state, msg_b) = Spake2::<Ed25519Group>::start_b(
        &Password::new(password.as_bytes()),
        &Identity::new(b"stream-hostpw-client-v1"),
        &Identity::new(b"stream-hostpw-host-v1"),
    );
    let key = state
        .finish(msg_a)
        .map_err(|_| anyhow::anyhow!("sessão inválida"))?;
    Ok((msg_b, key))
}
fn tag(key: &[u8], label: &[u8], binding: &[u8]) -> Tag {
    let mut mac = Tag::new_from_slice(key).expect("HMAC key");
    mac.update(label);
    mac.update(binding);
    mac
}
pub async fn guest(c: &Connection, password: &str, host: bool) -> Result<[u8; 32]> {
    ensure!(
        valid(password),
        "Use de 12 a 128 caracteres ASCII sem espaços"
    );
    tokio::time::timeout(Duration::from_secs(6), async {
        let mut binding = [0; 32];
        c.export_keying_material(&mut binding, b"EXPORTER-stream-guest-v1", b"")
            .map_err(|_| anyhow::anyhow!("canal indisponível"))?;
        let (mut tx, mut rx) = if host {
            c.accept_bi().await?
        } else {
            c.open_bi().await?
        };
        let start = if host {
            Spake2::<Ed25519Group>::start_b
        } else {
            Spake2::<Ed25519Group>::start_a
        };
        let (state, msg) = start(
            &Password::new(password.as_bytes()),
            &Identity::new(b"stream-client-v1"),
            &Identity::new(b"stream-host-v1"),
        );
        tx.write_all(&msg).await?;
        let mut remote = vec![0; msg.len()];
        rx.read_exact(&mut remote).await?;
        let key = state
            .finish(&remote)
            .map_err(|_| anyhow::anyhow!("sessão inválida"))?;
        let client = tag(&key, b"client", &binding);
        let server = tag(&key, b"server", &binding);
        let (send, verify) = if host {
            (server, client)
        } else {
            (client, server)
        };
        let mut proof = [0; 32];
        if !host {
            tx.write_all(&send.clone().finalize().into_bytes()).await?;
        }
        rx.read_exact(&mut proof).await?;
        verify
            .verify_slice(&proof)
            .map_err(|_| anyhow::anyhow!("senha inválida"))?;
        if host {
            tx.write_all(&send.finalize().into_bytes()).await?;
        }
        tx.finish()?;
        ensure!(rx.read_to_end(0).await?.is_empty());
        Ok(tag(&key, b"view-only", &binding)
            .finalize()
            .into_bytes()
            .into())
    })
    .await?
}

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
/// The two usual ports and the ones a router already forwards to a computer that streams: ours
/// and the ones of Sunshine and Apollo.
const WAKE_PORTS: [u16; 9] = [9, 47009, 4343, 4344, 47998, 47999, 48000, 48002, 48010];
fn magic(mac: &str) -> Result<[u8; 102]> {
    let bytes = mac
        .split([':', '-'])
        .map(|s| {
            ensure!(s.len() == 2 && s.bytes().all(|b| b.is_ascii_hexdigit()));
            Ok(u8::from_str_radix(s, 16)?)
        })
        .collect::<Result<Vec<_>>>()?;
    ensure!(
        bytes.len() == 6 && bytes[0] & 1 == 0 && bytes.iter().any(|b| *b != 0),
        "endereço MAC inválido"
    );
    let mut packet = [255; 102];
    for c in packet[6..].as_chunks_mut::<6>().0 {
        c.copy_from_slice(&bytes)
    }
    Ok(packet)
}
/// Wakes a computer of the local network.
pub fn wake(mac: &str) -> Result<()> {
    wake_at(mac, None)
}
/// Also sends to the address where the computer answers when it is on. A router that forwards the
/// port delivers it from another network, with nothing else turned on there.
pub fn wake_at(mac: &str, address: Option<IpAddr>) -> Result<()> {
    let packet = magic(mac)?;
    let mut to = vec![SocketAddr::from((Ipv4Addr::BROADCAST, 9))];
    to.extend(
        address
            .into_iter()
            .flat_map(|ip| WAKE_PORTS.map(|port| SocketAddr::new(ip, port))),
    );
    let mut sent = Err(anyhow::anyhow!("rede indisponível"));
    for round in 0..3 {
        if round > 0 {
            std::thread::sleep(Duration::from_millis(100));
        }
        for &to in &to {
            match wake_packet(&packet, to) {
                Ok(()) => sent = Ok(()),
                Err(e) if sent.is_err() => sent = Err(e.into()),
                Err(_) => {}
            }
        }
    }
    sent
}
fn wake_packet(packet: &[u8], to: SocketAddr) -> std::io::Result<()> {
    let socket = UdpSocket::bind(lan::bind_for(to))?;
    socket.set_broadcast(to.is_ipv4())?;
    socket.send_to(packet, to).map(drop)
}
#[test]
fn wake_reaches_a_saved_address() {
    let port = WAKE_PORTS
        .into_iter()
        .filter(|port| *port > 1024)
        .find_map(|port| UdpSocket::bind((Ipv4Addr::LOCALHOST, port)).ok())
        .unwrap();
    port.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    wake_at("02:01:02:03:04:05", Some(Ipv4Addr::LOCALHOST.into())).unwrap();
    let mut got = [0; 200];
    let n = port.recv(&mut got).unwrap();
    assert_eq!(got[..n], magic("02:01:02:03:04:05").unwrap());
}
#[test]
fn packet() {
    let p = magic("02:01:02:03:04:05").unwrap();
    assert_eq!(p[..6], [255; 6]);
    assert_eq!(p[96..], [2, 1, 2, 3, 4, 5]);
    assert!(magic("invalid").is_err());
}

#[test]
fn reject_non_unicast_wake_requests() {
    for invalid in [
        "ff:ff:ff:ff:ff:ff",
        "01:00:00:00:00:01",
        "00:00:00:00:00:00",
        "02:+1:00:00:00:01",
    ] {
        assert!(magic(invalid).is_err());
    }
    let valid = magic("02-11-22-33-44-55").unwrap();
    assert!(
        valid[6..]
            .as_chunks::<6>()
            .0
            .iter()
            .all(|s| *s == [2, 17, 34, 51, 68, 85])
    );
}
#[cfg(test)]
mod tests {
    use super::*;
    use quinn::{ClientConfig, Endpoint, ServerConfig};
    #[tokio::test]
    async fn guest_requires_password_and_fresh_session() -> Result<()> {
        let id = rcgen::generate_simple_self_signed(vec!["stream.local".into()])?;
        let cert = id.cert.der().clone();
        let server = Endpoint::server(
            ServerConfig::with_single_cert(
                vec![cert.clone()],
                rustls::pki_types::PrivatePkcs8KeyDer::from(id.key_pair.serialize_der()).into(),
            )?,
            "127.0.0.1:0".parse()?,
        )?;
        let mut client = Endpoint::client("127.0.0.1:0".parse()?)?;
        let mut roots = rustls::RootCertStore::empty();
        roots.add(cert)?;
        client.set_default_client_config(ClientConfig::with_root_certificates(roots.into())?);
        let mut previous = None;
        for correct in [true, false, true] {
            let (pc, phone) = tokio::try_join!(
                async { server.accept().await.unwrap().await },
                client.connect(server.local_addr()?, "stream.local")?
            )?;
            let pass = "sample-pass-1234";
            let (a, b) = tokio::join!(
                guest(&pc, pass, true),
                guest(
                    &phone,
                    if correct { pass } else { "unrelated-secret" },
                    false
                )
            );
            if correct {
                let key = a?;
                assert_eq!(key, b?);
                assert_ne!(Some(key), previous);
                previous = Some(key);
            } else {
                assert!(a.is_err() && b.is_err());
            }
        }
        assert!(!valid("short") && !valid("1234567890\n12"));
        Ok(())
    }

    #[test]
    fn pin_and_host_password_validation() {
        assert!(valid_pin("0000"));
        assert!(valid_pin("4829"));
        for bad in ["", "123", "12345", "12a4", " 123", "123\n"] {
            assert!(!valid_pin(bad), "{bad:?}");
        }
        assert!(valid_host_password("1234"));
        assert!(valid_host_password("minha senha 2026"));
        assert!(valid_host_password(&"x".repeat(128)));
        for bad in ["", "abc", " 1234", "1234 ", "ab\ncd", "ab\0cd"] {
            assert!(!valid_host_password(bad), "{bad:?}");
        }
        assert!(!valid_host_password(&"x".repeat(129)));
    }

    #[tokio::test]
    async fn pin_and_password_spake2_bind_to_quic_channel() -> Result<()> {
        let id = rcgen::generate_simple_self_signed(vec!["stream.local".into()])?;
        let cert = id.cert.der().clone();
        let server = Endpoint::server(
            ServerConfig::with_single_cert(
                vec![cert.clone()],
                rustls::pki_types::PrivatePkcs8KeyDer::from(id.key_pair.serialize_der()).into(),
            )?,
            "127.0.0.1:0".parse()?,
        )?;
        let mut client = Endpoint::client("127.0.0.1:0".parse()?)?;
        let mut roots = rustls::RootCertStore::empty();
        roots.add(cert)?;
        client.set_default_client_config(ClientConfig::with_root_certificates(roots.into())?);

        for correct in [true, false] {
            let (pc, dev) = tokio::try_join!(
                async { server.accept().await.unwrap().await },
                client.connect(server.local_addr()?, "stream.local")?
            )?;
            let b_host = export_binding(&pc, PIN_EXPORTER_LABEL)?;
            let b_cli = export_binding(&dev, PIN_EXPORTER_LABEL)?;
            assert_eq!(b_host, b_cli);
            let (state_a, msg_a) = spake2_pin_start_client("4829")?;
            let (msg_b, key_b) =
                spake2_pin_host_step(if correct { "4829" } else { "9999" }, &msg_a)?;
            let key_a = state_a
                .finish(&msg_b)
                .map_err(|_| anyhow::anyhow!("fail"))?;
            let s_tag = pair_tag(&key_b, b"server", &b_host);
            let c_tag = pair_tag(&key_a, b"client", &b_cli);
            assert_eq!(verify_pair_tag(&key_a, b"server", &b_cli, &s_tag), correct);
            assert_eq!(verify_pair_tag(&key_b, b"client", &b_host, &c_tag), correct);
        }

        for correct in [true, false] {
            let (pc, dev) = tokio::try_join!(
                async { server.accept().await.unwrap().await },
                client.connect(server.local_addr()?, "stream.local")?
            )?;
            let b_host = export_binding(&pc, PW_EXPORTER_LABEL)?;
            let b_cli = export_binding(&dev, PW_EXPORTER_LABEL)?;
            assert_eq!(b_host, b_cli);
            let (state_a, msg_a) = spake2_pw_start_client("casa-1234")?;
            let (msg_b, key_b) =
                spake2_pw_host_step(if correct { "casa-1234" } else { "outra-999" }, &msg_a)?;
            let key_a = state_a
                .finish(&msg_b)
                .map_err(|_| anyhow::anyhow!("fail"))?;
            let s_tag = pair_tag(&key_b, b"server", &b_host);
            let c_tag = pair_tag(&key_a, b"client", &b_cli);
            assert_eq!(verify_pair_tag(&key_a, b"server", &b_cli, &s_tag), correct);
            assert_eq!(verify_pair_tag(&key_b, b"client", &b_host, &c_tag), correct);
        }
        Ok(())
    }
}
