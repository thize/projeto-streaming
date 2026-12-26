// Discovery carries public information only. First use requires a human comparison
// of the QUIC channel binding before the host releases its per-device credential.
use crate::{
    net,
    pair::{Checked, Grants, Identity, Vault},
};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use quinn::{ClientConfig, Connection, Endpoint};
use sha2::{Digest, Sha256};
use std::{
    net::{Ipv4Addr, SocketAddr},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use subtle::ConstantTimeEq;
use tokio::{
    net::UdpSocket,
    sync::mpsc,
    time::{interval, timeout},
};

const SEARCH: &[u8] = b"STREAM-NEARBY-1";
const HELLO: &[u8] = b"STREAM-CERT-1";
const INFO: &[u8] = b"STREAM-INFO-1";
#[cfg(not(target_os = "macos"))]
const ID: &str = "desktop-mouse";
#[cfg(target_os = "macos")]
const ID: &str = "mac-screen";
const MAX_PEERS: usize = 16;
const WAIT: Duration = Duration::from_secs(60);
const PIN_WAIT: Duration = Duration::from_secs(90);

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct HostInfo {
    pub name: String,
    pub has_password: bool,
    pub v: u8,
    #[serde(default)]
    pub busy: bool,
    #[serde(default)]
    pub virtual_display: bool,
    #[serde(default)]
    pub missing_permissions: Vec<String>,
    /// Understands `EXT_MUTE_HOST`.
    #[serde(default)]
    pub mute_host: bool,
    /// Understands `EXT_ONLY_VIRTUAL`.
    #[serde(default)]
    pub only_virtual: bool,
    /// At 1, understands subtypes 3 to 5 of the rich clipboard.
    #[serde(default)]
    pub clip: u8,
}

fn live_missing_permissions() -> Vec<String> {
    #[cfg(target_os = "macos")]
    {
        let mut missing = Vec::new();
        if !crate::apple::screen_recording_granted() {
            missing.push("screen_recording".to_owned());
        }
        if !crate::apple::accessibility_granted() {
            missing.push("accessibility".to_owned());
        }
        missing
    }
    #[cfg(not(target_os = "macos"))]
    {
        Vec::new()
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct HostProbeResult {
    pub endpoint: String,
    pub online: bool,
    pub busy: bool,
    pub name: String,
    pub has_password: bool,
    pub virtual_display: bool,
    pub rtt_ms: Option<u32>,
}

fn virtual_display_available() -> bool {
    if std::env::var("STREAM_ALLOW_VIRTUAL_DISPLAY").as_deref() == Ok("0") {
        return false;
    }
    #[cfg(target_os = "macos")]
    {
        true
    }
    #[cfg(windows)]
    {
        crate::display::has_virtual_display()
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        false
    }
}

struct BusyGuard(Arc<AtomicBool>);
impl BusyGuard {
    fn enter(flag: &Arc<AtomicBool>) -> Self {
        flag.store(true, Ordering::Relaxed);
        Self(flag.clone())
    }
}
impl Drop for BusyGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

pub fn sanitize_device_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control() && *c != '\t')
        .collect::<String>()
        .trim()
        .to_owned();
    let mut out = String::new();
    for ch in cleaned.chars() {
        if out.len() + ch.len_utf8() > 48 {
            break;
        }
        out.push(ch);
    }
    if out.is_empty() {
        "Dispositivo".to_owned()
    } else {
        out
    }
}

pub fn local_hostname() -> String {
    if let Ok(custom) = std::env::var("STREAM_HOST_NAME")
        && !custom.trim().is_empty()
    {
        return sanitize_device_name(&custom);
    }
    if let Ok(name) = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME"))
        && !name.trim().is_empty()
    {
        return sanitize_device_name(&name);
    }
    #[cfg(target_os = "macos")]
    {
        let mut buf = [0u8; 128];
        // SAFETY: gethostname writes at most buf.len() bytes into the stack buffer.
        let rc = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) };
        if rc == 0 {
            let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
            if let Ok(name) = std::str::from_utf8(&buf[..end]) {
                let short = name.strip_suffix(".local").unwrap_or(name);
                if !short.trim().is_empty() {
                    return sanitize_device_name(short);
                }
            }
        }
    }
    #[cfg(target_os = "linux")]
    if let Ok(name) = std::fs::read_to_string("/etc/hostname")
        && !name.trim().is_empty()
    {
        return sanitize_device_name(&name);
    }
    "Este PC".to_owned()
}

pub fn read_first_line_unbuffered_stdin() -> Result<String> {
    use std::io::Read;
    let mut stdin = std::io::stdin().lock();
    let mut buf = Vec::with_capacity(64);
    let mut byte = [0u8; 1];
    loop {
        let n = stdin.read(&mut byte)?;
        if n == 0 || byte[0] == b'\n' {
            break;
        }
        if byte[0] != b'\r' {
            buf.push(byte[0]);
            ensure!(buf.len() <= 512, "entrada muito longa");
        }
    }
    Ok(String::from_utf8(buf)?)
}

fn generate_pin() -> Result<String> {
    use ring::rand::{SecureRandom, SystemRandom};
    let rng = SystemRandom::new();
    let mut bytes = [0u8; 2];
    rng.fill(&mut bytes)
        .map_err(|_| anyhow::anyhow!("falha ao gerar PIN"))?;
    Ok(format!("{:04}", u16::from_be_bytes(bytes) % 10_000))
}

fn default_grant_from_env() -> Grants {
    if std::env::var("STREAM_DEFAULT_GRANT").as_deref() == Ok("view") {
        Grants::View
    } else {
        Grants::Desktop
    }
}

fn next_peer_name(peers: &[(String, Identity)]) -> String {
    if peers.is_empty() {
        ID.to_owned()
    } else {
        format!("{ID}-{:016x}", rand::random::<u64>())
    }
}

use stream_access::lan::bind_for;
pub(crate) use stream_access::lan::{local, routable};

async fn discovery_socket(addr: SocketAddr) -> Result<UdpSocket> {
    // IPv4 needs the wildcard socket to receive LAN broadcasts. IPv6 is unicast.
    let mut listen = if addr.is_ipv4() { bind_for(addr) } else { addr };
    listen.set_port(4344);
    Ok(UdpSocket::bind(listen).await?)
}

async fn bind_v6_only_udp(port: u16) -> Result<UdpSocket> {
    let socket = socket2::Socket::new(
        socket2::Domain::IPV6,
        socket2::Type::DGRAM,
        Some(socket2::Protocol::UDP),
    )?;
    socket.set_only_v6(true)?;
    socket.set_nonblocking(true)?;
    socket.bind(&SocketAddr::from((std::net::Ipv6Addr::UNSPECIFIED, port)).into())?;
    Ok(UdpSocket::from_std(socket.into())?)
}

async fn discovery_sockets(addr: SocketAddr) -> Result<(UdpSocket, Option<UdpSocket>)> {
    if !addr.ip().is_unspecified() {
        return Ok((discovery_socket(addr).await?, None));
    }
    if addr.is_ipv4() {
        let primary = UdpSocket::bind("0.0.0.0:4344").await?;
        let extra = bind_v6_only_udp(4344).await.ok();
        Ok((primary, extra))
    } else {
        let primary = bind_v6_only_udp(4344).await?;
        let extra = UdpSocket::bind("0.0.0.0:4344").await.ok();
        Ok((primary, extra))
    }
}

fn companion_wildcard(addr: SocketAddr) -> Option<SocketAddr> {
    if !addr.ip().is_unspecified() {
        return None;
    }
    if addr.is_ipv4() {
        Some(SocketAddr::from((
            std::net::Ipv6Addr::UNSPECIFIED,
            addr.port(),
        )))
    } else {
        Some(SocketAddr::from((Ipv4Addr::UNSPECIFIED, addr.port())))
    }
}

async fn accept_any(ep: &Endpoint, extra: Option<&Endpoint>) -> Option<quinn::Incoming> {
    if let Some(extra) = extra {
        tokio::select! {
            inc = ep.accept() => inc,
            inc = extra.accept() => inc,
        }
    } else {
        ep.accept().await
    }
}

#[allow(clippy::too_many_arguments)]
async fn advertise_any(
    primary: &UdpSocket,
    extra: Option<&UdpSocket>,
    addr: SocketAddr,
    cert: &[u8],
    paired: Arc<AtomicBool>,
    has_password: Arc<AtomicBool>,
    busy: Arc<AtomicBool>,
    host_name: String,
) -> Result<()> {
    if let Some(extra) = extra {
        tokio::select! {
            r = advertise(primary, addr, cert, paired.clone(), has_password.clone(), busy.clone(), host_name.clone()) => r,
            r = advertise(extra, addr, cert, paired, has_password, busy, host_name) => r,
        }
    } else {
        advertise(primary, addr, cert, paired, has_password, busy, host_name).await
    }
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

fn find_tailscale_bin() -> Option<std::path::PathBuf> {
    use std::path::PathBuf;
    let candidates: &[&str] = if cfg!(target_os = "macos") {
        &[
            "tailscale",
            "/Applications/Tailscale.app/Contents/MacOS/Tailscale",
            "/opt/homebrew/bin/tailscale",
            "/usr/local/bin/tailscale",
        ]
    } else if cfg!(windows) {
        &[
            "tailscale.exe",
            r"C:\Program Files\Tailscale\tailscale.exe",
            r"C:\Program Files (x86)\Tailscale\tailscale.exe",
        ]
    } else {
        &[
            "tailscale",
            "/usr/bin/tailscale",
            "/usr/local/bin/tailscale",
        ]
    };
    for c in candidates {
        let p = PathBuf::from(c);
        if p.is_absolute() {
            if p.is_file() {
                return Some(p);
            }
        } else {
            return Some(p);
        }
    }
    None
}

fn parse_tailscale_status_json(bytes: &[u8]) -> Vec<(std::net::IpAddr, String)> {
    let Ok(val) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        return Vec::new();
    };
    if val.get("BackendState").and_then(serde_json::Value::as_str) != Some("Running") {
        return Vec::new();
    }
    let Some(peers) = val.get("Peer").and_then(serde_json::Value::as_object) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for peer in peers.values() {
        if peer.get("Online").and_then(serde_json::Value::as_bool) != Some(true) {
            continue;
        }
        let Some(ips) = peer
            .get("TailscaleIPs")
            .and_then(serde_json::Value::as_array)
        else {
            continue;
        };
        let parsed: Vec<std::net::IpAddr> = ips
            .iter()
            .filter_map(serde_json::Value::as_str)
            .filter_map(|s| s.parse::<std::net::IpAddr>().ok())
            .filter(|ip| local(SocketAddr::new(*ip, 4343)))
            .collect();
        let chosen = parsed
            .iter()
            .copied()
            .find(|ip| ip.is_ipv4())
            .or_else(|| parsed.first().copied());
        let Some(ip) = chosen else {
            continue;
        };
        let fallback_name = peer
            .get("HostName")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                peer.get("DNSName")
                    .and_then(serde_json::Value::as_str)
                    .and_then(|d| d.trim_end_matches('.').split('.').next())
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or("Tailscale PC");
        out.push((ip, sanitize_device_name(fallback_name)));
    }
    out
}

const TAILSCALE_CACHE_SECS: u64 = 30;

// Each search is a new process, so what `tailscale status` said is kept in a file.
#[derive(serde::Serialize, serde::Deserialize)]
struct PeerCache {
    at: u64,
    peers: Vec<(std::net::IpAddr, String)>,
}

fn cached_peers(path: &std::path::Path, now: u64) -> Option<Vec<(std::net::IpAddr, String)>> {
    let cache: PeerCache = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    // A date in the future leaves no age, so it is not trusted either.
    (now.checked_sub(cache.at)? < TAILSCALE_CACHE_SECS).then_some(cache.peers)
}

fn store_peers(path: &std::path::Path, at: u64, peers: &[(std::net::IpAddr, String)]) {
    let cache = PeerCache {
        at,
        peers: peers.to_vec(),
    };
    let (Some(dir), Ok(bytes)) = (path.parent(), serde_json::to_vec(&cache)) else {
        return;
    };
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    let written = std::fs::create_dir_all(dir)
        .and_then(|()| std::fs::write(&temp, bytes))
        .and_then(|()| std::fs::rename(&temp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(temp);
    }
}

fn unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Whether traffic to this Tailscale address goes through a relay server. `Relay` alone is
/// also filled in on a direct connection; an active peer with no current address is not one.
fn relayed_peer(status: &[u8], ip: std::net::IpAddr) -> bool {
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(status) else {
        return false;
    };
    let Some(peers) = value.get("Peer").and_then(serde_json::Value::as_object) else {
        return false;
    };
    peers.values().any(|peer| {
        peer.get("TailscaleIPs")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|ips| {
                ips.iter()
                    .filter_map(serde_json::Value::as_str)
                    .any(|raw| raw.parse() == Ok(ip))
            })
            && peer.get("Active").and_then(serde_json::Value::as_bool) == Some(true)
            && peer.get("CurAddr").and_then(serde_json::Value::as_str) == Some("")
    })
}

pub async fn relay_check(ip: std::net::IpAddr) -> Result<()> {
    let relayed = tailscale_status()
        .await
        .is_some_and(|status| relayed_peer(&status, ip));
    println!("{}", if relayed { "relayed" } else { "direct" });
    Ok(())
}

async fn discover_tailscale_peers(fresh: bool) -> Vec<(std::net::IpAddr, String)> {
    let path = crate::session_state::cache_dir().map(|d| d.join("tailscale-peers.json"));
    if !fresh && let Some(peers) = path.as_deref().and_then(|p| cached_peers(p, unix_secs())) {
        return peers;
    }
    let Some(status) = tailscale_status().await else {
        return Vec::new();
    };
    let peers = parse_tailscale_status_json(&status);
    if let Some(path) = path {
        store_peers(&path, unix_secs(), &peers);
    }
    peers
}

async fn tailscale_status() -> Option<Vec<u8>> {
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if let Some(first) = find_tailscale_bin() {
        candidates.push(first);
    }
    if cfg!(target_os = "macos") {
        for p in [
            "/Applications/Tailscale.app/Contents/MacOS/Tailscale",
            "/opt/homebrew/bin/tailscale",
            "/usr/local/bin/tailscale",
        ] {
            let pb = std::path::PathBuf::from(p);
            if pb.is_file() && !candidates.contains(&pb) {
                candidates.push(pb);
            }
        }
    } else if cfg!(windows) {
        for p in [
            r"C:\Program Files\Tailscale\tailscale.exe",
            r"C:\Program Files (x86)\Tailscale\tailscale.exe",
        ] {
            let pb = std::path::PathBuf::from(p);
            if pb.is_file() && !candidates.contains(&pb) {
                candidates.push(pb);
            }
        }
    }
    for bin in candidates {
        let mut cmd = tokio::process::Command::new(&bin);
        cmd.args(["status", "--json"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        {
            cmd.creation_flags(0x08000000);
        }
        if let Ok(Ok(out)) = timeout(Duration::from_millis(1500), cmd.output()).await
            && out.status.success()
        {
            return Some(out.stdout);
        }
    }
    None
}

pub async fn scan_info(fresh: bool) -> Result<()> {
    let ts_task = tokio::spawn(discover_tailscale_peers(fresh));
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
                    && found.len() >= 16
                {
                    break;
                }
            }
        })
        .await;
    }
    let ts_peers = ts_task.await.unwrap_or_default();
    let mut tasks = tokio::task::JoinSet::new();
    for ip in found.iter().copied() {
        tasks.spawn(async move {
            let addr = SocketAddr::new(ip, 4343);
            let info = probe_info(addr).await.unwrap_or(HostInfo {
                name: format!("PC {ip}"),
                has_password: false,
                v: 1,
                busy: false,
                virtual_display: false,
                missing_permissions: Vec::new(),
                mute_host: false,
                only_virtual: false,
                clip: 0,
            });
            Some((ip, info, "lan"))
        });
    }
    for (ip, ts_name) in ts_peers.into_iter().take(32) {
        if found.contains(&ip) {
            continue;
        }
        tasks.spawn(async move {
            let addr = SocketAddr::new(ip, 4343);
            let mut info = probe_info(addr).await.ok()?;
            if info.name.trim().is_empty() {
                info.name = ts_name;
            }
            Some((ip, info, "tailscale"))
        });
    }
    let mut rows = Vec::new();
    while let Some(res) = tasks.join_next().await {
        if let Ok(Some(item)) = res {
            rows.push(item);
        }
    }
    rows.sort_by_key(|(ip, _, _)| *ip);
    for (ip, info, source) in rows {
        println!(
            "{ip}\t{}\t{}\t{}\t{}\t{source}",
            sanitize_device_name(&info.name),
            u8::from(info.has_password),
            u8::from(info.busy),
            u8::from(info.virtual_display)
        );
    }
    Ok(())
}

/// True when the error belongs to one packet and the socket still works. Windows reports a packet
/// larger than the buffer this way, and also an answer that found the peer's port closed.
fn only_that_packet(err: &std::io::Error) -> bool {
    const WSAEMSGSIZE: i32 = 10040;
    const WSAENETRESET: i32 = 10052;
    matches!(
        err.kind(),
        std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionRefused
    ) || (cfg!(windows) && matches!(err.raw_os_error(), Some(WSAEMSGSIZE | WSAENETRESET)))
}

/// The next packet, whatever strangers send in between: anyone on the network can reach these ports.
pub(crate) async fn next_packet(
    socket: &UdpSocket,
    buf: &mut [u8],
) -> std::io::Result<(usize, SocketAddr)> {
    loop {
        match socket.recv_from(buf).await {
            Err(err) if only_that_packet(&err) => {}
            result => return result,
        }
    }
}

pub(crate) async fn advertise(
    socket: &UdpSocket,
    addr: SocketAddr,
    cert: &[u8],
    paired: Arc<AtomicBool>,
    has_password: Arc<AtomicBool>,
    busy: Arc<AtomicBool>,
    host_name: String,
) -> Result<()> {
    let mut buf = [0; 64];
    let has_vdisplay = virtual_display_available();
    loop {
        let (n, peer) = next_packet(socket, &mut buf).await?;
        let is_search = &buf[..n] == SEARCH;
        let is_unicast = &buf[..n] == HELLO || &buf[..n] == INFO;
        if (!is_search && !is_unicast)
            || (is_search && !local(peer))
            || (is_unicast && !routable(peer))
        {
            continue;
        }
        if !addr.ip().is_unspecified() {
            let route = UdpSocket::bind(bind_for(peer)).await?;
            if route.connect(peer).await.is_err() || route.local_addr()?.ip() != addr.ip() {
                continue;
            }
        }
        if &buf[..n] == SEARCH {
            let _ = socket.send_to(SEARCH, peer).await;
        } else if &buf[..n] == HELLO {
            let answer = [HELLO, &[u8::from(paired.load(Ordering::Relaxed))], cert].concat();
            let _ = socket.send_to(&answer, peer).await;
        } else {
            let payload = serde_json::to_vec(&HostInfo {
                name: host_name.clone(),
                has_password: has_password.load(Ordering::Relaxed),
                v: 4,
                busy: busy.load(Ordering::Relaxed),
                virtual_display: has_vdisplay,
                missing_permissions: live_missing_permissions(),
                mute_host: cfg!(windows),
                only_virtual: cfg!(windows) && has_vdisplay,
                clip: 1,
            })?;
            let answer = [INFO, &payload].concat();
            let _ = socket.send_to(&answer, peer).await;
        }
    }
}

fn comparison(c: &Connection) -> Result<String> {
    let mut bytes = [0; 4];
    c.export_keying_material(&mut bytes, b"EXPORTER-stream-pair-v1", b"")
        .map_err(|_| anyhow::anyhow!("canal indisponível"))?;
    Ok(format!("{:06}", u32::from_be_bytes(bytes) % 1_000_000))
}

async fn supports_device_id_pairing(addr: SocketAddr) -> bool {
    probe_info(addr).await.is_ok_and(|info| info.v >= 4)
}

async fn read_pair_intro(
    rx: &mut quinn::RecvStream,
    has_device_id: bool,
) -> Result<(String, String, Vec<u8>)> {
    let mut name_len = [0u8; 1];
    timeout(Duration::from_secs(4), rx.read_exact(&mut name_len)).await??;
    ensure!(name_len[0] <= 48, "nome inválido");
    let mut name_buf = vec![0u8; usize::from(name_len[0])];
    if !name_buf.is_empty() {
        timeout(Duration::from_secs(4), rx.read_exact(&mut name_buf)).await??;
    }
    let name = sanitize_device_name(std::str::from_utf8(&name_buf).unwrap_or("Dispositivo"));
    let device_id = if has_device_id {
        let mut id_len = [0u8; 1];
        timeout(Duration::from_secs(4), rx.read_exact(&mut id_len)).await??;
        ensure!(id_len[0] == 0 || id_len[0] == 32, "device_id inválido");
        if id_len[0] == 32 {
            let mut id_buf = [0u8; 32];
            timeout(Duration::from_secs(4), rx.read_exact(&mut id_buf)).await??;
            let raw = std::str::from_utf8(&id_buf).context("device_id inválido")?;
            crate::pair::normalize_device_id(raw).context("device_id inválido")?
        } else {
            String::new()
        }
    } else {
        String::new()
    };
    let mut msg_len_buf = [0u8; 2];
    timeout(Duration::from_secs(4), rx.read_exact(&mut msg_len_buf)).await??;
    let msg_len = usize::from(u16::from_be_bytes(msg_len_buf));
    ensure!((1..=64).contains(&msg_len), "mensagem inválida");
    let mut msg_a = vec![0u8; msg_len];
    timeout(Duration::from_secs(4), rx.read_exact(&mut msg_a)).await??;
    Ok((name, device_id, msg_a))
}

async fn write_pair_intro(
    tx: &mut quinn::SendStream,
    magic: &[u8; 4],
    client_name: &str,
    device_id: Option<&str>,
    msg_a: &[u8],
) -> Result<()> {
    let clean = sanitize_device_name(client_name);
    let name_bytes = clean.as_bytes();
    tx.write_all(magic).await?;
    tx.write_all(&[name_bytes.len() as u8]).await?;
    tx.write_all(name_bytes).await?;
    if let Some(dev_id) = device_id {
        let norm = crate::pair::normalize_device_id(dev_id).context("device_id inválido")?;
        tx.write_all(&[32u8]).await?;
        tx.write_all(norm.as_bytes()).await?;
    }
    tx.write_all(&(msg_a.len() as u16).to_be_bytes()).await?;
    tx.write_all(msg_a).await?;
    Ok(())
}

struct PeerUpdate {
    peer_id: String,
    identity: Identity,
    removed_ids: Vec<String>,
}

fn is_generic_device_name(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "" | "dispositivo" | "mac" | "este pc" | "pc" | "localhost"
    )
}

fn find_matching_peers(
    peers: &[(String, Identity)],
    client_device_id: &str,
    client_name: &str,
) -> Vec<usize> {
    if !client_device_id.is_empty() {
        let by_id: Vec<usize> = peers
            .iter()
            .enumerate()
            .filter(|(_, (_, id))| id.device_id.eq_ignore_ascii_case(client_device_id))
            .map(|(i, _)| i)
            .collect();
        if !by_id.is_empty() {
            return by_id;
        }
    }
    if !is_generic_device_name(client_name) {
        return peers
            .iter()
            .enumerate()
            .filter(|(_, (_, id))| {
                id.device_id.is_empty() && id.name.eq_ignore_ascii_case(client_name)
            })
            .map(|(i, _)| i)
            .collect();
    }
    Vec::new()
}

fn resolve_peer_slot(
    peers: &[(String, Identity)],
    client_device_id: &str,
    client_name: &str,
) -> Option<(String, Option<Identity>, Vec<String>)> {
    let matched = find_matching_peers(peers, client_device_id, client_name);
    if let Some((&first, rest)) = matched.split_first() {
        let removed = rest.iter().map(|&i| peers[i].0.clone()).collect();
        return Some((
            peers[first].0.clone(),
            Some(peers[first].1.clone()),
            removed,
        ));
    }
    if peers.len() < MAX_PEERS {
        return Some((next_peer_name(peers), None, Vec::new()));
    }
    None
}

async fn approve_join(
    c: Connection,
    mut tx: quinn::SendStream,
    mut rx: quinn::RecvStream,
    identity: &Identity,
    save: impl FnOnce(&Identity) -> Result<()>,
    commands: &mut mpsc::Receiver<String>,
) -> Result<()> {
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

#[cfg(test)]
async fn approve(
    c: Connection,
    identity: &Identity,
    save: impl FnOnce(&Identity) -> Result<()>,
    commands: &mut mpsc::Receiver<String>,
) -> Result<()> {
    let (tx, mut rx) = timeout(Duration::from_secs(4), c.accept_bi()).await??;
    let mut request = [0; 4];
    timeout(Duration::from_secs(4), rx.read_exact(&mut request)).await??;
    ensure!(&request == b"JOIN");
    approve_join(c, tx, rx, identity, save, commands).await
}

#[allow(clippy::too_many_arguments)]
async fn approve_pin(
    c: Connection,
    mut tx: quinn::SendStream,
    mut rx: quinn::RecvStream,
    identity: &Identity,
    peers: &[(String, Identity)],
    has_device_id: bool,
    save: impl FnOnce(&str, &Identity, &[String]) -> Result<()>,
    commands: &mut mpsc::Receiver<String>,
) -> Result<Option<PeerUpdate>> {
    let (client_name, client_device_id, msg_a) = read_pair_intro(&mut rx, has_device_id).await?;
    let Some((peer_name, _existing, removed_ids)) =
        resolve_peer_slot(peers, &client_device_id, &client_name)
    else {
        let _ = tx.write_all(&[3u8]).await;
        let _ = tx.finish();
        let _ = timeout(Duration::from_millis(500), tx.stopped()).await;
        anyhow::bail!("limite de aparelhos");
    };
    println!("pin-request {} {}", c.remote_address().ip(), client_name);
    let (pin, grants, perms) = loop {
        let decision = tokio::select! {
            _ = c.closed() => anyhow::bail!("cliente saiu"),
            cmd = commands.recv() => cmd.context("launcher encerrado")?,
        };
        if decision == "pin-deny" {
            let _ = tx.write_all(&[0u8]).await;
            let _ = tx.finish();
            let _ = timeout(Duration::from_millis(500), tx.stopped()).await;
            println!("pin-denied");
            return Ok(None);
        }
        if let Some(rest) = decision.strip_prefix("pin ") {
            let mut parts = rest.split_whitespace();
            if let Some(code) = parts.next()
                && stream_access::valid_pin(code)
            {
                if let Some(mask_raw) = parts.next() {
                    if let Ok(mask) = crate::pair::parse_perms_hex(mask_raw) {
                        let g = if mask & crate::pair::PERM_CONTROL != 0 {
                            Grants::Desktop
                        } else {
                            Grants::View
                        };
                        break (code.to_owned(), g, mask);
                    }
                } else {
                    break (code.to_owned(), Grants::Desktop, crate::pair::PERM_ALL);
                }
            }
        }
        if let Some(code) = decision.strip_prefix("pin-view ")
            && stream_access::valid_pin(code.trim())
        {
            break (code.trim().to_owned(), Grants::View, 0);
        }
    };
    let (msg_b, shared_key) = stream_access::spake2_pin_host_step(&pin, &msg_a)?;
    let binding = stream_access::export_binding(&c, stream_access::PIN_EXPORTER_LABEL)?;
    let server_tag = stream_access::pair_tag(&shared_key, b"server", &binding);
    tx.write_all(&[1u8]).await?;
    tx.write_all(&(msg_b.len() as u16).to_be_bytes()).await?;
    tx.write_all(&msg_b).await?;
    tx.write_all(&server_tag).await?;

    let mut client_status = [0u8; 1];
    timeout(Duration::from_secs(10), rx.read_exact(&mut client_status)).await??;
    if client_status != [1] {
        println!("pin-wrong");
        return Ok(None);
    }
    let mut client_tag = [0u8; 32];
    timeout(Duration::from_secs(10), rx.read_exact(&mut client_tag)).await??;
    if !stream_access::verify_pair_tag(&shared_key, b"client", &binding, &client_tag) {
        let _ = tx.write_all(&[0u8]).await;
        let _ = tx.finish();
        println!("pin-wrong");
        return Ok(None);
    }

    let mut new_id = identity.clone();
    new_id.grants = grants;
    new_id.perms = Some(perms);
    new_id.key = rand::random();
    new_id.name = client_name.clone();
    new_id.device_id = client_device_id;
    tx.write_all(&[1u8]).await?;
    tx.write_all(&new_id.key).await?;
    let mut ack = [0u8; 1];
    timeout(Duration::from_secs(10), rx.read_exact(&mut ack)).await??;
    ensure!(ack == [1]);
    save(&peer_name, &new_id, &removed_ids)?;
    tx.write_all(b"OK").await?;
    tx.finish()?;
    let _ = timeout(Duration::from_secs(2), tx.stopped()).await;
    println!("pin-paired {peer_name} {client_name}");
    Ok(Some(PeerUpdate {
        peer_id: peer_name,
        identity: new_id,
        removed_ids,
    }))
}

#[allow(clippy::too_many_arguments)]
async fn approve_password(
    c: Connection,
    mut tx: quinn::SendStream,
    mut rx: quinn::RecvStream,
    identity: &Identity,
    password: Option<String>,
    peers: &[(String, Identity)],
    has_device_id: bool,
    default_grant: Grants,
    save: impl FnOnce(&str, &Identity, &[String]) -> Result<()>,
    pw_failures: &mut u32,
) -> Result<Option<PeerUpdate>> {
    let (client_name, client_device_id, msg_a) = read_pair_intro(&mut rx, has_device_id).await?;
    let Some((peer_name, existing, removed_ids)) =
        resolve_peer_slot(peers, &client_device_id, &client_name)
    else {
        let _ = tx.write_all(&[3u8]).await;
        let _ = tx.finish();
        let _ = timeout(Duration::from_millis(500), tx.stopped()).await;
        anyhow::bail!("limite de aparelhos");
    };
    let Some(pw) = password else {
        let _ = tx.write_all(&[0u8]).await;
        let _ = tx.finish();
        let _ = timeout(Duration::from_millis(500), tx.stopped()).await;
        return Ok(None);
    };
    let (msg_b, shared_key) = stream_access::spake2_pw_host_step(&pw, &msg_a)?;
    let binding = stream_access::export_binding(&c, stream_access::PW_EXPORTER_LABEL)?;
    tx.write_all(&[1u8]).await?;
    tx.write_all(&(msg_b.len() as u16).to_be_bytes()).await?;
    tx.write_all(&msg_b).await?;

    let mut client_tag = [0u8; 32];
    timeout(Duration::from_secs(10), rx.read_exact(&mut client_tag)).await??;
    if !stream_access::verify_pair_tag(&shared_key, b"client", &binding, &client_tag) {
        let _ = tx.write_all(&[0u8]).await;
        let _ = tx.finish();
        let _ = timeout(Duration::from_millis(500), tx.stopped()).await;
        *pw_failures = pw_failures.saturating_add(1);
        println!("password-denied {}", c.remote_address().ip());
        tokio::time::sleep(guest_backoff(*pw_failures)).await;
        return Ok(None);
    }
    *pw_failures = 0;
    let server_tag = stream_access::pair_tag(&shared_key, b"server", &binding);
    let mut new_id = identity.clone();
    if let Some(prev) = existing {
        new_id.grants = prev.grants;
        new_id.perms = prev.perms.or(Some(prev.effective_perms()));
    } else {
        new_id.grants = default_grant;
        new_id.perms = Some(Identity::default_perms_for(default_grant));
    }
    new_id.key = rand::random();
    new_id.name = client_name.clone();
    new_id.device_id = client_device_id;
    tx.write_all(&[1u8]).await?;
    tx.write_all(&server_tag).await?;
    tx.write_all(&new_id.key).await?;
    let mut ack = [0u8; 1];
    timeout(Duration::from_secs(10), rx.read_exact(&mut ack)).await??;
    ensure!(ack == [1]);
    save(&peer_name, &new_id, &removed_ids)?;
    tx.write_all(b"OK").await?;
    tx.finish()?;
    let _ = timeout(Duration::from_secs(2), tx.stopped()).await;
    println!("password-paired {peer_name} {client_name}");
    Ok(Some(PeerUpdate {
        peer_id: peer_name,
        identity: new_id,
        removed_ids,
    }))
}

pub async fn host(addr: SocketAddr) -> Result<()> {
    use std::io::BufRead;
    ensure!((routable(addr) || addr.ip().is_unspecified()) && addr.port() == 4343);
    #[cfg(windows)]
    tokio::task::spawn_blocking(crate::exclusive::recover);
    // Asked once, when sharing is turned on: no dialog then holds up a connection.
    #[cfg(target_os = "linux")]
    if let Err(e) = crate::net::linux_portal_for("desktop", true).await {
        eprintln!("portal indisponível — {e:#}");
    }
    let (tx, mut commands) = mpsc::channel(4);
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if line == "quit" || tx.blocking_send(line).is_err() {
                break;
            }
        }
        crate::leave::ask();
    });
    serve(addr, &mut commands).await
}
fn guest_mode(value: Option<&str>) -> bool {
    matches!(value, Some("temporary" | "fixed"))
}

fn guest_backoff(failures: u32) -> Duration {
    Duration::from_secs(1 << failures.min(4))
}

// Guest mode never loads the pairing vault and never shares an input lease.
async fn guests(addr: SocketAddr, commands: &mut mpsc::Receiver<String>) -> Result<()> {
    let (socket, socket_extra) = discovery_sockets(addr).await?;
    let id = Identity::generate(Grants::View)?;
    let (ep, _, _) = net::server_with(addr, id.clone())?;
    let ep_extra = companion_wildcard(addr)
        .and_then(|c| net::server_with(c, id.clone()).ok())
        .map(|(e, _, _)| e);
    let _open = track_host(&ep, ep_extra.as_ref());
    let mut pass = commands.recv().await.context("senha ausente")?;
    let timed = std::env::var("STREAM_GUEST").as_deref() == Ok("temporary");
    let mut deadline = tokio::time::Instant::now() + Duration::from_secs(120);
    let mut failures = 0u32;
    let busy_flag = Arc::new(AtomicBool::new(false));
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
                conn=accept_any(&ep, ep_extra.as_ref())=>conn.context("encerrado")?,
            };
            let auth = async {
                ensure!(routable(incoming.remote_address()));
                let c = timeout(Duration::from_secs(4), incoming).await??;
                let key = stream_access::guest(&c, &pass, true).await?;
                ensure!(!timed || tokio::time::Instant::now() < deadline);
                Ok::<_, anyhow::Error>((c, key))
            }
            .await;
            if let Ok((c, key)) = auth {
                failures = 0;
                println!("guest-active");
                let _busy = BusyGuard::enter(&busy_flag);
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
    tokio::select! {
        result=handle=>result,
        result=advertise_any(
            &socket,
            socket_extra.as_ref(),
            addr,
            &id.cert,
            Arc::new(AtomicBool::new(true)),
            Arc::new(AtomicBool::new(false)),
            busy_flag.clone(),
            local_hostname(),
        )=>result
    }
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
fn classify_host_error(err: &anyhow::Error) -> Option<(&'static str, String)> {
    let raw = format!("{err:#}");
    let lower = raw.to_ascii_lowercase();
    if lower == "recusado" || lower == "cliente saiu" || lower == "encerrado" {
        return None;
    }
    if lower.contains("host-missing-screen-recording") {
        return Some((
            "host-missing-screen-recording",
            "Gravação de Tela não autorizada neste Mac. Autorize em Ajustes do Sistema → Privacidade e Segurança → Gravação de Tela.".to_owned(),
        ));
    }
    if lower.contains("host-capture-failed") || lower.contains("falha de captura") {
        return Some((
            "host-capture-failed",
            format!("Falha ao iniciar captura ou codificação no Host: {raw}"),
        ));
    }
    if lower.contains("limite de aparelhos") {
        return Some((
            "host-peer-limit",
            "Limite máximo de 16 dispositivos pareados atingido.".to_owned(),
        ));
    }
    if lower.contains("convite inválido") || lower.contains("pareamento revogado") {
        return Some((
            "auth-failed",
            "Cliente recusado: credencial inválida ou revogada.".to_owned(),
        ));
    }
    Some(("session-failed", raw))
}

fn track_host(ep: &Endpoint, extra: Option<&Endpoint>) -> Vec<crate::leave::Open> {
    std::iter::once(ep)
        .chain(extra)
        .map(|ep| crate::leave::track(ep, crate::leave::HOST))
        .collect()
}

/// A session that passed the first bytes and waits for an answer.
struct Arrival {
    connection: Connection,
    tx: quinn::SendStream,
    rx: quinn::RecvStream,
    hello: [u8; 36],
}

/// Answers "busy" to everyone, except to the device that holds the session: it comes back when its
/// network drops, long before this side notices. Returns its new connection.
async fn reject_while_busy(
    ep: &Endpoint,
    extra: Option<&Endpoint>,
    holder: &[u8],
) -> Option<Arrival> {
    let (back, mut returned) = mpsc::channel(1);
    loop {
        let incoming = tokio::select! {
            arrival = returned.recv() => return arrival,
            incoming = accept_any(ep, extra) => incoming?,
        };
        if !routable(incoming.remote_address()) {
            continue;
        }
        let back = back.clone();
        let holder = holder.to_owned();
        tokio::spawn(async move {
            let Ok(Ok(c)) = timeout(Duration::from_secs(3), incoming).await else {
                return;
            };
            let Ok(Ok((mut tx, mut rx))) = timeout(Duration::from_secs(3), c.accept_bi()).await
            else {
                return;
            };
            let mut hello = [0u8; 36];
            let whole = timeout(Duration::from_millis(500), rx.read_exact(&mut hello))
                .await
                .is_ok_and(|read| read.is_ok());
            if whole && bool::from(hello[4..].ct_eq(&holder)) {
                let arrival = Arrival {
                    connection: c.clone(),
                    tx,
                    rx,
                    hello,
                };
                match back.try_send(arrival) {
                    Ok(()) => return,
                    Err(mpsc::error::TrySendError::Full(again))
                    | Err(mpsc::error::TrySendError::Closed(again)) => tx = again.tx,
                }
            }
            let _ = tx.write_all(b"BSY0").await;
            let _ = tx.finish();
            let _ = timeout(Duration::from_millis(400), tx.stopped()).await;
            c.close(0u32.into(), b"busy");
        });
    }
}

async fn serve(addr: SocketAddr, commands: &mut mpsc::Receiver<String>) -> Result<()> {
    if guest_mode(std::env::var("STREAM_GUEST").ok().as_deref()) {
        return guests(addr, commands).await;
    }
    if crate::extras::flags() & crate::extras::LIBRARY != 0 {
        crate::extras::preload_catalog().await?;
    }
    let vault = Vault::local()?;
    let (socket, socket_extra) = discovery_sockets(addr).await?;
    let host_name = local_hostname();
    let mut enroll = std::env::var("STREAM_ENROLL").as_deref() == Ok("1");
    let mut pw_failures = 0u32;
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
        let paired_flag = Arc::new(AtomicBool::new(paired));
        let has_password_flag = Arc::new(AtomicBool::new(
            vault.host_password().ok().flatten().is_some(),
        ));
        let busy_flag = Arc::new(AtomicBool::new(false));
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
        let ep_extra = if let Some(companion) = companion_wildcard(addr) {
            let extra_started = tokio::time::Instant::now();
            loop {
                match net::server_with(companion, identity.clone()) {
                    Ok((ep, _, _)) => break Some(ep),
                    Err(e)
                        if extra_started.elapsed() < Duration::from_secs(3)
                            && e.downcast_ref::<std::io::Error>()
                                .is_some_and(|e| e.kind() == std::io::ErrorKind::AddrInUse) =>
                    {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                    Err(_) => break None,
                }
            }
        } else {
            None
        };
        let _open = track_host(&ep, ep_extra.as_ref());
        let mut check = interval(Duration::from_secs(1));
        let mut checked = Checked::default();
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
            let updating_peer = AtomicBool::new(false);
            let mut peer_update: Option<PeerUpdate> = None;
            {
                let session = async {
                    let incoming = accept_any(&ep, ep_extra.as_ref())
                        .await
                        .context("encerrado")?;
                    ensure!(routable(incoming.remote_address()));
                    let c = timeout(Duration::from_secs(5), incoming).await??;
                    let (tx, mut rx) = timeout(Duration::from_secs(5), c.accept_bi()).await??;
                    let mut magic = [0u8; 4];
                    timeout(Duration::from_secs(5), rx.read_exact(&mut magic)).await??;
                    match &magic {
                        b"PIN1" | b"PIN2" => {
                            let has_device_id = &magic == b"PIN2";
                            if let Some(saved) = timeout(
                                PIN_WAIT,
                                approve_pin(
                                    c,
                                    tx,
                                    rx,
                                    &identity,
                                    &peers,
                                    has_device_id,
                                    |target_id, id, removed| {
                                        updating_peer.store(true, Ordering::Relaxed);
                                        vault.replace_host(target_id, id)?;
                                        for extra in removed {
                                            let _ = vault.forget(extra, true);
                                        }
                                        Ok(())
                                    },
                                    commands,
                                ),
                            )
                            .await??
                            {
                                peer_update = Some(saved);
                            }
                        }
                        b"PWP1" | b"PWP2" => {
                            let has_device_id = &magic == b"PWP2";
                            let password = vault.host_password()?;
                            has_password_flag.store(password.is_some(), Ordering::Relaxed);
                            if let Some(saved) = timeout(
                                Duration::from_secs(20),
                                approve_password(
                                    c,
                                    tx,
                                    rx,
                                    &identity,
                                    password,
                                    &peers,
                                    has_device_id,
                                    default_grant_from_env(),
                                    |target_id, id, removed| {
                                        updating_peer.store(true, Ordering::Relaxed);
                                        vault.replace_host(target_id, id)?;
                                        for extra in removed {
                                            let _ = vault.forget(extra, true);
                                        }
                                        Ok(())
                                    },
                                    &mut pw_failures,
                                ),
                            )
                            .await??
                            {
                                peer_update = Some(saved);
                            }
                        }
                        b"JOIN" => {
                            ensure!(peers.len() < MAX_PEERS, "limite de aparelhos");
                            let peer_name = next_peer_name(&peers);
                            timeout(
                                WAIT,
                                approve_join(
                                    c,
                                    tx,
                                    rx,
                                    &identity,
                                    |id| {
                                        vault.save_host(&peer_name, id)?;
                                        peer_update = Some(PeerUpdate {
                                            peer_id: peer_name.clone(),
                                            identity: id.clone(),
                                            removed_ids: Vec::new(),
                                        });
                                        Ok(())
                                    },
                                    commands,
                                ),
                            )
                            .await??;
                        }
                        _ => {
                            let mut hello = [0u8; 36];
                            hello[..4].copy_from_slice(&magic);
                            timeout(Duration::from_secs(8), rx.read_exact(&mut hello[4..]))
                                .await??;
                            let _busy = BusyGuard::enter(&busy_flag);
                            let mut next = Some(Arrival {
                                connection: c,
                                tx,
                                rx,
                                hello,
                            });
                            while let Some(now) = next.take() {
                                let live_records: Vec<_> = peers
                                    .iter()
                                    .filter_map(|(name, prev)| {
                                        let cur = vault.host(name).ok()?;
                                        (cur.key == prev.key).then_some((
                                            cur.key,
                                            cur.grants,
                                            cur.effective_perms(),
                                        ))
                                    })
                                    .collect();
                                let held = now.connection.clone();
                                let busy_reject =
                                    reject_while_busy(&ep, ep_extra.as_ref(), &now.hello[4..]);
                                let active = net::send_session_with_hello(
                                    now.connection,
                                    now.tx,
                                    now.rx,
                                    now.hello,
                                    &live_records,
                                    "desktop",
                                    Some(&mut *commands),
                                    #[cfg(debug_assertions)]
                                    None,
                                );
                                tokio::pin!(busy_reject, active);
                                tokio::select! {
                                    res = &mut active => { res?; }
                                    back = &mut busy_reject => {
                                        next = back;
                                        if next.is_some() {
                                            crate::session_log::info("host", "session taken back by its device");
                                            // The capture and the held keys go before the new session starts.
                                            held.close(0u32.into(), net::REPLACED);
                                            let _ = timeout(Duration::from_secs(3), &mut active).await;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    Ok::<_, anyhow::Error>(())
                };
                let announce = advertise_any(
                    &socket,
                    socket_extra.as_ref(),
                    addr,
                    &identity.cert,
                    paired_flag.clone(),
                    has_password_flag.clone(),
                    busy_flag.clone(),
                    host_name.clone(),
                );
                tokio::pin!(session, announce);
                loop {
                    tokio::select! {
                        result=&mut announce=>return result,
                        _=check.tick()=>{
                            // Read first: a change made during the check shows up on the next tick.
                            let revision = vault.revision();
                            let now = std::time::Instant::now();
                            if checked.fresh(revision.as_deref(), now) {
                                continue;
                            }
                            let password = vault.host_password();
                            let mut complete = password.is_ok();
                            has_password_flag.store(password.ok().flatten().is_some(), Ordering::Relaxed);
                            if paired && updating_peer.load(Ordering::Relaxed) {
                                complete = false;
                            } else if paired {
                                for (name,previous) in &peers {
                                    if !vault.host(name).is_ok_and(|id|id.key==previous.key){
                                        break 'sessions;
                                    }
                                }
                            }
                            if complete {
                                checked.mark(revision, now);
                            }
                        }
                        res=&mut session=>{
                            // The endpoint is closed for good: accepting again would fail nonstop until the exit.
                            if crate::leave::leaving() {
                                return Ok(());
                            }
                            if let Err(err)=res {
                                eprintln!("session_error: {err:#}");
                                crate::session_log::error("host", &format!("session_error: {err:#}"));
                                if let Some((code, msg)) = classify_host_error(&err) {
                                    println!("host-error {code} {msg}");
                                }
                            }
                            break;
                        }
                    }
                }
            }
            if let Some(update) = peer_update {
                enroll = false;
                ensure!(update.identity.cert == identity.cert);
                peers.retain(|(name, _)| {
                    name != &update.peer_id
                        && !update.removed_ids.iter().any(|removed| removed == name)
                });
                peers.push((update.peer_id, update.identity));
                records = peers.iter().map(|(_, id)| (id.key, id.grants)).collect();
                paired = true;
                paired_flag.store(true, Ordering::Relaxed);
                // The new peer list has not been checked yet.
                checked = Checked::default();
            }
        }
        ep.close(0u32.into(), b"credentials changed");
        if let Some(ref extra) = ep_extra {
            extra.close(0u32.into(), b"credentials changed");
        }
        let _ = timeout(Duration::from_secs(2), ep.wait_idle()).await;
        if let Some(extra) = ep_extra {
            let _ = timeout(Duration::from_secs(2), extra.wait_idle()).await;
        }
        drop(ep);
    }
}

pub async fn probe_info(addr: SocketAddr) -> Result<HostInfo> {
    ensure!(routable(addr) && addr.port() == 4343);
    let socket = UdpSocket::bind(bind_for(addr)).await?;
    socket.connect((addr.ip(), 4344)).await?;
    let mut data = [0; 1200];
    for _ in 0..2 {
        socket.send(INFO).await?;
        if let Ok(Ok(n)) = timeout(Duration::from_millis(450), socket.recv(&mut data)).await
            && let Some(payload) = data[..n].strip_prefix(INFO)
            && let Ok(mut info) = serde_json::from_slice::<HostInfo>(payload)
        {
            info.name = sanitize_device_name(&info.name);
            return Ok(info);
        }
    }
    anyhow::bail!("informações indisponíveis")
}

pub async fn probe_hosts(addrs: &[SocketAddr]) -> Vec<HostProbeResult> {
    let mut tasks = tokio::task::JoinSet::new();
    for (idx, &addr) in addrs.iter().take(64).enumerate() {
        tasks.spawn(async move {
            if !routable(addr) || addr.port() != 4343 {
                return (
                    idx,
                    HostProbeResult {
                        endpoint: addr.to_string(),
                        online: false,
                        busy: false,
                        name: String::new(),
                        has_password: false,
                        virtual_display: false,
                        rtt_ms: None,
                    },
                );
            }
            let started = std::time::Instant::now();
            match probe_info(addr).await {
                Ok(info) => (
                    idx,
                    HostProbeResult {
                        endpoint: addr.to_string(),
                        online: true,
                        busy: info.busy,
                        name: info.name,
                        has_password: info.has_password,
                        virtual_display: info.virtual_display,
                        rtt_ms: Some(started.elapsed().as_millis().min(u32::MAX as u128) as u32),
                    },
                ),
                Err(_) => (
                    idx,
                    HostProbeResult {
                        endpoint: addr.to_string(),
                        online: false,
                        busy: false,
                        name: String::new(),
                        has_password: false,
                        virtual_display: false,
                        rtt_ms: None,
                    },
                ),
            }
        });
    }
    let mut out = Vec::new();
    while let Some(res) = tasks.join_next().await {
        if let Ok(item) = res {
            out.push(item);
        }
    }
    out.sort_by_key(|(idx, _)| *idx);
    out.into_iter().map(|(_, item)| item).collect()
}

async fn pair_pin(
    addr: SocketAddr,
    cert: &[u8],
    id: &str,
    client_name: &str,
    vault: &Vault,
) -> Result<String> {
    let use_v2 = supports_device_id_pairing(addr).await;
    let device_id = if use_v2 {
        vault.client_device_id().ok()
    } else {
        None
    };
    let pin = generate_pin()?;
    let (state_a, msg_a) = stream_access::spake2_pin_start_client(&pin)?;
    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert.to_vec().into())?;
    let mut ep = Endpoint::client(bind_for(addr))?;
    ep.set_default_client_config(ClientConfig::with_root_certificates(Arc::new(roots))?);
    let c = match timeout(Duration::from_secs(5), ep.connect(addr, "stream.local")?).await {
        Ok(Ok(c)) => c,
        Ok(Err(quinn::ConnectionError::TimedOut)) | Err(_) => {
            let msg = "Host encontrado na rede (UDP 4344), mas a porta de transmissão UDP 4343 está bloqueada pelo firewall.";
            println!("error udp-4343-blocked {msg}");
            crate::session_log::error("client", &format!("pair_pin udp-4343-blocked addr={addr}"));
            anyhow::bail!("udp-4343-blocked: {msg}");
        }
        Ok(Err(e)) => {
            println!("error connect-failed Falha ao conectar para pareamento: {e}");
            crate::session_log::error("client", &format!("pair_pin connect failed: {e}"));
            return Err(e.into());
        }
    };
    let (mut tx, mut rx) = c.open_bi().await?;
    println!("pin {pin}");
    let magic = if device_id.is_some() {
        b"PIN2"
    } else {
        b"PIN1"
    };
    write_pair_intro(&mut tx, magic, client_name, device_id.as_deref(), &msg_a).await?;

    let mut status = [0u8; 1];
    match timeout(PIN_WAIT, rx.read_exact(&mut status)).await {
        Ok(Ok(())) => {}
        Err(_) => {
            let msg = "O PIN expirou após 90 segundos. Gere um novo pedido.";
            println!("pin-expired");
            println!("error pin-expired {msg}");
            crate::session_log::warn("client", "pair_pin pin-expired (90s)");
            anyhow::bail!("pin-expired: {msg}");
        }
        Ok(Err(e)) => return Err(e.into()),
    }
    if status[0] == b'B' {
        let mut rest = [0u8; 3];
        if timeout(Duration::from_millis(300), rx.read_exact(&mut rest))
            .await
            .is_ok_and(|r| r.is_ok())
            && &rest == b"SY0"
        {
            let msg = "O Host já está em uma sessão ativa com outro dispositivo.";
            println!("error host-busy {msg}");
            crate::session_log::warn("client", "pair_pin host-busy (BSY0)");
            anyhow::bail!("host-busy: {msg}");
        }
    }
    if status[0] == 3 {
        let msg =
            "O Host atingiu o limite de 16 dispositivos pareados. Revogue um dispositivo no Host.";
        println!("error host-peer-limit {msg}");
        crate::session_log::error("client", "pair_pin host-peer-limit");
        anyhow::bail!("host-peer-limit: {msg}");
    }
    if status != [1] {
        println!("pin-denied");
        let msg = "Pedido de pareamento recusado no Host.";
        println!("error pin-denied {msg}");
        crate::session_log::info("client", "pair_pin denied");
        anyhow::bail!("pedido recusado");
    }
    let mut msg_b_len_buf = [0u8; 2];
    timeout(Duration::from_secs(10), rx.read_exact(&mut msg_b_len_buf)).await??;
    let msg_b_len = usize::from(u16::from_be_bytes(msg_b_len_buf));
    ensure!((1..=64).contains(&msg_b_len));
    let mut msg_b = vec![0u8; msg_b_len];
    timeout(Duration::from_secs(10), rx.read_exact(&mut msg_b)).await??;
    let mut server_tag = [0u8; 32];
    timeout(Duration::from_secs(10), rx.read_exact(&mut server_tag)).await??;

    let shared_key = state_a
        .finish(&msg_b)
        .map_err(|_| anyhow::anyhow!("sessão inválida"))?;
    let binding = stream_access::export_binding(&c, stream_access::PIN_EXPORTER_LABEL)?;
    if !stream_access::verify_pair_tag(&shared_key, b"server", &binding, &server_tag) {
        let _ = tx.write_all(&[0u8]).await;
        let _ = tx.finish();
        let _ = timeout(Duration::from_millis(300), tx.stopped()).await;
        println!("pin-wrong");
        anyhow::bail!("PIN incorreto");
    }
    let client_tag = stream_access::pair_tag(&shared_key, b"client", &binding);
    tx.write_all(&[1u8]).await?;
    tx.write_all(&client_tag).await?;

    let mut final_status = [0u8; 1];
    timeout(Duration::from_secs(10), rx.read_exact(&mut final_status)).await??;
    if final_status != [1] {
        println!("pin-wrong");
        anyhow::bail!("PIN incorreto");
    }
    let mut key = [0u8; 32];
    timeout(Duration::from_secs(10), rx.read_exact(&mut key)).await??;
    let invite = format!("{}.{}", B64.encode(cert), B64.encode(key));
    println!("saving");
    if vault.client(id).ok().as_deref() != Some(&invite) {
        vault.import_or_replace(id, &invite)?;
    }
    tx.write_all(&[1u8]).await?;
    let mut ok = [0u8; 2];
    timeout(Duration::from_secs(5), rx.read_exact(&mut ok)).await??;
    ensure!(&ok == b"OK");
    c.close(0u32.into(), b"paired");
    println!("paired");
    Ok(invite)
}

async fn pair_password(
    addr: SocketAddr,
    cert: &[u8],
    id: &str,
    password: &str,
    client_name: &str,
    vault: &Vault,
) -> Result<String> {
    let use_v2 = supports_device_id_pairing(addr).await;
    let device_id = if use_v2 {
        vault.client_device_id().ok()
    } else {
        None
    };
    let (state_a, msg_a) = stream_access::spake2_pw_start_client(password)?;
    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert.to_vec().into())?;
    let mut ep = Endpoint::client(bind_for(addr))?;
    ep.set_default_client_config(ClientConfig::with_root_certificates(Arc::new(roots))?);
    let c = match timeout(Duration::from_secs(5), ep.connect(addr, "stream.local")?).await {
        Ok(Ok(c)) => c,
        Ok(Err(quinn::ConnectionError::TimedOut)) | Err(_) => {
            let msg = "Host encontrado na rede (UDP 4344), mas a porta de transmissão UDP 4343 está bloqueada pelo firewall.";
            println!("error udp-4343-blocked {msg}");
            crate::session_log::error(
                "client",
                &format!("pair_password udp-4343-blocked addr={addr}"),
            );
            anyhow::bail!("udp-4343-blocked: {msg}");
        }
        Ok(Err(e)) => {
            println!("error connect-failed Falha ao conectar ao Host: {e}");
            crate::session_log::error("client", &format!("pair_password connect failed: {e}"));
            return Err(e.into());
        }
    };
    let (mut tx, mut rx) = c.open_bi().await?;
    let magic = if device_id.is_some() {
        b"PWP2"
    } else {
        b"PWP1"
    };
    write_pair_intro(&mut tx, magic, client_name, device_id.as_deref(), &msg_a).await?;

    let mut status = [0u8; 1];
    timeout(Duration::from_secs(10), rx.read_exact(&mut status)).await??;
    if status[0] == b'B' {
        let mut rest = [0u8; 3];
        if timeout(Duration::from_millis(300), rx.read_exact(&mut rest))
            .await
            .is_ok_and(|r| r.is_ok())
            && &rest == b"SY0"
        {
            let msg = "O Host já está em uma sessão ativa com outro dispositivo.";
            println!("error host-busy {msg}");
            crate::session_log::warn("client", "pair_password host-busy (BSY0)");
            anyhow::bail!("host-busy: {msg}");
        }
    }
    match status[0] {
        0 => {
            println!("password-disabled");
            let msg = "Host sem senha permanente configurada.";
            println!("error password-disabled {msg}");
            anyhow::bail!("host sem senha permanente configurada");
        }
        1 => {}
        3 => {
            let msg = "O Host atingiu o limite de 16 dispositivos pareados. Revogue um dispositivo no Host.";
            println!("error host-peer-limit {msg}");
            crate::session_log::error("client", "pair_password host-peer-limit");
            anyhow::bail!("host-peer-limit: {msg}");
        }
        _ => {
            println!("password-wrong");
            let msg = "Limite de aparelhos atingido ou senha recusada no Host.";
            println!("error host-peer-limit {msg}");
            anyhow::bail!("limite de aparelhos atingido no host");
        }
    }
    let mut msg_b_len_buf = [0u8; 2];
    timeout(Duration::from_secs(10), rx.read_exact(&mut msg_b_len_buf)).await??;
    let msg_b_len = usize::from(u16::from_be_bytes(msg_b_len_buf));
    ensure!((1..=64).contains(&msg_b_len));
    let mut msg_b = vec![0u8; msg_b_len];
    timeout(Duration::from_secs(10), rx.read_exact(&mut msg_b)).await??;

    let shared_key = state_a
        .finish(&msg_b)
        .map_err(|_| anyhow::anyhow!("sessão inválida"))?;
    let binding = stream_access::export_binding(&c, stream_access::PW_EXPORTER_LABEL)?;
    let client_tag = stream_access::pair_tag(&shared_key, b"client", &binding);
    tx.write_all(&client_tag).await?;

    let mut verify_status = [0u8; 1];
    timeout(Duration::from_secs(10), rx.read_exact(&mut verify_status)).await??;
    if verify_status != [1] {
        println!("password-wrong");
        anyhow::bail!("senha permanente incorreta");
    }
    let mut server_tag = [0u8; 32];
    timeout(Duration::from_secs(10), rx.read_exact(&mut server_tag)).await??;
    ensure!(
        stream_access::verify_pair_tag(&shared_key, b"server", &binding, &server_tag),
        "resposta inválida do host"
    );
    let mut key = [0u8; 32];
    timeout(Duration::from_secs(10), rx.read_exact(&mut key)).await??;
    let invite = format!("{}.{}", B64.encode(cert), B64.encode(key));
    println!("saving");
    if vault.client(id).ok().as_deref() != Some(&invite) {
        vault.import_or_replace(id, &invite)?;
    }
    tx.write_all(&[1u8]).await?;
    let mut ok = [0u8; 2];
    timeout(Duration::from_secs(5), rx.read_exact(&mut ok)).await??;
    ensure!(&ok == b"OK");
    c.close(0u32.into(), b"paired");
    println!("paired");
    Ok(invite)
}

pub async fn connect_artemis(addr: SocketAddr, client_name: &str) -> Result<()> {
    crate::extras::lines();
    println!("looking");
    let (_paired, cert) = lookup(addr).await?;
    let fingerprint = format!("{:x}", Sha256::digest(&cert));
    let id = format!("lan-{fingerprint:.40}");
    let vault = Vault::local()?;
    if let Ok(saved) = vault.client(&id)
        && let Some((encoded, _)) = saved.trim().split_once('.')
        && B64.decode(encoded).ok().as_deref() == Some(cert.as_slice())
    {
        println!("trusted");
        println!("peer-cert {fingerprint}");
        match net::stay_connected(addr, &saved, |s| println!("{s}")).await {
            Err(err) if err.downcast_ref::<net::AuthRevoked>().is_some() => {
                let _ = vault.forget(&id, false);
            }
            other => return other.map(|_| ()),
        }
    }
    let invite = pair_pin(addr, &cert, &id, client_name, &vault).await?;
    println!("peer-cert {fingerprint}");
    net::stay_connected(addr, &invite, |s| println!("{s}")).await?;
    Ok(())
}

pub async fn connect_password(addr: SocketAddr, password: &str, client_name: &str) -> Result<()> {
    ensure!(
        stream_access::valid_host_password(password),
        "A senha deve ter de 4 a 128 caracteres"
    );
    crate::extras::lines();
    println!("looking");
    let (_paired, cert) = lookup(addr).await?;
    let fingerprint = format!("{:x}", Sha256::digest(&cert));
    let id = format!("lan-{fingerprint:.40}");
    let vault = Vault::local()?;
    let invite = pair_password(addr, &cert, &id, password, client_name, &vault).await?;
    println!("peer-cert {fingerprint}");
    net::stay_connected(addr, &invite, |s| println!("{s}")).await?;
    Ok(())
}

fn is_local_network_denied(err: &std::io::Error) -> bool {
    if err.kind() == std::io::ErrorKind::PermissionDenied {
        return true;
    }
    #[cfg(target_os = "macos")]
    {
        // EPERM (1) or EHOSTUNREACH (65) / ENETUNREACH (51) when macOS Local Network privacy blocks UDP.
        matches!(err.raw_os_error(), Some(1 | 51 | 65))
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

pub(crate) async fn lookup(addr: SocketAddr) -> Result<(bool, Vec<u8>)> {
    ensure!(routable(addr) && addr.port() == 4343);
    let socket = UdpSocket::bind(bind_for(addr)).await?;
    socket.connect((addr.ip(), 4344)).await?;
    let mut data = [0; 1200];
    let mut saw_denied = false;
    for _ in 0..3 {
        if let Err(err) = socket.send(HELLO).await {
            if is_local_network_denied(&err) {
                saw_denied = true;
                break;
            }
            return Err(err.into());
        }
        match timeout(Duration::from_millis(500), socket.recv(&mut data)).await {
            Ok(Ok(n)) => {
                let response = data[..n].strip_prefix(HELLO).context("resposta inválida")?;
                let (&paired, cert) = response.split_first().context("certificado ausente")?;
                ensure!(paired <= 1);
                return Ok((paired == 1, cert.to_vec()));
            }
            Ok(Err(err)) => {
                if is_local_network_denied(&err) {
                    saw_denied = true;
                    break;
                }
            }
            Err(_) => {}
        }
    }
    if saw_denied {
        let msg = "Permissão de Rede Local negada no macOS. Ative em Ajustes do Sistema → Privacidade e Segurança → Rede Local.";
        println!("error local-network-denied {msg}");
        crate::session_log::error("client", &format!("local-network-denied addr={addr}"));
        anyhow::bail!("local-network-denied: {msg}");
    }
    let msg = "Host não encontrado (UDP 4344). Verifique se o Stream está aberto no Host e se as portas UDP 4343 e 4344 estão acessíveis.";
    println!("error host-unreachable {msg}");
    crate::session_log::error("client", &format!("host-unreachable addr={addr}"));
    anyhow::bail!("host-unreachable: {msg}")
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
    crate::extras::lines();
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
    println!("peer-cert {fingerprint}");
    net::stay_connected(addr, &invite, |s| println!("{s}")).await?;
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
    async fn a_stray_packet_does_not_take_the_host_down() -> Result<()> {
        let host = UdpSocket::bind("127.0.0.1:0").await?;
        let to = host.local_addr()?;
        let off = || Arc::new(AtomicBool::new(false));
        let announce = advertise(
            &host,
            "0.0.0.0:4343".parse()?,
            b"cert",
            off(),
            off(),
            off(),
            "PC".into(),
        );
        let client = async {
            let peer = UdpSocket::bind("127.0.0.1:0").await?;
            // Larger than anything the host reads, which Windows reports as an error.
            peer.send_to(&[0; 1200], to).await?;
            // Asks and leaves, so the answer finds the port closed.
            let gone = UdpSocket::bind("127.0.0.1:0").await?;
            gone.send_to(HELLO, to).await?;
            drop(gone);
            tokio::time::sleep(Duration::from_millis(100)).await;
            peer.send_to(HELLO, to).await?;
            let mut buf = [0; 64];
            let n = timeout(Duration::from_secs(5), peer.recv(&mut buf)).await??;
            ensure!(buf[..n].starts_with(HELLO));
            Ok(())
        };
        tokio::select! {
            result = announce => {
                result?;
                anyhow::bail!("the announcement ended")
            }
            result = client => result,
        }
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

        // Exactly 16 peers succeed; enrolling a 17th fails while serving existing 16 stays paired.
        let names: Vec<String> = (0..MAX_PEERS)
            .map(|i| {
                if i == 0 {
                    ID.to_owned()
                } else {
                    format!("{ID}-{i:016x}")
                }
            })
            .collect();
        let all_peers = collect_registered(names.iter().map(String::as_str), |_| Ok(base.clone()))?;
        assert_eq!(all_peers.len(), MAX_PEERS);
        assert!(enrollment_state(MAX_PEERS, false)?);
        assert!(enrollment_state(MAX_PEERS, true).is_err());
        assert!(!enrollment_state(3, true)?);

        // > MAX_PEERS in vault is also rejected.
        let extra = format!("{ID}-{MAX_PEERS:016x}");
        let mut too_many = names;
        too_many.push(extra);
        let err_cap = collect_registered(too_many.iter().map(String::as_str), |_| Ok(base.clone()));
        assert!(err_cap.is_err());
        Ok(())
    }

    #[tokio::test]
    async fn pin_and_password_approval_roundtrips() -> Result<()> {
        let identity = Identity::generate(Grants::Desktop)?;
        let (server, _, _) = net::server_with("127.0.0.1:0".parse()?, identity.clone())?;
        let mut client = Endpoint::client("127.0.0.1:0".parse()?)?;
        let mut roots = rustls::RootCertStore::empty();
        roots.add(identity.cert.clone().into())?;
        client.set_default_client_config(ClientConfig::with_root_certificates(Arc::new(roots))?);

        // PIN wrong, denied, and correct (Desktop + View).
        for (action, pin_cmd, expect_saved, expect_grant) in [
            ("wrong", "pin 0000", false, Grants::Desktop),
            ("deny", "pin-deny", false, Grants::Desktop),
            ("desktop", "pin 4829", true, Grants::Desktop),
            ("view", "pin-view 4829", true, Grants::View),
        ] {
            let (tx_cmd, mut rx_cmd) = mpsc::channel(2);
            let mut saved_id = None;
            let host = async {
                let c = server.accept().await.unwrap().await?;
                let (tx, mut rx) = c.accept_bi().await?;
                let mut magic = [0u8; 4];
                rx.read_exact(&mut magic).await?;
                assert_eq!(&magic, b"PIN1");
                let res = approve_pin(
                    c,
                    tx,
                    rx,
                    &identity,
                    &[],
                    false,
                    |_target, id, _removed| {
                        saved_id = Some(id.clone());
                        Ok(())
                    },
                    &mut rx_cmd,
                )
                .await?;
                Ok::<_, anyhow::Error>(res)
            };
            let peer = async {
                let c = client
                    .connect(server.local_addr()?, "stream.local")?
                    .await?;
                let (mut tx, mut rx) = c.open_bi().await?;
                let (state_a, msg_a) = stream_access::spake2_pin_start_client("4829")?;
                write_pair_intro(&mut tx, b"PIN1", "NotebookSala", None, &msg_a).await?;
                tx_cmd.send(pin_cmd.to_owned()).await?;
                let mut status = [0u8; 1];
                rx.read_exact(&mut status).await?;
                if action == "deny" {
                    assert_eq!(status, [0]);
                    return Ok::<_, anyhow::Error>(None);
                }
                assert_eq!(status, [1]);
                let mut len_buf = [0u8; 2];
                rx.read_exact(&mut len_buf).await?;
                let mut msg_b = vec![0u8; usize::from(u16::from_be_bytes(len_buf))];
                rx.read_exact(&mut msg_b).await?;
                let mut s_tag = [0u8; 32];
                rx.read_exact(&mut s_tag).await?;
                let key = state_a.finish(&msg_b).unwrap();
                let binding = stream_access::export_binding(&c, stream_access::PIN_EXPORTER_LABEL)?;
                let valid = stream_access::verify_pair_tag(&key, b"server", &binding, &s_tag);
                if action == "wrong" {
                    assert!(!valid);
                    tx.write_all(&[0u8]).await?;
                    let _ = tx.finish();
                    let _ = timeout(Duration::from_millis(300), tx.stopped()).await;
                    return Ok(None);
                }
                assert!(valid);
                tx.write_all(&[1u8]).await?;
                tx.write_all(&stream_access::pair_tag(&key, b"client", &binding))
                    .await?;
                let mut ok_flag = [0u8; 1];
                rx.read_exact(&mut ok_flag).await?;
                assert_eq!(ok_flag, [1]);
                let mut peer_key = [0u8; 32];
                rx.read_exact(&mut peer_key).await?;
                tx.write_all(&[1u8]).await?;
                let mut ok = [0u8; 2];
                rx.read_exact(&mut ok).await?;
                assert_eq!(&ok, b"OK");
                Ok(Some(peer_key))
            };
            let (host_res, peer_res) =
                timeout(Duration::from_secs(5), async { tokio::join!(host, peer) }).await?;
            let host_out = host_res?;
            let peer_key = peer_res?;
            assert_eq!(host_out.is_some(), expect_saved);
            assert_eq!(peer_key.is_some(), expect_saved);
            if expect_saved {
                let s = saved_id.unwrap();
                assert_eq!(s.name, "NotebookSala");
                assert!(s.grants == expect_grant);
                assert_eq!(Some(s.key), peer_key);
            }
        }

        // Permanent password disabled, wrong, and correct.
        for (pw_opt, expect_saved) in [
            (None, false),
            (Some("outra-senha".to_owned()), false),
            (Some("senha-permanente".to_owned()), true),
        ] {
            let mut failures = 0u32;
            let mut saved_id = None;
            let host = async {
                let c = server.accept().await.unwrap().await?;
                let (tx, mut rx) = c.accept_bi().await?;
                let mut magic = [0u8; 4];
                rx.read_exact(&mut magic).await?;
                assert_eq!(&magic, b"PWP1");
                approve_password(
                    c,
                    tx,
                    rx,
                    &identity,
                    pw_opt.clone(),
                    &[],
                    false,
                    Grants::Desktop,
                    |_target, id, _removed| {
                        saved_id = Some(id.clone());
                        Ok(())
                    },
                    &mut failures,
                )
                .await
            };
            let peer = async {
                let c = client
                    .connect(server.local_addr()?, "stream.local")?
                    .await?;
                let (mut tx, mut rx) = c.open_bi().await?;
                let (state_a, msg_a) = stream_access::spake2_pw_start_client("senha-permanente")?;
                write_pair_intro(&mut tx, b"PWP1", "Celular", None, &msg_a).await?;
                let mut status = [0u8; 1];
                rx.read_exact(&mut status).await?;
                if pw_opt.is_none() {
                    assert_eq!(status, [0]);
                    return Ok::<_, anyhow::Error>(None);
                }
                assert_eq!(status, [1]);
                let mut len_buf = [0u8; 2];
                rx.read_exact(&mut len_buf).await?;
                let mut msg_b = vec![0u8; usize::from(u16::from_be_bytes(len_buf))];
                rx.read_exact(&mut msg_b).await?;
                let key = state_a.finish(&msg_b).unwrap();
                let binding = stream_access::export_binding(&c, stream_access::PW_EXPORTER_LABEL)?;
                tx.write_all(&stream_access::pair_tag(&key, b"client", &binding))
                    .await?;
                let mut v_status = [0u8; 1];
                rx.read_exact(&mut v_status).await?;
                if !expect_saved {
                    assert_eq!(v_status, [0]);
                    return Ok(None);
                }
                assert_eq!(v_status, [1]);
                let mut s_tag = [0u8; 32];
                rx.read_exact(&mut s_tag).await?;
                assert!(stream_access::verify_pair_tag(
                    &key, b"server", &binding, &s_tag
                ));
                let mut peer_key = [0u8; 32];
                rx.read_exact(&mut peer_key).await?;
                tx.write_all(&[1u8]).await?;
                let mut ok = [0u8; 2];
                rx.read_exact(&mut ok).await?;
                assert_eq!(&ok, b"OK");
                Ok(Some(peer_key))
            };
            let (host_res, peer_res) =
                timeout(Duration::from_secs(5), async { tokio::join!(host, peer) }).await?;
            let host_out = host_res?;
            let peer_key = peer_res?;
            assert_eq!(host_out.is_some(), expect_saved);
            assert_eq!(peer_key.is_some(), expect_saved);
            if expect_saved {
                let s = saved_id.unwrap();
                assert_eq!(s.name, "Celular");
                assert!(s.grants == Grants::Desktop);
                assert_eq!(Some(s.key), peer_key);
            }
        }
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

    #[tokio::test]
    async fn dual_stack_accepts_ipv4_and_ipv6_on_same_port() -> Result<()> {
        let id = Identity::generate(Grants::View)?;
        let (ep_v4, _, _) = net::server_with("0.0.0.0:0".parse()?, id.clone())?;
        let port = ep_v4.local_addr()?.port();
        let companion = companion_wildcard(SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)))
            .context("missing companion wildcard")?;
        let ep_v6 = net::server_with(companion, id.clone())
            .ok()
            .map(|(e, _, _)| e);

        let mut roots = rustls::RootCertStore::empty();
        roots.add(id.cert.into())?;
        let client_cfg = ClientConfig::with_root_certificates(Arc::new(roots))?;

        let mut c4 = Endpoint::client("0.0.0.0:0".parse()?)?;
        c4.set_default_client_config(client_cfg.clone());
        let (srv4, cli4) = tokio::try_join!(
            async {
                accept_any(&ep_v4, ep_v6.as_ref())
                    .await
                    .context("closed")?
                    .await
                    .map_err(anyhow::Error::from)
            },
            async {
                c4.connect(
                    SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
                    "stream.local",
                )?
                .await
                .map_err(anyhow::Error::from)
            }
        )?;
        assert!(srv4.remote_address().is_ipv4());
        cli4.close(0u32.into(), b"done");

        if ep_v6.is_some() {
            let mut c6 = Endpoint::client("[::]:0".parse()?)?;
            c6.set_default_client_config(client_cfg);
            let (srv6, cli6) = tokio::try_join!(
                async {
                    accept_any(&ep_v4, ep_v6.as_ref())
                        .await
                        .context("closed")?
                        .await
                        .map_err(anyhow::Error::from)
                },
                async {
                    c6.connect(
                        SocketAddr::from((std::net::Ipv6Addr::LOCALHOST, port)),
                        "stream.local",
                    )?
                    .await
                    .map_err(anyhow::Error::from)
                }
            )?;
            assert!(srv6.remote_address().is_ipv6());
            cli6.close(0u32.into(), b"done");
        }
        ep_v4.close(0u32.into(), b"done");
        if let Some(extra) = ep_v6 {
            extra.close(0u32.into(), b"done");
        }
        Ok(())
    }

    #[test]
    fn tailscale_cache_expires_and_rejects_bad_files() {
        let dir = std::env::temp_dir().join(format!("stream-ts-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("tailscale-peers.json");
        assert!(cached_peers(&path, 1000).is_none());
        let peers = vec![("100.64.0.2".parse().unwrap(), "PC".to_owned())];
        store_peers(&path, 1000, &peers);
        store_peers(&path, 1000, &peers);
        assert_eq!(cached_peers(&path, 1000), Some(peers.clone()));
        assert_eq!(cached_peers(&path, 1029), Some(peers));
        assert!(cached_peers(&path, 1030).is_none());
        assert!(cached_peers(&path, 999).is_none());
        std::fs::write(&path, b"{broken").unwrap();
        assert!(cached_peers(&path, 1000).is_none());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn relay_needs_an_active_peer_without_current_address() {
        let status = br#"{"Peer": {
            "a": {"Active": true, "CurAddr": "192.168.1.2:41641", "Relay": "sao", "TailscaleIPs": ["100.64.0.1"]},
            "b": {"Active": true, "CurAddr": "", "Relay": "sao", "TailscaleIPs": ["100.64.0.2", "fd7a:115c:a1e0::2"]},
            "c": {"Active": false, "CurAddr": "", "Relay": "sao", "TailscaleIPs": ["100.64.0.3"]}
        }}"#;
        let relayed = |ip: &str| relayed_peer(status, ip.parse().unwrap());
        assert!(!relayed("100.64.0.1"), "direct");
        assert!(relayed("100.64.0.2"));
        assert!(relayed("fd7a:115c:a1e0::2"));
        assert!(!relayed("100.64.0.3"), "inactive");
        assert!(!relayed("100.64.0.4"), "absent");
        assert!(!relayed_peer(b"{invalid", "100.64.0.2".parse().unwrap()));
    }

    #[test]
    fn parses_tailscale_status_json_peers() {
        let stopped = br#"{"BackendState":"Stopped","Peer":{"a":{"Online":true,"HostName":"pc","TailscaleIPs":["100.100.1.2"]}}}"#;
        assert!(parse_tailscale_status_json(stopped).is_empty());
        assert!(parse_tailscale_status_json(b"{invalid").is_empty());

        let running = br#"{
            "BackendState": "Running",
            "Peer": {
                "p1": {"Online": true, "HostName": "DESKTOP-GAME", "DNSName": "game.tail.ts.net.", "TailscaleIPs": ["fd7a:115c:a1e0::1", "100.110.60.42"]},
                "p2": {"Online": false, "HostName": "OFFLINE", "TailscaleIPs": ["100.110.60.99"]},
                "p3": {"Online": true, "HostName": "", "DNSName": "linux-box.tail.ts.net.", "TailscaleIPs": ["fd7a:115c:a1e0::2"]},
                "p4": {"Online": true, "HostName": "PUB", "TailscaleIPs": ["8.8.8.8"]}
            }
        }"#;
        let mut parsed = parse_tailscale_status_json(running);
        parsed.sort_by_key(|(ip, _)| ip.to_string());
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].0.to_string(), "100.110.60.42");
        assert_eq!(parsed[0].1, "DESKTOP-GAME");
        assert_eq!(parsed[1].0.to_string(), "fd7a:115c:a1e0::2");
        assert_eq!(parsed[1].1, "linux-box");
    }

    #[test]
    fn resolve_peer_slot_deduplicates_by_device_id_and_legacy_name() -> Result<()> {
        let base = Identity::generate(Grants::Desktop)?;
        let make = |name: &str, device_id: &str| {
            let mut id = base.clone();
            id.name = name.into();
            id.device_id = device_id.into();
            id
        };

        let dev_a = "11111111111111111111111111111111";
        let dev_b = "22222222222222222222222222222222";
        let peers = vec![
            (ID.to_owned(), make("MacBook Old", dev_a)),
            (format!("{ID}-0000000000000001"), make("LegacyMac", "")),
            (format!("{ID}-0000000000000002"), make("LegacyMac", "")),
            (format!("{ID}-0000000000000003"), make("Mac", "")),
        ];

        // Same device_id matches even after rename.
        let (slot, existing, removed) = resolve_peer_slot(&peers, dev_a, "MacBook New").unwrap();
        assert_eq!(slot, ID);
        assert!(existing.is_some());
        assert!(removed.is_empty());

        // Distinct device_id with the same hostname does NOT collide with dev_a.
        let (slot_b, existing_b, removed_b) =
            resolve_peer_slot(&peers, dev_b, "MacBook Old").unwrap();
        assert!(existing_b.is_none());
        assert!(removed_b.is_empty());
        assert_ne!(slot_b, ID);

        // Modern device adopts and collapses legacy duplicates with matching non-generic name.
        let (slot_leg, existing_leg, removed_leg) =
            resolve_peer_slot(&peers, dev_b, "LegacyMac").unwrap();
        assert_eq!(slot_leg, format!("{ID}-0000000000000001"));
        assert!(existing_leg.is_some());
        assert_eq!(removed_leg, vec![format!("{ID}-0000000000000002")]);

        // Generic names never merge without a matching device_id.
        for generic in ["Dispositivo", "Mac", "Este PC", "pc", "localhost", ""] {
            let (_, existing_g, removed_g) = resolve_peer_slot(&peers, "", generic).unwrap();
            assert!(existing_g.is_none(), "{generic}");
            assert!(removed_g.is_empty(), "{generic}");
        }

        // At MAX_PEERS: existing device can still re-pair, new device is rejected.
        let full: Vec<(String, Identity)> = (0..MAX_PEERS)
            .map(|i| {
                let name = if i == 0 {
                    ID.to_owned()
                } else {
                    format!("{ID}-{i:016x}")
                };
                (name, make(&format!("Dev{i}"), &format!("{i:032x}")))
            })
            .collect();
        let existing_dev_id = format!("{:032x}", 5);
        assert!(resolve_peer_slot(&full, &existing_dev_id, "Renamed").is_some());
        assert!(resolve_peer_slot(&full, "ffffffffffffffffffffffffffffffff", "NewDev").is_none());
        Ok(())
    }

    #[tokio::test]
    async fn pin2_and_pwp2_save_device_id_and_preserve_perms_on_repair() -> Result<()> {
        let identity = Identity::generate(Grants::Desktop)?;
        let (server, _, _) = net::server_with("127.0.0.1:0".parse()?, identity.clone())?;
        let mut client = Endpoint::client("127.0.0.1:0".parse()?)?;
        let mut roots = rustls::RootCertStore::empty();
        roots.add(identity.cert.clone().into())?;
        client.set_default_client_config(ClientConfig::with_root_certificates(Arc::new(roots))?);
        let dev_id = "abcdef0123456789abcdef0123456789";

        // 1. PIN2 saves device_id on a new slot.
        let (tx_cmd, mut rx_cmd) = mpsc::channel(2);
        let mut saved_pin: Option<(String, Identity, Vec<String>)> = None;
        let host_pin = async {
            let c = server.accept().await.unwrap().await?;
            let (tx, mut rx) = c.accept_bi().await?;
            let mut magic = [0u8; 4];
            rx.read_exact(&mut magic).await?;
            assert_eq!(&magic, b"PIN2");
            approve_pin(
                c,
                tx,
                rx,
                &identity,
                &[],
                true,
                |target, id, removed| {
                    saved_pin = Some((target.to_owned(), id.clone(), removed.to_vec()));
                    Ok(())
                },
                &mut rx_cmd,
            )
            .await
        };
        let peer_pin = async {
            let c = client
                .connect(server.local_addr()?, "stream.local")?
                .await?;
            let (mut tx, mut rx) = c.open_bi().await?;
            let (state_a, msg_a) = stream_access::spake2_pin_start_client("1357")?;
            write_pair_intro(&mut tx, b"PIN2", "MacBook Air", Some(dev_id), &msg_a).await?;
            tx_cmd.send("pin 1357 0x5".into()).await?;
            let mut status = [0u8; 1];
            rx.read_exact(&mut status).await?;
            assert_eq!(status, [1]);
            let mut len_buf = [0u8; 2];
            rx.read_exact(&mut len_buf).await?;
            let mut msg_b = vec![0u8; usize::from(u16::from_be_bytes(len_buf))];
            rx.read_exact(&mut msg_b).await?;
            let mut s_tag = [0u8; 32];
            rx.read_exact(&mut s_tag).await?;
            let key = state_a.finish(&msg_b).unwrap();
            let binding = stream_access::export_binding(&c, stream_access::PIN_EXPORTER_LABEL)?;
            assert!(stream_access::verify_pair_tag(
                &key, b"server", &binding, &s_tag
            ));
            tx.write_all(&[1u8]).await?;
            tx.write_all(&stream_access::pair_tag(&key, b"client", &binding))
                .await?;
            let mut ok_flag = [0u8; 1];
            rx.read_exact(&mut ok_flag).await?;
            assert_eq!(ok_flag, [1]);
            let mut peer_key = [0u8; 32];
            rx.read_exact(&mut peer_key).await?;
            tx.write_all(&[1u8]).await?;
            let mut ok = [0u8; 2];
            rx.read_exact(&mut ok).await?;
            assert_eq!(&ok, b"OK");
            Ok::<_, anyhow::Error>(peer_key)
        };
        let (h_res, p_res) = timeout(Duration::from_secs(5), async {
            tokio::join!(host_pin, peer_pin)
        })
        .await?;
        assert!(h_res?.is_some());
        let first_key = p_res?;
        let (slot_id, saved_id, removed) = saved_pin.unwrap();
        assert_eq!(slot_id, ID);
        assert_eq!(saved_id.device_id, dev_id);
        assert_eq!(saved_id.effective_perms(), 0x5);
        assert!(removed.is_empty());

        // 2. PWP2 re-pairing same device_id updates the same slot and preserves custom View/perms.
        let mut custom_prev = saved_id.clone();
        custom_prev.grants = Grants::View;
        custom_prev.perms = Some(crate::pair::PERM_CLIPBOARD);
        let existing_peers = vec![(ID.to_owned(), custom_prev)];
        let mut failures = 0u32;
        let mut saved_pw: Option<(String, Identity, Vec<String>)> = None;
        let host_pw = async {
            let c = server.accept().await.unwrap().await?;
            let (tx, mut rx) = c.accept_bi().await?;
            let mut magic = [0u8; 4];
            rx.read_exact(&mut magic).await?;
            assert_eq!(&magic, b"PWP2");
            approve_password(
                c,
                tx,
                rx,
                &identity,
                Some("senha-forte".into()),
                &existing_peers,
                true,
                Grants::Desktop,
                |target, id, removed| {
                    saved_pw = Some((target.to_owned(), id.clone(), removed.to_vec()));
                    Ok(())
                },
                &mut failures,
            )
            .await
        };
        let peer_pw = async {
            let c = client
                .connect(server.local_addr()?, "stream.local")?
                .await?;
            let (mut tx, mut rx) = c.open_bi().await?;
            let (state_a, msg_a) = stream_access::spake2_pw_start_client("senha-forte")?;
            write_pair_intro(&mut tx, b"PWP2", "MacBook Renamed", Some(dev_id), &msg_a).await?;
            let mut status = [0u8; 1];
            rx.read_exact(&mut status).await?;
            assert_eq!(status, [1]);
            let mut len_buf = [0u8; 2];
            rx.read_exact(&mut len_buf).await?;
            let mut msg_b = vec![0u8; usize::from(u16::from_be_bytes(len_buf))];
            rx.read_exact(&mut msg_b).await?;
            let key = state_a.finish(&msg_b).unwrap();
            let binding = stream_access::export_binding(&c, stream_access::PW_EXPORTER_LABEL)?;
            tx.write_all(&stream_access::pair_tag(&key, b"client", &binding))
                .await?;
            let mut v_status = [0u8; 1];
            rx.read_exact(&mut v_status).await?;
            assert_eq!(v_status, [1]);
            let mut s_tag = [0u8; 32];
            rx.read_exact(&mut s_tag).await?;
            assert!(stream_access::verify_pair_tag(
                &key, b"server", &binding, &s_tag
            ));
            let mut peer_key = [0u8; 32];
            rx.read_exact(&mut peer_key).await?;
            tx.write_all(&[1u8]).await?;
            let mut ok = [0u8; 2];
            rx.read_exact(&mut ok).await?;
            assert_eq!(&ok, b"OK");
            Ok::<_, anyhow::Error>(peer_key)
        };
        let (h2_res, p2_res) = timeout(Duration::from_secs(5), async {
            tokio::join!(host_pw, peer_pw)
        })
        .await?;
        assert!(h2_res?.is_some());
        let second_key = p2_res?;
        let (slot2, updated_id, removed2) = saved_pw.unwrap();
        assert_eq!(slot2, ID);
        assert_eq!(updated_id.name, "MacBook Renamed");
        assert_eq!(updated_id.device_id, dev_id);
        assert_eq!(updated_id.grants, Grants::View);
        assert_eq!(updated_id.effective_perms(), crate::pair::PERM_CLIPBOARD);
        assert_ne!(updated_id.key, first_key);
        assert_eq!(updated_id.key, second_key);
        assert!(removed2.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn host_info_missing_permissions_peer_limit_byte_and_busy_reject() -> Result<()> {
        // 1. HostInfo backward-compatible serde default and explicit missing_permissions roundtrip.
        let legacy: HostInfo =
            serde_json::from_str(r#"{"name":"Mac","has_password":false,"v":4}"#)?;
        assert!(legacy.missing_permissions.is_empty());
        assert!(!legacy.mute_host && !legacy.only_virtual && legacy.clip == 0);
        let with_perms = HostInfo {
            name: "MacHost".into(),
            has_password: true,
            v: 4,
            busy: false,
            virtual_display: true,
            missing_permissions: vec!["screen_recording".into(), "accessibility".into()],
            mute_host: true,
            only_virtual: false,
            clip: 1,
        };
        let encoded = serde_json::to_vec(&with_perms)?;
        let decoded: HostInfo = serde_json::from_slice(&encoded)?;
        assert_eq!(
            decoded.missing_permissions,
            vec!["screen_recording", "accessibility"]
        );
        assert_eq!(decoded.clip, 1);

        // 2. classify_host_error suppresses explicit refusal and maps structured errors.
        assert!(classify_host_error(&anyhow::anyhow!("recusado")).is_none());
        assert_eq!(
            classify_host_error(&anyhow::anyhow!("host-missing-screen-recording: denied"))
                .unwrap()
                .0,
            "host-missing-screen-recording"
        );
        assert_eq!(
            classify_host_error(&anyhow::anyhow!("limite de aparelhos"))
                .unwrap()
                .0,
            "host-peer-limit"
        );

        // 3. MAX_PEERS returns distinct byte [3u8] in approve_pin.
        let identity = Identity::generate(Grants::Desktop)?;
        let (server, _, _) = net::server_with("127.0.0.1:0".parse()?, identity.clone())?;
        let mut client = Endpoint::client("127.0.0.1:0".parse()?)?;
        let mut roots = rustls::RootCertStore::empty();
        roots.add(identity.cert.clone().into())?;
        client.set_default_client_config(ClientConfig::with_root_certificates(Arc::new(roots))?);

        let full_peers: Vec<(String, Identity)> = (0..MAX_PEERS)
            .map(|i| {
                let mut id = identity.clone();
                id.name = format!("Peer{i}");
                id.device_id = format!("{i:032x}");
                (format!("{ID}-{i:016x}"), id)
            })
            .collect();
        let (_tx_cmd, mut rx_cmd) = mpsc::channel(1);
        let host_full = async {
            let c = server.accept().await.unwrap().await?;
            let (tx, mut rx) = c.accept_bi().await?;
            let mut magic = [0u8; 4];
            rx.read_exact(&mut magic).await?;
            approve_pin(
                c,
                tx,
                rx,
                &identity,
                &full_peers,
                true,
                |_, _, _| Ok(()),
                &mut rx_cmd,
            )
            .await
        };
        let peer_full = async {
            let c = client
                .connect(server.local_addr()?, "stream.local")?
                .await?;
            let (mut tx, mut rx) = c.open_bi().await?;
            let (_st, msg_a) = stream_access::spake2_pin_start_client("1234")?;
            write_pair_intro(
                &mut tx,
                b"PIN2",
                "ExtraDevice",
                Some("ffffffffffffffffffffffffffffffff"),
                &msg_a,
            )
            .await?;
            let mut status = [0u8; 1];
            rx.read_exact(&mut status).await?;
            Ok::<u8, anyhow::Error>(status[0])
        };
        let (h_full, p_full) = timeout(Duration::from_secs(5), async {
            tokio::join!(host_full, peer_full)
        })
        .await?;
        assert!(h_full.is_err());
        assert_eq!(p_full?, 3u8);

        // 4. reject_while_busy responds with BSY0 immediately to another client, and hands over
        // the new connection of the device that holds the session.
        let busy_srv = server.clone();
        let holder = [7u8; 32];
        let guard = tokio::spawn(async move { reject_while_busy(&busy_srv, None, &holder).await });
        for hello in [&b"CP2\x01"[..], &[9u8; 36][..]] {
            let c2 = client
                .connect(server.local_addr()?, "stream.local")?
                .await?;
            let (mut tx2, mut rx2) = c2.open_bi().await?;
            tx2.write_all(hello).await?;
            let mut tag = [0u8; 4];
            timeout(Duration::from_secs(2), rx2.read_exact(&mut tag)).await??;
            assert_eq!(&tag, b"BSY0");
        }
        let c3 = client
            .connect(server.local_addr()?, "stream.local")?
            .await?;
        let (mut tx3, _rx3) = c3.open_bi().await?;
        tx3.write_all(b"CP1\x00").await?;
        tx3.write_all(&holder).await?;
        let back = timeout(Duration::from_secs(2), guard).await??.unwrap();
        assert_eq!(&back.hello[..4], b"CP1\x00");
        assert_eq!(back.hello[4..], holder);
        server.close(0u32.into(), b"done");
        Ok(())
    }
}
