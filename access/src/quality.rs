//! Optional host-to-viewer status for reliable video sessions. No control authority.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Reason {
    Initial = 0,
    Congestion = 1,
    Stable = 2,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Target {
    pub kbps: u32,
    pub reason: Reason,
}

impl Target {
    pub fn packet(self, seq: u32) -> [u8; 10] {
        let mut p = [0; 10];
        p[..4].copy_from_slice(&seq.to_be_bytes());
        p[4] = 24;
        p[5] = self.reason as u8;
        p[6..].copy_from_slice(&self.kbps.to_be_bytes());
        p
    }
    pub fn event(self) -> String {
        let label = match self.reason {
            Reason::Initial => "initial",
            Reason::Congestion => "congestion",
            Reason::Stable => "stable",
        };
        format!("{} {label}", self.kbps)
    }
}

const KBPS: std::ops::RangeInclusive<u32> = 500..=500_000;

fn reason(value: u8) -> Option<Reason> {
    Some(match value {
        0 => Reason::Initial,
        1 => Reason::Congestion,
        2 => Reason::Stable,
        _ => return None,
    })
}

/// RFD1 hosts send this every second and on every change. `Target` plus what was chosen.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Link {
    pub target: Target,
    pub maximum: u32,
    /// The host reads the 29-byte report, with every byte that arrived.
    pub reports: bool,
}
impl Link {
    pub fn packet(self, seq: u32) -> [u8; 15] {
        let mut p = [0; 15];
        p[..10].copy_from_slice(&self.target.packet(seq));
        p[10] = u8::from(self.reports);
        p[11..].copy_from_slice(&self.maximum.to_be_bytes());
        p
    }
    /// `newest` keeps the sequence, so a late packet does not bring an old rate back.
    pub fn parse(p: &[u8], newest: &mut Option<u32>) -> Option<Self> {
        if p.len() != 15 || p[4] != 24 {
            return None;
        }
        let word = |at: usize| u32::from_be_bytes([p[at], p[at + 1], p[at + 2], p[at + 3]]);
        let (seq, kbps, maximum) = (word(0), word(6), word(11));
        if !KBPS.contains(&kbps)
            || !KBPS.contains(&maximum)
            || newest.is_some_and(|old| seq.wrapping_sub(old) as i32 <= 0)
        {
            return None;
        }
        let reason = reason(p[5])?;
        *newest = Some(seq);
        Some(Self {
            target: Target { kbps, reason },
            maximum,
            reports: p[10] & 1 != 0,
        })
    }
}

#[derive(Default)]
pub struct Receiver(Option<(u32, Target)>);
impl Receiver {
    /// Repeated snapshots repair a lost update without repeating UI events.
    pub fn accept(&mut self, p: &[u8]) -> Option<Target> {
        if p.len() != 10 || p[4] != 24 {
            return None;
        }
        let seq = u32::from_be_bytes(p[..4].try_into().ok()?);
        let kbps = u32::from_be_bytes(p[6..].try_into().ok()?);
        if !KBPS.contains(&kbps) {
            return None;
        }
        let reason = reason(p[5])?;
        if self
            .0
            .is_some_and(|(old, _)| seq.wrapping_sub(old) as i32 <= 0)
        {
            return None;
        }
        let next = Target { kbps, reason };
        let prior = self.0.replace((seq, next));
        (!prior.is_some_and(|(_, prev)| prev == next)).then_some(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip_loss_reorder_wrap_and_session_reset() {
        let mut rx = Receiver::default();
        let base = Target {
            kbps: 8000,
            reason: Reason::Initial,
        };
        let down = Target {
            kbps: 6400,
            reason: Reason::Congestion,
        };
        let up = Target {
            kbps: 7200,
            reason: Reason::Stable,
        };
        assert_eq!(base.packet(1), [0, 0, 0, 1, 24, 0, 0, 0, 31, 64]);
        assert_eq!(
            rx.accept(&base.packet(u32::MAX - 3)).unwrap().event(),
            "8000 initial"
        );
        assert_eq!(
            rx.accept(&down.packet(u32::MAX - 1)).unwrap().event(),
            "6400 congestion"
        );
        assert_eq!(rx.accept(&down.packet(u32::MAX)), None);
        assert_eq!(rx.accept(&base.packet(u32::MAX - 1)), None);
        assert_eq!(rx.accept(&up.packet(0)).unwrap().event(), "7200 stable");
        assert_eq!(rx.accept(&down.packet(0)), None);
        assert_eq!(Receiver::default().accept(&base.packet(0)), Some(base));
    }
    #[test]
    fn link_status_round_trip() {
        let link = Link {
            target: Target {
                kbps: 21_250,
                reason: Reason::Congestion,
            },
            maximum: 500_000,
            reports: true,
        };
        let mut newest = None;
        let p = link.packet(9);
        assert_eq!(Link::parse(&p, &mut newest), Some(link));
        assert_eq!(Link::parse(&p, &mut newest), None);
        assert_eq!(Link::parse(&link.packet(8), &mut newest), None);
        // The status of other transports and this one never mix.
        assert_eq!(Receiver::default().accept(&p), None);
        assert_eq!(Link::parse(&p[..10], &mut None), None);
        for (at, value) in [(4, 23), (5, 3), (6, 1), (11, 1)] {
            let mut bad = link.packet(10);
            bad[at] = value;
            assert_eq!(Link::parse(&bad, &mut newest), None);
        }
        assert_eq!(newest, Some(9));
        let quiet = Link {
            reports: false,
            ..link
        };
        assert_eq!(Link::parse(&quiet.packet(10), &mut newest), Some(quiet));
    }
    #[test]
    fn malformed_reports_never_advance_the_sequence() {
        let mut rx = Receiver::default();
        let base = Target {
            kbps: 500,
            reason: Reason::Initial,
        };
        for len in 0..10 {
            assert_eq!(rx.accept(&base.packet(5)[..len]), None);
        }
        for kbps in [0, 499, 500_001, u32::MAX] {
            assert_eq!(rx.accept(&Target { kbps, ..base }.packet(5)), None);
        }
        for (at, value) in [(4, 2), (5, 3)] {
            let mut p = base.packet(5);
            p[at] = value;
            assert_eq!(rx.accept(&p), None);
        }
        assert_eq!(rx.accept(&base.packet(1)), Some(base));
    }
}
