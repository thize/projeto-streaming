use anyhow::{Result, bail, ensure};
use std::{
    env,
    process::Stdio,
    sync::Mutex,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::{Child, ChildStderr, Command},
};

static LAST_CAPTURE_ERROR: Mutex<Option<String>> = Mutex::new(None);

/// The capture has to fail for this long before the client hears about it.
const CAPTURE_BLOCKED_AFTER: Duration = Duration::from_secs(2);
static CAPTURE_ACCESS: Mutex<CaptureAccess> = Mutex::new(CaptureAccess(None));

/// Since when Windows refuses the screen, as the capture process tells it.
struct CaptureAccess(Option<Instant>);
impl CaptureAccess {
    fn line(&mut self, line: &str, now: Instant) {
        match line.trim_end() {
            "capture_access=lost" => {
                self.0.get_or_insert(now);
            }
            "capture_access=back" => self.0 = None,
            _ => {}
        }
    }
    fn blocked(&self, now: Instant) -> bool {
        self.0
            .is_some_and(|at| now.saturating_duration_since(at) >= CAPTURE_BLOCKED_AFTER)
    }
}

pub fn capture_blocked() -> bool {
    CAPTURE_ACCESS
        .lock()
        .is_ok_and(|access| access.blocked(Instant::now()))
}

pub fn clear_last_capture_error() {
    if let Ok(mut slot) = LAST_CAPTURE_ERROR.lock() {
        *slot = None;
    }
    if let Ok(mut access) = CAPTURE_ACCESS.lock() {
        access.0 = None;
    }
}

pub fn last_capture_error() -> Option<String> {
    LAST_CAPTURE_ERROR.lock().ok().and_then(|g| g.clone())
}

pub fn spawn_stderr_drain(
    stderr: Option<ChildStderr>,
    source: &'static str,
    mut on_line: impl FnMut(&str) + Send + 'static,
) {
    let Some(stderr) = stderr else {
        return;
    };
    tokio::spawn(async move {
        let mut lines = BufReader::new(stderr).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if crate::metrics::capture_line(&line) {
                continue;
            }
            crate::session_log::record_stderr_line(source, &line);
            on_line(&line);
            eprintln!("{line}");
        }
    });
}

fn number(key: &str, default: u32, min: u32, max: u32) -> Result<u32> {
    let value = env::var(key).map_or(Ok(default), |s| s.parse::<u32>())?;
    ensure!((min..=max).contains(&value), "{key} fora de {min}..{max}");
    Ok(value)
}
// RAU1 has a narrower contract than a generic MPEG-TS source. Do not
// bypass the decoder parser for containers or encoders outside this profile.
pub fn fast_ts(mode: &str) -> bool {
    cfg!(windows)
        && matches!(mode, "desktop" | "window")
        && env::var("STREAM_LOW_DELAY").as_deref() == Ok("1")
        && env::var("STREAM_RELIABLE").as_deref() == Ok("1")
        && env::var("STREAM_ENCODER").unwrap_or_else(|_| "h264_nvenc".into()) == "h264_nvenc"
        && env::var_os("STREAM_AUDIO").is_none()
        && matches!(number("STREAM_FPS", 60, 15, 144), Ok(60))
        && matches!(number("STREAM_KBPS", 6000, 500, 100000), Ok(500..=10000))
}
pub fn raw_video(mode: &str) -> bool {
    cfg!(windows)
        && matches!(mode, "window" | "desktop")
        && env::var("STREAM_RAW").as_deref() == Ok("1")
        && env::var("STREAM_RELIABLE").as_deref() == Ok("1")
        && env::var_os("STREAM_AUDIO").is_none()
}
pub fn capabilities() -> Option<u8> {
    let pen = env::var("STREAM_PEN").as_deref() == Ok("1");
    let touch = cfg!(windows) && env::var("STREAM_TOUCH").as_deref() == Ok("1");
    let wide = env::var("STREAM_SURROUND").as_deref() == Ok("1");
    let formats = env::var("STREAM_ACCEPT")
        .ok()
        .or_else(|| (wide || pen || touch || cfg!(target_os = "macos")).then(|| "h264".into()))?;
    let mut mask = if wide { 16 } else { 0 };
    if touch {
        mask |= 128;
    }
    if pen {
        mask |= 32
    }
    for v in formats.split(',') {
        mask |= match v.trim() {
            "hevc" => 1,
            "av1" => 2,
            "10bit" => 4,
            _ => 0,
        };
    }
    if cfg!(target_os = "macos") {
        mask |= 64;
    }
    Some(mask)
}
/// What the Windows capture says it really produces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaptureFormat {
    pub yuv444: bool,
    pub fps: u32,
}

/// Reads the encoder status line. An older capture.exe says neither value.
fn capture_format(line: &str) -> Option<CaptureFormat> {
    if !line.starts_with("gpu_nv12=") {
        return None;
    }
    let value = |key| line.split_whitespace().find_map(|f| f.strip_prefix(key));
    Some(CaptureFormat {
        yuv444: value("yuv444=")? == "1",
        fps: value("fps=")?.parse().ok()?,
    })
}

#[derive(Clone, Debug)]
pub struct FormatReport(pub tokio::sync::watch::Sender<Option<CaptureFormat>>);
impl PartialEq for FormatReport {
    fn eq(&self, other: &Self) -> bool {
        self.0.same_channel(&other.0)
    }
}
impl Eq for FormatReport {}

#[test]
fn capture_format_comes_from_the_encoder_line() {
    assert_eq!(
        capture_format("gpu_nv12=1 kbps=6000 bframes=0 generation=0 next_frame=1 yuv444=0 fps=60"),
        Some(CaptureFormat {
            yuv444: false,
            fps: 60
        })
    );
    assert_eq!(
        capture_format("gpu_nv12=1 kbps=6000 bframes=0 generation=0 next_frame=1"),
        None
    );
    assert_eq!(capture_format("native_nvenc=1 yuv444=1 fps=60"), None);
}

/// What a line of the native capture says about the session.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub fn capture_report(line: &str, report: Option<&FormatReport>) {
    if let Ok(mut access) = CAPTURE_ACCESS.lock() {
        access.line(line, Instant::now());
    }
    if let Some(report) = report
        && let Some(format) = capture_format(line)
    {
        report
            .0
            .send_if_modified(|seen| seen.replace(format) != Some(format));
    }
    if (line.starts_with("CAPTURE_ERROR=") || line.starts_with("capture_status="))
        && let Ok(mut slot) = LAST_CAPTURE_ERROR.lock()
    {
        *slot = Some(line.to_owned());
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VideoRequest {
    pub max_width: u16,
    pub max_height: u16,
    pub fps: Option<u32>,
    pub adapt: bool,
    pub match_display: bool,
    pub display_matched: bool,
    pub cursor_sync: bool,
    pub yuv444: bool,
    pub game_mode: bool,
    pub virtual_display: bool,
    pub target_display_key: Option<String>,
    // Phones show a frame once PES_packet_length is met, without waiting for the next.
    pub pes_length: bool,
    // RFD1 has its own rate controller in flow.rs.
    pub frame_datagram: bool,
    // Told the real format once the capture knows it.
    pub format_report: Option<FormatReport>,
}

#[cfg(windows)]
fn resolve_ffmpeg_bin() -> std::path::PathBuf {
    if let Ok(exe) = env::current_exe() {
        let bundled = exe.with_file_name("native").join("ffmpeg.exe");
        if bundled.is_file() {
            return bundled;
        }
    }
    std::path::PathBuf::from("ffmpeg")
}

#[cfg(windows)]
fn probe_ffmpeg_encoder(ffmpeg: &std::path::Path, encoder: &str) -> bool {
    use std::os::windows::process::CommandExt;
    let mut cmd = std::process::Command::new(ffmpeg);
    cmd.creation_flags(0x08000000)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            "color=size=640x360:rate=30",
            "-frames:v",
            "1",
            "-c:v",
            encoder,
            "-f",
            "null",
            "-",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd.status().is_ok_and(|s| s.success())
}

#[cfg(windows)]
fn detect_windows_backend() -> &'static str {
    static DETECTED: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    DETECTED.get_or_init(|| {
        let ffmpeg = resolve_ffmpeg_bin();
        for (backend, enc) in [
            ("nvenc", "h264_nvenc"),
            ("amf", "h264_amf"),
            ("qsv", "h264_qsv"),
        ] {
            if probe_ffmpeg_encoder(&ffmpeg, enc) {
                eprintln!("detected_encoder_backend={backend}");
                crate::session_log::info("media", &format!("detected_encoder_backend={backend}"));
                return backend;
            }
        }
        eprintln!("detected_encoder_backend=cpu");
        crate::session_log::warn(
            "media",
            "detected_encoder_backend=cpu (nenhum encoder GPU NVENC/AMF/QSV disponivel)",
        );
        "cpu"
    })
}

/// The diagnostic scene uses options that the ffmpeg of older distributions does not have, so it takes
/// the packaged one. Captures keep the system's, which is built for the drivers of this machine.
#[cfg(target_os = "linux")]
fn resolve_ffmpeg_bin(mode: &str) -> std::path::PathBuf {
    (mode == "demo")
        .then(env::current_exe)
        .and_then(Result::ok)
        .and_then(|exe| Some(exe.parent()?.parent()?.join("libexec/ffmpeg")))
        .filter(|path| path.is_file())
        .unwrap_or_else(|| "ffmpeg".into())
}

/// The player that shows raw frames, next to this program.
#[cfg(target_os = "linux")]
pub fn native_player() -> Option<std::path::PathBuf> {
    let path = env::current_exe()
        .ok()?
        .with_file_name("native")
        .join("stream-player");
    path.is_file().then_some(path)
}

/// True when this build has a player for raw video.
pub fn has_raw_player() -> bool {
    #[cfg(target_os = "linux")]
    {
        native_player().is_some()
    }
    #[cfg(not(target_os = "linux"))]
    {
        cfg!(any(windows, target_os = "macos"))
    }
}

/// With the native capture, only encoders that really opened are offered.
#[cfg(target_os = "linux")]
fn native_encoder(mode: &str, codec: u8, accept: u8, backend: Option<&str>) -> Option<String> {
    if mode == "demo" || crate::linux_host::capture_binary().is_none() {
        return None;
    }
    let probed = crate::linux_host::usable(crate::linux_host::probe());
    Some(crate::linux_host::choose_encoder(
        &probed,
        env::var("STREAM_ENCODER").ok().as_deref(),
        backend,
        codec,
        accept,
    ))
}

pub fn selection(mode: &str, accept: u8) -> (String, bool) {
    #[cfg(target_os = "linux")]
    if let Some(enc) = native_encoder(
        mode,
        0,
        accept,
        env::var("STREAM_ENCODER_BACKEND").ok().as_deref(),
    ) {
        // The native capture only delivers 8 bits.
        return select(enc, accept, false);
    }
    let enc = env::var("STREAM_ENCODER").unwrap_or_else(|_| {
        if mode == "demo" || cfg!(target_os = "linux") {
            "libx264".into()
        } else if cfg!(target_os = "macos") {
            "h264_videotoolbox".into()
        } else {
            #[cfg(windows)]
            {
                match detect_windows_backend() {
                    "cpu" => "libx264".into(),
                    b => format!("h264_{b}"),
                }
            }
            #[cfg(not(windows))]
            {
                "h264_nvenc".into()
            }
        }
    });
    select(enc, accept, env::var("STREAM_10BIT").as_deref() == Ok("1"))
}

pub fn selection_for_client(
    mode: &str,
    accept: u8,
    profile: Option<stream_access::profile::StreamProfile>,
) -> (String, bool) {
    let Some(p) = profile else {
        return selection(mode, accept);
    };
    let env_backend = env::var("STREAM_ENCODER_BACKEND").ok();
    #[cfg(target_os = "linux")]
    if let Some(enc) = native_encoder(mode, p.codec, accept, env_backend.as_deref()) {
        return select(enc, accept, false);
    }
    let env_encoder = env::var("STREAM_ENCODER").ok();
    select_with_backend(
        mode,
        accept,
        p,
        env_backend.as_deref(),
        env_encoder.as_deref(),
    )
}

fn select_with_backend(
    mode: &str,
    accept: u8,
    p: stream_access::profile::StreamProfile,
    env_backend: Option<&str>,
    env_encoder: Option<&str>,
) -> (String, bool) {
    use stream_access::profile::{CODEC_AV1, CODEC_H264, CODEC_HEVC};
    if mode == "demo" {
        return ("libx264".into(), false);
    }
    let backend = match env_backend
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "auto")
    {
        Some(b @ ("nvenc" | "amf" | "qsv" | "mf" | "videotoolbox" | "vaapi" | "cpu")) => b,
        _ => {
            if let Some(enc) = env_encoder
                && let Some((_, b)) = enc.split_once('_')
                && matches!(b, "nvenc" | "amf" | "qsv" | "mf" | "videotoolbox" | "vaapi")
            {
                b
            } else if env_encoder == Some("libx264") || cfg!(target_os = "linux") {
                "cpu"
            } else if cfg!(target_os = "macos") {
                "videotoolbox"
            } else {
                #[cfg(windows)]
                {
                    detect_windows_backend()
                }
                #[cfg(not(windows))]
                {
                    "nvenc"
                }
            }
        }
    };
    if backend == "cpu" {
        return ("libx264".into(), false);
    }
    let chosen = match p.codec {
        CODEC_H264 => format!("h264_{backend}"),
        CODEC_HEVC => {
            if accept & 1 != 0 {
                format!("hevc_{backend}")
            } else {
                format!("h264_{backend}")
            }
        }
        CODEC_AV1 => {
            if backend == "videotoolbox" {
                if accept & 1 != 0 {
                    "hevc_videotoolbox".into()
                } else {
                    "h264_videotoolbox".into()
                }
            } else if accept & 2 != 0 {
                format!("av1_{backend}")
            } else if accept & 1 != 0 {
                format!("hevc_{backend}")
            } else {
                format!("h264_{backend}")
            }
        }
        // CODEC_AUTO prefers hardware HEVC when client accepts it, else H.264.
        _ => {
            if accept & 1 != 0 {
                format!("hevc_{backend}")
            } else {
                format!("h264_{backend}")
            }
        }
    };
    select(chosen, accept, p.hdr_10bit())
}
fn select(mut enc: String, accept: u8, want10: bool) -> (String, bool) {
    if (enc.starts_with("hevc_") && accept & 1 == 0) || (enc.starts_with("av1_") && accept & 2 == 0)
    {
        eprintln!("codec recusado pelo cliente, usando H.264");
        enc = format!("h264_{}", enc.split_once('_').unwrap().1);
    }
    let ten = want10
        && accept & 4 != 0
        && (enc.starts_with("hevc_") || enc.starts_with("av1_"))
        && (enc.ends_with("_nvenc") || enc == "hevc_videotoolbox");
    if want10 && !ten {
        eprintln!("perfil de dez bits incompatível, usando SDR de oito bits");
    }
    (enc, ten)
}
#[test]
fn negotiated_fallback() {
    assert_eq!(
        select("hevc_nvenc".into(), 0, true),
        ("h264_nvenc".into(), false)
    );
    assert_eq!(
        select("av1_nvenc".into(), 2, true),
        ("av1_nvenc".into(), false)
    );
    assert!(select("hevc_nvenc".into(), 5, true).1);
    assert!(select("hevc_videotoolbox".into(), 5, true).1);
    assert_eq!(
        select("hevc_videotoolbox".into(), 64, true),
        ("h264_videotoolbox".into(), false)
    );
    assert!(!select("hevc_videotoolbox".into(), 1, true).1);
}

#[test]
fn selection_for_client_respects_codec_hdr_and_backend() {
    use stream_access::profile::*;
    let p_auto = StreamProfile {
        codec: CODEC_AUTO,
        ..Default::default()
    };
    assert_eq!(
        select_with_backend("desktop", 1, p_auto, Some("nvenc"), None),
        ("hevc_nvenc".into(), false)
    );
    assert_eq!(
        select_with_backend("desktop", 0, p_auto, Some("nvenc"), None),
        ("h264_nvenc".into(), false)
    );
    let p_hevc_hdr = StreamProfile {
        codec: CODEC_HEVC,
        flags: FLAG_HDR_10BIT,
        ..Default::default()
    };
    assert_eq!(
        select_with_backend("desktop", 5, p_hevc_hdr, Some("videotoolbox"), None),
        ("hevc_videotoolbox".into(), true)
    );
    assert_eq!(
        select_with_backend("desktop", 0, p_hevc_hdr, Some("videotoolbox"), None),
        ("h264_videotoolbox".into(), false)
    );
    let p_av1 = StreamProfile {
        codec: CODEC_AV1,
        ..Default::default()
    };
    assert_eq!(
        select_with_backend("desktop", 2, p_av1, Some("nvenc"), None),
        ("av1_nvenc".into(), false)
    );
    assert_eq!(
        select_with_backend("desktop", 1, p_av1, Some("videotoolbox"), None),
        ("hevc_videotoolbox".into(), false)
    );
    assert_eq!(
        select_with_backend("desktop", 1, p_hevc_hdr, Some("cpu"), None),
        ("libx264".into(), false)
    );
    assert_eq!(
        select_with_backend("demo", 7, p_hevc_hdr, Some("nvenc"), None),
        ("libx264".into(), false)
    );
}
#[cfg(target_os = "macos")]
#[allow(dead_code)]
pub enum MacSource {
    Direct(tokio::sync::watch::Sender<stream_access::quality::Target>),
    DirectWithControl(
        tokio::sync::watch::Sender<stream_access::quality::Target>,
        std::sync::Arc<
            std::sync::Mutex<Option<tokio::sync::mpsc::Sender<crate::apple::CaptureControl>>>,
        >,
        // Receives the ID of the display being captured.
        std::sync::Arc<std::sync::atomic::AtomicU32>,
    ),
    Shared,
    Isolated(u32),
}

#[allow(clippy::too_many_arguments)]
pub fn source(
    mode: &str,
    enc: String,
    ten: bool,
    raw: bool,
    _connection: &crate::audio::Route,
    rate: u32,
    video_req: &VideoRequest,
    #[cfg(target_os = "macos")] source: MacSource,
) -> Result<(Child, Option<Child>)> {
    #[cfg(target_os = "macos")]
    let (isolated, quality, ctrl_slot, display_slot) = match source {
        MacSource::Direct(tx) => (None, Some(tx), None, None),
        MacSource::DirectWithControl(tx, slot, display) => {
            (None, Some(tx), Some(slot), Some(display))
        }
        MacSource::Shared => (None, None, None, None),
        MacSource::Isolated(selector) => (Some(selector), None, None, None),
    };
    clear_last_capture_error();
    let fps = video_req.fps.map_or_else(
        || number("STREAM_FPS", 60, 10, 500),
        |v| Ok(v.clamp(10, 500)),
    )?;
    let cap_fps = fps.saturating_mul(2).clamp(60, 500);

    let (codec, backend) = enc.split_once('_').unwrap_or((&enc, "cpu"));
    ensure!(
        matches!(codec, "h264" | "hevc" | "av1" | "libx264")
            && (cfg!(target_os = "linux") && matches!(backend, "vaapi" | "v4l2m2m")
                || matches!(
                    backend,
                    "nvenc" | "amf" | "qsv" | "mf" | "videotoolbox" | "cpu"
                )),
        "encoder inválido"
    );
    ensure!((backend == "cpu") == (enc == "libx264"));
    #[cfg(target_os = "linux")]
    if matches!(mode, "desktop" | "window" | "portal")
        && let Some(binary) = crate::linux_host::capture_binary()
    {
        return crate::linux_host::source(&binary, mode, &enc, raw, fps, rate, video_req);
    }
    #[cfg(windows)]
    let target = if mode == "desktop"
        && (raw
            || env::var_os("STREAM_DISPLAY_KEY").is_some()
            || video_req.target_display_key.is_some())
    {
        Some(crate::display::capture_target_for(
            video_req.target_display_key.as_deref(),
        )?)
    } else {
        None
    };
    #[cfg(not(windows))]
    let target: Option<(u32, String, String)> = None;
    let monitor = || {
        target
            .as_ref()
            .map_or_else(|| number("STREAM_MONITOR", 0, 0, 31), |t| Ok(t.0))
    };
    if raw && cfg!(windows) {
        ensure!(backend == "nvenc", "raw exige NVENC");
        let (filter, selector) = if mode == "window" {
            let hwnd = env::var("STREAM_HWND")?.parse::<u64>()?;
            ensure!(hwnd != 0);
            (
                "gfxcapture",
                format!("hwnd={hwnd}:capture_cursor=0:max_framerate={cap_fps}:width=-2:height=-2"),
            )
        } else {
            (
                "ddagrab",
                format!("output_idx={}:framerate={fps}:draw_mouse=1", monitor()?),
            )
        };
        let seconds = if env::var_os("STREAM_LIMIT").is_some() {
            number("STREAM_LIMIT", 15, 1, 86400)?
        } else {
            0
        };
        let mut capture = Command::new(
            env::current_exe()?
                .with_file_name("native")
                .join("capture.exe"),
        );
        capture
            .env_remove("STREAM_EXPECT_DISPLAY")
            .env_remove("STREAM_EXPECT_MONITOR")
            .env_remove("STREAM_MAX_WIDTH")
            .env_remove("STREAM_MAX_HEIGHT")
            .env_remove("STREAM_TEN")
            .env_remove("STREAM_CURSOR_SYNC")
            .env_remove("STREAM_YUV444")
            .env_remove("STREAM_GAME_MODE");
        // A periodic keyframe is a pulse of blur in still text. The Mac player asks for one after a
        // decoder error and the RFD1 receiver after a loss, so it needs no other.
        if video_req.frame_datagram && video_req.cursor_sync && !video_req.game_mode {
            if env::var_os("STREAM_ENDLESS_GOP").is_none() {
                capture.env("STREAM_ENDLESS_GOP", "1");
            }
        } else {
            capture.env_remove("STREAM_ENDLESS_GOP");
        }
        if video_req.cursor_sync && mode == "desktop" {
            capture.env("STREAM_CURSOR_SYNC", "1");
        }
        let allow_yuv444 = video_req.yuv444
            && !enc.starts_with("av1_")
            && (!enc.starts_with("h264_")
                || env::var("STREAM_FORCE_H264_444").as_deref() == Ok("1"));
        if allow_yuv444 {
            capture.env("STREAM_YUV444", "1");
        }
        if video_req.game_mode {
            capture.env("STREAM_GAME_MODE", "1");
        }
        if let Some((_, name, identity)) = &target {
            capture
                .env("STREAM_EXPECT_DISPLAY", name)
                .env("STREAM_EXPECT_MONITOR", identity);
        }
        if !video_req.display_matched {
            if video_req.max_width > 0 {
                capture.env("STREAM_MAX_WIDTH", video_req.max_width.to_string());
            }
            if video_req.max_height > 0 {
                capture.env("STREAM_MAX_HEIGHT", video_req.max_height.to_string());
            }
        }
        if ten {
            capture.env("STREAM_TEN", "1");
        }
        let mut child = capture
            .args([
                filter,
                &selector,
                &enc,
                &fps.to_string(),
                &rate.to_string(),
                &seconds.to_string(),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let report = video_req.format_report.clone();
        spawn_stderr_drain(child.stderr.take(), "capture", move |line| {
            capture_report(line, report.as_ref());
        });
        return Ok((child, None));
    }
    #[cfg(windows)]
    let mut c = Command::new(resolve_ffmpeg_bin());
    #[cfg(target_os = "linux")]
    let mut c = Command::new(resolve_ffmpeg_bin(mode));
    #[cfg(not(any(windows, target_os = "linux")))]
    let mut c = Command::new("ffmpeg");
    c.kill_on_drop(true)
        .stdout(Stdio::piped())
        .stdin(Stdio::null())
        .args(["-hide_banner", "-loglevel", "error", "-nostdin"]);
    let mut audio = false;
    #[cfg(target_os = "linux")]
    let mut portal = None;
    match mode {
        "demo" => {
            let pattern = format!("testsrc2=size=640x360:rate={fps}");
            let tone = "sine=frequency=440:sample_rate=48000".to_owned();
            #[cfg(target_os = "macos")]
            let (pattern, tone) = if let Some(slot) = isolated {
                ensure!(slot < 4);
                (
                    format!("testsrc2=size={}x360:rate={fps}", 640 + slot * 64),
                    format!("sine=frequency={}:sample_rate=48000", 440 + slot * 110),
                )
            } else {
                (pattern, tone)
            };
            c.args([
                "-re",
                // FFmpeg treats zero as the default 500 ms initial burst.
                "-readrate_initial_burst",
                "0.001",
                "-readrate_catchup",
                "1",
                "-f",
                "lavfi",
                "-i",
                &pattern,
                "-f",
                "lavfi",
                "-i",
                &tone,
                "-t",
                &number("STREAM_SECONDS", 5, 1, 259200)?.to_string(),
            ]);
            audio = true;
        }
        "desktop" | "window" if cfg!(windows) => {
            let hdr = mode == "desktop" && env::var("STREAM_SOURCE_PQ").as_deref() == Ok("1");
            let fmt = if hdr {
                ":output_fmt=10bit:force_fmt=1"
            } else {
                ""
            };
            let filter = if mode == "desktop" {
                format!("ddagrab=output_idx={}:framerate={fps}{fmt}", monitor()?)
            } else {
                if let Ok(hwnd) = env::var("STREAM_HWND") {
                    let id = hwnd.parse::<u64>()?;
                    ensure!(id != 0, "identificador de janela inválido");
                    format!(
                        "gfxcapture=hwnd={id}:capture_cursor=0:max_framerate={cap_fps}:width=-2:height=-2"
                    )
                } else {
                    let name = env::var("STREAM_EXE")?;
                    ensure!(
                        !name.is_empty()
                            && name
                                .bytes()
                                .all(|x| x.is_ascii_alphanumeric() || b"-_.".contains(&x))
                    );
                    format!(
                        "gfxcapture=window_exe=^{}$:max_framerate={cap_fps}",
                        name.replace('.', "\\\\.")
                    )
                }
            };
            c.args(["-f", "lavfi", "-i", &filter]);
            if env::var("STREAM_LIMIT").is_ok() {
                c.args(["-t", &number("STREAM_LIMIT", 15, 1, 86400)?.to_string()]);
            }
            if let Ok(device) = env::var("STREAM_AUDIO") {
                c.args([
                    "-f",
                    "dshow",
                    "-audio_buffer_size",
                    "20",
                    "-i",
                    &format!("audio={device}"),
                ]);
                audio = true;
            }
            let scale_filter =
                (mode == "desktop" && video_req.max_height > 0 && !video_req.display_matched)
                    .then(|| format!("scale=-2:'min(ih,{})'", video_req.max_height));
            if hdr {
                eprintln!("HDR PQ para BT.709 SDR com conversão em CPU e cópia GPU para RAM");
                let mut vf = "hwdownload,format=x2bgr10le,format=gbrp10le,zscale=pin=2020:tin=smpte2084:min=gbr:rin=full:p=2020:t=linear:m=gbr:npl=100,format=gbrpf32le,tonemap=tonemap=mobius:desat=0:peak=10,zscale=pin=2020:tin=linear:min=gbr:p=709:t=709:m=709:r=limited,format=yuv420p".to_owned();
                if let Some(s) = scale_filter {
                    vf.push(',');
                    vf.push_str(&s);
                }
                c.args([
                    "-vf",
                    &vf,
                    "-colorspace",
                    "bt709",
                    "-color_trc",
                    "bt709",
                    "-color_primaries",
                    "bt709",
                ]);
            } else if ten {
                eprintln!("SDR para P010 em CPU. A fonte de oito bits mantém a precisão original.");
                let mut vf = "hwdownload,format=bgra,format=p010le".to_owned();
                if let Some(s) = scale_filter {
                    vf.push(',');
                    vf.push_str(&s);
                }
                c.args(["-vf", &vf]);
            } else if backend != "nvenc" {
                eprintln!("backend {backend} exige conversão de textura em CPU");
                let mut vf = "hwdownload,format=bgra,format=nv12".to_owned();
                if let Some(s) = scale_filter {
                    vf.push(',');
                    vf.push_str(&s);
                }
                c.args(["-vf", &vf]);
            } else if let Some(s) = scale_filter {
                c.args(["-vf", &format!("hwdownload,format=bgra,{s},format=nv12")]);
            }
        }
        #[cfg(target_os = "macos")]
        "desktop" => {
            ensure!(
                matches!(enc.as_str(), "h264_videotoolbox" | "hevc_videotoolbox"),
                "ScreenCaptureKit requer H.264 ou HEVC VideoToolbox"
            );
            let path = env::current_exe()?.with_file_name("screen-host");
            let mut command = Command::new(path);
            if let Some(pid) = isolated {
                ensure!(pid > 1 && pid <= i32::MAX as u32);
                command
                    .env("STREAM_MAC_APP", pid.to_string())
                    .env_remove("STREAM_LOOPBACK")
                    .env_remove("STREAM_ADAPT");
            } else {
                if video_req.virtual_display {
                    let vw = if video_req.max_width > 0 {
                        video_req.max_width
                    } else {
                        1920
                    };
                    let vh = if video_req.max_height > 0 {
                        video_req.max_height
                    } else {
                        1080
                    };
                    command
                        .env("STREAM_VIRTUAL_DISPLAY", "1")
                        .env("STREAM_MAX_WIDTH", vw.to_string())
                        .env("STREAM_MAX_HEIGHT", vh.to_string());
                } else {
                    command.env_remove("STREAM_VIRTUAL_DISPLAY");
                    if video_req.max_height > 0 {
                        command.env("STREAM_MAX_HEIGHT", video_req.max_height.to_string());
                    } else if video_req.fps.is_some() {
                        command.env_remove("STREAM_MAX_HEIGHT");
                    }
                    if video_req.max_width > 0 {
                        command.env("STREAM_MAX_WIDTH", video_req.max_width.to_string());
                    } else if video_req.fps.is_some() {
                        command.env_remove("STREAM_MAX_WIDTH");
                    }
                }
                if video_req.adapt {
                    command.env("STREAM_ADAPT", "1");
                } else if video_req.fps.is_some() {
                    command.env("STREAM_ADAPT", "0");
                }
            }
            let mut capture = command
                .env("STREAM_MAC_CODEC", codec)
                .env("STREAM_MAC_TEN", if ten { "1" } else { "0" })
                .env("STREAM_RAW_FRAMING", if raw { "1" } else { "0" })
                .stdin(
                    if raw
                        || env::var("STREAM_LOOPBACK").as_deref() == Ok("1")
                        || env::var("STREAM_ADAPT").as_deref() == Ok("1")
                        || (isolated.is_none() && video_req.adapt)
                    {
                        let (stdio, ctrl_tx) = crate::apple::capture_pipe_with_control(
                            _connection.clone(),
                            rate,
                            quality,
                            !video_req.frame_datagram,
                        )?;
                        if let Some(slot) = ctrl_slot {
                            *slot.lock().unwrap() = Some(ctrl_tx);
                        }
                        stdio
                    } else {
                        Stdio::null()
                    },
                )
                .args([
                    number("STREAM_MONITOR", 0, 0, 31)?.to_string(),
                    fps.to_string(),
                    rate.to_string(),
                ])
                .kill_on_drop(true)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()?;
            spawn_stderr_drain(capture.stderr.take(), "screen-host", move |line| {
                if let Some(slot) = &display_slot
                    && let Some(id) = line.strip_prefix("capture_display=")
                    && let Ok(id) = id.parse()
                {
                    slot.store(id, std::sync::atomic::Ordering::Relaxed);
                }
                if (line.starts_with("CAPTURE_ERROR=") || line.starts_with("capture_status="))
                    && let Ok(mut slot) = LAST_CAPTURE_ERROR.lock()
                {
                    *slot = Some(line.to_owned());
                }
            });
            if raw {
                return Ok((capture, None));
            }
            let pipe: Stdio = capture.stdout.take().unwrap().try_into()?;
            c.stdin(pipe).args([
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
                "-muxdelay",
                "0",
            ]);
            if video_req.pes_length {
                // FFmpeg still writes zero for a frame that does not fit 16 bits.
                c.args(["-omit_video_pes_length", "0"]);
            }
            let mux = c.args(["-f", "mpegts", "pipe:1"]).spawn()?;
            return Ok((mux, Some(capture)));
        }
        #[cfg(target_os = "linux")]
        "portal" => {
            ensure!(matches!(backend, "cpu" | "vaapi" | "nvenc"));
            portal = Some(crate::linux::connect(&mut c, fps, backend == "vaapi")?);
        }
        #[cfg(target_os = "linux")]
        "desktop" => {
            ensure!(matches!(backend, "cpu" | "vaapi" | "nvenc"));
            c.args(crate::linux::capture(
                &env::var("DISPLAY")?,
                fps,
                backend == "vaapi",
            )?);
        }
        _ => bail!("fonte indisponível"),
    }
    c.args([
        "-c:v",
        &enc,
        "-g",
        &fps.to_string(),
        "-bf",
        "0",
        "-b:v",
        &format!("{rate}k"),
        "-maxrate",
        &format!("{rate}k"),
        "-bufsize",
        &format!("{}k", rate * 2 / fps),
    ]);
    if ten {
        c.args(["-pix_fmt", "p010le"]);
    }
    match backend {
        "cpu" => {
            c.args([
                "-preset",
                "ultrafast",
                "-tune",
                "zerolatency",
                "-pix_fmt",
                "yuv420p",
            ]);
        }
        "nvenc" => {
            if env::var("STREAM_NVENC_DEFAULTS").as_deref() != Ok("1") {
                c.args(["-delay", "0", "-surfaces", "4", "-rc-lookahead", "0"]);
            }
            c.args([
                "-preset",
                "p1",
                "-tune",
                "ull",
                "-rc",
                "vbr",
                "-zerolatency",
                "1",
            ]);
        }
        #[cfg(target_os = "linux")]
        "vaapi" => {
            c.args(["-async_depth", "1"]);
        }
        "amf" => {
            c.args(["-usage", "ultralowlatency"]);
        }
        "mf" => {
            c.args(["-hw_encoding", "1"]);
        }
        "qsv" => {
            c.args(["-async_depth", "1"]);
        }
        "videotoolbox" => {
            c.args(["-realtime", "1", "-allow_sw", "0"]);
        }
        _ => unreachable!(),
    }
    if audio {
        c.args([
            "-c:a",
            "libopus",
            "-application",
            "lowdelay",
            "-frame_duration",
            "5",
            "-b:a",
            "96k",
        ]);
    }
    c.args(["-flush_packets", "1"]);
    if codec == "av1" {
        c.args(["-f", "matroska", "-live", "1", "-cluster_time_limit", "5"]);
    } else {
        if video_req.pes_length || fast_ts(mode) || env::var("STREAM_PES").as_deref() == Ok("1") {
            c.args(["-omit_video_pes_length", "0"]);
        }
        c.args(["-muxdelay", "0", "-muxpreload", "0", "-f", "mpegts"]);
    }
    #[cfg(not(target_os = "linux"))]
    let portal = None;
    Ok((c.arg("pipe:1").spawn()?, portal))
}
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub struct PlayerSockets {
    pub feedback: Option<std::os::unix::net::UnixDatagram>,
    pub telemetry: Option<std::os::unix::net::UnixDatagram>,
    pub cursor: Option<std::os::unix::net::UnixStream>,
}
pub fn sink(
    headless: bool,
    mkv: bool,
    direct: bool,
    raw: bool,
    mic: bool,
    desktop: bool,
    #[cfg(any(target_os = "macos", target_os = "linux"))] sockets: PlayerSockets,
) -> Result<Child> {
    ensure!(
        !raw || has_raw_player() && !headless && env::var("STREAM_NATIVE").as_deref() == Ok("1"),
        "RAW1/RFD1 exige o player nativo"
    );
    #[cfg(not(windows))]
    let _ = (direct, mic, desktop);
    #[cfg(windows)]
    if env::var("STREAM_NATIVE").as_deref() == Ok("1") && !headless {
        let mut proc = Command::new(env::current_exe()?);
        proc.arg("native-sink")
            .kill_on_drop(true)
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .env_remove("STREAM_CONTAINER_MKV")
            .env_remove("STREAM_DIRECT_TS");
        proc.env_remove("STREAM_RAW_INPUT");
        proc.env_remove("STREAM_READY_PIPE")
            .env_remove("STREAM_MIC_GRANTED");
        proc.env("STREAM_DESKTOP_INPUT", if desktop { "1" } else { "0" });
        if desktop && env::var_os("STREAM_VIRTUAL_PAD").is_none() {
            proc.env("STREAM_VIRTUAL_PAD", "1");
        }
        if desktop && env::var_os("STREAM_MOUSE").is_none() {
            proc.env("STREAM_MOUSE", "absolute");
        }
        if desktop {
            proc.stdout(Stdio::piped());
        }
        if mic {
            proc.env("STREAM_MIC_GRANTED", "1");
        }
        if mic
            || env::var("STREAM_MOUSE")
                .is_ok_and(|s| matches!(s.as_str(), "auto" | "relative" | "absolute"))
        {
            proc.stdout(Stdio::piped());
        }
        if raw {
            proc.env("STREAM_RAW_INPUT", "1");
        }
        if env::var("STREAM_WAIT_VIDEO").as_deref() != Ok("0") {
            proc.env("STREAM_READY_PIPE", "1").stdout(Stdio::piped());
        }
        if direct && env::var("STREAM_FORCE_PARSER").as_deref() != Ok("1") {
            proc.env("STREAM_DIRECT_TS", "1");
        }
        if mkv {
            proc.env("STREAM_CONTAINER_MKV", "1");
        }
        return Ok(proc.spawn()?);
    }
    #[cfg(target_os = "macos")]
    let player = Some(env::current_exe()?.with_file_name("metal-player"));
    #[cfg(target_os = "linux")]
    let player = native_player();
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    if env::var("STREAM_NATIVE").as_deref() == Ok("1")
        && !headless
        && let Some(player) = player
    {
        let mut proc = Command::new(player);
        proc.env_remove("STREAM_RUMBLE_FD")
            .env_remove("STREAM_STATS_FD")
            .env_remove("STREAM_CURSOR_FD");
        use std::os::fd::AsRawFd;
        let rumble_fd = sockets.feedback.as_ref().map(|s| s.as_raw_fd());
        let stats_fd = sockets.telemetry.as_ref().map(|s| s.as_raw_fd());
        let cursor_fd = sockets.cursor.as_ref().map(|s| s.as_raw_fd());
        if let Some(fd) = rumble_fd {
            proc.env("STREAM_RUMBLE_FD", fd.to_string());
        }
        if let Some(fd) = stats_fd {
            proc.env("STREAM_STATS_FD", fd.to_string());
        }
        if let Some(fd) = cursor_fd {
            proc.env("STREAM_CURSOR_FD", fd.to_string());
        }
        if rumble_fd.is_some() || stats_fd.is_some() || cursor_fd.is_some() {
            // SAFETY: only async-signal-safe fcntl between fork and exec. Clear
            // CLOEXEC on these private sockets in the player child only.
            unsafe {
                proc.pre_exec(move || {
                    for fd in [rumble_fd, stats_fd, cursor_fd].into_iter().flatten() {
                        if libc::fcntl(fd, libc::F_SETFD, 0) < 0 {
                            return Err(std::io::Error::last_os_error());
                        }
                    }
                    Ok(())
                });
            }
        }
        proc.env_remove("STREAM_MIC_GRANTED");
        proc.env("STREAM_DESKTOP_INPUT", if desktop { "1" } else { "0" });
        if desktop && env::var_os("STREAM_VIRTUAL_PAD").is_none() {
            proc.env("STREAM_VIRTUAL_PAD", "1");
        }
        if desktop && env::var_os("STREAM_MOUSE").is_none() {
            proc.env("STREAM_MOUSE", "absolute");
        }
        if desktop {
            proc.stdout(Stdio::piped());
        }
        if mic {
            proc.env("STREAM_MIC_GRANTED", "1");
        }
        if mic
            || env::var_os("STREAM_MOUSE").is_some()
            || env::var("STREAM_PAD").as_deref() == Ok("1")
            // The Linux window asks for keyframes on its stdout when its decoder changes.
            || cfg!(target_os = "linux")
        {
            proc.stdout(Stdio::piped());
        }
        proc.kill_on_drop(true)
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .env_remove("STREAM_CONTAINER_MKV")
            .env_remove("STREAM_RAW_INPUT");
        if raw {
            proc.env("STREAM_RAW_INPUT", "1");
        }
        if mkv {
            proc.env("STREAM_CONTAINER_MKV", "1");
        }
        return Ok(proc.spawn()?);
    }
    let mut c = Command::new(if headless { "ffmpeg" } else { "ffplay" });
    c.kill_on_drop(true).stdin(Stdio::piped()).args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-probesize",
        "32768",
        "-analyzeduration",
        "100000",
    ]);
    let format = if mkv { "matroska" } else { "mpegts" };
    if env::var("STREAM_HW").as_deref() == Ok("1") {
        let api = if cfg!(windows) {
            "d3d11va"
        } else if cfg!(target_os = "linux") {
            if env::var("STREAM_HW_API").as_deref() == Ok("cuda") {
                "cuda"
            } else {
                "vaapi"
            }
        } else {
            "videotoolbox"
        };
        c.args(["-hwaccel", api]);
        if headless && cfg!(windows) {
            c.args(["-hwaccel_output_format", "d3d11"]);
        }
    }
    if headless {
        c.args([
            "-xerror", "-f", format, "-i", "pipe:0", "-map", "0:v", "-map", "0:a?", "-f", "null",
            "-",
        ]);
    } else {
        if env::var("STREAM_FULLSCREEN").as_deref() == Ok("1") {
            c.arg("-fs");
        }
        c.args([
            "-autoexit",
            "-framedrop",
            "-flags",
            "low_delay",
            "-f",
            format,
            "-i",
            "pipe:0",
        ]);
    }
    Ok(c.spawn()?)
}

#[cfg(all(test, windows))]
mod tests {
    use super::fast_ts;
    use std::{env, process::Command};

    #[test]
    fn direct_profile_is_opt_in_and_bounded() {
        // Separate processes keep env changes local even under parallel tests.
        if let Ok(wanted) = env::var("TEST_RAU1_EXPECTED") {
            assert_eq!(fast_ts("window"), wanted == "yes");
            assert_eq!(fast_ts("desktop"), wanted == "yes");
            assert!(!fast_ts("demo"));
            assert!(!fast_ts("invalid"));
            return;
        }
        for (key, value, enabled) in [
            ("STREAM_LOW_DELAY", "0", false),
            ("STREAM_RELIABLE", "0", false),
            ("STREAM_ENCODER", "hevc_nvenc", false),
            ("STREAM_ENCODER", "av1_nvenc", false),
            ("STREAM_ENCODER", "libx264", false),
            ("STREAM_ENCODER", "h264_nvenc", true),
            ("STREAM_AUDIO", "device", false),
            ("STREAM_FPS", "120", false),
            ("STREAM_FPS", "invalid", false),
            ("STREAM_KBPS", "10001", false),
            ("STREAM_KBPS", "10000", true),
            ("STREAM_KBPS", "6000", true),
        ] {
            let mut cmd = Command::new(env::current_exe().unwrap());
            for (k, _) in env::vars_os() {
                if k.to_string_lossy().starts_with("STREAM_") {
                    cmd.env_remove(k);
                }
            }
            let result = cmd
                .args([
                    "--exact",
                    "media::tests::direct_profile_is_opt_in_and_bounded",
                ])
                .env("TEST_RAU1_EXPECTED", if enabled { "yes" } else { "no" })
                .env("STREAM_LOW_DELAY", "1")
                .env("STREAM_RELIABLE", "1")
                .env(key, value)
                .output()
                .unwrap();
            assert!(
                result.status.success()
                    && String::from_utf8_lossy(&result.stdout).contains("1 passed"),
                "profile mismatch {key}={value}: {result:?}"
            );
        }
    }
}

#[test]
fn a_refused_screen_is_told_after_two_seconds_and_until_it_is_back() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let mut access = CaptureAccess(None);
    access.line("capture_access=lost", at(0));
    assert!(!access.blocked(at(1999)));
    // A retry that fails again does not restart the wait.
    access.line("capture_access=lost", at(1500));
    assert!(access.blocked(at(2000)) && access.blocked(at(9000)));
    access.line("capture_access=back", at(9100));
    assert!(!access.blocked(at(20_000)));
    access.line("capture_access=lost", at(30_000));
    assert!(!access.blocked(at(31_000)) && access.blocked(at(32_000)));
}
