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
        if !(500..=100_000).contains(&kbps) {
            return None;
        }
        let reason = match p[5] {
            0 => Reason::Initial,
            1 => Reason::Congestion,
            2 => Reason::Stable,
            _ => return None,
        };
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
    fn malformed_reports_never_advance_the_sequence() {
        let mut rx = Receiver::default();
        let base = Target {
            kbps: 500,
            reason: Reason::Initial,
        };
        for len in 0..10 {
            assert_eq!(rx.accept(&base.packet(5)[..len]), None);
        }
        for kbps in [0, 499, 100_001, u32::MAX] {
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
