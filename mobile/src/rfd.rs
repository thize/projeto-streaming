//! Video in datagrams (`RFD1`), received as the desktop client does.
use super::Emit;
use anyhow::{Result, bail};
use engine::fec;
use quinn::Connection;
use std::time::Duration;
use stream_access::quality::{Link, REPORT_STEP_MS, Report};
use tokio::time::Instant;

/// Looks again at unfinished frames and unanswered requests.
const SHORT: u64 = 5;
/// The watchdog and the reports of a quiet session: four wakes a second.
const IDLE: u64 = 250;
const FIRST_FRAME: u64 = 15_000;
const CAPTURE_BLOCKED: [u8; 6] = [0, 0, 0, 0, 25, 1];

pub struct Video {
    frames: fec::FrameReceiver,
    start: Instant,
    /// When the next timed look is due, in ms since `start`.
    next_tick: u64,
    ready: bool,
    blocked: bool,
    seen_frame: bool,
    last_frame: u64,
    last_datagram: u64,
    last_watchdog: u64,
    ended: Option<u64>,
    link: Option<Link>,
    link_seq: Option<u32>,
    /// Video bytes, with parity: all of them and those not yet in the measured rate.
    arrived: u64,
    unmeasured: u64,
    sequence: u32,
    next_report: u64,
    next_older_report: u64,
}

impl Video {
    pub fn new() -> Self {
        Self {
            frames: Default::default(),
            start: Instant::now(),
            next_tick: IDLE,
            ready: false,
            blocked: false,
            seen_frame: false,
            last_frame: 0,
            last_datagram: 0,
            last_watchdog: 0,
            ended: None,
            link: None,
            link_seq: None,
            arrived: 0,
            unmeasured: 0,
            sequence: 0,
            next_report: 0,
            next_older_report: 500,
        }
    }

    fn now(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    pub fn wake(&self) -> Instant {
        self.start + Duration::from_millis(self.next_tick)
    }

    pub fn take_bytes(&mut self) -> u64 {
        std::mem::take(&mut self.unmeasured)
    }

    /// True when the datagram was about the video. Sound and the rest stay with the caller.
    pub fn datagram(&mut self, d: &[u8], emit: &Emit<'_>) -> bool {
        let now = self.now();
        self.last_datagram = now;
        if d == CAPTURE_BLOCKED {
            if !self.blocked {
                self.blocked = true;
                emit(27, b"on");
            }
        } else if d.len() >= fec::HEADER_LEN && matches!(d[4], fec::KIND_DATA | fec::KIND_PARITY) {
            self.arrived += d.len() as u64;
            self.unmeasured += d.len() as u64;
            self.frames.push(d, now);
            self.ready |= self.frames.has_deliverable_frame();
        } else if let Some(link) = Link::parse(d, &mut self.link_seq) {
            if self.link.is_none_or(|old| old.target != link.target) {
                emit(24, link.target.event().as_bytes());
            }
            self.link = Some(link);
        } else {
            return false;
        }
        true
    }

    fn ask(&self, c: &Connection) {
        let request = fec::encode_idr_request(self.frames.last_delivered());
        let _ = c.send_datagram(request.to_vec().into());
    }

    /// The app dropped pictures or its decoder started over.
    pub fn lost_place(&mut self, c: &Connection) {
        let now = self.now();
        if self.frames.force_idr(now, c.rtt().as_millis() as u64) {
            self.ask(c);
        }
    }

    /// Runs after every wake: delivers, asks for what is missing and reports. `total` is the
    /// frame count that ends the session. True when nothing else is expected.
    pub fn turn(&mut self, c: &Connection, total: Option<u32>, emit: &Emit<'_>) -> Result<bool> {
        let now = self.now();
        if total.is_some() && self.ended.is_none() {
            self.ended = Some(now);
        }
        let ending = self.ended.is_some();
        let over = self.ended.is_some_and(|at| {
            now.saturating_sub(at) >= 250
                || total.is_some_and(|sent| self.frames.stats.delivered >= sent)
        });
        let tick = now >= self.next_tick;
        if std::mem::take(&mut self.ready) || tick || over {
            let rtt = c.rtt().as_millis() as u64;
            let (frames, keyframe) = self.frames.drain(now, rtt);
            if keyframe && !ending {
                self.ask(c);
            }
            if !frames.is_empty() {
                self.last_frame = now;
                self.seen_frame = true;
                if std::mem::take(&mut self.blocked) {
                    emit(27, b"off");
                }
                for frame in frames {
                    emit(5, &frame.data);
                }
            } else if tick
                && !ending
                && (self.frames.need_idr() || now.saturating_sub(self.last_frame) > 1500)
                && now.saturating_sub(self.last_datagram) < 2000
                && now.saturating_sub(self.last_watchdog) >= 500
                && self.frames.request_idr(now, rtt)
            {
                self.last_watchdog = now;
                self.ask(c);
            }
        }
        // The error a reliable session gives when the video channel never opens.
        if !self.seen_frame && !ending && now >= FIRST_FRAME {
            bail!("deadline has elapsed");
        }
        self.report(c, now);
        let pending =
            ending || (now.saturating_sub(self.last_datagram) < 2000 && self.frames.pending());
        if tick {
            self.next_tick = now + if pending { SHORT } else { IDLE };
        } else if pending {
            self.next_tick = self.next_tick.min(now + SHORT);
        }
        Ok(over)
    }

    /// No timer of its own: sound and video wake the session often enough.
    fn report(&mut self, c: &Connection, now: u64) {
        let full = self.link.is_some_and(|link| link.reports);
        let step = full && now >= self.next_report;
        let older = !full && now >= self.next_older_report;
        if now >= self.next_older_report {
            self.next_older_report = now + 500;
        }
        if !step && !older {
            return;
        }
        self.sequence = self.sequence.wrapping_add(1);
        let report = Report {
            seq: self.sequence,
            useful: self.frames.stats.bytes,
            lost: self.frames.stats.lost,
            raw: self.arrived,
            clock_ms: now as u32,
        }
        .packet();
        if step {
            self.next_report = now + REPORT_STEP_MS;
        }
        let length = if full { report.len() } else { 17 };
        let _ = c.send_datagram(report[..length].to_vec().into());
    }
}
