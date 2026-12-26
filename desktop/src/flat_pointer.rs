//! Windows multiplies the movement it hands to a program by the pointer speed and by "enhance
//! pointer precision", up to four times the hand. A game that does not read the mouse by itself
//! turns too much, so while the pointer belongs to one the movement goes as it came. The profile
//! never changes, and a file keeps the person's choice in case this process dies in the middle.
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

/// Shorter gaps are the network, or a quick look at another window.
const IDLE: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve {
    /// The two thresholds and the acceleration.
    pub mouse: [i32; 3],
    /// From 1 to 20. At 10 the pointer moves as much as the mouse says.
    pub speed: i32,
}

const FLAT: Curve = Curve {
    mouse: [0; 3],
    speed: 10,
};

impl Curve {
    /// Only what is still flat goes back. The rest is a choice made in the meantime.
    fn over(self, now: Self) -> Self {
        Self {
            mouse: if now.mouse == FLAT.mouse {
                self.mouse
            } else {
                now.mouse
            },
            speed: if now.speed == FLAT.speed {
                self.speed
            } else {
                now.speed
            },
        }
    }
    /// The end of the line shows that the file is whole.
    fn text(self) -> String {
        let [a, b, c] = self.mouse;
        format!("{a} {b} {c} {}\n", self.speed)
    }
    fn parse(text: &str) -> Option<Self> {
        let numbers = text
            .strip_suffix('\n')?
            .split(' ')
            .map(|n| n.parse::<i32>().ok())
            .collect::<Option<Vec<_>>>()?;
        let [a, b, c, speed] = numbers[..] else {
            return None;
        };
        (1..=20).contains(&speed).then_some(Self {
            mouse: [a, b, c],
            speed,
        })
    }
}

pub trait System {
    fn read(&mut self) -> Option<Curve>;
    /// False when any part did not take.
    fn write(&mut self, curve: Curve) -> bool;
    fn load(&mut self) -> Option<String>;
    fn save(&mut self, text: &str) -> bool;
    fn erase(&mut self);
}

/// The setting is one for the whole computer, so the sessions share it.
pub struct Shared<S> {
    system: S,
    users: usize,
    before: Option<Curve>,
}

impl<S: System> Shared<S> {
    pub const fn new(system: S) -> Self {
        Self {
            system,
            users: 0,
            before: None,
        }
    }
    /// Undoes what an earlier run left behind.
    pub fn recover(&mut self) {
        if self.users == 0 {
            self.restore();
        }
    }
    fn enter(&mut self) {
        self.recover();
        self.users += 1;
        if self.users > 1 {
            return;
        }
        let Some(before) = self.system.read() else {
            return;
        };
        if before == FLAT || !self.system.save(&before.text()) {
            return;
        }
        self.before = Some(before);
        if !self.system.write(FLAT) {
            self.restore();
        }
    }
    fn leave(&mut self) {
        self.users -= 1;
        self.recover();
    }
    fn restore(&mut self) {
        let Some(before) = self.before.or_else(|| Curve::parse(&self.system.load()?)) else {
            return;
        };
        let Some(now) = self.system.read() else {
            return;
        };
        let back = before.over(now);
        if back != now && !self.system.write(back) {
            eprintln!("velocidade do mouse não voltou; a próxima sessão tenta de novo");
            return;
        }
        self.before = None;
        self.system.erase();
    }
}

/// The part of one session.
#[derive(Default)]
pub struct Hold {
    seen: Option<Instant>,
}

impl Hold {
    /// To be called before each movement.
    pub fn relative<S: System>(&mut self, shared: &Mutex<Shared<S>>, now: Instant) {
        if self.seen.replace(now).is_none() {
            shared.lock().unwrap().enter();
        }
    }
    pub fn expire<S: System>(&mut self, shared: &Mutex<Shared<S>>, now: Instant) {
        if self
            .seen
            .is_some_and(|at| now.saturating_duration_since(at) >= IDLE)
        {
            self.end(shared);
        }
    }
    pub fn end<S: System>(&mut self, shared: &Mutex<Shared<S>>) {
        if self.seen.take().is_some() {
            shared.lock().unwrap().leave();
        }
    }
    #[cfg(all(windows, test))]
    pub fn active(&self) -> bool {
        self.seen.is_some()
    }
}

#[cfg(windows)]
pub fn recover() {
    PC.lock().unwrap().recover();
}
#[cfg(all(windows, not(test)))]
pub static PC: Mutex<Shared<windows::Windows>> = Mutex::new(Shared::new(windows::Windows));
/// The tests of the session never touch the mouse of this computer.
#[cfg(all(windows, test))]
pub static PC: Mutex<Shared<tests::Absent>> = Mutex::new(Shared::new(tests::Absent));

#[cfg(all(windows, not(test)))]
mod windows {
    use super::{Curve, FLAT, System};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    pub struct Windows;

    fn file() -> Option<std::path::PathBuf> {
        Some(crate::session_state::cache_dir()?.join("pointer-speed.txt"))
    }

    // The last argument stays zero: nothing goes to the profile, and no window is told to redraw.
    impl System for Windows {
        fn read(&mut self) -> Option<Curve> {
            let mut curve = FLAT;
            // SAFETY: one call fills an array of three integers and the other a single integer.
            let read = unsafe {
                SystemParametersInfoW(SPI_GETMOUSE, 0, curve.mouse.as_mut_ptr().cast(), 0) != 0
                    && SystemParametersInfoW(SPI_GETMOUSESPEED, 0, (&raw mut curve.speed).cast(), 0)
                        != 0
            };
            read.then_some(curve)
        }
        fn write(&mut self, mut curve: Curve) -> bool {
            let speed = std::ptr::without_provenance_mut(curve.speed as usize);
            // SAFETY: the array lives through the call. The speed is the pointer itself, never read.
            unsafe {
                let mouse =
                    SystemParametersInfoW(SPI_SETMOUSE, 0, curve.mouse.as_mut_ptr().cast(), 0);
                let speed = SystemParametersInfoW(SPI_SETMOUSESPEED, 0, speed, 0);
                mouse != 0 && speed != 0
            }
        }
        fn load(&mut self) -> Option<String> {
            std::fs::read_to_string(file()?).ok()
        }
        fn save(&mut self, text: &str) -> bool {
            file().is_some_and(|file| {
                let folder = file.parent().map(std::fs::create_dir_all);
                matches!(folder, Some(Ok(()))) && std::fs::write(&file, text).is_ok()
            })
        }
        fn erase(&mut self) {
            if let Some(file) = file() {
                let _ = std::fs::remove_file(file);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    pub struct Absent;
    #[cfg(windows)]
    impl System for Absent {
        fn read(&mut self) -> Option<Curve> {
            None
        }
        fn write(&mut self, _: Curve) -> bool {
            false
        }
        fn load(&mut self) -> Option<String> {
            None
        }
        fn save(&mut self, _: &str) -> bool {
            false
        }
        fn erase(&mut self) {}
    }

    /// The setting and the file outlive the process, so `Fake` moves from one `Shared` to the next.
    struct Fake {
        curve: Curve,
        file: Option<String>,
        disk_full: bool,
        refuses: bool,
        writes: usize,
    }
    impl System for Fake {
        fn read(&mut self) -> Option<Curve> {
            Some(self.curve)
        }
        fn write(&mut self, curve: Curve) -> bool {
            self.writes += 1;
            assert!(self.file.is_some(), "changed without the file");
            self.curve.mouse = curve.mouse;
            if !self.refuses {
                self.curve.speed = curve.speed;
            }
            !self.refuses
        }
        fn load(&mut self) -> Option<String> {
            self.file.clone()
        }
        fn save(&mut self, text: &str) -> bool {
            if !self.disk_full {
                self.file = Some(text.to_owned());
            }
            !self.disk_full
        }
        fn erase(&mut self) {
            self.file = None;
        }
    }

    const USUAL: Curve = Curve {
        mouse: [6, 10, 1],
        speed: 14,
    };
    fn pc(curve: Curve) -> Mutex<Shared<Fake>> {
        Mutex::new(Shared::new(Fake {
            curve,
            file: None,
            disk_full: false,
            refuses: false,
            writes: 0,
        }))
    }
    /// The curve in use, whether there is a file, and how many times it was changed.
    fn seen(pc: &Mutex<Shared<Fake>>) -> (Curve, bool, usize) {
        let pc = pc.lock().unwrap();
        let s = &pc.system;
        (s.curve, s.file.is_some(), s.writes)
    }
    /// The process dies. Only the setting and the file remain.
    fn restarted(pc: Mutex<Shared<Fake>>) -> Mutex<Shared<Fake>> {
        Mutex::new(Shared::new(pc.into_inner().unwrap().system))
    }

    #[test]
    fn flat_only_while_the_game_has_the_pointer() {
        let (pc, start) = (pc(USUAL), Instant::now());
        let at = |ms| start + Duration::from_millis(ms);
        let mut hold = Hold::default();
        hold.expire(&pc, at(0));
        hold.end(&pc);
        assert_eq!(seen(&pc), (USUAL, false, 0));
        for ms in [0, 8, 1900, 3800] {
            hold.relative(&pc, at(ms));
            hold.expire(&pc, at(ms + 1999));
            assert_eq!(seen(&pc), (FLAT, true, 1));
        }
        hold.end(&pc);
        assert_eq!(seen(&pc), (USUAL, false, 2));
        // Letting go is not the end of the session: the next movement is flat again.
        hold.relative(&pc, at(9000));
        hold.expire(&pc, at(11000));
        assert_eq!(seen(&pc), (USUAL, false, 4));
        hold.relative(&pc, at(12000));
        assert_eq!(seen(&pc), (FLAT, true, 5));
    }

    #[test]
    fn already_flat_is_not_touched() {
        let pc = pc(FLAT);
        let mut hold = Hold::default();
        hold.relative(&pc, Instant::now());
        assert_eq!(seen(&pc), (FLAT, false, 0));
        hold.end(&pc);
        assert_eq!(seen(&pc), (FLAT, false, 0));
    }

    #[test]
    fn the_last_session_gives_it_back() {
        let (pc, now) = (pc(USUAL), Instant::now());
        let (mut a, mut b) = (Hold::default(), Hold::default());
        a.relative(&pc, now);
        b.relative(&pc, now);
        a.end(&pc);
        a.end(&pc);
        pc.lock().unwrap().recover();
        assert_eq!(seen(&pc), (FLAT, true, 1));
        a.relative(&pc, now);
        b.end(&pc);
        assert_eq!(seen(&pc), (FLAT, true, 1));
        a.end(&pc);
        assert_eq!(seen(&pc), (USUAL, false, 2));
    }

    #[test]
    fn a_crash_is_undone_by_the_next_run() {
        let now = Instant::now();
        let pc = pc(USUAL);
        Hold::default().relative(&pc, now);
        let pc = restarted(pc);
        assert_eq!(seen(&pc), (FLAT, true, 1));
        pc.lock().unwrap().recover();
        assert_eq!(seen(&pc), (USUAL, false, 2));
        pc.lock().unwrap().recover();
        assert_eq!(seen(&pc), (USUAL, false, 2));

        // Without that call, the next session still knows what to give back.
        Hold::default().relative(&pc, now);
        let pc = restarted(pc);
        let mut hold = Hold::default();
        hold.relative(&pc, now);
        assert_eq!(seen(&pc).0, FLAT);
        hold.end(&pc);
        assert_eq!((seen(&pc).0, seen(&pc).1), (USUAL, false));
    }

    #[test]
    fn a_choice_made_in_the_meantime_stays() {
        let now = Instant::now();
        let chosen = Curve {
            mouse: [6, 10, 1],
            speed: 4,
        };
        for crashed in [false, true] {
            let mut pc = pc(USUAL);
            let mut hold = Hold::default();
            hold.relative(&pc, now);
            pc.lock().unwrap().system.curve = chosen;
            if crashed {
                pc = restarted(pc);
                pc.lock().unwrap().recover();
            } else {
                hold.end(&pc);
            }
            assert_eq!(seen(&pc), (chosen, false, 1));
        }
        // Only the speed was chosen: the precision still goes back.
        let pc = pc(USUAL);
        let mut hold = Hold::default();
        hold.relative(&pc, now);
        pc.lock().unwrap().system.curve.speed = 4;
        hold.end(&pc);
        assert_eq!(seen(&pc), (chosen, false, 2));
    }

    #[test]
    fn nothing_changes_without_the_file() {
        let pc = pc(USUAL);
        pc.lock().unwrap().system.disk_full = true;
        let mut hold = Hold::default();
        hold.relative(&pc, Instant::now());
        assert_eq!(seen(&pc), (USUAL, false, 0));
        hold.end(&pc);
        assert_eq!(seen(&pc), (USUAL, false, 0));
    }

    #[test]
    fn a_refused_change_is_undone_or_tried_again() {
        let (pc, now) = (pc(USUAL), Instant::now());
        pc.lock().unwrap().system.refuses = true;
        let mut hold = Hold::default();
        // Half of it takes, and that half goes back.
        hold.relative(&pc, now);
        assert_eq!(seen(&pc).0, USUAL);
        hold.end(&pc);
        pc.lock().unwrap().system.refuses = false;
        hold.relative(&pc, now);
        pc.lock().unwrap().system.refuses = true;
        hold.end(&pc);
        assert_eq!((seen(&pc).0.speed, seen(&pc).1), (FLAT.speed, true));
        pc.lock().unwrap().system.refuses = false;
        pc.lock().unwrap().recover();
        assert_eq!((seen(&pc).0, seen(&pc).1), (USUAL, false));
    }

    #[test]
    fn a_broken_file_changes_nothing() {
        for curve in [
            USUAL,
            FLAT,
            Curve {
                mouse: [-1, 0, 2],
                speed: 1,
            },
        ] {
            assert_eq!(Curve::parse(&curve.text()), Some(curve));
        }
        for text in [
            "",
            "\n",
            "6 10 1 1",
            "6 10 1\n",
            "6 10 1 14 2\n",
            "6 10 1 0\n",
            "a b c d\n",
        ] {
            assert_eq!(Curve::parse(text), None, "{text:?}");
            let pc = pc(FLAT);
            pc.lock().unwrap().system.file = Some(text.to_owned());
            pc.lock().unwrap().recover();
            assert_eq!((seen(&pc).0, seen(&pc).2), (FLAT, 0));
        }
    }
}
