//! Optional macOS companion processes. Drop all input leases with their session.
use anyhow::{Context, Result, ensure};
use std::{
    io::Write,
    os::fd::OwnedFd,
    process::{Command, Stdio},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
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
pub fn audio(c: crate::audio::Route) -> Result<Stdio> {
    let (read, write) = std::os::unix::net::UnixStream::pair()?;
    read.set_nonblocking(true)?;
    let mut source = tokio::net::UnixStream::from_std(read)?;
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
            if let Ok(n) = enc.encode_float(&pcm, &mut packet[5..]) {
                if c.send_datagram(bytes::Bytes::copy_from_slice(&packet[..5 + n]))
                    .is_err()
                {
                    break;
                }
            }
            seq = seq.wrapping_add(1);
        }
    });
    Ok(Stdio::from(OwnedFd::from(write)))
}
pub struct Input {
    child: tokio::process::Child,
    pipe: tokio::process::ChildStdin,
    rx: engine::control::Sources,
}
impl Input {
    pub fn new(allow: bool) -> Result<Option<Self>> {
        if !allow || std::env::var("STREAM_INPUT").as_deref() != Ok("1") {
            return Ok(None);
        }
        let pid = std::env::var("STREAM_GAME_PID")?.parse::<i32>()?;
        ensure!(pid > 1);
        let mut child =
            tokio::process::Command::new(std::env::current_exe()?.with_file_name("game-input"))
                .arg(pid.to_string())
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .spawn()?;
        let pipe = child.stdin.take().context("pipe de controle")?;
        Ok(Some(Self {
            child,
            pipe,
            rx: Default::default(),
        }))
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
        if let Some(event) = self.rx.receive(p, true, std::time::Instant::now()) {
            let motion = event.motion;
            let cmd = format!(
                "{} {} {} {} {}\n",
                motion.held,
                event.buttons,
                u8::from(event.absolute && event.focused),
                motion.dx,
                motion.dy
            );
            self.pipe.write_all(cmd.as_bytes()).await?;
        }
        Ok(())
    }
}
