//! Input injection on the Linux host, with the same `controls::Game` and `gamepads::Pads` the
//! Windows host has. Keyboard and pointer go through uinput, the RemoteDesktop portal or XTest.
//! Controllers exist only with uinput.

/// Linux key codes used outside the tables.
pub mod code {
    pub const BTN_LEFT: u16 = 0x110;
    pub const BTN_RIGHT: u16 = 0x111;
    pub const BTN_MIDDLE: u16 = 0x112;
    pub const BTN_SIDE: u16 = 0x113;
    pub const BTN_EXTRA: u16 = 0x114;
}

/// Set 1 make code (bit 7 is the E0 prefix) to the Linux key code, as sent by the players.
pub fn key(scan: u8) -> Option<u16> {
    let low = scan & 127;
    if low == 0 || low > 0x7e {
        return None;
    }
    if scan & 128 == 0 {
        return Some(match low {
            // Num Lock at 0x45, with or without the prefix. No player sends Pause.
            0x01..=0x53 | 0x56..=0x58 => u16::from(low),
            0x54 => 99,
            0x59 => 117,
            0x64..=0x6e => 183 + u16::from(low - 0x64),
            0x70 => 93,
            0x73 => 89,
            0x76 => 194,
            0x79 => 92,
            0x7b => 94,
            0x7d => 124,
            0x7e => 121,
            _ => return None,
        });
    }
    Some(match low {
        0x10 => 165,
        0x19 => 163,
        0x1c => 96,
        0x1d => 97,
        0x20 => 113,
        0x21 => 140,
        0x22 => 164,
        0x24 => 166,
        0x2e => 114,
        0x30 => 115,
        0x32 => 172,
        0x35 => 98,
        0x37 => 99,
        0x38 => 100,
        0x45 => 69,
        0x46 => 119,
        0x47 => 102,
        0x48 => 103,
        0x49 => 104,
        0x4b => 105,
        0x4d => 106,
        0x4f => 107,
        0x50 => 108,
        0x51 => 109,
        0x52 => 110,
        0x53 => 111,
        0x5b => 125,
        0x5c => 126,
        0x5d => 127,
        0x5e => 116,
        0x5f => 142,
        0x63 => 143,
        0x65 => 217,
        0x66 => 156,
        0x67 => 173,
        0x68 => 128,
        0x69 => 159,
        0x6a => 158,
        0x6b => 157,
        0x6c => 155,
        0x6d => 226,
        _ => return None,
    })
}

/// Where a captured screen sits inside the whole desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Surface {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub desktop_width: u32,
    pub desktop_height: u32,
}

impl Surface {
    /// False when the numbers describe different desktops.
    pub fn fits(&self) -> bool {
        self.x >= 0
            && self.y >= 0
            && self.x as u32 + self.width <= self.desktop_width
            && self.y as u32 + self.height <= self.desktop_height
    }

    /// Desktop pixel of a position in 0..65535 over the captured screen.
    pub fn pixel(&self, x: u16, y: u16) -> (i32, i32) {
        let axis = |start: i32, len: u32, q: u16| {
            start + ((u64::from(len.saturating_sub(1)) * u64::from(q) + 32767) / 65535) as i32
        };
        (axis(self.x, self.width, x), axis(self.y, self.height, y))
    }

    /// The same position for a device whose range covers the whole desktop.
    pub fn absolute(&self, x: u16, y: u16) -> (i32, i32) {
        let (px, py) = self.pixel(x, y);
        let axis = |pixel: i32, len: u32| {
            let last = u64::from(len.saturating_sub(1)).max(1);
            ((u64::from(pixel.max(0) as u32) * 65535 + last / 2) / last).min(65535) as i32
        };
        (axis(px, self.desktop_width), axis(py, self.desktop_height))
    }

    /// The same position in 0..65535 over another part of the desktop, none when it falls outside.
    pub fn inside(&self, part: (i32, i32, u32, u32), x: u16, y: u16) -> Option<(u16, u16)> {
        let (px, py) = self.pixel(x, y);
        let axis = |pixel: i32, start: i32, len: u32| {
            let at = u64::try_from(i64::from(pixel) - i64::from(start)).ok()?;
            let last = u64::from(len).checked_sub(1)?;
            (at <= last).then(|| ((at * 65535 + last / 2) / last.max(1)) as u16)
        };
        Some((axis(px, part.0, part.2)?, axis(py, part.1, part.3)?))
    }
}

/// Turns 120ths of a notch into whole notches, keeping the rest.
#[derive(Default)]
pub struct Notches(i32);
impl Notches {
    pub fn add(&mut self, value: i32) -> i32 {
        if self.0.signum() != value.signum() {
            self.0 = 0;
        }
        self.0 += value;
        let whole = self.0 / 120;
        self.0 -= whole * 120;
        whole
    }
}

/// One way of delivering input to the system. False means the event did not go.
pub trait Injector: Send {
    fn key(&mut self, code: u16, down: bool) -> bool;
    fn button(&mut self, code: u16, down: bool, absolute: bool) -> bool;
    /// 0..65535 over the captured screen.
    fn move_to(&mut self, x: u16, y: u16) -> bool;
    fn move_by(&mut self, dx: i32, dy: i32) -> bool;
    /// 120 per notch, positive up and right.
    fn wheel(&mut self, vertical: i32, horizontal: i32);
}

/// Whether the authorized game is in front.
pub type Focus = Box<dyn FnMut() -> bool + Send>;

/// True when `pid` is `ancestor` or was started by it, as games are by their launchers.
pub fn descends(pid: u32, ancestor: u32, parent: impl Fn(u32) -> Option<u32>) -> bool {
    let mut current = pid;
    for _ in 0..32 {
        if current == ancestor {
            return ancestor != 0;
        }
        match parent(current) {
            Some(next) if next > 1 => current = next,
            _ => return false,
        }
    }
    false
}

pub mod controls {
    use super::{Focus, Injector, code, key};
    use std::{
        collections::BTreeSet,
        time::{Duration, Instant},
    };

    const POINTER_TIMEOUT: Duration = Duration::from_millis(250);
    const KEYBOARD_TIMEOUT: Duration = Duration::from_millis(500);
    const BUTTONS: [(u8, u16); 5] = [
        (1, code::BTN_LEFT),
        (2, code::BTN_RIGHT),
        (4, code::BTN_MIDDLE),
        (8, code::BTN_SIDE),
        (16, code::BTN_EXTRA),
    ];
    /// W, A, S, D, space, E and F, in the bits of a game profile.
    const GAME_KEYS: [u16; 7] = [17, 30, 31, 32, 57, 18, 33];

    /// Without a sink nothing is injected. With a focus this is a game profile: a few keys and the
    /// mouse, delivered only while the authorized program is in front.
    #[derive(Default)]
    pub struct Game {
        sink: Option<Box<dyn Injector>>,
        rx: engine::control::Sources,
        buttons: u8,
        /// The mode of the last move, which tells the device that takes the buttons.
        relative: bool,
        absolute: Option<(u16, u16)>,
        scan_codes: BTreeSet<u8>,
        keyboard_at: Option<Instant>,
        mode: engine::control::Mode,
        edges: engine::control::Edges,
        focus: Option<Focus>,
        /// The game profile takes the mouse too.
        pointer: bool,
        held: u8,
    }

    impl Game {
        /// Fails when nothing on this system accepts input.
        #[cfg(target_os = "linux")]
        pub fn desktop_for(_key: Option<&str>) -> anyhow::Result<Self> {
            Ok(Self::with(super::system::open()?))
        }

        pub fn with(sink: Box<dyn Injector>) -> Self {
            let mut game = Self::default();
            game.sink = Some(sink);
            game
        }

        /// A game profile for the program in `STREAM_GAME_PID`, or a viewer without it.
        #[cfg(target_os = "linux")]
        pub fn new(allow: bool) -> Self {
            let pid = super::system::game_pid();
            if !allow || pid == 0 {
                return Self::default();
            }
            match super::system::game(pid) {
                Ok((sink, focus)) => {
                    eprintln!(
                        "Controle remoto autorizado para jogo em foco PID {pid}. Ctrl+C para encerrar."
                    );
                    let pointer = std::env::var("STREAM_INPUT").as_deref() == Ok("1");
                    Self::profile(sink, focus, pointer)
                }
                Err(e) => {
                    eprintln!("Controle do jogo indisponível: {e:#}");
                    Self::default()
                }
            }
        }

        pub fn profile(sink: Box<dyn Injector>, focus: Focus, pointer: bool) -> Self {
            let mut game = Self::with(sink);
            game.focus = Some(focus);
            game.pointer = pointer;
            game
        }

        fn is_modifier_scan(code: u8) -> bool {
            matches!(code, 0x1d | 0x9d | 0x2a | 0x36 | 0x38 | 0xb8 | 0xdb | 0xdc)
        }

        fn scan(&mut self, scan: u8, down: bool) {
            let Some(code) = key(scan) else { return };
            if !down && !self.scan_codes.contains(&scan) {
                return;
            }
            if self.sink.as_mut().is_some_and(|s| s.key(code, down)) {
                if down {
                    self.scan_codes.insert(scan);
                } else {
                    self.scan_codes.remove(&scan);
                }
            }
        }

        fn release_keyboard(&mut self) {
            let (mods, keys): (Vec<u8>, Vec<u8>) = self
                .scan_codes
                .iter()
                .copied()
                .partition(|&code| Self::is_modifier_scan(code));
            for code in keys.into_iter().chain(mods) {
                self.scan(code, false);
            }
            self.keyboard_at = None;
        }

        pub fn ordered(&mut self, p: &[u8; 24]) {
            self.deliver(p, true);
        }

        /// The unordered copy of a packet, which may be lost or arrive late.
        pub fn datagram(&mut self, p: &[u8; 24]) {
            self.deliver(p, false);
        }

        /// A guest that only has the mouse, or a game profile.
        pub fn receive(&mut self, p: &[u8]) {
            match p.get(4) {
                Some(6 | 10) if self.focus.is_some() => self.game_input(p),
                Some(10) => self.desktop_input(p, false, false),
                _ => {}
            }
        }

        fn in_front(&mut self) -> bool {
            self.focus.as_mut().is_some_and(|f| f())
        }

        fn game_input(&mut self, p: &[u8]) {
            if self.sink.is_none() || (p[4] == 10 && !self.pointer) {
                return;
            }
            let front = self.in_front();
            let Some(event) = self.rx.receive(p, front, Instant::now()) else {
                return;
            };
            self.set_held(event.motion.held);
            if !self.rx.pointer_active() {
                self.clear_pointer();
            }
            if event.pointer {
                if !event.focused || !front {
                    self.clear_pointer();
                    return;
                }
                self.relative = !event.absolute;
                if event.absolute {
                    let at = u16::try_from(event.motion.dx)
                        .ok()
                        .zip(u16::try_from(event.motion.dy).ok());
                    let placed = at.is_some_and(|at| self.absolute == Some(at) || self.place(at));
                    self.absolute = at.filter(|_| placed);
                    self.set_buttons(if placed { event.buttons } else { 0 });
                    return;
                }
                self.absolute = None;
                self.set_buttons(event.buttons);
            }
            if (event.motion.dx != 0 || event.motion.dy != 0)
                && let Some(sink) = self.sink.as_mut()
            {
                sink.move_by(event.motion.dx, event.motion.dy);
            }
        }

        fn set_held(&mut self, next: u8) {
            let Some(sink) = self.sink.as_mut() else {
                return;
            };
            for (i, code) in GAME_KEYS.into_iter().enumerate() {
                let bit = 1 << i;
                if (self.held ^ next) & bit != 0 && sink.key(code, next & bit != 0) {
                    self.held ^= bit;
                }
            }
        }

        fn deliver(&mut self, p: &[u8; 24], ordered: bool) {
            if self.sink.is_none() {
                return;
            }
            match p[4] {
                10 => self.desktop_input(p, true, ordered),
                16 => match p[5] {
                    0 | 1 => {
                        self.keyboard_at = Some(Instant::now());
                        self.scan(p[6], p[5] == 1)
                    }
                    2 => {
                        self.release_keyboard();
                        self.clear_pointer();
                    }
                    3 => self.keyboard_at = Some(Instant::now()),
                    _ => {}
                },
                17 if self.rx.pointer_active() => {
                    let notch = |at: usize| {
                        i32::from(i16::from_be_bytes([p[at], p[at + 1]]).clamp(-2400, 2400))
                    };
                    let (vertical, horizontal) = (notch(5), notch(7));
                    if let Some(sink) = self.sink.as_mut()
                        && (vertical != 0 || horizontal != 0)
                    {
                        sink.wheel(vertical, horizontal);
                    }
                }
                _ => {}
            }
        }

        fn desktop_input(&mut self, p: &[u8], full: bool, ordered: bool) {
            if self.sink.is_none() || !matches!(p.len(), 18 | 24) || p[4] != 10 {
                return;
            }
            let seq = u32::from_be_bytes([p[0], p[1], p[2], p[3]]);
            let counted = full && engine::control::Edges::count(p).is_some();
            // An edge can be news even when the rest of its packet is not.
            let edge = counted && self.edges.take(p, ordered);
            if full {
                match self.mode.see(seq, p[16] == 0) {
                    engine::control::Turn::Same => {}
                    engine::control::Turn::Switched => {
                        self.rx = Default::default();
                        self.clear_pointer();
                    }
                    engine::control::Turn::Stale => {
                        if edge {
                            self.late_edge(p);
                        }
                        return;
                    }
                }
            }
            let Some(event) =
                self.rx
                    .receive_with_timeout(p, true, Instant::now(), POINTER_TIMEOUT)
            else {
                if edge {
                    self.late_edge(p);
                }
                return;
            };
            let buttons = if counted {
                self.edges.held()
            } else {
                event.buttons | if full { p[18] & 28 } else { 0 }
            };
            if event.focused && full && !event.absolute {
                self.relative = true;
                if (event.motion.dx != 0 || event.motion.dy != 0)
                    && let Some(sink) = self.sink.as_mut()
                {
                    sink.move_by(event.motion.dx, event.motion.dy);
                }
                self.set_buttons(buttons);
                return;
            }
            if !event.focused || !event.absolute {
                self.clear_pointer();
                return;
            }
            self.relative = false;
            let at = (
                event.motion.dx.clamp(0, 65535) as u16,
                event.motion.dy.clamp(0, 65535) as u16,
            );
            // Avoid fighting the local cursor between movements. Reposition on every press.
            if self.absolute != Some(at) || buttons & !self.buttons != 0 {
                if !self.place(at) {
                    self.clear_pointer();
                    return;
                }
                self.absolute = Some(at);
            }
            self.set_buttons(buttons);
        }

        /// A click from the ordered channel that newer movement already passed by. It lands
        /// where it was made, and the next packet puts the pointer back.
        fn late_edge(&mut self, p: &[u8]) {
            if p[14] == 1 && p[16] == 1 && !self.mode.relative() {
                let q = |at: usize| i32::from_be_bytes([p[at], p[at + 1], p[at + 2], p[at + 3]]);
                let (x, y) = (q(6), q(10));
                let (Ok(x), Ok(y)) = (u16::try_from(x), u16::try_from(y)) else {
                    return;
                };
                if !self.place((x, y)) {
                    self.clear_pointer();
                    return;
                }
                self.absolute = Some((x, y));
            }
            self.set_buttons(self.edges.held());
        }

        fn place(&mut self, (x, y): (u16, u16)) -> bool {
            self.sink.as_mut().is_some_and(|s| s.move_to(x, y))
        }

        fn set_buttons(&mut self, next: u8) {
            let Some(sink) = self.sink.as_mut() else {
                return;
            };
            for (bit, code) in BUTTONS {
                if (self.buttons ^ next) & bit != 0
                    && sink.button(code, next & bit != 0, !self.relative)
                {
                    self.buttons ^= bit;
                }
            }
        }

        fn clear_pointer(&mut self) {
            self.absolute = None;
            self.set_buttons(0);
        }

        pub fn expire(&mut self) {
            if !self.scan_codes.is_empty()
                && self
                    .keyboard_at
                    .is_none_or(|t| t.elapsed() >= KEYBOARD_TIMEOUT)
            {
                self.release_keyboard();
            }
            if self.rx.active() {
                if self.focus.is_some() {
                    let front = self.in_front();
                    self.rx.expire(Instant::now(), front);
                } else {
                    self.rx.expire_with(Instant::now(), true, POINTER_TIMEOUT);
                }
            }
            if !self.rx.pointer_active() {
                self.clear_pointer();
            }
            // Only lets go: a key that failed to go up is tried again.
            self.set_held(self.held & self.rx.held());
        }
    }

    impl Drop for Game {
        fn drop(&mut self) {
            self.release_keyboard();
            self.set_held(0);
            self.set_buttons(0);
        }
    }
}

pub mod gamepads {
    use stream_access::pad;

    /// A report for one controller: 19 bytes, as built by `pad::Sender`.
    pub fn parse(p: &[u8]) -> Option<pad::State> {
        if p.len() != 19 || p[4] != 7 || p[5] >= 4 || p[6] > 1 {
            return None;
        }
        p[6..].try_into().ok()
    }

    /// XInput buttons to the codes of the `xpad` driver, and the two hat axes.
    pub fn buttons(mask: u16) -> ([(u16, bool); 11], i32, i32) {
        let down = |bit: u16| mask & bit != 0;
        let hat =
            |negative: u16, positive: u16| i32::from(down(positive)) - i32::from(down(negative));
        (
            [
                (0x130, down(0x1000)), // A
                (0x131, down(0x2000)), // B
                (0x133, down(0x4000)), // X
                (0x134, down(0x8000)), // Y
                (0x136, down(0x0100)), // LB
                (0x137, down(0x0200)), // RB
                (0x13a, down(0x0020)), // back
                (0x13b, down(0x0010)), // start
                (0x13c, down(0x0400)), // guide
                (0x13d, down(0x0040)), // left stick
                (0x13e, down(0x0080)), // right stick
            ],
            hat(0x0004, 0x0008),
            hat(0x0001, 0x0002),
        )
    }

    /// Axes in the order X, Y, RX, RY, Z, RZ. XInput counts Y upwards, Linux downwards.
    pub fn axes(state: &pad::State) -> [i32; 6] {
        let stick = |i: usize| i16::from_be_bytes([state[i], state[i + 1]]);
        [
            i32::from(stick(5)),
            i32::from(!stick(7)),
            i32::from(stick(9)),
            i32::from(!stick(11)),
            i32::from(state[3]),
            i32::from(state[4]),
        ]
    }

    #[cfg(target_os = "linux")]
    pub use system::{Pads, check};

    #[cfg(target_os = "linux")]
    mod system {
        use super::*;
        use crate::linux_input::{Focus, system::focus, uinput::Gamepad};
        use anyhow::{Result, ensure};
        use quinn::Connection;
        use std::{
            sync::mpsc,
            thread::JoinHandle,
            time::{Duration, Instant},
        };
        use stream_access::pad::Silence;

        type Report = (pad::State, Instant);
        enum Event {
            Rumble(usize, u8, u8),
            Failed(usize, anyhow::Error),
        }

        /// Each controller lives in its own thread: a game that uploads an effect waits for the
        /// answer, whatever the keyboard and mouse loop is doing.
        struct Slot {
            reports: mpsc::Sender<Report>,
            worker: JoinHandle<()>,
        }
        impl Slot {
            fn open(
                i: usize,
                first: Report,
                previous: Option<JoinHandle<()>>,
                events: mpsc::Sender<Event>,
            ) -> Self {
                let (reports, queue) = mpsc::channel();
                let _ = reports.send(first);
                let worker = std::thread::spawn(move || {
                    if let Some(previous) = previous {
                        let _ = previous.join();
                    }
                    if let Err(e) = serve(i, &queue, &events) {
                        let _ = events.send(Event::Failed(i, e));
                    }
                });
                Self { reports, worker }
            }
        }

        /// Runs until the controller is detached or stays silent for too long.
        fn serve(
            i: usize,
            queue: &mpsc::Receiver<Report>,
            events: &mpsc::Sender<Event>,
        ) -> Result<()> {
            let mut device = Gamepad::create()?;
            let mut watch = pad::Watch::new(Instant::now());
            let mut waiting = queue.try_iter().last();
            loop {
                let next = match waiting.take() {
                    Some(report) => Ok(report),
                    None => queue.recv_timeout(Duration::from_millis(8)),
                };
                match next {
                    Ok((state, at)) => {
                        if watch.report(&state, at, Instant::now()) {
                            device.report(&state)?;
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
                }
                match watch.check(Instant::now()) {
                    Silence::Fine => {}
                    Silence::Release => device.report(&pad::NEUTRAL)?,
                    Silence::Remove => return Ok(()),
                }
                if let Some([large, small]) = device.rumble() {
                    let _ = events.send(Event::Rumble(i, large, small));
                }
            }
        }

        pub struct Pads {
            slots: [Option<Slot>; 4],
            leaving: [Option<JoinHandle<()>>; 4],
            events: (mpsc::Sender<Event>, mpsc::Receiver<Event>),
            seq: [u32; 4],
            allowed: bool,
            /// Present in a game profile: the controllers only work while the game is in front.
            focus: Option<Focus>,
            unavailable: bool,
            vibration: [pad::Rumble; 4],
        }

        impl Pads {
            /// Only the host side exists here: the Linux window reads its own controllers.
            pub fn new(_client: bool, pid: u32, allow: bool) -> Self {
                let game =
                    allow && pid != 0 && std::env::var("STREAM_VIRTUAL_PAD").as_deref() == Ok("1");
                let focus = game.then(|| focus(pid).ok()).flatten();
                Self {
                    slots: Default::default(),
                    leaving: Default::default(),
                    events: mpsc::channel(),
                    seq: [0; 4],
                    allowed: focus.is_some(),
                    focus,
                    unavailable: false,
                    vibration: Default::default(),
                }
            }
            pub fn enable_desktop(&mut self) {
                self.focus = None;
                self.allowed = std::env::var("STREAM_VIRTUAL_PAD").as_deref() != Ok("0");
            }
            pub fn receive(&mut self, p: &[u8]) -> Result<()> {
                if !self.allowed {
                    return Ok(());
                }
                let Some(state) = parse(p) else {
                    return Ok(());
                };
                let i = p[5] as usize;
                let seq = u32::from_be_bytes(p[..4].try_into()?);
                if (seq.wrapping_sub(self.seq[i]) as i32) <= 0 {
                    return Ok(());
                }
                self.seq[i] = seq;
                if state[0] == 0 {
                    if let Some(slot) = self.slots[i].take() {
                        self.leaving[i] = Some(slot.worker);
                    }
                    self.vibration[i].clear();
                } else if !self.unavailable {
                    if self.focus.as_mut().is_none_or(|f| f()) {
                        self.apply(i, state);
                    } else if self.slots[i].is_some() {
                        // The game lost the focus: release, but keep the controller plugged.
                        self.apply(i, pad::NEUTRAL);
                    }
                }
                Ok(())
            }
            fn apply(&mut self, i: usize, state: pad::State) {
                let mut report = (state, Instant::now());
                if let Some(slot) = &self.slots[i] {
                    match slot.reports.send(report) {
                        Ok(()) => return,
                        Err(mpsc::SendError(unsent)) => report = unsent,
                    }
                }
                let previous = self.slots[i]
                    .take()
                    .map(|slot| slot.worker)
                    .or_else(|| self.leaving[i].take());
                self.slots[i] = Some(Slot::open(i, report, previous, self.events.0.clone()));
            }
            fn vibrate(&mut self, c: &Connection, i: usize, front: bool) -> Result<()> {
                if let Some([large, small]) = self.vibration[i].poll(front, Instant::now()) {
                    c.send_datagram(vec![0, 0, 0, 0, 8, i as u8, large, small].into())?;
                }
                Ok(())
            }
            pub fn tick(&mut self, c: &Connection, _ticket: Option<[u8; 16]>) -> Result<()> {
                if !self.allowed {
                    return Ok(());
                }
                let front = self.focus.as_mut().is_none_or(|f| f());
                while let Ok(event) = self.events.1.try_recv() {
                    match event {
                        Event::Rumble(i, large, small) if self.slots[i].is_some() => {
                            self.vibration[i].set([large, small], Instant::now());
                            // At once, so a pulse shorter than the tick is not lost.
                            self.vibrate(c, i, front)?;
                        }
                        Event::Rumble(..) => {}
                        Event::Failed(i, e) => {
                            self.slots[i] = None;
                            self.vibration[i].clear();
                            self.unavailable = true;
                            println!("pad-unavailable");
                            eprintln!(
                                "Controle virtual indisponível (verifique /dev/uinput): {e:#}"
                            );
                        }
                    }
                }
                for i in 0..4 {
                    self.vibrate(c, i, front)?;
                }
                Ok(())
            }
        }
        impl Drop for Pads {
            fn drop(&mut self) {
                // Closing every queue first lets the workers unplug at the same time.
                let mut workers: Vec<_> =
                    self.leaving.iter_mut().filter_map(Option::take).collect();
                workers.extend(
                    self.slots
                        .iter_mut()
                        .filter_map(Option::take)
                        .map(|slot| slot.worker),
                );
                for worker in workers {
                    let _ = worker.join();
                }
            }
        }

        /// `stream pad-test`: plugs the controllers, presses something and unplugs.
        pub fn check(count: usize) -> Result<()> {
            ensure!((1..=4).contains(&count), "1..4");
            let mut pads = Vec::new();
            for i in 0..count {
                let mut device = Gamepad::create()?;
                let mut state = pad::NEUTRAL;
                state[1] = 0x10;
                device.report(&state)?;
                println!("pad={i} created=1");
                pads.push(device);
            }
            std::thread::sleep(Duration::from_millis(300));
            drop(pads);
            println!("released={count}");
            Ok(())
        }
    }
}

#[cfg(target_os = "linux")]
pub mod uinput;

#[cfg(target_os = "linux")]
mod system;

/// Whether this Host lets a guest control one program.
#[cfg(target_os = "linux")]
pub fn game_requested() -> bool {
    system::game_pid() != 0
}

#[cfg(test)]
mod tests {
    use super::controls::Game;
    use super::*;
    use std::{
        sync::{Arc, Mutex},
        time::{Duration, Instant},
    };

    #[derive(Clone, Default)]
    struct Record(Arc<Mutex<Vec<String>>>);
    impl Record {
        fn push(&self, text: String) -> bool {
            self.0.lock().unwrap().push(text);
            true
        }
        fn take(&self) -> Vec<String> {
            std::mem::take(&mut self.0.lock().unwrap())
        }
    }
    impl Injector for Record {
        fn key(&mut self, code: u16, down: bool) -> bool {
            self.push(format!("key {code} {}", u8::from(down)))
        }
        fn button(&mut self, code: u16, down: bool, absolute: bool) -> bool {
            self.push(format!(
                "button {code:#x} {} {}",
                u8::from(down),
                u8::from(absolute)
            ))
        }
        fn move_to(&mut self, x: u16, y: u16) -> bool {
            self.push(format!("to {x} {y}"))
        }
        fn move_by(&mut self, dx: i32, dy: i32) -> bool {
            self.push(format!("by {dx} {dy}"))
        }
        fn wheel(&mut self, vertical: i32, horizontal: i32) {
            self.push(format!("wheel {vertical} {horizontal}"));
        }
    }

    fn keyboard(action: u8, scan: u8) -> [u8; 24] {
        let mut p = [0; 24];
        p[4..7].copy_from_slice(&[16, action, scan]);
        p
    }

    fn mouse(seq: u8, buttons: u8, x: i32, y: i32) -> [u8; 24] {
        let mut p = [0; 24];
        p[3] = seq;
        p[4] = 10;
        p[6..10].copy_from_slice(&x.to_be_bytes());
        p[10..14].copy_from_slice(&y.to_be_bytes());
        p[14..17].copy_from_slice(&[1, buttons, 1]);
        p
    }

    #[test]
    fn scancodes_cover_the_extended_keys() {
        assert_eq!(key(0x1e), Some(30)); // A
        assert_eq!(key(0x9d), Some(97)); // right control
        assert_eq!(key(0xdb), Some(125)); // left Windows key
        assert_eq!(key(0x45), Some(69)); // Num Lock
        assert_eq!(key(0xc5), Some(69)); // Num Lock from an older player
        assert_eq!(key(0xb7), Some(99)); // Print Screen
        assert_eq!(key(0x73), Some(89)); // ABNT2 slash
        assert_eq!(key(0x7e), Some(121)); // ABNT2 keypad dot
        assert_eq!(key(0), None);
        assert_eq!(key(0x80), None);
        assert_eq!(key(0x7f), None);
    }

    #[test]
    fn surface_projects_into_the_desktop() {
        let surface = Surface {
            x: 1920,
            y: 0,
            width: 1280,
            height: 720,
            desktop_width: 3200,
            desktop_height: 1080,
        };
        assert_eq!(surface.pixel(0, 0), (1920, 0));
        assert_eq!(surface.pixel(65535, 65535), (3199, 719));
        assert_eq!(surface.absolute(65535, 0), (65535, 0));
        assert_eq!(surface.absolute(0, 65535).1, 43670);
        // The window of a game seen from the monitor that is shared, and from the one beside it.
        assert_eq!(
            surface.inside((1920, 0, 1280, 720), 0, 65535),
            Some((0, 65535))
        );
        assert_eq!(
            surface.inside((1280, 0, 1920, 1080), 0, 0),
            Some((21856, 0))
        );
        assert_eq!(surface.inside((0, 0, 1920, 1080), 0, 0), None);
        assert!(surface.fits());
        assert!(!Surface { x: 1921, ..surface }.fits());
    }

    #[test]
    fn notches_keep_the_rest_and_forget_it_on_reversal() {
        let mut notches = Notches::default();
        assert_eq!(notches.add(60), 0);
        assert_eq!(notches.add(60), 1);
        assert_eq!(notches.add(-60), 0);
        assert_eq!(notches.add(-200), -2);
    }

    #[test]
    fn keys_release_on_command_timeout_and_drop_with_modifiers_last() {
        let record = Record::default();
        let mut game = Game::with(Box::new(record.clone()));
        for scan in [0xdbu8, 0x38, 0x20] {
            game.ordered(&keyboard(1, scan));
        }
        record.take();
        game.ordered(&keyboard(2, 0));
        assert_eq!(record.take(), ["key 32 0", "key 56 0", "key 125 0"]);
        game.ordered(&keyboard(1, 0x1e));
        record.take();
        game.expire();
        assert!(record.take().is_empty());
        std::thread::sleep(Duration::from_millis(520));
        game.expire();
        assert_eq!(record.take(), ["key 30 0"]);
        game.ordered(&keyboard(1, 0x1e));
        record.take();
        drop(game);
        assert_eq!(record.take(), ["key 30 0"]);
    }

    #[test]
    fn pointer_places_clicks_and_releases_when_quiet() {
        let record = Record::default();
        let mut game = Game::with(Box::new(record.clone()));
        game.ordered(&mouse(1, 1, 65535, 0));
        assert_eq!(record.take(), ["to 65535 0", "button 0x110 1 1"]);
        let start = Instant::now();
        std::thread::sleep(Duration::from_millis(270));
        game.expire();
        assert!(start.elapsed() >= Duration::from_millis(250));
        assert_eq!(record.take(), ["button 0x110 0 1"]);
    }

    #[test]
    fn a_click_lost_on_the_way_is_played_from_the_ordered_copy() {
        let record = Record::default();
        let mut game = Game::with(Box::new(record.clone()));
        let mut stamp = engine::control::EdgeStamp::default();
        let mut sent = |seq: u8, buttons: u8, x: i32| {
            let mut p = mouse(seq, buttons, x, 0);
            stamp.stamp(&mut p);
            p
        };
        let (down, up) = (sent(1, 1, 0), sent(2, 0, 65535));
        game.datagram(&up);
        game.ordered(&down);
        game.ordered(&up);
        assert_eq!(
            record.take(),
            [
                "to 65535 0",
                "to 0 0",
                "button 0x110 1 1",
                "to 65535 0",
                "button 0x110 0 1"
            ]
        );
    }

    #[test]
    fn a_game_profile_only_reaches_the_program_in_front() {
        use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
        let record = Record::default();
        let front = Arc::new(AtomicBool::new(true));
        let seen = front.clone();
        let mut game = Game::profile(
            Box::new(record.clone()),
            Box::new(move || seen.load(Relaxed)),
            true,
        );
        let mut press = mouse(1, 1, 0, 65535);
        press[5] = 0b0001_0001; // W and space
        game.receive(&press);
        assert_eq!(
            record.take(),
            ["key 17 1", "key 57 1", "to 0 65535", "button 0x110 1 1"]
        );
        // The whole keyboard belongs to the desktop grant.
        game.receive(&keyboard(1, 0x1e));
        assert!(record.take().is_empty());
        front.store(false, Relaxed);
        game.expire();
        let released = record.take();
        assert_eq!(released, ["button 0x110 0 1", "key 17 0", "key 57 0"]);
        press[3] = 2;
        game.receive(&press);
        assert!(record.take().is_empty());

        let mut keys_only = Game::profile(Box::new(record.clone()), Box::new(|| true), false);
        keys_only.receive(&press);
        assert!(record.take().is_empty());
    }

    #[test]
    fn a_window_may_belong_to_a_child_of_the_authorized_program() {
        let parent = |pid| match pid {
            40 => Some(30),
            30 => Some(20),
            20 => Some(1),
            _ => None,
        };
        assert!(descends(40, 20, parent) && descends(20, 20, parent));
        assert!(!descends(20, 40, parent));
        assert!(!descends(40, 0, parent) && !descends(0, 0, parent));
        assert!(!descends(7, 20, |_| Some(7)));
    }

    #[test]
    fn a_viewer_injects_nothing() {
        let mut game = Game::default();
        game.ordered(&keyboard(1, 0x1e));
        game.receive(&mouse(1, 1, 0, 0));
        game.expire();
    }

    #[test]
    fn controller_report_maps_to_xpad() {
        let mut state = stream_access::pad::NEUTRAL;
        state[1..3].copy_from_slice(&0x1001u16.to_be_bytes());
        state[3] = 200;
        state[7..9].copy_from_slice(&32767i16.to_be_bytes());
        let (keys, x, y) = gamepads::buttons(0x1001 | 0x0008);
        assert!(keys[0].1 && !keys[1].1);
        assert_eq!((x, y), (1, -1));
        assert_eq!(gamepads::axes(&state), [0, -32768, 0, -1, 200, 0]);
    }

    /// Needs write access to `/dev/uinput` and read access to `/dev/input`:
    /// `cargo test -- --ignored uinput_devices` as root or with the Stream udev rule.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "needs /dev/uinput"]
    fn uinput_devices_deliver_what_is_sent() {
        use std::{io::Read, os::unix::fs::OpenOptionsExt, time::Duration};
        fn node(name: &str) -> std::fs::File {
            for _ in 0..200 {
                let found = std::fs::read_dir("/sys/class/input")
                    .unwrap()
                    .flatten()
                    .filter(|e| e.file_name().to_string_lossy().starts_with("event"))
                    .find(|e| {
                        std::fs::read_to_string(e.path().join("device/name"))
                            .is_ok_and(|n| n.trim() == name)
                    });
                if let Some(entry) = found
                    && let Ok(file) = std::fs::File::options()
                        .read(true)
                        .custom_flags(libc::O_NONBLOCK)
                        .open(std::path::Path::new("/dev/input").join(entry.file_name()))
                {
                    return file;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("{name} did not appear");
        }
        /// (type, code, value) of what arrived; the two time fields are skipped.
        fn events(mut file: &std::fs::File) -> Vec<(u16, u16, i32)> {
            std::thread::sleep(Duration::from_millis(100));
            let size = size_of::<libc::input_event>();
            let head = size - 8;
            let mut data = vec![0u8; size * 64];
            let read = file.read(&mut data).unwrap_or(0);
            data[..read]
                .chunks_exact(size)
                .map(|e| {
                    (
                        u16::from_ne_bytes([e[head], e[head + 1]]),
                        u16::from_ne_bytes([e[head + 2], e[head + 3]]),
                        i32::from_ne_bytes([e[head + 4], e[head + 5], e[head + 6], e[head + 7]]),
                    )
                })
                .collect()
        }
        let surface = Surface {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            desktop_width: 1920,
            desktop_height: 1080,
        };
        let mut desk = uinput::Desk::create(move || surface).unwrap();
        let keyboard = node("Stream keyboard");
        let pointer = node("Stream absolute pointer");
        assert!(desk.key(30, true));
        assert!(desk.key(30, false));
        let keys = events(&keyboard);
        assert!(
            keys.contains(&(1, 30, 1)) && keys.contains(&(1, 30, 0)),
            "{keys:?}"
        );
        assert!(desk.move_to(65535, 0));
        let moved = events(&pointer);
        assert!(moved.contains(&(3, 0, 65535)), "{moved:?}");
        let mut pad = uinput::Gamepad::create().unwrap();
        let node = node("Microsoft X-Box 360 pad");
        let mut state = stream_access::pad::State::default();
        state[0] = 1;
        state[1] = 0x10; // A
        pad.report(&state).unwrap();
        let pressed = events(&node);
        assert!(pressed.contains(&(1, 0x130, 1)), "{pressed:?}");
    }
}
