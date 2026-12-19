//! Per-session feedback from delivered media. Never changes saved user settings.
use anyhow::{Result, ensure};
use engine::packet::Stats;
use tokio::time::{Duration, Instant};

pub fn feedback(seq: u32, stats: &Stats) -> bytes::Bytes {
    let mut p = [0; 17];
    p[..4].copy_from_slice(&seq.to_be_bytes());
    p[4] = 12;
    p[5..13].copy_from_slice(&stats.bytes.to_be_bytes());
    p[13..].copy_from_slice(&stats.lost.to_be_bytes());
    bytes::Bytes::copy_from_slice(&p)
}

pub struct Rate {
    minimum: u32,
    maximum: u32,
    current: u32,
    smoothed: u32,
    clean: u8,
    bad: u8,
    last: Option<(u32, u64, u32, Instant)>,
    floor: Duration,
}
impl Rate {
    pub fn new(maximum: u32) -> Result<Self> {
        ensure!((500..=100000).contains(&maximum));
        Ok(Self {
            maximum,
            minimum: (maximum / 4).max(500),
            current: maximum,
            smoothed: 0,
            clean: 0,
            bad: 0,
            last: None,
            floor: Duration::MAX,
        })
    }
    pub fn observe(
        &mut self,
        p: &[u8],
        rtt: Duration,
        now: Instant,
    ) -> Option<(u32, &'static str)> {
        if p.len() != 17 || p[4] != 12 {
            return None;
        }
        let seq = u32::from_be_bytes(p[..4].try_into().ok()?);
        let bytes = u64::from_be_bytes(p[5..13].try_into().ok()?);
        let lost = u32::from_be_bytes(p[13..].try_into().ok()?);
        let Some((old, prior, losses, then)) = self.last else {
            self.last = Some((seq, bytes, lost, now));
            return None;
        };
        if seq.wrapping_sub(old) as i32 <= 0 || bytes < prior || lost < losses {
            return None;
        }
        let ms = now.saturating_duration_since(then).as_millis();
        if ms < 400 {
            return None;
        }
        self.last = Some((seq, bytes, lost, now));
        let delivered = ((bytes - prior) as u128 * 8 / ms).min(200000) as u32;
        self.smoothed = if self.smoothed == 0 {
            delivered
        } else {
            (3 * self.smoothed + delivered) / 4
        };
        self.floor = self.floor.min(rtt);
        let delayed = rtt > self.floor + Duration::from_millis(15);
        let congested = lost - losses >= 2 || delayed && self.smoothed < self.current * 9 / 10;
        self.clean = if congested {
            0
        } else {
            self.clean.saturating_add(1)
        };
        self.bad = if congested {
            self.bad.saturating_add(1)
        } else {
            0
        };
        let (next, why) = if self.bad >= 2 {
            self.bad = 0;
            (
                (self.current * 4 / 5).max(self.minimum),
                "perda ou fila persistente",
            )
        } else if self.clean >= 6 {
            self.clean = 0;
            (
                (self.current + self.maximum / 10).min(self.maximum),
                "seis amostras estáveis",
            )
        } else {
            return None;
        };
        if next == self.current {
            return None;
        }
        self.current = next;
        Some((next, why))
    }
}
#[test]
fn hysteresis_and_stale_reports() {
    let mut rate = Rate::new(8000).unwrap();
    let origin = Instant::now();
    let mut stats = Stats::default();
    let mut step = |i: u32, loss| {
        stats.bytes += 800000;
        stats.lost += loss;
        rate.observe(
            &feedback(i, &stats),
            Duration::from_millis(3),
            origin + Duration::from_secs(i as u64),
        )
        .map(|x| x.0)
    };
    for i in 0..10 {
        assert_eq!(step(i, 2 * (i % 2)), None)
    }
    assert_eq!(step(10, 2), Some(6400));
    assert_eq!(step(10, 0), None);
    for i in 11..16 {
        assert_eq!(step(i, 0), None)
    }
    assert_eq!(step(16, 0), Some(7200));
}
