use bytes::Bytes;
use engine::packet::DEADLINE;
use std::collections::VecDeque;
use tokio::time::{Duration, Instant};

/// One limiter per encoder. Compare the request timestamp, not the time it
/// happened to leave the queue, against completion of the previous write.
#[derive(Default)]
pub(crate) struct IdrLimit {
    last_written: Option<Instant>,
}
impl IdrLimit {
    pub(crate) fn allows(&self, requested: Instant) -> bool {
        self.last_written.is_none_or(|last| {
            requested.saturating_duration_since(last) >= Duration::from_millis(500)
        })
    }
    pub(crate) fn written(&mut self, now: Instant) {
        self.last_written = Some(now);
    }
}

struct Stored {
    id: [u8; 4],
    data: Bytes,
    born: Instant,
    last: Option<Instant>,
    attempts: u8,
}
#[derive(Default)]
pub struct Cache {
    entries: VecDeque<Stored>,
    pending_tail: bool,
}
impl Cache {
    fn expire(&mut self, now: Instant) {
        while self.entries.front().is_some_and(|p| {
            now.saturating_duration_since(p.born) >= Duration::from_millis(DEADLINE)
        }) {
            self.entries.pop_front();
        }
    }
    // A missing final packet of a video frame is invisible until another
    // packet (or the stream length) reaches the receiver. At 30 fps that
    // gap alone can consume almost the entire 35 ms repair window.
    pub fn reveal_tail(&mut self, now: Instant) {
        if self.pending_tail {
            if let Some(tail) = self.entries.back_mut()
                && tail.attempts == 0
            {
                tail.born = now;
            }
            self.pending_tail = false;
        }
    }
    pub fn insert(&mut self, id: u32, data: Bytes, now: Instant) {
        self.reveal_tail(now);
        self.expire(now);
        self.pending_tail = true;
        self.entries.push_back(Stored {
            id: id.to_be_bytes(),
            data,
            born: now,
            last: None,
            attempts: 0,
        });
        while self.entries.len() > 1024 {
            self.entries.pop_front();
        }
    }
    pub fn repair(&mut self, nack: &[u8], now: Instant, rtt: Duration) -> Option<Bytes> {
        if nack.len() != 4 {
            return None;
        }
        self.expire(now);
        let p = self.entries.iter_mut().rev().find(|p| p.id == nack)?;
        // Drop when the predicted return is already outside the receiver's budget.
        if p.attempts >= 3
            || now
                .saturating_duration_since(p.born)
                .saturating_add(rtt / 2)
                >= Duration::from_millis(DEADLINE)
            || p.last
                .is_some_and(|v| now.saturating_duration_since(v) < Duration::from_millis(5))
        {
            return None;
        }
        p.attempts += 1;
        p.last = Some(now);
        Some(p.data.clone())
    }
}
#[derive(Default)]
pub struct Feedback {
    pub level: u8,
    pub requests: u32,
    quiet: u8,
}
impl Feedback {
    pub fn observe(&mut self, congested: bool) -> bool {
        let last = self.level;
        if congested {
            self.level = self.level.saturating_sub(1);
            self.quiet = 0;
        } else if self.requests >= 3 {
            self.level = (self.level + 1).min(2);
            self.quiet = 0
        } else if self.requests == 0 {
            self.quiet += 1;
            if self.quiet >= 5 {
                self.level = self.level.saturating_sub(1);
                self.quiet = 0;
            }
        } else {
            self.quiet = 0
        }
        self.requests = 0;
        last != self.level
    }
}
/// Reserve payload before submission. Settle the remaining QUIC, IP, UDP,
/// audio and control bytes against the next video allowance.
pub struct Pacer {
    rate: u64,
    credit: u64,
    last: Instant,
    cap: u64,
    debt: u64,
    reserved: u64,
    observed: u64,
    sampled: Instant,
}
impl Pacer {
    pub fn new(kbps: u32, now: Instant) -> Self {
        let rate = u64::from(kbps) * 125;
        let cap = (rate / 120).max(2400);
        Self {
            rate,
            credit: cap,
            last: now,
            cap,
            debt: 0,
            reserved: 0,
            observed: 0,
            sampled: now,
        }
    }
    pub fn wire(c: &quinn::Connection) -> u64 {
        let stats = c.stats().udp_tx;
        stats.bytes + stats.datagrams * if c.remote_address().is_ipv4() { 28 } else { 48 }
    }
    pub fn start(&mut self, c: &quinn::Connection) {
        if self.rate != 0 {
            self.observed = Self::wire(c);
        }
    }
    fn settle(&mut self, total: u64) {
        let delta = total.saturating_sub(self.observed);
        self.observed = total;
        let extra = delta.saturating_sub(self.reserved);
        self.reserved = self.reserved.saturating_sub(delta);
        self.debt = self.debt.saturating_add(extra.saturating_sub(self.credit));
        self.credit = self.credit.saturating_sub(extra);
    }
    pub fn sample(&mut self, c: &quinn::Connection) {
        if self.rate != 0 && self.sampled.elapsed() >= Duration::from_millis(4) {
            self.sampled = Instant::now();
            self.refill(self.sampled);
            self.settle(Self::wire(c));
        }
    }
    fn refill(&mut self, now: Instant) {
        let elapsed = now.saturating_duration_since(self.last);
        let amount =
            (elapsed.as_micros() * u128::from(self.rate) / 1_000_000).min(u64::MAX as u128) as u64;
        if amount > 0 {
            self.credit = self
                .cap
                .min(self.credit.saturating_add(amount.saturating_sub(self.debt)));
            self.debt = self.debt.saturating_sub(amount);
            self.last = now
        }
    }
    pub fn admit(&mut self, n: usize, now: Instant) -> bool {
        if self.rate == 0 {
            return true;
        }
        self.refill(now);
        if self.credit < n as u64 {
            return false;
        }
        self.credit -= n as u64;
        self.reserved = self.reserved.saturating_add(n as u64);
        true
    }
    pub async fn wait(&mut self, n: usize, c: &quinn::Connection) {
        if self.rate == 0 {
            return;
        }
        loop {
            self.sample(c);
            if self.admit(n, Instant::now()) {
                break;
            }
            let debt = n as u64 - self.credit + self.debt.min(self.rate / 100);
            tokio::time::sleep(Duration::from_micros(
                (debt * 1_000_000).div_ceil(self.rate),
            ))
            .await;
        }
    }
}
#[test]
fn repair_deadline_and_dedup() {
    let start = Instant::now();
    let mut cache = Cache::default();
    let id = 17u32;
    cache.insert(id, Bytes::from_static(b"frame"), start);
    for (ms, allowed) in [(2, true), (3, false), (14, true), (34, false), (60, false)] {
        assert_eq!(
            cache
                .repair(
                    &id.to_be_bytes(),
                    start + Duration::from_millis(ms),
                    Duration::from_millis(4)
                )
                .is_some(),
            allowed
        )
    }
}
#[test]
fn burst_limit() {
    let t = Instant::now();
    let mut p = Pacer::new(8000, t);
    let mut count = 0;
    for i in 0..1000 {
        while p.admit(1000, t + Duration::from_millis(i)) {
            count += 1
        }
    }
    assert!((999..=1008).contains(&count));
}
#[test]
fn hysteresis() {
    let mut f = Feedback {
        requests: 5,
        ..Default::default()
    };
    assert!(f.observe(false));
    assert_eq!(f.level, 1);
    for i in 0..20 {
        f.requests = i % 2;
        assert!(!f.observe(false))
    }
    assert!(f.observe(true));
    assert_eq!(f.level, 0);
}
#[test]
fn wire_debt_preserves_priority_without_double_charge() {
    let t = Instant::now();
    let mut p = Pacer::new(8000, t);
    assert!(p.admit(8000, t));
    p.settle(6000);
    assert_eq!(p.reserved, 2000);
    p.settle(10000);
    assert_eq!(p.debt, 10000 - p.cap);
    assert!(!p.admit(1000, t + Duration::from_millis(2)));
    assert!(p.admit(1000, t + Duration::from_millis(3)));
}
/// RFD1 target: video with its own parity. 5% of the budget is left for headers and control.
pub fn link_rate(requested: u32, budget: u32, audio: u32) -> u32 {
    if budget == 0 {
        return requested;
    }
    requested.min(budget.saturating_sub(audio) / 100 * 95)
}
/// What an automatic bitrate is worked out from, to redo it with what the capture produces.
#[derive(Clone, Copy)]
pub(crate) struct AutoRate {
    pub profile: stream_access::profile::StreamProfile,
    pub yuv444: bool,
    pub screen: Option<(u16, u16)>,
    pub host_max: u32,
    pub budget: u32,
    pub audio: u32,
    /// Parity to take off the budget. None on RFD1, where the target includes it.
    pub parity: Option<u32>,
}
impl AutoRate {
    pub(crate) fn target(&self, yuv444: bool, fps: u32) -> u32 {
        let fps = u16::try_from(fps.max(10)).map_or(self.profile.fps, |f| f.min(self.profile.fps));
        let requested = stream_access::profile::StreamProfile {
            fps,
            ..self.profile
        }
        .effective_kbps_on(self.yuv444 && yuv444, self.screen)
        .min(self.host_max)
        .clamp(500, 500_000);
        match self.parity {
            Some(parity) => video_rate(requested, self.budget, parity, self.audio),
            None => link_rate(requested, self.budget, self.audio),
        }
        .max(500)
    }
}

#[test]
fn automatic_rate_follows_the_captured_format() {
    use stream_access::profile::{StreamProfile, auto_kbps};
    let mut rate = AutoRate {
        profile: StreamProfile {
            width: 1920,
            height: 1080,
            fps: 120,
            kbps: 0,
            ..StreamProfile::default()
        },
        yuv444: true,
        screen: None,
        host_max: 500_000,
        budget: 0,
        audio: 0,
        parity: None,
    };
    let full = rate.target(true, 120);
    assert_eq!(full, auto_kbps(1920, 1080, 120) * 3 / 2);
    assert_eq!(rate.target(false, 120), auto_kbps(1920, 1080, 120));
    assert_eq!(rate.target(false, 60), auto_kbps(1920, 1080, 60));
    assert_eq!(rate.target(true, 240), full);
    rate.budget = 10_000;
    assert_eq!(rate.target(false, 60), 9_500);
}

// Five data packets per FEC group. Reserve 12% for framing and control.
pub fn video_rate(requested: u32, budget: u32, parity: u32, audio: u32) -> u32 {
    if budget == 0 {
        return requested;
    }
    requested.min(budget.saturating_sub(audio) * 88 / 100 * 5 / (5 + parity))
}
#[cfg(windows)]
#[link(name = "winmm")]
unsafe extern "system" {
    fn timeBeginPeriod(period: u32) -> u32;
    fn timeEndPeriod(period: u32) -> u32;
}
#[cfg(windows)]
pub struct Precision;
#[cfg(windows)]
impl Precision {
    pub fn start(active: bool) -> Option<Self> {
        // SAFETY: no pointers. Only a successful request owns a matching release.
        if active && unsafe { timeBeginPeriod(1) } == 0 {
            Some(Self)
        } else {
            None
        }
    }
}
#[cfg(windows)]
impl Drop for Precision {
    fn drop(&mut self) {
        // SAFETY: matches the period requested by this guard.
        unsafe {
            timeEndPeriod(1);
        }
    }
}
#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> isize;
    fn SetPriorityClass(process: isize, priority_class: u32) -> i32;
}
#[cfg(windows)]
pub struct HighPriority;
#[cfg(windows)]
impl HighPriority {
    pub fn start() -> Option<Self> {
        // SAFETY: HIGH_PRIORITY_CLASS (0x80) applies only to our current process.
        if unsafe { SetPriorityClass(GetCurrentProcess(), 0x0000_0080) } != 0 {
            Some(Self)
        } else {
            None
        }
    }
}
#[cfg(windows)]
impl Drop for HighPriority {
    fn drop(&mut self) {
        // SAFETY: restore NORMAL_PRIORITY_CLASS (0x20) on session end.
        unsafe {
            let _ = SetPriorityClass(GetCurrentProcess(), 0x0000_0020);
        }
    }
}
#[test]
fn video_reserves_priority_and_repair_bytes() {
    assert_eq!(video_rate(6000, 0, 2, 512), 6000);
    assert_eq!(video_rate(6000, 4500, 0, 224), 3762);
    assert_eq!(video_rate(6000, 4500, 1, 224), 3135);
    assert_eq!(video_rate(6000, 500, 2, 512), 0);
    assert_eq!(link_rate(6000, 0, 512), 6000);
    assert_eq!(link_rate(40_000, 20_224, 224), 19_000);
    assert_eq!(link_rate(6000, 500, 512), 0);
}

#[test]
fn repair_storm_is_bounded_even_without_a_wire_budget() {
    let mut cache = Cache::default();
    let start = Instant::now();
    cache.insert(7, Bytes::from_static(b"demo"), start);
    let count = (0..35)
        .filter(|ms| {
            cache
                .repair(
                    &7u32.to_be_bytes(),
                    start + Duration::from_millis(*ms),
                    Duration::ZERO,
                )
                .is_some()
        })
        .count();
    assert_eq!(count, 3);
    assert!(
        cache
            .repair(
                &7u32.to_be_bytes(),
                start + Duration::from_millis(DEADLINE),
                Duration::ZERO
            )
            .is_none()
    );
    assert!(cache.entries.is_empty());
}

#[test]
fn frame_boundary_starts_repair_clock_only_once() {
    let mut cache = Cache::default();
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    cache.insert(5, Bytes::from_static(b"old"), at(0));
    cache.insert(6, Bytes::from_static(b"tail"), at(1));
    cache.insert(7, Bytes::from_static(b"next"), at(42));
    // First parity makes the next packet observable, second must not extend it.
    cache.reveal_tail(at(43));
    cache.reveal_tail(at(59));
    let mut request = |id: u32, ms| cache.repair(&id.to_be_bytes(), at(ms), Duration::ZERO);
    assert!(request(5, 46).is_none());
    assert_eq!(request(6, 46).unwrap(), Bytes::from_static(b"tail"));
    assert!(request(6, 77).is_none());
    assert!(request(7, 78).is_none());
}

#[test]
fn idr_limit_is_per_encoder_and_measured_from_write_completion() {
    let mut a = IdrLimit::default();
    let b = IdrLimit::default();
    let start = Instant::now();
    assert!(a.allows(start));
    let written = start + Duration::from_millis(40);
    a.written(written);
    assert!(b.allows(written));
    for us in [0, 39_999, 40_000, 500_000, 539_999] {
        assert!(!a.allows(start + Duration::from_micros(us)));
    }
    assert!(a.allows(start + Duration::from_millis(540)));
}
