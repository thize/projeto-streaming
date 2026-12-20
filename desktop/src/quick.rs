use std::{
    io::{BufRead, BufReader, Write},
    net::{Ipv4Addr, SocketAddr, UdpSocket},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver},
};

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
            if key.to_string_lossy().starts_with("STREAM_") {
                cmd.env_remove(key);
            }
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
            .stderr(Stdio::null())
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
        let stdout = child.stdout.take().unwrap();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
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
#[test]
fn invalid_link() {
    assert!(split("stream://127.0.0.1:4343/not.valid").is_none());
    assert!(!private(Ipv4Addr::new(8, 8, 8, 8)));
    assert!(private(Ipv4Addr::new(100, 110, 60, 42)));
}
#[test]
#[ignore = "run next to the distribution stream executable"]
fn quick_session() {
    use std::time::Duration;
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

pub fn scan() -> Vec<SocketAddr> {
    let Ok(exe) = std::env::current_exe() else {
        return vec![];
    };
    let mut cmd =
        Command::new(exe.with_file_name(format!("stream{}", std::env::consts::EXE_SUFFIX)));
    quiet(&mut cmd);
    let Ok(out) = cmd.arg("nearby").output() else {
        return vec![];
    };
    let own = routes();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|s| format!("{s}:4343").parse().ok())
        .filter(|addr| !own.contains(addr))
        .collect()
}
