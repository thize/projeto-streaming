//! 48 kHz Windows interleave: FL FR FC LFE BL BR [SL SR].
use anyhow::Result;
use concurrent_queue::ConcurrentQueue;
use std::sync::Arc;
pub const FRAMES: usize = 240;
pub const MAX: usize = 8 * FRAMES;
/// Percent. Low delay Opus has no in-band FEC; this makes each packet lean less on the previous one,
/// so the sound recovers sooner after a loss.
pub const EXPECTED_LOSS: i32 = 10;
/// Opus picks 108 kbps for stereo in 5 ms frames. This halves the coding noise for 0.05 Mbps more.
const STEREO: opus::Bitrate = opus::Bitrate::Bits(160_000);
pub type Wide = Arc<ConcurrentQueue<([f32; MAX], usize)>>;
pub fn layout(n: usize) -> (u8, u8, &'static [u8]) {
    // Couple left/right pairs, keep center and LFE mono.
    match n {
        6 => (4, 2, &[0, 1, 4, 5, 2, 3]),
        8 => (5, 3, &[0, 1, 6, 7, 2, 3, 4, 5]),
        _ => unreachable!(),
    }
}
pub fn stereo_encoder() -> Result<opus::Encoder> {
    let mut enc = opus::Encoder::new(48000, opus::Channels::Stereo, opus::Application::LowDelay)?;
    let _ = enc.set_packet_loss_perc(EXPECTED_LOSS);
    let _ = enc.set_bitrate(STEREO);
    Ok(enc)
}
pub fn encoder(n: usize) -> Result<opus::MSEncoder> {
    let (s, c, m) = layout(n);
    let mut enc = opus::MSEncoder::new(48000, s, c, m, opus::Application::LowDelay)?;
    let _ = enc.set_packet_loss_perc(EXPECTED_LOSS);
    Ok(enc)
}
pub fn decoder(n: usize) -> Result<opus::MSDecoder> {
    let (s, c, m) = layout(n);
    Ok(opus::MSDecoder::new(48000, s, c, m)?)
}
pub fn stereo(frame: &[f32]) -> [f32; 2] {
    match frame.len() {
        1 => [frame[0]; 2],
        // FL FR BL BR.
        4 => std::array::from_fn(|i| ((frame[i] + 0.707 * frame[2 + i]) * 0.5).clamp(-1., 1.)),
        // Positions vary between devices with 3, 5 or 7 channels. The front pair is always first.
        2 | 3 | 5 | 7 => [frame[0], frame[1]],
        _ => std::array::from_fn(|i| {
            let side = frame.get(6 + i).copied().unwrap_or(0.);
            ((frame[i] + 0.707 * (frame[2] + frame[4 + i] + side)) * 0.33).clamp(-1., 1.)
        }),
    }
}
pub fn map(src: &[f32], out: &mut [f32]) {
    out.fill(0.);
    if src.len() == out.len() {
        out.copy_from_slice(src)
    } else if out.len() == 1 {
        let [l, r] = stereo(src);
        out[0] = (l + r) * 0.5
    } else if out.len() == 2 {
        out.copy_from_slice(&stereo(src))
    } else if src.len() == 8 && out.len() == 6 {
        out[..4].copy_from_slice(&src[..4]);
        for i in 4..6 {
            out[i] = (src[i] + src[i + 2]) * 0.5
        }
    } else {
        out[..src.len()].copy_from_slice(src)
    }
}

pub type Reference = Arc<ConcurrentQueue<[f32; FRAMES]>>;
pub struct Voice {
    echo: Option<Reference>,
    gain: f32,
    gate: f32,
    kernel: [f32; 96],
    history: [f32; 96],
    pos: usize,
    delay: usize,
}
impl Voice {
    pub fn new(echo: Option<Reference>) -> Self {
        let setting = |k: &str, default: f32| {
            max_finite(
                std::env::var(k)
                    .ok()
                    .and_then(|x| x.parse().ok())
                    .unwrap_or(default),
                default,
            )
        };
        Self {
            echo,
            gain: setting("STREAM_MIC_GAIN", 1.).clamp(0., 4.),
            gate: setting("STREAM_NOISE_GATE", 0.).clamp(0., 0.1),
            delay: (setting("STREAM_ECHO_DELAY_MS", 30.).clamp(0., 150.) / 5.) as usize,
            kernel: [0.; 96],
            history: [0.; 96],
            pos: 0,
        }
    }
    pub fn process(&mut self, block: &mut [f32]) {
        if let Some(ref echo) = self.echo
            && echo.len() > self.delay
            && let Ok(reference) = echo.pop()
        {
            for (sample, x) in block.iter_mut().zip(reference) {
                self.history[self.pos] = x;
                self.pos = (self.pos + 1) % 96;
                let mut estimate = 0.;
                let mut energy = 0.0001;
                for j in 0..96 {
                    let v = self.history[(self.pos + j) % 96];
                    energy += v * v;
                    estimate += self.kernel[j] * v;
                }
                let residual = *sample - estimate;
                let step = 0.18 * residual / energy;
                for j in 0..96 {
                    self.kernel[j] =
                        (self.kernel[j] + step * self.history[(self.pos + j) % 96]).clamp(-2., 2.);
                }
                *sample = residual;
            }
        }
        let quiet = self.gate > 0. && block.iter().all(|v| v.abs() < self.gate);
        for s in block {
            *s = if quiet {
                0.
            } else {
                (*s * self.gain).clamp(-1., 1.)
            }
        }
    }
}
fn max_finite(n: f32, default: f32) -> f32 {
    if n.is_finite() { n } else { default }
}
#[test]
fn unusual_channel_counts_keep_the_front_pair() {
    for n in 1..=8 {
        let mut frame = [0.; 8];
        frame[0] = 0.5;
        if n > 1 {
            frame[1] = -0.5;
        }
        let [l, r] = stereo(&frame[..n]);
        assert!(l > 0.1, "{n}");
        assert!(if n == 1 { r == l } else { r < -0.1 }, "{n}");
    }
    let [l, r] = stereo(&[0., 0., 0.5, 0.]);
    assert!(l > 0.1 && r == 0.);
}
#[test]
fn channel_order_and_opus() {
    for n in [6, 8] {
        let mut encoder = encoder(n).unwrap();
        let mut decoder = decoder(n).unwrap();
        let mut raw = [0.; MAX];
        for i in 0..FRAMES {
            raw[i * n + 2] = 0.25 * ((i as f32) * 0.13).sin()
        }
        let mut out = [0; 1095];
        let len = encoder.encode_float(&raw[..n * FRAMES], &mut out).unwrap();
        let mut pcm = [0.; MAX];
        assert_eq!(
            decoder
                .decode_float(&out[..len], &mut pcm[..n * FRAMES], false)
                .unwrap(),
            FRAMES
        );
        let energy = |ch: usize| (0..FRAMES).map(|i| pcm[i * n + ch].abs()).sum::<f32>();
        assert!(energy(2) > energy(0) + 0.1);
        let mut stereo = [0.; 2];
        map(&raw[n..2 * n], &mut stereo);
        assert_eq!(stereo[0], stereo[1]);
    }
}
#[test]
fn cancels_synthetic_echo() {
    let q = Arc::new(ConcurrentQueue::bounded(32));
    let mut voice = Voice::new(Some(q.clone()));
    voice.delay = 0;
    voice.gain = 1.;
    voice.gate = 0.;
    let mut residual = [0.; FRAMES];
    for _ in 0..10 {
        let reference =
            std::array::from_fn(|i| (i as f32 * std::f32::consts::TAU / 24.).sin() * 0.3);
        q.push(reference).unwrap();
        residual = reference.map(|x| x * 0.4);
        voice.process(&mut residual);
    }
    assert!(residual.iter().all(|x| x.abs() < 0.01));
}
