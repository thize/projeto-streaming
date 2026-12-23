//! Bitrate for RFD1 sessions. Compares what was handed to the network with what arrived over the
//! same stretch of time, both with repair data. `adaptive.rs` still serves older clients and the
//! other transports. `STREAM_RATE_CONTROL=legacy` on the host keeps everyone on it.
use std::collections::VecDeque;
use stream_access::quality::Reason;
use tokio::time::{Duration, Instant};

pub const REPORT_STEP_MS: u64 = 150;
const WINDOW: Duration = Duration::from_millis(300);
const MEMORY: Duration = Duration::from_millis(1200);
const FLOOR_MEMORY: Duration = Duration::from_secs(30);
const SECOND: Duration = Duration::from_secs(1);

/// What the client received so far. Totals only grow, so a lost report costs nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub seq: u32,
    /// Bytes of complete frames.
    pub useful: u64,
    /// Frames given up.
    pub lost: u32,
    /// Bytes of every video datagram, with parity and unfinished frames.
    pub raw: u64,
    pub clock_ms: u32,
}
impl Report {
    /// Starts like the 17-byte report of `adaptive::feedback`.
    pub fn packet(self) -> bytes::Bytes {
        let mut p = Vec::with_capacity(29);
        p.extend_from_slice(&self.seq.to_be_bytes());
        p.push(12);
        p.extend_from_slice(&self.useful.to_be_bytes());
        p.extend_from_slice(&self.lost.to_be_bytes());
        p.extend_from_slice(&self.raw.to_be_bytes());
        p.extend_from_slice(&self.clock_ms.to_be_bytes());
        p.into()
    }
    /// The first 17 bytes, all that an older client sends.
    pub fn older(p: &[u8]) -> Self {
        let mut full = [0; 29];
        let known = p.len().min(17);
        full[..known].copy_from_slice(&p[..known]);
        full[4] = 12;
        Self::parse(&full).unwrap_or_default()
    }
    pub fn parse(p: &[u8]) -> Option<Self> {
        if p.len() != 29 || p[4] != 12 {
            return None;
        }
        Some(Self {
            seq: u32::from_be_bytes(p[..4].try_into().ok()?),
            useful: u64::from_be_bytes(p[5..13].try_into().ok()?),
            lost: u32::from_be_bytes(p[13..17].try_into().ok()?),
            raw: u64::from_be_bytes(p[17..25].try_into().ok()?),
            clock_ms: u32::from_be_bytes(p[25..].try_into().ok()?),
        })
    }
}

/// Encoder bitrate that fits `target` together with `fec` percent of repair data.
pub fn video_kbps(target: u32, fec: u8) -> u32 {
    ((u64::from(target) * 100 / (100 + u64::from(fec))) as u32).max(500)
}
fn pct(value: u32, percent: u64) -> u32 {
    (u64::from(value) * percent / 100) as u32
}

/// Parity of ordinary frames. Grows only with losses that a full link does not explain.
#[derive(Default)]
pub struct Repair {
    lost: Option<u32>,
    extra: u8,
    changed: Option<Instant>,
}
impl Repair {
    const MOST: u8 = 20;
    pub fn report(&mut self, lost: u32, queued: bool, now: Instant) {
        let more = self.lost.is_some_and(|old| lost > old);
        self.lost = Some(self.lost.map_or(lost, |old| old.max(lost)));
        if more && !queued {
            self.extra = (self.extra + 5).min(Self::MOST);
            self.changed = Some(now);
        }
    }
    pub fn percent(&mut self, base: u8, now: Instant) -> u8 {
        if self.extra > 0
            && self
                .changed
                .is_none_or(|t| now.saturating_duration_since(t) >= 5 * SECOND)
        {
            self.extra = self.extra.saturating_sub(2);
            self.changed = Some(now);
        }
        base.saturating_add(self.extra).min(Self::MOST.max(base))
    }
}

/// Smallest round trip of the last 30 s.
#[derive(Default)]
struct Floor(VecDeque<(Instant, Duration)>);
impl Floor {
    fn add(&mut self, rtt: Duration, now: Instant) -> Duration {
        while self
            .0
            .front()
            .is_some_and(|(t, _)| now.saturating_duration_since(*t) > FLOOR_MEMORY)
        {
            self.0.pop_front();
        }
        while self.0.back().is_some_and(|(_, old)| *old >= rtt) {
            self.0.pop_back();
        }
        self.0.push_back((now, rtt));
        self.0[0].1
    }
}

/// One report, next to what the host had handed over by the time those bytes left it.
#[derive(Clone, Copy)]
struct Mark {
    at: Instant,
    clock_ms: u32,
    sent: u64,
    raw: u64,
    lost: u32,
}
/// Nothing arrived for a while. The rates around it say nothing about the link that comes back.
struct Hole {
    end: Instant,
    cut: bool,
}
/// Loss or delay that lasts although nearly everything arrives. One cut tells if the rate causes it.
struct Trial {
    at: Instant,
    before: u32,
    ceiling: Option<u32>,
    delay: bool,
    received: u32,
}

pub struct Flow {
    minimum: u32,
    maximum: u32,
    target: u32,
    /// Where the link gave in last time. Approached quickly, passed slowly.
    ceiling: Option<u32>,
    handed: u64,
    sent: VecDeque<(Instant, u64)>,
    marks: VecDeque<Mark>,
    last_seq: Option<u32>,
    floor: Floor,
    inflated: u8,
    signal: Option<(Instant, Instant)>,
    cut: Option<Instant>,
    raised: Option<Instant>,
    near: Option<Instant>,
    hole: Option<Hole>,
    trial: Option<Trial>,
    /// Losses that a lower rate did not cure are not a sign of congestion until this moment.
    noise: Option<(Instant, Duration)>,
    received: u32,
    draining: bool,
}

/// What to do with the next frame, given what QUIC still holds in this machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Room {
    Send,
    /// Would only arrive late, behind the frames already waiting.
    Skip,
    /// The queue is gone: skip this one too and start over from a keyframe.
    Restart,
}

impl Flow {
    pub fn new(maximum: u32) -> Self {
        Self {
            minimum: (maximum / 4).clamp(600, 2_000).min(maximum),
            maximum,
            target: maximum,
            ceiling: None,
            handed: 0,
            sent: VecDeque::new(),
            marks: VecDeque::new(),
            last_seq: None,
            floor: Floor::default(),
            inflated: 0,
            signal: None,
            cut: None,
            raised: None,
            near: None,
            hole: None,
            trial: None,
            noise: None,
            received: maximum,
            draining: false,
        }
    }
    pub fn room(&mut self, buffered: usize) -> Room {
        let late = buffered as u64 * 8 / u64::from(self.received.max(500));
        if self.draining {
            if late > 40 {
                return Room::Skip;
            }
            self.draining = false;
            return Room::Restart;
        }
        self.draining = late > 200 && buffered > 64 * 1024;
        if self.draining {
            Room::Skip
        } else {
            Room::Send
        }
    }
    /// A keyframe sent now would wait behind old frames; `room` asks for one afterwards.
    pub fn draining(&self) -> bool {
        self.draining
    }
    pub fn target(&self) -> u32 {
        self.target
    }
    /// Packets are waiting somewhere on the way.
    pub fn queued(&self) -> bool {
        self.inflated > 0
    }
    pub fn sent(&mut self, bytes: usize, now: Instant) {
        self.handed += bytes as u64;
        self.sent.push_back((now, self.handed));
        while self
            .sent
            .front()
            .is_some_and(|(t, _)| now.saturating_duration_since(*t) > 4 * SECOND)
        {
            self.sent.pop_front();
        }
    }
    fn sent_by(&self, t: Instant) -> u64 {
        let after = self.sent.partition_point(|(at, _)| *at <= t);
        match after {
            0 => self
                .sent
                .front()
                .map_or(self.handed, |(_, first)| (*first).min(self.handed)),
            n => self.sent[n - 1].1,
        }
    }
    /// Follows the round trip without deciding anything. `report` already does it.
    pub fn follow(&mut self, rtt: Duration, waiting: Duration, now: Instant) {
        let floor = self.floor.add(rtt, now);
        let delay = rtt.saturating_sub(floor) + waiting;
        self.inflated = if delay > Duration::from_millis(20).max(floor / 2) {
            self.inflated.saturating_add(1)
        } else {
            0
        };
    }
    /// `buffered` is what QUIC still holds in this machine.
    pub fn report(
        &mut self,
        r: Report,
        rtt: Duration,
        buffered: usize,
        now: Instant,
    ) -> Option<Reason> {
        if self
            .last_seq
            .is_some_and(|old| r.seq.wrapping_sub(old) as i32 <= 0)
        {
            return None;
        }
        self.last_seq = Some(r.seq);
        let mark = Mark {
            at: now,
            clock_ms: r.clock_ms,
            sent: self.sent_by(now.checked_sub(rtt).unwrap_or(now)),
            raw: r.raw,
            lost: r.lost,
        };
        let prior = self.marks.back().copied();
        self.marks.push_back(mark);
        while self.marks.len() > 2 && now.saturating_duration_since(self.marks[1].at) >= MEMORY {
            self.marks.pop_front();
        }
        let prior = prior?;
        let gap = r.clock_ms.wrapping_sub(prior.clock_ms);
        let silent = mark.raw == prior.raw && mark.sent.saturating_sub(prior.sent) > 2_400;
        if silent || u64::from(gap) >= 3 * REPORT_STEP_MS {
            let cut = self.hole.as_ref().is_some_and(|h| h.cut);
            self.hole = Some(Hole { end: now, cut });
        }

        // The newest report at least one window old, so the window is as short as it can be.
        let start = self
            .marks
            .iter()
            .rev()
            .find(|m| now.saturating_duration_since(m.at) >= WINDOW)
            .copied()?;
        let span = u64::from(mark.clock_ms.wrapping_sub(start.clock_ms)).max(1);
        let rate = |bytes: u64| (bytes * 8 / span).min(2_000_000) as u32;
        let received = rate(mark.raw.saturating_sub(start.raw));
        let sent = rate(mark.sent.saturating_sub(start.sent));
        if received > 0 {
            self.received = received;
        }
        let waiting = Duration::from_millis(match received {
            0 => 0,
            kbps => (buffered as u64 * 8 / u64::from(kbps)).min(2_000),
        });
        self.follow(rtt, waiting, now);

        let second_ago = self
            .marks
            .iter()
            .find(|m| now.saturating_duration_since(m.at) <= SECOND)
            .map_or(mark.lost, |m| m.lost);
        let losing = mark.lost.saturating_sub(second_ago);
        let lossy = losing >= 2;
        let delayed = self.inflated >= 2;
        let noisy = self.noise.is_some_and(|(until, _)| now < until);
        if delayed || lossy && !noisy {
            let since = self.signal.map_or(now, |(since, last)| {
                if now.saturating_duration_since(last) < Duration::from_millis(400) {
                    since
                } else {
                    now
                }
            });
            self.signal = Some((since, now));
        }

        // Too little traffic to compare: one frame at the edge of the window would decide.
        let enough = u64::from(sent) * 5 >= u64::from(self.target);
        let full = u64::from(sent) * 10 >= u64::from(self.target) * 8;
        let short = enough && u64::from(received) * 10 < u64::from(sent) * 9;
        // The window has to start after the last change reached the client.
        let settled = self
            .cut
            .is_none_or(|t| start.at.checked_sub(rtt).is_some_and(|s| s >= t));
        let mut in_hole = false;
        if let Some(hole) = &self.hole {
            in_hole = start.at < hole.end;
            if !in_hole {
                self.hole = None;
            }
        }

        // With frames piling up in this machine the link is full, whatever was sent meanwhile.
        if self.draining || short && (lossy || delayed) {
            self.trial = None;
            if in_hole {
                let hole = self.hole.as_mut()?;
                if hole.cut {
                    return None;
                }
                hole.cut = true;
                return self.lower(pct(self.target, 70), None, now);
            }
            if !settled {
                return None;
            }
            let next = if full || self.draining {
                pct(received, 85)
            } else {
                pct(self.target, 85)
            };
            return self.lower(next, Some(received), now);
        }
        if let Some(trial) = &self.trial {
            if now.saturating_duration_since(trial.at) < 2 * SECOND {
                return None;
            }
            let trial = self.trial.take()?;
            let same = if trial.delay { delayed } else { lossy };
            if !same {
                self.ceiling = Some(trial.before.min(trial.received).max(self.minimum));
                return None;
            }
            if trial.delay {
                // Another route, not a queue.
                self.floor = Floor::default();
                self.floor.add(rtt, now);
                self.inflated = 0;
            } else {
                let wait = self
                    .noise
                    .map_or(10 * SECOND, |(_, last)| (last * 2).min(60 * SECOND));
                self.noise = Some((now + wait, wait));
            }
            self.signal = None;
            self.ceiling = trial.ceiling;
            self.target = trial.before;
            return Some(Reason::Stable);
        }
        // The queue behind a cut takes a while to drain and is not a new sign.
        let persistent = self.signal.is_some_and(|(since, last)| {
            last == now && now.saturating_duration_since(since) >= SECOND
        }) && self
            .cut
            .is_none_or(|t| now.saturating_duration_since(t) >= 3 * SECOND);
        if persistent && full && settled && !in_hole {
            let trial = Trial {
                at: now,
                before: self.target,
                ceiling: self.ceiling,
                delay: delayed,
                received,
            };
            let change = self.lower(pct(self.target, 85), None, now);
            if change.is_some() {
                self.trial = Some(trial);
            }
            return change;
        }
        if losing > 0 {
            return None;
        }
        self.raise(u64::from(sent) * 2 >= u64::from(self.target), now)
    }

    fn lower(&mut self, next: u32, received: Option<u32>, now: Instant) -> Option<Reason> {
        let first = self
            .cut
            .is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_millis(1500));
        let next = if first {
            next.max(pct(self.target, 70))
        } else {
            next
        }
        .max(self.minimum);
        if next >= self.target {
            return None;
        }
        self.ceiling = if first {
            Some(self.target)
        } else {
            received.map(|r| r.max(next)).or(self.ceiling)
        };
        self.cut = Some(now);
        self.near = None;
        self.target = next;
        Some(Reason::Congestion)
    }

    fn raise(&mut self, busy: bool, now: Instant) -> Option<Reason> {
        let since = |t: Option<Instant>| t.map(|t| now.saturating_duration_since(t));
        let quiet = since(self.signal.map(|(_, last)| last));
        if self.target >= self.maximum
            || quiet.is_some_and(|d| d < 2 * SECOND)
            || since(self.cut).is_some_and(|d| d < 2 * SECOND)
        {
            return None;
        }
        if quiet.is_none_or(|d| d >= 60 * SECOND)
            && since(self.cut).is_none_or(|d| d >= 60 * SECOND)
        {
            self.ceiling = None;
        }
        let near = self.ceiling.map_or(self.maximum, |c| pct(c, 95));
        let waited = since(self.raised);
        let next = if self.target < near {
            if waited.is_some_and(|d| d < SECOND / 2) {
                return None;
            }
            pct(self.target, 110).min(near)
        } else {
            let near = *self.near.get_or_insert(now);
            if !busy
                || now.saturating_duration_since(near) < 10 * SECOND
                || waited.is_some_and(|d| d < SECOND)
            {
                return None;
            }
            pct(self.target, 105)
        };
        self.raised = Some(now);
        self.target = next.max(self.target + 1).min(self.maximum);
        Some(Reason::Stable)
    }
}

/// Target, parity and encoder bitrate of one session.
pub struct Governor {
    pub flow: Flow,
    repair: Repair,
    adaptive: bool,
    maximum: u32,
    /// Set by the 17-byte reports of an older client, which cannot feed `flow`.
    older: Option<u32>,
    eased: Option<Instant>,
    fec: u8,
    video: u32,
    reason: Reason,
}
impl Governor {
    pub fn new(maximum: u32, adaptive: bool, fec: u8) -> Self {
        Self {
            flow: Flow::new(maximum),
            repair: Repair::default(),
            adaptive,
            maximum,
            older: None,
            eased: None,
            fec,
            video: video_kbps(maximum, fec),
            reason: Reason::Initial,
        }
    }
    /// What may go to the network, with parity.
    pub fn target(&self) -> u32 {
        if self.adaptive {
            self.older.unwrap_or(self.flow.target())
        } else {
            self.maximum
        }
    }
    pub fn limited(&self) -> bool {
        self.target() < self.maximum
    }
    pub fn fec(&self) -> u8 {
        self.fec
    }
    /// Returns true when the target changed.
    pub fn report(&mut self, r: Report, rtt: Duration, buffered: usize, now: Instant) -> bool {
        let change = self.flow.report(r, rtt, buffered, now);
        self.repair.report(r.lost, self.flow.queued(), now);
        let Some(reason) = change.filter(|_| self.adaptive) else {
            return false;
        };
        self.older = None;
        self.reason = reason;
        true
    }
    pub fn older_report(&mut self, lost: u32, rtt: Duration, now: Instant) {
        self.flow.follow(rtt, Duration::ZERO, now);
        self.repair.report(lost, self.flow.queued(), now);
    }
    pub fn older_target(&mut self, kbps: u32, reason: Reason) {
        self.older = Some(kbps);
        self.reason = reason;
    }
    /// A keyframe did not fit. Half the bitrate for 10 s, so that the next one does.
    pub fn ease(&mut self, now: Instant) {
        self.eased = Some(now + 10 * SECOND);
    }
    /// Updates the parity and returns the new encoder bitrate when it moved at least 5%.
    pub fn refit(&mut self, base_fec: u8, now: Instant) -> Option<u32> {
        self.fec = self.repair.percent(base_fec, now);
        self.eased = self.eased.filter(|until| now < *until);
        let mut want = video_kbps(self.target(), self.fec);
        if self.eased.is_some() {
            want = (want / 2).max(500);
        }
        if u64::from(want.abs_diff(self.video)) * 20 < u64::from(self.video) {
            return None;
        }
        self.video = want;
        Some(want)
    }
    pub fn status(&self, reports: bool) -> stream_access::quality::Link {
        stream_access::quality::Link {
            target: stream_access::quality::Target {
                kbps: self.target(),
                reason: self.reason,
            },
            maximum: self.maximum,
            reports,
        }
    }
}

#[cfg(test)]
mod sim {
    //! A 60 fps stream over a link with one bottleneck queue, in 1 ms steps.
    use super::*;
    use crate::adaptive::{Rate, feedback};
    use std::collections::BTreeMap;

    const PACKET: usize = 1_100;
    const BUFFER: usize = 1024 * 1024;

    pub enum Control {
        Old(Rate),
        New(Box<Flow>, Repair),
    }
    #[derive(Clone, Copy)]
    struct Packet {
        frame: u32,
        made: u64,
        entered: u64,
    }
    struct Frame {
        needed: usize,
        got: usize,
        key: bool,
        made: u64,
    }
    pub struct Link {
        /// Capacity in kbps by millisecond. Zero loses everything, both ways.
        pub kbps: Box<dyn Fn(u64) -> u32>,
        pub one_way: Box<dyn Fn(u64) -> u64>,
        pub queue: usize,
        /// Lost packets per million.
        pub noise: u32,
        /// Share of the bitrate that the picture uses, in percent.
        pub activity: Box<dyn Fn(u64) -> u32>,
    }
    impl Default for Link {
        fn default() -> Self {
            Self {
                kbps: Box::new(|_| 200_000),
                one_way: Box::new(|_| 28),
                queue: 400_000,
                noise: 0,
                activity: Box::new(|_| 100),
            }
        }
    }
    #[derive(Default, Debug)]
    pub struct Outcome {
        /// Time beyond 100 ms without a new picture.
        pub frozen: u64,
        pub longest: u64,
        /// Pictures shown more than 150 ms later than the path alone explains.
        pub stale: u32,
        pub lost: u32,
        pub changes: Vec<(u64, u32)>,
        pub last: u32,
        /// Bitrate every 100 ms.
        pub track: Vec<u32>,
    }
    impl Outcome {
        pub fn at(&self, ms: u64) -> u32 {
            self.track[(ms / 100) as usize]
        }
    }

    pub fn run(maximum: u32, mut control: Control, link: &Link, length: u64) -> Outcome {
        let origin = Instant::now() + 10 * SECOND;
        let when = |ms: u64| origin + Duration::from_millis(ms);
        let mut out = Outcome::default();
        let mut random = 0x9e37_79b9u32;
        let (mut target, mut fec) = (maximum, 10u8);
        let mut frames: BTreeMap<u32, Frame> = BTreeMap::new();
        let mut outbox: VecDeque<Packet> = VecDeque::new();
        let mut buffer: VecDeque<Packet> = VecDeque::new();
        let mut queue: VecDeque<Packet> = VecDeque::new();
        let mut arrivals: BTreeMap<u64, Vec<Packet>> = BTreeMap::new();
        let mut returns: BTreeMap<u64, Vec<(u64, bool)>> = BTreeMap::new();
        let mut reports: BTreeMap<u64, Report> = BTreeMap::new();
        let (mut flying, mut credit, mut pace) = (0usize, 0i64, 0i64);
        let (mut rtt, mut id) = (2. * (link.one_way)(0) as f64, 0u32);
        let mut delivered = [0usize; 7];
        let (mut key_at, mut asked, mut broken) = (Some(0u64), 0u64, false);
        let mut holding = false;
        let mut client = Report::default();
        let (mut next, mut shown) = (0u32, 0u64);
        for now in 0..length {
            // Encoder.
            if now * 60 / 1000 != (now + 1) * 60 / 1000 {
                let mut key = key_at.is_some_and(|t| now >= t);
                let mut skip = holding && !key;
                if let Control::New(flow, _) = &mut control {
                    match flow.room((buffer.len() + outbox.len()) * PACKET) {
                        Room::Send => {}
                        Room::Skip => skip = true,
                        Room::Restart => {
                            skip = true;
                            key_at = Some(now);
                        }
                    }
                    if skip {
                        key = false;
                        holding = true;
                    }
                }
                let video = video_kbps(target, fec);
                let mut bytes = (video as usize * 125 / 60) * (link.activity)(now) as usize / 100;
                if key {
                    key_at = None;
                    holding = false;
                    bytes = (video as usize * 125 / 60) * 5;
                }
                let needed = bytes.div_ceil(PACKET - 16).max(1);
                let parity =
                    (needed * usize::from(fec.max(if key { 25 } else { 0 }))).div_ceil(100);
                frames.insert(
                    id,
                    Frame {
                        needed,
                        got: 0,
                        key,
                        made: now,
                    },
                );
                for _ in 0..if skip { 0 } else { needed + parity } {
                    outbox.push_back(Packet {
                        frame: id,
                        made: now,
                        entered: 0,
                    });
                }
                id += 1;
            }
            // Pacer, then the QUIC queue, which forgets the oldest.
            pace = (pace + i64::from(target) / 8 * 3).min(i64::from(target) / 8 * 6);
            while pace > 0
                && let Some(p) = outbox.pop_front()
            {
                pace -= PACKET as i64;
                buffer.push_back(p);
                if let Control::New(flow, _) = &mut control {
                    flow.sent(PACKET, when(now));
                }
                if buffer.len() * PACKET > BUFFER {
                    buffer.pop_front();
                }
            }
            // BBR lets two round trips of the best recent rate fly.
            if now % 100 == 0 {
                delivered.rotate_right(1);
                delivered[0] = 0;
            }
            let window = if now < 700 {
                512 * 1024
            } else {
                let best = delivered[1..].iter().max().unwrap();
                (2 * best * 2 * (link.one_way)(now) as usize / 100).max(64 * 1024)
            };
            while flying + PACKET <= window
                && let Some(mut p) = buffer.pop_front()
            {
                flying += PACKET;
                p.entered = now;
                random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let dropped = (link.kbps)(now) == 0
                    || queue.len() * PACKET > link.queue
                    || random / 4_295 < link.noise;
                if dropped {
                    returns
                        .entry(now + rtt as u64 + 30)
                        .or_default()
                        .push((now, false));
                } else {
                    queue.push_back(p);
                }
            }
            // Bottleneck.
            credit += i64::from((link.kbps)(now)) / 8;
            while credit >= PACKET as i64
                && let Some(p) = queue.pop_front()
            {
                credit -= PACKET as i64;
                let there = now + (link.one_way)(now);
                arrivals.entry(there).or_default().push(p);
                returns
                    .entry(there + (link.one_way)(now))
                    .or_default()
                    .push((p.entered, true));
            }
            if queue.is_empty() {
                credit = credit.min(PACKET as i64);
            }
            for (entered, ok) in returns.remove(&now).unwrap_or_default() {
                flying -= PACKET;
                if ok {
                    rtt += ((now - entered) as f64 - rtt) / 8.;
                    delivered[0] += PACKET;
                }
            }
            // Client.
            for p in arrivals.remove(&now).unwrap_or_default() {
                client.raw += PACKET as u64;
                if let Some(f) = frames.get_mut(&p.frame) {
                    f.got += 1;
                }
                debug_assert!(p.made <= now);
                while let Some(f) = frames.get(&next) {
                    if f.got >= f.needed {
                        client.useful += (f.needed * PACKET) as u64;
                        if f.key {
                            broken = false;
                        }
                        if !broken {
                            let gap = now - shown;
                            if gap > 100 {
                                out.frozen += gap - 100;
                                out.longest = out.longest.max(gap);
                            }
                            shown = now;
                            out.stale += u32::from(now - f.made > (link.one_way)(now) + 150);
                        }
                    } else if p.frame > next + 1 || now > f.made + 400 {
                        client.lost += 1;
                        out.lost += 1;
                        broken = true;
                    } else {
                        break;
                    }
                    frames.remove(&next);
                    next += 1;
                }
            }
            if broken && now >= asked + 2 * (rtt as u64).max(75) {
                asked = now;
                if (link.kbps)(now) > 0 {
                    key_at = Some(now + (link.one_way)(now));
                    if matches!(control, Control::Old(_)) {
                        fec = (fec + 9).min(30);
                    }
                }
            }
            let step = if matches!(control, Control::New(..)) {
                REPORT_STEP_MS
            } else {
                500
            };
            if now % step == 0 && (link.kbps)(now) > 0 {
                client.seq += 1;
                client.clock_ms = now as u32;
                reports.insert(now + (link.one_way)(now), client);
            }
            // Host.
            if let Some(r) = reports.remove(&now) {
                let path = Duration::from_secs_f64(rtt / 1000.);
                match &mut control {
                    Control::Old(rate) => {
                        let stats = engine::packet::Stats {
                            bytes: r.useful,
                            lost: r.lost,
                            ..Default::default()
                        };
                        if let Some((kbps, _)) =
                            rate.observe(&feedback(r.seq, &stats), path, when(now))
                        {
                            // It sets the encoder and adds parity on top.
                            target = kbps * (100 + u32::from(fec)) / 100;
                            out.changes.push((now, target));
                        }
                    }
                    Control::New(flow, repair) => {
                        let why = flow.report(r, path, buffer.len() * PACKET, when(now));
                        repair.report(r.lost, flow.queued(), when(now));
                        fec = repair.percent(10, when(now));
                        if why.is_some() {
                            target = flow.target();
                            out.changes.push((now, target));
                        }
                    }
                }
            }
            if now % 100 == 0 {
                out.track.push(target);
            }
        }
        if length - shown > 100 {
            out.frozen += length - shown - 100;
            out.longest = out.longest.max(length - shown);
        }
        out.last = target;
        out
    }
    pub fn new(maximum: u32) -> Control {
        Control::New(Box::new(Flow::new(maximum)), Repair::default())
    }
    pub fn old(maximum: u32) -> Control {
        Control::Old(Rate::new(maximum).unwrap())
    }
    fn stepped(steps: &'static [(u64, u32)]) -> Box<dyn Fn(u64) -> u32> {
        Box::new(move |t| steps.iter().rev().find(|(at, _)| t >= *at).unwrap().1)
    }

    fn drop_to(kbps: &'static [(u64, u32)]) -> Link {
        Link {
            kbps: stepped(kbps),
            ..Default::default()
        }
    }

    #[test]
    fn free_links_and_still_screens_keep_the_chosen_rate() {
        let still = || Link {
            activity: Box::new(|_| 3),
            noise: 3_000,
            ..Default::default()
        };
        let jitter = || Link {
            one_way: Box::new(|t| 28 + t / 300 % 2 * 6),
            activity: Box::new(|_| 5),
            ..Default::default()
        };
        for link in [Link::default(), still(), jitter()] {
            let o = run(50_000, new(50_000), &link, 20_000);
            assert_eq!((o.changes.len(), o.last), (0, 50_000), "{:?}", o.changes);
        }
    }

    #[test]
    fn a_slower_link_costs_one_or_two_steps_and_is_remembered() {
        let link = drop_to(&[(0, 100_000), (5_000, 25_000)]);
        let (was, now) = (
            run(40_000, old(40_000), &link, 30_000),
            run(40_000, new(40_000), &link, 30_000),
        );
        assert!(was.frozen > 3_000, "{was:?}");
        assert!(now.frozen < 200 && now.longest < 300, "{now:?}");
        // Under the link in 1.1 s and close to it, never above, for the next 15 s.
        assert!(now.at(6_100) < 25_000, "{:?}", now.changes);
        for t in (11_000..20_000).step_by(100) {
            assert!(
                (21_000..25_000).contains(&now.at(t)),
                "{t} {:?}",
                now.changes
            );
        }
    }

    #[test]
    fn starting_far_above_the_link_still_opens() {
        for (kbps, queue) in [(10_000, 400_000), (8_000, 60_000)] {
            let link = Link {
                kbps: Box::new(move |_| kbps),
                queue,
                ..Default::default()
            };
            let o = run(53_000, new(53_000), &link, 20_000);
            assert!(o.frozen < 2_000, "{o:?}");
            assert!(
                o.at(1_500) < kbps && o.last > kbps * 6 / 10,
                "{:?}",
                o.changes
            );
        }
    }

    #[test]
    fn a_slight_overload_is_found_by_its_delay() {
        let link = drop_to(&[(0, 100_000), (5_000, 38_000)]);
        let o = run(40_000, new(40_000), &link, 30_000);
        assert_eq!((o.frozen, o.lost), (0, 0), "{o:?}");
        assert!(o.at(7_000) < 38_000 && o.last > 30_000, "{:?}", o.changes);
    }

    #[test]
    fn an_outage_cuts_once_and_comes_back() {
        for (length, limit) in [
            (300, 40_000),
            (700, 40_000),
            (1_000, 40_000),
            (2_000, 40_000),
            (4_000, 40_000),
        ] {
            let link = Link {
                kbps: Box::new(move |t| {
                    if (5_000..5_000 + length).contains(&t) {
                        0
                    } else {
                        100_000
                    }
                }),
                ..Default::default()
            };
            let was = run(40_000, old(40_000), &link, 26_000 + length);
            let now = run(40_000, new(40_000), &link, 26_000 + length);
            assert!(
                now.frozen <= was.frozen + 20,
                "{length}: {} {}",
                now.frozen,
                was.frozen
            );
            let cuts = now.changes.windows(2).filter(|w| w[1].1 < w[0].1).count();
            assert!(cuts == 0 && now.changes[0].1 == 28_000, "{:?}", now.changes);
            assert!(
                now.at(5_000 + length + 6_500) >= 38_000,
                "{:?}",
                now.changes
            );
            assert_eq!(now.last, limit);
        }
    }

    #[test]
    fn an_outage_that_ends_slower_freezes_less_than_before() {
        for back in [25_000, 10_000] {
            for length in [1_000, 2_000] {
                let link = Link {
                    kbps: Box::new(move |t| match t {
                        0..5_000 => 100_000,
                        t if t < 5_000 + length => 0,
                        _ => back,
                    }),
                    ..Default::default()
                };
                let was = run(40_000, old(40_000), &link, 30_000);
                let now = run(40_000, new(40_000), &link, 30_000);
                assert!(
                    now.frozen < was.frozen / 2 + length,
                    "{} {}",
                    now.frozen,
                    was.frozen
                );
                assert!(now.frozen < length + 1_000, "{now:?}");
                assert!(now.last < back, "{:?}", now.changes);
            }
        }
    }

    #[test]
    fn a_longer_route_costs_one_short_trial() {
        let link = Link {
            one_way: Box::new(|t| if t < 5_000 { 28 } else { 58 }),
            ..Default::default()
        };
        let o = run(40_000, new(40_000), &link, 30_000);
        assert_eq!(o.frozen, 0);
        assert_eq!(o.changes.len(), 2, "{:?}", o.changes);
        assert_eq!((o.changes[0].1, o.last), (34_000, 40_000));
        assert!(o.changes[1].0 - o.changes[0].0 < 2_300, "{:?}", o.changes);
    }

    #[test]
    fn losses_that_the_rate_does_not_cause_do_not_ruin_the_picture() {
        for noise in [5_000, 30_000, 60_000] {
            let link = Link {
                noise,
                ..Default::default()
            };
            let o = run(40_000, new(40_000), &link, 30_000);
            assert!(
                o.track.iter().all(|kbps| *kbps >= 28_000),
                "{:?}",
                o.changes
            );
            let full = o.track.iter().filter(|kbps| **kbps == 40_000).count();
            assert!(full * 10 >= o.track.len() * 7, "{noise} {:?}", o.changes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_round_trip_and_the_old_prefix() {
        let r = Report {
            seq: 7,
            useful: 1 << 40,
            lost: 3,
            raw: (1 << 40) + 9,
            clock_ms: u32::MAX,
        };
        let p = r.packet();
        assert_eq!(Report::parse(&p), Some(r));
        let stats = engine::packet::Stats {
            bytes: r.useful,
            lost: r.lost,
            ..Default::default()
        };
        assert_eq!(p[..17], crate::adaptive::feedback(7, &stats)[..]);
        assert_eq!(Report::parse(&p[..17]), None);
        let older = Report {
            raw: 0,
            clock_ms: 0,
            ..r
        };
        assert_eq!(Report::older(&p[..17]), older);
        assert_eq!(Report::parse(&[p.as_ref(), &[0]].concat()), None);
    }

    #[test]
    fn encoder_rate_leaves_room_for_parity_once() {
        assert_eq!(video_kbps(55_000, 10), 50_000);
        assert_eq!(video_kbps(500_000, 0), 500_000);
        assert_eq!(video_kbps(600, 20), 500);
        assert_eq!(video_kbps(500, 20), 500);
        for (maximum, minimum) in [(500, 500), (1_350, 600), (8_000, 2_000), (100_000, 2_000)] {
            assert_eq!(Flow::new(maximum).minimum, minimum);
        }
    }

    #[test]
    fn parity_follows_losses_only_while_the_path_is_clear() {
        let t = Instant::now();
        let mut repair = Repair::default();
        repair.report(4, false, t);
        assert_eq!(
            repair.percent(10, t),
            10,
            "losses before the first report are old"
        );
        repair.report(5, true, t);
        assert_eq!(
            repair.percent(10, t),
            10,
            "a queue needs less data, not more"
        );
        repair.report(6, false, t);
        assert_eq!(repair.percent(10, t), 15);
        for lost in 7..20 {
            repair.report(lost, false, t);
        }
        assert_eq!(repair.percent(10, t), 20);
        let later = |s: u32| t + 5 * SECOND * s;
        assert_eq!(repair.percent(10, later(1)), 20);
        assert_eq!(
            (2..20).map(|s| repair.percent(10, later(s))).last(),
            Some(10)
        );
    }

    #[test]
    fn stale_and_repeated_reports_change_nothing() {
        let t = Instant::now();
        let mut flow = Flow::new(20_000);
        let mut r = Report::default();
        for i in 0..40u32 {
            let now = t + Duration::from_millis(u64::from(i) * REPORT_STEP_MS);
            flow.sent(375_000, now);
            r = Report {
                seq: i,
                raw: r.raw + 375_000,
                clock_ms: i * REPORT_STEP_MS as u32,
                ..r
            };
            assert_eq!(flow.report(r, Duration::from_millis(5), 0, now), None);
            let marks = flow.marks.len();
            assert_eq!(flow.report(r, Duration::from_millis(500), 0, now), None);
            assert_eq!(flow.marks.len(), marks);
        }
        assert_eq!(flow.target(), 20_000);
    }

    #[test]
    fn encoder_moves_only_for_real_changes() {
        let t = Instant::now();
        let mut g = Governor::new(55_000, true, 10);
        assert_eq!((g.refit(10, t), g.refit(6, t), g.fec()), (None, None, 6));
        g.older_target(44_000, Reason::Congestion);
        assert_eq!(g.refit(10, t), Some(40_000));
        assert!(g.limited() && g.refit(10, t).is_none());
        let link = g.status(true);
        assert_eq!((link.target.kbps, link.maximum), (44_000, 55_000));
        g.ease(t);
        assert_eq!(g.refit(10, t), Some(20_000));
        assert_eq!(g.refit(10, t + 9 * SECOND), None);
        assert_eq!(g.refit(10, t + 10 * SECOND), Some(40_000));
        // A fixed rate stays, with the parity inside it.
        let mut fixed = Governor::new(55_000, false, 10);
        fixed.older_target(5_000, Reason::Congestion);
        assert_eq!((fixed.target(), fixed.refit(10, t)), (55_000, None));
    }

    #[test]
    fn frames_stop_while_the_local_queue_drains() {
        let mut flow = Flow::new(40_000);
        // 40 Mbps move 1 MB in 200 ms.
        assert_eq!(flow.room(900_000), Room::Send);
        assert_eq!(flow.room(1_100_000), Room::Skip);
        assert_eq!(flow.room(300_000), Room::Skip);
        assert!(flow.draining());
        assert_eq!(flow.room(100_000), Room::Restart);
        assert_eq!(flow.room(100_000), Room::Send);
        // A slow link does not turn one large frame into a queue.
        flow.received = 1_000;
        assert_eq!(flow.room(60_000), Room::Send);
    }
}
