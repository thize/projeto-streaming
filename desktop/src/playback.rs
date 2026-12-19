//! One bounded ring per device. Device discovery and recovery stay off the audio thread.
use super::{mix, output};
use anyhow::{Result, ensure};
use concurrent_queue::ConcurrentQueue;
use cpal::{
    Device, SampleFormat, Stream,
    traits::{DeviceTrait, StreamTrait},
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
        mpsc::{RecvTimeoutError, SyncSender, sync_channel},
    },
    time::Duration,
};
type Block = [f32; 480];
const CAPACITY: usize = 6;
const PRIME: usize = 3;
#[derive(Default)]
struct Counters {
    rendered: AtomicU64,
    underruns: AtomicU64,
    longest: AtomicU64,
    starved: AtomicU64,
    overflow: AtomicU64,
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
    current: Block,
    offset: usize,
    primed: bool,
}
impl Samples {
    fn new(ring: Ring, counters: Arc<Counters>) -> Self {
        Self {
            ring,
            counters,
            current: [0.; 480],
            offset: 480,
            primed: false,
        }
    }
    fn fill(&mut self, mut out: &mut [f32]) {
        // Count interleaved stereo frames, including silence, on the device clock.
        self.counters
            .rendered
            .fetch_add((out.len() / 2) as u64, Relaxed);
        self.counters
            .longest
            .fetch_max((out.len() / 2) as u64, Relaxed);
        if self.counters.muted.load(Relaxed) {
            self.primed = false;
            self.offset = 480;
            for _ in 0..CAPACITY {
                if self.ring.pop().is_err() {
                    break;
                }
            }
            out.fill(0.);
            return;
        }
        if !self.primed {
            if self.ring.len() < PRIME.max(out.len().div_ceil(480)) {
                out.fill(0.);
                return;
            }
            self.primed = true;
        }
        while !out.is_empty() {
            if self.offset == 480 {
                let Ok(block) = self.ring.pop() else {
                    self.primed = false;
                    self.counters.underruns.fetch_add(1, Relaxed);
                    self.counters
                        .starved
                        .fetch_add((out.len() / 2) as u64, Relaxed);
                    out.fill(0.);
                    return;
                };
                self.current = block;
                self.offset = 0;
            }
            let n = out.len().min(480 - self.offset);
            out[..n].copy_from_slice(&self.current[self.offset..self.offset + n]);
            self.offset += n;
            out = &mut out[n..];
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
fn open(device: Device, ring: Ring, counters: Arc<Counters>, diagnostic: bool) -> Result<Sink> {
    let name = device.name().ok();
    let cfg = device.default_output_config()?;
    ensure!(
        (16000..=192000).contains(&cfg.sample_rate().0)
            && cfg.sample_format() == SampleFormat::F32
            && (cfg.channels() == 2 || (!diagnostic && matches!(cfg.channels(), 1 | 6 | 8))),
        "saída requer Float32 de 16 a 192 kHz com canais compatíveis"
    );
    let channels = usize::from(cfg.channels());
    let mut samples = Samples::new(ring, counters.clone());
    let mut block = ([0.; mix::MAX], 2usize);
    let mut index = mix::FRAMES;
    let mut ready = false;
    let failed = Arc::new(AtomicBool::new(false));
    let signal = failed.clone();
    let rate = cfg.sample_rate().0;
    let mut converter = super::rate::Output::default();
    let source_channels = if counters.wide.is_some() { channels } else { 2 };
    let stream = device.build_output_stream(
        &cfg.config(),
        move |out: &mut [f32], info| {
            converter.render(out, channels, rate, source_channels, |out| {
                if let Some(wide) = &counters.wide {
                    counters
                        .rendered
                        .fetch_add((out.len() / channels) as u64, Relaxed);
                    if counters.muted.load(Relaxed) {
                        ready = false;
                        index = mix::FRAMES;
                        for _ in 0..CAPACITY {
                            if wide.pop().is_err() {
                                break;
                            }
                        }
                        out.fill(0.);
                        return;
                    }
                    if !ready && wide.len() < PRIME {
                        out.fill(0.);
                        return;
                    }
                    ready = true;
                    for dst in out.chunks_exact_mut(channels) {
                        if index == mix::FRAMES {
                            match wide.pop() {
                                Ok(v) => {
                                    block = v;
                                    index = 0
                                }
                                Err(_) => {
                                    if ready {
                                        counters.underruns.fetch_add(1, Relaxed);
                                        ready = false;
                                    }
                                    counters.starved.fetch_add(1, Relaxed);
                                    dst.fill(0.);
                                    continue;
                                }
                            }
                        }

                        mix::map(&block.0[index * block.1..(index + 1) * block.1], dst);
                        index += 1;
                    }
                } else {
                    samples.fill(out);
                }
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
    )?;
    Ok(Sink {
        stream,
        failed,
        name,
    })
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
impl Playback {
    pub fn start(target: Option<String>) -> Result<Self> {
        Self::create(target, false)
    }
    fn create(mut target: Option<String>, diagnostic: bool) -> Result<Self> {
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
                let prepare = |d| open(d, ring.clone(), counters.clone(), diagnostic);
                let mut sink = match output(target.clone()).and_then(prepare).and_then(|s| {
                    s.stream.play()?;
                    Ok(s)
                }) {
                    Ok(s) => s,
                    Err(e) => {
                        let _ = send.send(Err(e));
                        return;
                    }
                };
                if send.send(Ok(())).is_err() {
                    return;
                }
                let mut reported = false;
                loop {
                    let (requested, reply): (Option<String>, Option<SyncSender<Result<()>>>) =
                        match commands.recv_timeout(Duration::from_secs(1)) {
                            Err(RecvTimeoutError::Disconnected) => return,
                            Err(RecvTimeoutError::Timeout) => {
                                if target.is_some() && !sink.failed.load(Relaxed) {
                                    continue;
                                }
                                (target.clone(), None)
                            }
                            #[cfg(windows)]
                            Ok(Control::Select(name, tx)) => (Some(name), Some(tx)),
                        };
                    // Never redirect an explicitly named microphone return to the system default.
                    let change = (|| -> Result<()> {
                        let d = output(requested.clone())?;
                        if !sink.failed.load(Relaxed) && sink.name == d.name().ok() {
                            return Ok(());
                        }
                        let next = prepare(d)?;
                        let _ = sink.stream.pause();
                        if let Err(e) = next.stream.play() {
                            let _ = sink.stream.play();
                            return Err(e.into());
                        }
                        sink = next;
                        target = requested;
                        counters.switches.fetch_add(1, Relaxed);
                        eprintln!("saída de áudio reaberta");
                        Ok(())
                    })();
                    if let Some(tx) = reply {
                        let _ = tx.send(change);
                    } else if let Err(e) = change {
                        if !reported {
                            eprintln!("aguardando saída compatível — {e}");
                            reported = true
                        }
                    } else {
                        reported = false
                    }
                }
            })?;
        ready.recv_timeout(Duration::from_secs(5))??;
        Ok(player)
    }
    pub fn mute(&self, state: bool) {
        self.counters.muted.store(state, Relaxed)
    }
    pub fn push_wide(&mut self, data: [f32; mix::MAX], n: usize) {
        if let Some(q) = &self.counters.wide {
            if let Ok(Some(_)) = q.force_push((data, n)) {
                self.counters.overflow.fetch_add(1, Relaxed);
            }
        } else {
            let mut stereo = [0.; 480];
            for (i, dst) in stereo.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                *dst = mix::stereo(&data[i * n..(i + 1) * n]);
            }
            self.push(stereo)
        }
    }
    pub fn push(&mut self, data: Block) {
        if self.counters.wide.is_some() {
            let mut buf = [0.; mix::MAX];
            buf[..480].copy_from_slice(&data);
            self.push_wide(buf, 2);
            return;
        }
        if self.counters.muted.load(Relaxed) {
            return;
        }
        if let Ok(Some(_)) = self.ring.force_push(data) {
            self.counters.overflow.fetch_add(1, Relaxed);
        }
    }
}
impl Drop for Playback {
    fn drop(&mut self) {
        let c = &self.counters;
        eprintln!(
            "audio_frames={} underruns={} overflow_blocks={} output_changes={} pending_blocks={} longest_callback={} silent_frames={}",
            c.rendered.load(Relaxed),
            c.underruns.load(Relaxed),
            c.overflow.load(Relaxed),
            c.switches.load(Relaxed),
            self.ring.len(),
            c.longest.load(Relaxed),
            c.starved.load(Relaxed)
        );
    }
}
#[cfg(windows)]
#[path = "audio_probe.rs"]
mod audio_probe;
#[cfg(windows)]
pub use audio_probe::probe;

#[test]
fn stereo_across_callbacks_and_underflow() {
    let ring = Arc::new(ConcurrentQueue::bounded(CAPACITY));
    let counters = Arc::new(Counters::default());
    let mut s = Samples::new(ring.clone(), counters.clone());
    let stereo = std::array::from_fn(|i| if i % 2 == 0 { 1. } else { -1. });
    ring.push(stereo).unwrap();
    let mut buf = [2.; 6];
    s.fill(&mut buf);
    assert_eq!(buf, [0.; 6]);
    for _ in 1..PRIME {
        ring.push(stereo).unwrap()
    }
    s.fill(&mut [0.; 480 * PRIME - 2]);
    s.fill(&mut buf);
    assert_eq!(buf, [1., -1., 0., 0., 0., 0.]);
    assert_eq!(counters.underruns.load(Relaxed), 1);
    assert_eq!(counters.rendered.load(Relaxed), 725);
    for _ in 0..PRIME {
        ring.push(stereo).unwrap()
    }
    s.fill(&mut buf);
    assert_eq!(buf, [1., -1., 1., -1., 1., -1.]);
}
#[test]
fn overload_keeps_latest_audio() {
    let (control, _) = sync_channel(1);
    let mut p = Playback {
        ring: Arc::new(ConcurrentQueue::bounded(CAPACITY)),
        counters: Arc::default(),
        _control: control,
    };
    for i in 0..10 {
        p.push([i as f32; 480])
    }
    assert_eq!(p.counters.overflow.load(Relaxed), 4);
    assert_eq!(p.ring.pop().unwrap()[0], 4.);
}

#[test]
fn mute_clears_partial_and_pending_blocks() {
    let ring = Arc::new(ConcurrentQueue::bounded(CAPACITY));
    let counters = Arc::new(Counters::default());
    let mut s = Samples::new(ring.clone(), counters.clone());
    for _ in 0..PRIME {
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
