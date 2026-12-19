//! Fractional frame clock with bounded storage. 48 kHz streams bypass conversion.
#[derive(Default)]
pub struct Clock {
    last: [f32; 8],
    phase: u32,
    started: bool,
}
impl Clock {
    pub fn push(&mut self, frame: &[f32], input: u32, output: u32, mut emit: impl FnMut(&[f32])) {
        if input == output {
            emit(frame);
            return;
        }
        let last = &mut self.last[..frame.len()];
        if !self.started {
            last.copy_from_slice(frame);
            self.started = true
        }
        while self.phase < output {
            let fraction = self.phase as f32 / output as f32;
            let mut sample = [0.; 8];
            for i in 0..frame.len() {
                sample[i] = last[i] + fraction * (frame[i] - last[i]);
            }
            emit(&sample[..frame.len()]);
            self.phase += input;
        }
        self.phase -= output;
        last.copy_from_slice(frame);
    }
}
#[derive(Default)]
pub struct Output {
    clock: Clock,
    tail: [[f32; 8]; 4],
    start: usize,
    end: usize,
}
impl Output {
    pub fn render(
        &mut self,
        out: &mut [f32],
        channels: usize,
        rate: u32,
        source_channels: usize,
        mut fill: impl FnMut(&mut [f32]),
    ) {
        if rate == 48000 && channels == source_channels {
            fill(out);
            return;
        }
        let mut frames = out.chunks_exact_mut(channels);
        while self.start < self.end {
            let Some(dst) = frames.next() else { return };
            dst.copy_from_slice(&self.tail[self.start][..channels]);
            self.start += 1;
        }
        self.start = 0;
        self.end = 0;
        let mut buffer = [0.; super::mix::MAX];
        while frames.len() > 0 {
            let count = (frames.len() * 48000)
                .div_ceil(rate as usize)
                .min(super::mix::FRAMES);
            let block = &mut buffer[..count * source_channels];
            fill(block);
            for frame in block.chunks_exact(source_channels) {
                self.clock.push(frame, 48000, rate, |f| {
                    if let Some(dst) = frames.next() {
                        super::mix::map(f, dst)
                    } else {
                        super::mix::map(f, &mut self.tail[self.end][..channels]);
                        self.end += 1;
                    }
                })
            }
        }
    }
}
#[test]
fn fractional_clock_and_mapping() {
    for rate in [16000, 44100, 48000, 88200, 96000, 176400, 192000] {
        let mut clock = Clock::default();
        let mut total = 0;
        for _ in 0..rate {
            clock.push(&[1., 0.], rate, 48000, |f| {
                assert_eq!(f, [1., 0.]);
                total += 1;
            });
        }
        assert_eq!(total, 48000);
        let mut output = Output::default();
        let mut consumed = 0;
        let mut result = vec![0.; rate as usize * 6];
        for chunk in result.chunks_mut(6 * 127) {
            output.render(chunk, 6, rate, 2, |b| {
                consumed += b.len() / 2;
                b.fill(0.5)
            });
        }
        assert!(
            result
                .as_chunks::<6>()
                .0
                .iter()
                .copied()
                .all(|v| v == [0.5, 0.5, 0., 0., 0., 0.])
        );
        assert!((47997..=48003).contains(&consumed));
    }
}
