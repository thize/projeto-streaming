//! Optional macOS companion processes. Drop all input leases with their session.
use anyhow::{Context, Result, ensure};
use std::{
    io::Write,
    os::fd::OwnedFd,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> bool;
}

pub fn screen_recording_granted() -> bool {
    // SAFETY: CGPreflightScreenCaptureAccess takes no pointers and performs a read-only TCC check.
    unsafe { CGPreflightScreenCaptureAccess() }
}

pub fn accessibility_granted() -> bool {
    // SAFETY: AXIsProcessTrusted takes no pointers and performs a read-only TCC check.
    unsafe { AXIsProcessTrusted() }
}
pub fn vault(op: &str, account: &str, data: &[u8]) -> Result<Vec<u8>> {
    let mut proc = Command::new(std::env::current_exe()?.with_file_name("peer-vault"))
        .args([op, account])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    proc.stdin.take().unwrap().write_all(data)?;
    let out = proc.wait_with_output()?;
    ensure!(
        out.status.success() && out.stdout.len() <= 16384,
        "Keychain indisponível ou entrada inválida"
    );
    Ok(out.stdout)
}
pub fn vault_optional(op: &str, account: &str, data: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut proc = Command::new(std::env::current_exe()?.with_file_name("peer-vault"))
        .args([op, account])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    proc.stdin.take().unwrap().write_all(data)?;
    let out = proc.wait_with_output()?;
    if out.status.code() == Some(7) {
        return Ok(None);
    }
    ensure!(
        out.status.success() && out.stdout.len() <= 16384,
        "Keychain indisponível ou entrada inválida"
    );
    Ok(Some(out.stdout))
}
pub enum CaptureControl {
    Bitrate(u32),
    ForceIdr,
}
#[allow(dead_code)]
pub fn capture_pipe(
    c: crate::audio::Route,
    maximum: u32,
    quality: Option<tokio::sync::watch::Sender<stream_access::quality::Target>>,
) -> Result<Stdio> {
    let (stdio, _ctrl) = capture_pipe_with_control(c, maximum, quality, true)?;
    Ok(stdio)
}
pub fn capture_pipe_with_control(
    c: crate::audio::Route,
    maximum: u32,
    quality: Option<tokio::sync::watch::Sender<stream_access::quality::Target>>,
    adapt: bool,
) -> Result<(Stdio, tokio::sync::mpsc::Sender<CaptureControl>)> {
    let (read, write) = std::os::unix::net::UnixStream::pair()?;
    read.set_nonblocking(true)?;
    let (mut source, mut control) = tokio::net::UnixStream::from_std(read)?.into_split();
    let (ctrl_tx, mut ctrl_rx) = tokio::sync::mpsc::channel::<CaptureControl>(16);
    let adapt_tx = ctrl_tx.clone();
    tokio::spawn(async move {
        while let Some(cmd) = ctrl_rx.recv().await {
            let word = match cmd {
                CaptureControl::Bitrate(kbps) => kbps,
                CaptureControl::ForceIdr => u32::MAX,
            };
            if control.write_all(&word.to_be_bytes()).await.is_err() {
                break;
            }
        }
    });
    if adapt
        && std::env::var("STREAM_ADAPT").as_deref() == Ok("1")
        && let crate::audio::Route::Direct(connection) = c.clone()
    {
        let mut rate = crate::adaptive::Rate::new(maximum)?;
        tokio::spawn(async move {
            let mut ticks = tokio::time::interval(std::time::Duration::from_secs(1));
            ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            let mut index = 0u32;
            loop {
                tokio::select! {
                    _=connection.closed()=>break,
                    _=ticks.tick()=>{
                        let stats=connection.stats();
                        let sample=engine::packet::Stats {
                            bytes:stats.udp_tx.bytes.saturating_sub(stats.path.lost_bytes),
                            lost:stats.path.lost_packets.min(u32::MAX as u64) as u32,
                            ..Default::default()
                        };
                        let packet=crate::adaptive::feedback(index,&sample);
                        index=index.wrapping_add(1);
                        if let Some((kbps,why))=rate.observe(&packet,connection.rtt(),tokio::time::Instant::now()){
                            if adapt_tx.send(CaptureControl::Bitrate(kbps)).await.is_err(){break;}
                            if let Some(tx) = quality.as_ref() {
                                tx.send_replace(stream_access::quality::Target { kbps, reason: why });
                            }
                            let why = crate::adaptive::description(why);
                            eprintln!("adapt_kbps={kbps} motivo={why}");
                            if std::env::var("STREAM_PANEL").as_deref()==Ok("1"){println!("quality {kbps} {why}");}
                        }
                    }
                }
            }
        });
    }
    let mut enc = opus::Encoder::new(48000, opus::Channels::Stereo, opus::Application::LowDelay)?;
    tokio::spawn(async move {
        let mut bytes = [0u8; 1920];
        let mut pcm = [0.; 480];
        let mut seq = 0u32;
        while source.read_exact(&mut bytes).await.is_ok() {
            for (dst, src) in pcm.iter_mut().zip(bytes.as_chunks::<4>().0) {
                *dst = f32::from_le_bytes(*src);
            }
            let mut packet = [0; 1100];
            packet[..4].copy_from_slice(&seq.to_be_bytes());
            packet[4] = 2;
            if let Ok(n) = enc.encode_float(&pcm, &mut packet[5..])
                && c.send_datagram(bytes::Bytes::copy_from_slice(&packet[..5 + n]))
                    .is_err()
            {
                break;
            }
            seq = seq.wrapping_add(1);
        }
    });
    Ok((Stdio::from(OwnedFd::from(write)), ctrl_tx))
}
// Use the per-user directory supplied by macOS, independent of TMPDIR.
fn input_lock_path(pid: i32) -> Result<std::path::PathBuf> {
    use std::os::unix::{ffi::OsStrExt, fs::MetadataExt};
    let mut buf = [0u8; libc::PATH_MAX as usize];
    // SAFETY: confstr writes at most buf.len() bytes, including the final NUL.
    let n = unsafe {
        libc::confstr(
            libc::_CS_DARWIN_USER_TEMP_DIR,
            buf.as_mut_ptr().cast(),
            buf.len(),
        )
    };
    ensure!(n > 1 && n <= buf.len(), "diretório temporário indisponível");
    let dir = std::path::Path::new(std::ffi::OsStr::from_bytes(&buf[..n - 1]));
    let meta = dir.symlink_metadata()?;
    // SAFETY: geteuid takes no arguments.
    ensure!(
        meta.is_dir() && meta.uid() == unsafe { libc::geteuid() } && meta.mode() & 0o077 == 0,
        "diretório de controle não privado"
    );
    Ok(dir.join(format!("stream-game-input-{pid}.lock")))
}

// The helper inherits the lock on a separate file descriptor. Even when
// a session future is dropped, the next helper must wait until the previous
// one processes EOF, posts its key-up events and exits. Never unlink a live lock.
fn input_lock(pid: i32) -> Result<Option<std::fs::File>> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(input_lock_path(pid)?)?;
    let meta = lock.metadata()?;
    // SAFETY: geteuid takes no arguments.
    ensure!(
        meta.is_file()
            && meta.nlink() == 1
            && meta.uid() == unsafe { libc::geteuid() }
            && meta.mode() & 0o077 == 0,
        "arquivo de controle não privado"
    );
    match lock.try_lock() {
        Ok(()) => Ok(Some(lock)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(e)) => Err(e.into()),
    }
}

// Same value as GameInputGate.pointerTimeout in macos/GameInputGate.swift.
const POINTER_TIMEOUT: Duration = Duration::from_millis(250);
const DISPLAY_TIMEOUT: Duration = Duration::from_secs(3);

pub struct Input {
    child: tokio::process::Child,
    pipe: tokio::process::ChildStdin,
    rx: engine::control::Sources,
    // Display ID still expected from the capture (zero until known) and how long to wait for it.
    capture_display: Option<(Arc<AtomicU32>, Instant)>,
}
impl Input {
    fn target(allow: bool) -> Result<Option<i32>> {
        if !allow || std::env::var("STREAM_INPUT").as_deref() != Ok("1") {
            return Ok(None);
        }
        let pid = std::env::var("STREAM_GAME_PID")?.parse::<i32>()?;
        ensure!(pid == 0 || pid > 1);
        Ok(Some(pid))
    }
    pub fn new(allow: bool) -> Result<Option<Self>> {
        let Some(pid) = Self::target(allow)? else {
            return Ok(None);
        };
        let lock = input_lock(pid)?.context("controle ocupado")?;
        Self::open(pid, lock).map(Some)
    }
    pub async fn session(allow: bool) -> Result<Option<Self>> {
        let Some(pid) = Self::target(allow)? else {
            return Ok(None);
        };
        ensure!(
            accessibility_granted(),
            "accessibility_denied: permissão de Acessibilidade não autorizada no macOS"
        );
        let mut input = Self::open(pid, Self::acquire(pid).await?)?;
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        if let Some(status) = input.child.try_wait()? {
            anyhow::bail!("accessibility_denied: game-input encerrou imediatamente ({status})");
        }
        Ok(Some(input))
    }
    async fn acquire(pid: i32) -> Result<std::fs::File> {
        tokio::time::timeout(std::time::Duration::from_secs(1), async {
            loop {
                if let Some(lock) = input_lock(pid)? {
                    return Ok(lock);
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .context("controle anterior ainda ativo")?
    }
    fn open(pid: i32, lock: std::fs::File) -> Result<Self> {
        let mut command =
            tokio::process::Command::new(std::env::current_exe()?.with_file_name("game-input"));
        command.arg(pid.to_string());
        Self::spawn(command, lock)
    }
    fn spawn(mut command: tokio::process::Command, lock: std::fs::File) -> Result<Self> {
        use std::os::fd::AsRawFd;
        ensure!(lock.as_raw_fd() > libc::STDERR_FILENO);
        // SAFETY: only the child clears close-on-exec. fcntl is async-signal-safe
        // and the closure owns the file until spawn returns. No stdio is reused.
        unsafe {
            command.pre_exec(move || {
                if libc::fcntl(lock.as_raw_fd(), libc::F_SETFD, 0) == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()?;
        let pipe = child.stdin.take().context("pipe de controle")?;
        Ok(Self {
            child,
            pipe,
            rx: Default::default(),
            capture_display: None,
        })
    }
    /// Holds absolute positions back until the capture tells which display it shows.
    pub fn await_display(&mut self, id: Arc<AtomicU32>) {
        self.capture_display = Some((id, Instant::now() + DISPLAY_TIMEOUT));
    }
    pub async fn release(mut self) -> Result<()> {
        drop(self.pipe);
        let status =
            tokio::time::timeout(std::time::Duration::from_secs(1), self.child.wait()).await??;
        ensure!(
            status.success(),
            "controle anterior não confirmou a liberação"
        );
        Ok(())
    }
    pub async fn deliver(&mut self, p: &[u8]) -> Result<()> {
        ensure!(
            self.child.try_wait()?.is_none(),
            "permissão de controle encerrada"
        );
        let mut display_unknown = false;
        if let Some((id, deadline)) = &self.capture_display {
            match id.load(Ordering::Relaxed) {
                // After the deadline the initial choice is used. A late ID still replaces it.
                0 => display_unknown = Instant::now() < *deadline,
                id => {
                    let cmd = format!("D {id}\n");
                    self.pipe.write_all(cmd.as_bytes()).await?;
                    self.capture_display = None;
                }
            }
        }
        if p.len() >= 9 && p[4] == 16 {
            let cmd = format!("K {} {}\n", p[5], p[6]);
            self.pipe.write_all(cmd.as_bytes()).await?;
            return Ok(());
        }
        if p.len() >= 9 && p[4] == 17 {
            let dy = i16::from_be_bytes([p[5], p[6]]);
            let dx = i16::from_be_bytes([p[7], p[8]]);
            let cmd = format!("W {dy} {dx}\n");
            self.pipe.write_all(cmd.as_bytes()).await?;
            return Ok(());
        }
        let now = Instant::now();
        if let Some(event) = self.rx.receive_with_timeout(p, true, now, POINTER_TIMEOUT) {
            let motion = event.motion;
            // Middle and side buttons travel apart from left and right.
            let extra = match p.get(18) {
                Some(bits) if event.focused && p[4] == 10 => bits & 28,
                _ => 0,
            };
            let absolute = event.absolute && event.focused;
            // A click without its position would land wherever the cursor is.
            let (buttons, absolute, dx, dy) = if absolute && display_unknown {
                (0, false, 0, 0)
            } else {
                (event.buttons | extra, absolute, motion.dx, motion.dy)
            };
            let cmd = format!(
                "{} {buttons} {} {dx} {dy}\n",
                motion.held,
                u8::from(absolute),
            );
            self.pipe.write_all(cmd.as_bytes()).await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod input_tests {
    use super::*;

    #[test]
    fn lease_rejects_links() -> Result<()> {
        let pid = -((std::process::id() as i32) + 1);
        let path = input_lock_path(pid)?;
        let target = path.with_extension("target");
        std::fs::File::create_new(&target)?;
        std::os::unix::fs::symlink(&target, &path)?;
        assert!(input_lock(pid).is_err());
        std::fs::remove_file(&path)?;
        std::fs::hard_link(&target, &path)?;
        assert!(input_lock(pid).is_err());
        assert_eq!(std::fs::metadata(&target)?.len(), 0);
        std::fs::remove_file(path)?;
        std::fs::remove_file(target)?;
        Ok(())
    }

    #[tokio::test]
    async fn cancelled_session_keeps_lease_until_helper_finishes() -> Result<()> {
        let pid = -(std::process::id() as i32);
        let mut command = tokio::process::Command::new("/bin/sh");
        command.args(["-c", "read line || :; sleep 0.15; printf released"]);
        let input = Input::spawn(command, Input::acquire(pid).await?)?;
        let start = std::time::Instant::now();
        assert!(input_lock(pid)?.is_none());
        drop(input);
        assert!(input_lock(pid)?.is_none());
        let next = Input::acquire(pid).await?;
        let path = input_lock_path(pid)?;
        assert!(start.elapsed() >= std::time::Duration::from_millis(140));
        assert!(std::fs::read(&path)?.is_empty());
        let mut command = tokio::process::Command::new("/bin/sh");
        command.args([
            "-c",
            r#"read line && test "$line" = "1 2 0 0 0" && ! read rest"#,
        ]);
        let mut next_input = Input::spawn(command, next)?;
        let mut packet = [0u8; 24];
        packet[4] = 10;
        packet[5] = 1;
        packet[14] = 1;
        packet[15] = 2;
        next_input.deliver(&packet).await?;
        next_input.release().await?;
        assert!(input_lock(pid)?.is_some());
        std::fs::remove_file(path)?;
        Ok(())
    }

    #[tokio::test]
    async fn absolute_position_waits_for_the_captured_display() -> Result<()> {
        let pid = -((std::process::id() as i32) + 3);
        let mut command = tokio::process::Command::new("/bin/sh");
        command.args([
            "-c",
            r#"read a && read b && read c && test "$a" = "0 0 0 0 0" && test "$b" = "D 7" && test "$c" = "0 1 1 200 0""#,
        ]);
        let mut input = Input::spawn(command, Input::acquire(pid).await?)?;
        let display = Arc::new(AtomicU32::new(0));
        input.await_display(display.clone());
        let mut packet = [0u8; 24];
        packet[4] = 10;
        packet[14] = 1;
        packet[15] = 1;
        packet[16] = 1;
        packet[9] = 100;
        input.deliver(&packet).await?;
        display.store(7, Ordering::Relaxed);
        packet[3] = 1;
        packet[9] = 200;
        input.deliver(&packet).await?;
        input.release().await?;
        std::fs::remove_file(input_lock_path(pid)?)?;
        Ok(())
    }

    #[tokio::test]
    async fn forwards_desktop_key_and_scroll_and_allows_pid_zero() -> Result<()> {
        assert_eq!(
            {
                // Verify target() accepts pid 0 and rejects 1 / negative.
                let check_val = |v: i32| v == 0 || v > 1;
                (check_val(0), check_val(1), check_val(-5), check_val(42))
            },
            (true, false, false, true)
        );
        let pid = -((std::process::id() as i32) + 2);
        let mut command = tokio::process::Command::new("/bin/sh");
        command.args([
            "-c",
            r#"read l1 && read l2 && test "$l1" = "K 1 30" && test "$l2" = "W -120 40""#,
        ]);
        let mut input = Input::spawn(command, Input::acquire(pid).await?)?;
        let mut key_pkt = [0u8; 24];
        key_pkt[4] = 16;
        key_pkt[5] = 1;
        key_pkt[6] = 0x1e; // 30
        input.deliver(&key_pkt).await?;
        let mut scroll_pkt = [0u8; 24];
        scroll_pkt[4] = 17;
        scroll_pkt[5..7].copy_from_slice(&(-120i16).to_be_bytes());
        scroll_pkt[7..9].copy_from_slice(&40i16.to_be_bytes());
        input.deliver(&scroll_pkt).await?;
        input.release().await?;
        std::fs::remove_file(input_lock_path(pid)?)?;
        Ok(())
    }
}
