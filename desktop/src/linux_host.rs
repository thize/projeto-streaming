//! Native screen capture of the Linux host (`native/stream-capture`): where the image comes from,
//! which encoder to use and how the process is started.
use anyhow::{Context, Result, bail, ensure};
use std::sync::Mutex;

pub type Region = (i32, i32, u32, u32);

#[derive(Debug, PartialEq, Eq)]
pub enum Source {
    X11 {
        display: String,
        region: Option<Region>,
    },
    Window {
        display: String,
        id: u64,
    },
    Portal,
    /// Without a number, the first card that shows something.
    Kms {
        card: Option<u32>,
    },
    Test {
        size: String,
    },
}

/// What the environment says about the session.
#[derive(Default)]
pub struct Screen<'a> {
    /// `STREAM_LINUX_CAPTURE`: auto, x11, portal, kms or test.
    pub forced: Option<&'a str>,
    /// `STREAM_DISPLAY_KEY`: `x11:NAME` picks one monitor, `portal` asks the system.
    pub key: Option<&'a str>,
    pub display: Option<&'a str>,
    pub wayland: bool,
    pub window: Option<&'a str>,
}

/// Only a local X server: x11 capture must never reach over the network.
pub fn local_display(display: &str) -> bool {
    let Some(rest) = display.strip_prefix(':') else {
        return false;
    };
    rest.len() <= 12
        && rest.split('.').count() <= 2
        && rest
            .split('.')
            .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
}

pub fn wayland_session(kind: Option<&str>, wayland_display: Option<&str>) -> bool {
    kind == Some("wayland")
        || (wayland_display.is_some_and(|d| !d.is_empty()) && kind != Some("x11"))
}

fn window_id(value: &str) -> Option<u64> {
    let id = match value.strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16).ok()?,
        None => value.parse().ok()?,
    };
    (id != 0).then_some(id)
}

/// `region` is looked up only for the monitor named by the key.
pub fn choose_source(
    mode: &str,
    screen: &Screen,
    region: impl FnOnce(&str) -> Option<Region>,
) -> Result<Source> {
    let local = || {
        screen
            .display
            .filter(|d| local_display(d))
            .map(str::to_owned)
            .context("Defina DISPLAY para uma tela X11 local")
    };
    match screen.forced.filter(|f| !f.is_empty() && *f != "auto") {
        Some("portal") => return Ok(Source::Portal),
        Some("kms") => return Ok(Source::Kms { card: None }),
        Some("test") => {
            return Ok(Source::Test {
                size: "1280x720".into(),
            });
        }
        Some("x11") | None => {}
        Some(_) => bail!("STREAM_LINUX_CAPTURE deve ser auto, x11, portal, kms ou test"),
    }
    let x11 = screen.forced == Some("x11");
    if !x11 && (screen.key == Some("portal") || screen.wayland) {
        return Ok(Source::Portal);
    }
    let display = local()?;
    if mode == "window" {
        let id = screen
            .window
            .and_then(window_id)
            .context("informe a janela X11 em STREAM_HWND")?;
        return Ok(Source::Window { display, id });
    }
    let region = match screen.key.and_then(|k| k.strip_prefix("x11:")) {
        Some(name) => Some(region(name).context("o monitor escolhido não está disponível")?),
        None => None,
    };
    Ok(Source::X11 { display, region })
}

impl Source {
    /// The `<source> <selector>` arguments. The portal needs the descriptor and node it gave.
    pub fn arguments(&self, portal: Option<(i32, u32)>) -> Result<(&'static str, String)> {
        Ok(match self {
            Self::X11 {
                display,
                region: None,
            } => ("x11", display.clone()),
            Self::X11 {
                display,
                region: Some((x, y, w, h)),
            } => ("x11", format!("{display}+{x},{y},{w},{h}")),
            Self::Window { display, id } => ("x11-window", format!("{display}/0x{id:x}")),
            Self::Portal => {
                let (fd, node) = portal.context("a tela não foi escolhida no portal")?;
                ("pipewire", format!("fd={fd}:node={node}"))
            }
            Self::Kms { card } => {
                let card = card.map_or("auto".to_owned(), |n| n.to_string());
                ("kms", format!("card={card}:crtc=auto"))
            }
            Self::Test { size } => ("test", size.clone()),
        })
    }
}

#[derive(Debug, Default, serde::Deserialize, PartialEq, Eq)]
pub struct Probe {
    #[serde(default)]
    pub encoders: Vec<String>,
    #[serde(default)]
    pub sources: Vec<String>,
}

pub fn parse_probe(output: &str) -> Probe {
    output
        .lines()
        .rev()
        .find_map(|line| serde_json::from_str(line.trim()).ok())
        .unwrap_or_default()
}

#[derive(Debug, Default, serde::Deserialize, PartialEq)]
pub struct Monitor {
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub hz: f64,
    #[serde(default)]
    pub primary: bool,
}

pub fn parse_monitors(output: &str) -> Vec<Monitor> {
    let mut found: Vec<Monitor> =
        serde_json::from_str(output.trim()).unwrap_or_else(|_| Vec::new());
    found.retain(|m| {
        m.width > 0
            && m.height > 0
            && !m.name.is_empty()
            && !m.name.chars().any(|c| c.is_control() || c.is_whitespace())
    });
    found
}

/// Lines of `stream displays`: the key, then the name the launcher shows.
pub fn display_lines(monitors: &[Monitor]) -> Vec<String> {
    // With a single monitor the whole screen is the same choice.
    if monitors.len() < 2 {
        return Vec::new();
    }
    monitors
        .iter()
        .map(|m| {
            let main = if m.primary { " · principal" } else { "" };
            format!("x11:{0} {0} · {1}×{2}{main}", m.name, m.width, m.height)
        })
        .collect()
}

/// Hardware first, newest codec first within a vendor.
const ORDER: [&str; 6] = [
    "hevc_nvenc",
    "h264_nvenc",
    "hevc_vaapi",
    "h264_vaapi",
    "h264_v4l2m2m",
    "libx264",
];
const AV1: [&str; 2] = ["av1_nvenc", "av1_vaapi"];

/// `codec` is the client's wish (1 H.264, 2 HEVC, 3 AV1, other automatic) and `accept` what it
/// decodes (bit 0 HEVC, bit 1 AV1).
pub fn choose_encoder(
    probed: &[String],
    explicit: Option<&str>,
    backend: Option<&str>,
    codec: u8,
    accept: u8,
) -> String {
    if let Some(name) = explicit.filter(|e| !e.is_empty()) {
        return name.to_owned();
    }
    let av1: &[&str] = if codec == 3 { &AV1 } else { &[] };
    let usable: Vec<&str> = av1
        .iter()
        .chain(ORDER.iter())
        .copied()
        .filter(|name| probed.iter().any(|p| p == name))
        .filter(|name| !name.starts_with("hevc_") || (accept & 1 != 0 && codec != 1))
        .filter(|name| !name.starts_with("av1_") || accept & 2 != 0)
        .collect();
    let preferred = backend
        .filter(|b| !b.is_empty() && *b != "auto")
        .and_then(|b| {
            usable.iter().find(|name| match b {
                "cpu" => **name == "libx264",
                b => name.ends_with(b),
            })
        });
    preferred
        .or(usable.first())
        .map_or_else(|| "libx264".to_owned(), |name| (*name).to_owned())
}

static REJECTED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// An encoder that opened in the probe but failed in a session is not offered again.
pub fn reject(encoder: &str) {
    if let Ok(mut list) = REJECTED.lock()
        && !list.iter().any(|e| e == encoder)
    {
        list.push(encoder.to_owned());
    }
}

pub fn usable(probe: &Probe) -> Vec<String> {
    let rejected = REJECTED.lock().map(|l| l.clone()).unwrap_or_default();
    probe
        .encoders
        .iter()
        .filter(|e| !rejected.contains(e))
        .cloned()
        .collect()
}

/// Copies the framed stream of the capture as a bare elementary stream.
pub async fn unframe(
    mut from: impl tokio::io::AsyncRead + Unpin,
    mut to: impl tokio::io::AsyncWrite + Unpin,
) -> Result<()> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut header = [0u8; 5];
    from.read_exact(&mut header).await?;
    ensure!(&header[..4] == b"R1FR", "captura sem cabeçalho R1FR");
    let mut frame = Vec::new();
    loop {
        let mut size = [0u8; 4];
        if from.read_exact(&mut size).await.is_err() {
            return Ok(());
        }
        let mut length = u32::from_le_bytes(size);
        // Cursor messages have no place in a container.
        let cursor = length == 0xFFFF_FFFE;
        if cursor {
            from.read_exact(&mut size).await?;
            length = u32::from_le_bytes(size);
        }
        ensure!(
            length > 0 && length <= 8 << 20,
            "tamanho de quadro inválido"
        );
        frame.resize(length as usize, 0);
        from.read_exact(&mut frame).await?;
        if !cursor {
            to.write_all(&frame).await?;
            to.flush().await?;
        }
    }
}

#[cfg(target_os = "linux")]
mod process {
    use super::*;
    use crate::media::{self, VideoRequest};
    use std::{
        env,
        io::Read,
        os::fd::{AsRawFd, OwnedFd},
        path::{Path, PathBuf},
        process::Stdio,
        sync::{OnceLock, atomic::AtomicBool, atomic::Ordering::Relaxed},
        time::{Duration, Instant},
    };
    use tokio::process::{Child, Command};

    static PORTAL: AtomicBool = AtomicBool::new(false);

    /// `host portal` and `share portal` ask the system even where X11 would work.
    pub fn prefer_portal(on: bool) {
        PORTAL.store(on, Relaxed);
    }

    /// The person wants the system dialog at each start instead of the screen chosen before.
    pub fn asks_every_time() -> bool {
        PORTAL.load(Relaxed) || env::var("STREAM_DISPLAY_KEY").is_ok_and(|k| k == "portal")
    }

    pub fn capture_binary() -> Option<PathBuf> {
        let path = env::current_exe()
            .ok()?
            .with_file_name("native")
            .join("stream-capture");
        path.is_file().then_some(path)
    }

    /// Runs a helper that prints and leaves. A stuck one is killed.
    pub fn output(mut command: std::process::Command, limit: Duration) -> Option<Vec<u8>> {
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut pipe = child.stdout.take()?;
        let reader = std::thread::spawn(move || {
            let mut data = Vec::new();
            let _ = pipe.by_ref().take(9 * 1024 * 1024).read_to_end(&mut data);
            data
        });
        let started = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) if started.elapsed() < limit => {
                    std::thread::sleep(Duration::from_millis(5))
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
            }
        };
        let data = reader.join().ok()?;
        status?.success().then_some(data)
    }

    fn ask(args: &[&str]) -> Option<String> {
        let mut command = std::process::Command::new(capture_binary()?);
        command.args(args);
        output(command, Duration::from_secs(15)).map(|v| String::from_utf8_lossy(&v).into_owned())
    }

    /// What really opens here. Asked once per process.
    pub fn probe() -> &'static Probe {
        static PROBE: OnceLock<Probe> = OnceLock::new();
        PROBE.get_or_init(|| {
            let found = ask(&["--probe"])
                .map(|text| parse_probe(&text))
                .unwrap_or_default();
            eprintln!("detected_encoders={}", found.encoders.join(","));
            found
        })
    }

    pub fn monitors() -> Vec<Monitor> {
        let display = env::var("DISPLAY").unwrap_or_default();
        if !local_display(&display) {
            return Vec::new();
        }
        ask(&["--monitors", &display])
            .map(|text| parse_monitors(&text))
            .unwrap_or_default()
    }

    pub fn wayland() -> bool {
        wayland_session(
            env::var("XDG_SESSION_TYPE").ok().as_deref(),
            env::var("WAYLAND_DISPLAY").ok().as_deref(),
        )
    }

    pub fn current_source(mode: &str) -> Result<Source> {
        let forced = env::var("STREAM_LINUX_CAPTURE").ok();
        let key = if PORTAL.load(Relaxed) {
            Some("portal".to_owned())
        } else {
            env::var("STREAM_DISPLAY_KEY").ok()
        };
        let display = env::var("DISPLAY").ok();
        let window = env::var("STREAM_HWND").ok();
        let mut source = choose_source(
            mode,
            &Screen {
                forced: forced.as_deref(),
                key: key.as_deref(),
                display: display.as_deref(),
                wayland: wayland(),
                window: window.as_deref(),
            },
            |name| {
                monitors()
                    .into_iter()
                    .find(|m| m.name == name)
                    .map(|m| (m.x, m.y, m.width, m.height))
            },
        )?;
        match &mut source {
            Source::Kms { card } => {
                if let Ok(value) = env::var("STREAM_LINUX_KMS_CARD") {
                    *card = Some(value.parse()?);
                }
            }
            Source::Test { size } => {
                if let Ok(value) = env::var("STREAM_LINUX_TEST_SIZE") {
                    *size = value;
                }
            }
            _ => {}
        }
        Ok(source)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn source(
        binary: &Path,
        mode: &str,
        encoder: &str,
        raw: bool,
        fps: u32,
        rate: u32,
        request: &VideoRequest,
    ) -> Result<(Child, Option<Child>)> {
        let source = current_source(mode)?;
        let remote: Option<(OwnedFd, u32)> = match source {
            Source::Portal => Some(crate::linux_portal::remote()?),
            _ => None,
        };
        let fd = remote.as_ref().map(|(fd, _)| fd.as_raw_fd());
        let (kind, selector) =
            source.arguments(remote.as_ref().map(|(fd, n)| (fd.as_raw_fd(), *n)))?;
        let seconds = env::var("STREAM_LIMIT")
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
            .map_or(0, |v| v.clamp(1, 86400));
        let mut command = Command::new(binary);
        for key in [
            "STREAM_MAX_WIDTH",
            "STREAM_MAX_HEIGHT",
            "STREAM_TEN",
            "STREAM_CURSOR_SYNC",
            "STREAM_YUV444",
            "STREAM_GAME_MODE",
            "STREAM_ENDLESS_GOP",
        ] {
            command.env_remove(key);
        }
        // The native player and the RFD1 receiver ask for a keyframe when they need one.
        if raw && request.frame_datagram && request.cursor_sync && !request.game_mode {
            command.env("STREAM_ENDLESS_GOP", "1");
        }
        if raw && request.cursor_sync {
            command.env("STREAM_CURSOR_SYNC", "1");
        }
        if request.game_mode {
            command.env("STREAM_GAME_MODE", "1");
        }
        if request.max_width > 0 {
            command.env("STREAM_MAX_WIDTH", request.max_width.to_string());
        }
        if request.max_height > 0 {
            command.env("STREAM_MAX_HEIGHT", request.max_height.to_string());
        }
        command
            .args([
                kind,
                &selector,
                encoder,
                &fps.to_string(),
                &rate.to_string(),
                &seconds.to_string(),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        if let Some(fd) = fd {
            // SAFETY: only fcntl between fork and exec, on a descriptor that stays open until then.
            unsafe {
                command.pre_exec(move || {
                    if libc::fcntl(fd, libc::F_SETFD, 0) < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
        }
        let mut capture = command
            .spawn()
            .context("não foi possível iniciar a captura")?;
        drop(remote);
        let report = request.format_report.clone();
        let chosen = encoder.to_owned();
        media::spawn_stderr_drain(capture.stderr.take(), "capture", move |line| {
            media::capture_report(line, report.as_ref());
            if line == "CAPTURE_ERROR=encoder-unavailable" {
                reject(&chosen);
            }
        });
        if raw {
            return Ok((capture, None));
        }
        let (codec, container) = match encoder.split_once('_') {
            Some(("hevc", _)) => ("hevc", "mpegts"),
            Some(("av1", _)) => ("obu", "matroska"),
            _ => ("h264", "mpegts"),
        };
        let mut mux = Command::new("ffmpeg");
        mux.args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-fflags",
            "+genpts",
            "-probesize",
            "32768",
            "-analyzeduration",
            "1",
            "-r",
            &fps.to_string(),
            "-f",
            codec,
            "-i",
            "pipe:0",
            "-c:v",
            "copy",
            "-flush_packets",
            "1",
        ]);
        if container == "matroska" {
            mux.args(["-f", "matroska", "-live", "1", "-cluster_time_limit", "5"]);
        } else {
            if request.pes_length {
                mux.args(["-omit_video_pes_length", "0"]);
            }
            mux.args(["-muxdelay", "0", "-muxpreload", "0", "-f", "mpegts"]);
        }
        let mut mux = mux
            .arg("pipe:1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .context("Instale o ffmpeg")?;
        let frames = capture.stdout.take().context("captura sem saída")?;
        let into = mux.stdin.take().context("ffmpeg sem entrada")?;
        // End of input stops the capture, so it is held for as long as the frames flow.
        let commands = capture.stdin.take();
        tokio::spawn(async move {
            if let Err(e) = unframe(frames, into).await {
                eprintln!("capture_relay_stopped: {e:#}");
            }
            drop(commands);
        });
        Ok((mux, Some(capture)))
    }
}
#[cfg(target_os = "linux")]
pub use process::*;

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn encoder_order_follows_probe_client_and_preference() {
        let all = names(&ORDER);
        assert_eq!(choose_encoder(&all, None, None, 0, 1), "hevc_nvenc");
        assert_eq!(choose_encoder(&all, None, None, 0, 0), "h264_nvenc");
        assert_eq!(choose_encoder(&all, None, None, 1, 3), "h264_nvenc");
        assert_eq!(
            choose_encoder(&all, None, Some("vaapi"), 0, 1),
            "hevc_vaapi"
        );
        assert_eq!(choose_encoder(&all, None, Some("cpu"), 2, 1), "libx264");
        assert_eq!(choose_encoder(&all, None, Some("amf"), 0, 1), "hevc_nvenc");
        assert_eq!(
            choose_encoder(&all, Some("h264_vaapi"), Some("cpu"), 0, 1),
            "h264_vaapi"
        );
        let vaapi = names(&["h264_vaapi", "av1_vaapi", "libx264"]);
        assert_eq!(choose_encoder(&vaapi, None, None, 3, 3), "av1_vaapi");
        assert_eq!(choose_encoder(&vaapi, None, None, 3, 1), "h264_vaapi");
        assert_eq!(choose_encoder(&vaapi, None, None, 0, 3), "h264_vaapi");
        assert_eq!(choose_encoder(&[], None, None, 0, 3), "libx264");
    }

    #[test]
    fn probe_and_monitors_are_parsed() {
        let probe = parse_probe(
            "libva info: noise\n{\"encoders\":[\"hevc_nvenc\",\"libx264\"],\"sources\":[\"x11\"]}\n",
        );
        assert_eq!(probe.encoders, names(&["hevc_nvenc", "libx264"]));
        assert_eq!(probe.sources, names(&["x11"]));
        assert_eq!(parse_probe("broken"), Probe::default());
        let found = parse_monitors(
            r#"[{"name":"DP-1","x":0,"y":0,"width":2560,"height":1440,"hz":144,"primary":true},
                {"name":"HDMI-1","x":2560,"y":0,"width":1920,"height":1080,"hz":59.94,"primary":false}]"#,
        );
        assert_eq!(found.len(), 2);
        assert_eq!(
            display_lines(&found),
            names(&[
                "x11:DP-1 DP-1 · 2560×1440 · principal",
                "x11:HDMI-1 HDMI-1 · 1920×1080"
            ])
        );
        assert!(display_lines(&found[..1]).is_empty());
        assert!(parse_monitors("{}").is_empty());
    }

    #[test]
    fn source_follows_session_and_choice() {
        let monitor = |name: &str| (name == "DP-1").then_some((10, 0, 800, 600));
        let x11 = Screen {
            display: Some(":0"),
            ..Screen::default()
        };
        let full = choose_source("desktop", &x11, monitor).unwrap();
        assert_eq!(full.arguments(None).unwrap(), ("x11", ":0".into()));
        let one = Screen {
            key: Some("x11:DP-1"),
            ..x11
        };
        assert_eq!(
            choose_source("desktop", &one, monitor)
                .unwrap()
                .arguments(None)
                .unwrap(),
            ("x11", ":0+10,0,800,600".into())
        );
        let gone = Screen {
            key: Some("x11:VGA-1"),
            display: Some(":0"),
            ..Screen::default()
        };
        assert!(choose_source("desktop", &gone, monitor).is_err());
        let window = Screen {
            display: Some(":1"),
            window: Some("0x1c0000a"),
            ..Screen::default()
        };
        assert_eq!(
            choose_source("window", &window, monitor)
                .unwrap()
                .arguments(None)
                .unwrap(),
            ("x11-window", ":1/0x1c0000a".into())
        );
        let wayland = Screen {
            display: Some(":0"),
            wayland: true,
            ..Screen::default()
        };
        let portal = choose_source("desktop", &wayland, monitor).unwrap();
        assert_eq!(portal, Source::Portal);
        assert_eq!(
            portal.arguments(Some((7, 42))).unwrap(),
            ("pipewire", "fd=7:node=42".into())
        );
        assert!(portal.arguments(None).is_err());
        let remote = Screen {
            display: Some("host:0"),
            ..Screen::default()
        };
        assert!(choose_source("desktop", &remote, monitor).is_err());
        assert!(wayland_session(Some("wayland"), None));
        assert!(wayland_session(None, Some("wayland-0")));
        assert!(!wayland_session(Some("x11"), Some("wayland-0")));
        assert!(!wayland_session(None, None));
    }

    #[tokio::test]
    async fn frames_are_unwrapped_and_cursor_messages_dropped() {
        let mut wire = b"R1FR\x01".to_vec();
        wire.extend_from_slice(&3u32.to_le_bytes());
        wire.extend_from_slice(b"abc");
        wire.extend_from_slice(&0xFFFF_FFFEu32.to_le_bytes());
        wire.extend_from_slice(&2u32.to_le_bytes());
        wire.extend_from_slice(b"zz");
        wire.extend_from_slice(&1u32.to_le_bytes());
        wire.extend_from_slice(b"d");
        let mut out = Vec::new();
        unframe(&wire[..], &mut out).await.unwrap();
        assert_eq!(out, b"abcd");
        assert!(unframe(&b"XXXXX"[..], &mut Vec::new()).await.is_err());
    }
}
