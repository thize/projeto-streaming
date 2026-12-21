// Discovery carries public information only. First use requires a human comparison
// of the QUIC channel binding before the host releases its per-device credential.
use crate::{
    net,
    pair::{Grants, Identity, Vault},
};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use quinn::{ClientConfig, Connection, Endpoint};
use sha2::{Digest, Sha256};
use std::{
    net::{Ipv4Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};
use tokio::{
    net::UdpSocket,
    sync::mpsc,
    time::{interval, timeout},
};

const SEARCH: &[u8] = b"STREAM-NEARBY-1";
const HELLO: &[u8] = b"STREAM-CERT-1";
#[cfg(not(target_os = "macos"))]
const ID: &str = "desktop-mouse";
#[cfg(target_os = "macos")]
const ID: &str = "mac-screen";
const MAX_PEERS: usize = 8;
const WAIT: Duration = Duration::from_secs(60);

use stream_access::lan::bind_for;
pub(crate) use stream_access::lan::local;

async fn discovery_socket(addr: SocketAddr) -> Result<UdpSocket> {
    // IPv4 needs the wildcard socket to receive LAN broadcasts. IPv6 is unicast.
    let mut listen = if addr.is_ipv4() { bind_for(addr) } else { addr };
    listen.set_port(4344);
    Ok(UdpSocket::bind(listen).await?)
}

pub async fn scan() -> Result<()> {
    let socket = UdpSocket::bind("0.0.0.0:0").await?;
    socket.set_broadcast(true)?;
    let mut buf = [0; 64];
    let mut found = std::collections::BTreeSet::new();
    for _ in 0..2 {
        socket.send_to(SEARCH, (Ipv4Addr::BROADCAST, 4344)).await?;
        let _ = timeout(Duration::from_millis(600), async {
            while let Ok((n, peer)) = socket.recv_from(&mut buf).await {
                if peer.port() == 4344
                    && local(peer)
                    && &buf[..n] == SEARCH
                    && found.insert(peer.ip())
                {
                    println!("{}", peer.ip());
                    if found.len() >= 8 {
                        break;
                    }
                }
            }
        })
        .await;
    }
    Ok(())
}

pub(crate) async fn advertise(
    socket: &UdpSocket,
    addr: SocketAddr,
    cert: &[u8],
    paired: bool,
) -> Result<()> {
    let mut buf = [0; 64];
    let answer = [HELLO, &[paired as u8], cert].concat();
    loop {
        let (n, peer) = socket.recv_from(&mut buf).await?;
        if !local(peer) || (&buf[..n] != SEARCH && &buf[..n] != HELLO) {
            continue;
        }
        let route = UdpSocket::bind(bind_for(peer)).await?;
        if route.connect(peer).await.is_err() || route.local_addr()?.ip() != addr.ip() {
            continue;
        }
        let _ = socket
            .send_to(if &buf[..n] == SEARCH { SEARCH } else { &answer }, peer)
            .await;
    }
}

fn comparison(c: &Connection) -> Result<String> {
    let mut bytes = [0; 4];
    c.export_keying_material(&mut bytes, b"EXPORTER-stream-pair-v1", b"")
        .map_err(|_| anyhow::anyhow!("canal indisponível"))?;
    Ok(format!("{:06}", u32::from_be_bytes(bytes) % 1_000_000))
}

async fn approve(
    c: Connection,
    identity: &Identity,
    save: impl FnOnce(&Identity) -> Result<()>,
    commands: &mut mpsc::Receiver<String>,
) -> Result<()> {
    let (mut tx, mut rx) = timeout(Duration::from_secs(4), c.accept_bi()).await??;
    let mut request = [0; 4];
    timeout(Duration::from_secs(4), rx.read_exact(&mut request)).await??;
    ensure!(&request == b"JOIN");
    let code = comparison(&c)?;
    println!("request {} {code}", c.remote_address().ip());
    let decision = tokio::select! {
        _=c.closed()=>anyhow::bail!("cliente saiu"),
        cmd=commands.recv()=>cmd.context("launcher encerrado")?,
    };
    let mut identity = identity.clone();
    identity.grants = if decision == format!("view {code}") {
        Grants::View
    } else if decision == format!("desktop {code}") {
        Grants::Desktop
    } else {
        ensure!(decision == format!("allow {code}"), "recusado");
        Grants::Mouse
    };
    identity.key = rand::random();
    tx.write_all(&identity.key).await?;
    let mut ack = [0];
    rx.read_exact(&mut ack).await?;
    ensure!(ack == [1]);
    save(&identity)?;
    tx.write_all(b"OK").await?;
    tx.finish()?;
    let _ = timeout(Duration::from_secs(2), tx.stopped()).await;
    Ok(())
}

pub async fn host(addr: SocketAddr) -> Result<()> {
    use std::io::BufRead;
    ensure!(local(addr) && addr.port() == 4343);
    let (tx, mut commands) = mpsc::channel(4);
    let closed = tokio::sync::Notify::new();
    let closed = Arc::new(closed);
    let signal = closed.clone();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if line == "quit" || tx.blocking_send(line).is_err() {
                break;
            }
        }
        signal.notify_one();
    });
    tokio::select! {
        _=closed.notified()=>Ok(()),
        result=serve(addr,&mut commands)=>result,
    }
}
fn guest_mode(value: Option<&str>) -> bool {
    matches!(value, Some("temporary" | "fixed"))
}

fn guest_backoff(failures: u32) -> Duration {
    Duration::from_secs(1 << failures.min(4))
}

// Guest mode never loads the pairing vault and never shares an input lease.
async fn guests(addr: SocketAddr, commands: &mut mpsc::Receiver<String>) -> Result<()> {
    let socket = discovery_socket(addr).await?;
    let id = Identity::generate(Grants::View)?;
    let (ep, _, _) = net::server_with(addr, id.clone())?;
    let mut pass = commands.recv().await.context("senha ausente")?;
    let timed = std::env::var("STREAM_GUEST").as_deref() == Ok("temporary");
    let mut deadline = tokio::time::Instant::now() + Duration::from_secs(120);
    let mut failures = 0u32;
    let handle = async {
        loop {
            ensure!(stream_access::valid(&pass));
            println!("guest");
            let incoming = tokio::select! {
                update=commands.recv()=>{
                    let Some(next)=update else {return Ok::<_,anyhow::Error>(())}; pass=next;
                    deadline=tokio::time::Instant::now()+Duration::from_secs(120);
                    continue;
                }
                _=tokio::time::sleep_until(deadline),if timed=>{
                    println!("expired");
                    let Some(next)=commands.recv().await else {return Ok(())}; pass=next;
                    deadline=tokio::time::Instant::now()+Duration::from_secs(120);
                    continue;
                }
                conn=ep.accept()=>conn.context("encerrado")?,
            };
            let auth = async {
                ensure!(local(incoming.remote_address()));
                let c = timeout(Duration::from_secs(4), incoming).await??;
                let key = stream_access::guest(&c, &pass, true).await?;
                ensure!(!timed || tokio::time::Instant::now() < deadline);
                Ok::<_, anyhow::Error>((c, key))
            }
            .await;
            if let Ok((c, key)) = auth {
                failures = 0;
                println!("guest-active");
                let _ = net::send_allowed(c, key, "desktop", Grants::View).await;
                if timed {
                    deadline = tokio::time::Instant::now();
                }
            } else {
                failures = failures.saturating_add(1);
                println!("guest-denied");
                tokio::time::sleep(guest_backoff(failures)).await;
            }
        }
    };
    tokio::select! { result=handle=>result,result=advertise(&socket,addr,&id.cert,true)=>result }
}
fn is_peer_id(name: &str) -> bool {
    name == ID
        || name
            .strip_prefix(ID)
            .and_then(|rest| rest.strip_prefix('-'))
            .is_some_and(|s| s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}
fn collect_registered<'a>(
    names: impl IntoIterator<Item = &'a str>,
    mut load: impl FnMut(&str) -> Result<Identity>,
) -> Result<Vec<(String, Identity)>> {
    let mut peers: Vec<(String, Identity)> = Vec::new();
    for name in names {
        if is_peer_id(name) {
            let id = load(name)?;
            ensure!(matches!(
                id.grants,
                Grants::View | Grants::Desktop | Grants::Mouse
            ));
            if let Some((_, first)) = peers.first() {
                ensure!(first.cert == id.cert, "certificados diferentes");
            }
            peers.push((name.to_owned(), id));
            ensure!(peers.len() <= MAX_PEERS, "limite de aparelhos");
        }
    }
    Ok(peers)
}
fn registered(vault: &Vault) -> Result<Vec<(String, Identity)>> {
    let rows = vault.permissions()?;
    let mut names = Vec::with_capacity(rows.len());
    for row in &rows {
        names.push(row["id"].as_str().context("registro inválido")?);
    }
    collect_registered(names, |name| vault.host(name))
}
fn enrollment_state(peer_count: usize, enroll: bool) -> Result<bool> {
    let paired = peer_count > 0 && !enroll;
    ensure!(paired || peer_count < MAX_PEERS, "limite de aparelhos");
    Ok(paired)
}
async fn serve(addr: SocketAddr, commands: &mut mpsc::Receiver<String>) -> Result<()> {
    if guest_mode(std::env::var("STREAM_GUEST").ok().as_deref()) {
        return guests(addr, commands).await;
    }
    if crate::extras::flags() & crate::extras::LIBRARY != 0 {
        crate::extras::preload_catalog().await?;
    }
    let vault = Vault::local()?;
    let socket = discovery_socket(addr).await?;
    let mut enroll = std::env::var("STREAM_ENROLL").as_deref() == Ok("1");
    loop {
        let mut peers = registered(&vault)?;
        let identity = match peers.first() {
            Some((_, id)) => id.clone(),
            None => Identity::generate(Grants::Mouse)?,
        };
        ensure!(matches!(
            identity.grants,
            Grants::View | Grants::Mouse | Grants::Desktop
        ));
        let mut paired = enrollment_state(peers.len(), enroll)?;
        let mut records: Vec<_> = peers.iter().map(|(_, id)| (id.key, id.grants)).collect();
        // QUIC keeps a closing socket during the drain period. Retry only that bind error.
        let started = tokio::time::Instant::now();
        let ep = loop {
            match net::server_with(addr, identity.clone()) {
                Ok((ep, _, _)) => break ep,
                Err(e)
                    if started.elapsed() < Duration::from_secs(3)
                        && e.downcast_ref::<std::io::Error>()
                            .is_some_and(|e| e.kind() == std::io::ErrorKind::AddrInUse) =>
                {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                Err(e) => return Err(e),
            }
        };
        let mut check = interval(Duration::from_secs(1));
        'sessions: loop {
            println!(
                "{}",
                if !paired {
                    "available"
                } else if records.iter().any(|(_, g)| *g == Grants::Desktop) {
                    "desktop"
                } else if records.iter().all(|(_, g)| *g == Grants::View) {
                    "view"
                } else {
                    "trusted"
                }
            );
            let mut added = false;
            {
                let session = async {
                    let incoming = ep.accept().await.context("encerrado")?;
                    ensure!(local(incoming.remote_address()));
                    let c = timeout(Duration::from_secs(5), incoming).await??;
                    if paired {
                        net::send_session(c, &records, "desktop", Some(commands)).await?;
                    } else {
                        let name = if peers.is_empty() {
                            ID.to_owned()
                        } else {
                            format!("{ID}-{:016x}", rand::random::<u64>())
                        };
                        timeout(
                            WAIT,
                            approve(
                                c,
                                &identity,
                                |id| {
                                    vault.save_host(&name, id)?;
                                    added = true;
                                    Ok(())
                                },
                                commands,
                            ),
                        )
                        .await??;
                    }
                    Ok::<_, anyhow::Error>(())
                };
                let announce = advertise(&socket, addr, &identity.cert, paired);
                tokio::pin!(session, announce);
                loop {
                    tokio::select! {
                        result=&mut announce=>return result,
                        _=check.tick(),if paired=>{
                            for (name,previous) in &peers {
                                if !vault.host(name).is_ok_and(|id|id.key==previous.key && id.grants==previous.grants){
                                    break 'sessions;
                                }
                            }
                        }
                        _=&mut session=>break,
                    }
                }
            }
            if added {
                enroll = false;
                peers = registered(&vault)?;
                ensure!(!peers.is_empty() && peers.iter().all(|(_, id)| id.cert == identity.cert));
                records = peers.iter().map(|(_, id)| (id.key, id.grants)).collect();
                paired = true;
            }
        }
        ep.close(0u32.into(), b"credentials changed");
        let _ = timeout(Duration::from_secs(2), ep.wait_idle()).await;
        drop(ep);
    }
}

pub(crate) async fn lookup(addr: SocketAddr) -> Result<(bool, Vec<u8>)> {
    ensure!(local(addr) && addr.port() == 4343);
    let socket = UdpSocket::bind(bind_for(addr)).await?;
    socket.connect((addr.ip(), 4344)).await?;
    let mut data = [0; 1200];
    for _ in 0..3 {
        socket.send(HELLO).await?;
        if let Ok(n) = timeout(Duration::from_millis(500), socket.recv(&mut data)).await {
            let response = data[..n?]
                .strip_prefix(HELLO)
                .context("resposta inválida")?;
            let (&paired, cert) = response.split_first().context("certificado ausente")?;
            ensure!(paired <= 1);
            return Ok((paired == 1, cert.to_vec()));
        }
    }
    anyhow::bail!("PC indisponível")
}

fn verify_retry(paired: bool, fingerprint: &str, expected: Option<&str>) -> Result<()> {
    if let Some(pin) = expected {
        ensure!(
            paired && fingerprint == pin,
            "pareamento anterior indisponível"
        );
    }
    Ok(())
}

pub async fn connect(addr: SocketAddr, expected: Option<&str>) -> Result<()> {
    println!("looking");
    let (paired, cert) = lookup(addr).await?;
    let fingerprint = format!("{:x}", Sha256::digest(&cert));
    if let Err(error) = verify_retry(paired, &fingerprint, expected) {
        println!("retry-refused");
        return Err(error);
    }
    let id = format!("lan-{fingerprint:.40}");
    let vault = Vault::local()?;
    let invite = if paired {
        println!("trusted");
        let saved = vault.client(&id)?;
        let (encoded, _) = saved.trim().split_once('.').context("convite inválido")?;
        ensure!(B64.decode(encoded)? == cert, "certificado salvo diferente");
        saved
    } else {
        let mut roots = rustls::RootCertStore::empty();
        roots.add(cert.clone().into())?;
        let mut ep = Endpoint::client(bind_for(addr))?;
        ep.set_default_client_config(ClientConfig::with_root_certificates(Arc::new(roots))?);
        let c = timeout(Duration::from_secs(5), ep.connect(addr, "stream.local")?).await??;
        let (mut tx, mut rx) = c.open_bi().await?;
        tx.write_all(b"JOIN").await?;
        println!("compare {}", comparison(&c)?);
        let mut key = [0; 32];
        timeout(WAIT, rx.read_exact(&mut key)).await??;
        let invite = format!("{}.{}", B64.encode(cert), B64.encode(key));
        println!("saving");
        if vault.client(&id).ok().as_deref() != Some(&invite) {
            vault.import(&id, &invite)?
        }
        tx.write_all(&[1]).await?;
        let mut ok = [0; 2];
        timeout(Duration::from_secs(5), rx.read_exact(&mut ok)).await??;
        ensure!(&ok == b"OK");
        c.close(0u32.into(), b"paired");
        invite
    };
    #[cfg(target_os = "macos")]
    println!("peer-cert {fingerprint}");
    net::client_with_status(addr, &invite, false, true, |s| println!("{s}")).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_never_enrolls_or_switches_peers() {
        assert!(verify_retry(false, "a", None).is_ok());
        assert!(verify_retry(false, "a", Some("a")).is_err());
        assert!(verify_retry(true, "b", Some("a")).is_err());
        assert!(verify_retry(true, "a", Some("a")).is_ok());
    }

    #[tokio::test]
    async fn approval_is_bound_to_connection_and_requires_ack() -> Result<()> {
        approval("127.0.0.1:0".parse()?).await
    }

    #[tokio::test]
    async fn ipv6_local_approval() -> Result<()> {
        approval("[::1]:0".parse()?).await
    }

    async fn approval(bind: SocketAddr) -> Result<()> {
        let identity = Identity::generate(Grants::Mouse)?;
        assert!(!identity.grants.input() && !identity.grants.microphone());
        let (server, _, _) = net::server_with(bind, identity.clone())?;
        let mut client = Endpoint::client(bind_for(bind))?;
        let mut roots = rustls::RootCertStore::empty();
        roots.add(identity.cert.clone().into())?;
        client.set_default_client_config(ClientConfig::with_root_certificates(Arc::new(roots))?);
        for action in ["deny", "wrong", "disconnect", "accept", "desktop", "view"] {
            let (tx, mut rx) = mpsc::channel(1);
            let mut saved = None;
            let host = async {
                let c = server.accept().await.unwrap().await?;
                approve(
                    c,
                    &identity,
                    |id| {
                        assert!(
                            id.grants
                                == if action == "view" {
                                    Grants::View
                                } else if action == "desktop" {
                                    Grants::Desktop
                                } else {
                                    Grants::Mouse
                                }
                        );
                        saved = Some(id.key);
                        Ok(())
                    },
                    &mut rx,
                )
                .await
            };
            let peer = async {
                let c = client
                    .connect(server.local_addr()?, "stream.local")?
                    .await?;
                let (mut send, mut recv) = c.open_bi().await?;
                send.write_all(b"JOIN").await?;
                let code = comparison(&c)?;
                let cmd = match action {
                    "deny" => format!("deny {code}"),
                    "wrong" => "allow incorrect".into(),
                    "desktop" => format!("desktop {code}"),
                    "view" => format!("view {code}"),
                    _ => format!("allow {code}"),
                };
                tx.send(cmd).await?;
                let mut key = [0; 32];
                if matches!(action, "deny" | "wrong") {
                    assert!(recv.read_exact(&mut key).await.is_err());
                    return Ok::<_, anyhow::Error>(None);
                }
                recv.read_exact(&mut key).await?;
                if action == "disconnect" {
                    return Ok(None);
                }
                send.write_all(&[1]).await?;
                assert_eq!(recv.read_to_end(2).await?, b"OK");
                Ok(Some(key))
            };
            let (result, received) =
                timeout(Duration::from_secs(5), async { tokio::join!(host, peer) }).await?;
            assert_eq!(
                result.is_ok(),
                matches!(action, "accept" | "desktop" | "view")
            );
            assert_eq!(saved, received?);
            assert_eq!(
                saved.is_some(),
                matches!(action, "accept" | "desktop" | "view")
            );
        }
        Ok(())
    }

    #[test]
    fn registered_enumerates_legacy_and_multi_peers_and_ignores_unrelated() -> Result<()> {
        let base = Identity::generate(Grants::Desktop)?;
        let mut peer1 = base.clone();
        peer1.grants = Grants::Mouse;
        peer1.key = [7; 32];
        let mut peer2 = base.clone();
        peer2.grants = Grants::View;
        peer2.key = [9; 32];

        let p1_name = format!("{ID}-0123456789abcdef");
        let p2_name = format!("{ID}-fedcba9876543210");
        let other_platform = if ID == "mac-screen" {
            "desktop-mouse-0123456789abcdef"
        } else {
            "mac-screen-0123456789abcdef"
        };
        let short_hex = format!("{ID}-0123456789abcde");
        let bad_hex = format!("{ID}-0123456789abcdeg");

        let peers = collect_registered(
            [
                "tablet",
                other_platform,
                &short_hex,
                &bad_hex,
                ID,
                &p1_name,
                &p2_name,
            ],
            |name| {
                Ok(match name {
                    n if n == ID => base.clone(),
                    n if n == p1_name => peer1.clone(),
                    n if n == p2_name => peer2.clone(),
                    _ => anyhow::bail!("unexpected load {name}"),
                })
            },
        )?;
        assert_eq!(peers.len(), 3);
        assert_eq!(peers[0].0, ID);
        assert_eq!(peers[1].0, p1_name);
        assert_eq!(peers[2].0, p2_name);
        Ok(())
    }

    #[test]
    fn registered_enforces_grants_cert_equality_and_peer_cap() -> Result<()> {
        let base = Identity::generate(Grants::Mouse)?;
        let other = Identity::generate(Grants::Mouse)?;
        let second = format!("{ID}-0000000000000001");

        // Certificate mismatch across peers must fail.
        let err = collect_registered([ID, second.as_str()], |name| {
            Ok(if name == ID {
                base.clone()
            } else {
                other.clone()
            })
        })
        .err()
        .unwrap();
        assert!(err.to_string().contains("certificados diferentes"));

        // Non-nearby grants must be rejected.
        let mut bad_grant = base.clone();
        bad_grant.grants = Grants::Voice;
        assert!(collect_registered([ID], |_| Ok(bad_grant.clone())).is_err());

        // Exactly 8 peers succeed; enrolling a 9th fails while serving existing 8 stays paired.
        let names: Vec<String> = (0..8)
            .map(|i| {
                if i == 0 {
                    ID.to_owned()
                } else {
                    format!("{ID}-{i:016x}")
                }
            })
            .collect();
        let eight = collect_registered(names.iter().map(String::as_str), |_| Ok(base.clone()))?;
        assert_eq!(eight.len(), 8);
        assert!(enrollment_state(8, false)?);
        assert!(enrollment_state(8, true).is_err());
        assert!(!enrollment_state(3, true)?);

        // > 8 peers in vault is also rejected.
        let ninth = format!("{ID}-0000000000000008");
        let mut nine_names = names;
        nine_names.push(ninth);
        let err_cap =
            collect_registered(nine_names.iter().map(String::as_str), |_| Ok(base.clone()));
        assert!(err_cap.is_err());
        Ok(())
    }

    #[tokio::test]
    async fn guest_mode_isolation_view_only_and_backoff() -> Result<()> {
        assert!(guest_mode(Some("temporary")));
        assert!(guest_mode(Some("fixed")));
        assert!(!guest_mode(Some("1")));
        assert!(!guest_mode(Some("")));
        assert!(!guest_mode(None));

        assert_eq!(guest_backoff(0), Duration::from_secs(1));
        assert_eq!(guest_backoff(1), Duration::from_secs(2));
        assert_eq!(guest_backoff(2), Duration::from_secs(4));
        assert_eq!(guest_backoff(3), Duration::from_secs(8));
        assert_eq!(guest_backoff(4), Duration::from_secs(16));
        assert_eq!(guest_backoff(10), Duration::from_secs(16));

        // Guest identity is strictly View-only and receives zero extras permissions.
        let id = Identity::generate(Grants::View)?;
        assert!(id.grants == Grants::View);
        assert!(!id.grants.input() && !id.grants.microphone());
        assert_eq!(
            crate::extras::negotiate(
                crate::extras::TEXT
                    | crate::extras::CAMERA
                    | crate::extras::VIRTUAL
                    | crate::extras::LIBRARY,
                0
            )?,
            0
        );
        assert!(crate::extras::negotiate(crate::extras::SCREEN, 0).is_err());

        // SPAKE2 guest exchange succeeds without touching Vault and rejects wrong passwords.
        let (server, _, _) = net::server_with("127.0.0.1:0".parse()?, id.clone())?;
        let mut client = Endpoint::client("127.0.0.1:0".parse()?)?;
        let mut roots = rustls::RootCertStore::empty();
        roots.add(id.cert.into())?;
        client.set_default_client_config(ClientConfig::with_root_certificates(Arc::new(roots))?);

        let (pc, phone) = tokio::try_join!(
            async { server.accept().await.unwrap().await },
            client.connect(server.local_addr()?, "stream.local")?
        )?;
        let (h, c) = tokio::join!(
            stream_access::guest(&pc, "guest-pass-1234", true),
            stream_access::guest(&phone, "guest-pass-1234", false),
        );
        assert_eq!(h?, c?);

        let (pc_bad, phone_bad) = tokio::try_join!(
            async { server.accept().await.unwrap().await },
            client.connect(server.local_addr()?, "stream.local")?
        )?;
        let (h_bad, c_bad) = tokio::join!(
            stream_access::guest(&pc_bad, "guest-pass-1234", true),
            stream_access::guest(&phone_bad, "wrong-password-1", false),
        );
        assert!(h_bad.is_err() && c_bad.is_err());
        Ok(())
    }
}
