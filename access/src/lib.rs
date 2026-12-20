//! Guest authentication. A fresh SPAKE2 exchange is scoped to one QUIC connection.
//! Nothing derived from the password is persisted by the protocol.
pub mod lan;
pub mod quality;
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

use std::net::UdpSocket;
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
pub fn wake(mac: &str) -> Result<()> {
    let packet = magic(mac)?;
    let socket = UdpSocket::bind("0.0.0.0:0")?;
    socket.set_broadcast(true)?;
    socket.send_to(&packet, "255.255.255.255:9")?;
    Ok(())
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
}
