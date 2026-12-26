//! One bounded ring per device. Device discovery and recovery stay off the audio thread.
use super::{Backoff, Notice, Service, mix, output};
use anyhow::{Result, ensure};
use concurrent_queue::ConcurrentQueue;
use cpal::{
    BufferSize, Device, SampleFormat, SampleRate, Stream, StreamConfig, SupportedBufferSize,
    SupportedStreamConfig,
    traits::{DeviceTrait, StreamTrait},
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
        mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel},
    },
    time::{Duration, Instant},
};
type Block = [f32; 480];
const RATE: SampleRate = SampleRate(48_000);
/// 100 ms ring capacity (20 × 5 ms blocks) absorbs WAN bursts without hard overflows.
const CAPACITY: usize = 20;
/// Minimum prime target (15 ms) preserves ultra-low LAN latency on small callbacks.
const PRIME_MIN: usize = 3;
/// Maximum adaptive prime target (40 ms) under sustained jitter or large OS callbacks.
const PRIME_MAX: usize = 8;
/// ~1.33 ms micro fade-out/fade-in at 48 kHz eliminates clicks/pops on underruns.
const FADE_FRAMES: usize = 64;
/// Step adaptive jitter bonus back down after 10 s of clean playback without underruns. Internet
/// links repeat their late bursts every few seconds, so a shorter wait runs dry again each time.
const STABLE_DECAY_FRAMES: u64 = 48_000 * 10;
/// Blocks above the target that never get used for this long are only delay: trim one.
const HIGH_WATER_TRIM_FRAMES: u64 = 48_000;
const SPARE_BLOCKS: usize = 1;
const TRIM_COOLDOWN_FRAMES: u64 = 48_000 / 10;
/// Sound that comes back later than this was a pause or an outage, not jitter.
const LATE_FRAMES: u64 = 48_000 / 10;
/// 5 ms at 48 kHz asked of the device, so it does not pick a larger buffer on its own. ALSA divides it
/// into four periods, and the sound servers behind it do not keep up with less than 10 ms.
const DEVICE_FRAMES: u32 = if cfg!(target_os = "linux") { 480 } else { 240 };
/// 80 ms, for a sound server that works in very large steps.
const DEVICE_FRAMES_MAX: u32 = 3840;

/// Notices a device that keeps taking less sound than arrives. PipeWire and PulseAudio may work in
/// larger steps than the buffer asked of them, and then part of every step plays as silence.
struct Appetite {
    frames: u32,
    dropped: u64,
    /// Blocks lost lately, forgiven at two a second.
    hunger: u64,
    /// What piled up while the device was being opened says nothing about it.
    opening: bool,
}
impl Default for Appetite {
    fn default() -> Self {
        Self {
            frames: DEVICE_FRAMES,
            dropped: 0,
            hunger: 0,
            opening: true,
        }
    }
}
impl Appetite {
    /// Called once a second with the blocks that never played so far. 200 arrive in that time.
    /// Returns true when the device has to be opened again with a larger buffer.
    fn grew(&mut self, dropped: u64) -> bool {
        let lost = dropped.wrapping_sub(self.dropped);
        self.dropped = dropped;
        if std::mem::take(&mut self.opening) || self.frames >= DEVICE_FRAMES_MAX {
            return false;
        }
        // A single late burst from the network counts as ten at most, which is not enough.
        self.hunger = (self.hunger + lost.min(10)).saturating_sub(2);
        if self.hunger < 12 {
            return false;
        }
        (self.hunger, self.opening) = (0, true);
        self.frames *= 2;
        true
    }
}

#[derive(Default)]
struct Counters {
    rendered: AtomicU64,
    underruns: AtomicU64,
    longest: AtomicU64,
    starved: AtomicU64,
    overflow: AtomicU64,
    trimmed: AtomicU64,
    muted: AtomicBool,
    switches: AtomicU64,
    producer: Option<std::thread::Thread>,
    wide: Option<mix::Wide>,

    #[cfg(windows)]
    click_us: AtomicU64,
}
type Ring = Arc<ConcurrentQueue<Block>>;
struct Samples {
    ring: Ring,
    counters: Arc<Counters>,
    channels: usize,
    adaptive: bool,
    current_stereo: Block,
    current_wide: ([f32; mix::MAX], usize),
    current_is_wide: bool,
    frame_index: usize,
    primed: bool,
    jitter_bonus: usize,
    stable_frames: u64,
    high_water_frames: u64,
    trim_cooldown_frames: u64,
    /// Frames of silence since the queue ran dry, until the next block shows why.
    dry: Option<u64>,
    /// The next block is blended into the one after it, which drops 5 ms.
    trim: bool,
    last_frame: [f32; 8],
    fade_out_rem: usize,
    fade_in_pos: usize,
    need_fade_in: bool,
}
impl Samples {
    fn new(ring: Ring, counters: Arc<Counters>, channels: usize, adaptive: bool) -> Self {
        Self {
            ring,
            counters,
            channels,
            adaptive,
            current_stereo: [0.; 480],
            current_wide: ([0.; mix::MAX], 2),
            current_is_wide: false,
            frame_index: mix::FRAMES,
            primed: false,
            jitter_bonus: 0,
            stable_frames: 0,
            high_water_frames: 0,
            trim_cooldown_frames: 0,
            dry: None,
            trim: false,
            last_frame: [0.; 8],
            fade_out_rem: 0,
            fade_in_pos: FADE_FRAMES,
            need_fade_in: false,
        }
    }
    fn pending_blocks(&self) -> usize {
        self.ring.len() + self.counters.wide.as_ref().map_or(0, |w| w.len())
    }
    fn target_prime(&self, cb_frames: usize) -> usize {
        let cb_blocks = cb_frames.div_ceil(mix::FRAMES).max(1);
        if !self.adaptive {
            return cb_blocks.clamp(PRIME_MIN, CAPACITY);
        }
        // Keep 15 ms on small callbacks (<= 5 ms / LAN), and leave at least one full
        // block of headroom after a large callback (e.g. 512-frame CoreAudio = 10.67 ms).
        let base = if cb_frames <= mix::FRAMES {
            PRIME_MIN
        } else {
            (cb_blocks + 1).clamp(PRIME_MIN, PRIME_MAX)
        };
        // A callback longer than PRIME_MAX needs its whole length queued, as far as the ring goes.
        let least = cb_blocks.clamp(PRIME_MIN, CAPACITY);
        (base + self.jitter_bonus).clamp(least, PRIME_MAX.max(least))
    }
    fn pop_next(&mut self) -> bool {
        let found = self.take_next();
        if found && self.trim {
            self.blend_into_following();
        }
        found
    }
    /// Shortens the queue by one block without a step in the signal.
    fn blend_into_following(&mut self) {
        let fade = |a: f32, b: f32, frame: usize| {
            let gain = (frame + 1) as f32 / mix::FRAMES as f32;
            a + (b - a) * gain
        };
        if self.current_is_wide {
            let (data, channels) = &mut self.current_wide;
            if let Some(wide) = &self.counters.wide
                && let Ok((next, n)) = wide.pop()
            {
                for i in 0..mix::FRAMES * n {
                    // A layout change has no matching channels to blend.
                    data[i] = if n == *channels {
                        fade(data[i], next[i], i / n)
                    } else {
                        next[i]
                    };
                }
                *channels = n;
                self.trim = false;
            }
        } else if let Ok(next) = self.ring.pop() {
            for (i, (sample, next)) in self.current_stereo.iter_mut().zip(next).enumerate() {
                *sample = fade(*sample, next, i / 2);
            }
            self.trim = false;
        }
    }
    fn take_next(&mut self) -> bool {
        // Prefer the queue matching the currently playing layout first so stereo <-> surround
        // transitions preserve FIFO order without stranding blocks.
        if self.current_is_wide {
            if let Some(wide) = &self.counters.wide
                && let Ok(v) = wide.pop()
            {
                self.current_wide = v;
                self.current_is_wide = true;
                self.frame_index = 0;
                return true;
            }
            if let Ok(block) = self.ring.pop() {
                self.current_stereo = block;
                self.current_is_wide = false;
                self.frame_index = 0;
                return true;
            }
        } else {
            if let Ok(block) = self.ring.pop() {
                self.current_stereo = block;
                self.current_is_wide = false;
                self.frame_index = 0;
                return true;
            }
            if let Some(wide) = &self.counters.wide
                && let Ok(v) = wide.pop()
            {
                self.current_wide = v;
                self.current_is_wide = true;
                self.frame_index = 0;
                return true;
            }
        }
        false
    }
    fn render_silence_or_fade_out(&mut self, out: &mut [f32]) {
        let ch = self.channels;
        if self.fade_out_rem == 0 {
            out.fill(0.);
            return;
        }
        for dst in out.chunks_exact_mut(ch) {
            if self.fade_out_rem > 0 {
                self.fade_out_rem -= 1;
                let gain = self.fade_out_rem as f32 / FADE_FRAMES as f32;
                for (c, sample) in dst.iter_mut().enumerate() {
                    *sample = self.last_frame[c] * gain;
                }
            } else {
                dst.fill(0.);
            }
        }
        if self.fade_out_rem == 0 {
            self.last_frame = [0.; 8];
        }
    }
    fn fill(&mut self, out: &mut [f32]) {
        let ch = self.channels;
        let cb_frames = out.len() / ch;
        // Count interleaved frames, including silence, on the device clock.
        self.counters.rendered.fetch_add(cb_frames as u64, Relaxed);
        self.counters.longest.fetch_max(cb_frames as u64, Relaxed);
        if self.counters.muted.load(Relaxed) {
            self.primed = false;
            self.frame_index = mix::FRAMES;
            self.last_frame = [0.; 8];
            self.fade_out_rem = 0;
            self.need_fade_in = false;
            self.fade_in_pos = FADE_FRAMES;
            self.high_water_frames = 0;
            self.dry = None;
            self.trim = false;
            for _ in 0..CAPACITY {
                if self.ring.pop().is_err() {
                    break;
                }
            }
            if let Some(wide) = &self.counters.wide {
                for _ in 0..CAPACITY {
                    if wide.pop().is_err() {
                        break;
                    }
                }
            }
            out.fill(0.);
            return;
        }
        if let Some(silent) = self.dry.take() {
            if self.pending_blocks() == 0 {
                self.dry = Some(silent + cb_frames as u64);
            } else if silent < LATE_FRAMES {
                // Grow by as much as the sound was late, not one step per interruption.
                let late = (silent as usize / mix::FRAMES).max(1);
                self.jitter_bonus = (self.jitter_bonus + late).min(PRIME_MAX - PRIME_MIN);
                self.stable_frames = 0;
            }
        }
        let target = self.target_prime(cb_frames);
        if !self.primed {
            if self.pending_blocks() < target {
                self.render_silence_or_fade_out(out);
                return;
            }
            self.primed = true;
            self.fade_out_rem = 0;
            self.fade_in_pos = if self.need_fade_in { 0 } else { FADE_FRAMES };
            self.need_fade_in = false;
            self.high_water_frames = 0;
        }
        if self.adaptive {
            if self.trim_cooldown_frames > 0 {
                self.trim_cooldown_frames =
                    self.trim_cooldown_frames.saturating_sub(cb_frames as u64);
            }
            if self.pending_blocks() > target + SPARE_BLOCKS {
                self.high_water_frames += cb_frames as u64;
                if self.high_water_frames >= HIGH_WATER_TRIM_FRAMES
                    && self.trim_cooldown_frames == 0
                {
                    self.trim = true;
                    self.counters.trimmed.fetch_add(1, Relaxed);
                    self.trim_cooldown_frames = TRIM_COOLDOWN_FRAMES;
                }
            } else {
                self.high_water_frames = 0;
            }
        }
        let mut rendered_ok = true;
        let mut pos_frames = 0;
        while pos_frames < cb_frames {
            if self.frame_index == mix::FRAMES && !self.pop_next() {
                self.primed = false;
                rendered_ok = false;
                self.counters.underruns.fetch_add(1, Relaxed);
                let rem_frames = cb_frames - pos_frames;
                self.counters.starved.fetch_add(rem_frames as u64, Relaxed);
                if self.adaptive {
                    self.dry = Some(rem_frames as u64);
                    self.high_water_frames = 0;
                }
                let has_signal = self.last_frame[..ch].iter().any(|v| v.abs() > 1e-6);
                self.fade_out_rem = if has_signal { FADE_FRAMES } else { 0 };
                self.need_fade_in = true;
                self.render_silence_or_fade_out(&mut out[pos_frames * ch..]);
                break;
            }
            let avail = (mix::FRAMES - self.frame_index).min(cb_frames - pos_frames);
            if !self.current_is_wide && ch == 2 && self.fade_in_pos >= FADE_FRAMES {
                let src_start = self.frame_index * 2;
                let dst_start = pos_frames * 2;
                let n_samples = avail * 2;
                out[dst_start..dst_start + n_samples]
                    .copy_from_slice(&self.current_stereo[src_start..src_start + n_samples]);
                let last_src = (self.frame_index + avail - 1) * 2;
                self.last_frame[0] = self.current_stereo[last_src];
                self.last_frame[1] = self.current_stereo[last_src + 1];
                self.frame_index += avail;
                pos_frames += avail;
            } else {
                for _ in 0..avail {
                    let dst = &mut out[pos_frames * ch..(pos_frames + 1) * ch];
                    if self.current_is_wide {
                        let src_ch = self.current_wide.1;
                        let start = self.frame_index * src_ch;
                        mix::map(&self.current_wide.0[start..start + src_ch], dst);
                    } else {
                        let start = self.frame_index * 2;
                        mix::map(&self.current_stereo[start..start + 2], dst);
                    }
                    if self.fade_in_pos < FADE_FRAMES {
                        self.fade_in_pos += 1;
                        let gain = self.fade_in_pos as f32 / FADE_FRAMES as f32;
                        for sample in dst.iter_mut() {
                            *sample *= gain;
                        }
                    }
                    self.last_frame[..ch].copy_from_slice(dst);
                    self.frame_index += 1;
                    pos_frames += 1;
                }
            }
        }
        if rendered_ok && self.adaptive && self.jitter_bonus > 0 {
            self.stable_frames += cb_frames as u64;
            if self.stable_frames >= STABLE_DECAY_FRAMES {
                self.jitter_bonus -= 1;
                self.stable_frames = 0;
            }
        }
    }
}
struct Sink {
    stream: Stream,
    failed: Arc<AtomicBool>,
    name: Option<String>,
}
#[cfg(windows)]
fn qpc_us() -> u64 {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn QueryPerformanceFrequency(freq: *mut i64) -> i32;
        fn QueryPerformanceCounter(time: *mut i64) -> i32;
    }
    let (mut freq, mut time) = (0, 0);
    // SAFETY: both pointers refer to writable local LARGE_INTEGER storage.
    unsafe {
        QueryPerformanceFrequency(&mut freq);
        QueryPerformanceCounter(&mut time);
    }
    (time as f64 * 1e6 / freq as f64) as u64
}
/// ALSA offers 44.1 kHz first even where 48 kHz works, and then everything is resampled twice.
fn output_config(device: &Device) -> Result<SupportedStreamConfig> {
    let first = device.default_output_config()?;
    if !cfg!(target_os = "linux") || first.sample_rate() == RATE {
        return Ok(first);
    }
    let better = device.supported_output_configs()?.find_map(|range| {
        (range.channels() == first.channels() && range.sample_format() == first.sample_format())
            .then(|| range.try_with_sample_rate(RATE))
            .flatten()
    });
    Ok(better.unwrap_or(first))
}
fn open(
    device: Device,
    ring: Ring,
    counters: Arc<Counters>,
    diagnostic: bool,
    frames: u32,
) -> Result<Sink> {
    let name = device.name().ok();
    let cfg = output_config(&device)?;
    ensure!(
        (16000..=192000).contains(&cfg.sample_rate().0)
            && cfg.sample_format() == SampleFormat::F32
            && (cfg.channels() == 2 || (!diagnostic && cfg.channels() > 0)),
        "saída requer Float32 de 16 a 192 kHz com canais compatíveis"
    );
    let channels = usize::from(cfg.channels());
    let source_channels = if counters.wide.is_some() && matches!(channels, 6 | 8) {
        channels
    } else {
        2
    };
    let failed = Arc::new(AtomicBool::new(false));
    let rate = cfg.sample_rate().0;
    let build = |config: StreamConfig| {
        let mut samples =
            Samples::new(ring.clone(), counters.clone(), source_channels, !diagnostic);
        let signal = failed.clone();
        let counters = counters.clone();
        let mut converter = super::rate::Output::default();
        device.build_output_stream(
            &config,
            move |out: &mut [f32], info| {
                converter.render(out, channels, rate, source_channels, |out| {
                    samples.fill(out);
                });
                #[cfg(windows)]
                if diagnostic && let Some(i) = out.iter().position(|x| x.abs() > 0.002) {
                    let ts = info.timestamp();
                    let padding = ts.playback.duration_since(&ts.callback).unwrap_or_default();
                    let when = qpc_us()
                        + padding.as_micros() as u64
                        + (i / 2) as u64 * 1_000_000 / u64::from(rate);
                    let _ = counters
                        .click_us
                        .compare_exchange(0, when, Relaxed, Relaxed);
                }
                if let Some(producer) = counters.producer.as_ref() {
                    producer.unpark()
                }
                #[cfg(not(windows))]
                let _ = (diagnostic, info);
            },
            move |_| signal.store(true, Relaxed),
            None,
        )
    };
    let stream = match short_buffer(cfg.buffer_size(), frames) {
        Some(buffer_size) => build(StreamConfig {
            buffer_size,
            ..cfg.config()
        })
        .or_else(|_| build(cfg.config()))?,
        None => build(cfg.config())?,
    };
    Ok(Sink {
        stream,
        failed,
        name,
    })
}
fn short_buffer(supported: &SupportedBufferSize, frames: u32) -> Option<BufferSize> {
    match supported {
        SupportedBufferSize::Range { min, max } if (*min..=*max).contains(&frames) => {
            Some(BufferSize::Fixed(frames))
        }
        _ => None,
    }
}
enum Control {
    #[cfg(windows)]
    Select(String, SyncSender<Result<()>>),
}
pub struct Playback {
    ring: Ring,
    counters: Arc<Counters>,
    _control: SyncSender<Control>,
}
/// Opens the requested output, or replaces the current one when it failed or is no longer the one
/// requested. Returns whether it changed.
fn refresh(
    sink: &mut Option<Sink>,
    requested: Option<String>,
    backoff: &mut Backoff,
    prepare: impl Fn(Device) -> Result<Sink>,
) -> Result<bool> {
    let device = output(requested);
    let name = device.as_ref().ok().and_then(|d| d.name().ok());
    let working = sink.as_ref().filter(|s| !s.failed.load(Relaxed));
    if device.is_ok() && working.is_some_and(|s| s.name == name)
        || !backoff.ready(&name, Instant::now())
    {
        return Ok(false);
    }
    let opened = device.and_then(prepare).and_then(|next| {
        if let Some(old) = sink.as_ref() {
            let _ = old.stream.pause();
        }
        if let Err(e) = next.stream.play() {
            if let Some(old) = sink.as_ref() {
                let _ = old.stream.play();
            }
            return Err(e.into());
        }
        Ok(next)
    });
    match opened {
        Ok(next) => {
            *sink = Some(next);
            backoff.clear();
            Ok(true)
        }
        Err(e) => {
            backoff.failed(Instant::now());
            Err(e)
        }
    }
}
impl Playback {
    /// The receiver gets the result of the first attempt. Later ones happen on their own.
    pub fn start(target: Option<String>, notice: Notice) -> Result<(Self, Receiver<bool>)> {
        Self::create(target, false, notice)
    }
    fn create(
        mut target: Option<String>,
        diagnostic: bool,
        notice: Notice,
    ) -> Result<(Self, Receiver<bool>)> {
        let (send, ready) = sync_channel(1);
        let (control, commands) = sync_channel(1);
        let ring = Arc::new(ConcurrentQueue::bounded(CAPACITY));
        let counters = Arc::new(Counters {
            producer: diagnostic.then(std::thread::current),
            wide: (!diagnostic && super::enabled("STREAM_SURROUND"))
                .then(|| Arc::new(ConcurrentQueue::bounded(CAPACITY))),
            ..Counters::default()
        });
        let player = Self {
            ring: ring.clone(),
            counters: counters.clone(),
            _control: control,
        };
        std::thread::Builder::new()
            .name("audio-output".into())
            .spawn(move || {
                let mut appetite = Appetite::default();
                let mut sink: Option<Sink> = None;
                let mut backoff = Backoff::default();
                let mut opening = Some(send);
                let (mut requested, mut reply) = (target.clone(), None::<SyncSender<Result<()>>>);
                let (mut down, mut waiting) = (false, false);
                loop {
                    // Never redirect an explicitly named microphone return to the system default.
                    let change = refresh(&mut sink, requested.clone(), &mut backoff, |device| {
                        let (ring, counters) = (ring.clone(), counters.clone());
                        open(device, ring, counters, diagnostic, appetite.frames)
                    });
                    let lost = sink.as_ref().is_none_or(|s| s.failed.load(Relaxed));
                    match &change {
                        Ok(true) => {
                            target = requested;
                            if opening.is_none() {
                                counters.switches.fetch_add(1, Relaxed);
                                eprintln!("saída de áudio reaberta");
                            }
                            (down, waiting) = (false, false);
                        }
                        Ok(false) => {}
                        Err(e) => {
                            if !waiting && reply.is_none() {
                                eprintln!("aguardando saída compatível — {e:#}");
                                waiting = true;
                            }
                            if lost && !down {
                                down = true;
                                notice(Service::Output);
                            }
                        }
                    }
                    if let Some(tx) = reply.take() {
                        let _ = tx.send(change.map(|_| ()));
                    }
                    if let Some(tx) = opening.take() {
                        let _ = tx.send(!lost);
                    }
                    (requested, reply) = loop {
                        let next = commands.recv_timeout(Duration::from_secs(1));
                        let unused =
                            counters.overflow.load(Relaxed) + counters.trimmed.load(Relaxed);
                        if cfg!(target_os = "linux")
                            && sink.is_some()
                            && matches!(next, Err(RecvTimeoutError::Timeout))
                            && appetite.grew(unused)
                        {
                            eprintln!("audio_buffer_frames={}", appetite.frames);
                            sink = None;
                            break (target.clone(), None);
                        }
                        match next {
                            Err(RecvTimeoutError::Disconnected) => return,
                            // A named output is only looked up again after it fails.
                            Err(RecvTimeoutError::Timeout)
                                if target.is_some()
                                    && sink.as_ref().is_some_and(|s| !s.failed.load(Relaxed)) => {}
                            Err(RecvTimeoutError::Timeout) => break (target.clone(), None),
                            #[cfg(windows)]
                            Ok(Control::Select(name, tx)) => {
                                backoff.clear();
                                break (Some(name), Some(tx));
                            }
                        }
                    };
                }
            })?;
        Ok((player, ready))
    }
    pub fn mute(&self, state: bool) {
        self.counters.muted.store(state, Relaxed)
    }
    pub fn push_wide(&mut self, data: [f32; mix::MAX], n: usize) {
        if self.counters.muted.load(Relaxed) {
            return;
        }
        if n > 2
            && let Some(q) = &self.counters.wide
        {
            if let Ok(Some(_)) = q.force_push((data, n)) {
                self.counters.overflow.fetch_add(1, Relaxed);
            }
            return;
        }
        let mut stereo = [0.; 480];
        if n == 2 {
            stereo.copy_from_slice(&data[..480]);
        } else {
            for (i, dst) in stereo.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                *dst = mix::stereo(&data[i * n..(i + 1) * n]);
            }
        }
        self.push(stereo);
    }
    pub fn push(&mut self, data: Block) {
        if self.counters.muted.load(Relaxed) {
            return;
        }
        if let Ok(Some(_)) = self.ring.force_push(data) {
            self.counters.overflow.fetch_add(1, Relaxed);
        }
    }
    #[cfg(test)]
    pub(crate) fn test_playback(surround: bool) -> Self {
        Self::test_parts(surround).0
    }
    #[cfg(test)]
    pub(crate) fn test_playback_with_ring() -> (Self, Ring) {
        let (p, ring, _) = Self::test_parts(false);
        (p, ring)
    }
    #[cfg(test)]
    fn test_parts(surround: bool) -> (Self, Ring, Arc<Counters>) {
        let (control, _) = sync_channel(1);
        let ring = Arc::new(ConcurrentQueue::bounded(CAPACITY));
        let counters = Arc::new(Counters {
            wide: surround.then(|| Arc::new(ConcurrentQueue::bounded(CAPACITY))),
            ..Counters::default()
        });
        (
            Self {
                ring: ring.clone(),
                counters: counters.clone(),
                _control: control,
            },
            ring,
            counters,
        )
    }
    #[cfg(test)]
    pub(crate) fn pending_len(&self) -> usize {
        self.ring.len() + self.counters.wide.as_ref().map_or(0, |w| w.len())
    }
}
impl Drop for Playback {
    fn drop(&mut self) {
        let c = &self.counters;
        let pending = self.ring.len() + c.wide.as_ref().map_or(0, |w| w.len());
        eprintln!(
            "audio_frames={} underruns={} overflow_blocks={} output_changes={} pending_blocks={} longest_callback={} silent_frames={} trimmed_blocks={}",
            c.rendered.load(Relaxed),
            c.underruns.load(Relaxed),
            c.overflow.load(Relaxed),
            c.switches.load(Relaxed),
            pending,
            c.longest.load(Relaxed),
            c.starved.load(Relaxed),
            c.trimmed.load(Relaxed)
        );
    }
}
#[cfg(windows)]
#[path = "audio_probe.rs"]
mod audio_probe;
#[cfg(windows)]
pub use audio_probe::probe;

#[test]
fn stereo_across_callbacks_and_smooth_underflow() {
    let ring = Arc::new(ConcurrentQueue::bounded(CAPACITY));
    let counters = Arc::new(Counters::default());
    let mut s = Samples::new(ring.clone(), counters.clone(), 2, true);
    let stereo = std::array::from_fn(|i| if i % 2 == 0 { 1. } else { -1. });
    ring.push(stereo).unwrap();
    let mut buf = [2.; 6];
    s.fill(&mut buf);
    assert_eq!(buf, [0.; 6]);
    for _ in 1..PRIME_MIN {
        ring.push(stereo).unwrap();
    }
    // Consume all but 1 frame across 240-frame callbacks (keeps base prime at PRIME_MIN=3).
    s.fill(&mut [0.; 480]);
    s.fill(&mut [0.; 480]);
    s.fill(&mut [0.; 478]);
    // Next 3-frame callback renders 1 real frame then smoothly fades out over the 2 starved frames.
    s.fill(&mut buf);
    assert_eq!((buf[0], buf[1]), (1., -1.));
    assert!(buf[2] > 0.9 && buf[2] < 1.0);
    assert!(buf[4] > 0.9 && buf[4] < buf[2]);
    assert_eq!(buf[3], -buf[2]);
    assert_eq!(counters.underruns.load(Relaxed), 1);
    assert_eq!(counters.rendered.load(Relaxed), 725);
    // Adaptive prime bumped from 3 -> 4 after the underrun, so 3 blocks is not yet enough to re-prime.
    for _ in 0..PRIME_MIN {
        ring.push(stereo).unwrap();
    }
    // Drain the rest of the fade-out smoothly to exact zero.
    let mut tail = [9.; FADE_FRAMES * 2];
    s.fill(&mut tail);
    assert_eq!(tail[tail.len() - 2..], [0., 0.]);
    // Push the 4th block to satisfy adaptive prime=4; re-prime smoothly fades in from near 0 toward 1.
    ring.push(stereo).unwrap();
    let mut resume = [0.; FADE_FRAMES * 2];
    s.fill(&mut resume);
    assert!(resume[0] > 0. && resume[0] < 0.05);
    assert!((resume[resume.len() - 2] - 1.).abs() < 1e-5);
    assert!((resume[resume.len() - 1] + 1.).abs() < 1e-5);
}

#[test]
fn adaptive_prime_handles_512_frame_callbacks_and_decays_when_stable() {
    let ring = Arc::new(ConcurrentQueue::bounded(CAPACITY));
    let counters = Arc::new(Counters::default());
    let mut s = Samples::new(ring.clone(), counters.clone(), 2, true);
    // 512-frame callback (CoreAudio 10.67 ms): needs 4 blocks (20 ms) before priming so 1 callback leaves headroom.
    assert_eq!(s.target_prime(512), 4);
    for _ in 0..3 {
        ring.push([0.5; 480]).unwrap();
    }
    let mut out = [1.; 512 * 2];
    s.fill(&mut out);
    assert_eq!(out, [0.; 512 * 2]);
    assert_eq!(counters.longest.load(Relaxed), 512);
    ring.push([0.5; 480]).unwrap();
    s.fill(&mut out);
    assert_eq!(out[0], 0.5);
    assert_eq!(counters.underruns.load(Relaxed), 0);
    // Simulate underrun -> target bumps to 5, then 10s of clean playback decays back to 4.
    s.jitter_bonus = 1;
    assert_eq!(s.target_prime(512), 5);
    let callbacks = (STABLE_DECAY_FRAMES / 240) + 1;
    for _ in 0..callbacks {
        ring.push([0.25; 480]).unwrap();
        s.fill(&mut [0.; 480]);
    }
    assert_eq!(s.target_prime(512), 4);
}

#[test]
fn wide_path_tracks_longest_prime_and_keeps_stereo_compact() {
    let (mut p, ring, counters) = Playback::test_parts(true);
    // Stereo blocks must stay in the compact stereo ring, not inflate into `wide`.
    p.push([0.25; 480]);
    assert_eq!(ring.len(), 1);
    assert_eq!(counters.wide.as_ref().unwrap().len(), 0);
    assert_eq!(p.pending_len(), 1);
    let _ = ring.pop();

    // 5.1 surround blocks go into `wide`, update `longest`, and respect callback-aware prime.
    let mut s = Samples::new(ring, counters.clone(), 6, true);
    let mut wide_block = [0.; mix::MAX];
    for i in 0..mix::FRAMES {
        wide_block[i * 6 + 2] = 0.5;
    }
    for _ in 0..3 {
        p.push_wide(wide_block, 6);
    }
    assert_eq!(p.pending_len(), 3);
    // 512-frame 6-ch callback needs 4 blocks before priming.
    let mut out = [9.; 512 * 6];
    s.fill(&mut out);
    assert_eq!(out[2], 0.);
    assert_eq!(counters.longest.load(Relaxed), 512);
    p.push_wide(wide_block, 6);
    s.fill(&mut out);
    assert_eq!(out[2], 0.5);
    assert_eq!(counters.underruns.load(Relaxed), 0);
}

#[test]
fn callbacks_longer_than_the_jitter_target_play_without_panic() {
    for channels in [2, 6] {
        for frames in [1920, 1921, 2048, 4096, 9600] {
            for adaptive in [true, false] {
                let ring = Arc::new(ConcurrentQueue::bounded(CAPACITY));
                let counters = Arc::new(Counters::default());
                let mut s = Samples::new(ring.clone(), counters.clone(), channels, adaptive);
                let mut out = vec![9.; frames * channels];
                s.fill(&mut out);
                assert!(out.iter().all(|v| *v == 0.));
                for _ in 0..CAPACITY {
                    ring.push([0.5; 480]).unwrap();
                }
                s.fill(&mut out);
                let played = frames.min(CAPACITY * mix::FRAMES);
                assert_eq!(out[0], 0.5);
                assert_eq!(out[(played - 1) * channels], 0.5, "{frames}");
                // More than the ring holds: the rest fades out instead of failing.
                assert_eq!(
                    counters.underruns.load(Relaxed),
                    u64::from(frames > played),
                    "{frames}"
                );
            }
        }
    }
}

#[test]
fn overload_keeps_latest_audio() {
    let (control, _) = sync_channel(1);
    let mut p = Playback {
        ring: Arc::new(ConcurrentQueue::bounded(CAPACITY)),
        counters: Arc::default(),
        _control: control,
    };
    for i in 0..(CAPACITY + 4) {
        p.push([i as f32; 480])
    }
    assert_eq!(p.counters.overflow.load(Relaxed), 4);
    assert_eq!(p.ring.pop().unwrap()[0], 4.);
}

#[test]
fn mute_clears_partial_and_pending_blocks() {
    let ring = Arc::new(ConcurrentQueue::bounded(CAPACITY));
    let counters = Arc::new(Counters::default());
    let mut s = Samples::new(ring.clone(), counters.clone(), 2, true);
    for _ in 0..PRIME_MIN {
        ring.push([0.2; 480]).unwrap()
    }
    s.fill(&mut [0.; 20]);
    counters.muted.store(true, Relaxed);
    let mut out = [0.5; 24];
    s.fill(&mut out);
    assert_eq!(out, [0.; 24]);
    assert!(ring.is_empty());
    counters.muted.store(false, Relaxed);
    s.fill(&mut out);
    assert_eq!(out, [0.; 24]);
}

#[test]
fn a_quick_return_of_sound_adds_as_much_slack_as_it_was_late() {
    for (silent_callbacks, bonus) in [(0, 1), (1, 2), (8, PRIME_MAX - PRIME_MIN), (25, 0)] {
        let ring = Arc::new(ConcurrentQueue::bounded(CAPACITY));
        let mut s = Samples::new(ring.clone(), Arc::default(), 2, true);
        for _ in 0..PRIME_MIN {
            ring.push([0.5; 480]).unwrap();
        }
        // Three blocks play and the fourth callback finds nothing.
        for _ in 0..PRIME_MIN + 1 + silent_callbacks {
            s.fill(&mut [0.; 480]);
        }
        assert_eq!(s.jitter_bonus, 0);
        ring.push([0.5; 480]).unwrap();
        s.fill(&mut [0.; 480]);
        assert_eq!(s.jitter_bonus, bonus, "{silent_callbacks}");
    }
}

#[test]
fn trimming_the_backlog_blends_instead_of_jumping() {
    let ring = Arc::new(ConcurrentQueue::bounded(CAPACITY));
    let mut s = Samples::new(ring.clone(), Arc::default(), 2, true);
    // A slow ramp: any skipped audio shows as a step.
    let mut n = 0;
    let mut block = || {
        std::array::from_fn(|_| {
            n += 1;
            (n - 1) as f32 / 2.
        })
    };
    for _ in 0..PRIME_MIN + 6 {
        ring.push(block()).unwrap();
    }
    let mut out = [0.; 480];
    let (mut last, mut largest) = (None, 0_f32);
    // One second above the limit trims once.
    for _ in 0..210 {
        s.fill(&mut out);
        ring.push(block()).unwrap();
        for frame in out.as_chunks::<2>().0 {
            if let Some(last) = last.replace(frame[0]) {
                largest = largest.max((frame[0] - last).abs());
            }
        }
    }
    assert_eq!(ring.len(), PRIME_MIN + 6 - 1, "one block less");
    // The ramp rises 1 per frame. A jump over a block would be 241.
    assert!(largest <= 3., "{largest}");
}

#[test]
fn a_short_device_buffer_is_asked_only_when_supported() {
    let range = |min, max| SupportedBufferSize::Range { min, max };
    assert_eq!(
        short_buffer(&range(15, 4096), 240),
        Some(BufferSize::Fixed(240))
    );
    assert_eq!(short_buffer(&range(480, 4096), 240), None);
    assert_eq!(short_buffer(&SupportedBufferSize::Unknown, 240), None);
}

#[test]
fn a_device_that_falls_behind_gets_a_larger_buffer() {
    let mut appetite = Appetite::default();
    let first = appetite.frames;
    // What was lost before the device opened, clock drift and one late burst are not hunger.
    for dropped in [50, 51, 52, 72, 72, 73, 74, 75, 76] {
        assert!(!appetite.grew(dropped));
    }
    // Losses that last, even when they skip a second.
    let mut dropped = 76;
    let seconds = (1..)
        .find(|second| {
            dropped += if second % 3 == 0 { 0 } else { 8 };
            appetite.grew(dropped)
        })
        .unwrap();
    assert!((2..=5).contains(&seconds), "{seconds}");
    assert_eq!(appetite.frames, first * 2);
    assert!(!appetite.grew(dropped + 60), "lost while it opened again");
    for _ in 0..20 {
        dropped += 100;
        appetite.grew(dropped);
    }
    assert_eq!(appetite.frames, DEVICE_FRAMES_MAX);
}
