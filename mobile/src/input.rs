//! Bounded input queue. A slow link may skip intermediate movement, never a press or a release.
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::Notify;

const LIMIT: usize = 128;
/// The computer releases every key after 500 ms without news.
pub const KEEPALIVE: Duration = Duration::from_millis(150);
/// A pointer position that only went by datagram is sent once more after this long.
const AGAIN: Duration = Duration::from_millis(40);
// The interface renews this from its own thread: a frozen or hidden one stops holding keys.
const LEASE: Duration = Duration::from_millis(500);
type Packet = [u8; 24];

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    Full,
    Closed,
}

#[derive(Default)]
struct State {
    // The flag marks pure movement, the only kind that a newer one may replace.
    queue: VecDeque<(Packet, bool)>,
    mouse: Option<[u8; 4]>,
    pads: [Option<[u8; 5]>; 4],
    full: bool,
    closed: bool,
}

impl State {
    /// Records what the packet holds and tells if only positions differ from the one before it.
    fn movement(&mut self, p: &Packet) -> bool {
        match p[4] {
            // Keys, focus, buttons and mode. The position is cumulative, so the newest one has it all.
            10 => {
                let held = [p[5], p[14], p[15], p[16]];
                self.mouse.replace(held) == Some(held)
            }
            // Attached, buttons and triggers: only the sticks are movement.
            7 => {
                let held = [p[6], p[7], p[8], p[9], p[10]];
                self.pads[usize::from(p[5] & 3)].replace(held) == Some(held)
            }
            _ => false,
        }
    }
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    ready: Notify,
    full: Notify,
}

pub struct Sender(Arc<Shared>);
pub struct Receiver(Arc<Shared>);
pub struct Overflow(Arc<Shared>);

pub fn channel() -> (Sender, Receiver) {
    let shared = Arc::new(Shared::default());
    (Sender(shared.clone()), Receiver(shared))
}

impl Sender {
    /// A full queue is final: what was queued is dropped and the session has to release and end.
    pub fn push(&self, p: Packet) -> Result<(), Refused> {
        let mut state = self.0.state.lock().unwrap();
        if state.closed || state.full {
            return Err(Refused::Closed);
        }
        let movement = state.movement(&p);
        if movement
            && let Some((last, true)) = state.queue.back_mut()
            && last[4] == p[4]
            && (p[4] != 7 || last[5] == p[5])
        {
            *last = p;
            return Ok(());
        }
        // Turns of the wheel add up, so that a stall does not fill the queue with one long scroll.
        if p[4] == 17
            && let Some((last, _)) = state.queue.back_mut()
            && last[4] == 17
        {
            for at in [5, 7] {
                let turn = |p: &Packet| i16::from_be_bytes([p[at], p[at + 1]]);
                let sum = turn(last).saturating_add(turn(&p)).clamp(-2400, 2400);
                last[at..at + 2].copy_from_slice(&sum.to_be_bytes());
            }
            return Ok(());
        }
        if state.queue.len() == LIMIT {
            state.full = true;
            state.queue.clear();
            self.0.ready.notify_one();
            self.0.full.notify_one();
            return Err(Refused::Full);
        }
        state.queue.push_back((p, movement));
        self.0.ready.notify_one();
        Ok(())
    }
}

impl Receiver {
    /// `None` means the queue overflowed. Safe to cancel.
    pub async fn recv(&mut self) -> Option<Packet> {
        loop {
            {
                let mut state = self.0.state.lock().unwrap();
                if state.full {
                    return None;
                }
                if let Some((p, _)) = state.queue.pop_front() {
                    return Some(p);
                }
            }
            self.0.ready.notified().await;
        }
    }
    #[cfg(test)]
    pub fn try_recv(&mut self) -> Option<Packet> {
        let next = self.0.state.lock().unwrap().queue.pop_front();
        next.map(|(p, _)| p)
    }
    /// Forget what is queued, for example after control of a shared room changes.
    pub fn clear(&mut self) {
        let mut state = self.0.state.lock().unwrap();
        state.queue.clear();
        state.mouse = None;
        state.pads = Default::default();
    }
    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.0.state.lock().unwrap().queue.is_empty()
    }
    pub fn overflow(&self) -> Overflow {
        Overflow(self.0.clone())
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        self.0.state.lock().unwrap().closed = true;
    }
}

impl Overflow {
    pub async fn wait(&self) {
        while !self.0.state.lock().unwrap().full {
            self.0.full.notified().await;
        }
    }
}

/// How pointer packets travel on the desktop: always by datagram, and also by the ordered
/// channel when focus, buttons or mode change, as in the desktop client.
#[derive(Default)]
pub struct Pointer {
    edges: engine::control::EdgeStamp,
    ordered: Option<[u8; 4]>,
    again: Option<(Instant, Packet)>,
}

impl Pointer {
    /// Numbers the button change. True when the packet also goes by the ordered channel.
    pub fn send(&mut self, p: &mut Packet, now: Instant) -> bool {
        self.edges.stamp(p);
        let held = [p[14], p[15], p[16], p[18]];
        let ordered = self.ordered.replace(held) != Some(held);
        // What goes by the ordered channel arrives, and it is newer than a pending repeat.
        self.again = (!ordered).then(|| (now + AGAIN, *p));
        ordered
    }
    pub fn deadline(&self) -> Option<Instant> {
        self.again.map(|(at, _)| at)
    }
    /// The last position, once. The caller gives it a new sequence number.
    pub fn take(&mut self) -> Option<Packet> {
        self.again.take().map(|(_, p)| p)
    }
    /// Everything was released: an older position must not follow.
    pub fn cancel(&mut self) {
        self.again = None;
    }
}

/// After 250 ms without a pointer packet, or 120 ms in a game profile, the computer lets go of
/// the buttons and takes the next position as a new starting point.
const QUIET: Duration = Duration::from_millis(100);
const HOLD: Duration = Duration::from_millis(50);

/// The last pointer packet that left, to make up for what the computer forgets in a pause.
#[derive(Default)]
pub struct Rest {
    last: Option<(Instant, Packet)>,
    check: Option<Instant>,
}

impl Rest {
    pub fn sent(&mut self, p: &Packet, now: Instant) {
        self.last = Some((now, *p));
        self.wait(now);
    }
    /// The old position, to send ahead of a movement that comes after a pause: alone, the
    /// movement would only be the new starting point.
    pub fn before(&self, next: &Packet, now: Instant) -> Option<Packet> {
        let (at, last) = self.last?;
        let relative = |p: &Packet| p[14] == 1 && p[16] == 0;
        (relative(&last)
            && relative(next)
            && last[6..14] != next[6..14]
            && Self::buttons(&last) == 0
            && now.saturating_duration_since(at) >= QUIET)
            .then_some(last)
    }
    /// When to repeat a packet that holds a button or a key.
    pub fn deadline(&self) -> Option<Instant> {
        self.check
    }
    /// `alive` is false once the interface stopped reporting, and the computer lets go by itself.
    pub fn repeat(&mut self, alive: bool, now: Instant) -> Option<Packet> {
        self.wait(now);
        self.last.filter(|_| alive).map(|(_, p)| p)
    }
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    fn wait(&mut self, now: Instant) {
        self.check = self
            .last
            .filter(|(_, p)| p[14] == 1 && (p[5] | Self::buttons(p)) != 0)
            .map(|_| now + HOLD);
    }
    fn buttons(p: &Packet) -> u8 {
        p[15] | p[18] & 28
    }
}

/// Scan codes held down, one bit each, with bit 7 marking the extended twin.
#[derive(Default)]
pub struct Keys {
    held: [u128; 2],
    alive: Option<Instant>,
}

impl Keys {
    pub fn set(&mut self, scan: u8, pressed: bool, now: Instant) {
        let bit = 1u128 << (scan & 127);
        if pressed {
            self.held[usize::from(scan >> 7)] |= bit;
            self.alive = Some(now);
        } else {
            self.held[usize::from(scan >> 7)] &= !bit;
        }
    }
    /// The interface is on screen and focused.
    pub fn alive(&mut self, now: Instant) {
        self.alive = Some(now);
    }
    pub fn fresh(&self, now: Instant) -> bool {
        self.alive
            .is_some_and(|at| now.saturating_duration_since(at) < LEASE)
    }
    /// Forget everything. True if there was anything for the computer to let go of.
    pub fn release(&mut self) -> bool {
        let had = self.alive.is_some() || self.held != [0; 2];
        *self = Self::default();
        had
    }
    /// `translated` are the keys that travel inside the pointer snapshot.
    pub fn due(&self, translated: u8, now: Instant) -> bool {
        (self.held != [0; 2] || translated != 0) && self.fresh(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mouse(keys: u8, buttons: u8, x: i32, absolute: u8) -> Packet {
        let mut p = [0; 24];
        p[4] = 10;
        p[5] = keys;
        p[6..10].copy_from_slice(&x.to_be_bytes());
        p[14] = 1;
        p[15] = buttons;
        p[16] = absolute;
        p
    }
    fn key(scan: u8, action: u8) -> Packet {
        let mut p = [0; 24];
        p[4] = 16;
        p[5] = action;
        p[6] = scan;
        p
    }
    fn pad(slot: u8, buttons: u8, stick: u8) -> Packet {
        let mut p = [0; 24];
        p[4] = 7;
        p[5] = slot;
        p[6] = 1;
        p[8] = buttons;
        p[12] = stick;
        p
    }
    fn wheel(vertical: i16, horizontal: i16) -> Packet {
        let mut p = [0; 24];
        p[4] = 17;
        p[5..7].copy_from_slice(&vertical.to_be_bytes());
        p[7..9].copy_from_slice(&horizontal.to_be_bytes());
        p
    }
    #[test]
    fn a_long_scroll_adds_up_and_keeps_its_place() {
        let (tx, mut rx) = channel();
        tx.push(mouse(0, 0, 10, 1)).unwrap();
        for _ in 0..LIMIT * 4 {
            tx.push(wheel(-3, 1)).unwrap();
        }
        tx.push(mouse(0, 0, 20, 1)).unwrap();
        tx.push(wheel(2000, 0)).unwrap();
        tx.push(wheel(2000, -5)).unwrap();
        assert_eq!(
            drain(&mut rx),
            [
                mouse(0, 0, 10, 1),
                wheel(-1536, 512),
                mouse(0, 0, 20, 1),
                wheel(2400, -5)
            ]
        );
    }
    fn drain(rx: &mut Receiver) -> Vec<Packet> {
        std::iter::from_fn(|| rx.try_recv()).collect()
    }

    #[test]
    fn movement_is_replaced_but_no_edge_is_lost_or_reordered() {
        let (tx, mut rx) = channel();
        let mut expected = Vec::new();
        for (edge, keys, buttons, absolute) in [
            (0, 0, 0, 0),
            (1, 0, 1, 0),
            (2, 1, 1, 0),
            (3, 1, 0, 0),
            (4, 0, 0, 1),
        ] {
            let first = mouse(keys, buttons, edge * 1000, absolute);
            tx.push(first).unwrap();
            for step in 1..=500 {
                tx.push(mouse(keys, buttons, edge * 1000 + step, absolute))
                    .unwrap();
            }
            // The edge keeps its own position; only the newest movement follows it.
            expected.push(first);
            expected.push(mouse(keys, buttons, edge * 1000 + 500, absolute));
        }
        for edge in [key(0x2a, 1), key(0x2a, 0)] {
            tx.push(edge).unwrap();
            expected.push(edge);
        }
        // A key between two movements keeps both on their own side of it.
        tx.push(mouse(0, 0, 9000, 1)).unwrap();
        expected.push(mouse(0, 0, 9000, 1));
        assert_eq!(drain(&mut rx), expected);
    }

    #[test]
    fn only_stick_movement_of_the_same_controller_is_replaced() {
        let (tx, mut rx) = channel();
        for p in [
            pad(0, 0, 1),
            pad(0, 0, 2),
            pad(0, 0, 3),
            pad(1, 0, 4),
            pad(0, 1, 5),
            pad(0, 0, 6),
        ] {
            tx.push(p).unwrap();
        }
        assert_eq!(
            drain(&mut rx),
            [
                pad(0, 0, 1),
                pad(0, 0, 3),
                pad(1, 0, 4),
                pad(0, 1, 5),
                pad(0, 0, 6)
            ]
        );
    }

    #[tokio::test]
    async fn a_full_queue_ends_instead_of_dropping_an_edge() {
        let (tx, mut rx) = channel();
        let overflow = rx.overflow();
        for i in 0..LIMIT {
            tx.push(key(30, u8::from(i % 2 == 0))).unwrap();
        }
        assert_eq!(tx.push(key(30, 1)), Err(Refused::Full));
        assert_eq!(tx.push(key(30, 0)), Err(Refused::Closed));
        overflow.wait().await;
        assert_eq!(rx.recv().await, None);
        assert!(rx.is_empty());
    }

    #[test]
    fn only_button_and_mode_changes_use_the_ordered_channel() {
        let now = Instant::now();
        let mut pointer = Pointer::default();
        let mut down = mouse(0, 1, 5, 0);
        assert!(pointer.send(&mut down, now));
        assert_eq!(pointer.deadline(), None);
        // Dragging keeps the button and its number, and the last position is repeated once.
        let mut drag = mouse(0, 1, 9, 0);
        assert!(!pointer.send(&mut drag, now));
        assert_eq!(drag[19..], down[19..]);
        assert_eq!(pointer.deadline(), Some(now + AGAIN));
        assert_eq!(pointer.take(), Some(drag));
        assert_eq!(pointer.take(), None);
        // Keys inside the snapshot travel on their own.
        assert!(!pointer.send(&mut mouse(1, 1, 9, 0), now));
        // A release carries the position: nothing older may follow it.
        let mut up = mouse(1, 0, 12, 0);
        assert!(pointer.send(&mut up, now));
        assert_ne!(up[20..], down[20..]);
        assert_eq!(pointer.deadline(), None);
        assert!(pointer.send(&mut mouse(1, 0, 12, 1), now));
        assert!(!pointer.send(&mut mouse(1, 0, 13, 1), now));
        pointer.cancel();
        assert_eq!(pointer.take(), None);
    }

    #[test]
    fn a_pause_neither_eats_a_nudge_nor_drops_a_held_button() {
        let start = Instant::now();
        let later = start + QUIET;
        let mut rest = Rest::default();
        assert_eq!(rest.before(&mouse(0, 0, 4, 0), start), None);
        rest.sent(&mouse(0, 0, 4, 0), start);
        assert_eq!(rest.deadline(), None);
        // A steady stream needs no help, and neither does a click without movement.
        assert_eq!(rest.before(&mouse(0, 0, 8, 0), start + HOLD), None);
        assert_eq!(rest.before(&mouse(0, 1, 4, 0), later), None);
        assert_eq!(
            rest.before(&mouse(0, 0, 8, 0), later),
            Some(mouse(0, 0, 4, 0))
        );
        // An absolute position is complete by itself.
        assert_eq!(rest.before(&mouse(0, 0, 8, 1), later), None);
        rest.sent(&mouse(0, 1, 8, 0), later);
        assert_eq!(rest.deadline(), Some(later + HOLD));
        let now = later + HOLD;
        assert_eq!(rest.repeat(true, now), Some(mouse(0, 1, 8, 0)));
        assert_eq!(rest.deadline(), Some(now + HOLD));
        // A frozen interface stops holding, and the old press is never repeated by a movement.
        assert_eq!(rest.repeat(false, now), None);
        assert_eq!(rest.before(&mouse(0, 1, 9, 0), now + QUIET), None);
        rest.sent(&mouse(1, 0, 9, 0), now);
        assert!(rest.deadline().is_some());
        rest.sent(&mouse(0, 0, 9, 0), now);
        assert_eq!(rest.deadline(), None);
        rest.clear();
        assert_eq!(rest.before(&mouse(0, 0, 10, 0), now + QUIET), None);
    }

    #[test]
    fn keys_are_kept_alive_only_while_held_and_in_focus() {
        let now = Instant::now();
        let mut keys = Keys::default();
        assert!(!keys.due(0, now));
        keys.alive(now);
        assert!(!keys.due(0, now));
        assert!(keys.due(1, now));
        // Both Ctrl keys share the low bits and are still two keys.
        keys.set(0x1d, true, now);
        keys.set(0x9d, true, now);
        keys.set(0x1d, false, now);
        assert!(keys.due(0, now));
        keys.set(0x9d, false, now);
        assert!(!keys.due(0, now));
        keys.set(0x2a, true, now);
        assert!(keys.due(0, now + LEASE - Duration::from_millis(1)));
        assert!(!keys.due(0, now + LEASE));
        assert!(keys.release());
        assert!(!keys.due(0, now));
        assert!(!keys.release());
    }

    #[test]
    fn a_dropped_session_refuses_input() {
        let (tx, rx) = channel();
        drop(rx);
        assert_eq!(tx.push(key(30, 1)), Err(Refused::Closed));
    }
}
