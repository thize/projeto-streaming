use crate::{
    media,
    notice::Notice,
    player::{AbortOnDrop, FirstImage, Player, Purpose, Signal, Silence},
};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use engine::packet::{Receiver, SIZE, Sender, Stats};
use quinn::{ClientConfig, Connection, Endpoint, ServerConfig};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use std::{
    net::SocketAddr,
    sync::{Arc, atomic::Ordering::Relaxed},
};
use subtle::ConstantTimeEq;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    time::{Duration, Instant, interval, timeout},
};
// The local agent addresses one direct RAW1 encoder. A fresh channel per
// session prevents a queued request surviving teardown or authentication.
#[derive(Default)]
pub(crate) struct Refresh {
    active: std::sync::Mutex<Option<tokio::sync::watch::Sender<Instant>>>,
}

pub(crate) static REFRESH: Refresh = Refresh {
    active: std::sync::Mutex::new(None),
};

impl Refresh {
    pub(crate) fn notify_one(&self) {
        if let Some(tx) = self.active.lock().unwrap().as_ref() {
            let _ = tx.send(Instant::now());
        }
    }

    fn subscribe(&self) -> Option<tokio::sync::watch::Receiver<Instant>> {
        let mut slot = self.active.lock().unwrap();
        if slot.as_ref().is_some_and(|tx| !tx.is_closed()) {
            return None;
        }
        let (tx, rx) = tokio::sync::watch::channel(Instant::now());
        *slot = Some(tx);
        Some(rx)
    }
}

async fn request_idr(
    command: &mut (impl tokio::io::AsyncWrite + Unpin),
    limit: &mut crate::policy::IdrLimit,
    requested: Instant,
) -> Result<()> {
    if limit.allows(requested) {
        command.write_all(b"I").await?;
        limit.written(Instant::now());
    }
    Ok(())
}
fn resume_enabled() -> bool {
    std::env::var("STREAM_RESUME").as_deref() == Ok("1")
}
const AUTH: Duration = Duration::from_secs(8);
/// The same device opened a new session while the host still held its old one.
pub(crate) const REPLACED: &[u8] = b"replaced";
const VERSION: &[u8] = b"STR2";
/// Datagram of type 25, repeated while the computer cannot capture its screen. Older
/// clients ignore it.
const CAPTURE_BLOCKED: [u8; 6] = [0, 0, 0, 0, 25, 1];
/// Datagram of type 26, followed by the address of the network card. It goes only to who controls
/// the computer, inside the session, and a few times because a datagram can be lost.
const HOST_CARD: u8 = 26;
const HOST_CARD_TIMES: u8 = 5;
fn host_card(mac: [u8; 6]) -> [u8; 11] {
    let mut out = [0; 11];
    out[4] = HOST_CARD;
    out[5..].copy_from_slice(&mac);
    out
}
fn read_host_card(d: &[u8]) -> Option<[u8; 6]> {
    (d.len() == 11 && d[..4] == [0; 4] && d[4] == HOST_CARD)
        .then(|| d[5..].try_into().ok())
        .flatten()
}
fn server(addr: SocketAddr) -> Result<(Endpoint, String, [u8; 32])> {
    server_with(
        addr,
        crate::pair::Identity::generate(crate::pair::Grants::Voice)?,
    )
}
fn bind_udp_socket(addr: SocketAddr, v6_only: bool) -> Result<std::net::UdpSocket> {
    let domain = if addr.is_ipv6() {
        socket2::Domain::IPV6
    } else {
        socket2::Domain::IPV4
    };
    let socket = socket2::Socket::new(domain, socket2::Type::DGRAM, Some(socket2::Protocol::UDP))?;
    if addr.is_ipv6() && v6_only {
        socket.set_only_v6(true)?;
    }
    socket.set_nonblocking(true)?;
    for size in [4 * 1024 * 1024, 2 * 1024 * 1024, 1024 * 1024, 512 * 1024] {
        if socket.set_send_buffer_size(size).is_ok() {
            break;
        }
    }
    for size in [4 * 1024 * 1024, 2 * 1024 * 1024, 1024 * 1024, 512 * 1024] {
        if socket.set_recv_buffer_size(size).is_ok() {
            break;
        }
    }
    socket.bind(&addr.into())?;
    Ok(socket.into())
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum DesktopRoute {
    Dispatch {
        datagram_len: Option<usize>,
        ordered: bool,
        droppable_ordered: bool,
    },
    Ignore,
    Unknown(u8),
}

#[derive(Default)]
pub(crate) struct DesktopInputRouter {
    last_reliable_mouse: Option<(u8, u8, u8, u8)>,
    pub(crate) edges: engine::control::EdgeStamp,
    // One bit per full scancode. Bit 7 tells right Ctrl/Alt and arrows from their left/numpad twins.
    held_scans: [u128; 2],
    last_reliable_kb_at: Option<Instant>,
}

impl DesktopInputRouter {
    pub(crate) fn route(&mut self, state: &[u8; 24], now: Instant) -> DesktopRoute {
        match state[4] {
            7 => DesktopRoute::Dispatch {
                datagram_len: Some(19),
                ordered: false,
                droppable_ordered: false,
            },
            10 => {
                let sig = (state[14], state[15], state[16], state[18]);
                let ordered = self.last_reliable_mouse != Some(sig);
                if ordered {
                    self.last_reliable_mouse = Some(sig);
                }
                DesktopRoute::Dispatch {
                    datagram_len: Some(24),
                    ordered,
                    droppable_ordered: false,
                }
            }
            16 => match state[5] {
                0 => {
                    self.held_scans[usize::from(state[6] >> 7)] &= !(1u128 << (state[6] & 127));
                    self.last_reliable_kb_at = Some(now);
                    DesktopRoute::Dispatch {
                        datagram_len: None,
                        ordered: true,
                        droppable_ordered: false,
                    }
                }
                1 => {
                    self.held_scans[usize::from(state[6] >> 7)] |= 1u128 << (state[6] & 127);
                    self.last_reliable_kb_at = Some(now);
                    DesktopRoute::Dispatch {
                        datagram_len: None,
                        ordered: true,
                        droppable_ordered: false,
                    }
                }
                2 => {
                    self.held_scans = [0; 2];
                    self.last_reliable_kb_at = Some(now);
                    DesktopRoute::Dispatch {
                        datagram_len: None,
                        ordered: true,
                        droppable_ordered: false,
                    }
                }
                3 => {
                    if self.held_scans == [0; 2] {
                        return DesktopRoute::Ignore;
                    }
                    let need_reliable = self.last_reliable_kb_at.is_none_or(|t| {
                        now.saturating_duration_since(t) >= Duration::from_millis(180)
                    });
                    if need_reliable {
                        self.last_reliable_kb_at = Some(now);
                    }
                    DesktopRoute::Dispatch {
                        datagram_len: Some(24),
                        ordered: need_reliable,
                        droppable_ordered: true,
                    }
                }
                _ => DesktopRoute::Dispatch {
                    datagram_len: None,
                    ordered: true,
                    droppable_ordered: false,
                },
            },
            17 => {
                if state[5..9] != [0, 0, 0, 0] {
                    DesktopRoute::Dispatch {
                        datagram_len: None,
                        ordered: true,
                        droppable_ordered: false,
                    }
                } else {
                    DesktopRoute::Ignore
                }
            }
            15 => DesktopRoute::Ignore,
            other => DesktopRoute::Unknown(other),
        }
    }
}

/// A 256x256 pointer takes 262,165 bytes: 21 of header plus RGBA.
const CURSOR_MESSAGE_MAX: usize = 300_000;

/// Micro-burst deadline pacer for QUIC datagrams (`send_datagram` bypasses BBR stream pacing).
/// Small/medium P-frames (<= 14-24 KiB) incur zero pacing delay; large P-frames and massive
/// keyframes spread smoothly at ~2-3x the negotiated bitrate to avoid Tailscale/WAN queue drops.
/// One pacer serves the whole stream: right after a keyframe, the frames behind it get no burst.
/// Timers wake late; up to `credit` of that delay is made up, otherwise every pause slows the frame.
/// `STREAM_PACER=legacy` drops the lost time as before.
struct RfdPacer {
    credit: Duration,
    allowance: crate::flow::Allowance,
    rhythm: u32,
    pace: crate::flow::Pace,
    free_burst_bytes: usize,
    sent_bytes: usize,
    next_send: Instant,
}
impl RfdPacer {
    fn new(now: Instant) -> Self {
        Self {
            credit: pacer_credit(),
            allowance: Default::default(),
            rhythm: 0,
            pace: crate::flow::Pace::of(0, false, false, true, 0),
            free_burst_bytes: 0,
            sent_bytes: 0,
            next_send: now,
        }
    }
    /// Starts a frame of `size` bytes, parity included. `limited`: the link itself sets the rate, so
    /// bursts far above it only fill its queue.
    fn frame(
        &mut self,
        now: Instant,
        (rhythm, limited): (u32, bool),
        keyframe: bool,
        rtt_ms: u64,
        size: usize,
    ) {
        let far = rtt_ms >= 25;
        self.rhythm = rhythm;
        self.pace = crate::flow::Pace::of(rhythm, limited, keyframe, far, size);
        self.free_burst_bytes = if far { 14 * 1024 } else { 24 * 1024 };
        self.sent_bytes = 0;
        self.next_send = now;
    }
    fn delay_for(&mut self, now: Instant, pkt_len: usize) -> Option<Duration> {
        let prev = self.sent_bytes;
        self.sent_bytes = prev.saturating_add(pkt_len);
        let burst = self.allowance.take(pkt_len, self.rhythm, now);
        if burst && self.sent_bytes <= self.free_burst_bytes {
            self.next_send = now;
            return None;
        }
        let paced_bytes = if burst && prev < self.free_burst_bytes {
            self.sent_bytes - self.free_burst_bytes
        } else {
            pkt_len
        };
        let kbps = if burst {
            self.pace.fast
        } else {
            self.pace.slow
        };
        let step = Duration::from_secs_f64(paced_bytes as f64 / (f64::from(kbps) * 125.));
        if let Some(oldest) = now.checked_sub(self.credit)
            && self.next_send < oldest
        {
            self.next_send = oldest;
        }
        self.next_send += step;
        let ahead = self.next_send.saturating_duration_since(now);
        (ahead >= Duration::from_millis(1)).then_some(ahead)
    }
}

fn pacer_credit() -> Duration {
    static CREDIT: std::sync::OnceLock<Duration> = std::sync::OnceLock::new();
    *CREDIT.get_or_init(|| {
        let legacy = std::env::var("STREAM_PACER").as_deref() == Ok("legacy");
        Duration::from_millis(if legacy { 0 } else { 3 })
    })
}

/// Reference Frame Invalidation (RFI) makes NVENC predict from an intact older frame instead of
/// sending a keyframe. The receiver cannot tell which frame is already repaired, so the ones in
/// between are shown damaged. Off until the stream carries that mark; `STREAM_RFI=1` turns it on.
fn should_enable_rfi(rfd: bool, env_override: Option<&str>) -> bool {
    rfd && env_override == Some("1")
}

/// Frames that never left the host leave the next ones without their reference. They are held back
/// until the keyframe, instead of spending the link on a picture the client cannot show.
#[derive(Default)]
struct KeyframeWait {
    waiting: bool,
    asked: Option<Instant>,
}
impl KeyframeWait {
    /// Sending failed. The caller asks for a keyframe right away.
    fn lost(&mut self, now: Instant) {
        self.waiting = true;
        self.asked = Some(now);
    }
    /// A frame over the size limit. Returns true when a keyframe has to be requested: at most one
    /// per second, because it may not fit either.
    fn oversized(&mut self, now: Instant) -> bool {
        self.waiting = true;
        self.retry(now)
    }
    fn retry(&mut self, now: Instant) -> bool {
        let ask = self.waiting
            && self
                .asked
                .is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(1));
        if ask {
            self.asked = Some(now);
        }
        ask
    }
    fn holds(&mut self, keyframe: bool) -> bool {
        self.waiting &= !keyframe;
        self.waiting
    }
}

fn base_fec(yuv444: bool, rtt: Duration) -> u8 {
    match (yuv444, rtt >= Duration::from_millis(30)) {
        (true, true) => 12,
        (false, true) => 10,
        (true, false) => 8,
        (false, false) => 6,
    }
}

/// A client report, with the round trip of the moment it arrived.
struct Heard {
    report: crate::flow::Report,
    /// The 29-byte one. The older 17-byte report only counts lost frames here.
    full: bool,
    rtt: Duration,
    at: Instant,
}

/// A virtual display already has the size the client asked for.
#[cfg(windows)]
fn desktop_size(mode: &str, virtual_display: bool, key: Option<&str>) -> Option<(u16, u16)> {
    (mode == "desktop" && !virtual_display)
        .then(|| crate::display::source_size(key))
        .flatten()
}

/// Commands to the running encoder, wherever it lives.
struct EncoderLink {
    pipe: Option<tokio::process::ChildStdin>,
    #[cfg(target_os = "macos")]
    mac: Option<tokio::sync::mpsc::Sender<crate::apple::CaptureControl>>,
}
impl EncoderLink {
    async fn write(&mut self, command: &[u8]) {
        if let Some(pipe) = self.pipe.as_mut() {
            let _ = pipe.write_all(command).await;
        }
    }
    async fn keyframe(&mut self) {
        self.write(b"I").await;
        #[cfg(target_os = "macos")]
        if let Some(mac) = self.mac.as_ref() {
            let _ = mac.try_send(crate::apple::CaptureControl::ForceIdr);
        }
    }
    async fn invalidate(&mut self, first: u32, last: u32) {
        self.write(format!("V{first}:{last}\n").as_bytes()).await;
        #[cfg(target_os = "macos")]
        if let Some(mac) = self.mac.as_ref() {
            let _ = mac.try_send(crate::apple::CaptureControl::ForceIdr);
        }
    }
    async fn bitrate(&mut self, kbps: u32) {
        self.write(format!("B{kbps:06}\n").as_bytes()).await;
        #[cfg(target_os = "macos")]
        if let Some(mac) = self.mac.as_ref() {
            let _ = mac.try_send(crate::apple::CaptureControl::Bitrate(kbps));
        }
    }
}

fn ask_keyframe(c: &Connection, rx: &engine::fec::FrameReceiver, m: &crate::metrics::Client) {
    m.idr_sent.fetch_add(1, Relaxed);
    let request = engine::fec::encode_idr_request(rx.last_delivered());
    let _ = c.send_datagram(bytes::Bytes::copy_from_slice(&request));
}

fn try_read_ready_datagram(c: &Connection) -> Option<Result<bytes::Bytes, quinn::ConnectionError>> {
    use std::future::Future;
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};
    let fut = pin!(c.read_datagram());
    let mut cx = Context::from_waker(Waker::noop());
    match fut.poll(&mut cx) {
        Poll::Ready(res) => Some(res),
        Poll::Pending => None,
    }
}

/// Yields `first` and then whatever is already queued, up to `limit` items in total. Each item is
/// pulled only when the loop comes back for it, so stopping early never discards one.
fn ready_batch<T>(
    first: T,
    limit: usize,
    mut pull: impl FnMut() -> Option<T>,
) -> impl Iterator<Item = T> {
    let mut first = Some(first);
    (0..limit).map_while(move |_| first.take().or_else(&mut pull))
}

const DATAGRAM_BUFFER: usize = 1024 * 1024;

/// Video that QUIC accepted and has not sent yet.
fn buffered(c: &Connection) -> usize {
    DATAGRAM_BUFFER.saturating_sub(c.datagram_send_buffer_space())
}

fn configure_transport(transport: &mut quinn::TransportConfig, keep_alive: bool) {
    let mut bbr = quinn::congestion::BbrConfig::default();
    bbr.initial_window(512 * 1024);
    transport.congestion_controller_factory(Arc::new(bbr));
    transport.initial_rtt(Duration::from_millis(30));
    transport.initial_mtu(1200);
    transport.min_mtu(1200);
    let mut mtu = quinn::MtuDiscoveryConfig::default();
    mtu.upper_bound(1400);
    transport.mtu_discovery_config(Some(mtu));
    transport.send_fairness(false);
    let mut ack = quinn::AckFrequencyConfig::default();
    ack.max_ack_delay(Some(Duration::from_millis(2)));
    ack.ack_eliciting_threshold(2u32.into());
    transport.ack_frequency_config(Some(ack));
    transport.datagram_send_buffer_size(DATAGRAM_BUFFER);
    transport.datagram_receive_buffer_size(Some(2 * 1024 * 1024));
    transport.receive_window((16 * 1024 * 1024u32).into());
    transport.stream_receive_window((8 * 1024 * 1024u32).into());
    transport.send_window(16 * 1024 * 1024);
    if keep_alive {
        transport.keep_alive_interval(Some(Duration::from_secs(1)));
    }
}

fn detect_keyframe(codec_id: u8, data: &[u8]) -> bool {
    match codec_id {
        engine::fec::CODEC_H264 | engine::fec::CODEC_HEVC => {
            let mut i = 0;
            while i + 4 <= data.len() {
                let start_len = if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
                    3
                } else if i + 5 <= data.len()
                    && data[i] == 0
                    && data[i + 1] == 0
                    && data[i + 2] == 0
                    && data[i + 3] == 1
                {
                    4
                } else {
                    i += 1;
                    continue;
                };
                let nal = data[i + start_len];
                if codec_id == engine::fec::CODEC_H264 {
                    let t = nal & 0x1f;
                    if t == 5 || t == 7 {
                        return true;
                    }
                } else {
                    let t = (nal >> 1) & 0x3f;
                    if matches!(t, 19 | 20 | 21 | 32) {
                        return true;
                    }
                }
                i += start_len + 1;
            }
            false
        }
        engine::fec::CODEC_AV1 => {
            let mut i = 0;
            while i < data.len() {
                let hdr = data[i];
                i += 1;
                let obu_type = (hdr >> 3) & 0x0f;
                let has_ext = (hdr & 0x04) != 0;
                let has_size = (hdr & 0x02) != 0;
                if has_ext {
                    i += 1;
                }
                if obu_type == 1 {
                    return true;
                }
                if !has_size {
                    break;
                }
                let mut size = 0usize;
                let mut shift = 0;
                let mut ok = false;
                while i < data.len() && shift <= 28 {
                    let b = data[i];
                    i += 1;
                    size |= usize::from(b & 0x7f) << shift;
                    if b & 0x80 == 0 {
                        ok = true;
                        break;
                    }
                    shift += 7;
                }
                if !ok {
                    break;
                }
                i = i.saturating_add(size);
            }
            false
        }
        _ => false,
    }
}

enum RawStreamMode {
    Unknown,
    LengthPrefixed,
    AnnexB,
}

const CURSOR_SENTINEL: u32 = 0xFFFF_FFFE;

/// The message with this tag says what the host is like. The capture fills it, except for the bit of
/// its last byte that says that this process understands the newer clipboard messages.
const CURSOR_TRAITS: u8 = 6;
const TRAITS_NEWER_CLIPBOARD: u8 = 2;

fn traits_flags(message: &mut [u8]) -> Option<&mut u8> {
    match message {
        [CURSOR_TRAITS, _, _, _, _, _, _, flags, ..] => Some(flags),
        _ => None,
    }
}

const CURSOR_QUEUE: usize = 8;
const CURSOR_WRITE: Duration = Duration::from_millis(250);

/// Cursor messages leave on their own task, so the video never waits for them. The first one
/// that cannot go whole ends the channel for the rest of the session.
#[derive(Default)]
struct CursorFeed {
    queue: Option<tokio::sync::mpsc::Sender<Vec<u8>>>,
    _writer: Option<AbortOnDrop>,
}

impl CursorFeed {
    fn start(c: Connection) -> Self {
        let (queue, mut messages) = tokio::sync::mpsc::channel::<Vec<u8>>(CURSOR_QUEUE);
        let writer = tokio::spawn(async move {
            let Some(first) = messages.recv().await else {
                return;
            };
            let Ok(Ok(mut stream)) = timeout(CURSOR_WRITE, c.open_uni()).await else {
                return;
            };
            let _ = stream.set_priority(i32::MAX - 1);
            if !write_cursor(&mut stream, first, &mut messages, CURSOR_WRITE).await {
                let _ = stream.reset(0u32.into());
            }
        });
        Self {
            queue: Some(queue),
            _writer: Some(AbortOnDrop(writer)),
        }
    }

    /// True when this message ended the channel.
    fn send(&mut self, message: Vec<u8>) -> bool {
        let Some(queue) = &self.queue else {
            return false;
        };
        if queue.try_send(message).is_ok() {
            return false;
        }
        self.close();
        true
    }

    /// Resolves when the writer gave up.
    async fn failed(&self) {
        match &self.queue {
            Some(queue) => queue.closed().await,
            None => std::future::pending().await,
        }
    }

    fn close(&mut self) {
        *self = Self::default();
    }

    fn open(&self) -> bool {
        self.queue.is_some()
    }
}

/// Returns false when a message did not go out in time.
async fn write_cursor(
    stream: &mut (impl tokio::io::AsyncWrite + Unpin),
    first: Vec<u8>,
    messages: &mut tokio::sync::mpsc::Receiver<Vec<u8>>,
    limit: Duration,
) -> bool {
    let mut next = Some(first);
    let mut header: &[u8] = b"CUR1";
    while let Some(message) = next {
        let whole = async {
            stream.write_all(header).await?;
            stream
                .write_all(&(message.len() as u32).to_le_bytes())
                .await?;
            stream.write_all(&message).await
        };
        if !matches!(timeout(limit, whole).await, Ok(Ok(()))) {
            return false;
        }
        header = b"";
        next = messages.recv().await;
    }
    true
}

enum RawStreamItem {
    Video(u8, Vec<u8>),
    Cursor(Vec<u8>),
}

struct RawFrameReader {
    codec_id: u8,
    cursor_sync: bool,
    mode: RawStreamMode,
    carry: Vec<u8>,
    eof: bool,
}

impl RawFrameReader {
    fn new(default_codec: u8, cursor_sync: bool) -> Self {
        Self {
            codec_id: default_codec,
            cursor_sync,
            mode: RawStreamMode::Unknown,
            carry: Vec::new(),
            eof: false,
        }
    }

    async fn read_header(&mut self, pipe: &mut (impl AsyncRead + Unpin)) -> Result<u8> {
        if !matches!(self.mode, RawStreamMode::Unknown) {
            return Ok(self.codec_id);
        }
        if cfg!(windows) {
            let mut id = [0u8; 1];
            pipe.read_exact(&mut id).await?;
            ensure!(matches!(id[0], 1..=3), "RAW1 codec inválido");
            self.codec_id = id[0];
            self.mode = RawStreamMode::LengthPrefixed;
        } else {
            let mut magic = [0u8; 4];
            match pipe.read_exact(&mut magic).await {
                Ok(_) if &magic == b"R1FR" => {
                    let mut id = [0u8; 1];
                    pipe.read_exact(&mut id).await?;
                    ensure!(matches!(id[0], 1..=3), "R1FR codec inválido");
                    self.codec_id = id[0];
                    self.mode = RawStreamMode::LengthPrefixed;
                }
                Ok(_) => {
                    self.carry.extend_from_slice(&magic);
                    self.mode = RawStreamMode::AnnexB;
                }
                Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    self.eof = true;
                    self.mode = RawStreamMode::LengthPrefixed;
                }
                Err(e) => return Err(e.into()),
            }
        }
        Ok(self.codec_id)
    }

    fn find_next_au_split(&self) -> Option<usize> {
        let data = &self.carry;
        let mut seen_vcl = false;
        let mut i = 0;
        while i + 4 <= data.len() {
            let start_len = if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
                3
            } else if i + 5 <= data.len()
                && data[i] == 0
                && data[i + 1] == 0
                && data[i + 2] == 0
                && data[i + 3] == 1
            {
                4
            } else {
                i += 1;
                continue;
            };
            let nal_pos = i + start_len;
            if nal_pos >= data.len() {
                break;
            }
            let nal = data[nal_pos];
            let (is_boundary, is_vcl) = if self.codec_id == engine::fec::CODEC_H264 {
                let t = nal & 0x1f;
                let vcl = matches!(t, 1 | 5);
                let boundary = matches!(t, 6..=9) || (vcl && seen_vcl);
                (boundary, vcl)
            } else {
                let t = (nal >> 1) & 0x3f;
                let vcl = t <= 31;
                let boundary = matches!(t, 32 | 33 | 34 | 35 | 39) || (vcl && seen_vcl);
                (boundary, vcl)
            };
            if seen_vcl && is_boundary {
                return Some(i);
            }
            if is_vcl {
                seen_vcl = true;
            }
            i = nal_pos + 1;
        }
        None
    }

    /// Not cancel safe: dropping the future halfway through a frame loses the bytes already read
    /// and misaligns everything after it. Keep one future alive until it resolves.
    async fn next_item(
        &mut self,
        pipe: &mut (impl AsyncRead + Unpin),
    ) -> Result<Option<RawStreamItem>> {
        if self.eof {
            return Ok(None);
        }
        let codec_id = self.read_header(pipe).await?;
        if self.eof {
            return Ok(None);
        }
        match self.mode {
            RawStreamMode::LengthPrefixed => {
                let mut len_buf = [0u8; 4];
                match pipe.read_exact(&mut len_buf).await {
                    Ok(_) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                        self.eof = true;
                        return Ok(None);
                    }
                    Err(e) => return Err(e.into()),
                }
                let raw_len = u32::from_le_bytes(len_buf);
                if self.cursor_sync && raw_len == CURSOR_SENTINEL {
                    let mut msg_len_buf = [0u8; 4];
                    pipe.read_exact(&mut msg_len_buf).await?;
                    let msg_len = u32::from_le_bytes(msg_len_buf) as usize;
                    ensure!(
                        msg_len > 0 && msg_len <= CURSOR_MESSAGE_MAX,
                        "cursor inválido"
                    );
                    let mut buf = vec![0u8; msg_len];
                    pipe.read_exact(&mut buf).await?;
                    return Ok(Some(RawStreamItem::Cursor(buf)));
                }
                let len = raw_len as usize;
                ensure!(len > 0 && len <= 8_388_608, "tamanho de quadro inválido");
                let mut buf = vec![0u8; len];
                pipe.read_exact(&mut buf).await?;
                Ok(Some(RawStreamItem::Video(codec_id, buf)))
            }
            RawStreamMode::AnnexB => {
                let mut tmp = [0u8; 32768];
                loop {
                    if let Some(split) = self.find_next_au_split() {
                        let frame: Vec<u8> = self.carry.drain(..split).collect();
                        if !frame.is_empty() {
                            return Ok(Some(RawStreamItem::Video(codec_id, frame)));
                        }
                    }
                    let n = pipe.read(&mut tmp).await?;
                    if n == 0 {
                        self.eof = true;
                        if self.carry.is_empty() {
                            return Ok(None);
                        }
                        let tail = std::mem::take(&mut self.carry);
                        return Ok(Some(RawStreamItem::Video(codec_id, tail)));
                    }
                    self.carry.extend_from_slice(&tmp[..n]);
                    if self.carry.len() > 8_388_608 {
                        anyhow::bail!("quadro Annex-B excedeu o limite");
                    }
                }
            }
            RawStreamMode::Unknown => unreachable!(),
        }
    }
}

pub(crate) fn server_with(
    addr: SocketAddr,
    id: crate::pair::Identity,
) -> Result<(Endpoint, String, [u8; 32])> {
    let invite = id.invitation();
    let secret = id.key;
    let der = CertificateDer::from(id.cert);
    let mut config =
        ServerConfig::with_single_cert(vec![der], PrivatePkcs8KeyDer::from(id.private).into())?;
    let transport = Arc::get_mut(&mut config.transport).unwrap();
    configure_transport(transport, true);
    if resume_enabled() {
        transport.max_idle_timeout(Some(Duration::from_secs(4).try_into()?));
    } else if std::env::var("STREAM_UI_VIEW").as_deref() == Ok("1") {
        // A short outage goes on in the same session. After a longer one the device that held it
        // takes it back with a new connection, so the wait does not lock anyone out.
        transport.max_idle_timeout(Some(Duration::from_secs(10).try_into()?));
    }
    transport
        .max_concurrent_uni_streams(0u8.into())
        .max_concurrent_bidi_streams(1u8.into());
    let std_sock = bind_udp_socket(addr, addr.is_ipv6())?;
    let endpoint = Endpoint::new(
        quinn::EndpointConfig::default(),
        Some(config),
        std_sock,
        quinn::default_runtime().context("runtime indisponível")?,
    )?;
    Ok((endpoint, invite, secret))
}
async fn send(c: Connection, secret: [u8; 32], mode: &str) -> Result<u32> {
    send_allowed(c, secret, mode, crate::pair::Grants::Voice).await
}
pub(crate) async fn send_allowed(
    c: Connection,
    secret: [u8; 32],
    mode: &str,
    grants: crate::pair::Grants,
) -> Result<u32> {
    let perms = crate::pair::Identity::default_perms_for(grants);
    send_session(c, &[(secret, grants, perms)], mode, None).await
}
fn authenticate(
    hello: &[u8; 36],
    records: &[([u8; 32], crate::pair::Grants, u32)],
) -> Result<(crate::pair::Grants, u32)> {
    ensure!(
        &hello[..4] == VERSION
            || &hello[..4] == b"MIC1"
            || &hello[..3] == b"CP1"
            || &hello[..3] == b"CP2",
        "convite inválido"
    );
    let mut found = None;
    for (key, profile, perms) in records {
        if bool::from(key.ct_eq(&hello[4..])) {
            ensure!(found.is_none(), "credencial ambígua");
            found = Some((*profile, *perms & crate::pair::PERM_ALL));
        }
    }
    found.context("convite inválido")
}

/// What the person asked the other computer to do during the session. An older host refuses a
/// profile that has these, so the ones it does not announce come back as text for the person.
async fn host_options(addr: SocketAddr) -> (u8, Vec<&'static str>) {
    use stream_access::profile::{EXT_MUTE_HOST, EXT_ONLY_VIRTUAL};
    let on = |key: &str| std::env::var(key).as_deref() == Ok("1");
    let mute = on("STREAM_CLIENT_MUTE_HOST") && on("STREAM_LISTEN");
    let only = on("STREAM_CLIENT_ONLY_VIRTUAL") && on("STREAM_CLIENT_VIRTUAL_DISPLAY");
    if !mute && !only {
        return (0, Vec::new());
    }
    let info = crate::nearby::probe_info(addr).await.ok();
    let (mut options, mut missing) = (0, Vec::new());
    for (wanted, understood, flag, what) in [
        (
            mute,
            info.as_ref().is_some_and(|i| i.mute_host),
            EXT_MUTE_HOST,
            "ficar sem som",
        ),
        (
            only,
            info.as_ref().is_some_and(|i| i.only_virtual),
            EXT_ONLY_VIRTUAL,
            "apagar as outras telas",
        ),
    ] {
        if wanted && understood {
            options |= flag;
        } else if wanted {
            missing.push(what);
        }
    }
    (options, missing)
}

fn client_stream_profile_from_env(
    host_options: u8,
) -> Result<Option<stream_access::profile::StreamProfile>> {
    use stream_access::profile::*;
    if std::env::var("STREAM_CLIENT_PROFILE").as_deref() != Ok("1") {
        return Ok(None);
    }
    let parse_u16 = |k: &str, d: u16| -> Result<u16> {
        std::env::var(k).map_or(Ok(d), |v| Ok(v.parse::<u16>()?))
    };
    let parse_u32 = |k: &str, d: u32| -> Result<u32> {
        std::env::var(k).map_or(Ok(d), |v| Ok(v.parse::<u32>()?))
    };
    let mut flags = FLAG_LOW_LATENCY;
    if std::env::var("STREAM_CLIENT_HDR").as_deref() == Ok("1") {
        flags |= FLAG_HDR_10BIT;
    }
    if std::env::var("STREAM_CLIENT_ADAPT").as_deref() != Ok("0") {
        flags |= FLAG_ADAPTIVE;
    }
    if std::env::var("STREAM_CLIENT_MATCH_DISPLAY").as_deref() == Ok("1") {
        flags |= FLAG_MATCH_DISPLAY;
    }
    if std::env::var("STREAM_CLIENT_YUV444").as_deref() == Ok("1") {
        flags |= FLAG_YUV444;
    }
    if std::env::var("STREAM_NATIVE").as_deref() == Ok("1") && media::has_raw_player() {
        flags |= FLAG_RAW_VIDEO;
        if std::env::var("STREAM_FORCE_RELIABLE").as_deref() != Ok("1") {
            flags |= FLAG_FRAME_DATAGRAM;
            if std::env::var("STREAM_LOCAL_CURSOR").as_deref() != Ok("0")
                && std::env::var("STREAM_MOUSE").as_deref() != Ok("off")
            {
                flags |= FLAG_CURSOR_SYNC;
            }
        }
    }
    let mut ext_flags = 0u8;
    if std::env::var("STREAM_CLIENT_GAME_MODE").as_deref() == Ok("1") {
        ext_flags |= EXT_GAME_MODE;
    }
    if std::env::var("STREAM_CLIENT_VIRTUAL_DISPLAY").as_deref() == Ok("1") {
        ext_flags |= EXT_VIRTUAL_DISPLAY;
    }
    ext_flags |= host_options;
    let codec = std::env::var("STREAM_CLIENT_CODEC")
        .ok()
        .map_or(CODEC_AUTO, |v| parse_codec(&v));
    let p = StreamProfile {
        width: parse_u16("STREAM_CLIENT_WIDTH", 0)?,
        height: parse_u16("STREAM_CLIENT_HEIGHT", 0)?,
        fps: parse_u16("STREAM_CLIENT_FPS", 60)?,
        kbps: parse_u32("STREAM_CLIENT_KBPS", 0)?,
        codec,
        flags,
        ext_flags,
    };
    Ok(Some(p.validate()?))
}

fn peer_extras_mask(perms: u32) -> u8 {
    let mut mask = 0u8;
    if perms & crate::pair::PERM_CLIPBOARD != 0 {
        mask |= crate::extras::TEXT;
    }
    if perms & crate::pair::PERM_WEBCAM != 0 {
        mask |= crate::extras::CAMERA | crate::extras::VIRTUAL;
    }
    if perms & crate::pair::PERM_APPS != 0 {
        mask |= crate::extras::LIBRARY;
    }
    if perms != 0 {
        mask |= crate::extras::SCREEN;
    }
    mask
}

fn host_extras_allowed(per_client_mode: bool, has_commands: bool, perms: u32) -> u8 {
    let peer = peer_extras_mask(perms);
    if per_client_mode && has_commands {
        let on = |k| std::env::var(k).as_deref() == Ok("1");
        let hw = crate::extras::TEXT
            | crate::extras::CAMERA
            | (u8::from(on("STREAM_CAMERA_APPS")) * crate::extras::VIRTUAL)
            | (u8::from(on("STREAM_LIBRARY")) * crate::extras::LIBRARY)
            | (u8::from(on("STREAM_SELECTED_SCREEN")) * crate::extras::SCREEN);
        hw & peer
    } else {
        crate::extras::flags() & peer
    }
}

#[test]
fn separate_device_permissions() {
    use crate::pair::{Grants::*, *};
    let keys = [([1; 32], View, 0), ([2; 32], Desktop, PERM_ALL)];
    let mut hello = [1; 36];
    hello[..3].copy_from_slice(b"CP1");
    assert_eq!(authenticate(&hello, &keys).unwrap(), (View, 0));
    assert!(authenticate(&hello, &keys[1..]).is_err());
    hello[4..].fill(2);
    assert_eq!(authenticate(&hello, &keys).unwrap(), (Desktop, PERM_ALL));
    assert!(authenticate(&hello, &[keys[1], keys[1]]).is_err());
    hello[0] = 0;
    assert!(authenticate(&hello, &keys).is_err());
    // Per-client extras gating honors individual permission bits.
    assert_eq!(peer_extras_mask(0), 0);
    assert_eq!(
        peer_extras_mask(PERM_CLIPBOARD),
        crate::extras::TEXT | crate::extras::SCREEN
    );
    assert_eq!(
        peer_extras_mask(PERM_WEBCAM),
        crate::extras::CAMERA | crate::extras::VIRTUAL | crate::extras::SCREEN
    );
    assert_eq!(
        peer_extras_mask(PERM_APPS),
        crate::extras::LIBRARY | crate::extras::SCREEN
    );
    assert_eq!(
        host_extras_allowed(true, true, PERM_CLIPBOARD) & crate::extras::TEXT,
        crate::extras::TEXT
    );
    assert_eq!(
        host_extras_allowed(true, true, PERM_CLIPBOARD) & crate::extras::CAMERA,
        0
    );
}

/// QUIC close code for an input channel that stopped accepting writes. A half written packet
/// misaligns every later one, so the only safe way out is a new session.
const INPUT_STALLED: u32 = 3;
const INPUT_WRITE: Duration = Duration::from_secs(4);

/// Writes the packets in order. Returns false when a write did not finish in time.
async fn write_ordered(
    channel: &mut (impl tokio::io::AsyncWrite + Unpin),
    rx: &mut tokio::sync::mpsc::Receiver<[u8; 24]>,
    limit: Duration,
) -> bool {
    while let Some(pkt) = rx.recv().await {
        match timeout(limit, channel.write_all(&pkt)).await {
            Ok(Ok(())) => {}
            Ok(Err(_)) => break,
            Err(_) => {
                let kind = match pkt[4] {
                    16 => "key",
                    17 => "scroll",
                    _ => "input",
                };
                eprintln!("ordered_{kind}_write_timeout=1");
                return false;
            }
        }
    }
    true
}

#[derive(Debug)]
pub struct InputStalled;

impl std::fmt::Display for InputStalled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("canal de teclado e mouse parou de responder")
    }
}

impl std::error::Error for InputStalled {}

#[derive(Debug)]
pub struct AuthRevoked;

impl std::fmt::Display for AuthRevoked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("pareamento revogado pelo host")
    }
}

impl std::error::Error for AuthRevoked {}

/// Opens the system dialog when the screen of this session comes from the portal.
#[cfg(target_os = "linux")]
pub(crate) async fn linux_portal_for(mode: &str, control: bool) -> Result<()> {
    if !matches!(mode, "desktop" | "window")
        || crate::linux_host::capture_binary().is_none()
        || crate::linux_host::current_source(mode)? != crate::linux_host::Source::Portal
    {
        return Ok(());
    }
    crate::linux_portal::prepare(control, !crate::linux_host::asks_every_time()).await
}

pub(crate) async fn send_session(
    c: Connection,
    records: &[([u8; 32], crate::pair::Grants, u32)],
    mode: &str,
    commands: Option<&mut tokio::sync::mpsc::Receiver<String>>,
) -> Result<u32> {
    let (ctrl, mut auth) = timeout(AUTH, c.accept_bi()).await??;
    let mut hello = [0; 36];
    timeout(AUTH, auth.read_exact(&mut hello)).await??;
    send_session_with_hello(
        c,
        ctrl,
        auth,
        hello,
        records,
        mode,
        commands,
        #[cfg(debug_assertions)]
        None,
    )
    .await
}

#[cfg(debug_assertions)]
pub(crate) enum DemoChannel<'a> {
    Catalog(&'a mut crate::extras::DemoCatalog),
    Text,
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn send_session_with_hello(
    c: Connection,
    mut ctrl: quinn::SendStream,
    mut auth: quinn::RecvStream,
    hello: [u8; 36],
    records: &[([u8; 32], crate::pair::Grants, u32)],
    mode: &str,
    commands: Option<&mut tokio::sync::mpsc::Receiver<String>>,
    #[cfg(debug_assertions)] demo: Option<DemoChannel<'_>>,
) -> Result<u32> {
    #[cfg(debug_assertions)]
    let demo_mask = match &demo {
        Some(DemoChannel::Catalog(_)) => crate::extras::LIBRARY,
        Some(DemoChannel::Text) => crate::extras::TEXT,
        None => 0,
    };
    #[cfg(not(debug_assertions))]
    let demo_mask = 0;
    let fixture = demo_mask != 0;
    let (grants, perms) = match authenticate(&hello, records) {
        Ok(g) => g,
        Err(err) => {
            if !fixture
                && (&hello[..4] == VERSION
                    || &hello[..4] == b"MIC1"
                    || &hello[..3] == b"CP1"
                    || &hello[..3] == b"CP2")
            {
                let _ = ctrl.write_all(b"REV0").await;
                let _ = ctrl.finish();
                let _ = timeout(Duration::from_millis(500), ctrl.stopped()).await;
            }
            return Err(err);
        }
    };
    let client_profile = if &hello[..3] == b"CP2" {
        let mut raw_profile = [0u8; 16];
        timeout(AUTH, auth.read_exact(&mut raw_profile)).await??;
        Some(stream_access::profile::StreamProfile::decode(&raw_profile)?)
    } else {
        None
    };
    ensure!(c.max_datagram_size().unwrap_or(0) >= SIZE + 11);

    let allow_control = perms & crate::pair::PERM_CONTROL != 0;
    let mut desktop = mode == "desktop" && grants == crate::pair::Grants::Desktop && allow_control;
    let mut view_only = !allow_control;
    ensure!(
        !fixture
            || (mode == "demo"
                && view_only
                && commands.is_none()
                && c.remote_address().ip().is_loopback())
    );
    // macOS pre-flight Screen Recording check BEFORE writing DTP1/RFD1 so clients fail fast with CAP0.
    #[cfg(target_os = "macos")]
    if mode != "demo" && !fixture && !crate::apple::screen_recording_granted() {
        let msg = "Gravação de Tela não autorizada neste Mac. Autorize em Ajustes do Sistema → Privacidade e Segurança → Gravação de Tela e reabra o Stream.";
        println!("permission-missing screen_recording {msg}");
        crate::session_log::error(
            "host",
            &format!("permission-missing screen_recording: {msg}"),
        );
        let _ = ctrl.write_all(b"CAP0").await;
        let _ = ctrl.finish();
        let _ = timeout(Duration::from_millis(500), ctrl.stopped()).await;
        anyhow::bail!("host-missing-screen-recording: {msg}");
    }
    let mut downgraded_accessibility = false;
    #[cfg(target_os = "macos")]
    let mut mac_input = if mode != "demo" && allow_control && (grants.input() || desktop) {
        if !crate::apple::accessibility_granted() {
            let msg = "Acessibilidade não autorizada neste Mac — sessão iniciada em modo somente visualização. Autorize em Ajustes do Sistema → Privacidade e Segurança → Acessibilidade.";
            println!("permission-missing accessibility {msg}");
            crate::session_log::warn("host", &format!("permission-missing accessibility: {msg}"));
            desktop = false;
            view_only = true;
            downgraded_accessibility = true;
            None
        } else {
            match crate::apple::Input::session(true).await {
                Ok(input) => input,
                Err(err) => {
                    let msg = "Acessibilidade indisponível neste Mac — sessão iniciada em modo somente visualização. Autorize em Ajustes do Sistema → Privacidade e Segurança → Acessibilidade.";
                    println!("permission-missing accessibility {msg}");
                    crate::session_log::warn(
                        "host",
                        &format!("mac_input session failed, downgrading to view-only: {err:#}"),
                    );
                    desktop = false;
                    view_only = true;
                    downgraded_accessibility = true;
                    None
                }
            }
        }
    } else {
        None
    };
    // The portal has to be asked before input is chosen, and before the capture starts.
    #[cfg(target_os = "linux")]
    if mode != "demo" && !fixture {
        linux_portal_for(mode, allow_control).await?;
    }
    #[cfg(target_os = "linux")]
    let linux_game = if mode != "demo"
        && !fixture
        && allow_control
        && (desktop || (mode == "desktop" && grants == crate::pair::Grants::Mouse))
    {
        match crate::controls::Game::desktop_for(None) {
            Ok(game) => Some(game),
            Err(err) => {
                let msg = "Este computador não aceita controle remoto: libere o acesso a /dev/uinput ou o controle pelo portal. Sessão iniciada em modo somente visualização.";
                println!("permission-missing accessibility {msg}");
                crate::session_log::warn(
                    "host",
                    &format!("input unavailable, downgrading to view-only: {err:#}"),
                );
                desktop = false;
                view_only = true;
                downgraded_accessibility = true;
                None
            }
        }
    } else {
        None
    };
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let _ = (&mut desktop, &mut view_only, &mut downgraded_accessibility);
    // DTP1 is required by the mobile catalog. In the fixture only the wire
    // handshake changes. Desktop input devices remain disabled.
    let ordered_protocol = desktop || demo_mask == crate::extras::LIBRARY;
    let host_max_fps = std::env::var("STREAM_MAX_FPS")
        .ok()
        .and_then(|v| v.parse::<u32>().ok())
        .map_or(500, |v| v.clamp(10, 500));
    // The last one goes first: the other screens are back before the virtual one is gone.
    #[cfg(windows)]
    let (mut _vdisplay_guard, virtual_display_key, _alone) = {
        let allow_vdisplay = (perms & crate::pair::PERM_DISPLAY != 0)
            && std::env::var("STREAM_ALLOW_VIRTUAL_DISPLAY").as_deref() != Ok("0");
        let want_vdisplay = mode == "desktop"
            && !fixture
            && allow_vdisplay
            && (client_profile.is_some_and(|p| p.virtual_display())
                || !crate::display::has_active_display());
        if want_vdisplay && crate::vdisplay::driver_available() {
            let (vw, vh, vfps) = match client_profile {
                Some(p) if p.width >= 640 && p.height >= 360 => {
                    let f = if p.fps == 0 { 60 } else { u32::from(p.fps) }.clamp(10, host_max_fps);
                    (u32::from(p.width), u32::from(p.height), f)
                }
                Some(p) => {
                    let f = if p.fps == 0 { 60 } else { u32::from(p.fps) }.clamp(10, host_max_fps);
                    (1920, 1080, f)
                }
                None => (1920, 1080, 60.min(host_max_fps)),
            };
            let peer_key: [u8; 32] = hello[4..36].try_into().unwrap_or([0; 32]);
            // The privacy cover needs the screen it covers.
            let only = desktop
                && client_profile.is_some_and(|p| p.only_virtual())
                && std::env::var_os("STREAM_COVER_KEY").is_none();
            match tokio::task::spawn_blocking(move || {
                let guard = crate::vdisplay::create(
                    vw,
                    vh,
                    vfps,
                    &peer_key,
                    crate::display::adapter_luid(),
                )?;
                let ready = || {
                    crate::display::wait_for_display_ready(
                        guard.device_name(),
                        Duration::from_secs(4),
                    )
                };
                let mut key = ready()?;
                let alone = only
                    .then(|| crate::exclusive::alone(guard.device_name()))
                    .and_then(|started| {
                        started
                            .inspect_err(|e| eprintln!("other_screens_stay_on: {e:#}"))
                            .ok()
                    });
                if alone.is_some() {
                    key = ready()?;
                }
                Ok::<_, anyhow::Error>((guard, key, alone))
            })
            .await
            {
                Ok(Ok((guard, key, alone))) => {
                    eprintln!(
                        "virtual_display_ready={} ({}) {}x{}@{} alone={}",
                        guard.device_name(),
                        guard.backend_name(),
                        vw,
                        vh,
                        vfps,
                        u8::from(alone.is_some())
                    );
                    (Some(guard), Some(key), alone)
                }
                Ok(Err(err)) => {
                    eprintln!("virtual_display_create_failed: {err:#}");
                    (None, None, None)
                }
                Err(err) => {
                    eprintln!("virtual_display_create_join_failed: {err:#}");
                    (None, None, None)
                }
            }
        } else {
            (None, None, None)
        }
    };
    #[cfg(not(windows))]
    let virtual_display_key: Option<String> = None;
    #[cfg(windows)]
    let mut game = if desktop
        || (mode == "desktop" && grants == crate::pair::Grants::Mouse && allow_control)
    {
        match crate::controls::Game::desktop_for(virtual_display_key.as_deref()) {
            Ok(g) => g,
            Err(err) => {
                eprintln!("desktop_target_error: {err}");
                if !fixture {
                    let _ = ctrl.write_all(b"DSP0").await;
                    let _ = ctrl.finish();
                    let _ = timeout(Duration::from_millis(500), ctrl.stopped()).await;
                }
                return Err(err);
            }
        }
    } else {
        crate::controls::Game::new(mode != "demo" && allow_control && grants.input())
    };
    #[cfg(target_os = "linux")]
    let mut game = linux_game.unwrap_or_else(|| {
        crate::controls::Game::new(mode != "demo" && allow_control && grants.input())
    });
    #[cfg(windows)]
    let touch = (&hello[..3] == b"CP1" || &hello[..3] == b"CP2")
        && hello[3] & 128 != 0
        && std::env::var("STREAM_TOUCH").as_deref() == Ok("1");
    #[cfg(windows)]
    let ink = (&hello[..3] == b"CP1" || &hello[..3] == b"CP2")
        && hello[3] & 32 != 0
        && std::env::var("STREAM_PEN").as_deref() == Ok("1");
    // The person may share the screen in the portal and refuse the control.
    #[cfg(target_os = "linux")]
    let control_refused = crate::linux_portal::refused();
    #[cfg(windows)]
    let control_refused = false;
    #[cfg(any(windows, target_os = "linux"))]
    let mut pads = crate::gamepads::Pads::new(
        false,
        std::env::var("STREAM_GAME_PID")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0),
        mode != "demo" && grants.input() && !control_refused,
    );
    #[cfg(any(windows, target_os = "linux"))]
    if desktop {
        pads.enable_desktop();
    }
    let mut watchdog = interval(Duration::from_millis(20));

    let caps = &hello[..3] == b"CP1" || &hello[..3] == b"CP2";
    let wants_mic = if caps {
        hello[3] & 8 != 0
    } else {
        &hello[..4] == b"MIC1"
    };
    let (encoder, mut ten) =
        media::selection_for_client(mode, if caps { hello[3] } else { 3 }, client_profile);
    let yuv444 = cfg!(windows)
        && !encoder.starts_with("av1_")
        && (!encoder.starts_with("h264_")
            || std::env::var("STREAM_FORCE_H264_444").as_deref() == Ok("1"))
        && client_profile.is_some_and(|p| p.yuv444());
    if yuv444 {
        // Native D3D11 NVENC uses 8-bit AYUV for 4:4:4; keep 10-bit strictly on P010 4:2:0.
        ten = false;
    }
    let game_mode = client_profile.is_some_and(|p| p.game_mode());
    let mkv = encoder.starts_with("av1_");
    let reliable = std::env::var("STREAM_RELIABLE").as_deref() == Ok("1");
    let force_reliable = std::env::var("STREAM_FORCE_RELIABLE").as_deref() == Ok("1");
    #[cfg(target_os = "linux")]
    let linux_capture = crate::linux_host::capture_binary().is_some();
    #[cfg(not(target_os = "linux"))]
    let linux_capture = false;
    let can_capture_raw = mode == "desktop"
        && (linux_capture
            || (cfg!(windows)
                && encoder.ends_with("_nvenc")
                && std::env::var("STREAM_SOURCE_PQ").as_deref() != Ok("1")
                && std::env::var_os("STREAM_AUDIO").is_none())
            || (cfg!(target_os = "macos")
                && matches!(encoder.as_str(), "h264_videotoolbox" | "hevc_videotoolbox")));
    let rfd = !force_reliable
        && can_capture_raw
        && client_profile.is_some_and(|p| p.frame_datagram())
        && c.max_datagram_size().unwrap_or(0)
            >= engine::fec::HEADER_LEN + engine::fec::SHARD_PAYLOAD;
    let raw = rfd
        || (can_capture_raw
            && (media::raw_video(mode)
                && !(caps && hello[3] & 64 != 0)
                && !ten
                && client_profile.is_none_or(|p| p.height == 0)
                || (reliable && client_profile.is_some_and(|p| p.raw_video()))));
    let use_reliable_stream = reliable && !rfd;
    let fast = raw || use_reliable_stream && media::fast_ts(mode);
    let rtp_enabled =
        std::env::var("STREAM_RTP").as_deref() == Ok("1") && !use_reliable_stream && !rfd && !mkv;
    if rtp_enabled {
        ensure!(
            c.max_datagram_size().unwrap_or(0) >= engine::rtp::MAX,
            "MTU insuficiente para RTP1"
        )
    }
    let mut rtp = engine::rtp::Sender::new(rand::random(), rand::random(), rand::random());
    let epoch = Instant::now();
    let header = if rfd {
        b"RFD1"
    } else {
        match (use_reliable_stream, mkv) {
            (false, false) if rtp_enabled => b"RTP1",
            (true, _) if raw => b"RAW1",
            (true, false) if fast => b"RAU1",
            (true, true) => b"RMK1",
            (true, false) => b"RTS1",
            (false, true) => b"MKV1",
            _ => VERSION,
        }
    };
    if downgraded_accessibility {
        ctrl.write_all(b"VNW1").await?;
    }
    if ordered_protocol {
        c.set_max_concurrent_uni_streams(1u8.into());
        ctrl.write_all(b"DTP1").await?;
    }
    ctrl.write_all(header).await?;
    crate::session_log::info(
        "host",
        &format!(
            "session_start peer={} mode={} encoder={} header={} yuv444={} ten={} desktop={} view_only={}",
            c.remote_address().ip(),
            mode,
            encoder,
            std::str::from_utf8(header).unwrap_or("?"),
            yuv444,
            ten,
            desktop,
            view_only
        ),
    );
    #[cfg(windows)]
    if commands.is_some() && crate::extras::flags() & crate::extras::SCREEN != 0 {
        ensure!(std::env::var_os("STREAM_DISPLAY_KEY").is_some());
        crate::display::capture_target().inspect_err(|_| println!("screen-unavailable"))?;
    }
    let microphone = wants_mic
        && (perms & crate::pair::PERM_MICROPHONE != 0)
        && (grants.microphone() || commands.is_some())
        && mode != "demo"
        && std::env::var_os("STREAM_MIC_RETURN").is_some();
    if wants_mic {
        ctrl.write_all(&[u8::from(microphone)]).await?;
    }
    let mut ready = [0; 1];
    timeout(AUTH, auth.read_exact(&mut ready)).await??;
    // An optional channel refused by a host without a command pipe must
    // not prevent authentication and playback of the base session.
    let per_client_perms = std::env::var("STREAM_PER_CLIENT_PERMS").as_deref() == Ok("1");
    let extras = if ready == [3] {
        let mut request = [0];
        timeout(AUTH, auth.read_exact(&mut request)).await??;
        let accepted = crate::extras::negotiate(
            request[0],
            if fixture {
                demo_mask
            } else if commands.is_none() {
                if desktop
                    && perms & crate::pair::PERM_APPS != 0
                    && crate::extras::host_catalog_configured()
                {
                    crate::extras::LIBRARY
                } else {
                    0
                }
            } else {
                host_extras_allowed(per_client_perms, commands.is_some(), perms)
            },
        )?;
        if accepted
            & (crate::extras::TEXT
                | crate::extras::CAMERA
                | crate::extras::VIRTUAL
                | crate::extras::LIBRARY)
            != 0
        {
            c.set_max_concurrent_bi_streams(2u8.into());
        }
        ctrl.write_all(&[accepted]).await?;
        accepted
    } else {
        ensure!(ready == [2], "player não confirmou a sessão");
        0
    };
    let mut ordered = if ordered_protocol {
        Some(timeout(AUTH, c.accept_uni()).await??)
    } else {
        None
    };
    let mut packet = [0u8; 24];
    let mut input_used = 0;
    if desktop {
        println!("streaming-desktop {}", c.remote_address().ip());
    }
    if view_only && commands.is_some() {
        println!("viewing {}", c.remote_address().ip());
    }
    if grants == crate::pair::Grants::Mouse {
        println!("streaming {}", c.remote_address().ip());
    }
    let audio_allow = mode != "demo" && !(cfg!(target_os = "linux") && mode == "portal");
    let audio_surround = caps && hello[3] & 16 != 0;
    let audio_route = crate::audio::Route::Direct(c.clone());
    let audio_started_at = Instant::now();
    // Start audio capture/playback concurrently with display setup and encoder spawn.
    let panel = commands.is_some();
    let audio_notice: crate::audio::Notice = std::sync::Arc::new(move |service| {
        crate::session_log::warn("host", &format!("sound stopped: {service:?}"));
        if panel {
            println!("{}", crate::audio::host_event(service));
        }
    });
    let audio_task = tokio::task::spawn_blocking(move || {
        crate::audio::Audio::start(
            audio_route,
            true,
            audio_allow,
            microphone,
            audio_surround,
            audio_notice,
        )
    });
    let cursor_sync = rfd
        && desktop
        && (cfg!(windows) || linux_capture)
        && client_profile.is_some_and(|p| p.cursor_sync());
    let allow_display = perms & crate::pair::PERM_DISPLAY != 0;
    let virtual_display = allow_display
        && client_profile.is_some_and(|p| p.virtual_display())
        && std::env::var("STREAM_ALLOW_VIRTUAL_DISPLAY").as_deref() != Ok("0");
    let allow_match_display =
        allow_display && std::env::var("STREAM_ALLOW_CLIENT_DISPLAY_MODE").as_deref() != Ok("0");
    let match_display = allow_match_display && client_profile.is_some_and(|p| p.match_display());
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut video_req = if let Some(p) = client_profile {
        let req_fps = if p.fps == 0 { 60 } else { u32::from(p.fps) }.clamp(10, host_max_fps);
        media::VideoRequest {
            max_width: p.width,
            max_height: p.height,
            fps: Some(req_fps),
            adapt: p.adaptive(),
            match_display,
            display_matched: false,
            cursor_sync,
            yuv444,
            game_mode,
            virtual_display,
            target_display_key: virtual_display_key.clone(),
            pes_length: false,
            frame_datagram: rfd,
            format_report: None,
        }
    } else {
        media::VideoRequest {
            target_display_key: virtual_display_key.clone(),
            ..media::VideoRequest::default()
        }
    };
    #[cfg(windows)]
    let client_display_mode = client_profile
        .filter(|_| match_display || virtual_display)
        .filter(|p| p.width > 0 && p.height > 0)
        .map(|p| format!("{}x{}@{}", p.width, p.height, video_req.fps.unwrap_or(60)));
    #[cfg(windows)]
    let mut display = crate::display::Session::begin_with_target(
        mode,
        client_display_mode.as_deref(),
        virtual_display,
        allow_match_display,
        virtual_display_key.as_deref(),
    )
    .inspect_err(|_| {
        if commands.is_some() {
            println!("display-unavailable");
        }
    })?;
    #[cfg(windows)]
    {
        video_req.display_matched = display.matched_mode()
            && _vdisplay_guard
                .as_ref()
                .is_none_or(|guard| guard.matched_mode());
    }
    // Bit 6 is how the phone apps ask for TS.
    video_req.pes_length = caps && hello[3] & 64 != 0;
    let budget = std::env::var("STREAM_MAX_KBPS").map_or(Ok(0), |v| v.parse::<u32>())?;
    ensure!(
        budget == 0 || (500..=600_000).contains(&budget),
        "limite inválido"
    );
    let mut auto_screen = None;
    let mut auto_host_max = 500_000;
    let requested = if let Some(p) = client_profile {
        let host_max_kbps = std::env::var("STREAM_HOST_MAX_KBPS")
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
            .filter(|&v| v > 0)
            .unwrap_or(500_000)
            .clamp(500, 500_000);
        #[cfg(windows)]
        let screen = desktop_size(mode, virtual_display, virtual_display_key.as_deref());
        #[cfg(not(windows))]
        let screen = None;
        let p = stream_access::profile::StreamProfile {
            fps: video_req.fps.map_or(p.fps, |fps| fps as u16),
            ..p
        };
        (auto_screen, auto_host_max) = (screen, host_max_kbps);
        p.effective_kbps_on(yuv444, screen)
            .min(host_max_kbps)
            .clamp(500, 500_000)
    } else {
        std::env::var("STREAM_KBPS").map_or(Ok(6000), |v| v.parse::<u32>())?
    };
    ensure!((500..=500_000).contains(&requested), "bitrate inválido");
    let parity = if use_reliable_stream || rfd {
        0
    } else {
        match std::env::var("STREAM_FEC").as_deref() {
            Ok("1") => 1,
            Ok("2" | "auto") => 2,
            _ => 0,
        }
    };
    let audio_reserve = if std::env::var("STREAM_SURROUND").as_deref() == Ok("1") {
        512
    } else if mode == "demo"
        || std::env::var("STREAM_LOOPBACK").as_deref() == Ok("1")
        || std::env::var_os("STREAM_AUDIO").is_some()
    {
        224
    } else {
        0
    };
    // On RFD1 the target already includes the parity, so only sound and control come off the budget.
    let target = if rfd {
        crate::policy::link_rate(requested, budget, audio_reserve)
    } else {
        crate::policy::video_rate(requested, budget, parity, audio_reserve)
    };
    ensure!(
        target >= 500,
        "orçamento insuficiente para vídeo a 500 kbps, áudio e reparos"
    );
    if target != requested {
        eprintln!("encoder_kbps={target} motivo=orçamento de rede");
    }
    if let Some(p) = client_profile
        && commands.is_some()
    {
        let reported_fps = video_req.fps.unwrap_or(60);
        println!(
            "session-profile {}x{} {}fps {}kbps {}",
            p.width, p.height, reported_fps, target, encoder
        );
    }
    // A bitrate chosen by the person stays. An automatic one follows what the capture produces.
    let auto_rate = client_profile
        .filter(|p| p.kbps == 0)
        .map(|p| crate::policy::AutoRate {
            profile: stream_access::profile::StreamProfile {
                fps: video_req.fps.map_or(p.fps, |fps| fps as u16),
                ..p
            },
            yuv444,
            screen: auto_screen,
            host_max: auto_host_max,
            budget,
            audio: audio_reserve,
            parity: (!rfd).then_some(parity),
        });
    let (format_tx, format_rx) = tokio::sync::watch::channel(None::<media::CaptureFormat>);
    video_req.format_report = auto_rate.map(|_| media::FormatReport(format_tx));
    // Status is scoped to this connection. Old TS viewers ignore unknown datagrams.
    let report_quality = use_reliable_stream && caps && hello[3] & 64 != 0;
    let mut report_seq = 0u32;
    let (_quality_tx, quality_rx) = tokio::sync::watch::channel(stream_access::quality::Target {
        kbps: target,
        reason: stream_access::quality::Reason::Initial,
    });
    #[cfg(target_os = "macos")]
    let mac_ctrl_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
    #[cfg(target_os = "macos")]
    let mac_display = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
    #[cfg(target_os = "macos")]
    if let Some(input) = mac_input.as_mut() {
        input.await_display(mac_display.clone());
    }
    let (mut child, _capture) = match media::source(
        mode,
        encoder.clone(),
        ten,
        raw,
        &crate::audio::Route::Direct(c.clone()),
        if rfd {
            crate::flow::video_kbps(target, base_fec(yuv444, c.rtt()))
        } else {
            target
        },
        &video_req,
        #[cfg(target_os = "macos")]
        media::MacSource::DirectWithControl(_quality_tx, mac_ctrl_slot.clone(), mac_display),
    ) {
        Ok(pair) => pair,
        Err(err) => {
            let reason = media::last_capture_error().unwrap_or_else(|| format!("{err:#}"));
            println!("capture-failed");
            println!("host-error host-capture-failed {reason}");
            crate::session_log::error("host", &format!("capture-failed spawn: {reason}"));
            c.close(2u32.into(), b"ENC0");
            return Err(err);
        }
    };
    let audio = audio_task.await.context("falha ao inicializar áudio")?;
    // The sound comes back when this goes away, together with the session.
    #[cfg(windows)]
    let _silence = (desktop && audio.capturing() && client_profile.is_some_and(|p| p.mute_host()))
        .then(|| {
            tokio::task::spawn_blocking(|| {
                crate::exclusive::silence()
                    .inspect(|_| eprintln!("host_silent=1"))
                    .inspect_err(|e| eprintln!("host_silent=0 {e:#}"))
            })
        });
    if panel && microphone && audio.output() {
        println!("voice-ready");
    }
    if let Some(rem) = Duration::from_millis(20).checked_sub(audio_started_at.elapsed()) {
        tokio::time::sleep(rem).await;
    }
    if let Ok(Some(early_exit)) = child.try_wait()
        && !early_exit.success()
    {
        let reason = media::last_capture_error()
            .unwrap_or_else(|| format!("captura encerrou imediatamente ({early_exit})"));
        println!("capture-failed");
        println!("host-error host-capture-failed {reason}");
        crate::session_log::error("host", &format!("capture-failed early exit: {reason}"));
        c.close(2u32.into(), b"ENC0");
        anyhow::bail!("host-capture-failed: {reason}");
    }
    let mut pipe_raw = child.stdout.take();
    let mut pipe = if rfd { None } else { pipe_raw.take() };
    let mut stream = if use_reliable_stream {
        Some(c.open_uni().await?)
    } else {
        None
    };
    let mut tx = Sender::default();
    let mut cache = crate::policy::Cache::default();
    #[cfg(windows)]
    let _timer = crate::policy::Precision::start(true);
    #[cfg(windows)]
    let _prio = crate::policy::HighPriority::start();
    let mut pacer = crate::policy::Pacer::new(budget, Instant::now());
    pacer.start(&c);
    let budget_epoch = Instant::now();
    let immediate = fast || std::env::var("STREAM_PUSH").as_deref() == Ok("1");
    // A read takes all the encoder has ready, so writing after each one never holds
    // the end of a frame. The viewer counts blocks from the total bytes.
    let push = immediate || header == b"RTS1";
    let mut buf = vec![
        0;
        if use_reliable_stream && immediate && budget == 0 {
            16384
        } else {
            SIZE
        }
    ];
    let mut sent_bytes = 0u64;
    let mut filled = 0;
    let induce = mode == "demo" && std::env::var("STREAM_DROP").as_deref() == Ok("1");
    let policy = std::env::var("STREAM_FEC").unwrap_or_default();
    let mut fec: u8 = match policy.as_str() {
        "2" => 2,
        "1" => 1,
        _ => 0,
    };
    let mut feedback = Instant::now();
    let direct = raw && !rfd && std::env::var_os("STREAM_ENGINE_KEY").is_none();
    let adaptive = (direct || rfd)
        && (std::env::var("STREAM_ADAPT").as_deref() == Ok("1")
            || client_profile.is_some_and(|p| p.adaptive()));
    let mut rate = crate::adaptive::Rate::new(target)?;
    let mut command = child.stdin.take();
    #[cfg(target_os = "macos")]
    let mac_ctrl = mac_ctrl_slot.lock().unwrap().take();
    let mut idr = crate::policy::IdrLimit::default();
    let mut refresh = if direct && command.is_some() {
        REFRESH.subscribe()
    } else {
        None
    };
    let (requests, mut nacks) = tokio::sync::mpsc::channel::<bytes::Bytes>(64);
    let (idr_tx, mut idr_rx) = tokio::sync::mpsc::channel::<Instant>(16);
    let (rfi_tx, mut rfi_rx) = tokio::sync::mpsc::channel::<(u32, u32)>(16);
    let (rate_tx, mut rate_rx) =
        tokio::sync::mpsc::channel::<(u32, stream_access::quality::Reason)>(16);
    let (heard_tx, mut heard_rx) = tokio::sync::mpsc::channel::<Heard>(64);
    let full_reports = std::env::var("STREAM_RATE_CONTROL").as_deref() != Ok("legacy");
    let (cursor_mode_tx, mut cursor_mode_rx) = tokio::sync::mpsc::channel::<bool>(8);
    let frames_delivered_confirmed = Arc::new(std::sync::atomic::AtomicBool::new(false));

    let measured = Arc::new(crate::metrics::Host::default());
    measured.target_kbps.store(u64::from(target), Relaxed);
    let _recorder = if mode == "demo" {
        None
    } else {
        measured.start(c.clone())
    };
    let mut rfd_media_task = if rfd {
        let measured = measured.clone();
        let mut rfd_pipe = pipe_raw.take();
        let c_media = c.clone();
        let confirmed_media = frames_delivered_confirmed.clone();
        let default_codec = if encoder.starts_with("hevc_") {
            engine::fec::CODEC_HEVC
        } else if encoder.starts_with("av1_") {
            engine::fec::CODEC_AV1
        } else {
            engine::fec::CODEC_H264
        };
        let mut link = EncoderLink {
            pipe: command.take(),
            #[cfg(target_os = "macos")]
            mac: mac_ctrl.clone(),
        };
        let is_yuv444 = yuv444;
        let mut formats = format_rx.clone();
        let card = desktop
            .then(|| crate::hardware::address_for(c.remote_address()))
            .flatten();
        Some(tokio::spawn(async move {
            let mut pipe = rfd_pipe.take().context("pipe RFD1 ausente")?;
            let mut reader = RawFrameReader::new(default_codec, cursor_sync);
            let max_dg = c_media
                .max_datagram_size()
                .unwrap_or(engine::fec::HEADER_LEN + engine::fec::SHARD_PAYLOAD);
            // Start conservatively <= SHARD_PAYLOAD (1080) until frames are confirmed delivered so
            // 1280-MTU Tailscale/PPPoE/VPN links never PMTUD-blackhole on the very first IDR.
            let shard_payload = max_dg
                .saturating_sub(engine::fec::HEADER_LEN)
                .clamp(600, engine::fec::SHARD_PAYLOAD);
            let first_fec = base_fec(is_yuv444, c_media.rtt());
            let mut sender = engine::fec::FrameSender::with_shard_payload(first_fec, shard_payload);
            let mut governor = crate::flow::Governor::new(target, adaptive, first_fec);
            let mut status_tick = interval(Duration::from_secs(1));
            let mut card_left = if card.is_some() { HOST_CARD_TIMES } else { 0 };
            let mut status_seq = 0u32;
            let mut announce = |governor: &crate::flow::Governor| {
                measured
                    .target_kbps
                    .store(u64::from(governor.target()), Relaxed);
                let status = governor.status(full_reports).packet(status_seq);
                status_seq = status_seq.wrapping_add(1);
                let _ = c_media.send_datagram(bytes::Bytes::copy_from_slice(&status));
            };
            let mut cursor = if cursor_sync {
                CursorFeed::start(c_media.clone())
            } else {
                CursorFeed::default()
            };
            let mut last_idr = Option::<Instant>::None;
            let mut last_rfi = Option::<Instant>::None;
            let mut wait = KeyframeWait::default();
            let mut rfd_pacer = RfdPacer::new(Instant::now());
            loop {
                let next_item = reader.next_item(&mut pipe);
                tokio::pin!(next_item);
                // Commands are served while the same frame read stays in progress.
                let item_res = loop {
                    tokio::select! {
                        item_res = &mut next_item => break item_res,
                        Some(req_at) = idr_rx.recv() => {
                            measured.idr_seen.fetch_add(1, Relaxed);
                            // One is due as soon as the queue is gone.
                            if !governor.flow.draining() && last_idr.is_none_or(|t| req_at.saturating_duration_since(t) >= Duration::from_millis(150)) {
                                last_idr = Some(Instant::now());
                                measured.idr_sent.fetch_add(1, Relaxed);
                                link.keyframe().await;
                            }
                        }
                        Some((first, last)) = rfi_rx.recv() => {
                            measured.rfi_seen.fetch_add(1, Relaxed);
                            if last_rfi.is_none_or(|t| t.elapsed() >= Duration::from_millis(80)) {
                                last_rfi = Some(Instant::now());
                                measured.rfi_sent.fetch_add(1, Relaxed);
                                link.invalidate(first, last).await;
                            }
                        }
                        Some(heard) = heard_rx.recv() => {
                            if !heard.full {
                                governor.older_report(heard.report.lost, heard.rtt, heard.at);
                            } else if governor.report(heard.report, heard.rtt, buffered(&c_media), heard.at) {
                                announce(&governor);
                                if let Some(kbps) = governor.refit(base_fec(is_yuv444, c_media.rtt()), heard.at) {
                                    link.bitrate(kbps).await;
                                }
                                let kbps = governor.target();
                                let why = crate::adaptive::description(governor.status(true).target.reason);
                                eprintln!("adapt_kbps={kbps} motivo={why}");
                                // The Mac host window shows it.
                                #[cfg(target_os = "macos")]
                                if std::env::var("STREAM_PANEL").as_deref() == Ok("1") {
                                    println!("quality {kbps} {why}");
                                }
                            }
                        }
                        Ok(()) = formats.changed() => {
                            let format = *formats.borrow_and_update();
                            if let (Some(auto), Some(format)) = (auto_rate, format) {
                                let kbps = auto.target(format.yuv444, format.fps);
                                if governor.set_maximum(kbps) {
                                    eprintln!("encoder_kbps={kbps} motivo=captura real yuv444={} fps={}", u8::from(format.yuv444), format.fps);
                                    announce(&governor);
                                    if let Some(kbps) = governor.refit(base_fec(is_yuv444, c_media.rtt()), Instant::now()) {
                                        link.bitrate(kbps).await;
                                    }
                                }
                            }
                        }
                        Some((kbps, reason)) = rate_rx.recv() => {
                            governor.older_target(kbps, reason);
                            announce(&governor);
                        }
                        _ = status_tick.tick() => {
                            announce(&governor);
                            if let Some(card) = card.filter(|_| card_left > 0) {
                                card_left -= 1;
                                let _ = c_media.send_datagram(bytes::Bytes::copy_from_slice(&host_card(card)));
                            }
                            if media::capture_blocked() {
                                let _ = c_media.send_datagram(bytes::Bytes::from_static(&CAPTURE_BLOCKED));
                            }
                        }
                        Some(local_abs) = cursor_mode_rx.recv(), if cursor_sync => {
                            // Without the channel the pointer stays in the video.
                            if !local_abs || cursor.open() {
                                link.write(if local_abs { b"C0" } else { b"C1" }).await;
                            }
                        }
                        () = cursor.failed() => {
                            cursor.close();
                            link.write(b"C1").await;
                        }
                    }
                };
                let Some(item) = item_res? else {
                    break;
                };
                match item {
                    RawStreamItem::Cursor(mut msg) => {
                        if let Some(flags) = traits_flags(&mut msg) {
                            *flags |= TRAITS_NEWER_CLIPBOARD;
                        }
                        if cursor.send(msg) {
                            link.write(b"C1").await;
                        }
                    }
                    RawStreamItem::Video(codec_id, frame) => {
                        let base = base_fec(is_yuv444, c_media.rtt());
                        if let Some(kbps) = governor.refit(base, Instant::now()) {
                            link.bitrate(kbps).await;
                        }
                        if governor.fec() != sender.fec_percent() {
                            sender.set_fec_percent(governor.fec());
                        }
                        let keyframe = detect_keyframe(codec_id, &frame);
                        // Refresh shard size FIRST (capped at SHARD_PAYLOAD until first delivery is confirmed),
                        // then validate against sender.max_frame_bytes() so fec::encode_frame can never panic.
                        let live_dg = c_media
                            .max_datagram_size()
                            .unwrap_or(engine::fec::HEADER_LEN + engine::fec::SHARD_PAYLOAD);
                        let payload_cap =
                            if confirmed_media.load(std::sync::atomic::Ordering::Relaxed) {
                                engine::fec::MAX_SHARD_PAYLOAD
                            } else {
                                engine::fec::SHARD_PAYLOAD
                            };
                        let live_payload = live_dg
                            .saturating_sub(engine::fec::HEADER_LEN)
                            .clamp(600, payload_cap);
                        if live_payload != sender.shard_payload() {
                            sender.set_shard_payload(live_payload);
                        }
                        match governor.flow.room(buffered(&c_media), Instant::now()) {
                            crate::flow::Room::Send => {}
                            room => {
                                sender.skip_frame();
                                measured.dropped.fetch_add(1, Relaxed);
                                wait.lost(Instant::now());
                                if room == crate::flow::Room::Restart {
                                    last_idr = Some(Instant::now());
                                    link.keyframe().await;
                                }
                                continue;
                            }
                        }
                        if frame.len() > sender.max_frame_bytes() {
                            sender.skip_frame();
                            measured.dropped.fetch_add(1, Relaxed);
                            let now = Instant::now();
                            if wait.oversized(now) {
                                let msg = format!(
                                    "frame-too-large bytes={} limit={} keyframe={keyframe}",
                                    frame.len(),
                                    sender.max_frame_bytes()
                                );
                                eprintln!("{msg}");
                                crate::session_log::warn("host", &msg);
                                if keyframe {
                                    governor.ease(now);
                                    if let Some(kbps) = governor.refit(base, now) {
                                        link.bitrate(kbps).await;
                                    }
                                }
                                link.keyframe().await;
                            }
                            continue;
                        }
                        if wait.holds(keyframe) {
                            sender.skip_frame();
                            measured.dropped.fetch_add(1, Relaxed);
                            if wait.retry(Instant::now()) {
                                link.keyframe().await;
                            }
                            continue;
                        }
                        let pkts = sender.encode_frame(codec_id, keyframe, &frame);
                        let frame_rtt_ms = c_media.rtt().as_millis() as u64;
                        let now = Instant::now();
                        rfd_pacer.frame(
                            now,
                            governor.rhythm(now),
                            keyframe,
                            frame_rtt_ms,
                            pkts.iter().map(Vec::len).sum(),
                        );
                        let mut request_recovery_idr = false;
                        let send_started = Instant::now();
                        let (mut wire_bytes, mut counted) = (0, 0);
                        for (idx, pkt) in pkts.into_iter().enumerate() {
                            if let Some(pause) = rfd_pacer.delay_for(Instant::now(), pkt.len()) {
                                tokio::time::sleep(pause).await;
                            } else if idx > 0 && idx % 32 == 0 {
                                tokio::task::yield_now().await;
                            }
                            if idx > 0 && idx % 32 == 0 {
                                measured.buffer(c_media.datagram_send_buffer_space());
                                governor.flow.sent(wire_bytes - counted, Instant::now());
                                counted = wire_bytes;
                            }
                            wire_bytes += pkt.len();
                            let bytes = bytes::Bytes::from(pkt);
                            match c_media.send_datagram(bytes.clone()) {
                                Ok(()) => {}
                                Err(quinn::SendDatagramError::TooLarge) => {
                                    let cur_live = c_media
                                        .max_datagram_size()
                                        .unwrap_or(engine::fec::HEADER_LEN + 960)
                                        .saturating_sub(engine::fec::HEADER_LEN);
                                    let shrunk = cur_live
                                        .min(sender.shard_payload().saturating_sub(120))
                                        .clamp(600, payload_cap);
                                    sender.set_shard_payload(shrunk);
                                    request_recovery_idr = true;
                                    break;
                                }
                                Err(quinn::SendDatagramError::ConnectionLost(e)) => {
                                    return Err(e.into());
                                }
                                Err(_) => {
                                    let wait_ms = if keyframe { 500 } else { 120 };
                                    match timeout(
                                        Duration::from_millis(wait_ms),
                                        c_media.send_datagram_wait(bytes),
                                    )
                                    .await
                                    {
                                        Ok(Ok(())) => {}
                                        Ok(Err(quinn::SendDatagramError::TooLarge)) => {
                                            let shrunk = sender
                                                .shard_payload()
                                                .saturating_sub(120)
                                                .clamp(600, payload_cap);
                                            sender.set_shard_payload(shrunk);
                                            request_recovery_idr = true;
                                            break;
                                        }
                                        Ok(Err(e)) => return Err(e.into()),
                                        Err(_) => {
                                            measured.timeouts.fetch_add(1, Relaxed);
                                            eprintln!(
                                                "rfd_send_timeout keyframe={keyframe}, descartando quadro e pedindo IDR"
                                            );
                                            crate::session_log::warn(
                                                "host",
                                                &format!("rfd_send_timeout keyframe={keyframe}"),
                                            );
                                            request_recovery_idr = true;
                                            break;
                                        }
                                    }
                                }
                            }
                        }
                        governor.flow.sent(wire_bytes - counted, Instant::now());
                        measured.buffer(c_media.datagram_send_buffer_space());
                        measured.fec.store(u64::from(sender.fec_percent()), Relaxed);
                        measured.frame(keyframe, frame.len(), wire_bytes, send_started.elapsed());
                        if request_recovery_idr {
                            measured.dropped.fetch_add(1, Relaxed);
                            wait.lost(Instant::now());
                            link.keyframe().await;
                        }
                    }
                }
            }
            Ok::<u32, anyhow::Error>(sender.frame_count())
        }))
    } else {
        None
    };
    let mut last_cursor_mode: Option<bool> = None;
    let mut last_cursor_mode_seq: Option<u32> = None;
    let mut formats = format_rx;
    let mut direct_maximum = target;
    let priority = async {
        loop {
            tokio::select! {
                Ok(()) = formats.changed(), if direct => {
                    let format = *formats.borrow_and_update();
                    if let (Some(auto), Some(format)) = (auto_rate, format) {
                        let kbps = auto.target(format.yuv444, format.fps);
                        if kbps != direct_maximum && let Some(ch) = command.as_mut() {
                            direct_maximum = kbps;
                            rate = crate::adaptive::Rate::new(kbps)?;
                            measured.target_kbps.store(u64::from(kbps), Relaxed);
                            eprintln!("encoder_kbps={kbps} motivo=captura real yuv444={} fps={}", u8::from(format.yuv444), format.fps);
                            ch.write_all(format!("B{kbps:06}\n").as_bytes()).await?;
                        }
                    }
                }
                size=async{ordered.as_mut().unwrap().read(&mut packet[input_used..]).await},if ordered.is_some()=>{
                    input_used+=size?.context("entrada encerrada")?;
                    if input_used==packet.len(){
                        if fixture { input_used=0; continue; }
                        if cursor_sync && packet[4] == 10 {
                            let seq = u32::from_be_bytes([packet[0], packet[1], packet[2], packet[3]]);
                            let newer = last_cursor_mode_seq.is_none_or(|prev| (seq.wrapping_sub(prev) as i32) > 0);
                            if newer {
                                last_cursor_mode_seq = Some(seq);
                                let local_abs = packet[16] == 1;
                                if last_cursor_mode != Some(local_abs) {
                                    last_cursor_mode = Some(local_abs);
                                    let _ = cursor_mode_tx.try_send(local_abs);
                                }
                            }
                        }
                        #[cfg(any(windows, target_os="linux"))] game.ordered(&packet);
                        #[cfg(target_os="macos")]
                        if let Some(input)=mac_input.as_mut(){input.deliver(&packet).await?;}
                        input_used=0;
                    }
                }
                _=watchdog.tick()=>{
                    #[cfg(windows)] display.check()?;
                    #[cfg(any(windows, target_os="linux"))] game.expire();
                    #[cfg(any(windows, target_os="linux"))] pads.tick(&c,None)?;
                }
                Some(requested)=async {
                    let rx = refresh.as_mut()?;
                    rx.changed().await.ok()?;
                    Some(*rx.borrow_and_update())
                },if refresh.is_some()=>{
                    if let Some(ch)=command.as_mut(){
                        request_idr(ch, &mut idr, requested).await?;
                    }
                }
                data=c.read_datagram()=>{
                    let d=data?;
                    if rfd && engine::fec::decode_idr_request(&d).is_some() {
                        let _ = idr_tx.try_send(Instant::now());
                        continue;
                    }
                    if rfd && let Some((first, last)) = engine::fec::decode_rfi_request(&d) {
                        let _ = rfi_tx.try_send((first, last));
                        continue;
                    }
                    if d.len()==4{let _=requests.try_send(d);continue}
                    let full = crate::flow::Report::parse(&d);
                    if full.is_some() || d.len()==17 && d[4]==12 {
                        let report = full.unwrap_or_else(|| crate::flow::Report::older(&d));
                        if report.useful > 0 {
                            frames_delivered_confirmed.store(true, std::sync::atomic::Ordering::Relaxed);
                        }
                        if rfd {
                            let _ = heard_tx.try_send(Heard {
                                report,
                                full: full.is_some(),
                                rtt: c.rtt(),
                                at: Instant::now(),
                            });
                        }
                        if full.is_none()
                            && let Some((kbps,why))=rate.observe(&d,c.rtt(),Instant::now()) && adaptive {
                            if rfd {
                                let _ = rate_tx.try_send((kbps, why));
                            } else if let Some(ch)=command.as_mut(){
                                ch.write_all(format!("B{kbps:06}\n").as_bytes()).await?;
                            }
                            let why = crate::adaptive::description(why);
                            eprintln!("adapt_kbps={kbps} motivo={why}");
                        }
                        continue
                    }
                    if fixture {continue}
                    if desktop && d.len() == 24 && (d[4] == 10 || (d[4] == 16 && d[5] == 3)) {
                        if let Ok(pkt) = <&[u8; 24]>::try_from(&d[..]) {
                            if cursor_sync && pkt[4] == 10 {
                                let seq = u32::from_be_bytes([pkt[0], pkt[1], pkt[2], pkt[3]]);
                                let newer = last_cursor_mode_seq.is_none_or(|prev| (seq.wrapping_sub(prev) as i32) > 0);
                                if newer {
                                    last_cursor_mode_seq = Some(seq);
                                    let local_abs = pkt[16] == 1;
                                    if last_cursor_mode != Some(local_abs) {
                                        last_cursor_mode = Some(local_abs);
                                        let _ = cursor_mode_tx.try_send(local_abs);
                                    }
                                }
                            }
                            #[cfg(any(windows, target_os="linux"))] game.datagram(pkt);
                            #[cfg(target_os="macos")]
                            if let Some(input)=mac_input.as_mut(){input.deliver(pkt).await?;}
                        }
                        continue;
                    }
                    audio.receive_bytes(d.clone());
                    #[cfg(target_os="macos")]
                    if !desktop && let Some(input)=mac_input.as_mut(){input.deliver(&d).await?;}
                    #[cfg(windows)] if !desktop && (d.get(4)!=Some(&15)||touch){game.receive(if d.len()==24 && d[4]==10 && !ink{&d[..18]}else{&d});}
                    #[cfg(target_os="linux")] if !desktop { game.receive(&d); }
                    #[cfg(any(windows, target_os="linux"))] pads.receive(&d)?;
                }
            }
        }
        #[allow(unreachable_code)]
        Ok::<(), anyhow::Error>(())
    };
    let mut policy_tick = interval(Duration::from_secs(1));
    let mut feedback_state = crate::policy::Feedback::default();
    let mut losses = c.stats().path.lost_packets;
    let media = async {
        if let Some(handle) = rfd_media_task.take() {
            let count = handle.await??;
            tx.count = count;
            return Ok::<(), anyhow::Error>(());
        }
        // The native Linux capture announces itself; the players start at the codec byte.
        if linux_capture && raw {
            let mut magic = [0u8; 4];
            pipe.as_mut().unwrap().read_exact(&mut magic).await?;
            ensure!(&magic == b"R1FR", "captura sem cabeçalho R1FR");
        }
        loop {
            tokio::select! {
                _ = policy_tick.tick() => {
                    if report_quality {
                        let status = (*quality_rx.borrow()).packet(report_seq);
                        // Never evict queued audio or hold up the media path for status.
                        if c.datagram_send_buffer_space() >= status.len() {
                            let _ = c.send_datagram(bytes::Bytes::copy_from_slice(&status));
                        }
                        report_seq = report_seq.wrapping_add(1);
                    }
                    if policy=="auto" && feedback.elapsed()>=Duration::from_secs(1){
                        let lost=c.stats().path.lost_packets;
                        let requests=feedback_state.requests;
                        if feedback_state.observe(lost.saturating_sub(losses)>5){
                            fec=feedback_state.level;
                            eprintln!("Paridades {fec}, pedidos {requests}, perdas QUIC {}",lost.saturating_sub(losses));
                        }
                        losses=lost;feedback=Instant::now();
                    }
                }
                Some(d) = nacks.recv() => {
                    pacer.sample(&c);
                    if let Some(p)=cache.repair(&d,Instant::now(),c.rtt()) && pacer.admit(p.len(),Instant::now()) {
                        feedback_state.requests+=1;c.send_datagram(p)?;
                    }
                }
                n = pipe.as_mut().unwrap().read(&mut buf[filled..]) => {
                    let n = n?;
                    filled += n;
                    if filled == buf.len() || (push || n == 0) && filled > 0 {
                        ensure!(tx.count<u32::MAX-10,"limite da geração de vídeo");
                        if let Some(s)=stream.as_mut(){
                            pacer.wait(filled,&c).await;
                            timeout(Duration::from_secs(2),s.write_all(&buf[..filled])).await.context("prazo de envio do vídeo")??;
                            sent_bytes+=filled as u64;
                            tx.count=u32::try_from(sent_bytes.div_ceil(SIZE as u64))?;
                            filled=0;
                            if n==0 {break}
                            continue;
                        }
                        let id = tx.count;
                        for p in tx.encode_level(&buf[..filled], fec) {
                            let data=p[4]==0;
                            let bytes:bytes::Bytes=if rtp_enabled{rtp.wrap(&p,epoch.elapsed().as_micros() as u64).into()}else{p.into()};
                            pacer.wait(bytes.len(),&c).await;
                            if data {cache.insert(id,bytes.clone(),Instant::now());}
                            else {cache.reveal_tail(Instant::now());}
                            if !(induce && id % 53 == 3 && data) {
                                timeout(Duration::from_millis(500), c.send_datagram_wait(bytes)).await??;
                            }
                        }
                        filled = 0;
                    }
                    if n == 0 { break; }
                }
            }
        }
        Ok::<(), anyhow::Error>(())
    };
    let side_channel = async {
        let res = {
            #[cfg(debug_assertions)]
            if let Some(DemoChannel::Catalog(catalog)) = demo {
                catalog.channel(&c, extras).await
            } else {
                crate::extras::channel(&c, None, extras, commands).await
            }
            #[cfg(not(debug_assertions))]
            {
                crate::extras::channel(&c, None, extras, commands).await
            }
        };
        if let Err(e) = res {
            eprintln!("extras_channel_stopped: {e:#}");
        }
        std::future::pending::<Result<()>>().await
    };
    // Keep EXT1 alive through the video FIN and its acknowledgement, without
    // allowing optional clipboard/webcam errors to tear down video/audio/input.
    tokio::pin!(side_channel);
    let result = tokio::select! {
        r=media=>r, r=priority=>r,
        r=&mut side_channel=>r,
    };
    drop(refresh);
    #[cfg(target_os = "macos")]
    if let Some(input) = mac_input {
        input.release().await?;
    }
    if result.is_err()
        && (tx.count > 0 || rfd)
        && matches!(c.close_reason(),Some(quinn::ConnectionError::ApplicationClosed(ref close))
            if close.error_code == 0u32.into() && close.reason.as_ref() == crate::leave::VIEWER)
    {
        // A user-initiated viewer departure ends capture immediately. There
        // is no receiver left for the normal end-of-stream acknowledgement.
        child.kill().await?;
        return Ok(tx.count);
    }
    result?;
    #[cfg(any(windows, target_os = "linux"))]
    drop(game);
    #[cfg(any(windows, target_os = "linux"))]
    drop(pads);
    let capture_status = child.wait().await?;
    if !capture_status.success() || tx.count == 0 {
        let reason = media::last_capture_error().unwrap_or_else(|| {
            format!(
                "falha de captura ou codificação ({capture_status}, frames={})",
                tx.count
            )
        });
        if tx.count == 0 {
            println!("capture-failed");
            println!("host-error host-capture-failed {reason}");
            crate::session_log::error("host", &format!("capture-failed: {reason}"));
            c.close(2u32.into(), b"ENC0");
        }
        anyhow::bail!("falha de captura ou codificação: {reason}");
    }
    if let Some(mut s) = stream {
        s.finish()?;
        timeout(AUTH, s.stopped())
            .await
            .context("prazo de confirmação do fluxo de vídeo")??;
    }
    cache.reveal_tail(Instant::now());
    ctrl.write_all(&tx.count.to_be_bytes()).await?;
    ctrl.finish()?;
    let mut ack = [0];
    timeout(AUTH, async {
        loop {
            tokio::select! {
                res = auth.read_exact(&mut ack) => { res?; break; }
                d = c.read_datagram() => {
                    let d = d?;
                    pacer.sample(&c);
                    if let Some(p)=cache.repair(&d,Instant::now(),c.rtt()) && pacer.admit(p.len(),Instant::now()) {
                    c.send_datagram(p)?;
                    }
                }
            }
        }
        Ok::<_,anyhow::Error>(())
    }).await.context("prazo de confirmação final do player")??;
    if budget != 0 {
        let kbps =
            crate::policy::Pacer::wire(&c) * 8 / budget_epoch.elapsed().as_millis().max(1) as u64;
        eprintln!("wire_kbps={kbps} budget_kbps={budget}");
    }
    ensure!(ack == [1]);
    Ok(tx.count)
}
fn interrupted(e: &anyhow::Error) -> bool {
    e.chain().any(|cause| {
        matches!(
            cause.downcast_ref::<quinn::ConnectionError>(),
            Some(
                quinn::ConnectionError::TimedOut
                    | quinn::ConnectionError::Reset
                    | quinn::ConnectionError::ConnectionClosed(_)
            )
        ) || matches!(
            cause.downcast_ref::<quinn::ConnectionError>(),
            Some(quinn::ConnectionError::ApplicationClosed(close))
                if close.error_code == INPUT_STALLED.into()
        ) || cause.is::<tokio::time::error::Elapsed>()
            || cause.is::<InputStalled>()
    })
}
pub async fn resume(addr: SocketAddr, key: &str, verify: bool) -> Result<Stats> {
    resume_with_status(addr, key, verify, |_| {}).await
}
pub async fn resume_with_status(
    addr: SocketAddr,
    key: &str,
    verify: bool,
    status: impl Fn(&str),
) -> Result<Stats> {
    for generation in 0..4 {
        eprintln!("client_generation={generation}");
        match client_with_status(addr, key, verify, false, &status).await {
            Err(e) if resume_enabled() && generation < 3 && interrupted(&e) => {
                tokio::time::sleep(Duration::from_millis(350)).await
            }
            r => return r,
        }
    }
    anyhow::bail!("limite de retomadas")
}
pub async fn paired_host(addr: SocketAddr, mode: &str, id: &str) -> Result<()> {
    let vault = crate::pair::Vault::local()?;
    let identity = vault.host(id)?;
    let grants = identity.grants;
    let (ep, _, key) = server_with(addr, identity)?;
    let _open = crate::leave::track(&ep, crate::leave::HOST);
    println!("Paired {} / {}", ep.local_addr()?, mode);
    let run = async {
        for generation in 0..4 {
            let window = Duration::from_secs(if generation == 0 { 120 } else { 25 });
            let connection = timeout(window, ep.accept())
                .await?
                .context("host encerrado")?
                .await?;
            eprintln!("host_generation={generation}");
            match send_allowed(connection, key, mode, grants).await {
                Ok(_) => return Ok(()),
                Err(e) if resume_enabled() && generation < 3 && interrupted(&e) => continue,
                Err(e) => return Err(e),
            }
        }
        anyhow::bail!("limite de retomadas")
    };
    tokio::pin!(run);
    let mut check = interval(Duration::from_secs(1));
    loop {
        tokio::select! {
            result=&mut run=>return result,
            _=check.tick()=>{let record=vault.host(id)?;
                ensure!(bool::from(record.key.ct_eq(&key)) && record.grants==grants,"pareamento revogado");
            }
        }
    }
}
#[cfg(debug_assertions)]
async fn demo_catalog(addr: SocketAddr) -> Result<()> {
    ensure!(addr.ip().is_loopback(), "demo-catalog exige loopback");
    let sessions = std::env::var("STREAM_DEMO_SESSIONS").map_or(Ok(1), |v| v.parse::<u8>())?;
    ensure!((1..=3).contains(&sessions), "use de uma a três sessões");
    let view = crate::pair::Grants::View;
    let (ep, invite, key) = server_with(addr, crate::pair::Identity::generate(view)?)?;
    println!(
        "Host {} / demo-catalog. Convite local para {sessions} sessão(ões):\n{invite}",
        ep.local_addr()?
    );
    let mut catalog = crate::extras::DemoCatalog::default();
    for _ in 0..sessions {
        let incoming = timeout(Duration::from_secs(120), ep.accept())
            .await?
            .context("host encerrado")?;
        ensure!(incoming.remote_address().ip().is_loopback());
        let c = timeout(AUTH, incoming).await??;
        let (ctrl, mut auth) = timeout(AUTH, c.accept_bi()).await??;
        let mut hello = [0; 36];
        timeout(AUTH, auth.read_exact(&mut hello)).await??;
        let count = send_session_with_hello(
            c,
            ctrl,
            auth,
            hello,
            &[(key, view, 0)],
            "demo",
            None,
            Some(DemoChannel::Catalog(&mut catalog)),
        )
        .await?;
        println!("{count} blocos enviados");
    }
    Ok(())
}

#[cfg(debug_assertions)]
async fn demo_text(addr: SocketAddr) -> Result<()> {
    ensure!(addr.ip().is_loopback(), "demo-text exige loopback");
    let view = crate::pair::Grants::View;
    let (ep, invite, key) = server_with(addr, crate::pair::Identity::generate(view)?)?;
    println!(
        "Host {} / demo-text. Convite local de uso único:\n{invite}",
        ep.local_addr()?
    );
    let incoming = timeout(Duration::from_secs(120), ep.accept())
        .await?
        .context("host encerrado")?;
    ensure!(incoming.remote_address().ip().is_loopback());
    let c = timeout(AUTH, incoming).await??;
    let (ctrl, mut auth) = timeout(AUTH, c.accept_bi()).await??;
    let mut hello = [0; 36];
    timeout(AUTH, auth.read_exact(&mut hello)).await??;
    let count = send_session_with_hello(
        c,
        ctrl,
        auth,
        hello,
        &[(key, view, 0)],
        "demo",
        None,
        Some(DemoChannel::Text),
    )
    .await?;
    println!("{count} blocos enviados");
    Ok(())
}

pub async fn host(addr: SocketAddr, mode: &str) -> Result<()> {
    #[cfg(debug_assertions)]
    if mode == "demo-text" {
        return demo_text(addr).await;
    }
    #[cfg(debug_assertions)]
    if mode == "demo-catalog" {
        return demo_catalog(addr).await;
    }
    #[cfg(target_os = "linux")]
    let mode = if mode == "portal" && crate::linux_host::capture_binary().is_some() {
        crate::linux_host::prefer_portal(true);
        "desktop"
    } else {
        mode
    };
    // Reject unknown sources before binding a socket or issuing an invitation.
    ensure!(
        matches!(mode, "demo" | "desktop" | "window")
            || (cfg!(target_os = "linux") && mode == "portal"),
        "fonte indisponível"
    );
    let (ep, invite, key) = server(addr)?;
    let _open = crate::leave::track(&ep, crate::leave::HOST);
    println!(
        "Host {} / {}. Convite privado válido por 120 s, uso único:\n{}",
        ep.local_addr()?,
        mode,
        invite
    );
    let c = timeout(Duration::from_secs(120), ep.accept())
        .await?
        .context("host encerrado")?
        .await?;
    let count = if (cfg!(target_os = "linux") && mode == "portal")
        || std::env::var("STREAM_UI_VIEW").as_deref() == Ok("1")
    {
        println!("connecting");
        send_allowed(c, key, mode, crate::pair::Grants::View).await?
    } else {
        send(c, key, mode).await?
    };
    println!("{count} blocos enviados");
    Ok(())
}
pub async fn client(addr: SocketAddr, invite: &str, headless: bool) -> Result<Stats> {
    client_with_status(addr, invite, headless, false, |_| {}).await
}
pub(crate) async fn client_with_status(
    addr: SocketAddr,
    invite: &str,
    headless: bool,
    nearby: bool,
    status: impl Fn(&str),
) -> Result<Stats> {
    client_session(addr, invite, headless, nearby, &status, &mut None).await
}
// Denial is a normal response on the existing control stream. Keep reading
// video on that same session, without opening any local recording device.
async fn negotiate_mic(ctrl: &mut quinn::RecvStream, requested: bool) -> Result<bool> {
    if !requested {
        return Ok(false);
    }
    let mut reply = [0];
    timeout(AUTH, ctrl.read_exact(&mut reply)).await??;
    Ok(reply == [1])
}

#[tokio::test]
async fn mic_denial_preserves_video_channel() -> Result<()> {
    let (ep, invite, _) = server("127.0.0.1:0".parse()?)?;
    let addr = ep.local_addr()?;
    let host = async {
        let c = ep.accept().await.unwrap().await?;
        let mut tx = c.open_uni().await?;
        tx.write_all(b"\x00video").await?;
        tx.finish()?;
        c.closed().await;
        Ok::<_, anyhow::Error>(())
    };
    let peer = async {
        let mut roots = rustls::RootCertStore::empty();
        roots.add(CertificateDer::from(
            B64.decode(invite.split_once('.').unwrap().0)?,
        ))?;
        let mut local = Endpoint::client("127.0.0.1:0".parse()?)?;
        local.set_default_client_config(quinn::ClientConfig::with_root_certificates(Arc::new(
            roots,
        ))?);
        let c = local.connect(addr, "stream.local")?.await?;
        let mut rx = c.accept_uni().await?;
        assert!(!negotiate_mic(&mut rx, true).await?);
        assert_eq!(rx.read_to_end(5).await?, b"video");
        c.close(0u32.into(), b"done");
        Ok::<_, anyhow::Error>(())
    };
    timeout(AUTH, async { tokio::try_join!(host, peer) }).await??;
    Ok(())
}

/// One connection. `slot` holds the window: an open one is taken over instead of starting another,
/// and it is left there when the session fails so the next connection can do the same.
async fn client_session(
    addr: SocketAddr,
    invite: &str,
    headless: bool,
    nearby: bool,
    status: &impl Fn(&str),
    slot: &mut Option<Player>,
) -> Result<Stats> {
    let resuming = slot.is_some();
    status("code");
    ensure!(invite.len() <= 4096);
    use crate::health::{Session, Stage};
    let mut health = Session::start("client", Stage::Authenticate);
    let password = invite.trim().strip_prefix("pw:");
    let (cert, mut key) = if password.is_some() {
        (crate::nearby::lookup(addr).await?.1, Vec::new())
    } else {
        let (cert, key) = invite.trim().split_once('.').context("convite inválido")?;
        let key = B64.decode(key)?;
        ensure!(key.len() == 32);
        (B64.decode(cert)?, key)
    };
    let mut roots = rustls::RootCertStore::empty();
    roots.add(CertificateDer::from(cert))?;
    let mut ep = Endpoint::new(
        quinn::EndpointConfig::default(),
        None,
        bind_udp_socket(
            if addr.is_ipv4() {
                "0.0.0.0:0"
            } else {
                "[::]:0"
            }
            .parse()?,
            false,
        )?,
        quinn::default_runtime().context("runtime indisponível")?,
    )?;
    let mut client_cfg = ClientConfig::with_root_certificates(Arc::new(roots))?;
    let mut client_transport = quinn::TransportConfig::default();
    configure_transport(&mut client_transport, true);
    client_cfg.transport_config(Arc::new(client_transport));
    ep.set_default_client_config(client_cfg);
    let _open = crate::leave::track(&ep, crate::leave::VIEWER);
    status("connecting");
    crate::session_log::info("client", &format!("connecting addr={addr} nearby={nearby}"));
    let patience = if resuming { RESUME_CONNECT } else { AUTH };
    let connect_result = match timeout(patience, ep.connect(addr, "stream.local")?).await {
        Ok(res) => res,
        Err(_) => {
            if nearby {
                let msg = "Tempo esgotado ao estabelecer a sessão UDP com o Host.";
                status(&format!("error connect-timeout {msg}"));
                crate::session_log::error("client", &format!("connect-timeout addr={addr}"));
                return Err(HostAway(format!("connect-timeout: {msg}")).into());
            }
            let msg = "Tempo esgotado ao conectar ao Host (UDP 4343).";
            status(&format!("error connect-timeout {msg}"));
            crate::session_log::error("client", &format!("connect-timeout addr={addr}"));
            return Err(HostAway(format!("connect-timeout: {msg}")).into());
        }
    };
    if let Err(quinn::ConnectionError::TransportError(error)) = &connect_result {
        use rustls::AlertDescription::{
            BadCertificate, CertificateExpired, DecryptError, UnknownCA,
        };
        if [BadCertificate, UnknownCA, DecryptError, CertificateExpired]
            .into_iter()
            .any(|alert| error.code == quinn::TransportErrorCode::crypto(alert.into()))
        {
            status("certificate");
            let msg = "Certificado do Host não confere com o pareamento salvo.";
            status(&format!("error certificate-mismatch {msg}"));
            crate::session_log::error("client", "certificate-mismatch");
            return Err(HostAway(format!("certificate-mismatch: {msg}")).into());
        }
    }
    let c = match connect_result {
        Ok(c) => c,
        Err(quinn::ConnectionError::VersionMismatch) => {
            let msg = "Cliente e Host não têm uma versão do protocolo QUIC em comum.";
            status(&format!("error protocol-version-mismatch {msg}"));
            return Err(HostAway(format!("protocol-version-mismatch: {msg}")).into());
        }
        Err(quinn::ConnectionError::TimedOut) if nearby => {
            let msg = "Tempo esgotado ao estabelecer a sessão UDP com o Host.";
            status(&format!("error connect-timeout {msg}"));
            crate::session_log::error("client", &format!("connect-timeout addr={addr}"));
            return Err(HostAway(format!("connect-timeout: {msg}")).into());
        }
        Err(err) => {
            let msg = format!("Falha ao conectar ao Host: {err}");
            status(&format!("error connect-failed {msg}"));
            crate::session_log::error("client", &msg);
            return Err(err.into());
        }
    };
    status("auth");
    if let Some(pass) = password {
        key = stream_access::guest(&c, pass, false).await?.to_vec();
    }
    let (mut auth, mut ctrl) = c.open_bi().await?;
    let want_mic =
        password.is_none() && !headless && std::env::var("STREAM_MIC").as_deref() == Ok("1");
    let client_profile = if nearby && !headless && password.is_none() {
        let (options, missing) = host_options(addr).await;
        if !missing.is_empty() && !resuming {
            status(&format!(
                "warning host-option O outro computador não consegue {}. Atualize o Stream nele.",
                missing.join(" nem ")
            ));
        }
        client_stream_profile_from_env(options)?
    } else {
        None
    };
    let magic = if let Some(cap) = media::capabilities() {
        let prefix = if client_profile.is_some() {
            *b"CP2"
        } else {
            *b"CP1"
        };
        [
            prefix[0],
            prefix[1],
            prefix[2],
            cap | (u8::from(want_mic) << 3),
        ]
    } else if client_profile.is_some() {
        [b'C', b'P', b'2', u8::from(want_mic) << 3]
    } else if want_mic {
        *b"MIC1"
    } else {
        *b"STR2"
    };
    auth.write_all(&magic).await?;
    auth.write_all(&key).await?;
    if let Some(p) = client_profile {
        auth.write_all(&p.encode()).await?;
    }
    let mut ok = [0; 4];
    timeout(AUTH, ctrl.read_exact(&mut ok)).await??;
    let check_ctrl_error = |tag: &[u8; 4]| -> Result<()> {
        let (code, msg) = match tag {
            b"CAP0" => (
                "host-missing-screen-recording",
                "O Mac Host ainda não tem permissão de Gravação de Tela. No Mac Host, abra Ajustes do Sistema → Privacidade e Segurança → Gravação de Tela, ative o Stream e reabra o app.",
            ),
            b"ACC0" => (
                "host-missing-accessibility",
                "O Mac Host está sem permissão de Acessibilidade para controle remoto.",
            ),
            b"ENC0" => (
                "host-capture-failed",
                "O Host falhou ao iniciar a captura/codificação de vídeo. Verifique os logs no Host.",
            ),
            b"BSY0" => (
                "host-busy",
                "O Host já está em uma sessão ativa com outro dispositivo.",
            ),
            b"DSP0" => (
                "host-display-unavailable",
                "O monitor selecionado (ou Monitor Virtual) não está disponível no Host.",
            ),
            b"LIM0" => (
                "host-peer-limit",
                "O Host atingiu o limite máximo de 16 dispositivos pareados.",
            ),
            _ => return Ok(()),
        };
        status(code);
        status(&format!("error {code} {msg}"));
        crate::session_log::error("client", &format!("{code}: {msg}"));
        // The rest needs someone to change something on the host first.
        if matches!(tag, b"BSY0" | b"ENC0" | b"DSP0") {
            return Err(HostAway(format!("{code}: {msg}")).into());
        }
        anyhow::bail!("{code}: {msg}");
    };
    if &ok == b"REV0" {
        status("revoked");
        crate::session_log::warn("client", "pareamento revogado pelo host (REV0)");
        return Err(AuthRevoked.into());
    }
    check_ctrl_error(&ok)?;
    if &ok == b"VNW1" {
        let msg = "O Mac Host está sem permissão de Acessibilidade — tela conectada em modo somente visualização. Autorize Acessibilidade no Mac Host para controlar mouse e teclado.";
        status(&format!("warning host-missing-accessibility {msg}"));
        crate::session_log::warn("client", "host-missing-accessibility (VNW1 downgrade)");
        timeout(AUTH, ctrl.read_exact(&mut ok)).await??;
        check_ctrl_error(&ok)?;
    }
    let desktop = &ok == b"DTP1";
    if desktop {
        ensure!(
            nearby && !headless,
            "controle completo requer acesso pareado pelo launcher"
        );
        timeout(AUTH, ctrl.read_exact(&mut ok)).await??;
        check_ctrl_error(&ok)?;
        status("desktop");
    }
    let shared = &ok == b"OBS1";
    ensure!(!desktop || !shared);
    if shared && nearby && !headless && crate::extras::flags() & crate::extras::SCREEN != 0 {
        status("negotiating");
        anyhow::bail!("sala compartilhada não confirma a tela selecionada");
    }
    if nearby && !desktop && !shared {
        status("mouse-only");
    }
    let rfd = &ok == b"RFD1";
    let reliable = matches!(&ok, b"OBS1" | b"RTS1" | b"RMK1" | b"RAU1" | b"RAW1");
    let mut rtp = engine::rtp::Receiver::default();
    let rtp_enabled = &ok == b"RTP1";
    ensure!(rfd || rtp_enabled || reliable || ok == VERSION || &ok == b"MKV1");
    status("authenticated");
    let microphone = negotiate_mic(&mut ctrl, want_mic).await?;
    if want_mic && !microphone {
        crate::session_log::info("client", "mic-denied: continuing without microphone");
    }
    health.stage(Stage::Audio);
    let (sound_tx, mut sound_rx) = tokio::sync::mpsc::unbounded_channel();
    let audio = {
        let route = crate::audio::Route::Direct(c.clone());
        let notice: crate::audio::Notice = Arc::new(move |service| {
            let _ = sound_tx.send(service);
        });
        tokio::task::spawn_blocking(move || {
            crate::audio::Audio::start(route, false, !headless, microphone, false, notice)
        })
        .await
        .context("falha ao inicializar áudio")?
    };
    let mute = audio.mute_switch();
    if let Some(mute) = &mute
        && slot.as_ref().is_some_and(Player::muted)
    {
        mute.set(true);
    }
    let report_sound = |service| {
        if service == crate::audio::Service::MicrophoneBack {
            crate::session_log::info("client", "microphone back");
        } else {
            crate::session_log::warn("client", &format!("sound stopped: {service:?}"));
        }
        status(crate::audio::client_event(service));
    };
    while let Ok(service) = sound_rx.try_recv() {
        report_sound(service);
    }
    health.stage(Stage::Player);
    let transport_label = std::str::from_utf8(&ok).unwrap_or("?").to_owned();
    crate::session_log::info(
        "client",
        &format!(
            "authenticated transport={transport_label} desktop={desktop} rfd={rfd} reliable={reliable}"
        ),
    );
    let purpose = Purpose {
        rfd,
        desktop,
        microphone: audio.microphone(),
    };
    if !slot.as_ref().is_some_and(|open| open.fits(purpose)) {
        drop(slot.take());
        *slot = Some(
            open_player(
                addr,
                headless,
                &ok,
                purpose,
                client_profile.is_some_and(|p| p.cursor_sync()),
            )
            .await?,
        );
    }
    let player = slot.as_mut().context("player ausente")?;
    player.playing = None;
    let mut exit = player.exit();
    let notices = player.notices();
    #[cfg_attr(
        not(any(windows, target_os = "macos", target_os = "linux")),
        allow(unused_variables)
    )]
    let (newer_clipboard, told) = tokio::sync::watch::channel(false);
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    let _cursor_task = player.cursor.clone().map(|cursor| {
        let c = c.clone();
        AbortOnDrop(tokio::spawn(async move {
            // An empty message tells the window to forget what the last session said. This one may
            // not open the channel.
            if cursor.send(vec![0; 4]).await.is_err() {
                return;
            }
            let Ok(mut stream) = c.accept_uni().await else {
                return;
            };
            let mut magic = [0u8; 4];
            if stream.read_exact(&mut magic).await.is_err() || &magic != b"CUR1" {
                return;
            }
            let mut size = [0u8; 4];
            while stream.read_exact(&mut size).await.is_ok() {
                let len = u32::from_le_bytes(size) as usize;
                if len == 0 || len > CURSOR_MESSAGE_MAX {
                    break;
                }
                let mut message = vec![0; 4 + len];
                message[..4].copy_from_slice(&size);
                if stream.read_exact(&mut message[4..]).await.is_err() {
                    break;
                }
                if traits_flags(&mut message[4..])
                    .is_some_and(|flags| *flags & TRAITS_NEWER_CLIPBOARD != 0)
                {
                    newer_clipboard.send_replace(true);
                }
                if cursor.send(message).await.is_err() {
                    break;
                }
            }
            let _ = cursor.send(vec![0; 4]).await;
        }))
    });
    if want_mic && !microphone {
        status("mic-denied");
    } else if want_mic && (headless || audio.microphone()) {
        status("mic-on");
    }
    #[cfg(windows)]
    let mut pad = crate::controls::Controller::new(player.pid, !headless);
    #[cfg(windows)]
    let mut pads = crate::gamepads::Pads::new(true, player.pid, !headless);
    #[cfg(windows)]
    if desktop && !headless {
        pads.enable_desktop();
    }
    let start = Instant::now();
    let mut tick = interval(Duration::from_millis(3));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut r = Receiver::default();
    let requested = if nearby
        && !headless
        && !shared
        && std::env::var("STREAM_NEARBY_EXTRAS").as_deref() == Ok("1")
    {
        crate::extras::flags()
    } else {
        0
    };
    let extras = if requested != 0 {
        status("negotiating");
        auth.write_all(&[3, requested]).await?;
        let mut response = [0];
        timeout(AUTH, ctrl.read_exact(&mut response)).await??;
        ensure!(response[0] & !requested == 0 && requested & 4 == response[0] & 4);
        status(&format!("accepted {}", response[0]));
        response[0]
    } else {
        auth.write_all(&[2]).await?;
        0
    };
    status("waiting-video");
    #[cfg(target_os = "macos")]
    let mut mic_state = if !want_mic {
        if password.is_some() && std::env::var("STREAM_MIC").as_deref() == Ok("1") {
            4
        } else {
            0
        }
    } else if !microphone {
        1
    } else if audio.microphone() {
        2
    } else {
        3
    };
    let _extras_task = (extras != 0).then(|| {
        let c_ext = c.clone();
        let viewer = crate::extras::Viewer {
            host: addr,
            told,
            notices: notices.clone(),
        };
        AbortOnDrop(tokio::spawn(async move {
            if let Err(e) = crate::extras::channel(&c_ext, Some(viewer), extras, None).await {
                eprintln!("extras_channel_stopped: {e:#}");
            }
        }))
    });
    let ordered = if desktop {
        let mut stream = timeout(AUTH, c.open_uni()).await??;
        let _ = stream.set_priority(i32::MAX);
        stream.write_all(&[0; 24]).await?;
        Some(stream)
    } else {
        None
    };
    let (ticket_tx, ticket_rx) = tokio::sync::watch::channel(shared.then_some([0u8; 16]));
    let input_stalled = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (ordered, _ordered_writer) = match ordered {
        Some(mut channel) => {
            let (tx, mut rx) = tokio::sync::mpsc::channel::<[u8; 24]>(256);
            let c_ord = c.clone();
            let stalled = input_stalled.clone();
            let writer = tokio::spawn(async move {
                if !write_ordered(&mut channel, &mut rx, INPUT_WRITE).await
                    && c_ord.close_reason().is_none()
                {
                    // Ending the session makes the host release every held key and button.
                    stalled.store(true, Relaxed);
                    c_ord.close(INPUT_STALLED.into(), b"input stalled");
                }
            });
            (Some(tx), Some(AbortOnDrop(writer)))
        }
        None => (None, None),
    };
    let _plugged = player.plug(Arc::new(crate::player::Link::new(
        c.clone(),
        ordered,
        ticket_rx,
        mute,
    )));
    let mut role = if shared {
        let (mut reply, mut roles) = timeout(AUTH, c.accept_bi()).await??;
        let mut first = [0u8; 16];
        timeout(AUTH, roles.read_exact(&mut first)).await??;
        ensure!(first == [0; 16], "sala exige entrada como observador");
        reply.write_all(&first).await?;
        if nearby && !headless {
            status("room-observer");
        }
        Some((reply, roles))
    } else {
        None
    };
    let mut ticket = shared.then_some([0u8; 16]);
    let mut incoming = [0u8; 16];
    let mut received = 0;
    let mut video = if reliable {
        Some(timeout(AUTH, c.accept_uni()).await??)
    } else {
        None
    };
    let mut video_buf = [0; 16384];
    let mut end = None;
    let measured = Arc::new(crate::metrics::Client::default());
    let _recorder = if headless {
        None
    } else {
        measured.start(c.clone(), audio.reception())
    };
    let mut rfd_rx = engine::fec::FrameReceiver::default();
    let rfi_override = std::env::var("STREAM_RFI").ok();
    let rfi_enabled = should_enable_rfi(rfd, rfi_override.as_deref());
    let mut last_complete_frame_ms = 0u64;
    let mut last_datagram_seen_ms = 0u64;
    let mut last_watchdog_idr_ms = 0u64;
    let mut cached_rtt_ms = c.rtt().as_millis() as u64;
    let mut next_rtt_refresh_ms = 30u64;
    let waiting_video_since = Instant::now();
    let mut first_video_frame_received = false;
    let mut image = FirstImage::new(player.reports_images);
    let video_ready = |how: &str| {
        status("connected");
        status("video-ready");
        crate::session_log::info("client", &format!("video-ready ({how})"));
    };
    let mut warned_no_video = false;
    let mut player_fatal_signal: Option<Signal> = None;
    let mut silence = Silence::default();
    let mut next_silence_check = 0u64;
    health.stage(Stage::Receive);
    let report_step = if rfd { 500u64 } else { 1000u64 };
    let mut report = report_step;
    // RFD1: what the host last said about its rate, and the frequent report it may ask for.
    let mut link: Option<stream_access::quality::Link> = None;
    let mut link_seq = None;
    let mut arrived = 0u64;
    let mut capture_blocked = false;
    let mut known_card = None;
    let mut next_full_report = 0u64;
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    let (mut last_report_ms, mut last_bytes) = (0u64, 0u64);
    let mut sequence = 0u32;
    let mut heard = false;
    let done = async {
        let mut count = [0; 4];
        ctrl.read_exact(&mut count).await.map(|_| count)
    };
    tokio::pin!(done);
    loop {
        let mut tick_fired = false;
        let mut check_rfd_drain = false;
        tokio::select! {
            left = exit.wait() => {
                let left = left?;
                if (nearby || std::env::var("STREAM_UI_VIEW").as_deref() == Ok("1"))
                    && left.success()
                {
                    // The endpoint must outlive the close packet on short-lived runtimes.
                    status("player-closed");
                    ep.close(0u32.into(), crate::leave::VIEWER);
                    let _=timeout(Duration::from_millis(350),ep.wait_idle()).await;
                    health.success();
                    return Ok(if rfd { rfd_rx.stats } else { r.stats });
                }
                anyhow::bail!("player encerrado {left}")
            }
            Some(sig) = player.signals.recv() => {
                match sig {
                    Signal::FirstFrame => {
                        if image.presented() {
                            video_ready("first_frame_rendered");
                        }
                    }
                    Signal::DecoderFailed | Signal::VideoTimeout => {
                        if !first_video_frame_received {
                            player_fatal_signal = Some(sig);
                        }
                    }
                }
            }
            Some(service) = sound_rx.recv() => {
                report_sound(service);
                #[cfg(target_os = "macos")]
                if microphone {
                    match service {
                        crate::audio::Service::Microphone => mic_state = 3,
                        crate::audio::Service::MicrophoneBack => mic_state = 2,
                        _ => {}
                    }
                }
                match service {
                    crate::audio::Service::Microphone => notices.over_image(Notice::MicrophoneLost),
                    crate::audio::Service::MicrophoneBack => notices.over_image(Notice::MicrophoneBack),
                    _ => {}
                }
            }
            Some(()) = player.keyframes.recv(), if rfd && end.is_none() => {
                let now_ms = start.elapsed().as_millis() as u64;
                cached_rtt_ms = c.rtt().as_millis() as u64;
                next_rtt_refresh_ms = now_ms + 30;
                if player.frames.capacity() == 0 {
                    rfd_rx.backlogged();
                } else if rfd_rx.force_idr(now_ms, cached_rtt_ms) {
                    ask_keyframe(&c, &rfd_rx, &measured);
                }
            }
            grant=async{role.as_mut().unwrap().1.read(&mut incoming[received..]).await},if role.is_some()=>{
                let Some(n)=grant? else{
                    role=None;ticket=Some([0;16]);let _ = ticket_tx.send(ticket);
                    if nearby && !headless {status("room-observer");}
                    continue
                };
                received+=n;
                if received==16{
                    if ticket!=Some(incoming){
                        eprintln!("controle_ativo={}",incoming!=[0;16]);
                        if nearby && !headless {status(if incoming==[0;16] {"room-observer"}else{"room-control"});}
                    }
                    ticket=Some(incoming);let _ = ticket_tx.send(ticket);received=0;
                    role.as_mut().unwrap().0.write_all(&incoming).await?;
                }
            }
            d = c.read_datagram() => {
                let now_dg = start.elapsed().as_millis() as u64;
                for res in ready_batch(d, 32, || try_read_ready_datagram(&c)) {
                    let d = match res {
                        Ok(d) => d,
                        Err(quinn::ConnectionError::ApplicationClosed(ref close))
                            if close.reason.as_ref() == b"ENC0" =>
                        {
                            let msg = "O Host falhou ao iniciar a captura/codificação de vídeo. Verifique os logs no Host.";
                            status("host-capture-failed");
                            status(&format!("error host-capture-failed {msg}"));
                            crate::session_log::error("client", "host closed with ENC0");
                            return Err(HostAway(format!("host-capture-failed: {msg}")).into());
                        }
                        Err(quinn::ConnectionError::LocallyClosed) if input_stalled.load(Relaxed) => {
                            status(&format!("error input-stalled {InputStalled}"));
                            crate::session_log::error("client", "input-stalled: ordered channel write timeout");
                            return Err(InputStalled.into());
                        }
                        Err(err) => return Err(err.into()),
                    };
                    last_datagram_seen_ms = now_dg;
                    if rfd && d[..] == CAPTURE_BLOCKED {
                        if !capture_blocked {
                            capture_blocked = true;
                            crate::session_log::warn("client", "host capture interrupted");
                            status("capture-interrupted");
                        }
                        // Repeated, so a network notice in between does not hide it for good.
                        player.capture_notice();
                        continue;
                    }
                    if rfd && let Some(card) = read_host_card(&d) {
                        if known_card != Some(card) {
                            known_card = Some(card);
                            status(&format!("host-card {}", crate::hardware::text(card)));
                        }
                        continue;
                    }
                    if rfd {
                        if d.len() >= engine::fec::HEADER_LEN
                            && matches!(d[4], engine::fec::KIND_DATA | engine::fec::KIND_PARITY)
                        {
                            arrived += d.len() as u64;
                        } else if let Some(now) = stream_access::quality::Link::parse(&d, &mut link_seq)
                        {
                            if link.is_none_or(|old| old.target.kbps != now.target.kbps) {
                                crate::session_log::info(
                                    "client",
                                    &format!(
                                        "rate target_kbps={} maximum_kbps={}",
                                        now.target.kbps, now.maximum
                                    ),
                                );
                            }
                            #[cfg(not(target_os = "macos"))]
                            if link.is_none_or(|old| old.target.kbps != now.target.kbps) {
                                status(&format!("rate {} {}", now.target.kbps, now.maximum));
                            }
                            link = Some(now);
                            continue;
                        }
                    }
                    #[cfg(any(target_os="macos", target_os="linux"))]
                    if d.len()==8 && d[4]==8 && d[5]<4 && desktop {
                        // The Mac window reads slot and motors, the Linux one the whole packet.
                        let from = if cfg!(target_os="macos") { 5 } else { 0 };
                        if let Some(socket)=player.feedback.as_ref(){let _=socket.send(&d[from..]);}
                    } else if matches!(d.get(4),Some(2|13|14)) {
                        if !heard && !headless && std::env::var("STREAM_LISTEN").as_deref()==Ok("1") {
                            status("sound-received");
                            heard = true;
                        }
                        audio.receive_bytes(d);
                    } else if rfd && d.len() >= engine::fec::HEADER_LEN && matches!(d[4], engine::fec::KIND_DATA | engine::fec::KIND_PARITY) {
                        rfd_rx.push(&d, now_dg);
                        if rfd_rx.has_deliverable_frame() {
                            check_rfd_drain = true;
                            break;
                        }
                    } else if rtp_enabled {
                        if let Some(shard)=rtp.unwrap(&d){r.push(shard)}
                    } else if !reliable && !rfd {
                        r.push(&d);
                    }
                    #[cfg(not(any(target_os="macos", target_os="linux")))]
                    {
                        #[cfg(windows)]
                        if d.get(4)==Some(&8) {
                            pads.receive(&d)?;
                        } else if matches!(d.get(4),Some(2|13|14)) {
                            if !heard && !headless && std::env::var("STREAM_LISTEN").as_deref()==Ok("1") {
                                status("sound-received");
                                heard = true;
                            }
                            audio.receive_bytes(d);
                        } else if rfd && d.len() >= engine::fec::HEADER_LEN && matches!(d[4], engine::fec::KIND_DATA | engine::fec::KIND_PARITY) {
                            rfd_rx.push(&d, now_dg);
                            if rfd_rx.has_deliverable_frame() {
                                check_rfd_drain = true;
                                break;
                            }
                        } else if rtp_enabled {
                            if let Some(shard)=rtp.unwrap(&d){r.push(shard)}
                        } else if !reliable && !rfd {
                            r.push(&d);
                        }
                        #[cfg(not(windows))]
                        if matches!(d.get(4),Some(2|13|14)) {
                            if !heard && !headless && std::env::var("STREAM_LISTEN").as_deref()==Ok("1") {
                                status("sound-received");
                                heard = true;
                            }
                            audio.receive_bytes(d);
                        } else if rfd && d.len() >= engine::fec::HEADER_LEN && matches!(d[4], engine::fec::KIND_DATA | engine::fec::KIND_PARITY) {
                            rfd_rx.push(&d, now_dg);
                            if rfd_rx.has_deliverable_frame() {
                                check_rfd_drain = true;
                                break;
                            }
                        } else if rtp_enabled {
                            if let Some(shard)=rtp.unwrap(&d){r.push(shard)}
                        } else if !reliable && !rfd {
                            r.push(&d);
                        }
                    }
                }
            }
            chunk=async {video.as_mut().unwrap().read(&mut video_buf).await},if video.is_some()=>{
                if let Some(n)=chunk?{
                    if !first_video_frame_received && n > 0 {
                        first_video_frame_received = true;
                        player.play();
                        if image.arrived(Instant::now()) {
                            video_ready("reliable stream");
                        }
                    }
                    timeout(Duration::from_secs(10), player.frames.send(video_buf[..n].to_vec()))
                        .await
                        .context("player sobrecarregado")??;
                    r.stats.bytes+=n as u64;
                    r.stats.delivered=r.stats.bytes.div_ceil(SIZE as u64)as u32;
                }else{video=None;}
            }
            v = &mut done, if end.is_none() && video.is_none() => {
                ok = v?;
                if reliable{ensure!(r.stats.delivered==u32::from_be_bytes(ok));break;}
                if !rfd { r.finish(u32::from_be_bytes(ok)); }
                end = Some(Instant::now());
            }
            _ = tick.tick() => {
                tick_fired = true;
                #[cfg(windows)]
                pads.tick(&c,ticket)?;
                #[cfg(windows)]
                if let Some(packet) = pad.poll() { crate::room::input(&c,ticket,&packet)?; }
            }
        }
        let now = start.elapsed().as_millis() as u64;
        if now >= next_rtt_refresh_ms {
            cached_rtt_ms = c.rtt().as_millis() as u64;
            next_rtt_refresh_ms = now + 30;
        }
        let force = if rfd {
            end.is_some_and(|t| {
                t.elapsed() >= Duration::from_millis(250)
                    || rfd_rx.stats.delivered >= u32::from_be_bytes(ok)
            })
        } else {
            end.is_some_and(|t| {
                t.elapsed() >= Duration::from_millis(500)
                    || r.stats.delivered + r.stats.lost >= u32::from_be_bytes(ok)
            })
        };
        if rfd {
            if player.frames.capacity() == 0 && !force {
                // Frames stay in the receiver until the player takes some. Skipping one would leave
                // the next ones without their reference, so delivery resumes from a keyframe.
                if rfd_rx.has_deliverable_frame() && !rfd_rx.need_idr() {
                    measured.queue_full.fetch_add(1, Relaxed);
                    rfd_rx.backlogged();
                }
            } else if check_rfd_drain || tick_fired || force {
                let rec = rfd_rx.drain_with_rfi(now, cached_rtt_ms, rfi_enabled);
                if let Some((first, last)) = rec.request_rfi
                    && end.is_none()
                {
                    measured.rfi_sent.fetch_add(1, Relaxed);
                    let rfi_pkt = engine::fec::encode_rfi_request(first, last);
                    let _ = c.send_datagram(bytes::Bytes::copy_from_slice(&rfi_pkt));
                }
                if rec.request_idr && end.is_none() {
                    ask_keyframe(&c, &rfd_rx, &measured);
                }
                if !rec.frames.is_empty() {
                    last_complete_frame_ms = now;
                    if capture_blocked {
                        capture_blocked = false;
                        player.notice(false);
                        status("capture-resumed");
                    }
                    if !first_video_frame_received {
                        first_video_frame_received = true;
                        player.play();
                        if image.arrived(Instant::now()) {
                            video_ready("RFD1");
                        }
                    }
                } else if tick_fired
                    && end.is_none()
                    && (rfd_rx.need_idr() || now.saturating_sub(last_complete_frame_ms) > 1500)
                    && now.saturating_sub(last_datagram_seen_ms) < 2000
                    && now.saturating_sub(last_watchdog_idr_ms) >= 500
                    && rfd_rx.request_idr(now, cached_rtt_ms)
                {
                    last_watchdog_idr_ms = now;
                    ask_keyframe(&c, &rfd_rx, &measured);
                }
                for f in rec.frames {
                    let begins = player.codec.is_none();
                    if player.codec.is_some_and(|codec| codec != f.codec_id) {
                        drop(slot.take());
                        return Err(HostAway("o host mudou de codec".to_owned()).into());
                    }
                    let mut block = Vec::with_capacity(usize::from(begins) + 4 + f.data.len());
                    if begins {
                        block.push(f.codec_id);
                    }
                    block.extend_from_slice(&(f.data.len() as u32).to_le_bytes());
                    block.extend_from_slice(&f.data);
                    match player.frames.try_send(block) {
                        Ok(()) => {
                            player.codec_started(f.codec_id);
                            measured
                                .queued(player.frames.max_capacity() - player.frames.capacity());
                        }
                        Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => {
                            measured.queue_full.fetch_add(1, Relaxed);
                            rfd_rx.backlogged();
                            break;
                        }
                        Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                            anyhow::bail!("Player encerrado durante envio de vídeo");
                        }
                    }
                }
            }
        } else {
            if force {
                r.finish(u32::from_be_bytes(ok))
            }
            let (out, nack) = r.drain(now, force);
            if let Some(id) = nack {
                c.send_datagram(id.to_be_bytes().to_vec().into())?;
            }
            if !out.is_empty() {
                if !first_video_frame_received {
                    first_video_frame_received = true;
                    player.play();
                    if image.arrived(Instant::now()) {
                        video_ready("datagram");
                    }
                }
                for block in out.chunks(SIZE) {
                    player
                        .frames
                        .try_send(block.to_vec())
                        .context("Player sem capacidade para acompanhar a transmissão")?;
                }
            }
        }
        if image.overdue(Instant::now()) {
            crate::session_log::warn("client", "the player did not report the first image in 3 s");
            video_ready("no report");
        }
        if !headless && first_video_frame_received && end.is_none() && now >= next_silence_check {
            next_silence_check = now + 250;
            if let Some(lost) = silence.update(c.stats().udp_rx.datagrams, now) {
                crate::session_log::warn(
                    "client",
                    if lost {
                        "network silent"
                    } else {
                        "network back"
                    },
                );
                player.outage(lost);
                status(if lost { "reconnecting" } else { "reconnected" });
            }
        }
        if !headless && !first_video_frame_received && end.is_none() {
            let waited = waiting_video_since.elapsed();
            if waited >= Duration::from_secs(5) && !warned_no_video {
                warned_no_video = true;
                let qs = c.stats();
                let active_stats = if rfd { &rfd_rx.stats } else { &r.stats };
                crate::session_log::warn(
                    "client",
                    &format!(
                        "video-stalled 5s transport={} rtt_ms={} udp_tx_bytes={} udp_rx_bytes={} udp_rx_dgrams={} lost_pkts={} stats={:?}",
                        transport_label,
                        c.rtt().as_millis(),
                        qs.udp_tx.bytes,
                        qs.udp_rx.bytes,
                        qs.udp_rx.datagrams,
                        qs.path.lost_packets,
                        active_stats
                    ),
                );
                status(
                    "warning video-stalled Nenhum quadro de vídeo recebido em 5s — verificando captura/transporte...",
                );
                if rfd {
                    let idr_pkt = engine::fec::encode_idr_request(rfd_rx.last_delivered());
                    let _ = c.send_datagram(bytes::Bytes::copy_from_slice(&idr_pkt));
                }
            }
            if waited >= Duration::from_secs(6) || player_fatal_signal.is_some() {
                let qs = c.stats();
                let active_stats = if rfd { &rfd_rx.stats } else { &r.stats };
                let reason_tag = match player_fatal_signal {
                    Some(Signal::DecoderFailed) => "player_decoder_failed",
                    Some(Signal::VideoTimeout) => "player_video_timeout",
                    _ => "video_timeout_6s",
                };
                crate::session_log::error(
                    "client",
                    &format!(
                        "video-timeout reason={} transport={} rtt_ms={} udp_tx_bytes={} udp_rx_bytes={} udp_rx_dgrams={} lost_pkts={} stats={:?}",
                        reason_tag,
                        transport_label,
                        c.rtt().as_millis(),
                        qs.udp_tx.bytes,
                        qs.udp_rx.bytes,
                        qs.udp_rx.datagrams,
                        qs.path.lost_packets,
                        active_stats
                    ),
                );
                let (code, msg) = match player_fatal_signal {
                    Some(Signal::DecoderFailed) => (
                        "decoder-failed",
                        "O player informou falha de decodificação.",
                    ),
                    _ => (
                        "video-timeout",
                        "O tempo de espera pelo primeiro quadro terminou.",
                    ),
                };
                status(&format!("error {code} {msg}"));
                if !player.shown {
                    drop(slot.take());
                }
                ep.close(1u32.into(), b"video timeout");
                let _ = timeout(Duration::from_millis(250), ep.wait_idle()).await;
                return Err(HostAway(format!("{code}: {msg}")).into());
            }
        }
        let full_reports = link.is_some_and(|l| l.reports);
        if full_reports && now >= next_full_report {
            next_full_report = now + crate::flow::REPORT_STEP_MS;
            sequence = sequence.wrapping_add(1);
            let full = crate::flow::Report {
                seq: sequence,
                useful: rfd_rx.stats.bytes,
                lost: rfd_rx.stats.lost,
                raw: arrived,
                clock_ms: now as u32,
            };
            c.send_datagram(bytes::Bytes::copy_from_slice(&full.packet()))?;
        }
        if now >= report {
            let active_stats = if rfd { &rfd_rx.stats } else { &r.stats };
            crate::session_log::debug(
                "client",
                &format!(
                    "metrics elapsed_ms={} rtt_ms={} delivered={} lost={} recovered={} nacks={}",
                    now,
                    c.rtt().as_millis(),
                    active_stats.delivered,
                    active_stats.lost,
                    active_stats.recovered,
                    active_stats.nacks
                ),
            );
            measured.totals(active_stats);
            if !full_reports {
                sequence = sequence.wrapping_add(1);
                c.send_datagram(crate::adaptive::feedback(sequence, active_stats))?;
            }
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            if let Some(socket) = player.telemetry.as_ref() {
                let dt_ms = now.saturating_sub(last_report_ms).max(1);
                let delta_bytes = active_stats.bytes.saturating_sub(last_bytes);
                let kbps = (delta_bytes.saturating_mul(8) / dt_ms).min(u32::MAX as u64) as u32;
                last_report_ms = now;
                last_bytes = active_stats.bytes;
                let rtt_us = c.rtt().as_micros().min(u32::MAX as u128) as u32;
                let mut payload = [0u8; 36];
                payload[0..4].copy_from_slice(&rtt_us.to_be_bytes());
                payload[4..8].copy_from_slice(&kbps.to_be_bytes());
                payload[8..12].copy_from_slice(&active_stats.delivered.to_be_bytes());
                payload[12..16].copy_from_slice(&active_stats.lost.to_be_bytes());
                payload[16..20].copy_from_slice(&active_stats.recovered.to_be_bytes());
                payload[20..24].copy_from_slice(&active_stats.nacks.to_be_bytes());
                payload[24..28].copy_from_slice(&active_stats.late.to_be_bytes());
                if let Some(link) = link {
                    payload[28..32].copy_from_slice(&link.target.kbps.to_be_bytes());
                    payload[32..].copy_from_slice(&link.maximum.to_be_bytes());
                }
                // Local player only. Keep the network and 36-byte statistics formats intact.
                #[cfg(target_os = "macos")]
                let _ = socket.send(&[
                    b'P',
                    requested,
                    extras,
                    mic_state,
                    u8::from(desktop),
                    u8::from(shared),
                ]);
                let _ = socket.send(&payload);
            }
            eprintln!("{} ms RTT {:?} {:?}", now, c.rtt(), active_stats);
            report = now + report_step
        }
        if force {
            break;
        }
    }
    if rtp_enabled {
        eprintln!(
            "RTP1 duplicates={} reordered={}",
            rtp.duplicates, rtp.reordered
        )
    }
    health.stage(Stage::Shutdown);
    let player = slot.take().context("player ausente")?;
    ensure!(player.finish(AUTH).await?.success(), "decodificação falhou");
    auth.write_all(&[1]).await?;
    auth.finish()?;
    let _ = timeout(Duration::from_millis(500), auth.stopped()).await;
    health.success();
    Ok(if rfd { rfd_rx.stats } else { r.stats })
}
/// Starts the window with the sockets that this kind of session needs.
async fn open_player(
    addr: SocketAddr,
    headless: bool,
    transport: &[u8; 4],
    purpose: Purpose,
    cursor_sync: bool,
) -> Result<Player> {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    let native = !headless
        && std::env::var("STREAM_NATIVE").as_deref() == Ok("1")
        && media::has_raw_player();
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    let datagrams = |wanted: bool| -> Result<_> {
        if !wanted {
            return Ok((None, None));
        }
        let (ours, theirs) = std::os::unix::net::UnixDatagram::pair()?;
        ours.set_nonblocking(true)?;
        Ok((Some(ours), Some(theirs)))
    };
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    let (feedback, output) = datagrams(
        purpose.desktop
            && !headless
            && (cfg!(target_os = "macos") || native)
            && std::env::var("STREAM_RUMBLE").as_deref() != Ok("0"),
    )?;
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    let (telemetry, stats) = datagrams(native)?;
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    let (cursor, pointer) = if native && purpose.rfd && purpose.desktop && cursor_sync {
        let (ours, theirs) = std::os::unix::net::UnixStream::pair()?;
        ours.set_nonblocking(true)?;
        (Some(tokio::net::UnixStream::from_std(ours)?), Some(theirs))
    } else {
        (None, None)
    };
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    let _ = cursor_sync;
    #[cfg(all(test, unix))]
    if let Some(child) = resume_tests::fake_window(addr) {
        return Ok(Player::new(child, purpose, None));
    }
    #[allow(unused_mut)]
    let mut child = media::sink(
        headless,
        matches!(transport, b"MKV1" | b"RMK1"),
        transport == b"RAU1",
        transport == b"RAW1" || purpose.rfd,
        purpose.microphone,
        purpose.desktop,
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        media::PlayerSockets {
            feedback: output,
            telemetry: stats,
            cursor: pointer,
        },
    )?;
    #[cfg(windows)]
    if !headless
        && std::env::var("STREAM_NATIVE").as_deref() == Ok("1")
        && std::env::var("STREAM_WAIT_VIDEO").as_deref() != Ok("0")
        && let Some(readiness) = child.stdout.as_mut()
    {
        let mut signal = [0u8];
        timeout(AUTH, readiness.read_exact(&mut signal)).await??;
        ensure!(signal == *b"R", "GPU não confirmou a inicialização");
    }
    let presence = if headless {
        None
    } else {
        crate::session_state::register(addr)
            .inspect_err(|e| eprintln!("presença indisponível {e}"))
            .ok()
    };
    #[allow(unused_mut)]
    let mut player = Player::new(child, purpose, presence);
    // Only the native windows say so. ffplay and ffmpeg do not.
    player.reports_images = media::has_raw_player()
        && !headless
        && std::env::var("STREAM_NATIVE").as_deref() == Ok("1");
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        player.feedback = feedback;
        player.telemetry = telemetry;
        if let Some(cursor) = cursor {
            player.cursor_to(cursor);
        }
    }
    #[cfg(windows)]
    if !headless
        && std::env::var("STREAM_NATIVE").as_deref() == Ok("1")
        && purpose.rfd
        && purpose.desktop
        && cursor_sync
    {
        player.cursor_in_video();
    }
    Ok(player)
}

/// How long a lost session is worth insisting on.
const RESUME_LIMIT: Duration = Duration::from_secs(60);
/// A session that lasted this long starts a new count.
const RESUME_STEADY: Duration = Duration::from_secs(10);
/// Short enough to notice soon that the network is back.
const RESUME_CONNECT: Duration = Duration::from_secs(3);

fn resume_pause(attempt: u32) -> Duration {
    Duration::from_millis(250 << attempt.min(3))
}

/// The host did not take the session now, but may in a moment.
#[derive(Debug)]
struct HostAway(String);
impl std::fmt::Display for HostAway {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for HostAway {}

fn closed_by_host(e: &anyhow::Error) -> Option<&[u8]> {
    e.chain().find_map(|cause| match cause.downcast_ref() {
        Some(quinn::ConnectionError::ApplicationClosed(close))
            if close.error_code == 0u32.into() =>
        {
            Some(close.reason.as_ref())
        }
        _ => None,
    })
}

/// Trying again can help: the network failed, or the host dropped the session without meaning to
/// end it. It says so when it does, as when the pairing is revoked.
fn resumable(e: &anyhow::Error) -> bool {
    interrupted(e)
        || e.chain().any(|cause| cause.is::<HostAway>())
        || closed_by_host(e).is_some_and(|why| matches!(why, b"" | b"credentials changed"))
}

/// Translates the events of the attempts. The app hears of one outage and its end, not of each
/// step of each attempt, and of the last failure only when nobody will try again.
struct Teller<'a, F: Fn(&str)> {
    status: &'a F,
    resuming: std::cell::Cell<bool>,
    lost: std::cell::Cell<bool>,
    held: std::cell::RefCell<Vec<String>>,
    /// Whether the app was told that the microphone is out, and what the attempt says of it.
    mic_out: std::cell::Cell<bool>,
    mic: std::cell::Cell<Option<bool>>,
}

impl<'a, F: Fn(&str)> Teller<'a, F> {
    fn new(status: &'a F) -> Self {
        Self {
            status,
            resuming: false.into(),
            lost: false.into(),
            held: Vec::new().into(),
            mic_out: false.into(),
            mic: None.into(),
        }
    }
    fn tell(&self, line: &str) {
        let mic = match line {
            "mic-on" | "mic-back" => Some(false),
            "mic-unavailable" => Some(true),
            _ => None,
        };
        match line {
            "reconnecting" => {
                if !self.lost.replace(true) {
                    (self.status)(line);
                }
            }
            "reconnected" => {
                if self.lost.replace(false) {
                    (self.status)(line);
                }
            }
            "video-ready" if self.resuming.replace(false) => {
                self.tell("reconnected");
                // Each session opens the microphone again.
                match self.mic.take() {
                    Some(false) if self.mic_out.get() => self.tell("mic-back"),
                    Some(true) if !self.mic_out.get() => self.tell("mic-unavailable"),
                    _ => {}
                }
            }
            _ if self.resuming.get() => {
                self.mic.set(mic.or(self.mic.get()));
                let first = line.split(' ').next().unwrap_or_default();
                if matches!(first, "error" | "revoked" | "certificate") {
                    self.held.borrow_mut().push(line.to_owned());
                } else if matches!(first, "accepted" | "player-closed") {
                    (self.status)(line);
                }
            }
            _ => {
                self.mic_out.set(mic.unwrap_or(self.mic_out.get()));
                (self.status)(line);
            }
        }
    }
    fn attempt(&self) {
        self.resuming.set(true);
        self.held.borrow_mut().clear();
        self.mic.set(None);
        self.tell("reconnecting");
    }
    fn give_up(&self) {
        self.resuming.set(false);
        for line in self.held.take() {
            (self.status)(&line);
        }
    }
}

/// A session that survives outages: the window stays open with the last frame while a new
/// connection takes over. It only insists after there was video to go back to.
pub(crate) async fn stay_connected(
    addr: SocketAddr,
    invite: &str,
    status: impl Fn(&str),
) -> Result<Stats> {
    let teller = Teller::new(&status);
    let tell = |line: &str| teller.tell(line);
    let mut slot: Option<Player> = None;
    let mut shown = false;
    let mut outage: Option<Instant> = None;
    let mut attempt = 0;
    loop {
        // The session itself handles the window closing, except while it is still connecting.
        let mut exit = slot.as_ref().map(Player::exit);
        let left = async {
            match exit.as_mut() {
                Some(exit) => {
                    let left = exit.wait().await;
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    left
                }
                None => std::future::pending().await,
            }
        };
        let error = tokio::select! {
            biased;
            result = client_session(addr, invite, false, true, &tell, &mut slot) => match result {
                Ok(stats) => return Ok(stats),
                Err(error) => error,
            },
            left = left => return window_closed(left, &tell),
        };
        let steady = slot
            .as_ref()
            .and_then(|player| player.playing)
            .is_some_and(|since| since.elapsed() >= RESUME_STEADY);
        shown |= slot.as_ref().is_some_and(|player| player.shown);
        if steady {
            outage = None;
            attempt = 0;
        }
        let since = *outage.get_or_insert_with(Instant::now);
        if !shown || crate::leave::leaving() || !resumable(&error) {
            teller.give_up();
            match closed_by_host(&error) {
                Some(crate::leave::HOST) => {
                    status(
                        "error host-closed O compartilhamento foi encerrado no outro computador.",
                    );
                }
                Some(REPLACED) => {
                    status(
                        "error session-replaced Esta sessão foi aberta em outra janela deste aparelho.",
                    );
                }
                _ => {}
            }
            return Err(error);
        }
        if since.elapsed() >= RESUME_LIMIT {
            crate::session_log::error("client", &format!("resume-gave-up: {error:#}"));
            return Err(error.context("a conexão não voltou em 60 s"));
        }
        crate::session_log::warn("client", &format!("resuming attempt={attempt}: {error:#}"));
        teller.attempt();
        if let Some(player) = &slot {
            player.notice(true);
        }
        let mut exit = slot.as_ref().map(Player::exit);
        let left = async {
            match exit.as_mut() {
                Some(exit) => exit.wait().await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            _ = tokio::time::sleep(resume_pause(attempt)) => {}
            left = left => return window_closed(left, &tell),
        }
        attempt += 1;
    }
}

fn window_closed(left: Result<std::process::ExitStatus>, tell: &impl Fn(&str)) -> Result<Stats> {
    let left = left?;
    ensure!(left.success(), "player encerrado {left}");
    tell("player-closed");
    Ok(Stats::default())
}

pub async fn check() -> Result<()> {
    let (ep, invite, key) = server("127.0.0.1:0".parse()?)?;
    let addr = ep.local_addr()?;
    let server = async { send(ep.accept().await.unwrap().await?, key, "demo").await };
    let (sent, stats) = timeout(Duration::from_secs(30), async {
        tokio::try_join!(server, client(addr, &invite, true))
    })
    .await??;
    println!("{}", serde_json::to_string(&stats)?);
    ensure!(stats.delivered == sent && stats.bytes > 0 && stats.lost == 0);
    Ok(())
}

#[test]
fn the_microphone_of_a_resumed_session_is_told_once() {
    let said = std::cell::RefCell::new(Vec::new());
    let status = |line: &str| said.borrow_mut().push(line.to_owned());
    let teller = Teller::new(&status);
    // How each attempt goes, and what the app hears of it.
    let outage = |lines: &[&str], heard: &[&str]| {
        teller.attempt();
        for line in lines {
            teller.tell(line);
        }
        assert_eq!(
            said.take(),
            [&["reconnecting", "reconnected"], heard].concat()
        );
    };
    outage(&["mic-on", "video-ready"], &[]);
    // It went away during the outage, or right after it.
    outage(
        &["mic-on", "mic-unavailable", "video-ready"],
        &["mic-unavailable"],
    );
    outage(&["mic-on", "mic-unavailable", "video-ready"], &[]);
    // It was plugged in again meanwhile.
    outage(&["mic-on", "video-ready"], &["mic-back"]);
    outage(
        &["mic-on", "video-ready", "mic-unavailable"],
        &["mic-unavailable"],
    );
    outage(&["video-ready", "mic-back"], &["mic-back"]);
    // Only the attempt that worked counts.
    teller.attempt();
    teller.tell("mic-unavailable");
    teller.attempt();
    teller.tell("mic-on");
    teller.tell("video-ready");
    assert_eq!(said.take(), ["reconnecting", "reconnected"]);
}

#[tokio::test]
async fn wrong_invite_is_rejected_before_capture() {
    let (ep, invite, mut key) = server("127.0.0.1:0".parse().unwrap()).unwrap();
    key[0] ^= 1;
    let addr = ep.local_addr().unwrap();
    let server = async { send(ep.accept().await.unwrap().await.unwrap(), key, "invalid").await };
    let (a, b) = tokio::join!(server, client(addr, &invite, true));
    assert_eq!(a.unwrap_err().to_string(), "convite inválido");
    assert!(b.is_err());
}

#[tokio::test]
async fn invitation_cannot_enable_desktop_input() -> Result<()> {
    let (ep, invite, _) = server("127.0.0.1:0".parse()?)?;
    let addr = ep.local_addr()?;
    let host = async {
        let c = ep.accept().await.unwrap().await?;
        let (mut tx, mut rx) = c.accept_bi().await?;
        rx.read_exact(&mut [0; 36]).await?;
        tx.write_all(b"DTP1STR2").await?;
        c.closed().await;
        Ok::<_, anyhow::Error>(())
    };
    let (sent, result) = timeout(AUTH, async {
        tokio::join!(host, client(addr, &invite, false))
    })
    .await?;
    sent?;
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("requer acesso pareado")
    );
    Ok(())
}

#[cfg(all(test, debug_assertions))]
#[tokio::test]
async fn demo_catalog_is_loopback_only() -> Result<()> {
    for ip in ["0.0.0.0:0", "[::]:0", "192.0.2.1:0"] {
        assert_eq!(
            demo_text(ip.parse()?).await.unwrap_err().to_string(),
            "demo-text exige loopback"
        );
        let error = demo_catalog(ip.parse()?).await.unwrap_err();
        assert_eq!(error.to_string(), "demo-catalog exige loopback");
    }
    Ok(())
}

#[tokio::test]
async fn idr_burst_and_reconnect_do_not_replay_commands() -> Result<()> {
    let source = Refresh::default();
    source.notify_one();
    let mut first = source.subscribe().unwrap();
    assert!(!first.has_changed()?);
    assert!(source.subscribe().is_none());
    for _ in 0..1000 {
        source.notify_one();
    }
    assert!(first.has_changed()?);
    let requested = *first.borrow_and_update();
    assert!(!first.has_changed()?);
    let mut limit = crate::policy::IdrLimit::default();
    let mut encoder = Vec::new();
    request_idr(&mut encoder, &mut limit, requested).await?;
    for _ in 0..1000 {
        request_idr(&mut encoder, &mut limit, requested).await?;
    }
    assert_eq!(encoder, b"I");
    source.notify_one();
    assert!(first.has_changed()?);
    drop(first);
    source.notify_one();
    let mut next = source.subscribe().unwrap();
    assert!(!next.has_changed()?);
    source.notify_one();
    assert!(next.has_changed()?);
    let requested = *next.borrow_and_update();
    let mut next_encoder = Vec::new();
    request_idr(
        &mut next_encoder,
        &mut crate::policy::IdrLimit::default(),
        requested,
    )
    .await?;
    assert_eq!(next_encoder, b"I");
    Ok(())
}

#[tokio::test]
async fn idr_failed_pipe_does_not_count_as_written() -> Result<()> {
    let (mut writer, reader) = tokio::io::duplex(1);
    drop(reader);
    let mut limit = crate::policy::IdrLimit::default();
    let now = Instant::now();
    assert!(request_idr(&mut writer, &mut limit, now).await.is_err());
    assert!(limit.allows(now));
    let mut encoder = Vec::new();
    request_idr(&mut encoder, &mut limit, now).await?;
    assert_eq!(encoder, b"I");
    assert!(!limit.allows(now));
    Ok(())
}

#[test]
fn desktop_input_router_decouples_mouse_and_suppresses_idle_heartbeats() {
    let mut router = DesktopInputRouter::default();
    let t0 = Instant::now();

    // First mouse move establishes focus signature -> datagram + ordered backup.
    let mut mouse = [0u8; 24];
    mouse[4] = 10;
    mouse[14] = 1;
    mouse[16] = 1;
    assert_eq!(
        router.route(&mouse, t0),
        DesktopRoute::Dispatch {
            datagram_len: Some(24),
            ordered: true,
            droppable_ordered: false,
        }
    );
    // Subsequent mouse moves with same button/focus signature go strictly via datagram.
    assert_eq!(
        router.route(&mouse, t0 + Duration::from_millis(2)),
        DesktopRoute::Dispatch {
            datagram_len: Some(24),
            ordered: false,
            droppable_ordered: false,
        }
    );
    // Button press triggers reliable backup alongside instant datagram.
    mouse[15] = 1;
    assert_eq!(
        router.route(&mouse, t0 + Duration::from_millis(4)),
        DesktopRoute::Dispatch {
            datagram_len: Some(24),
            ordered: true,
            droppable_ordered: false,
        }
    );

    // Keyboard heartbeat (action=3) with no keys held is suppressed completely.
    let mut hb = [0u8; 24];
    hb[4] = 16;
    hb[5] = 3;
    assert_eq!(
        router.route(&hb, t0 + Duration::from_millis(50)),
        DesktopRoute::Ignore
    );

    // Key down sets held mask -> reliable stream.
    let mut kd = [0u8; 24];
    kd[4] = 16;
    kd[5] = 1;
    kd[6] = 0x1e;
    assert_eq!(
        router.route(&kd, t0 + Duration::from_millis(60)),
        DesktopRoute::Dispatch {
            datagram_len: None,
            ordered: true,
            droppable_ordered: false,
        }
    );
    // Heartbeat within 180 ms goes datagram-only (no reliable stream bloat).
    assert_eq!(
        router.route(&hb, t0 + Duration::from_millis(110)),
        DesktopRoute::Dispatch {
            datagram_len: Some(24),
            ordered: false,
            droppable_ordered: true,
        }
    );
    // Heartbeat after >= 180 ms also refreshes reliable fallback for legacy hosts.
    assert_eq!(
        router.route(&hb, t0 + Duration::from_millis(250)),
        DesktopRoute::Dispatch {
            datagram_len: Some(24),
            ordered: true,
            droppable_ordered: true,
        }
    );
    // Key up clears held mask -> heartbeats return to Ignore.
    let mut ku = kd;
    ku[5] = 0;
    assert_eq!(
        router.route(&ku, t0 + Duration::from_millis(260)),
        DesktopRoute::Dispatch {
            datagram_len: None,
            ordered: true,
            droppable_ordered: false,
        }
    );
    assert_eq!(
        router.route(&hb, t0 + Duration::from_millis(500)),
        DesktopRoute::Ignore
    );
}

#[test]
fn rfi_is_opt_in() {
    assert!(!should_enable_rfi(true, None));
    assert!(!should_enable_rfi(true, Some("0")));
    assert!(should_enable_rfi(true, Some("1")));
    assert!(!should_enable_rfi(false, Some("1")));
}

#[test]
fn late_timers_do_not_slow_a_frame_down() {
    // Every pause wakes 1 ms late, as Windows timers do.
    let elapsed = |credit| {
        let t0 = Instant::now();
        let mut pacer = RfdPacer::new(t0);
        pacer.frame(t0, (53_000, false), true, 57, 300 * 1096);
        pacer.credit = credit;
        let mut now = t0;
        for _ in 0..300 {
            if let Some(pause) = pacer.delay_for(now, 1096) {
                now += pause + Duration::from_millis(1);
            }
        }
        now - t0
    };
    // 329 KB minus the free burst at 106 Mbps takes 23.7 ms; the last pause under 1 ms is skipped.
    let (kept, dropped) = (elapsed(Duration::from_millis(3)), elapsed(Duration::ZERO));
    assert!(
        kept >= Duration::from_millis(22) && kept <= Duration::from_millis(26),
        "{kept:?}"
    );
    assert!(dropped > kept * 5 / 4, "{dropped:?} vs {kept:?}");
}

#[test]
fn a_limited_link_gets_no_bursts_above_its_rate() {
    let pace = |limited, keyframe| {
        let mut p = RfdPacer::new(Instant::now());
        p.frame(p.next_send, (8_000, limited), keyframe, 57, 16_000);
        (p.pace.fast, p.pace.slow)
    };
    assert_eq!(
        (pace(true, true), pace(true, false)),
        ((16_000, 9_200), (24_000, 9_200))
    );
    assert_eq!(
        (pace(false, true), pace(false, false)),
        ((48_000, 48_000), (80_000, 48_000))
    );
}

#[test]
fn the_frames_behind_a_large_keyframe_get_no_burst() {
    let t0 = Instant::now();
    let mut p = RfdPacer::new(t0);
    let mut now = t0;
    let mut send = |now: &mut Instant, keyframe, bytes: usize| {
        let started = *now;
        p.frame(started, (10_000, true), keyframe, 57, bytes);
        for _ in 0..bytes / 1_096 {
            *now += p.delay_for(*now, 1_096).unwrap_or_default();
        }
        *now - started
    };
    // An ordinary frame leaves at once.
    assert_eq!(send(&mut now, false, 12_000), Duration::ZERO);
    now += Duration::from_millis(100);
    // Twice the rate until the burst is spent, then 115% of it.
    let keyframe = send(&mut now, true, 120_000).as_millis();
    assert!((45..60).contains(&keyframe), "{keyframe}");
    assert!(send(&mut now, false, 12_000) >= Duration::from_millis(6));
    now += Duration::from_millis(100);
    assert_eq!(send(&mut now, false, 12_000), Duration::ZERO);
}

#[test]
fn frames_wait_for_the_keyframe_after_a_loss() {
    let (t0, s) = (Instant::now(), Duration::from_secs(1));
    let mut wait = KeyframeWait::default();
    assert!(!wait.holds(false) && !wait.retry(t0));
    wait.lost(t0);
    assert!(wait.holds(false));
    assert!(!wait.retry(t0 + s / 2));
    assert!(wait.retry(t0 + s), "the keyframe never came");
    assert!(!wait.holds(true) && !wait.holds(false));
    // An oversized frame right after another one does not ask again.
    assert!(wait.oversized(t0 + s * 3));
    assert!(!wait.oversized(t0 + s * 3 + s / 2));
    assert!(wait.holds(false));
}

#[test]
fn rfd_pacer_zero_delay_small_frames_and_smooth_bursts() {
    let t0 = Instant::now();
    // Small P-frame (12 shards x 1096 B = ~13 KB) on 57 ms WAN -> 0 delay.
    let mut small = RfdPacer::new(t0);
    small.frame(t0, (40_000, false), false, 57, 12 * 1096);
    for _ in 0..12 {
        assert!(small.delay_for(t0, 1096).is_none());
    }
    // Large 800 KB startup keyframe on 57 ms WAN (40 Mbps target -> paced at 80 Mbps = 10 KB/ms).
    let mut kf = RfdPacer::new(t0);
    kf.frame(t0, (40_000, false), true, 57, 740 * 1096);
    let mut sim_now = t0;
    let mut total_wait = Duration::ZERO;
    for _ in 0..740 {
        if let Some(d) = kf.delay_for(sim_now, 1096) {
            total_wait += d;
            sim_now += d;
        }
    }
    // 740 * 1096 B = ~811 KB minus 14 KB free burst = ~797 KB / 10 KB/ms ~= 79.7 ms.
    assert!(
        total_wait >= Duration::from_millis(65) && total_wait <= Duration::from_millis(95),
        "unexpected keyframe pacing duration: {total_wait:?}"
    );
}

#[test]
fn cp2_authenticate_and_cp1_backward_compat() {
    use crate::pair::{Grants::Desktop, PERM_ALL};
    let keys = [([7; 32], Desktop, PERM_ALL)];
    let mut cp1 = [7; 36];
    cp1[..4].copy_from_slice(&[b'C', b'P', b'1', 0]);
    assert_eq!(authenticate(&cp1, &keys).unwrap(), (Desktop, PERM_ALL));
    let mut cp2 = [7; 36];
    cp2[..4].copy_from_slice(&[b'C', b'P', b'2', 1]);
    assert_eq!(authenticate(&cp2, &keys).unwrap(), (Desktop, PERM_ALL));
    let mut bad = [7; 36];
    bad[..4].copy_from_slice(&[b'C', b'P', b'9', 0]);
    assert!(authenticate(&bad, &keys).is_err());
}

#[tokio::test]
async fn client_recognizes_all_ctrl_error_tags_and_emits_structured_errors() -> Result<()> {
    let cases: &[(&[u8; 4], &str)] = &[
        (b"CAP0", "host-missing-screen-recording"),
        (b"ACC0", "host-missing-accessibility"),
        (b"ENC0", "host-capture-failed"),
        (b"BSY0", "host-busy"),
        (b"DSP0", "host-display-unavailable"),
        (b"LIM0", "host-peer-limit"),
    ];
    for &(tag, expected_code) in cases {
        let (ep, invite, _) = server("127.0.0.1:0".parse()?)?;
        let addr = ep.local_addr()?;
        let host = async move {
            let c = ep.accept().await.unwrap().await?;
            let (mut tx, mut rx) = c.accept_bi().await?;
            let mut hello = [0u8; 36];
            rx.read_exact(&mut hello).await?;
            tx.write_all(tag).await?;
            tx.finish()?;
            let _ = timeout(Duration::from_millis(400), tx.stopped()).await;
            Ok::<_, anyhow::Error>(())
        };
        let events = std::sync::Mutex::new(Vec::<String>::new());
        let cli = client_with_status(addr, &invite, true, false, |s| {
            events.lock().unwrap().push(s.to_owned());
        });
        let (h_res, c_res) = timeout(AUTH, async { tokio::join!(host, cli) }).await?;
        h_res?;
        let err = c_res.unwrap_err().to_string();
        assert!(
            err.contains(expected_code),
            "tag {:?}: err={err}",
            std::str::from_utf8(tag)
        );
        let seen = events.lock().unwrap();
        assert!(
            seen.iter()
                .any(|e| e.starts_with(&format!("error {expected_code} "))),
            "tag {:?}: seen={seen:?}",
            std::str::from_utf8(tag)
        );
    }
    Ok(())
}

#[test]
fn ready_batch_never_discards_a_datagram() {
    for total in [1usize, 32, 33, 66, 100] {
        let mut queue: std::collections::VecDeque<usize> = (0..total).collect();
        let mut seen = Vec::new();
        while let Some(first) = queue.pop_front() {
            let before = seen.len();
            seen.extend(ready_batch(first, 32, || queue.pop_front()));
            assert!(seen.len() - before <= 32);
        }
        assert_eq!(seen, (0..total).collect::<Vec<_>>());
    }
    // Leaving the loop early keeps the remaining datagrams queued.
    let mut queue: std::collections::VecDeque<usize> = (1..10).collect();
    for d in ready_batch(0, 32, || queue.pop_front()) {
        if d == 3 {
            break;
        }
    }
    assert_eq!(queue.front(), Some(&4));
}

#[tokio::test]
async fn commands_in_the_middle_of_a_frame_keep_the_pipe_aligned() -> Result<()> {
    let frames: Vec<Vec<u8>> = (1..=40u8).map(|i| vec![i; 700 + usize::from(i)]).collect();
    let mut wire = if cfg!(windows) {
        vec![engine::fec::CODEC_HEVC]
    } else {
        [b"R1FR".as_slice(), &[engine::fec::CODEC_HEVC]].concat()
    };
    for f in &frames {
        wire.extend_from_slice(&(f.len() as u32).to_le_bytes());
        wire.extend_from_slice(f);
    }
    let (mut tx, mut pipe) = tokio::io::duplex(97);
    let writer = tokio::spawn(async move {
        for piece in wire.chunks(61) {
            tx.write_all(piece).await.unwrap();
            tokio::task::yield_now().await;
        }
    });
    let mut reader = RawFrameReader::new(engine::fec::CODEC_H264, false);
    let mut commands = 0;
    let mut got = Vec::new();
    loop {
        let next_item = reader.next_item(&mut pipe);
        tokio::pin!(next_item);
        let item = loop {
            tokio::select! {
                item = &mut next_item => break item?,
                () = tokio::task::yield_now() => commands += 1,
            }
        };
        match item {
            Some(RawStreamItem::Video(codec, data)) => {
                assert_eq!(codec, engine::fec::CODEC_HEVC);
                got.push(data);
            }
            Some(RawStreamItem::Cursor(_)) => panic!("cursor inesperado"),
            None => break,
        }
    }
    writer.await?;
    assert!(commands > frames.len(), "comandos servidos: {commands}");
    assert!(got == frames);
    Ok(())
}

#[tokio::test]
async fn stalled_input_write_ends_the_channel_instead_of_misaligning_it() {
    let (mut channel, mut host) = tokio::io::duplex(40);
    let (tx, mut rx) = tokio::sync::mpsc::channel(4);
    for i in 0..3u8 {
        tx.send([i; 24]).await.unwrap();
    }
    // Nobody reads: the second packet stops at 16 of its 24 bytes and nothing may follow it.
    assert!(!write_ordered(&mut channel, &mut rx, Duration::from_millis(20)).await);
    drop(channel);
    let mut seen = Vec::new();
    host.read_to_end(&mut seen).await.unwrap();
    assert_eq!(seen, [vec![0; 24], vec![1; 16]].concat());
    // A channel that drains keeps going until every sender is gone.
    let (mut channel, mut host) = tokio::io::duplex(1024);
    drop(tx);
    assert!(write_ordered(&mut channel, &mut rx, INPUT_WRITE).await);
    drop(channel);
    seen.clear();
    host.read_to_end(&mut seen).await.unwrap();
    assert_eq!(seen, [2; 24]);
    assert!(interrupted(&InputStalled.into()));
}

#[test]
fn left_and_right_modifiers_are_held_separately() {
    let mut router = DesktopInputRouter::default();
    let t0 = Instant::now();
    let key = |action, scan| {
        let mut p = [0u8; 24];
        (p[4], p[5], p[6]) = (16, action, scan);
        p
    };
    for (left, right) in [(0x1d, 0x9d), (0x38, 0xb8)] {
        router.route(&key(1, left), t0);
        router.route(&key(1, right), t0);
        router.route(&key(0, right), t0);
        // The left key is still down, so the heartbeat keeps going.
        assert!(matches!(
            router.route(&key(3, 0), t0),
            DesktopRoute::Dispatch { .. }
        ));
        router.route(&key(0, left), t0);
        assert_eq!(router.route(&key(3, 0), t0), DesktopRoute::Ignore);
    }
}

#[cfg(all(test, unix))]
mod resume_tests {
    use super::*;
    use std::{cell::RefCell, process::Stdio, sync::Mutex};
    use tokio::process::{Child, Command};

    static WINDOWS: Mutex<Vec<(SocketAddr, String)>> = Mutex::new(Vec::new());

    /// The test's player: a script that takes what would be shown.
    pub fn fake_window(addr: SocketAddr) -> Option<Child> {
        let script = WINDOWS
            .lock()
            .unwrap()
            .iter()
            .find(|(at, _)| *at == addr)?
            .1
            .clone();
        Command::new("sh")
            .args(["-c", &script])
            .kill_on_drop(true)
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .ok()
    }

    struct Seen {
        c: Connection,
        tx: quinn::SendStream,
        rx: quinn::RecvStream,
        key: [u8; 32],
    }

    async fn next(ep: &Endpoint) -> Seen {
        let c = ep.accept().await.unwrap().await.unwrap();
        let (tx, mut rx) = c.accept_bi().await.unwrap();
        let mut hello = [0u8; 36];
        rx.read_exact(&mut hello).await.unwrap();
        let key = hello[4..].try_into().unwrap();
        Seen { c, tx, rx, key }
    }

    /// Accepts the session and sends one keyframe and one more frame.
    async fn play(seen: &mut Seen, codec: u8, names: [&str; 2]) {
        seen.tx.write_all(b"RFD1").await.unwrap();
        let mut start = [0u8];
        seen.rx.read_exact(&mut start).await.unwrap();
        assert_eq!(start, [2]);
        let mut sender = engine::fec::FrameSender::new(20);
        for (i, name) in names.into_iter().enumerate() {
            for shard in sender.encode_frame(codec, i == 0, name.as_bytes()) {
                seen.c.send_datagram(shard.into()).unwrap();
            }
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }

    fn shown(frames: &[&str]) -> Vec<u8> {
        let mut all = vec![engine::fec::CODEC_H264];
        for frame in frames {
            all.extend((frame.len() as u32).to_le_bytes());
            all.extend(frame.as_bytes());
        }
        all
    }

    #[tokio::test]
    async fn the_window_goes_on_after_the_network_drops() {
        let (ep, invite, key) = server("127.0.0.1:0".parse().unwrap()).unwrap();
        let addr = ep.local_addr().unwrap();
        let out = std::env::temp_dir().join(format!("stream-resume-{}", addr.port()));
        WINDOWS
            .lock()
            .unwrap()
            .push((addr, format!("cat >> '{}'", out.display())));
        let host = async {
            let mut first = next(&ep).await;
            assert_eq!(first.key, key);
            play(&mut first, engine::fec::CODEC_H264, ["one", "two"]).await;
            drop(first);
            // Still busy with the session that is gone.
            let mut second = next(&ep).await;
            second.tx.write_all(b"BSY0").await.unwrap();
            second.tx.finish().unwrap();
            let _ = second.tx.stopped().await;
            let mut third = next(&ep).await;
            assert_eq!(third.key, key);
            play(&mut third, engine::fec::CODEC_H264, ["three", "four"]).await;
            ep.close(0u32.into(), crate::leave::HOST);
            ep.wait_idle().await;
        };
        let told = RefCell::new(Vec::new());
        let client = stay_connected(addr, &invite, |line| {
            told.borrow_mut().push(line.to_owned())
        });
        let (_, result) = timeout(Duration::from_secs(10), async {
            tokio::join!(host, client)
        })
        .await
        .unwrap();
        assert_eq!(
            closed_by_host(&result.unwrap_err()),
            Some(crate::leave::HOST)
        );
        let told = told.into_inner();
        let from = told.iter().position(|line| line == "video-ready").unwrap();
        assert_eq!(told[from + 1], "reconnecting", "{told:?}");
        assert_eq!(told[from + 2], "reconnected", "{told:?}");
        assert!(told[from + 3].starts_with("error host-closed "), "{told:?}");
        assert_eq!(told.len(), from + 4, "{told:?}");
        let got = std::fs::read(&out).unwrap();
        let _ = std::fs::remove_file(&out);
        assert_eq!(got, shown(&["one", "two", "three", "four"]));
    }

    #[tokio::test]
    async fn closing_the_window_ends_the_attempts() {
        let (ep, invite, _) = server("127.0.0.1:0".parse().unwrap()).unwrap();
        let addr = ep.local_addr().unwrap();
        WINDOWS.lock().unwrap().push((
            addr,
            "cat > /dev/null & sleep 0.8; kill $!; exit 0".to_owned(),
        ));
        let host = async {
            let mut first = next(&ep).await;
            play(&mut first, engine::fec::CODEC_H264, ["one", "two"]).await;
            drop(first);
            // Nobody answers from here on.
            std::future::pending::<()>().await
        };
        let told = RefCell::new(Vec::new());
        let client = stay_connected(addr, &invite, |line| {
            told.borrow_mut().push(line.to_owned())
        });
        let ended = timeout(Duration::from_secs(3), async {
            tokio::select! {
                _ = host => unreachable!(),
                result = client => result,
            }
        });
        assert!(ended.await.unwrap().is_ok());
        let told = told.into_inner();
        assert_eq!(told[told.len() - 2..], ["reconnecting", "player-closed"]);
    }

    #[tokio::test]
    async fn a_session_that_never_showed_video_is_not_insisted_on() {
        let (ep, invite, _) = server("127.0.0.1:0".parse().unwrap()).unwrap();
        let addr = ep.local_addr().unwrap();
        let host = async {
            let mut only = next(&ep).await;
            only.tx.write_all(b"BSY0").await.unwrap();
            only.tx.finish().unwrap();
            let _ = only.tx.stopped().await;
        };
        let told = RefCell::new(Vec::new());
        let client = stay_connected(addr, &invite, |line| {
            told.borrow_mut().push(line.to_owned())
        });
        let (_, result) = timeout(Duration::from_secs(5), async { tokio::join!(host, client) })
            .await
            .unwrap();
        assert!(result.unwrap_err().to_string().starts_with("host-busy"));
        assert!(
            told.borrow()
                .iter()
                .any(|line| line.starts_with("error host-busy "))
        );
        assert!(!told.borrow().iter().any(|line| line == "reconnecting"));
    }

    #[test]
    fn only_a_lost_session_is_resumed() {
        let closed = |code: u32, why: &'static [u8]| -> anyhow::Error {
            quinn::ConnectionError::ApplicationClosed(quinn::ApplicationClose {
                error_code: code.into(),
                reason: why.into(),
            })
            .into()
        };
        assert!(resumable(&quinn::ConnectionError::TimedOut.into()));
        assert!(resumable(&closed(0, b"")));
        assert!(resumable(&closed(0, b"credentials changed")));
        assert!(resumable(&HostAway("x".into()).into()));
        assert!(!resumable(&closed(0, crate::leave::HOST)));
        assert!(!resumable(&closed(0, REPLACED)));
        assert!(!resumable(&quinn::ConnectionError::LocallyClosed.into()));
        assert!(!resumable(&AuthRevoked.into()));
        assert!(!resumable(&anyhow::anyhow!("player encerrado")));
        let pauses: Vec<_> = (0..5).map(|n| resume_pause(n).as_millis()).collect();
        assert_eq!(pauses, [250, 500, 1000, 2000, 2000]);
    }
}

#[test]
fn the_host_says_in_the_cursor_channel_that_it_knows_the_newer_clipboard() {
    let mut traits = [6, 96, 0, 3, 0, 3, 0, 1, 9];
    *traits_flags(&mut traits).unwrap() |= TRAITS_NEWER_CLIPBOARD;
    assert_eq!(traits, [6, 96, 0, 3, 0, 3, 0, 3, 9]);
    for other in [&mut [6, 96, 0, 3, 0, 3, 0][..], &mut [5; 8], &mut []] {
        assert!(traits_flags(other).is_none());
    }
}

#[tokio::test]
async fn a_slow_cursor_channel_ends_whole_and_stays_closed() {
    let (mut stream, mut peer) = tokio::io::duplex(64);
    let (queue, mut messages) = tokio::sync::mpsc::channel(CURSOR_QUEUE);
    queue.try_send(vec![2; 8]).unwrap();
    let writer = write_cursor(
        &mut stream,
        vec![1; 8],
        &mut messages,
        Duration::from_millis(20),
    );
    let mut got = [0; 28];
    let (wrote, read) = tokio::join!(
        async {
            drop(queue);
            writer.await
        },
        peer.read_exact(&mut got)
    );
    assert!(wrote && read.is_ok());
    assert_eq!(&got[..8], b"CUR1\x08\0\0\0");
    assert_eq!(&got[16..20], &[8, 0, 0, 0]);
    // Nobody reads: a large message runs out of time.
    let (_queue, mut messages) = tokio::sync::mpsc::channel(1);
    let limit = Duration::from_millis(20);
    assert!(!write_cursor(&mut stream, vec![3; 256], &mut messages, limit).await);

    let (queue, held) = tokio::sync::mpsc::channel(CURSOR_QUEUE);
    let mut feed = CursorFeed {
        queue: Some(queue),
        _writer: None,
    };
    for _ in 0..CURSOR_QUEUE {
        assert!(!feed.send(vec![1]));
    }
    assert!(feed.send(vec![1]));
    assert!(!feed.open() && !feed.send(vec![1]));
    drop(held);
}
