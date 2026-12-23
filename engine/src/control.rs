//! Cumulative motion is carried in every authenticated snapshot. Never replay stale motion.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub seq: u32,
    pub held: u8,
    pub x: i32,
    pub y: i32,
    pub focused: bool,
}
#[derive(Default, Debug, Clone, Copy, PartialEq)]
pub struct Change {
    pub held: u8,
    pub dx: i32,
    pub dy: i32,
}
impl Snapshot {
    pub fn encode(self) -> [u8; 15] {
        let mut p = [0; 15];
        p[..4].copy_from_slice(&self.seq.to_be_bytes());
        p[4] = 6;
        p[5] = self.held & 127;
        p[6..10].copy_from_slice(&self.x.to_be_bytes());
        p[10..14].copy_from_slice(&self.y.to_be_bytes());
        p[14] = u8::from(self.focused);
        p
    }
    pub fn read(p: &[u8]) -> Option<Self> {
        if p.len() != 15 || p[4] != 6 || p[14] > 1 || p[5] > 127 {
            return None;
        }
        Some(Self {
            seq: u32::from_be_bytes(p[..4].try_into().ok()?),
            held: p[5],
            x: i32::from_be_bytes(p[6..10].try_into().ok()?),
            y: i32::from_be_bytes(p[10..14].try_into().ok()?),
            focused: p[14] == 1,
        })
    }
}
#[derive(Default)]
pub struct Receiver {
    last: Option<Snapshot>,
}
impl Receiver {
    pub fn reset(&mut self) -> Change {
        if let Some(v) = self.last.as_mut() {
            v.held = 0;
            v.focused = false
        }
        Change::default()
    }
    pub fn apply(&mut self, s: Snapshot, focus: bool) -> Option<Change> {
        let prev = self.last.unwrap_or_default();
        if self.last.is_some() && (s.seq.wrapping_sub(prev.seq) as i32) <= 0 {
            return None;
        }
        self.last = Some(s);
        if !focus || !s.focused {
            return Some(self.reset());
        }
        // Preserve the unconsumed part of a burst across later snapshots.
        // Do not accumulate more than eight bounded steps from untrusted input.
        let step = |target: i32, previous: i32| {
            let delta = if prev.focused {
                target.wrapping_sub(previous).clamp(-4096, 4096)
            } else {
                0
            };
            let sent = delta.clamp(-512, 512);
            (sent, target.wrapping_sub(delta - sent))
        };
        let (dx, x) = step(s.x, prev.x);
        let (dy, y) = step(s.y, prev.y);
        self.last = Some(Snapshot { x, y, ..s });
        Some(Change {
            held: s.held,
            dx,
            dy,
        })
    }
}
/// Byte 19 of a pointer packet says that bytes 20..24 count the button changes.
const EDGE_MARK: usize = 19;

fn pointer_buttons(p: &[u8; 24]) -> u8 {
    if p[14] == 1 {
        p[15] & 3 | p[18] & 28
    } else {
        0
    }
}

/// Client side of the count. Both copies of a packet carry the same number.
#[derive(Default)]
pub struct EdgeStamp {
    count: u32,
    held: u8,
}

impl EdgeStamp {
    pub fn stamp(&mut self, p: &mut [u8; 24]) {
        if p[4] != 10 {
            return;
        }
        let held = pointer_buttons(p);
        if held != self.held {
            self.held = held;
            self.count = self.count.wrapping_add(1);
        }
        p[EDGE_MARK] = 1;
        p[EDGE_MARK + 1..].copy_from_slice(&self.count.to_be_bytes());
    }
}

/// Host side. Buttons change one numbered edge at a time, so a lost or late copy
/// never drops or repeats a click. Older clients send no count.
#[derive(Default)]
pub struct Edges {
    count: u32,
    held: u8,
}

impl Edges {
    pub fn count(p: &[u8]) -> Option<u32> {
        let p: &[u8; 24] = p.try_into().ok()?;
        (p[4] == 10 && p[EDGE_MARK] == 1).then(|| u32::from_be_bytes([p[20], p[21], p[22], p[23]]))
    }
    /// True when this packet brings the buttons forward. A datagram may only bring the next
    /// edge; the ordered channel brings every one. Losing focus drops what was pending.
    pub fn take(&mut self, p: &[u8], ordered: bool) -> bool {
        let (Some(count), Ok(p)) = (Self::count(p), <&[u8; 24]>::try_from(p)) else {
            return false;
        };
        let ahead = count.wrapping_sub(self.count) as i32;
        if ahead <= 0 || (ahead > 1 && !ordered && p[14] == 1) {
            return false;
        }
        self.count = count;
        self.held = pointer_buttons(p);
        true
    }
    pub fn held(&self) -> u8 {
        self.held
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Turn {
    Same,
    Switched,
    /// A late copy from before the last mode switch.
    Stale,
}

/// Relative or absolute pointer. Only a newer packet may change it.
#[derive(Default)]
pub struct Mode {
    relative: bool,
    last_seq: Option<u32>,
}

impl Mode {
    pub fn relative(&self) -> bool {
        self.relative
    }
    pub fn see(&mut self, seq: u32, relative: bool) -> Turn {
        let newer = self
            .last_seq
            .is_none_or(|prev| (seq.wrapping_sub(prev) as i32) > 0);
        if newer {
            self.last_seq = Some(seq);
        }
        match (relative != self.relative, newer) {
            (false, _) => Turn::Same,
            (true, false) => Turn::Stale,
            (true, true) => {
                self.relative = relative;
                Turn::Switched
            }
        }
    }
}

// The player and the XInput-to-keyboard mapper each start their own sequence.
#[derive(Default)]
pub struct Sources {
    receivers: [Receiver; 2],
    seen: [Option<std::time::Instant>; 2],
    keys: [u8; 2],
    buttons: u8,
}

#[derive(Debug, PartialEq)]
pub struct Event {
    pub motion: Change,
    pub pointer: bool,
    pub absolute: bool,
    pub buttons: u8,
    pub focused: bool,
}

impl Sources {
    pub fn held(&self) -> u8 {
        self.keys[0] | self.keys[1]
    }
    pub fn pointer_active(&self) -> bool {
        self.seen[1].is_some()
    }
    pub fn active(&self) -> bool {
        self.seen.iter().any(Option::is_some)
    }

    pub fn expire(&mut self, now: std::time::Instant, foreground: bool) {
        self.expire_with(now, foreground, std::time::Duration::from_millis(120));
    }

    pub fn expire_with(
        &mut self,
        now: std::time::Instant,
        foreground: bool,
        timeout: std::time::Duration,
    ) {
        for i in 0..2 {
            if self.seen[i]
                .is_some_and(|at| !foreground || now.saturating_duration_since(at) >= timeout)
            {
                self.seen[i] = None;
                self.keys[i] = 0;
                self.receivers[i].reset();
                if i == 1 {
                    self.buttons = 0;
                }
            }
        }
    }

    pub fn receive(
        &mut self,
        p: &[u8],
        foreground: bool,
        now: std::time::Instant,
    ) -> Option<Event> {
        self.receive_with_timeout(p, foreground, now, std::time::Duration::from_millis(120))
    }

    pub fn receive_with_timeout(
        &mut self,
        p: &[u8],
        foreground: bool,
        now: std::time::Instant,
        timeout: std::time::Duration,
    ) -> Option<Event> {
        let pointer = matches!(p.len(), 18 | 24) && p[4] == 10;
        let mut wire = [0; 15];
        let payload = if pointer {
            if p[15] > 3 || p[16] > 1 {
                return None;
            }
            wire.copy_from_slice(&p[..15]);
            wire[4] = 6;
            &wire[..]
        } else {
            p
        };
        let state = Snapshot::read(payload)?;
        let absolute = pointer && p[16] == 1;
        if absolute && (!(0..=65535).contains(&state.x) || !(0..=65535).contains(&state.y)) {
            return None;
        }
        self.expire_with(now, foreground, timeout);
        let i = usize::from(pointer);
        let focused = foreground && state.focused;
        let mut motion = self.receivers[i].apply(state, foreground && !absolute)?;
        self.seen[i] = focused.then_some(now);
        self.keys[i] = if focused { state.held } else { 0 };
        motion.held = self.held();
        if pointer {
            self.buttons = if focused { p[15] } else { 0 };
            if absolute && focused {
                motion.dx = state.x;
                motion.dy = state.y;
            }
        }
        Some(Event {
            motion,
            pointer,
            absolute,
            buttons: self.buttons,
            focused,
        })
    }
}

#[test]
fn cumulative_loss_duplicate_wrap_and_blur() {
    let mut rx = Receiver::default();
    let mut s = Snapshot {
        seq: u32::MAX - 1,
        focused: true,
        held: 3,
        x: i32::MAX - 5,
        y: 1,
    };
    assert_eq!(Snapshot::read(&s.encode()), Some(s));
    assert_eq!(rx.apply(s, true).unwrap().dx, 0);
    assert!(rx.apply(s, true).is_none());
    s.seq = 1;
    s.x = s.x.wrapping_add(18);
    s.y = -6;
    assert_eq!(
        rx.apply(s, true),
        Some(Change {
            held: 3,
            dx: 18,
            dy: -7
        })
    );
    assert_eq!(rx.reset().held, 0);
    s.seq = 2;
    s.x = 100;
    assert_eq!(rx.apply(s, true).unwrap().dx, 0);
    s.seq = 3;
    assert_eq!(rx.apply(s, false), Some(Change::default()));
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    fn packet(seq: u32, held: u8, buttons: u8, x: i32, absolute: bool) -> [u8; 24] {
        let s = Snapshot {
            seq,
            held,
            x,
            y: 1,
            focused: true,
        };
        let mut p = [0; 24];
        p[..15].copy_from_slice(&s.encode());
        p[4] = 10;
        p[15] = buttons;
        p[16] = absolute.into();
        p
    }
    /// The client stamps a packet for each button state.
    fn clicks(states: &[u8]) -> Vec<[u8; 24]> {
        let mut stamp = EdgeStamp::default();
        states
            .iter()
            .zip(1..)
            .map(|(&buttons, seq)| {
                let mut p = packet(seq, 0, buttons & 3, 0, false);
                p[18] = buttons & 28;
                stamp.stamp(&mut p);
                p
            })
            .collect()
    }
    /// The button states the host goes through.
    fn replay(arrivals: &[([u8; 24], bool)]) -> Vec<u8> {
        let mut edges = Edges::default();
        let mut states = Vec::new();
        for (p, ordered) in arrivals {
            if edges.take(p, *ordered) {
                states.push(edges.held());
            }
        }
        states
    }
    #[test]
    fn a_lost_press_comes_back_from_the_ordered_copy_once() {
        let p = clicks(&[1, 0]);
        let states = replay(&[(p[1], false), (p[0], true), (p[1], true)]);
        assert_eq!(states, [1, 0]);
    }
    #[test]
    fn edges_apply_once_in_order_and_with_duplicates() {
        let p = clicks(&[1, 1, 0, 1, 0]);
        let both: Vec<_> = p.iter().flat_map(|&p| [(p, false), (p, true)]).collect();
        assert_eq!(replay(&both), [1, 0, 1, 0]);
        let late: Vec<_> = both.iter().chain(&both).copied().collect();
        assert_eq!(replay(&late), [1, 0, 1, 0]);
        // Movement after a lost press brings the press, which is the next edge.
        assert_eq!(replay(&[(p[1], false), (p[0], true)]), [1]);
    }
    #[test]
    fn two_buttons_together_and_one_at_a_time() {
        let p = clicks(&[3, 0]);
        assert_eq!(replay(&[(p[1], false), (p[0], true), (p[1], true)]), [3, 0]);
        let p = clicks(&[1, 1 | 8, 8, 0]);
        let states = replay(&[
            (p[2], false),
            (p[0], true),
            (p[1], true),
            (p[3], false),
            (p[2], true),
            (p[3], true),
        ]);
        assert_eq!(states, [1, 9, 8, 0]);
    }
    #[test]
    fn losing_focus_drops_the_pending_edges() {
        let mut stamp = EdgeStamp::default();
        let mut sent = |seq, buttons, focused: bool| {
            let mut p = packet(seq, 0, buttons, 0, false);
            p[14] = focused.into();
            stamp.stamp(&mut p);
            p
        };
        let (down, up, blur) = (sent(1, 1, true), sent(2, 0, true), sent(3, 0, false));
        assert_eq!(replay(&[(blur, false), (down, true), (up, true)]), [0]);
        // A client without the count changes nothing here.
        assert!(replay(&[(packet(1, 0, 1, 0, false), true)]).is_empty());
    }
    #[test]
    fn a_late_copy_never_switches_the_mode_back() {
        let mut mode = Mode::default();
        assert_eq!(mode.see(u32::MAX, true), Turn::Switched);
        assert_eq!(mode.see(2, true), Turn::Same);
        // An older packet in the same mode must not move the mark back.
        assert_eq!(mode.see(u32::MAX, true), Turn::Same);
        assert_eq!(mode.see(1, false), Turn::Stale);
        assert!(mode.relative());
        assert_eq!(mode.see(3, false), Turn::Switched);
    }
    #[test]
    fn independent_sequences_and_expiry() {
        let mut rx = Sources::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let pad = |seq| {
            Snapshot {
                seq,
                held: 3,
                focused: true,
                ..Default::default()
            }
            .encode()
        };
        rx.receive(&packet(900, 6, 3, 0, false), true, start)
            .unwrap();
        let e = rx.receive(&pad(1), true, at(30)).unwrap();
        assert_eq!((e.motion.held, e.buttons), (7, 3));
        assert!(
            rx.receive(&packet(899, 0, 0, 0, false), true, at(117))
                .is_none()
        );
        let e = rx.receive(&pad(2), true, at(120)).unwrap();
        assert_eq!((e.motion.held, e.buttons), (3, 0));
        assert!(!rx.pointer_active());
        rx.receive(&packet(901, 6, 1, 0, false), true, at(180))
            .unwrap();
        rx.expire(at(240), true);
        assert_eq!(rx.held(), 6);
        assert!(rx.pointer_active());
        rx.expire(at(241), false);
        assert_eq!(rx.held(), 0);
        assert!(!rx.active());
        assert!(rx.receive(&pad(2), true, at(250)).is_none());
    }
    #[test]
    fn loss_duplicates_reordering_and_coordinate_wrap() {
        let mut rx = Sources::default();
        let mut now = Instant::now();
        let mut s = Snapshot {
            seq: u32::MAX - 5,
            x: i32::MAX - 100,
            y: i32::MIN + 1,
            focused: true,
            ..Default::default()
        };
        rx.receive(&s.encode(), true, now).unwrap();
        let mut total = (0, 0);
        for i in 1..=1000 {
            let old = s.encode();
            s.seq = s.seq.wrapping_add(1);
            if i <= 990 {
                s.x = s.x.wrapping_add(181);
                s.y = s.y.wrapping_sub(143);
            }
            now += Duration::from_millis(7);
            if i % 9 != 0 && i <= 990 {
                continue;
            }
            let e = rx.receive(&s.encode(), true, now).unwrap();
            assert!(e.motion.dx.abs() <= 512 && e.motion.dy.abs() <= 512);
            total.0 += e.motion.dx;
            total.1 += e.motion.dy;
            assert!(rx.receive(&s.encode(), true, now).is_none());
            assert!(rx.receive(&old, true, now).is_none());
            if i <= 990 && i % 9 == 0 {
                for _ in 0..3 {
                    s.seq = s.seq.wrapping_add(1);
                    let e = rx.receive(&s.encode(), true, now).unwrap();
                    total.0 += e.motion.dx;
                    total.1 += e.motion.dy;
                }
            }
        }
        assert_eq!(total, (181 * 990, -143 * 990));
    }
    #[test]
    fn cancel_residual_on_blur_timeout_and_absolute_mode() {
        for mode in 0..3 {
            let mut rx = Sources::default();
            let t = Instant::now();
            rx.receive(&packet(1, 1, 1, 0, false), true, t).unwrap();
            let burst = rx.receive(&packet(2, 1, 1, 3000, false), true, t).unwrap();
            assert_eq!(burst.motion.dx, 512);
            match mode {
                0 => rx.expire(t, false),
                1 => rx.expire(t + Duration::from_millis(120), true),
                _ => {
                    let e = rx.receive(&packet(3, 0, 0, 65000, true), true, t).unwrap();
                    assert_eq!(e.motion.dx, 65000);
                }
            }
            let e = rx
                .receive(
                    &packet(4, 0, 0, 3000, false),
                    true,
                    t + Duration::from_millis(if mode == 1 { 121 } else { 1 }),
                )
                .unwrap();
            assert_eq!(e.motion, Change::default());
        }
    }
    #[test]
    fn reject_malformed_before_advancing_sequence() {
        let t = Instant::now();
        let mut rx = Sources::default();
        for bad in [
            packet(1, 1, 1, -1, true),
            packet(1, 1, 1, 65536, true),
            packet(1, 1, 4, 0, false),
        ] {
            assert!(rx.receive(&bad, true, t).is_none());
        }
        let mut valid = packet(1, 1, 1, 42, true);
        valid[16] = 2;
        assert!(rx.receive(&valid, true, t).is_none());
        valid[16] = 1;
        assert!(rx.receive(&valid, true, t).is_some());
    }
    #[test]
    fn custom_timeout_keeps_pointer_across_wan_gap() {
        let t = Instant::now();
        let timeout = Duration::from_millis(250);
        let mut rx = Sources::default();
        let e1 = rx
            .receive_with_timeout(&packet(1, 0, 1, 100, true), true, t, timeout)
            .unwrap();
        assert_eq!(e1.buttons, 1);
        rx.expire_with(t + Duration::from_millis(180), true, timeout);
        assert!(rx.pointer_active());
        let e2 = rx
            .receive_with_timeout(
                &packet(2, 0, 1, 200, true),
                true,
                t + Duration::from_millis(180),
                timeout,
            )
            .unwrap();
        assert_eq!((e2.motion.dx, e2.buttons), (200, 1));
        rx.expire_with(t + Duration::from_millis(430), true, timeout);
        assert!(!rx.pointer_active());
    }
}
