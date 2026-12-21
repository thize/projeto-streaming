//! Per-session feedback from delivered media. Never changes saved user settings.
use anyhow::{Result, ensure};
use engine::packet::Stats;
use stream_access::quality::Reason;
use tokio::time::{Duration, Instant};

pub fn feedback(seq: u32, stats: &Stats) -> bytes::Bytes {
    let mut p = [0; 17];
    p[..4].copy_from_slice(&seq.to_be_bytes());
    p[4] = 12;
    p[5..13].copy_from_slice(&stats.bytes.to_be_bytes());
    p[13..].copy_from_slice(&stats.lost.to_be_bytes());
    bytes::Bytes::copy_from_slice(&p)
}

pub fn description(reason: Reason) -> &'static str {
    match reason {
        Reason::Initial => "meta inicial",
        Reason::Congestion => "perda ou fila persistente",
        Reason::Stable => "seis amostras estáveis",
    }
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
        ensure!((500..=500_000).contains(&maximum));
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
    pub fn observe(&mut self, p: &[u8], rtt: Duration, now: Instant) -> Option<(u32, Reason)> {
        if p.len() != 17 || p[4] != 12 {
            return None;
        }
        let seq = u32::from_be_bytes(p[..4].try_into().ok()?);
        let bytes = u64::from_be_bytes(p[5..13].try_into().ok()?);
        let lost = u32::from_be_bytes(p[13..].try_into().ok()?);
        let Some((old, prior, losses, then)) = self.last else {
            self.last = Some((seq, bytes, lost, now));
            self.floor = rtt;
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
        // A long silence breaks both streaks and invalidates the path estimate.
        if ms > 3000 {
            self.clean = 0;
            self.bad = 0;
            self.smoothed = 0;
            self.floor = rtt;
            return None;
        }
        let delivered = ((bytes - prior) as u128 * 8 / ms).min(600_000) as u32;
        self.smoothed = if self.smoothed == 0 {
            delivered
        } else {
            (3 * self.smoothed + delivered) / 4
        };
        self.floor = self.floor.min(rtt);
        let delay_thresh = Duration::from_millis(15).max(self.floor / 2);
        let delayed = rtt.saturating_sub(self.floor) > delay_thresh;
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
            ((self.current * 4 / 5).max(self.minimum), Reason::Congestion)
        } else if self.clean >= 6 {
            self.clean = 0;
            (
                (self.current + self.maximum / 10).min(self.maximum),
                Reason::Stable,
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

#[test]
fn uninterrupted_samples_drive_viewer_events() {
    use stream_access::quality::{Receiver, Target};
    let mut rx = Receiver::default();
    let mut rate = Rate::new(8000).unwrap();
    let mut stats = Stats::default();
    let start = Instant::now();
    let mut sample = |i: u32, loss: u32| {
        stats.bytes += 800000;
        stats.lost += loss;
        rate.observe(
            &feedback(i, &stats),
            Duration::MAX,
            start + Duration::from_secs(i.into()),
        )
        .and_then(|(kbps, reason)| rx.accept(&Target { kbps, reason }.packet(i)))
        .map(|t| t.event())
    };
    for i in 0..30 {
        assert_eq!(sample(i, 2 * (i % 2)), None);
    }
    assert_eq!(sample(34, 2), None);
    assert_eq!(sample(35, 2), None);
    assert_eq!(sample(36, 2).as_deref(), Some("6400 congestion"));
    for i in 37..42 {
        assert_eq!(sample(i, 0), None);
    }
    for i in 46..52 {
        assert_eq!(sample(i, 0), None);
    }
    assert_eq!(sample(52, 0).as_deref(), Some("7200 stable"));
    assert_eq!(Rate::new(8000).unwrap().current, 8000);
}

#[test]
fn persistent_delay_and_recovery_stay_within_profile() {
    for (maximum, minimum) in [(500, 500), (1350, 500), (8000, 2000), (100000, 25000)] {
        let mut rate = Rate::new(maximum).unwrap();
        let start = Instant::now();
        let stats = Stats::default();
        for i in 0..100 {
            let rtt = if (1..=30).contains(&i) { 17 } else { 1 };
            rate.observe(
                &feedback(i, &stats),
                Duration::from_millis(rtt),
                start + Duration::from_secs(i.into()),
            );
            assert!((minimum..=maximum).contains(&rate.current));
            if i == 2 {
                assert_eq!(rate.current, (maximum * 4 / 5).max(minimum));
            }
            if i == 30 {
                assert_eq!(rate.current, minimum);
            }
        }
        assert_eq!(rate.current, maximum);
    }
}

#[test]
fn wan_jitter_does_not_collapse_quiet_desktop_bitrate() {
    let mut rate = Rate::new(40_000).unwrap();
    let start = Instant::now();
    let mut stats = Stats::default();
    for i in 0..30u32 {
        // Quiet desktop sends far less than target while Tailscale RTT fluctuates ±20 ms around 56 ms.
        stats.bytes += 500_000;
        let rtt_ms = if i % 2 == 0 { 56 } else { 76 };
        let res = rate.observe(
            &feedback(i, &stats),
            Duration::from_millis(rtt_ms),
            start + Duration::from_secs(i.into()),
        );
        assert!(res.is_none(), "unexpected rate change at {i}: {res:?}");
        assert_eq!(rate.current, 40_000);
    }
}

#[test]
fn supports_up_to_500_mbps() {
    let mut rate = Rate::new(500_000).unwrap();
    let start = Instant::now();
    let mut stats = Stats::default();
    for i in 0..10u32 {
        stats.bytes += 62_500_000; // 500 Mbps for 1 s
        assert!(
            rate.observe(
                &feedback(i, &stats),
                Duration::from_millis(5),
                start + Duration::from_secs(i.into()),
            )
            .is_none()
        );
    }
    assert_eq!(rate.current, 500_000);
    assert!(Rate::new(500_001).is_err());
}
