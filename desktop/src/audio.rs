//! Canal independente de áudio. Cada datagrama contém 240 amostras por canal.
use anyhow::{Context, Result, ensure};
use concurrent_queue::ConcurrentQueue;
use cpal::{
    Device, SampleFormat, Stream,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use opus::{Application, Channels, Decoder, Encoder};
use quinn::Connection;
use std::{
    env,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed},
        mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use stream_access::sequence::{Arrival, Sequence};
#[derive(Clone)]
pub enum Route {
    Direct(Connection),
    Group(Arc<std::sync::RwLock<Vec<Connection>>>),
}
impl Route {
    pub fn send_datagram(&self, data: bytes::Bytes) -> Result<()> {
        match self {
            Self::Direct(c) => c.send_datagram(data)?,
            Self::Group(peers) => {
                if let Ok(destinations) = peers.try_read() {
                    for c in destinations.iter() {
                        let _ = c.send_datagram(data.clone());
                    }
                }
            }
        }
        Ok(())
    }
}
#[path = "mix.rs"]
pub(crate) mod mix;
#[path = "playback.rs"]
pub(crate) mod playback;
#[path = "rate.rs"]
mod rate;
const SAMPLES: usize = 240;
/// Bounded SPSC queue between real-time cpal capture callback and Opus encode/send thread.
const ENCODE_QUEUE_CAP: usize = 24;
/// Bounded queue between QUIC datagram receive loop and Opus decode/playback thread.
const RX_QUEUE_CAP: usize = 64;

/// The three sound services are optional: one that stops never touches the others or the video.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    Capture,
    Microphone,
    /// Not a failure: the microphone reported as stopped works again.
    MicrophoneBack,
    Output,
}
/// Called once each time a service stops working, and when a lost microphone comes back.
pub type Notice = Arc<dyn Fn(Service) + Send + Sync>;
/// Lines read by the host panel.
pub fn host_event(service: Service) -> &'static str {
    match service {
        Service::Capture => "sound-capture-unavailable",
        _ => "audio-unavailable",
    }
}
/// Status words read by the client window.
pub fn client_event(service: Service) -> &'static str {
    match service {
        Service::Microphone => "mic-unavailable",
        Service::MicrophoneBack => "mic-back",
        _ => "audio-unavailable",
    }
}
/// How long a session waits for the sound devices before going on without knowing the result.
const OPENING: Duration = Duration::from_secs(2);
/// Time between two looks at the capture device.
const LOOK: Duration = Duration::from_secs(1);
/// A microphone that stops calling for this long is gone: on macOS cpal says nothing when that
/// happens to the default device.
const QUIET: Duration = Duration::from_millis(1500);
/// A Bluetooth headset may take seconds to change profile before its first call.
const FIRST: Duration = Duration::from_secs(8);

/// Waits 1, 2, 4 up to 30 s between attempts on the same device. Another device is tried at once.
#[derive(Default)]
struct Backoff {
    device: Option<String>,
    wait: Duration,
    next: Option<Instant>,
}
impl Backoff {
    fn ready(&mut self, device: &Option<String>, now: Instant) -> bool {
        if self.device != *device {
            *self = Self {
                device: device.clone(),
                ..Self::default()
            };
        }
        self.next.is_none_or(|at| now >= at)
    }
    fn failed(&mut self, now: Instant) {
        self.wait = (self.wait * 2).clamp(Duration::from_secs(1), Duration::from_secs(30));
        self.next = Some(now + self.wait);
    }
    fn clear(&mut self) {
        *self = Self::default();
    }
}

/// Microphone switch shared by the player input, the capture callback and the sender. The count
/// grows at every change and is odd while muted, so voice recorded before a change never matches it
/// again, even if the person turns the microphone back on right away.
#[derive(Clone, Default)]
pub struct Mute(Arc<AtomicU64>);
impl Mute {
    pub fn set(&self, muted: bool) {
        let _ = self.0.fetch_update(Relaxed, Relaxed, |turn| {
            ((turn & 1 == 1) != muted).then_some(turn + 1)
        });
    }
    fn turn(&self) -> u64 {
        self.0.load(Relaxed)
    }
    /// Voice recorded during `turn` may still be sent.
    fn allows(&self, turn: u64) -> bool {
        turn & 1 == 0 && self.turn() == turn
    }
}

/// Totals of the sound that arrived, read by the per-second metrics.
#[derive(Default)]
pub struct Reception {
    pub received: AtomicU64,
    pub lost: AtomicU64,
    pub late: AtomicU64,
}

fn enabled(key: &str) -> bool {
    env::var(key).as_deref() == Ok("1")
}
fn channels(mono: bool) -> Channels {
    if mono {
        Channels::Mono
    } else {
        Channels::Stereo
    }
}
pub fn outputs() -> Result<()> {
    let mut names: Vec<_> = cpal::default_host()
        .output_devices()?
        .filter_map(|d| d.name().ok())
        .collect();
    names.sort();
    let list: Vec<_> = names
        .iter()
        .filter(|n| !n.is_empty() && names.iter().filter(|s| s == n).count() == 1)
        .collect();
    println!("{}", serde_json::to_string(&list)?);
    Ok(())
}
fn output(name: Option<String>) -> Result<Device> {
    let host = cpal::default_host();
    if let Some(name) = name {
        let mut matches = host
            .output_devices()?
            .filter(|d| d.name().ok().as_ref() == Some(&name));
        let device = matches.next().context("saída de áudio não encontrada")?;
        ensure!(matches.next().is_none(), "nome de saída de áudio ambíguo");
        return Ok(device);
    }
    host.default_output_device().context("sem saída padrão")
}

/// Where sound is recorded from.
enum Input {
    Device(Device),
    /// The system sound of a Linux Host.
    #[cfg(target_os = "linux")]
    Monitor(String),
}
impl Input {
    fn name(&self) -> Option<String> {
        match self {
            Self::Device(device) => device.name().ok(),
            #[cfg(target_os = "linux")]
            Self::Monitor(name) => Some(name.clone()),
        }
    }
}

struct CaptureStream {
    stream: Option<Stream>,
    #[cfg(target_os = "linux")]
    monitor: Option<crate::linux_audio::Monitor>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}
impl Drop for CaptureStream {
    fn drop(&mut self) {
        // Stop cpal callbacks first so no further blocks are enqueued, then join the encoder thread.
        if let Some(stream) = self.stream.take()
            && cfg!(target_os = "macos")
        {
            // A device opened by name is referenced by its own disconnect listener in cpal: after
            // the drop alone it would go on recording.
            let _ = stream.pause();
        }
        #[cfg(target_os = "linux")]
        self.monitor.take();
        self.stop.store(true, Relaxed);
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}

struct Recording {
    mute: Mute,
    _stop: SyncSender<()>,
}
#[cfg(not(target_os = "linux"))]
fn system_sound() -> Result<Input> {
    ensure!(cfg!(windows), "loopback só no Windows");
    output(None).map(Input::Device)
}
#[cfg(target_os = "linux")]
fn system_sound() -> Result<Input> {
    crate::linux_audio::default_monitor().map(Input::Monitor)
}
/// `chosen` is the device the person was already using. It is never replaced by another one.
fn microphone_device(chosen: Option<&str>) -> Result<Device> {
    let host = cpal::default_host();
    let Some(name) = chosen else {
        return host.default_input_device().context("sem microfone");
    };
    let mut matches = host
        .input_devices()?
        .filter(|d| d.name().is_ok_and(|n| n == name));
    let device = matches
        .next()
        .context("o microfone em uso foi desconectado")?;
    ensure!(matches.next().is_none(), "nome de microfone ambíguo");
    Ok(device)
}
/// What the callbacks of one open device tell the thread that looks after it.
struct Pulse {
    start: Instant,
    /// Milliseconds from `start` to the last call, plus one. Zero while there was none.
    last: AtomicU64,
    failed: Arc<AtomicBool>,
}
impl Pulse {
    fn new(start: Instant) -> Self {
        Self {
            start,
            last: AtomicU64::new(0),
            failed: Arc::default(),
        }
    }
    /// Runs on the audio thread, for every call: a muted or silent microphone keeps beating.
    fn beat(&self, now: Instant) {
        let ms = now.saturating_duration_since(self.start).as_millis() as u64;
        self.last.store(ms + 1, Relaxed);
    }
    fn last(&self) -> Option<Instant> {
        let ms = self.last.load(Relaxed).checked_sub(1)?;
        Some(self.start + Duration::from_millis(ms))
    }
}
/// No call since the last one, the opening or the end of a machine sleep, whichever is latest.
fn quiet(last: Option<Instant>, since: Instant, now: Instant) -> bool {
    let (from, limit) = last.map_or((since, FIRST), |at| (at.max(since), QUIET));
    now.saturating_duration_since(from) >= limit
}
/// On macOS the audio unit of a device that disappears moves to the default input by itself and
/// goes on calling, now with the sound of another microphone. Only the dead device tells.
fn exists(input: &Input) -> bool {
    !cfg!(target_os = "macos") || input.name().is_some()
}
/// Monotonic time that also runs while the machine sleeps. On macOS `Instant` stops meanwhile.
fn sleepless() -> Duration {
    #[cfg(target_os = "macos")]
    {
        let mut now = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC_RAW, &mut now) };
        Duration::new(now.tv_sec as u64, now.tv_nsec as u32)
    }
    #[cfg(not(target_os = "macos"))]
    {
        static START: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);
        START.elapsed()
    }
}

struct Live<S, D> {
    _stream: S,
    device: D,
    name: Option<String>,
    pulse: Arc<Pulse>,
    since: Instant,
}
/// Keeps one capture device open. `S` is the open stream and `D` the device.
struct Keeper<S, D> {
    mic: bool,
    chosen: Option<String>,
    backoff: Backoff,
    down: bool,
    live: Option<Live<S, D>>,
}
impl<S, D> Keeper<S, D> {
    fn new(mic: bool) -> Self {
        Self {
            mic,
            chosen: None,
            backoff: Backoff::default(),
            down: false,
            live: None,
        }
    }
    fn label(&self) -> &'static str {
        if self.mic {
            "microfone"
        } else {
            "captura de som"
        }
    }
    /// The attempt that ends here failed. Only the first one in a row is reported.
    fn failed(&mut self, now: Instant, error: &str) -> Option<Service> {
        self.backoff.failed(now);
        if std::mem::replace(&mut self.down, true) {
            return None;
        }
        eprintln!("{} indisponível — {error}", self.label());
        Some(if self.mic {
            Service::Microphone
        } else {
            Service::Capture
        })
    }
    /// One look, repeated every second: opens the device again if it was lost. `slept` tells that
    /// the machine slept since the last look. Returns what the person should know.
    fn look(
        &mut self,
        clock: impl Fn() -> Instant,
        slept: bool,
        exists: impl FnOnce(&D) -> bool,
        find: impl FnOnce(Option<&str>) -> Result<(D, Option<String>)>,
        open: impl FnOnce(&D, Arc<Pulse>) -> Result<S>,
    ) -> Option<Service> {
        let now = clock();
        let mut told = None;
        let mut lost = true;
        if let Some(live) = &mut self.live {
            if slept {
                live.since = now;
            }
            let last = live.pulse.last();
            lost = live.pulse.failed.load(Relaxed);
            // The sound of the computer is different: no calls while nothing plays.
            if self.mic {
                let gone = !exists(&live.device);
                if !lost && (gone || quiet(last, live.since, now)) {
                    eprintln!("microfone parou de responder");
                    lost = true;
                }
                // A device that is gone may be back already under another id: look for it now.
                if lost && !gone && last.is_none() {
                    self.live = None;
                    told = self.failed(now, "o aparelho abriu, mas não manda som");
                } else if !lost && last.is_some() {
                    self.backoff.clear();
                    if std::mem::take(&mut self.down) {
                        eprintln!("microfone de volta");
                        told = Some(Service::MicrophoneBack);
                    }
                }
            }
        }
        if !lost && self.mic {
            return told;
        }
        let device = find(self.chosen.as_deref());
        let name = device.as_ref().ok().and_then(|(_, name)| name.clone());
        let keep =
            !lost && (device.is_err() || self.live.as_ref().is_some_and(|live| live.name == name));
        if keep || !self.backoff.ready(&name, now) {
            return told;
        }
        drop(self.live.take());
        let pulse = Arc::new(Pulse::new(clock()));
        match device.and_then(|(device, _)| Ok((open(&device, pulse.clone())?, device))) {
            Ok((stream, device)) => {
                // A microphone is only back once it calls.
                if !self.mic {
                    if std::mem::take(&mut self.down) {
                        eprintln!("{} de volta", self.label());
                    }
                    self.backoff.clear();
                }
                self.chosen = Some(name.clone().unwrap_or_default());
                self.live = Some(Live {
                    _stream: stream,
                    device,
                    name,
                    pulse,
                    since: clock(),
                });
                told
            }
            Err(e) => told.or(self.failed(clock(), &format!("{e:#}"))),
        }
    }
}
impl Recording {
    /// The receiver gets the result of the first attempt.
    fn start(
        c: Route,
        mic: bool,
        mix: (bool, Option<mix::Reference>),
        notice: Notice,
    ) -> Result<(Self, Receiver<bool>)> {
        let (tx, rx) = sync_channel(1);
        let (stop, quit) = sync_channel(1);
        let mute = Mute::default();
        let state = mute.clone();
        std::thread::Builder::new()
            .name("audio-capture".into())
            .spawn(move || {
                let seq = Arc::new(AtomicU32::new(0));
                let mut opening = Some(tx);
                let mut keeper = Keeper::new(mic);
                let mut slept = false;
                loop {
                    let told = keeper.look(
                        Instant::now,
                        slept,
                        exists,
                        |chosen| {
                            let input = if mic {
                                microphone_device(chosen).map(Input::Device)
                            } else {
                                system_sound()
                            }?;
                            let name = input.name();
                            Ok((input, name))
                        },
                        |input, pulse| {
                            record(
                                c.clone(),
                                mic,
                                input,
                                seq.clone(),
                                state.clone(),
                                pulse,
                                mix.clone(),
                            )
                        },
                    );
                    if let Some(service) = told {
                        notice(service);
                    }
                    if let Some(tx) = opening.take() {
                        let _ = tx.send(!keeper.down);
                    }
                    // Trying again is only for a microphone the person was already using.
                    if mic && keeper.chosen.is_none() {
                        return;
                    }
                    let before = sleepless();
                    if !matches!(quit.recv_timeout(LOOK), Err(RecvTimeoutError::Timeout)) {
                        return;
                    }
                    // Much later than asked: silence is only counted from here on.
                    slept = sleepless().saturating_sub(before) >= LOOK + LOOK / 2;
                }
            })?;
        Ok((Self { mute, _stop: stop }, rx))
    }
}
impl Drop for Recording {
    fn drop(&mut self) {
        self.mute.set(true);
    }
}

/// A block and the turn of the microphone switch in which it was recorded.
type Recorded = (u64, [f32; 480]);
enum EncodeQueue {
    Pcm(Arc<ConcurrentQueue<Option<Recorded>>>),
    Wide(Arc<ConcurrentQueue<Option<[f32; mix::MAX]>>>),
}

fn record(
    c: Route,
    mic: bool,
    input: &Input,
    sequence: Arc<AtomicU32>,
    mute: Mute,
    pulse: Arc<Pulse>,
    mix: (bool, Option<mix::Reference>),
) -> Result<CaptureStream> {
    // Channels, rate and, for a device, what opens it.
    let (n, rate, device) = match input {
        Input::Device(device) => {
            let cfg = if mic {
                device.default_input_config()?
            } else {
                device.default_output_config()?
            };
            let (n, rate) = (cfg.channels() as usize, cfg.sample_rate().0);
            ensure!(
                (16000..=192000).contains(&rate)
                    && cfg.sample_format() == SampleFormat::F32
                    && n > 0,
                "entrada requer Float32 de 16 a 192 kHz"
            );
            (n, rate, Some((device, cfg.config())))
        }
        #[cfg(target_os = "linux")]
        Input::Monitor(_) => (2, 48000, None),
    };
    // Only the channels with a known position are read from an unusual device.
    let used = if mic {
        1
    } else if n > 8 {
        2
    } else {
        n
    };
    let mut enc = if mic {
        let mut enc = Encoder::new(48000, Channels::Mono, Application::LowDelay)?;
        let _ = enc.set_packet_loss_perc(mix::EXPECTED_LOSS);
        enc
    } else {
        mix::stereo_encoder()?
    };
    let mut ms = if !mic && mix.0 && matches!(n, 6 | 8) {
        Some(mix::encoder(n)?)
    } else {
        None
    };
    let count = if mic {
        1
    } else if ms.is_some() {
        n
    } else {
        2
    };
    let kind = match count {
        1 => 3,
        6 => 13,
        8 => 14,
        _ => 2,
    };
    let mut voice = mix::Voice::new(mix.1);
    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = stop.clone();
    let queue = if ms.is_some() {
        EncodeQueue::Wide(Arc::new(ConcurrentQueue::bounded(ENCODE_QUEUE_CAP)))
    } else {
        EncodeQueue::Pcm(Arc::new(ConcurrentQueue::bounded(ENCODE_QUEUE_CAP)))
    };
    let cb_queue = match &queue {
        EncodeQueue::Pcm(q) => EncodeQueue::Pcm(q.clone()),
        EncodeQueue::Wide(q) => EncodeQueue::Wide(q.clone()),
    };

    let gate = mute.clone();
    // Keep AEC, Opus encoding, and Quinn datagram locking off the real-time cpal thread.
    let worker = std::thread::Builder::new()
        .name("audio-encode".into())
        .spawn(move || {
            let mut buf = [0u8; 1100];
            let sample_len = SAMPLES * count;
            loop {
                let mut processed = false;
                match &queue {
                    EncodeQueue::Pcm(q) => {
                        while let Ok(job) = q.pop() {
                            processed = true;
                            let Some((turn, mut pcm)) = job else {
                                let _ = enc.reset_state();
                                continue;
                            };
                            if !gate.allows(turn) {
                                continue;
                            }
                            if mic {
                                voice.process(&mut pcm[..sample_len]);
                            }
                            if let Ok(len) = enc.encode_float(&pcm[..sample_len], &mut buf[5..])
                                && gate.allows(turn)
                            {
                                // Numbered only now: what stays here is not a loss for the other side.
                                let seq = sequence.fetch_add(1, Relaxed);
                                buf[..4].copy_from_slice(&seq.to_be_bytes());
                                buf[4] = kind;
                                let _ =
                                    c.send_datagram(bytes::Bytes::copy_from_slice(&buf[..len + 5]));
                            }
                        }
                    }
                    EncodeQueue::Wide(q) => {
                        while let Ok(job) = q.pop() {
                            processed = true;
                            let Some(pcm) = job else {
                                if let Some(ref mut multi) = ms {
                                    let _ = multi.reset_state();
                                }
                                continue;
                            };
                            let seq = sequence.fetch_add(1, Relaxed);
                            buf[..4].copy_from_slice(&seq.to_be_bytes());
                            buf[4] = kind;
                            if let Some(ref mut multi) = ms
                                && let Ok(len) =
                                    multi.encode_float(&pcm[..sample_len], &mut buf[5..])
                            {
                                let _ =
                                    c.send_datagram(bytes::Bytes::copy_from_slice(&buf[..len + 5]));
                            }
                        }
                    }
                }
                if worker_stop.load(Relaxed) {
                    break;
                }
                if !processed {
                    std::thread::park_timeout(Duration::from_millis(25));
                }
            }
        })?;
    let wake = worker.thread().clone();
    let mut handle = CaptureStream {
        stream: None,
        #[cfg(target_os = "linux")]
        monitor: None,
        stop,
        worker: Some(worker),
    };

    let mut pcm_buf = [0.; 480];
    let mut wide_buf = [0.; mix::MAX];
    let mut pos = 0;
    let mut turn = mute.turn();
    let mut converter = rate::Clock::default();
    let calls = pulse.clone();
    let mut feed = move |data: &[f32]| {
        if mic {
            calls.beat(Instant::now());
        }
        let now = mute.turn();
        if now != turn {
            // This block still holds sound from before the change.
            turn = now;
            pos = 0;
            converter = rate::Clock::default();
            match &cb_queue {
                EncodeQueue::Pcm(q) => {
                    let _ = q.force_push(None);
                }
                EncodeQueue::Wide(q) => {
                    let _ = q.force_push(None);
                }
            }
            wake.unpark();
            return;
        }
        if !mute.allows(turn) {
            return;
        }
        for frame in data.chunks_exact(n) {
            converter.push(&frame[..used], rate, 48000, |f| match &cb_queue {
                EncodeQueue::Pcm(q) => {
                    if mic {
                        pcm_buf[pos] = f[0];
                    } else {
                        mix::map(f, &mut pcm_buf[pos..pos + count]);
                    }
                    pos += count;
                    if pos == SAMPLES * count {
                        let _ = q.force_push(Some((turn, pcm_buf)));
                        wake.unpark();
                        pos = 0;
                    }
                }
                EncodeQueue::Wide(q) => {
                    mix::map(f, &mut wide_buf[pos..pos + count]);
                    pos += count;
                    if pos == SAMPLES * count {
                        let _ = q.force_push(Some(wide_buf));
                        wake.unpark();
                        pos = 0;
                    }
                }
            });
        }
    };
    #[cfg(target_os = "linux")]
    if let Input::Monitor(name) = input {
        handle.monitor = Some(crate::linux_audio::Monitor::start(
            name,
            feed,
            pulse.failed.clone(),
        )?);
        return Ok(handle);
    }
    let (device, config) = device.context("sem dispositivo de entrada")?;
    let s = device.build_input_stream(
        &config,
        move |data: &[f32], _| feed(data),
        move |_| pulse.failed.store(true, Relaxed),
        None,
    )?;
    s.play()?;
    handle.stream = Some(s);
    Ok(handle)
}

struct DecoderState {
    play: playback::Playback,
    dec: Decoder,
    mono: bool,
    order: Sequence,
    counts: Arc<Reception>,
    last_mute: Option<u32>,
    surround: Option<(usize, opus::MSDecoder)>,
    reference: Option<mix::Reference>,
}
impl DecoderState {
    fn push_wide_with_ref(
        play: &mut playback::Playback,
        reference: &Option<mix::Reference>,
        wide: [f32; mix::MAX],
        channels: usize,
    ) {
        if let Some(q) = reference {
            let _ = q.force_push(std::array::from_fn(|i| {
                let [l, r] = mix::stereo(&wide[i * channels..(i + 1) * channels]);
                (l + r) * 0.5
            }));
        }
        play.push_wide(wide, channels);
    }
    fn push_stereo_with_ref(
        play: &mut playback::Playback,
        reference: &Option<mix::Reference>,
        data: [f32; 480],
    ) {
        if let Some(q) = reference {
            let _ = q.force_push(std::array::from_fn(|i| {
                (data[2 * i] + data[2 * i + 1]) * 0.5
            }));
        }
        play.push(data);
    }
    fn receive(&mut self, p: &[u8]) {
        if self.mono && matches!(p.len(), 18 | 24) && p[4] == 10 {
            let seq = u32::from_be_bytes(p[..4].try_into().unwrap());
            if self
                .last_mute
                .is_none_or(|old| seq.wrapping_sub(old) as i32 > 0)
            {
                self.last_mute = Some(seq);
                self.play.mute(p[17] != 0);
            }
            return;
        }
        if p.len() < 6
            || p.len() > 1100
            || (if self.mono {
                p[4] != 3
            } else {
                !matches!(p[4], 2 | 13 | 14)
            })
        {
            return;
        }
        let arrival = self
            .order
            .accept(u32::from_be_bytes(p[..4].try_into().unwrap()));
        self.counts.received.store(self.order.received, Relaxed);
        self.counts.lost.store(self.order.lost, Relaxed);
        self.counts.late.store(self.order.late, Relaxed);
        // Hide up to 10 ms with sound extrapolated by the decoder; after more than that, start clean.
        let (conceal, reset) = match arrival {
            Arrival::Late => return,
            Arrival::Next(missing @ 0..=2) => (missing, false),
            Arrival::Next(_) | Arrival::Restart => (0, true),
        };
        if p[4] >= 13 {
            let channels = if p[4] == 13 { 6 } else { 8 };
            let switched = self.surround.as_ref().is_none_or(|(n, _)| *n != channels);
            if switched {
                self.surround = mix::decoder(channels).ok().map(|d| (channels, d));
            }
            let Some((_, dec)) = &mut self.surround else {
                return;
            };
            let mut wide = [0.; mix::MAX];
            let slice_len = channels * SAMPLES;
            if !switched {
                if reset {
                    let _ = dec.reset_state();
                }
                for _ in 0..conceal {
                    if matches!(
                        dec.decode_float(&[], &mut wide[..slice_len], false),
                        Ok(SAMPLES)
                    ) {
                        Self::push_wide_with_ref(&mut self.play, &self.reference, wide, channels);
                    }
                }
            }
            if matches!(
                dec.decode_float(&p[5..], &mut wide[..slice_len], false),
                Ok(SAMPLES)
            ) {
                Self::push_wide_with_ref(&mut self.play, &self.reference, wide, channels);
            }
            return;
        }
        let mut data = [0.; 480];
        // Never synthesize microphone input.
        if !self.mono {
            if reset {
                let _ = self.dec.reset_state();
            }
            for _ in 0..conceal {
                if matches!(self.dec.decode_float(&[], &mut data, false), Ok(SAMPLES)) {
                    Self::push_stereo_with_ref(&mut self.play, &self.reference, data);
                }
            }
        }
        if matches!(
            self.dec.decode_float(&p[5..], &mut data, false),
            Ok(SAMPLES)
        ) {
            if self.mono {
                for i in (0..SAMPLES).rev() {
                    data[2 * i] = data[i];
                    data[2 * i + 1] = data[i];
                }
            }
            Self::push_stereo_with_ref(&mut self.play, &self.reference, data);
        }
    }
}

impl Drop for DecoderState {
    fn drop(&mut self) {
        let order = &self.order;
        eprintln!(
            "audio_packets={} audio_lost={} audio_late={} audio_loss_pct={:.2}",
            order.received,
            order.lost,
            order.late,
            order.loss()
        );
    }
}

struct AudioRx {
    queue: Arc<ConcurrentQueue<bytes::Bytes>>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    wake: std::thread::Thread,
}
impl AudioRx {
    fn spawn(mut state: DecoderState) -> Result<Self> {
        let queue = Arc::new(ConcurrentQueue::<bytes::Bytes>::bounded(RX_QUEUE_CAP));
        let stop = Arc::new(AtomicBool::new(false));
        let q = queue.clone();
        let s = stop.clone();
        let worker = std::thread::Builder::new()
            .name("audio-rx".into())
            .spawn(move || {
                loop {
                    let mut drained = false;
                    while let Ok(pkt) = q.pop() {
                        drained = true;
                        state.receive(&pkt);
                    }
                    if s.load(Relaxed) {
                        break;
                    }
                    if !drained {
                        std::thread::park_timeout(Duration::from_millis(25));
                    }
                }
            })?;
        let wake = worker.thread().clone();
        Ok(Self {
            queue,
            stop,
            worker: Some(worker),
            wake,
        })
    }
    fn push(&self, pkt: bytes::Bytes) {
        let _ = self.queue.force_push(pkt);
        self.wake.unpark();
    }
}
impl Drop for AudioRx {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        self.wake.unpark();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub struct Audio {
    recording: Option<Recording>,
    rx: Option<AudioRx>,
    mono: bool,
    counts: Arc<Reception>,
    microphone: bool,
    output: bool,
    #[cfg_attr(not(windows), allow(dead_code))]
    capturing: bool,
}
impl Audio {
    /// Never fails: what cannot be opened is reported and left out.
    pub fn start(
        c: Route,
        host: bool,
        allow: bool,
        microphone: bool,
        surround: bool,
        notice: Notice,
    ) -> Self {
        let deadline = Instant::now() + OPENING;
        let counts = Arc::new(Reception::default());
        let reference = (!host && microphone && enabled("STREAM_AEC"))
            .then(|| Arc::new(ConcurrentQueue::bounded(36)));
        let report = |service, error: anyhow::Error| {
            eprintln!("som indisponível — {error:#}");
            notice(service);
        };
        let record = allow
            && !(host && cfg!(target_os = "macos"))
            && (host || microphone)
            && enabled(if host {
                "STREAM_LOOPBACK"
            } else {
                "STREAM_MIC"
            });
        let recording = record
            .then(|| Recording::start(c, !host, (surround, reference.clone()), notice.clone()))
            .and_then(|started| {
                started
                    .map_err(|e| {
                        report(
                            if host {
                                Service::Capture
                            } else {
                                Service::Microphone
                            },
                            e,
                        )
                    })
                    .ok()
            });
        let destination = if host && microphone {
            env::var("STREAM_MIC_RETURN").ok()
        } else {
            None
        };
        let listen = allow
            && if host {
                destination.is_some()
            } else {
                enabled("STREAM_LISTEN")
            };
        let output = listen
            .then(|| -> Result<_> {
                let (play, opened) = playback::Playback::start(destination, notice.clone())?;
                let rx = AudioRx::spawn(DecoderState {
                    play,
                    dec: Decoder::new(48000, channels(host))?,
                    mono: host,
                    order: Sequence::default(),
                    counts: counts.clone(),
                    last_mute: None,
                    surround: None,
                    reference,
                })?;
                Ok((rx, opened))
            })
            .and_then(|started| started.map_err(|e| report(Service::Output, e)).ok());
        // A device still opening at the deadline reports by itself later.
        let opened = |result: &Receiver<bool>| {
            !matches!(
                result.recv_timeout(deadline.saturating_duration_since(Instant::now())),
                Ok(false) | Err(RecvTimeoutError::Disconnected)
            )
        };
        let recorded = recording.as_ref().is_some_and(|(_, r)| opened(r));
        let played = output.as_ref().is_some_and(|(_, r)| opened(r));
        if recorded {
            eprintln!(
                "{}",
                if host {
                    "ÁUDIO DO SISTEMA ATIVO"
                } else {
                    "MICROFONE ATIVO • Ctrl+C para desligar"
                }
            );
        }
        Self {
            recording: recording.map(|(r, _)| r),
            rx: output.map(|(rx, _)| rx),
            mono: host,
            counts,
            microphone: !host && recorded,
            capturing: host && recorded,
            output: played,
        }
    }
    /// The microphone of this computer is being recorded.
    pub fn microphone(&self) -> bool {
        self.microphone
    }
    /// The sound this computer plays is going to the viewer.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn capturing(&self) -> bool {
        self.capturing
    }
    /// The sound output of this computer opened.
    pub fn output(&self) -> bool {
        self.output
    }
    pub fn mute_switch(&self) -> Option<Mute> {
        (!self.mono)
            .then_some(self.recording.as_ref())
            .flatten()
            .map(|r| r.mute.clone())
    }
    pub fn reception(&self) -> Arc<Reception> {
        self.counts.clone()
    }
    pub fn receive_bytes(&self, p: bytes::Bytes) {
        let Some(rx) = &self.rx else { return };
        let relevant = if self.mono {
            (p.len() >= 6 && p.len() <= 1100 && p[4] == 3)
                || (matches!(p.len(), 18 | 24) && p[4] == 10)
        } else {
            p.len() >= 6 && p.len() <= 1100 && matches!(p[4], 2 | 13 | 14)
        };
        if relevant {
            rx.push(p);
        }
    }
    #[allow(dead_code)]
    pub fn receive(&mut self, p: &[u8]) {
        self.receive_bytes(bytes::Bytes::copy_from_slice(p));
    }
}

#[test]
fn opus_roundtrip() {
    for ch in [Channels::Mono, Channels::Stereo] {
        let mut encoder = Encoder::new(48000, ch, Application::LowDelay).unwrap();
        let mut decoder = Decoder::new(48000, ch).unwrap();
        let mut encoded = [0; 1100];
        let size = encoder
            .encode_float(&vec![0.15; 240 * ch as usize], &mut encoded)
            .unwrap();
        assert_eq!(
            decoder
                .decode_float(&encoded[..size], &mut [0.; 480], false)
                .unwrap(),
            240
        )
    }
}

#[test]
fn a_lost_packet_is_concealed_and_counted() {
    // Low delay Opus carries no copy of the previous packet: the gap is filled by extrapolation.
    let mut encoder = Encoder::new(48000, Channels::Stereo, Application::LowDelay).unwrap();
    let (play, ring) = playback::Playback::test_playback_with_ring();
    let counts = Arc::new(Reception::default());
    let mut state = DecoderState {
        play,
        dec: Decoder::new(48000, Channels::Stereo).unwrap(),
        mono: false,
        order: Sequence::default(),
        counts: counts.clone(),
        last_mute: None,
        surround: None,
        reference: None,
    };
    let packets: Vec<Vec<u8>> = (0..12u32)
        .map(|seq| {
            let pcm: [f32; 480] =
                std::array::from_fn(|i| ((seq as usize * 240 + i / 2) as f32 * 0.05).sin() * 0.25);
            let mut buf = vec![0u8; 1100];
            buf[..4].copy_from_slice(&seq.to_be_bytes());
            buf[4] = 2;
            let len = encoder.encode_float(&pcm, &mut buf[5..]).unwrap();
            buf.truncate(len + 5);
            buf
        })
        .collect();
    for (seq, packet) in packets.iter().enumerate() {
        if seq != 8 {
            state.receive(packet);
        }
    }
    state.receive(&packets[8]);
    assert_eq!(ring.len(), 12);
    let blocks: Vec<_> = std::iter::from_fn(|| ring.pop().ok()).collect();
    assert!(blocks[8].iter().any(|v| v.abs() > 0.05));
    let read = |v: &AtomicU64| v.load(Relaxed);
    assert_eq!(
        (
            read(&counts.received),
            read(&counts.lost),
            read(&counts.late)
        ),
        (11, 1, 1)
    );
}

#[test]
fn muting_discards_voice_already_queued() {
    let mute = Mute::default();
    let before = mute.turn();
    assert!(mute.allows(before));
    mute.set(false);
    assert_eq!(mute.turn(), before);
    mute.set(true);
    assert!(!mute.allows(before) && !mute.allows(mute.turn()));
    mute.set(true);
    mute.set(false);
    // Back on at once: new voice goes out, the one from before does not.
    assert!(mute.allows(mute.turn()));
    assert!(!mute.allows(before));
}

#[test]
fn attempts_slow_down_and_start_over_on_another_device() {
    let mut wait = Backoff::default();
    let (none, desk) = (None, Some("Mesa".to_owned()));
    let mut now = Instant::now();
    assert!(wait.ready(&none, now));
    for secs in [1, 2, 4, 8, 16, 30, 30] {
        wait.failed(now);
        now += Duration::from_secs(secs);
        assert!(!wait.ready(&none, now - Duration::from_millis(1)));
        assert!(wait.ready(&none, now));
    }
    wait.failed(now);
    assert!(wait.ready(&desk, now));
    wait.failed(now);
    assert!(wait.ready(&desk, now + Duration::from_secs(1)));
}

#[test]
fn only_missing_calls_count_as_a_quiet_microphone() {
    let opened = Instant::now();
    let at = |ms| opened + Duration::from_millis(ms);
    // A muted or silent microphone keeps calling: what the samples hold is never looked at.
    assert!(!quiet(Some(at(9_990)), opened, at(10_000)));
    assert!(!quiet(Some(at(8_501)), opened, at(10_000)));
    assert!(quiet(Some(at(8_500)), opened, at(10_000)));
    // Opened and never called: a slow headset gets longer.
    assert!(!quiet(None, opened, at(7_999)));
    assert!(quiet(None, opened, at(8_000)));
    // The machine slept for an hour and the loop resumed at `woke`: the hour does not count.
    let woke = 3_601_000;
    assert!(!quiet(Some(at(1_000)), at(woke), at(woke + 1_499)));
    assert!(quiet(Some(at(1_000)), at(woke), at(woke + 1_500)));
    assert!(!quiet(Some(at(woke + 900)), at(woke), at(woke + 2_000)));
    assert!(!quiet(None, at(woke), at(woke + 7_999)));
    assert!(quiet(None, at(woke), at(woke + 8_000)));

    let pulse = Pulse::new(opened);
    assert_eq!(pulse.last(), None);
    pulse.beat(opened);
    assert_eq!(pulse.last(), Some(opened));
    pulse.beat(at(20));
    assert_eq!(pulse.last(), Some(at(20)));
    let before = sleepless();
    std::thread::sleep(Duration::from_millis(5));
    assert!((5..1_000).contains(&(sleepless() - before).as_millis()));
}

/// A microphone that exists only here, looked at once per second of a clock moved by hand.
#[cfg(test)]
struct Desk {
    now: Instant,
    keeper: Keeper<(), u32>,
    /// The device present now. It gets another id every time it is plugged in.
    plugged: Option<u32>,
    calling: bool,
    /// As on macOS: without the device the calls go on, with the sound of another one.
    moves: bool,
    opened: usize,
    asked: Vec<Option<String>>,
}
#[cfg(test)]
impl Desk {
    fn new() -> Self {
        let mut desk = Self {
            now: Instant::now(),
            keeper: Keeper::new(true),
            plugged: Some(1),
            calling: true,
            moves: false,
            opened: 0,
            asked: Vec::new(),
        };
        assert_eq!(desk.look(false), None);
        assert_eq!((desk.opened, desk.keeper.down), (1, false));
        desk
    }
    fn look(&mut self, slept: bool) -> Option<Service> {
        let (now, plugged, moves) = (self.now, self.plugged, self.moves);
        self.keeper.look(
            || now,
            slept,
            |id| !moves || plugged == Some(*id),
            |chosen| {
                self.asked.push(chosen.map(str::to_owned));
                Ok((plugged.context("desconectado")?, Some("Fone".into())))
            },
            |_, _| {
                self.opened += 1;
                Ok(())
            },
        )
    }
    /// One second goes by, with the device calling until its end if it works.
    fn second(&mut self) -> Option<Service> {
        self.now += LOOK;
        if self.calling
            && (self.moves || self.plugged.is_some())
            && let Some(live) = &self.keeper.live
        {
            live.pulse.beat(self.now);
        }
        self.look(false)
    }
}

#[test]
fn an_unplugged_microphone_is_reported_once_and_comes_back_by_name() {
    let mut desk = Desk::new();
    for _ in 0..60 {
        assert_eq!(desk.second(), None);
    }
    assert_eq!((desk.opened, desk.asked.len()), (1, 1));
    // Unplugged without any warning from the system: the calls stop.
    desk.plugged = None;
    assert_eq!(desk.second(), None);
    assert_eq!(desk.second(), Some(Service::Microphone));
    for _ in 0..120 {
        assert_eq!(desk.second(), None);
    }
    assert!(desk.keeper.live.is_none() && desk.opened == 1);
    // Plugged in again: opened at the next look, announced once it calls.
    desk.plugged = Some(2);
    assert_eq!(desk.second(), None);
    assert_eq!(desk.opened, 2);
    assert_eq!(desk.second(), Some(Service::MicrophoneBack));
    for _ in 0..60 {
        assert_eq!(desk.second(), None);
    }
    assert_eq!(desk.opened, 2);
    assert_eq!(desk.asked[0], None);
    assert!(
        desk.asked[1..]
            .iter()
            .all(|name| name.as_deref() == Some("Fone"))
    );
}

#[test]
fn a_stalled_microphone_is_opened_again_without_bothering_the_person() {
    let mut desk = Desk::new();
    assert_eq!(desk.second(), None);
    desk.calling = false;
    assert_eq!(desk.second(), None);
    assert_eq!((desk.second(), desk.opened), (None, 2));
    desk.calling = true;
    for _ in 0..10 {
        assert_eq!(desk.second(), None);
    }
    assert_eq!(desk.opened, 2);
    // The same when the system does tell.
    let pulse = desk.keeper.live.as_ref().unwrap().pulse.clone();
    pulse.failed.store(true, Relaxed);
    assert_eq!((desk.second(), desk.opened), (None, 3));
    assert_eq!(desk.second(), None);
}

#[test]
fn a_microphone_that_opens_and_never_calls_is_lost_and_tried_less_often() {
    let mut desk = Desk::new();
    desk.calling = false;
    for _ in 1..8 {
        assert_eq!(desk.second(), None);
    }
    assert_eq!(desk.second(), Some(Service::Microphone));
    let mut tries = Vec::new();
    for second in 1..=70 {
        let before = desk.opened;
        assert_eq!(desk.second(), None);
        if desk.opened > before {
            tries.push(second);
        }
    }
    // Eight seconds to give up on each one, then a wait of 1, 2, 4, 8 and 16 s.
    assert_eq!(tries, [1, 11, 23, 39, 63]);
    desk.calling = true;
    assert_eq!(desk.second(), Some(Service::MicrophoneBack));
}

#[test]
fn a_slow_headset_may_take_seconds_until_its_first_call() {
    let mut desk = Desk::new();
    desk.calling = false;
    for _ in 1..4 {
        assert_eq!(desk.second(), None);
    }
    desk.calling = true;
    for _ in 0..10 {
        assert_eq!(desk.second(), None);
    }
    assert_eq!((desk.opened, desk.keeper.down), (1, false));
    // From the first call on, silence is short again.
    desk.calling = false;
    assert_eq!(desk.second(), None);
    assert_eq!((desk.second(), desk.opened), (None, 2));
}

#[test]
fn calls_from_another_microphone_do_not_hide_that_the_chosen_one_is_gone() {
    let mut desk = Desk::new();
    desk.moves = true;
    assert_eq!(desk.second(), None);
    desk.plugged = None;
    assert_eq!(desk.second(), Some(Service::Microphone));
    assert!(desk.keeper.live.is_none());
    for _ in 0..60 {
        assert_eq!(desk.second(), None);
    }
    assert_eq!(desk.opened, 1);
    desk.plugged = Some(2);
    assert_eq!((desk.second(), desk.opened), (None, 2));
    assert_eq!(desk.second(), Some(Service::MicrophoneBack));
    // Reconnected between two looks: same name, another id, nothing to tell.
    desk.plugged = Some(3);
    assert_eq!((desk.second(), desk.opened), (None, 3));
    // Once more before the first call of the new one.
    desk.calling = false;
    desk.plugged = Some(4);
    assert_eq!((desk.second(), desk.opened), (None, 4));
    desk.calling = true;
    for _ in 0..10 {
        assert_eq!(desk.second(), None);
    }
    assert_eq!((desk.opened, desk.keeper.down), (4, false));
    assert!(
        desk.asked[1..]
            .iter()
            .all(|name| name.as_deref() == Some("Fone"))
    );
}

#[test]
fn waking_up_gives_the_microphone_time_to_call_again() {
    let mut desk = Desk::new();
    assert_eq!(desk.second(), None);
    // Asleep for an hour. The calls come back 1.4 s after the machine does.
    desk.now += Duration::from_secs(3600);
    assert_eq!(desk.look(true), None);
    desk.calling = false;
    assert_eq!(desk.second(), None);
    desk.calling = true;
    assert_eq!(desk.second(), None);
    assert_eq!((desk.opened, desk.keeper.down), (1, false));
    // This time they do not come back.
    desk.now += Duration::from_secs(3600);
    assert_eq!(desk.look(true), None);
    desk.plugged = None;
    assert_eq!(desk.second(), None);
    assert_eq!(desk.second(), Some(Service::Microphone));
}

#[test]
fn sound_that_cannot_open_is_reported_and_the_session_goes_on() {
    let (tx, rx) = sync_channel(4);
    let notice: Notice = Arc::new(move |service| tx.send(service).unwrap());
    let (play, opened) =
        playback::Playback::start(Some("saída que não existe".into()), notice).unwrap();
    assert_eq!(opened.recv_timeout(Duration::from_secs(20)), Ok(false));
    assert_eq!(rx.try_recv(), Ok(Service::Output));
    drop(play);
}

#[test]
fn surround_receive_conceals_short_gaps() {
    for (ch, kind) in [(6usize, 13u8), (8usize, 14u8)] {
        let mut enc = mix::encoder(ch).unwrap();
        let play = playback::Playback::test_playback(true);
        let mut state = DecoderState {
            play,
            dec: Decoder::new(48000, Channels::Stereo).unwrap(),
            mono: false,
            order: Sequence::default(),
            counts: Arc::default(),
            last_mute: None,
            surround: None,
            reference: None,
        };
        let make_pkt = |enc: &mut opus::MSEncoder, seq: u32| -> Vec<u8> {
            let mut pcm = [0.0f32; mix::MAX];
            for i in 0..SAMPLES {
                let t = (seq as usize * SAMPLES + i) as f32 * 0.07;
                pcm[i * ch] = t.sin() * 0.25;
                pcm[i * ch + 2] = (t * 1.5).cos() * 0.2;
            }
            let mut buf = vec![0u8; 1100];
            buf[..4].copy_from_slice(&seq.to_be_bytes());
            buf[4] = kind;
            let len = enc
                .encode_float(&pcm[..ch * SAMPLES], &mut buf[5..])
                .unwrap();
            buf.truncate(len + 5);
            buf
        };
        // Seq 0 arrives normally -> 1 block queued.
        let p0 = make_pkt(&mut enc, 0);
        state.receive(&p0);
        assert_eq!(state.play.pending_len(), 1);
        // Seq 1 dropped, Seq 2 arrives -> 1 concealed + 1 decoded = 3 total.
        let _p1 = make_pkt(&mut enc, 1);
        let p2 = make_pkt(&mut enc, 2);
        state.receive(&p2);
        assert_eq!(state.play.pending_len(), 3);
        // Seq 3 & 4 dropped, Seq 5 arrives -> 2 concealed + 1 decoded = 6 total.
        let _p3 = make_pkt(&mut enc, 3);
        let _p4 = make_pkt(&mut enc, 4);
        let p5 = make_pkt(&mut enc, 5);
        state.receive(&p5);
        assert_eq!(state.play.pending_len(), 6);
        // Large gap (seq 10) resets decoder without synthesizing 4 frames -> +1 = 7 total.
        let p10 = make_pkt(&mut enc, 10);
        state.receive(&p10);
        assert_eq!(state.play.pending_len(), 7);
    }
}

#[test]
fn audio_rx_worker_decodes_asynchronously_and_joins_cleanly() {
    let (play, ring) = playback::Playback::test_playback_with_ring();
    let mut enc = Encoder::new(48000, Channels::Stereo, Application::LowDelay).unwrap();
    let pcm = [0.1f32; 480];
    let make_pkt = |enc: &mut Encoder, seq: u32| -> bytes::Bytes {
        let mut buf = vec![0u8; 1100];
        buf[..4].copy_from_slice(&seq.to_be_bytes());
        buf[4] = 2;
        let len = enc.encode_float(&pcm, &mut buf[5..]).unwrap();
        buf.truncate(len + 5);
        bytes::Bytes::from(buf)
    };
    let rx = AudioRx::spawn(DecoderState {
        play,
        dec: Decoder::new(48000, Channels::Stereo).unwrap(),
        mono: false,
        order: Sequence::default(),
        counts: Arc::default(),
        last_mute: None,
        surround: None,
        reference: None,
    })
    .unwrap();
    rx.push(make_pkt(&mut enc, 0));
    rx.push(make_pkt(&mut enc, 1));
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while ring.len() < 2 && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(ring.len(), 2);
    drop(rx);
}
