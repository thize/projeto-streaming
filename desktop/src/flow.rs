//! Bitrate for RFD1 sessions. Compares what was handed to the network with what arrived over the
//! same stretch of time, both with repair data. `adaptive.rs` still serves older clients and the
//! other transports. `STREAM_RATE_CONTROL=legacy` on the host keeps everyone on it.
use std::collections::VecDeque;
use stream_access::quality::Reason;
pub use stream_access::quality::{REPORT_STEP_MS, Report};
use tokio::time::{Duration, Instant};

const WINDOW: Duration = Duration::from_millis(300);
const MEMORY: Duration = Duration::from_millis(1200);
const FLOOR_MEMORY: Duration = Duration::from_secs(30);
const SECOND: Duration = Duration::from_secs(1);
/// Nothing left for this long: the picture stood still, and that time says nothing about the link.
const IDLE: Duration = Duration::from_millis(200);
/// Traffic that a rate needs behind it before it decides anything.
const LEAST_MS: u64 = 100;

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

/// How fast the packets of a frame may leave, in kbps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pace {
    /// While the burst lasts.
    pub fast: u32,
    /// Once a large frame has used it up.
    pub slow: u32,
}
impl Pace {
    /// Percent of the target that a link with a known limit gets after the burst.
    const STEADY: u32 = 115;
    /// `limited`: the link itself sets the target, so what leaves far above it only fills its queue.
    /// `frame` is the size of the whole frame, parity included.
    pub fn of(target: u32, limited: bool, keyframe: bool, far: bool, frame: usize) -> Self {
        if limited {
            // An ordinary frame still leaves before the next one is due, or they would pile up here.
            let own = match keyframe {
                true => 0,
                false => (frame as u64 * 8 * 60 / 1000).min(2_000_000) as u32,
            };
            return Self {
                fast: target * if keyframe { 2 } else { 3 },
                slow: pct(target.max(own), Self::STEADY.into()),
            };
        }
        let base = target.max(4_000);
        // These caps must never hold a frame back below the rate it was encoded for.
        let floor = pct(base, 150);
        let (key, other) = if far {
            (
                (base * 2).clamp(48_000, 120_000),
                (base * 3).clamp(80_000, 220_000),
            )
        } else {
            (
                (base * 3).clamp(100_000, 300_000),
                (base * 4).clamp(160_000, 400_000),
            )
        };
        Self {
            fast: if keyframe { key } else { other }.max(floor),
            slow: key.max(floor),
        }
    }
}

/// What may leave in a burst. A keyframe uses it up; the rest of it, and the frames behind, then
/// leave without bursts of their own instead of overflowing a queue that is still full.
#[derive(Default)]
pub struct Allowance {
    bytes: f64,
    at: Option<Instant>,
    spent: bool,
}
impl Allowance {
    /// Two frames of a 60 fps stream.
    const DEPTH_MS: f64 = 34.;
    /// Whether the next `bytes` still fit in the burst. Once spent, it comes back half full.
    pub fn take(&mut self, bytes: usize, target: u32, now: Instant) -> bool {
        let per_ms = f64::from(target) / 8. * f64::from(Pace::STEADY) / 100.;
        let depth = per_ms * Self::DEPTH_MS;
        let passed = self.at.map_or(f64::MAX, |t| {
            now.saturating_duration_since(t).as_secs_f64() * 1000.
        });
        self.at = Some(now);
        self.bytes = (self.bytes + passed * per_ms).min(depth);
        self.spent = self.bytes < bytes as f64 || self.spent && self.bytes < depth / 2.;
        self.bytes = (self.bytes - bytes as f64).max(0.);
        !self.spent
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
    /// First send of the session, or after the last silence.
    began: Option<Instant>,
    marks: VecDeque<Mark>,
    last_seq: Option<u32>,
    floor: Floor,
    inflated: u8,
    signal: Option<(Instant, Instant)>,
    cut: Option<Instant>,
    /// Where a cut with none shortly before it goes straight back to, once, if the link stays calm.
    bounce: Option<u32>,
    raised: Option<Instant>,
    near: Option<Instant>,
    hole: Option<Hole>,
    trial: Option<Trial>,
    /// Losses that a lower rate did not cure are not a sign of congestion until this moment.
    noise: Option<(Instant, Duration)>,
    received: u32,
    draining: bool,
    /// How long packets wait on the way.
    delay: Duration,
    /// Frames stop until then, so that a full queue on the way empties at once.
    pause: Option<Instant>,
    /// Losses on a link with room to spare: its queue is too short for our bursts. Until when to
    /// spread them, and over which rate.
    rough: Option<(Instant, u32)>,
    /// Raises in a row above the last known limit.
    climbed: u32,
    /// How long to stay at that limit before trying more. Grows while the link refuses.
    patience: Duration,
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
    const FIRST_TRY: Duration = Duration::from_secs(4);
    const LAST_TRY: Duration = Duration::from_secs(20);
    const BOUNCE_STEP: Duration = Duration::from_millis(400);
    pub fn new(maximum: u32) -> Self {
        Self {
            minimum: (maximum / 4).clamp(600, 2_000).min(maximum),
            maximum,
            target: maximum,
            ceiling: None,
            handed: 0,
            sent: VecDeque::new(),
            began: None,
            marks: VecDeque::new(),
            last_seq: None,
            floor: Floor::default(),
            inflated: 0,
            signal: None,
            cut: None,
            bounce: None,
            raised: None,
            near: None,
            hole: None,
            trial: None,
            noise: None,
            received: maximum,
            draining: false,
            delay: Duration::ZERO,
            pause: None,
            rough: None,
            climbed: 0,
            patience: Self::FIRST_TRY,
        }
    }
    /// A target at the old maximum follows the new one.
    pub fn set_maximum(&mut self, maximum: u32) {
        self.target = if self.target == self.maximum {
            maximum
        } else {
            self.target.min(maximum)
        };
        self.maximum = maximum;
        self.minimum = (maximum / 4).clamp(600, 2_000).min(maximum);
        self.received = self.received.min(maximum);
        self.ceiling = self.ceiling.filter(|c| *c < maximum);
    }
    /// The rate that the packets of a frame spread over, given the one they may use, and whether
    /// they have to keep to it.
    pub fn rhythm(&self, target: u32, limited: bool, now: Instant) -> (u32, bool) {
        match self.rough {
            Some((until, used)) if now < until && used < target => (used, true),
            _ => (target, limited),
        }
    }
    pub fn room(&mut self, buffered: usize, now: Instant) -> Room {
        if let Some(until) = self.pause {
            if now < until {
                return Room::Skip;
            }
            self.pause = None;
            self.draining = false;
            return Room::Restart;
        }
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
        self.draining || self.pause.is_some()
    }
    pub fn target(&self) -> u32 {
        self.target
    }
    /// Packets are waiting somewhere on the way.
    pub fn queued(&self) -> bool {
        self.inflated > 0
    }
    pub fn sent(&mut self, bytes: usize, now: Instant) {
        // While packets still wait on the way, the link is not idle.
        if self.sent.back().is_none_or(|(last, _)| {
            now.saturating_duration_since(*last) >= IDLE && self.inflated == 0
        }) {
            self.began = Some(now);
            self.sent.push_back((now, self.handed));
        }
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
    /// In the first second of traffic.
    fn early(&self, t: Instant) -> bool {
        self.began.is_some_and(|b| b <= t && t < b + SECOND)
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
        self.delay = rtt.saturating_sub(floor);
        let delay = self.delay + waiting;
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
        let Some(prior) = prior else {
            // Before the first frames fill any queue: the round trip that later ones compare with.
            self.floor.add(rtt, now);
            return None;
        };
        let gap = r.clock_ms.wrapping_sub(prior.clock_ms);
        // When the traffic that lasts until now could first be heard of.
        let began = self.began.map_or(now, |t| (t + rtt).min(now));
        let silent = mark.raw == prior.raw
            && mark.sent.saturating_sub(prior.sent) > 2_400
            && prior.at >= began;
        if silent || u64::from(gap) >= 3 * REPORT_STEP_MS {
            let cut = self.hole.as_ref().is_some_and(|h| h.cut);
            self.hole = Some(Hole { end: now, cut });
        }

        // The newest report at least one window old, so the window is as short as it can be, or the
        // last one before that traffic. Only the time with traffic counts. The first cut of a session
        // may be far from enough, so the next look comes sooner.
        let hurry = self
            .cut
            .is_some_and(|t| self.early(t) && now < t + 2 * SECOND);
        let window = if hurry { WINDOW / 2 } else { WINDOW };
        let start = self
            .marks
            .iter()
            .rev()
            .find(|m| now.saturating_duration_since(m.at) >= window || m.at <= began)
            .copied()?;
        let span = u64::from(mark.clock_ms.wrapping_sub(start.clock_ms))
            .min(now.saturating_duration_since(began).as_millis() as u64);
        let measured = span >= LEAST_MS;
        let rate = |bytes: u64, ms: u64| (bytes * 8 / ms.max(1)).min(2_000_000) as u32;
        let (received, sent) = if measured {
            (
                rate(mark.raw.saturating_sub(start.raw), span),
                rate(mark.sent.saturating_sub(start.sent), span),
            )
        } else {
            (self.received, 0)
        };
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
            // Refused: from here on it goes up with care.
            if self.raised > self.cut {
                self.bounce = None;
            }
        }

        // Too little traffic to compare: one frame at the edge of the window would decide.
        let enough = measured && mark.sent.saturating_sub(start.sent) >= 24_000;
        let full = u64::from(sent) * 10 >= u64::from(self.target) * 8;
        // A calm picture uses less than it may. Only a cut below what it uses changes anything.
        let used = self.target.min(sent);
        let short = enough && u64::from(received) * 10 < u64::from(sent) * 9;
        // The window has to start after the last change reached the client.
        let settled = self
            .cut
            .is_none_or(|t| start.at.checked_sub(rtt).is_some_and(|s| s >= t));
        if lossy && enough && !short && !full && !delayed {
            self.rough = Some((now + 10 * SECOND, pct(used, 125)));
        }
        let mut in_hole = false;
        if let Some(hole) = &self.hole {
            in_hole = start.at < hole.end;
            if !in_hole {
                self.hole = None;
            }
        }

        // With frames piling up in this machine the link is full, whatever was sent meanwhile.
        if measured && self.draining || short && (lossy || delayed) {
            self.trial = None;
            if in_hole {
                let hole = self.hole.as_mut()?;
                if hole.cut {
                    return None;
                }
                hole.cut = true;
                // Nothing went out for a while, so what was used says little here.
                let target = self.target;
                return self.lower(pct(target, 70), target, None, now);
            }
            if !settled {
                return None;
            }
            // With a queue on the way, what arrives is all that the link can take.
            let next = if full || delayed || self.draining {
                pct(received, 85)
            } else {
                pct(received, 85).max(pct(used, 70))
            };
            let change = self.lower(next, used, Some(received), now);
            // A hiccup holds packets and reports back and then lets them all go. The same amount in
            // each report, on time, is a slower link, and going straight back would only fill it.
            let last = rate(mark.raw.saturating_sub(prior.raw), gap.into());
            let on_time = prior.at > start.at.max(began)
                && now.saturating_duration_since(prior.at).as_millis() as u64 >= LEAST_MS;
            if on_time && last.abs_diff(received) < pct(received, 10) {
                self.bounce = None;
            }
            // The picture is broken already, and a keyframe would be lost behind that queue.
            if change.is_some() && lossy && self.delay >= Duration::from_millis(60) {
                self.pause = Some(now + self.delay.min(SECOND / 2));
            }
            return change;
        }
        if let Some(trial) = &self.trial {
            if now.saturating_duration_since(trial.at) < 2 * SECOND || !measured {
                return None;
            }
            let trial = self.trial.take()?;
            let same = if trial.delay { delayed } else { lossy };
            // As much arrives as before the cut: the link is still full, and this was too little.
            if same && u64::from(received) * 100 >= u64::from(trial.received) * 93 {
                let change = self.lower(pct(received, 85), used, Some(received), now);
                if change.is_some() {
                    self.trial = Some(Trial {
                        at: now,
                        received,
                        ..trial
                    });
                }
                return change;
            }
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
            let long = if delayed { SECOND / 2 } else { SECOND };
            last == now && now.saturating_duration_since(since) >= long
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
            let change = self.lower(pct(self.target, 85), used, None, now);
            if change.is_some() {
                self.trial = Some(trial);
                self.bounce = None;
            }
            return change;
        }
        if losing > 0 || self.draining {
            return None;
        }
        self.raise(u64::from(sent) * 2 >= u64::from(self.target), now)
    }

    fn lower(
        &mut self,
        next: u32,
        used: u32,
        received: Option<u32>,
        now: Instant,
    ) -> Option<Reason> {
        let first = self
            .cut
            .is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_millis(1500));
        // Nothing has shown yet that the link takes what a session starts with.
        let fresh = self.cut.is_none() && self.early(now);
        let least = pct(used, if fresh { 55 } else { 70 });
        let next = if first { next.max(least) } else { next }.max(self.minimum);
        if next >= self.target {
            return None;
        }
        // One cut may be a hiccup. Another one soon after means that the link did change.
        let again = self
            .cut
            .is_some_and(|t| now.saturating_duration_since(t) < 30 * SECOND);
        self.ceiling = match received.filter(|_| again) {
            Some(r) => Some(r.max(next)),
            None if first => Some(self.target),
            None => self.ceiling,
        };
        self.bounce = (!again).then_some(self.target);
        self.cut = Some(now);
        self.near = None;
        // Refused after a few steps: the limit is still there.
        if (1..=4).contains(&self.climbed) {
            self.patience = (self.patience * 2).min(Self::LAST_TRY);
        } else if self.climbed > 0 {
            self.patience = Self::FIRST_TRY;
        }
        self.climbed = 0;
        self.target = next;
        Some(Reason::Congestion)
    }

    fn raise(&mut self, busy: bool, now: Instant) -> Option<Reason> {
        let since = |t: Option<Instant>| t.map(|t| now.saturating_duration_since(t));
        let quiet = since(self.signal.map(|(_, last)| last));
        // A lone cut and then a whole second without any sign: it was a hiccup.
        let calm = |d: Option<Duration>| d.is_none_or(|d| d >= SECOND);
        if let Some(to) = self.bounce.map(|to| to.min(self.maximum))
            && to > self.target
            && calm(quiet)
            && calm(since(self.cut))
        {
            if since(self.raised).is_some_and(|d| d < Self::BOUNCE_STEP) {
                return None;
            }
            self.target = pct(self.target, 150).min(to);
            self.raised = Some(now);
            self.bounce = Some(to).filter(|to| *to > self.target);
            return Some(Reason::Stable);
        }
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
        // An encoder at its coarsest sends more than it is asked to. When all of that arrives, the
        // limit is gone.
        if pct(self.target, 140) < self.received && self.ceiling.is_some_and(|c| c < self.received)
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
                || now.saturating_duration_since(near) < self.patience
                || waited.is_some_and(|d| d < SECOND)
            {
                return None;
            }
            // Small steps find a limit that did not move. The further they get, the longer they are.
            self.climbed += 1;
            pct(
                self.target,
                105 + 5 * u64::from((self.climbed - 1) / 2).min(3),
            )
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
            self.older.unwrap_or(self.flow.target()).min(self.maximum)
        } else {
            self.maximum
        }
    }
    /// Returns true when the maximum changed. `refit` then gives the encoder its new bitrate.
    pub fn set_maximum(&mut self, maximum: u32) -> bool {
        if maximum == self.maximum {
            return false;
        }
        self.maximum = maximum;
        self.flow.set_maximum(maximum);
        true
    }
    pub fn limited(&self) -> bool {
        self.target() < self.maximum
    }
    /// See `Flow::rhythm`.
    pub fn rhythm(&self, now: Instant) -> (u32, bool) {
        self.flow.rhythm(self.target(), self.limited(), now)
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
        /// The first 14 KB of a frame are never held back.
        free: bool,
    }
    struct Frame {
        needed: usize,
        got: usize,
        key: bool,
        wire: usize,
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
        /// Most that the picture needs, in kbps, whatever the encoder is allowed.
        pub scene: u32,
        /// Least that the encoder can use for it.
        pub least: u32,
        /// Size of a keyframe, in ordinary frames. NVENC keeps it near one, others do not.
        pub key: usize,
        /// The congestion window of quinn grows without end while the stream does not fill it, so in
        /// practice nothing waits in this machine.
        pub open: bool,
        /// When the first frame leaves.
        pub first: u64,
        /// From when to when the link keeps what it has, without losing any of it.
        pub held: (u64, u64),
    }
    impl Default for Link {
        fn default() -> Self {
            Self {
                kbps: Box::new(|_| 200_000),
                one_way: Box::new(|_| 28),
                queue: 400_000,
                noise: 0,
                activity: Box::new(|_| 100),
                scene: u32::MAX,
                least: 0,
                key: 5,
                open: true,
                first: 0,
                held: (0, 0),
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
        let mut burst = Allowance::default();
        let (mut rtt, mut id) = (2. * (link.one_way)(0) as f64, 0u32);
        let mut delivered = [0usize; 7];
        let (mut key_at, mut asked, mut broken) = (Some(0u64), 0u64, false);
        let mut holding = false;
        let mut client = Report::default();
        let (mut next, mut shown) = (0u32, 0u64);
        for now in 0..length {
            // Encoder.
            if now >= link.first && now * 60 / 1000 != (now + 1) * 60 / 1000 {
                let mut key = key_at.is_some_and(|t| now >= t);
                let mut skip = holding && !key;
                if let Control::New(flow, _) = &mut control {
                    match flow.room((buffer.len() + outbox.len()) * PACKET, when(now)) {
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
                let video = video_kbps(target, fec).max(link.least).min(link.scene);
                let mut bytes = (video as usize * 125 / 60) * (link.activity)(now) as usize / 100;
                if key {
                    key_at = None;
                    holding = false;
                    bytes = (video as usize * 125 / 60) * link.key;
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
                        wire: needed + parity,
                        made: now,
                    },
                );
                for i in 0..if skip { 0 } else { needed + parity } {
                    outbox.push_back(Packet {
                        free: i * PACKET < 14 * 1024,
                        frame: id,
                        made: now,
                        entered: 0,
                    });
                }
                id += 1;
            }
            // Pacer, then the QUIC queue, which forgets the oldest.
            let (rhythm, limited) = match &control {
                Control::New(flow, _) => flow.rhythm(target, target < maximum, when(now)),
                Control::Old(_) => (target, target < maximum),
            };
            let (key, size) = outbox
                .front()
                .and_then(|p| frames.get(&p.frame))
                .map_or((false, 0), |f| (f.key, f.wire * PACKET));
            let speeds = Pace::of(rhythm, limited, key, true, size);
            let mut spent = false;
            pace += i64::from(speeds.slow) / 8;
            while let Some(p) = outbox.front()
                && (pace > 0 || !spent && p.free)
            {
                let fits = burst.take(PACKET, rhythm, when(now));
                spent = !fits;
                if !fits && pace <= 0 {
                    break;
                }
                let cost = match fits {
                    true => PACKET as i64 * i64::from(speeds.slow) / i64::from(speeds.fast),
                    false => PACKET as i64,
                };
                pace = (pace - cost).max(-(PACKET as i64));
                buffer.extend(outbox.pop_front());
                if let Control::New(flow, _) = &mut control {
                    flow.sent(PACKET, when(now));
                }
                if buffer.len() * PACKET > BUFFER {
                    buffer.pop_front();
                }
            }
            pace = pace.min(i64::from(speeds.slow) / 8);
            // BBR lets two round trips of the best recent rate fly.
            if now % 100 == 0 {
                delivered.rotate_right(1);
                delivered[0] = 0;
            }
            let window = if link.open {
                usize::MAX / 2
            } else if now < 700 {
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
            if !(link.held.0..link.held.1).contains(&now) {
                credit += i64::from((link.kbps)(now)) / 8;
            }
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
        assert!(now.frozen <= 300 && now.longest <= 400, "{now:?}");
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

    /// Measured on a real session: 53 Mbps allowed, a picture that needs 23, and a link that falls to
    /// 12 for a while.
    #[test]
    fn a_picture_that_uses_half_of_its_rate_still_fits_a_slower_link() {
        for (scene, limit, queue) in [
            (23_000, 12_000, 225_000),
            (23_000, 12_000, 60_000),
            (8_000, 5_000, 94_000),
            (23_000, 18_000, 337_000),
            (4_000, 2_500, 47_000),
        ] {
            for key in [1, 5] {
                let link = Link {
                    key,
                    kbps: Box::new(move |t| {
                        if (10_000..28_000).contains(&t) {
                            limit
                        } else {
                            100_000
                        }
                    }),
                    queue,
                    scene,
                    open: true,
                    ..Default::default()
                };
                let o = run(53_000, new(53_000), &link, 60_000);
                assert!(o.frozen < 1_200, "{scene} {limit} {queue} {key} {o:?}");
                // Trying for more goes a little over it for a moment.
                let under = |t| o.at(t) <= limit * 112 / 100;
                assert!((16_500..28_000).step_by(100).all(under), "{:?}", o.changes);
                // Free again, it comes back in seconds.
                assert!(o.at(48_000) >= scene, "{:?}", o.changes);
            }
        }
    }

    /// Measured too: NVENC does not go below 6.5 Mbps on a busy 2880x1808 picture.
    #[test]
    fn a_rate_below_what_the_encoder_can_do_does_not_last() {
        let link = Link {
            key: 1,
            kbps: stepped(&[(0, 100_000), (6_000, 4_000), (18_000, 100_000)]),
            queue: 75_000,
            scene: 23_000,
            least: 5_900,
            ..Default::default()
        };
        let o = run(53_000, new(53_000), &link, 50_000);
        assert!(o.at(25_000) > 5_000, "{:?}", o.changes);
        assert!(o.at(35_000) > 23_000, "{:?}", o.changes);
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
        assert!(o.frozen < 500, "{o:?}");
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
                assert!(now.frozen < length + 1_500, "{now:?}");
                assert!(now.last < back, "{:?}", now.changes);
            }
        }
    }

    /// From a real session: 53 Mbps allowed, 28 ms each way, and a link that holds packets for a
    /// moment right after the first frame. It ended at 7 Mbps and took 14 s to come back.
    #[test]
    fn a_pause_at_the_start_costs_little_and_not_for_long() {
        for (key, scene, first, after, length, queue) in [
            (5, 53_000, 510, 40, 400, 8_000_000),
            (5, 16_000, 540, 0, 160, 400_000),
            (2, 16_000, 480, 0, 200, 400_000),
            (2, 16_000, 450, 0, 240, 400_000),
            (1, 30_000, 570, 0, 120, 400_000),
            (2, 3_000, 480, 0, 600, 8_000_000),
        ] {
            let end = first + after + length;
            let link = Link {
                key,
                scene,
                first,
                held: (first + after, end),
                queue,
                ..Default::default()
            };
            let o = run(53_000, new(53_000), &link, end + 3_100);
            let least = *o.track.iter().min().unwrap();
            assert!(
                least >= scene / 2 && o.last >= 47_700,
                "{key} {scene} {first} {after} {length} {:?}",
                o.changes
            );
        }
    }

    #[test]
    fn a_lone_cut_is_undone_as_soon_as_the_link_is_calm() {
        for (held, queue) in [((5_000, 5_400), 400_000), ((5_000, 5_200), 200_000)] {
            let link = Link {
                held,
                queue,
                key: 2,
                ..Default::default()
            };
            let o = run(53_000, new(53_000), &link, 12_000);
            let (cut, low) = o.changes[0];
            assert!(low < 40_000, "{:?}", o.changes);
            assert_eq!(o.at(cut + 1_000), low, "a whole second of calm comes first");
            assert_eq!(o.at(cut + 2_500), 53_000, "{:?}", o.changes);
            assert_eq!(o.last, 53_000);
        }
    }

    #[test]
    fn a_refused_return_is_not_repeated() {
        let link = Link {
            kbps: stepped(&[(0, 100_000), (5_000, 0), (5_700, 42_000)]),
            key: 2,
            ..Default::default()
        };
        let o = run(53_000, new(53_000), &link, 30_000);
        let mut was = 53_000;
        let mut leaps = 0;
        for (_, kbps) in &o.changes {
            leaps += u32::from(*kbps > was * 120 / 100);
            was = *kbps;
        }
        assert_eq!(leaps, 1, "{:?}", o.changes);
        assert!(o.at(12_000) < 42_000 && o.last > 30_000, "{:?}", o.changes);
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
    fn report_starts_like_the_old_one() {
        let r = Report {
            seq: 7,
            useful: 1 << 40,
            lost: 3,
            ..Report::default()
        };
        let stats = engine::packet::Stats {
            bytes: r.useful,
            lost: r.lost,
            ..Default::default()
        };
        assert_eq!(r.packet()[..17], crate::adaptive::feedback(7, &stats)[..]);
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
    fn a_rate_counts_only_the_time_with_traffic() {
        let (mut flow, t0) = (Flow::new(53_000), Instant::now());
        let (ms, rtt) = (Duration::from_millis, Duration::from_millis(56));
        let mut raw = 0;
        let mut seen = 0;
        // 16 Mbps in frames, from 470 ms on and again after two still seconds.
        for now in 0..5_000u32 {
            let (busy, at) = (|t| matches!(t, 470..2_000 | 4_000..), t0 + ms(now.into()));
            if busy(now) && now % 16 == 0 {
                flow.sent(32_000, at);
            }
            if now >= 56 && busy(now - 56) && (now - 56) % 16 == 0 {
                raw += 32_000;
            }
            if now % 150 == 0 {
                let r = Report {
                    seq: now / 150 + 1,
                    clock_ms: now,
                    raw,
                    ..Default::default()
                };
                assert_eq!(flow.report(r, rtt, 0, at), None);
                // The first 100 ms say too little.
                if busy(now) && busy(now.saturating_sub(156)) {
                    seen += 1;
                    assert!(
                        (13_000..20_000).contains(&flow.received),
                        "{now} {}",
                        flow.received
                    );
                }
            }
        }
        assert!(seen > 10 && flow.target() == 53_000);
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
    fn frames_stop_while_a_full_queue_on_the_way_empties() {
        let (mut flow, t0) = (Flow::new(40_000), Instant::now());
        let ms = Duration::from_millis;
        // 40 Mbps leave and 20 arrive, with losses and 200 ms of queue.
        for i in 0..12u32 {
            let now = t0 + ms(150) * i;
            flow.sent(750_000, now);
            let r = Report {
                seq: i + 1,
                clock_ms: 150 * i,
                raw: 375_000 * u64::from(i),
                lost: 3 * i.saturating_sub(4),
                ..Default::default()
            };
            let rtt = if i < 4 { ms(50) } else { ms(250) };
            if flow.report(r, rtt, 0, now).is_some() {
                assert!(flow.draining());
                assert_eq!(flow.room(0, now + ms(190)), Room::Skip);
                assert_eq!(flow.room(0, now + ms(200)), Room::Restart);
                assert_eq!(flow.room(0, now + ms(201)), Room::Send);
                return;
            }
        }
        panic!("the rate never went down");
    }

    #[test]
    fn frames_stop_while_the_local_queue_drains() {
        let (mut flow, now) = (Flow::new(40_000), Instant::now());
        // 40 Mbps move 1 MB in 200 ms.
        assert_eq!(flow.room(900_000, now), Room::Send);
        assert_eq!(flow.room(1_100_000, now), Room::Skip);
        assert_eq!(flow.room(300_000, now), Room::Skip);
        assert!(flow.draining());
        assert_eq!(flow.room(100_000, now), Room::Restart);
        assert_eq!(flow.room(100_000, now), Room::Send);
        // A slow link does not turn one large frame into a queue.
        flow.received = 1_000;
        assert_eq!(flow.room(60_000, now), Room::Send);
    }
}

#[test]
fn a_new_maximum_moves_the_target_and_the_encoder() {
    let now = Instant::now();
    let mut governor = Governor::new(30_000, true, 10);
    assert!(!governor.set_maximum(30_000));
    assert!(governor.set_maximum(20_000));
    assert_eq!(governor.target(), 20_000);
    assert_eq!(governor.refit(10, now), Some(video_kbps(20_000, 10)));
    governor.older_target(25_000, Reason::Stable);
    assert_eq!(governor.target(), 20_000);
}
