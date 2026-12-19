use bytes::Bytes;
use engine::packet::DEADLINE;
use std::collections::VecDeque;
use tokio::time::{Duration, Instant};

struct Stored {
    id: [u8; 4],
    data: Bytes,
    born: Instant,
    last: Option<Instant>,
}
#[derive(Default)]
pub struct Cache {
    entries: VecDeque<Stored>,
}
impl Cache {
    pub fn insert(&mut self, id: u32, data: Bytes, now: Instant) {
        self.entries.push_back(Stored {
            id: id.to_be_bytes(),
            data,
            born: now,
            last: None,
        });
        while self.entries.len() > 1024 {
            self.entries.pop_front();
        }
    }
    pub fn repair(&mut self, nack: &[u8], now: Instant, rtt: Duration) -> Option<Bytes> {
        if nack.len() != 4 {
            return None;
        }
        let p = self.entries.iter_mut().rev().find(|p| p.id == nack)?;
        // Drop when the predicted return is already outside the receiver's budget.
        if now.saturating_duration_since(p.born) + rtt / 2 >= Duration::from_millis(DEADLINE)
            || p.last
                .is_some_and(|v| now.saturating_duration_since(v) < Duration::from_millis(5))
        {
            return None;
        }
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
    pub fn start(budget: u32) -> Option<Self> {
        // SAFETY: no pointers. Only a successful request owns a matching release.
        if budget != 0 && unsafe { timeBeginPeriod(1) } == 0 {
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
#[test]
fn video_reserves_priority_and_repair_bytes() {
    assert_eq!(video_rate(6000, 0, 2, 512), 6000);
    assert_eq!(video_rate(6000, 4500, 0, 224), 3762);
    assert_eq!(video_rate(6000, 4500, 1, 224), 3135);
    assert_eq!(video_rate(6000, 500, 2, 512), 0);
}
