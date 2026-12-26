use std::{
    io::{BufRead, BufReader, Write},
    net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};

use crate::session_log;

fn private(ip: Ipv4Addr) -> bool {
    ip.is_private()
        || ip.is_loopback()
        || (ip.octets()[0] == 100 && (64..128).contains(&ip.octets()[1]))
}
pub fn routes() -> Vec<SocketAddr> {
    let mut list = Vec::new();
    for dst in ["192.168.1.1:4343", "10.0.0.1:4343", "100.100.100.100:4343"] {
        if let Ok(s) = UdpSocket::bind("0.0.0.0:0")
            && s.connect(dst).is_ok()
            && let Ok(SocketAddr::V4(a)) = s.local_addr()
            && private(*a.ip())
        {
            let addr = SocketAddr::from((*a.ip(), 4343));
            if !list.contains(&addr) {
                list.push(addr);
            }
        }
    }
    list.push("127.0.0.1:4343".parse().unwrap());
    list
}
#[allow(dead_code)]
pub fn parse_lan_ip(text: &str) -> Option<SocketAddr> {
    let ip: Ipv4Addr = text.parse().ok()?;
    let addr = SocketAddr::from((ip, 4343));
    stream_access::lan::local(addr).then_some(addr)
}
pub fn split(text: &str) -> Option<(SocketAddr, &str)> {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
    let (addr, token) = text.trim().strip_prefix("stream://")?.split_once('/')?;
    let addr: SocketAddr = addr.parse().ok()?;
    let SocketAddr::V4(v) = addr else { return None };
    if !private(*v.ip()) || v.port() == 0 || token.len() > 4096 {
        return None;
    }
    let (cert, key) = token.split_once('.')?;
    if B64.decode(key).ok()?.len() != 32 {
        return None;
    }
    rustls::RootCertStore::empty()
        .add(rustls::pki_types::CertificateDer::from(
            B64.decode(cert).ok()?,
        ))
        .ok()?;
    Some((addr, token))
}
pub fn quiet(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}
pub struct Share {
    child: Child,
    commands: mpsc::SyncSender<String>,
    pub lines: Receiver<String>,
    pub link: Option<String>,
}
impl Share {
    pub fn start(addr: SocketAddr, desktop: bool) -> std::io::Result<Self> {
        let mut this = Self::spawn(addr, "agent")?;
        this.reply(if desktop {
            "share desktop"
        } else {
            "share demo"
        })?;
        Ok(this)
    }
    pub fn exited(&mut self) -> Option<std::process::ExitStatus> {
        self.child.try_wait().ok().flatten()
    }
    pub fn reply(&mut self, line: &str) -> std::io::Result<()> {
        self.commands
            .try_send(line.to_owned())
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::WouldBlock, "host ocupado"))
    }
    pub fn spawn(addr: SocketAddr, mode: &str) -> std::io::Result<Self> {
        Self::configured(addr, mode, &[])
    }
    pub fn configured(
        addr: SocketAddr,
        mode: &str,
        options: &[(&str, String)],
    ) -> std::io::Result<Self> {
        let mut cmd = Command::new(
            std::env::current_exe()?
                .with_file_name(format!("stream{}", std::env::consts::EXE_SUFFIX)),
        );
        quiet(&mut cmd);
        for (key, _) in std::env::vars_os() {
            if key.to_string_lossy().starts_with("STREAM_") && !kept(&key.to_string_lossy()) {
                cmd.env_remove(key);
            }
        }
        if std::env::var("STREAM_RESUME").as_deref() == Ok("1") {
            cmd.env("STREAM_RESUME", "1");
        }
        if let Some(dir) = sanitize_report_dir(std::env::var_os("STREAM_REPORT_DIR")) {
            cmd.env("STREAM_REPORT_DIR", dir);
        }
        if let Some(log_dir) = std::env::var_os("STREAM_LOG_DIR") {
            cmd.env("STREAM_LOG_DIR", log_dir);
        }
        let debug_logs = crate::settings::AppSettings::load_default().debug_logs
            || std::env::var("STREAM_DEBUG_LOG").as_deref() == Ok("1");
        if debug_logs {
            cmd.env("STREAM_DEBUG_LOG", "1");
        }
        if mode == "available" && std::env::var("STREAM_CPU_FALLBACK").as_deref() == Ok("1") {
            cmd.env("STREAM_ENCODER", "libx264").env("STREAM_FPS", "30");
        }
        for (key, value) in options {
            cmd.env(key, value);
        }
        cmd.args([mode, &addr.to_string()])
            .env("STREAM_UI_VIEW", "1")
            .env("STREAM_RELIABLE", "1")
            .env("STREAM_SECONDS", "600");
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        // A stalled remote reader must never block the launcher or its Pause button.
        let (commands, input) = mpsc::sync_channel::<String>(4);
        let mut stdin = child.stdin.take().unwrap();
        std::thread::spawn(move || {
            for line in input {
                if writeln!(stdin, "{line}").is_err() || line == "quit" {
                    break;
                }
            }
        });
        let (tx, lines) = mpsc::sync_channel(16);
        let tx_err = tx.clone();
        let stdout = child.stdout.take().unwrap();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        if let Some(stderr) = child.stderr.take() {
            session_log::init("launcher-host", debug_logs);
            std::thread::spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    session_log::record_stderr_line("host", &line);
                    let trimmed = line.trim();
                    if trimmed.starts_with("host-error ")
                        || trimmed.starts_with("capture-failed")
                        || trimmed.starts_with("permission-missing ")
                    {
                        let _ = tx_err.try_send(trimmed.to_owned());
                    }
                }
            });
        }
        Ok(Self {
            child,
            commands,
            lines,
            link: None,
        })
    }
}
impl Drop for Share {
    fn drop(&mut self) {
        let _ = self.reply("quit");
        for _ in 0..40 {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
fn sanitize_report_dir(raw: Option<std::ffi::OsString>) -> Option<std::ffi::OsString> {
    let raw = raw?;
    let text = raw.to_str()?.trim();
    if text.is_empty() || text.chars().any(char::is_control) {
        return None;
    }
    let path = std::path::Path::new(text);
    if path.components().any(|c| {
        matches!(c, std::path::Component::ParentDir)
            || matches!(
                c,
                std::path::Component::Prefix(p)
                    if !matches!(
                        p.kind(),
                        std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)
                    )
            )
    }) {
        return None;
    }
    std::fs::symlink_metadata(path)
        .ok()
        .filter(|m| m.is_dir())
        .map(|_| std::ffi::OsString::from(text))
}
#[test]
fn invalid_link() {
    assert!(split("stream://127.0.0.1:4343/not.valid").is_none());
    assert!(!private(Ipv4Addr::new(8, 8, 8, 8)));
    assert!(private(Ipv4Addr::new(100, 110, 60, 42)));
}
#[test]
fn lan_ip_validation() {
    assert_eq!(
        parse_lan_ip("192.168.1.50"),
        Some("192.168.1.50:4343".parse().unwrap())
    );
    assert_eq!(
        parse_lan_ip("10.0.0.5"),
        Some("10.0.0.5:4343".parse().unwrap())
    );
    assert_eq!(
        parse_lan_ip("127.0.0.1"),
        Some("127.0.0.1:4343".parse().unwrap())
    );
    assert_eq!(
        parse_lan_ip("100.64.0.1"),
        Some("100.64.0.1:4343".parse().unwrap())
    );
    for invalid in [
        "",
        "0.0.0.0",
        "8.8.8.8",
        "100.128.0.1",
        "169.254.1.1",
        "224.0.0.1",
        "255.255.255.255",
        " 192.168.1.50",
        "192.168.1.50 ",
        "192.168.1.50\n",
        "192.168.1.50 junk",
        "192.168.1.50:4343",
        "::1",
        "localhost",
        "host.local",
    ] {
        assert!(parse_lan_ip(invalid).is_none(), "{invalid}");
    }
}
#[test]
fn report_dir_sanitization() {
    let dir = std::env::temp_dir().join(format!("stream-qtest-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir(&dir).unwrap();
    assert_eq!(
        sanitize_report_dir(Some(dir.as_os_str().to_owned())),
        Some(dir.as_os_str().to_owned())
    );
    assert!(sanitize_report_dir(Some("../rel".into())).is_none());
    assert!(sanitize_report_dir(Some("".into())).is_none());
    assert!(sanitize_report_dir(Some("bad\ndir".into())).is_none());
    let missing = dir.join("missing");
    assert!(sanitize_report_dir(Some(missing.into_os_string())).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
#[ignore = "run next to the distribution stream executable"]
fn quick_session() {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let addr = socket.local_addr().unwrap();
    drop(socket);
    let share = Share::start(addr, false).unwrap();
    let read = || share.lines.recv_timeout(Duration::from_secs(6)).unwrap();
    assert!(read().starts_with("Host "));
    let link = format!("stream://{addr}/{}", read());
    let (dest, token) = split(&link).expect("valid private invitation");
    assert_eq!(dest, addr);
    let exe = std::env::current_exe()
        .unwrap()
        .with_file_name(format!("stream{}", std::env::consts::EXE_SUFFIX));
    let mut player = Command::new(exe)
        .args(["verify", &dest.to_string()])
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(player.stdin.take().unwrap(), "{token}").unwrap();
    assert_eq!(read(), "connecting");
    std::thread::sleep(Duration::from_secs(4));
    let stopped = std::time::Instant::now();
    drop(share);
    let output = player.wait_with_output().unwrap();
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(
        log.contains("delivered: ") && !log.contains("delivered: 0,"),
        "no media"
    );
    assert!(stopped.elapsed() < Duration::from_secs(8));
    UdpSocket::bind(addr).expect("port released");
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredHost {
    pub address: SocketAddr,
    pub name: String,
    pub has_password: bool,
    pub busy: bool,
    pub virtual_display: bool,
    pub via_tailscale: bool,
}

#[derive(Clone, Debug, serde::Deserialize, PartialEq, Eq)]
pub struct HostProbeResult {
    pub endpoint: String,
    pub online: bool,
    #[serde(default)]
    pub busy: bool,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub has_password: bool,
    #[serde(default)]
    pub virtual_display: bool,
    #[serde(default)]
    pub rtt_ms: Option<u32>,
}

pub const PERM_CONTROL: u32 = 1 << 0;
pub const PERM_CLIPBOARD: u32 = 1 << 1;
pub const PERM_MICROPHONE: u32 = 1 << 2;
pub const PERM_WEBCAM: u32 = 1 << 3;
pub const PERM_DISPLAY: u32 = 1 << 4;
pub const PERM_APPS: u32 = 1 << 5;
pub const PERM_ALL: u32 = 0x3f;

pub fn parse_perms_hex(raw: &str) -> Option<u32> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let val = if let Some(hex) = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
    {
        u32::from_str_radix(hex, 16).ok()?
    } else {
        u32::from_str_radix(trimmed, 16)
            .ok()
            .or_else(|| trimmed.parse::<u32>().ok())?
    };
    (val & !PERM_ALL == 0).then_some(val)
}

#[derive(Clone, Debug, serde::Deserialize, PartialEq, Eq)]
pub struct HostPeer {
    pub id: String,
    pub profile: String,
    pub revision: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub perms: String,
}

impl HostPeer {
    pub fn perms_mask(&self) -> u32 {
        if let Some(m) = parse_perms_hex(&self.perms) {
            return m;
        }
        match self.profile.as_str() {
            "View" => 0,
            _ => PERM_ALL,
        }
    }
}

fn stream_bin() -> anyhow::Result<std::path::PathBuf> {
    Ok(std::env::current_exe()?.with_file_name(format!("stream{}", std::env::consts::EXE_SUFFIX)))
}

pub(crate) fn parse_nearby_info_line(line: &str, own: &[SocketAddr]) -> Option<DiscoveredHost> {
    let mut parts = line.splitn(6, '\t');
    let ip = parts.next()?.trim();
    let addr: SocketAddr = format!("{ip}:4343").parse().ok()?;
    if own.contains(&addr) {
        return None;
    }
    let name = parts.next().unwrap_or("").trim().to_owned();
    let has_password = parts.next().unwrap_or("0").trim() == "1";
    let busy = parts.next().unwrap_or("0").trim() == "1";
    let virtual_display = parts.next().unwrap_or("0").trim() == "1";
    let via_tailscale = parts.next().unwrap_or("lan").trim() == "tailscale";
    Some(DiscoveredHost {
        address: addr,
        name: if name.is_empty() {
            format!("PC {ip}")
        } else {
            name
        },
        has_password,
        busy,
        virtual_display,
        via_tailscale,
    })
}

/// Says when the next automatic search is due: none during a session, one at once after it
/// or when the window shows up again, then every 5 s, or 60 s with the window out of sight.
#[derive(Default)]
pub struct ScanClock {
    last: Option<Instant>,
    visible: bool,
}

impl ScanClock {
    pub fn due(&mut self, now: Instant, busy: bool, visible: bool) -> bool {
        if busy || (visible && !self.visible) {
            self.last = None;
        }
        self.visible = visible;
        let every = Duration::from_secs(if visible { 5 } else { 60 });
        if busy || self.last.is_some_and(|t| now.duration_since(t) < every) {
            return false;
        }
        self.last = Some(now);
        true
    }
}

/// `fresh` also asks Tailscale again instead of using what it said a moment ago.
pub fn scan_info(fresh: bool) -> Vec<DiscoveredHost> {
    let Ok(exe) = stream_bin() else {
        return vec![];
    };
    let mut cmd = Command::new(exe);
    quiet(&mut cmd);
    cmd.arg("nearby-info");
    if fresh {
        cmd.arg("fresh");
    }
    let Ok(out) = cmd.output() else {
        return vec![];
    };
    let own = routes();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| parse_nearby_info_line(line, &own))
        .collect()
}

pub fn probe_hosts(addrs: &[SocketAddr]) -> Vec<HostProbeResult> {
    if addrs.is_empty() {
        return vec![];
    }
    let Ok(exe) = stream_bin() else {
        return vec![];
    };
    let mut cmd = Command::new(exe);
    quiet(&mut cmd);
    cmd.arg("probe-hosts");
    for addr in addrs.iter().take(64) {
        cmd.arg(addr.to_string());
    }
    let Ok(out) = cmd.output() else {
        return vec![];
    };
    if !out.status.success() {
        return vec![];
    }
    serde_json::from_slice(&out.stdout).unwrap_or_default()
}

/// 100.64.0.0/10 and fd7a:115c:a1e0::/48.
pub fn tailscale_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.octets()[0] == 100 && (64..128).contains(&v4.octets()[1]),
        IpAddr::V6(v6) => v6.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
    }
}

pub fn relayed(ip: IpAddr) -> bool {
    let Ok(exe) = stream_bin() else {
        return false;
    };
    let mut cmd = Command::new(exe);
    quiet(&mut cmd);
    cmd.args(["relay-check", &ip.to_string()])
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "relayed")
}

pub fn host_password_status() -> bool {
    let Ok(exe) = stream_bin() else {
        return false;
    };
    let mut cmd = Command::new(exe);
    quiet(&mut cmd);
    cmd.args(["host-password", "status"])
        .output()
        .is_ok_and(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).trim() == "set")
}

pub fn set_host_password(password: &str) -> anyhow::Result<()> {
    anyhow::ensure!(
        stream_access::valid_host_password(password),
        "A senha deve ter de 4 a 128 caracteres sem espaços nas pontas."
    );
    let mut cmd = Command::new(stream_bin()?);
    quiet(&mut cmd);
    let mut child = cmd
        .args(["host-password", "set"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        writeln!(stdin, "{password}")?;
        stdin.flush()?;
    }
    let out = child.wait_with_output()?;
    anyhow::ensure!(out.status.success(), "Não foi possível salvar a senha.");
    Ok(())
}

pub fn clear_host_password() -> anyhow::Result<()> {
    let mut cmd = Command::new(stream_bin()?);
    quiet(&mut cmd);
    let status = cmd.args(["host-password", "clear"]).status()?;
    anyhow::ensure!(status.success(), "Não foi possível remover a senha.");
    Ok(())
}

pub fn host_permissions() -> anyhow::Result<Vec<HostPeer>> {
    let mut cmd = Command::new(stream_bin()?);
    quiet(&mut cmd);
    let out = cmd.arg("permissions").output()?;
    anyhow::ensure!(out.status.success(), "Cofre indisponível.");
    Ok(serde_json::from_slice(&out.stdout)?)
}

pub fn revoke_host_peer(id: &str, revision: &str) -> anyhow::Result<()> {
    let mut cmd = Command::new(stream_bin()?);
    quiet(&mut cmd);
    let out = cmd.args(["revoke-peer", id, revision]).output()?;
    anyhow::ensure!(
        out.status.success(),
        "A autorização mudou ou o cofre recusou a revogação."
    );
    Ok(())
}

pub fn set_host_peer_perms(id: &str, revision: &str, mask: u32) -> anyhow::Result<()> {
    let mut cmd = Command::new(stream_bin()?);
    quiet(&mut cmd);
    let hex = format!("0x{:x}", mask & PERM_ALL);
    let out = cmd.args(["set-peer-perms", id, revision, &hex]).output()?;
    anyhow::ensure!(
        out.status.success(),
        "Não foi possível atualizar as permissões deste dispositivo."
    );
    Ok(())
}

#[allow(dead_code)]
pub fn scan() -> Vec<SocketAddr> {
    scan_info(false).into_iter().map(|h| h.address).collect()
}

#[test]
fn parse_nearby_info_line_reads_password_and_tailscale_flags() {
    let own: Vec<SocketAddr> = vec!["192.168.1.10:4343".parse().unwrap()];
    let with_pw =
        parse_nearby_info_line("100.110.60.42\tDESKTOP-UBL9KTP\t1\t0\t1\ttailscale", &own)
            .expect("host with password");
    assert_eq!(with_pw.address, "100.110.60.42:4343".parse().unwrap());
    assert_eq!(with_pw.name, "DESKTOP-UBL9KTP");
    assert!(with_pw.has_password);
    assert!(!with_pw.busy);
    assert!(with_pw.virtual_display);
    assert!(with_pw.via_tailscale);

    let without_pw = parse_nearby_info_line("192.168.1.55\t\t0\t1\t0\tlan", &own)
        .expect("host without password");
    assert_eq!(without_pw.address, "192.168.1.55:4343".parse().unwrap());
    assert_eq!(without_pw.name, "PC 192.168.1.55");
    assert!(!without_pw.has_password);
    assert!(without_pw.busy);
    assert!(!without_pw.virtual_display);
    assert!(!without_pw.via_tailscale);

    assert!(parse_nearby_info_line("192.168.1.10\tSELF\t1\t0\t0\tlan", &own).is_none());
}

#[test]
fn scan_clock_follows_window_and_session() {
    let start = Instant::now();
    let at = |secs| start + Duration::from_secs(secs);
    let mut clock = ScanClock::default();
    assert!(clock.due(at(0), false, true));
    assert!(!clock.due(at(4), false, true));
    assert!(clock.due(at(5), false, true));
    assert!(!clock.due(at(64), false, false));
    assert!(clock.due(at(65), false, false));
    assert!(clock.due(at(66), false, true));
    assert!(!clock.due(at(200), true, true));
    assert!(clock.due(at(201), false, true));
}

/// What the Linux package sets to adapt the Host to the machine survives the cleanup.
fn kept(key: &str) -> bool {
    cfg!(target_os = "linux")
        && matches!(
            key,
            "STREAM_HW"
                | "STREAM_ACCEPT"
                | "STREAM_FPS"
                | "STREAM_KBPS"
                | "STREAM_SYSTEM_FFPLAY"
                | "STREAM_LINUX_PLAYER"
                | "STREAM_LINUX_DECODER"
                | "STREAM_LINUX_CAPTURE"
                | "STREAM_LINUX_INPUT"
        )
}

#[test]
fn tailscale_ranges() {
    for ip in ["100.64.0.1", "100.127.255.254", "fd7a:115c:a1e0::1"] {
        assert!(tailscale_ip(ip.parse().unwrap()), "{ip}");
    }
    for ip in [
        "100.63.0.1",
        "100.128.0.1",
        "192.168.1.2",
        "fd7a:115c:a1e1::1",
    ] {
        assert!(!tailscale_ip(ip.parse().unwrap()), "{ip}");
    }
}
