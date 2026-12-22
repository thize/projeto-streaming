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
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
        mpsc::{RecvTimeoutError, SyncSender, sync_channel},
    },
    thread::JoinHandle,
    time::Duration,
};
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
mod mix;
#[path = "playback.rs"]
pub(crate) mod playback;
#[path = "rate.rs"]
mod rate;
const SAMPLES: usize = 240;
/// Bounded SPSC queue between real-time cpal capture callback and Opus encode/send thread.
const ENCODE_QUEUE_CAP: usize = 24;
/// Bounded queue between QUIC datagram receive loop and Opus decode/playback thread.
const RX_QUEUE_CAP: usize = 64;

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

struct CaptureStream {
    stream: Option<Stream>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}
impl Drop for CaptureStream {
    fn drop(&mut self) {
        // Stop cpal callbacks first so no further blocks are enqueued, then join the encoder thread.
        self.stream.take();
        self.stop.store(true, Relaxed);
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}

struct Recording {
    muted: Arc<AtomicBool>,
    _stop: SyncSender<()>,
}
fn source(mic: bool) -> Result<Device> {
    let device = if mic {
        cpal::default_host()
            .default_input_device()
            .context("sem microfone")?
    } else {
        ensure!(cfg!(windows), "loopback só no Windows");
        output(None)?
    };
    Ok(device)
}
impl Recording {
    fn start(c: Route, mic: bool, mix: (bool, Option<mix::Reference>)) -> Result<Self> {
        let (tx, rx) = sync_channel(1);
        let (stop, quit) = sync_channel(1);
        let muted = Arc::new(AtomicBool::new(false));
        let state = muted.clone();
        std::thread::Builder::new()
            .name("audio-capture".into())
            .spawn(move || {
                let seq = Arc::new(AtomicU32::new(0));
                let mut first = true;
                let mut live: Option<(CaptureStream, Option<String>, Arc<AtomicBool>)> = None;
                loop {
                    let retry = live
                        .as_ref()
                        .is_none_or(|(_, _, failed)| failed.load(Relaxed));
                    // A microphone never migrates silently to a different physical input.
                    if mic && !first && retry {
                        state.store(true, Relaxed);
                        eprintln!("microfone indisponível, captura encerrada");
                        return;
                    }
                    let result = (|| -> Result<()> {
                        if mic && !retry {
                            return Ok(());
                        }
                        let device = source(mic)?;
                        let name = device.name().ok();
                        if !retry && live.as_ref().is_some_and(|(_, old, _)| *old == name) {
                            return Ok(());
                        }
                        drop(live.take());
                        let failed = Arc::new(AtomicBool::new(false));
                        let stream = record(
                            c.clone(),
                            mic,
                            device,
                            seq.clone(),
                            state.clone(),
                            failed.clone(),
                            mix.clone(),
                        )?;
                        live = Some((stream, name, failed));
                        Ok(())
                    })();
                    if first {
                        let ok = result.is_ok();
                        if tx.send(result).is_err() || !ok {
                            return;
                        }
                        first = false;
                    }
                    if !matches!(
                        quit.recv_timeout(Duration::from_secs(1)),
                        Err(RecvTimeoutError::Timeout)
                    ) {
                        return;
                    }
                }
            })?;
        rx.recv_timeout(Duration::from_secs(5))??;
        Ok(Self { muted, _stop: stop })
    }
}
impl Drop for Recording {
    fn drop(&mut self) {
        self.muted.store(true, Relaxed);
    }
}

enum EncodeQueue {
    Pcm(Arc<ConcurrentQueue<Option<[f32; 480]>>>),
    Wide(Arc<ConcurrentQueue<Option<[f32; mix::MAX]>>>),
}

fn record(
    c: Route,
    mic: bool,
    device: Device,
    sequence: Arc<AtomicU32>,
    muted: Arc<AtomicBool>,
    failed: Arc<AtomicBool>,
    mix: (bool, Option<mix::Reference>),
) -> Result<CaptureStream> {
    let cfg = if mic {
        device.default_input_config()?
    } else {
        device.default_output_config()?
    };
    let n = cfg.channels() as usize;
    ensure!(
        (16000..=192000).contains(&cfg.sample_rate().0)
            && cfg.sample_format() == SampleFormat::F32
            && matches!(n, 1 | 2 | 6 | 8),
        "entrada requer Float32 de 16 a 192 kHz e 1, 2, 6 ou 8 canais"
    );
    let mut enc = Encoder::new(48000, channels(mic), Application::LowDelay)?;
    if env::var("STREAM_AUDIO_FEC").as_deref() != Ok("0") {
        let _ = enc.set_inband_fec(true);
        let _ = enc.set_packet_loss_perc(10);
    }
    let mut ms = if !mic && mix.0 && n > 2 {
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
                            let Some(mut pcm) = job else {
                                let _ = enc.reset_state();
                                continue;
                            };
                            if mic {
                                voice.process(&mut pcm[..sample_len]);
                            }
                            let seq = sequence.fetch_add(1, Relaxed);
                            buf[..4].copy_from_slice(&seq.to_be_bytes());
                            buf[4] = kind;
                            if let Ok(len) = enc.encode_float(&pcm[..sample_len], &mut buf[5..]) {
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
        stop,
        worker: Some(worker),
    };

    let mut pcm_buf = [0.; 480];
    let mut wide_buf = [0.; mix::MAX];
    let mut pos = 0;
    let mut silent = false;
    let rate = cfg.sample_rate().0;
    let mut converter = rate::Clock::default();
    let s = device.build_input_stream(
        &cfg.config(),
        move |data: &[f32], _| {
            if muted.load(Relaxed) {
                pos = 0;
                if !silent {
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
                    silent = true;
                }
                return;
            }
            silent = false;
            for frame in data.chunks_exact(n) {
                converter.push(frame, rate, 48000, |f| match &cb_queue {
                    EncodeQueue::Pcm(q) => {
                        if mic {
                            pcm_buf[pos] = f[0];
                        } else {
                            mix::map(f, &mut pcm_buf[pos..pos + count]);
                        }
                        pos += count;
                        if pos == SAMPLES * count {
                            let _ = q.force_push(Some(pcm_buf));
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
        },
        move |_| failed.store(true, Relaxed),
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
    last: Option<u32>,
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
        let id = u32::from_be_bytes(p[..4].try_into().unwrap());
        if self.last.is_some_and(|v| (id.wrapping_sub(v) as i32) <= 0) {
            return;
        }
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
            // Conceal up to 10 ms (2 frames) on surround using Opus in-band FEC / PLC.
            if !switched && let Some(last) = self.last {
                let missing = id.wrapping_sub(last) - 1;
                if missing > 2 {
                    let _ = dec.reset_state();
                } else if missing == 1 {
                    if matches!(
                        dec.decode_float(&p[5..], &mut wide[..slice_len], true),
                        Ok(SAMPLES)
                    ) || matches!(
                        dec.decode_float(&[], &mut wide[..slice_len], false),
                        Ok(SAMPLES)
                    ) {
                        Self::push_wide_with_ref(&mut self.play, &self.reference, wide, channels);
                    }
                } else if missing == 2 {
                    if matches!(
                        dec.decode_float(&[], &mut wide[..slice_len], false),
                        Ok(SAMPLES)
                    ) {
                        Self::push_wide_with_ref(&mut self.play, &self.reference, wide, channels);
                    }
                    if matches!(
                        dec.decode_float(&p[5..], &mut wide[..slice_len], true),
                        Ok(SAMPLES)
                    ) || matches!(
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
                self.last = Some(id);
            }
            return;
        }
        let mut data = [0.; 480];
        // Conceal at most 10 ms of a short gap using Opus in-band FEC when available. Never synthesize microphone input.
        if !self.mono
            && let Some(last) = self.last
        {
            let missing = id.wrapping_sub(last) - 1;
            if missing > 2 {
                let _ = self.dec.reset_state();
            } else if missing == 1 {
                if matches!(self.dec.decode_float(&p[5..], &mut data, true), Ok(SAMPLES))
                    || matches!(self.dec.decode_float(&[], &mut data, false), Ok(SAMPLES))
                {
                    Self::push_stereo_with_ref(&mut self.play, &self.reference, data);
                }
            } else if missing == 2 {
                if matches!(self.dec.decode_float(&[], &mut data, false), Ok(SAMPLES)) {
                    Self::push_stereo_with_ref(&mut self.play, &self.reference, data);
                }
                if matches!(self.dec.decode_float(&p[5..], &mut data, true), Ok(SAMPLES))
                    || matches!(self.dec.decode_float(&[], &mut data, false), Ok(SAMPLES))
                {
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
            self.last = Some(id);
        }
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
}
impl Audio {
    pub fn start(
        c: Route,
        host: bool,
        allow: bool,
        microphone: bool,
        surround: bool,
    ) -> Result<Self> {
        let reference = (!host && microphone && enabled("STREAM_AEC"))
            .then(|| Arc::new(ConcurrentQueue::bounded(36)));
        let record = if allow
            && !(host && cfg!(target_os = "macos"))
            && (host || microphone)
            && enabled(if host {
                "STREAM_LOOPBACK"
            } else {
                "STREAM_MIC"
            }) {
            eprintln!(
                "{}",
                if host {
                    "ÁUDIO DO SISTEMA ATIVO"
                } else {
                    "MICROFONE ATIVO • Ctrl+C para desligar"
                }
            );
            Some(Recording::start(c, !host, (surround, reference.clone()))?)
        } else {
            None
        };
        let destination = if host && microphone {
            env::var("STREAM_MIC_RETURN").ok()
        } else {
            None
        };

        let play = if allow
            && if host {
                destination.is_some()
            } else {
                enabled("STREAM_LISTEN")
            } {
            Some(playback::Playback::start(if host {
                destination
            } else {
                None
            })?)
        } else {
            None
        };
        let rx = if let Some(play) = play {
            let dec = Decoder::new(48000, channels(host))?;
            Some(AudioRx::spawn(DecoderState {
                play,
                dec,
                mono: host,
                last: None,
                last_mute: None,
                surround: None,
                reference,
            })?)
        } else {
            None
        };
        Ok(Self {
            recording: record,
            rx,
            mono: host,
        })
    }
    pub fn mute(&self, muted: bool) {
        if !self.mono
            && let Some(rec) = &self.recording
        {
            rec.muted.store(muted, Relaxed)
        }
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
fn opus_inband_fec_recovers_single_loss() {
    let mut encoder = Encoder::new(48000, Channels::Stereo, Application::LowDelay).unwrap();
    encoder.set_inband_fec(true).unwrap();
    encoder.set_packet_loss_perc(10).unwrap();
    let mut decoder = Decoder::new(48000, Channels::Stereo).unwrap();
    let frame1: Vec<f32> = (0..480).map(|i| ((i as f32) * 0.05).sin() * 0.25).collect();
    let frame2: Vec<f32> = (0..480)
        .map(|i| (((i + 240) as f32) * 0.05).sin() * 0.25)
        .collect();
    let mut p1 = [0u8; 1100];
    let mut p2 = [0u8; 1100];
    let _s1 = encoder.encode_float(&frame1, &mut p1).unwrap();
    let s2 = encoder.encode_float(&frame2, &mut p2).unwrap();
    // Simulate p1 dropped: recover missing frame from p2 with fec=true, then decode p2 normally.
    let mut out = [0.0f32; 480];
    assert_eq!(
        decoder.decode_float(&p2[..s2], &mut out, true).unwrap(),
        240
    );
    assert_eq!(
        decoder.decode_float(&p2[..s2], &mut out, false).unwrap(),
        240
    );
}

#[test]
fn surround_receive_recovers_gaps_via_fec_and_plc() {
    for (ch, kind) in [(6usize, 13u8), (8usize, 14u8)] {
        let mut enc = mix::encoder(ch).unwrap();
        let play = playback::Playback::test_playback(true);
        let mut state = DecoderState {
            play,
            dec: Decoder::new(48000, Channels::Stereo).unwrap(),
            mono: false,
            last: None,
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
        // Seq 1 dropped, Seq 2 arrives -> 1 concealed (FEC/PLC) + 1 decoded = 3 total.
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
        last: None,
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
