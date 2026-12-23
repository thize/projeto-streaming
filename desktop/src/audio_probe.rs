//! Private synthetic source. No loopback or microphone input and no system setting changes.
use super::*;
use cpal::traits::HostTrait;
use opus::{Application, Channels, Decoder, Encoder};
use std::io::{BufRead, Write};

fn reply(line: &str) -> Result<()> {
    println!("{line}");
    std::io::stdout().flush()?;
    Ok(())
}

pub fn probe() -> Result<()> {
    let host = cpal::default_host();
    let mut names = Vec::new();
    for d in host.output_devices()? {
        if let Ok(cfg) = d.default_output_config()
            && cfg.sample_rate().0 == 48000
            && cfg.sample_format() == SampleFormat::F32
            && cfg.channels() == 2
            && let Ok(name) = d.name()
            && output(Some(name.clone())).is_ok()
        {
            names.push(name);
        }
    }
    reply(&serde_json::to_string(&names)?)?;
    let (tx, rx) = std::sync::mpsc::sync_channel(4);
    let producer = std::thread::current();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
            producer.unpark();
        }
    });
    let mut enc = Encoder::new(48000, Channels::Stereo, Application::LowDelay)?;
    let mut dec = Decoder::new(48000, Channels::Stereo)?;
    let mut packet = [0; 1100];
    let mut playback: Option<Playback> = None;
    let mut pulse = false;
    let mut pending = false;
    let mut selection: Option<std::sync::mpsc::Receiver<Result<()>>> = None;
    loop {
        std::thread::park_timeout(Duration::from_millis(100));
        if let Some(ref status) = selection
            && let Ok(result) = status.try_recv()
        {
            reply(if result.is_ok() {
                "ready"
            } else {
                "unavailable"
            })?;
            selection = None;
        }
        match rx.try_recv() {
            Ok(cmd) if cmd == "quit" => break,
            Ok(cmd) if cmd == "pulse" => {
                let p = playback
                    .as_ref()
                    .ok_or_else(|| anyhow::anyhow!("selecione uma saída"))?;
                p.counters.click_us.store(0, Relaxed);
                pulse = true;
                pending = true;
            }
            Ok(cmd) => {
                let idx = cmd.parse::<usize>()?;
                let name = names
                    .get(idx)
                    .ok_or_else(|| anyhow::anyhow!("índice inválido"))?
                    .clone();
                let result = if let Some(ref p) = playback {
                    let (send, ready) = sync_channel(1);
                    p._control.send(Control::Select(name, send))?;
                    selection = Some(ready);
                    continue;
                } else {
                    Playback::create(Some(name), true, Arc::new(|_| {})).and_then(|(p, opened)| {
                        ensure!(
                            opened.recv_timeout(Duration::from_secs(5))?,
                            "saída indisponível"
                        );
                        playback = Some(p);
                        Ok(())
                    })
                };
                reply(if result.is_ok() {
                    "ready"
                } else {
                    "unavailable"
                })?;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
        if let Some(ref mut p) = playback {
            if pending {
                let stamp = p.counters.click_us.load(Relaxed);
                if stamp != 0 {
                    reply(&format!(
                        "hit {stamp} {} {}",
                        p.counters.rendered.load(Relaxed),
                        p.counters.switches.load(Relaxed)
                    ))?;
                    pending = false;
                }
            }
            let depth = p.ring.len();
            for _ in depth..4usize.max(depth + usize::from(pulse)) {
                let mut pcm = [0.; 480];
                if pulse {
                    for (i, pair) in pcm.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                        let phase = i as f32 * std::f32::consts::TAU / 48.;
                        pair.fill(0.018 * phase.sin() * (1. - i as f32 / 240.));
                    }
                    pulse = false;
                }
                let n = enc.encode_float(&pcm, &mut packet)?;
                let mut decoded = [0.; 480];
                ensure!(dec.decode_float(&packet[..n], &mut decoded, false)? == 240);
                p.push(decoded);
            }
        }
    }
    Ok(())
}
