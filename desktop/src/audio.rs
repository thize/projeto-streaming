//! Canal independente de áudio. Cada datagrama contém 240 amostras por canal.
use anyhow::{Context, Result, ensure};
use cpal::{
    Device, SampleFormat, Stream,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use opus::{Application, Channels, Decoder, Encoder};
use quinn::Connection;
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
use std::{
    env,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
        mpsc::{RecvTimeoutError, SyncSender, sync_channel},
    },
    time::Duration,
};
#[path = "mix.rs"]
mod mix;
#[path = "playback.rs"]
pub(crate) mod playback;
#[path = "rate.rs"]
mod rate;
const SAMPLES: usize = 240;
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
                let mut live = None;
                loop {
                    let retry = live.as_ref().is_none_or(
                        |(_, _, failed): &(Stream, Option<String>, Arc<AtomicBool>)| {
                            failed.load(Relaxed)
                        },
                    );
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
fn record(
    c: Route,
    mic: bool,
    device: Device,
    sequence: Arc<AtomicU32>,
    muted: Arc<AtomicBool>,
    failed: Arc<AtomicBool>,
    mix: (bool, Option<mix::Reference>),
) -> Result<Stream> {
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
    let mut samples = [0.; mix::MAX];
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
    let mut voice = mix::Voice::new(mix.1);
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
                    let _ = enc.reset_state();
                    silent = true;
                }
                return;
            }
            silent = false;
            for frame in data.chunks_exact(n) {
                converter.push(frame, rate, 48000, |f| {
                    if mic {
                        samples[pos] = f[0]
                    } else {
                        mix::map(f, &mut samples[pos..pos + count]);
                    }
                    pos += count;
                    if pos == SAMPLES * count {
                        if mic {
                            voice.process(&mut samples[..pos])
                        }
                        let seq = sequence.fetch_add(1, Relaxed);
                        let mut buf = [0u8; 1100];
                        buf[..4].copy_from_slice(&seq.to_be_bytes());
                        buf[4] = match count {
                            1 => 3,
                            6 => 13,
                            8 => 14,
                            _ => 2,
                        };
                        let encoded = if let Some(ref mut multi) = ms {
                            multi.encode_float(&samples[..pos], &mut buf[5..])
                        } else {
                            enc.encode_float(&samples[..pos], &mut buf[5..])
                        };
                        if let Ok(len) = encoded {
                            let _ = c.send_datagram(bytes::Bytes::copy_from_slice(&buf[..len + 5]));
                        }

                        pos = 0;
                    }
                });
            }
        },
        move |_| failed.store(true, Relaxed),
        None,
    )?;
    s.play()?;
    Ok(s)
}
pub struct Audio {
    recording: Option<Recording>,
    play: Option<playback::Playback>,
    dec: Decoder,
    mono: bool,
    last: Option<u32>,
    last_mute: Option<u32>,
    surround: Option<(usize, opus::MSDecoder)>,
    reference: Option<mix::Reference>,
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
            .then(|| Arc::new(concurrent_queue::ConcurrentQueue::bounded(36)));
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
        Ok(Self {
            recording: record,
            play,

            dec: Decoder::new(48000, channels(host))?,
            mono: host,
            last: None,
            last_mute: None,
            surround: None,
            reference,
        })
    }
    pub fn mute(&self, muted: bool) {
        if !self.mono
            && let Some(rec) = &self.recording
        {
            rec.muted.store(muted, Relaxed)
        }
    }
    pub fn receive(&mut self, p: &[u8]) {
        if self.mono
            && matches!(p.len(), 18 | 24)
            && p[4] == 10
            && let Some(play) = &self.play
        {
            let seq = u32::from_be_bytes(p[..4].try_into().unwrap());
            if self
                .last_mute
                .is_none_or(|old| seq.wrapping_sub(old) as i32 > 0)
            {
                self.last_mute = Some(seq);
                play.mute(p[17] != 0);
            }
            return;
        }
        let Some(play) = &mut self.play else { return };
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
            if self.surround.as_ref().is_none_or(|(n, _)| *n != channels) {
                self.surround = mix::decoder(channels).ok().map(|d| (channels, d));
            }
            let mut wide = [0.; mix::MAX];
            if let Some((_, dec)) = &mut self.surround
                && matches!(
                    dec.decode_float(&p[5..], &mut wide[..channels * SAMPLES], false),
                    Ok(SAMPLES)
                )
            {
                if let Some(q) = &self.reference {
                    let _ = q.force_push(std::array::from_fn(|i| {
                        let [l, r] = mix::stereo(&wide[i * channels..(i + 1) * channels]);
                        (l + r) * 0.5
                    }));
                }
                play.push_wide(wide, channels);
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
                    play.push(data);
                }
            } else {
                for _ in 0..missing {
                    if matches!(self.dec.decode_float(&[], &mut data, false), Ok(SAMPLES)) {
                        play.push(data);
                    }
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
            if let Some(q) = &self.reference {
                let _ = q.force_push(std::array::from_fn(|i| {
                    (data[2 * i] + data[2 * i + 1]) * 0.5
                }));
            }
            play.push(data);
            self.last = Some(id);
        }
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
