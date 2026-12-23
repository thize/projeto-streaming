//! Timing rules for virtual controllers, shared by the clients and by the Windows host.
//!
//! Reports are datagrams and can be lost. A client sends every change at once and repeats what
//! the host must not forget. The host lets go of everything when it stops hearing from it.
use std::time::{Duration, Instant};

pub const SLOTS: usize = 4;
/// Repeat interval while something is held, and between the copies of a release.
pub const RESEND: Duration = Duration::from_millis(33);
/// Extra copies of a release or of a detach.
pub const COPIES: u8 = 3;
/// Keeps an idle controller attached.
pub const IDLE: Duration = Duration::from_secs(1);
/// The host releases everything after this silence. Seven repeats have to be lost in a row.
pub const NEUTRAL_AFTER: Duration = Duration::from_millis(250);
/// The host unplugs the controller after this silence.
pub const REMOVE_AFTER: Duration = Duration::from_secs(30);

/// Clients end a vibration after 500 ms without news, so the host repeats one that lasts.
pub const RUMBLE_RESEND: Duration = Duration::from_millis(150);
/// A game that says nothing for this long no longer holds its vibration.
pub const RUMBLE_STALE: Duration = Duration::from_secs(10);

/// Bytes 6..19 of packet 7: attached flag, buttons, triggers and sticks.
pub type State = [u8; 13];
/// Attached with nothing pressed.
pub const NEUTRAL: State = [1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

pub fn held(state: &State) -> bool {
    state[0] == 1 && state[1..].iter().any(|b| *b != 0)
}

#[derive(Clone, Copy)]
struct Sent {
    state: State,
    at: Instant,
    copies: u8,
}

/// Client side. Holds the current state of every slot and says what to send and when.
#[derive(Default)]
pub struct Sender {
    current: [State; SLOTS],
    sent: [Option<Sent>; SLOTS],
    seq: [u32; SLOTS],
}

impl Sender {
    pub fn set(&mut self, slot: usize, state: State) {
        if let Some(current) = self.current.get_mut(slot) {
            *current = state;
        }
    }

    /// Releases every control and announces the attached controllers again on the next poll.
    pub fn restart(&mut self) {
        for state in &mut self.current {
            if state[0] == 1 {
                *state = NEUTRAL;
            }
        }
        self.sent = [None; SLOTS];
    }

    fn due_at(&self, slot: usize) -> Option<Instant> {
        let sent = self.sent[slot]?;
        if held(&sent.state) || sent.copies > 0 {
            Some(sent.at + RESEND)
        } else {
            (sent.state[0] == 1).then(|| sent.at + IDLE)
        }
    }

    /// When the next repeat is due, for loops that sleep between events.
    pub fn wake(&self) -> Option<Instant> {
        (0..SLOTS).filter_map(|slot| self.due_at(slot)).min()
    }

    /// Packets to send now.
    pub fn poll(&mut self, now: Instant) -> impl Iterator<Item = [u8; 19]> + '_ {
        (0..SLOTS).filter_map(move |slot| self.poll_slot(slot, now))
    }

    fn poll_slot(&mut self, slot: usize, now: Instant) -> Option<[u8; 19]> {
        let state = self.current[slot];
        let copies = match self.sent[slot] {
            None if state[0] == 0 => return None,
            Some(sent) if sent.state == state => {
                if self.due_at(slot).is_none_or(|at| now < at) {
                    return None;
                }
                sent.copies.saturating_sub(1)
            }
            _ if held(&state) => 0,
            _ => COPIES,
        };
        self.sent[slot] = Some(Sent {
            state,
            at: now,
            copies,
        });
        self.seq[slot] = self.seq[slot].wrapping_add(1);
        let mut packet = [0; 19];
        packet[..4].copy_from_slice(&self.seq[slot].to_be_bytes());
        packet[4] = 7;
        packet[5] = slot as u8;
        packet[6..].copy_from_slice(&state);
        Some(packet)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Silence {
    Fine,
    Release,
    Remove,
}

/// Host side of one attached controller.
pub struct Watch {
    heard: Instant,
    held: bool,
}

impl Watch {
    pub fn new(now: Instant) -> Self {
        Self {
            heard: now,
            held: false,
        }
    }

    /// Accounts for a report that arrived at `at`. Returns whether it is still worth applying:
    /// one that waited for the virtual controller to connect may describe a past press.
    pub fn report(&mut self, state: &State, at: Instant, now: Instant) -> bool {
        self.heard = at;
        self.held = held(state);
        now.saturating_duration_since(at) < NEUTRAL_AFTER
    }

    pub fn check(&mut self, now: Instant) -> Silence {
        let silence = now.saturating_duration_since(self.heard);
        if silence >= REMOVE_AFTER {
            Silence::Remove
        } else if self.held && silence >= NEUTRAL_AFTER {
            self.held = false;
            Silence::Release
        } else {
            Silence::Fine
        }
    }
}

/// Host side of the vibration of one controller.
#[derive(Default)]
pub struct Rumble {
    wanted: [u8; 2],
    told: Option<Instant>,
    sent: [u8; 2],
    sent_at: Option<Instant>,
    stops: u8,
}

impl Rumble {
    /// The game set the motors.
    pub fn set(&mut self, motors: [u8; 2], now: Instant) {
        self.wanted = motors;
        self.told = Some(now);
    }

    /// The controller is gone.
    pub fn clear(&mut self) {
        self.wanted = [0; 2];
    }

    /// The motor levels to send to the client now, if any.
    pub fn poll(&mut self, focus: bool, now: Instant) -> Option<[u8; 2]> {
        let fresh = self
            .told
            .is_some_and(|at| now.saturating_duration_since(at) < RUMBLE_STALE);
        let motors = if focus && fresh { self.wanted } else { [0; 2] };
        let since = self.sent_at.map(|at| now.saturating_duration_since(at));
        if motors != [0; 2] {
            if motors == self.sent && since.is_some_and(|t| t < RUMBLE_RESEND) {
                return None;
            }
            self.stops = 0;
        } else if self.sent != [0; 2] {
            self.stops = COPIES - 1;
        } else if self.stops > 0 && since.is_some_and(|t| t >= RESEND) {
            self.stops -= 1;
        } else {
            return None;
        }
        self.sent = motors;
        self.sent_at = Some(now);
        Some(motors)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const MS: Duration = Duration::from_millis(1);
    const PRESSED: State = [1, 0x10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

    fn run(sender: &mut Sender, from: Instant, ms: u32) -> Vec<(u32, State)> {
        let mut out = Vec::new();
        for i in 0..ms {
            for p in sender.poll(from + MS * i) {
                assert_eq!((p[4], p[5]), (7, 0));
                out.push((i, p[6..].try_into().unwrap()));
            }
        }
        out
    }

    #[test]
    fn a_steady_vibration_is_renewed_until_the_game_goes_quiet() {
        let t0 = Instant::now();
        let mut r = Rumble::default();
        let run = |r: &mut Rumble, focus, from: u32, to: u32| {
            (from..to)
                .filter_map(|ms| r.poll(focus, t0 + MS * ms).map(|v| (ms, v)))
                .collect::<Vec<_>>()
        };
        assert!(run(&mut r, true, 0, 100).is_empty());
        r.set([200, 80], t0);
        let sent = run(&mut r, true, 0, 2000);
        assert_eq!(sent.len(), 14);
        assert!(sent.iter().all(|v| v.1 == [200, 80]));
        assert!(sent.windows(2).all(|w| w[1].0 - w[0].0 == 150));
        // No new word from the game: it ends, and the stop goes three times.
        let rest = run(&mut r, true, 2000, 12_000);
        let stops: Vec<_> = rest.iter().filter(|v| v.1 == [0; 2]).collect();
        assert_eq!(
            stops.iter().map(|v| v.0).collect::<Vec<_>>(),
            [10_000, 10_033, 10_066]
        );
        assert_eq!(rest.last().unwrap().0, 10_066);
    }

    #[test]
    fn zero_focus_loss_and_detach_stop_three_times() {
        let t0 = Instant::now();
        for end in 0..3 {
            let mut r = Rumble::default();
            r.set([9, 0], t0);
            assert_eq!(r.poll(true, t0), Some([9, 0]));
            match end {
                0 => r.set([0; 2], t0),
                1 => {}
                _ => r.clear(),
            }
            let sent: Vec<_> = (1..1000)
                .filter_map(|ms| r.poll(end != 1, t0 + MS * ms))
                .collect();
            assert_eq!(sent, [[0; 2]; 3]);
        }
    }

    #[test]
    fn changes_go_at_once_and_what_matters_is_repeated() {
        let t0 = Instant::now();
        let mut s = Sender::default();
        assert!(run(&mut s, t0, 2000).is_empty(), "nada conectado");
        assert_eq!(s.wake(), None);

        s.set(0, NEUTRAL);
        let sent = run(&mut s, t0, 2200);
        assert_eq!(
            sent.iter().map(|v| v.0).collect::<Vec<_>>(),
            [0, 33, 66, 99, 1099, 2099]
        );
        assert!(sent.iter().all(|v| v.1 == NEUTRAL));

        let t1 = t0 + MS * 2200;
        s.set(0, PRESSED);
        assert_eq!(run(&mut s, t1, 100).len(), 4);
        assert_eq!(s.wake(), Some(t1 + MS * 132));

        // A quick release does not wait for the repeat interval.
        let t2 = t1 + MS * 100;
        s.set(0, NEUTRAL);
        assert_eq!(run(&mut s, t2, 900).len(), 4);

        let t3 = t2 + MS * 900;
        s.set(0, [0; 13]);
        let gone = run(&mut s, t3, 5000);
        assert_eq!(
            gone.iter().map(|v| v.0).collect::<Vec<_>>(),
            [0, 33, 66, 99]
        );
        assert!(gone.iter().all(|v| v.1[0] == 0));
        assert_eq!(s.wake(), None);
    }

    #[test]
    fn sequence_grows_per_slot_and_restart_announces_again() {
        let t0 = Instant::now();
        let mut s = Sender::default();
        s.set(0, PRESSED);
        s.set(3, NEUTRAL);
        s.set(9, NEUTRAL);
        let first: Vec<_> = s.poll(t0).map(|p| (p[3], p[5], p[7])).collect();
        assert_eq!(first, [(1, 0, 0x10), (1, 3, 0)]);
        s.restart();
        let again: Vec<_> = s.poll(t0).map(|p| (p[3], p[5], p[7])).collect();
        assert_eq!(again, [(2, 0, 0), (2, 3, 0)]);
    }

    #[test]
    fn host_survives_losses_and_lets_go_in_silence() {
        let t0 = Instant::now();
        let mut w = Watch::new(t0);
        assert!(w.report(&PRESSED, t0, t0));
        // Six repeats in a row can be lost without releasing the button.
        assert_eq!(w.check(t0 + RESEND * 7), Silence::Fine);
        assert_eq!(w.check(t0 + NEUTRAL_AFTER), Silence::Release);
        assert_eq!(w.check(t0 + NEUTRAL_AFTER * 2), Silence::Fine);
        assert_eq!(w.check(t0 + REMOVE_AFTER - MS), Silence::Fine);
        assert_eq!(w.check(t0 + REMOVE_AFTER), Silence::Remove);

        // Idle controllers stay attached with one report per second, even losing several.
        assert!(w.report(&NEUTRAL, t0, t0));
        assert_eq!(w.check(t0 + IDLE * 10), Silence::Fine);

        // Connecting took too long: the press is over, so it is not replayed.
        assert!(!w.report(&PRESSED, t0, t0 + NEUTRAL_AFTER));
        assert_eq!(w.check(t0 + NEUTRAL_AFTER), Silence::Release);
    }
}
