//! Order of the numbered sound datagrams: what arrived, what is missing and what came too late.

/// Sound packets carry 5 ms. Going back more than a second means the sender started counting again.
const RESTART: i32 = -200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arrival {
    /// In order, after `0` or more packets that never came.
    Next(u32),
    Restart,
    /// Repeated, or overtaken by a newer packet that already played.
    Late,
}

/// `lost` counts a packet as soon as a newer one arrives, so it includes the late ones.
#[derive(Debug, Default)]
pub struct Sequence {
    last: Option<u32>,
    pub received: u64,
    pub lost: u64,
    pub late: u64,
}
impl Sequence {
    pub fn accept(&mut self, id: u32) -> Arrival {
        let step = self.last.map_or(1, |last| id.wrapping_sub(last) as i32);
        if step <= 0 && step > RESTART {
            self.late += 1;
            return Arrival::Late;
        }
        self.last = Some(id);
        self.received += 1;
        if step <= 0 {
            return Arrival::Restart;
        }
        let missing = step as u32 - 1;
        self.lost += u64::from(missing);
        Arrival::Next(missing)
    }
    /// What the phones show, in the language of their screens.
    pub fn summary(&self) -> String {
        format!("{:.2}% perdido · {} fora de hora", self.loss(), self.late).replacen('.', ",", 1)
    }
    /// Share of the packets that did not arrive in time, in percent.
    pub fn loss(&self) -> f64 {
        self.lost as f64 * 100. / (self.received + self.lost).max(1) as f64
    }
}

#[test]
fn counts_gaps_late_packets_and_restarts() {
    let mut s = Sequence::default();
    assert_eq!(s.accept(7), Arrival::Next(0));
    assert_eq!(s.accept(8), Arrival::Next(0));
    assert_eq!(s.accept(11), Arrival::Next(2));
    assert_eq!(s.accept(9), Arrival::Late);
    assert_eq!(s.accept(11), Arrival::Late);
    assert_eq!(s.accept(12), Arrival::Next(0));
    assert_eq!((s.received, s.lost, s.late), (4, 2, 2));
    assert!((s.loss() - 100. / 3.).abs() < 0.001);
    assert_eq!(s.summary(), "33,33% perdido · 2 fora de hora");

    // The counter wraps without looking like a restart.
    let mut s = Sequence::default();
    s.accept(u32::MAX);
    assert_eq!(s.accept(1), Arrival::Next(1));

    let mut s = Sequence::default();
    s.accept(5000);
    assert_eq!(s.accept(0), Arrival::Restart);
    assert_eq!(s.accept(1), Arrival::Next(0));
    assert_eq!((s.lost, s.late), (0, 0));
}
