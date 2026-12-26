//! Game profiles stay foreground-bound. Full input requires the separate Desktop grant.
use crate::{flat_pointer, locks};
use std::time::Instant;
use windows_sys::Win32::{
    Foundation::POINT,
    Graphics::Gdi::ClientToScreen,
    UI::{
        Input::{KeyboardAndMouse::*, XboxController::*},
        WindowsAndMessaging::*,
    },
};
/// In the order of `locks::SCANS`.
const LOCKS: [u16; 3] = [VK_CAPITAL, VK_NUMLOCK, VK_SCROLL];
const KEYS: [u16; 7] = [VK_W, VK_A, VK_S, VK_D, VK_SPACE, VK_E, VK_F];
pub fn foreground(pid: u32) -> bool {
    let mut current = 0;
    // SAFETY: current é gravável durante a chamada. PID zero nunca concede controle.
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), &mut current);
    }
    pid != 0 && current == pid
}
/// Which locks are on, in the bits of the packet. A thread keeps the state its message queue was
/// made with until it reads key messages, and this one never does, so each reading takes a new one.
#[cfg(not(test))]
fn locks_on() -> Option<u8> {
    let read = || {
        let mut msg = MSG::default();
        // SAFETY: msg is writable. PeekMessageW makes the queue; GetKeyState takes no pointers.
        unsafe {
            PeekMessageW(
                &mut msg,
                std::ptr::null_mut(),
                WM_USER,
                WM_USER,
                PM_NOREMOVE,
            );
            (0..LOCKS.len()).fold(0, |on, i| {
                on | ((GetKeyState(LOCKS[i].into()) & 1) as u8) << i
            })
        }
    };
    std::thread::Builder::new().spawn(read).ok()?.join().ok()
}
#[cfg(test)]
fn locks_on() -> Option<u8> {
    Some(LOCKS_ON.with(|v| v.get()))
}
pub struct Controller {
    pid: u32,
    motion: engine::control::Snapshot,
    enabled: bool,
}
impl Controller {
    pub fn new(pid: u32, allow: bool) -> Self {
        Self {
            pid,
            motion: Default::default(),
            enabled: allow
                && std::env::var("STREAM_VIRTUAL_PAD").as_deref() != Ok("1")
                && std::env::var("STREAM_PAD").as_deref() == Ok("1"),
        }
    }
    pub fn poll(&mut self) -> Option<bytes::Bytes> {
        if !self.enabled {
            return None;
        }
        let p = &mut self.motion;
        p.seq = p.seq.wrapping_add(1);
        p.held = 0;
        p.focused = false;
        if foreground(self.pid) {
            let mut state = XINPUT_STATE::default();
            // SAFETY: state aponta para um XINPUT_STATE inicializado. Só consulta o controle 0.
            if unsafe { XInputGetState(0, &mut state) } == 0 {
                p.focused = true;
                let g = state.Gamepad;
                let b = g.wButtons;
                let pressed = [
                    g.sThumbLY > 12000 || b & 1 != 0,
                    g.sThumbLX < -12000 || b & 4 != 0,
                    g.sThumbLY < -12000 || b & 2 != 0,
                    g.sThumbLX > 12000 || b & 8 != 0,
                    b & XINPUT_GAMEPAD_A != 0,
                    b & XINPUT_GAMEPAD_X != 0,
                    b & XINPUT_GAMEPAD_B != 0,
                ];
                for (i, down) in pressed.iter().enumerate() {
                    p.held |= (*down as u8) << i;
                }
                let axis = |v: i16| {
                    if i32::from(v).abs() < 8500 {
                        0
                    } else {
                        i32::from(v) / 4096
                    }
                };
                p.x = p.x.wrapping_add(axis(g.sThumbRX));
                p.y = p.y.wrapping_sub(axis(g.sThumbRY));
            }
        }
        Some(bytes::Bytes::copy_from_slice(&p.encode()))
    }
}
#[derive(Default)]
pub struct Game {
    pid: u32,
    rx: engine::control::Sources,
    held: u8,
    pointer: bool,
    pen: crate::pen::Pen,
    touch: crate::touch::Touch,
    buttons: u8,
    absolute: Option<(i32, i32)>,
    desktop: Option<crate::display::DesktopTarget>,
    cached_bounds: Option<crate::display::Bounds>,
    #[cfg(not(test))]
    cached_vscreen: Option<(i32, i32, i32, i32)>,
    bounds_checked_at: Option<Instant>,
    scan_codes: std::collections::BTreeSet<u8>,
    keyboard_at: Option<Instant>,
    mode: engine::control::Mode,
    edges: engine::control::Edges,
    flat: flat_pointer::Hold,
}
impl Game {
    #[allow(dead_code)]
    pub fn desktop() -> anyhow::Result<Self> {
        Self::desktop_for(None)
    }
    pub fn desktop_for(key_override: Option<&str>) -> anyhow::Result<Self> {
        flat_pointer::recover();
        let mut game = Self::default();
        game.desktop = Some(crate::display::DesktopTarget::selected_for(key_override)?);
        Ok(game)
    }
    fn is_modifier_scan(code: u8) -> bool {
        matches!(code, 0x1d | 0x9d | 0x2a | 0x36 | 0x38 | 0xb8 | 0xdb | 0xdc)
    }
    fn scan(&mut self, code: u8, down: bool) {
        // Low seven bits are Set 1 make codes (up to 0x7e for JIS/ABNT2). The top bit represents E0.
        let scan = code & 127;
        if scan == 0 || scan > 0x7e || (!down && !self.scan_codes.contains(&code)) {
            return;
        }
        let ki = KEYBDINPUT {
            wScan: u16::from(scan),
            dwFlags: KEYEVENTF_SCANCODE
                | if code & 128 != 0 {
                    KEYEVENTF_EXTENDEDKEY
                } else {
                    0
                }
                | if down { 0 } else { KEYEVENTF_KEYUP },
            ..Default::default()
        };
        if Self::emit(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki },
        }) {
            if down {
                self.scan_codes.insert(code);
            } else {
                self.scan_codes.remove(&code);
            }
        }
    }
    /// By the name of the key, as in Microsoft's own sample for the lights of the keyboard: by its
    /// place alone, Num Lock is Pause while Ctrl is down.
    fn match_locks(&mut self, mask: u8, wanted: u8) {
        if mask & 7 == 0 {
            return;
        }
        let Some(on) = locks_on() else {
            return;
        };
        for i in locks::taps(mask, wanted, on, &self.scan_codes) {
            let press = |up| {
                let ki = KEYBDINPUT {
                    wVk: LOCKS[i],
                    wScan: locks::SCANS[i].into(),
                    dwFlags: up
                        | if LOCKS[i] == VK_NUMLOCK {
                            KEYEVENTF_EXTENDEDKEY
                        } else {
                            0
                        },
                    ..Default::default()
                };
                Self::emit(INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 { ki },
                })
            };
            if press(0) {
                press(KEYEVENTF_KEYUP);
            }
        }
    }
    fn release_keyboard(&mut self) {
        let (mods, keys): (Vec<u8>, Vec<u8>) = self
            .scan_codes
            .iter()
            .copied()
            .partition(|&code| Self::is_modifier_scan(code));
        for code in keys {
            self.scan(code, false);
        }
        for code in mods {
            self.scan(code, false);
        }
        self.keyboard_at = None;
    }
    fn current_bounds(&mut self) -> Option<crate::display::Bounds> {
        let target = self.desktop.as_ref()?;
        #[cfg(test)]
        if matches!(target, crate::display::DesktopTarget::Simulated(_)) {
            let bounds = target.bounds();
            if bounds.is_none() {
                self.rx.expire(Instant::now(), false);
                self.release_keyboard();
                self.clear_pointer();
            }
            return bounds;
        }
        let now = Instant::now();
        if self.cached_bounds.is_some()
            && self.bounds_checked_at.is_some_and(|at| {
                now.saturating_duration_since(at) < std::time::Duration::from_millis(250)
            })
        {
            return self.cached_bounds;
        }
        let bounds = target.bounds();
        self.cached_bounds = bounds;
        #[cfg(not(test))]
        {
            // SAFETY: GetSystemMetrics takes integer metric indices with no pointers.
            self.cached_vscreen = Some(unsafe {
                (
                    GetSystemMetrics(SM_XVIRTUALSCREEN),
                    GetSystemMetrics(SM_YVIRTUALSCREEN),
                    GetSystemMetrics(SM_CXVIRTUALSCREEN),
                    GetSystemMetrics(SM_CYVIRTUALSCREEN),
                )
            });
        }
        self.bounds_checked_at = Some(now);
        if bounds.is_none() {
            // Keep the original target and packet sequence. Never fall back to
            // another screen, even when the OS reuses the same GDI name.
            self.rx.expire(now, false);
            self.release_keyboard();
            self.clear_pointer();
        }
        bounds
    }
    pub fn ordered(&mut self, p: &[u8; 24]) {
        self.deliver(p, true);
    }
    /// The unordered copy of a packet, which may be lost or arrive late.
    pub fn datagram(&mut self, p: &[u8; 24]) {
        self.deliver(p, false);
    }
    fn deliver(&mut self, p: &[u8; 24], ordered: bool) {
        let Some(bounds) = self.current_bounds() else {
            return;
        };
        match p[4] {
            10 => self.desktop_input(p, bounds, true, ordered),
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
                4 => self.match_locks(p[6], p[7]),
                _ => {}
            },
            17 if self.rx.pointer_active() => {
                for (offset, flags) in [(5, MOUSEEVENTF_WHEEL), (7, MOUSEEVENTF_HWHEEL)] {
                    let motion = i16::from_be_bytes([p[offset], p[offset + 1]]).clamp(-2400, 2400);
                    if motion != 0 {
                        let mi = MOUSEINPUT {
                            dwFlags: flags,
                            mouseData: i32::from(motion) as u32,
                            ..Default::default()
                        };
                        Self::emit(INPUT {
                            r#type: INPUT_MOUSE,
                            Anonymous: INPUT_0 { mi },
                        });
                    }
                }
            }
            _ => {}
        }
    }
    fn desktop_input(
        &mut self,
        p: &[u8],
        bounds: crate::display::Bounds,
        full: bool,
        ordered: bool,
    ) {
        if !matches!(p.len(), 18 | 24) || p[4] != 10 {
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
                    // A camera changes the mode with the button down. Letting go of it here would
                    // give the pointer back, and the mode would change again.
                    self.rx = Default::default();
                    self.pen.release();
                    self.absolute = None;
                    if !self.mode.relative() {
                        self.flat.end(&flat_pointer::PC);
                    }
                }
                engine::control::Turn::Stale => {
                    if edge {
                        self.late_edge(p, bounds);
                    }
                    return;
                }
            }
        }
        let Some(event) = self.rx.receive_with_timeout(
            p,
            true,
            Instant::now(),
            std::time::Duration::from_millis(250),
        ) else {
            if edge {
                self.late_edge(p, bounds);
            }
            return;
        };
        let buttons = if counted {
            self.edges.held()
        } else {
            event.buttons | if full { p[18] & 28 } else { 0 }
        };
        if event.focused && full && !event.absolute {
            self.flat.relative(&flat_pointer::PC, Instant::now());
            if event.motion.dx != 0 || event.motion.dy != 0 {
                let mi = MOUSEINPUT {
                    dwFlags: MOUSEEVENTF_MOVE,
                    dx: event.motion.dx,
                    dy: event.motion.dy,
                    ..Default::default()
                };
                Self::emit(INPUT {
                    r#type: INPUT_MOUSE,
                    Anonymous: INPUT_0 { mi },
                });
            }
            self.set_buttons(buttons);
            return;
        }
        if !event.focused || !event.absolute {
            self.clear_pointer();
            return;
        }
        let pt = Self::project(bounds, event.motion.dx, event.motion.dy);
        // Avoid fighting the local cursor between movements. Reposition on every press.
        if self.absolute != Some(pt) || buttons & !self.buttons != 0 {
            if !self.place(pt) {
                self.clear_pointer();
                return;
            }
            self.absolute = Some(pt);
        }
        self.set_buttons(buttons);
    }
    fn project((left, top, width, height): crate::display::Bounds, x: i32, y: i32) -> (i32, i32) {
        let axis = |start: i32, len: u32, q: i32| {
            start + ((i64::from(len - 1) * i64::from(q) + 32767) / 65535) as i32
        };
        (axis(left, width, x), axis(top, height, y))
    }
    /// A click from the ordered channel that newer movement already passed by. It lands where
    /// it was made, and the next packet puts the pointer back.
    fn late_edge(&mut self, p: &[u8], bounds: crate::display::Bounds) {
        if p[14] == 1 && p[16] == 1 && !self.mode.relative() {
            let q = |at: usize| i32::from_be_bytes([p[at], p[at + 1], p[at + 2], p[at + 3]]);
            let (x, y) = (q(6), q(10));
            if !(0..=65535).contains(&x) || !(0..=65535).contains(&y) {
                return;
            }
            let pt = Self::project(bounds, x, y);
            if !self.place(pt) {
                self.clear_pointer();
                return;
            }
            self.absolute = Some(pt);
        }
        self.set_buttons(self.edges.held());
    }
    #[cfg(not(test))]
    fn place(&mut self, (x, y): (i32, i32)) -> bool {
        // SAFETY: normalized coordinates were validated by Sources and mapped to the captured output.
        unsafe {
            let (vx, vy, vw, vh) = *self.cached_vscreen.get_or_insert_with(|| {
                (
                    GetSystemMetrics(SM_XVIRTUALSCREEN),
                    GetSystemMetrics(SM_YVIRTUALSCREEN),
                    GetSystemMetrics(SM_CXVIRTUALSCREEN),
                    GetSystemMetrics(SM_CYVIRTUALSCREEN),
                )
            });
            if vw > 1 && vh > 1 {
                let dx = (((i64::from(x) - i64::from(vx)) * 65536 + 32768) / i64::from(vw))
                    .clamp(0, 65535) as i32;
                let dy = (((i64::from(y) - i64::from(vy)) * 65536 + 32768) / i64::from(vh))
                    .clamp(0, 65535) as i32;
                let mi = MOUSEINPUT {
                    dx,
                    dy,
                    dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                    ..Default::default()
                };
                if Self::emit(INPUT {
                    r#type: INPUT_MOUSE,
                    Anonymous: INPUT_0 { mi },
                }) {
                    return true;
                }
            }
            SetPhysicalCursorPos(x, y) != 0
        }
    }
    #[cfg(test)]
    fn place(&mut self, _: (i32, i32)) -> bool {
        true
    }

    pub fn new(allow: bool) -> Self {
        let pid = if allow {
            std::env::var("STREAM_GAME_PID")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0)
        } else {
            0
        };
        if pid != 0 {
            eprintln!(
                "Controle remoto autorizado para jogo em foco PID {pid}. Ctrl+C para encerrar."
            )
        }
        Self {
            pid,
            rx: Default::default(),
            held: 0,
            pen: Default::default(),
            touch: Default::default(),
            pointer: allow && std::env::var("STREAM_INPUT").as_deref() == Ok("1"),
            buttons: 0,
            absolute: None,
            desktop: None,
            cached_bounds: None,
            #[cfg(not(test))]
            cached_vscreen: None,
            bounds_checked_at: None,
            scan_codes: Default::default(),
            keyboard_at: None,
            mode: Default::default(),
            edges: Default::default(),
            flat: Default::default(),
        }
    }
    #[cfg(test)]
    fn emit(e: INPUT) -> bool {
        if FAIL_EVENT.with(|v| v.replace(false)) {
            return false;
        }
        // SAFETY: only keyboard INPUTs are read when r#type == INPUT_KEYBOARD.
        unsafe {
            if e.r#type == INPUT_KEYBOARD {
                let ki = e.Anonymous.ki;
                let code = (ki.wScan as u8)
                    | if ki.dwFlags & KEYEVENTF_EXTENDEDKEY != 0 {
                        0x80
                    } else {
                        0
                    };
                let down = ki.dwFlags & KEYEVENTF_KEYUP == 0;
                KEY_LOG.with(|log| log.borrow_mut().push((code, down)));
            }
        }
        true
    }
    #[cfg(not(test))]
    fn emit(e: INPUT) -> bool {
        // SAFETY: o layout vem do SDK e enviamos um único evento de tamanho conhecido.
        unsafe { SendInput(1, &e, size_of::<INPUT>() as i32) == 1 }
    }
    fn set(&mut self, next: u8) {
        for (i, vk) in KEYS.iter().enumerate() {
            let mask = 1 << i;
            if (self.held ^ next) & mask == 0 {
                continue;
            }
            let flags = if next & mask == 0 { KEYEVENTF_KEYUP } else { 0 };
            let ki = KEYBDINPUT {
                wVk: *vk,
                dwFlags: flags,
                ..Default::default()
            };
            if Self::emit(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 { ki },
            }) {
                self.held ^= mask
            }
        }
    }
    fn set_buttons(&mut self, next: u8) {
        for (bit, down, up) in [
            (1, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
            (2, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
            (4, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
            (8, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP),
            (16, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP),
        ] {
            if (self.buttons ^ next) & bit != 0 {
                let mi = MOUSEINPUT {
                    dwFlags: if next & bit != 0 { down } else { up },
                    mouseData: u32::from(bit >> 3),
                    ..Default::default()
                };
                if Self::emit(INPUT {
                    r#type: INPUT_MOUSE,
                    Anonymous: INPUT_0 { mi },
                }) {
                    self.buttons ^= bit
                }
            }
        }
    }
    fn position(&mut self, x: i32, y: i32) -> bool {
        if !(0..=65535).contains(&x) || !(0..=65535).contains(&y) {
            return false;
        }
        // SAFETY: convert only inside the approved foreground game client area.
        unsafe {
            let hwnd = GetForegroundWindow();
            let mut rect = windows_sys::Win32::Foundation::RECT::default();
            let mut pt = POINT::default();
            if !foreground(self.pid)
                || GetClientRect(hwnd, &mut rect) == 0
                || rect.right < 2
                || rect.bottom < 2
                || ClientToScreen(hwnd, &mut pt) == 0
            {
                return false;
            }
            let project =
                |p: i32, len: i32, q: i32| p + (i64::from(len - 1) * i64::from(q) / 65535) as i32;
            let px = project(pt.x, rect.right, x);
            let py = project(pt.y, rect.bottom, y);
            if WindowFromPoint(POINT { x: px, y: py }) != hwnd {
                return false;
            }
            if self.absolute == Some((px, py)) {
                return true;
            }
            if SetCursorPos(px, py) == 0 {
                return false;
            }
            self.absolute = Some((px, py));
            true
        }
    }
    pub fn receive(&mut self, p: &[u8]) {
        if self.desktop.is_some() {
            if p.get(4) == Some(&10)
                && let Some(bounds) = self.current_bounds()
            {
                self.desktop_input(p, bounds, false, false);
            }
            return;
        }
        if self.pid == 0 {
            return;
        }
        if p.get(4) == Some(&15) && self.pointer {
            self.touch.receive(self.pid, p);
            return;
        }
        if !matches!(p.get(4), Some(6 | 10)) {
            return;
        }
        if !self.pointer && p.get(4) == Some(&10) {
            return;
        }
        let Some(event) = self.rx.receive(p, foreground(self.pid), Instant::now()) else {
            return;
        };
        let update = event.motion;
        self.set(update.held);
        if !self.rx.pointer_active() {
            self.clear_pointer();
        }
        if event.pointer {
            if !event.focused || !foreground(self.pid) {
                self.clear_pointer();
                return;
            }
            if event.absolute {
                let valid = self.position(update.dx, update.dy);
                if valid
                    && p.len() == 24
                    && p[18] == 1
                    && let Some((x, y)) = self.absolute
                {
                    self.set_buttons(0);
                    self.pen.update(POINT { x, y }, &p[18..]);
                    return;
                }
                self.pen.release();
                self.set_buttons(if valid { event.buttons } else { 0 });
                return;
            }
            self.pen.release();
            self.absolute = None;
            self.set_buttons(event.buttons);
        }
        let delta = POINT {
            x: update.dx,
            y: update.dy,
        };
        if delta.x != 0 || delta.y != 0 {
            let mi = MOUSEINPUT {
                dx: delta.x,
                dy: delta.y,
                dwFlags: MOUSEEVENTF_MOVE,
                ..Default::default()
            };
            Self::emit(INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 { mi },
            });
        }
    }
    fn clear_pointer(&mut self) {
        self.pen.release();
        self.absolute = None;
        self.set_buttons(0);
    }
    pub fn expire(&mut self) {
        self.flat.expire(&flat_pointer::PC, Instant::now());
        if self.desktop.is_some()
            && (!self.scan_codes.is_empty() || self.buttons != 0 || self.rx.active())
            && self.current_bounds().is_none()
        {
            return;
        }
        let kb_timeout = if self.desktop.is_some() {
            std::time::Duration::from_millis(500)
        } else {
            std::time::Duration::from_millis(350)
        };
        if !self.scan_codes.is_empty() && self.keyboard_at.is_none_or(|t| t.elapsed() >= kb_timeout)
        {
            self.release_keyboard();
        }
        self.touch.expire(self.pid);
        if self.rx.active() {
            if self.desktop.is_some() {
                self.rx
                    .expire_with(Instant::now(), true, std::time::Duration::from_millis(250));
            } else {
                self.rx.expire(Instant::now(), foreground(self.pid));
            }
        }
        if !self.rx.pointer_active() {
            self.clear_pointer();
        }
        // Retry failed key-up events without synthesizing a new key-down.
        self.set(self.held & self.rx.held());
    }
}
impl Drop for Game {
    fn drop(&mut self) {
        self.release_keyboard();
        self.set_buttons(0);
        self.set(0);
        self.flat.end(&flat_pointer::PC);
    }
}
#[test]
fn disabled_has_no_effect() {
    let mut game = Game::default();
    game.receive(&[1, 2, 3, 4, 4, 127, 0, 0, 0, 0]);
    assert_eq!(game.held, 0);
    assert!(Controller::new(0, false).poll().is_none())
}

#[cfg(test)]
thread_local! {
    static FAIL_EVENT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static LOCKS_ON: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
    static KEY_LOG: std::cell::RefCell<Vec<(u8, bool)>> = const { std::cell::RefCell::new(Vec::new()) };
}
#[test]
fn watchdog_retries_release_without_injecting_into_os() {
    let mut game = Game::default();
    game.set(1);
    game.set_buttons(1);
    assert_eq!((game.held, game.buttons), (1, 1));
    FAIL_EVENT.with(|v| v.set(true));
    game.expire();
    assert_eq!((game.held, game.buttons), (0, 1));
    game.set(1);
    game.set_buttons(0);
    FAIL_EVENT.with(|v| v.set(true));
    game.expire();
    assert_eq!((game.held, game.buttons), (1, 0));
    game.expire();
    assert_eq!((game.held, game.buttons), (0, 0));
}

#[test]
fn desktop_only_accepts_focused_absolute_mouse() {
    let mut game = Game::default();
    game.desktop = Some(crate::display::DesktopTarget::Simulated(Some((
        -1920, 100, 1920, 1080,
    ))));
    let mut p = [0u8; 24];
    p[4] = 10;
    p[5] = 127;
    p[14] = 1;
    p[15] = 3;
    p[16] = 1;
    p[10..14].copy_from_slice(&65535i32.to_be_bytes());
    game.receive(&p);
    assert_eq!(game.absolute, Some((-1920, 1179)));
    assert_eq!((game.held, game.buttons), (0, 3));
    p[3] = 1;
    p[14] = 0;
    game.receive(&p);
    assert_eq!((game.absolute, game.buttons), (None, 0));
    p[3] = 2;
    p[14] = 1;
    p[16] = 0;
    game.receive(&p);
    assert_eq!((game.absolute, game.buttons), (None, 0));
}

#[test]
fn full_input_is_separate_and_releases_on_blur_or_timeout() {
    let mut game = Game::default();
    let mut key = [0; 24];
    key[4] = 16;
    key[5] = 1;
    key[6] = 0xdb;
    game.ordered(&key);
    assert!(game.scan_codes.is_empty());
    game.desktop = Some(crate::display::DesktopTarget::Simulated(Some((
        0, 0, 1920, 1080,
    ))));
    game.receive(&key);
    assert!(game.scan_codes.is_empty());
    game.ordered(&key);
    assert!(game.scan_codes.contains(&0xdb));
    let mut mouse = [0; 24];
    mouse[4] = 10;
    mouse[14] = 1;
    mouse[18] = 28;
    game.ordered(&mouse);
    assert_eq!(game.buttons, 28);
    key[5] = 2;
    game.ordered(&key);
    assert_eq!(game.buttons, 0);
    assert!(game.scan_codes.is_empty());
    key[5] = 1;
    game.ordered(&key);
    game.keyboard_at = Some(Instant::now() - std::time::Duration::from_secs(1));
    game.expire();
    assert!(game.scan_codes.is_empty());
}

#[test]
fn a_click_lost_on_the_way_is_played_from_the_ordered_copy() {
    let mut game = Game::default();
    game.desktop = Some(crate::display::DesktopTarget::Simulated(Some((
        0, 0, 1920, 1080,
    ))));
    let mut stamp = engine::control::EdgeStamp::default();
    let mut sent = |seq: u8, buttons: u8, x: i32| {
        let mut p = [0; 24];
        p[3] = seq;
        p[4] = 10;
        p[6..10].copy_from_slice(&x.to_be_bytes());
        p[14..17].copy_from_slice(&[1, buttons, 1]);
        stamp.stamp(&mut p);
        p
    };
    let (down, up) = (sent(1, 1, 0), sent(2, 0, 65535));
    game.datagram(&up);
    assert_eq!((game.absolute, game.buttons), (Some((1919, 0)), 0));
    game.ordered(&down);
    assert_eq!((game.absolute, game.buttons), (Some((0, 0)), 1));
    game.ordered(&up);
    assert_eq!((game.absolute, game.buttons), (Some((1919, 0)), 0));
    game.ordered(&down);
    assert_eq!(game.buttons, 0);
}

#[test]
fn changing_the_mouse_mode_keeps_the_button_down() {
    let mut game = Game::default();
    game.desktop = Some(crate::display::DesktopTarget::Simulated(Some((
        0, 0, 1920, 1080,
    ))));
    let mut mouse = [0; 24];
    mouse[4] = 10;
    mouse[14..17].copy_from_slice(&[1, 2, 1]);
    game.ordered(&mouse);
    assert_eq!((game.absolute, game.buttons), (Some((0, 0)), 2));
    for relative in [true, false] {
        // Any event here would take the failure that is waiting.
        FAIL_EVENT.with(|v| v.set(true));
        mouse[3] += 1;
        mouse[16] = u8::from(!relative);
        game.ordered(&mouse);
        assert_eq!((game.absolute.is_none(), game.buttons), (relative, 2));
        assert_eq!(game.flat.active(), relative);
        assert!(FAIL_EVENT.with(|v| v.replace(false)));
    }
}

#[test]
fn locks_follow_the_packet_without_changing_the_held_keys() {
    let mut game = Game::default();
    game.desktop = Some(crate::display::DesktopTarget::Simulated(Some((
        0, 0, 1920, 1080,
    ))));
    let send = |game: &mut Game, action: u8, a: u8, b: u8| {
        let mut p = [0; 24];
        p[4..8].copy_from_slice(&[16, action, a, b]);
        KEY_LOG.with(|log| log.borrow_mut().clear());
        game.ordered(&p);
        KEY_LOG.with(|log| log.take())
    };
    LOCKS_ON.with(|v| v.set(2));
    assert_eq!(send(&mut game, 4, 3, 3), [(0x3a, true), (0x3a, false)]);
    assert_eq!(send(&mut game, 4, 2, 0), [(0xc5, true), (0xc5, false)]);
    assert_eq!(send(&mut game, 4, 0, 7), []);
    assert!(game.scan_codes.is_empty() && game.keyboard_at.is_none());
    send(&mut game, 1, 0x3a, 0);
    assert_eq!(send(&mut game, 4, 5, 5), [(0x46, true), (0x46, false)]);
    assert!(game.scan_codes.contains(&0x3a));
}

#[test]
fn desktop_resize_reprojects_and_target_loss_releases_input() {
    use crate::display::DesktopTarget::Simulated;
    let mut game = Game::default();
    game.desktop = Some(Simulated(Some((0, 0, 1920, 1080))));
    let mut mouse = [0; 24];
    mouse[4] = 10;
    mouse[6..10].copy_from_slice(&65535i32.to_be_bytes());
    mouse[10..14].copy_from_slice(&65535i32.to_be_bytes());
    mouse[14..17].copy_from_slice(&[1, 1, 1]);
    game.ordered(&mouse);
    assert_eq!(game.absolute, Some((1919, 1079)));
    game.desktop = Some(Simulated(Some((-1280, 40, 1280, 720))));
    mouse[3] = 1;
    game.ordered(&mouse);
    assert_eq!(game.absolute, Some((-1, 759)));
    let mut key = [0; 24];
    key[4..7].copy_from_slice(&[16, 1, 17]);
    game.ordered(&key);
    assert!(game.scan_codes.contains(&17));
    assert_eq!(game.buttons, 1);
    game.desktop = Some(Simulated(None));
    FAIL_EVENT.with(|f| f.set(true));
    game.expire();
    assert_eq!((game.absolute, game.buttons), (None, 0));
    assert!(game.scan_codes.contains(&17));
    game.expire();
    assert!(game.scan_codes.is_empty());
    game.ordered(&key);
    game.ordered(&mouse);
    assert!(game.scan_codes.is_empty() && game.absolute.is_none() && game.buttons == 0);
    game.desktop = Some(Simulated(Some((0, 0, 1280, 720))));
    game.ordered(&mouse);
    assert_eq!(game.buttons, 0);
    mouse[3] = 2;
    game.ordered(&mouse);
    assert_eq!(game.absolute, Some((1279, 719)));
}

#[test]
fn abnt2_scancodes_and_release_order() {
    let mut game = Game::default();
    game.desktop = Some(crate::display::DesktopTarget::Simulated(Some((
        0, 0, 1920, 1080,
    ))));
    // Accept ABNT2 '/' (0x73) and Numpad '.' (0x7e), reject 0x00 and 0x7f.
    for code in [0x00u8, 0x7f, 0x73, 0x7e] {
        let mut p = [0u8; 24];
        p[4..7].copy_from_slice(&[16, 1, code]);
        game.ordered(&p);
    }
    assert!(!game.scan_codes.contains(&0x00));
    assert!(!game.scan_codes.contains(&0x7f));
    assert!(game.scan_codes.contains(&0x73));
    assert!(game.scan_codes.contains(&0x7e));
    game.release_keyboard();
    assert!(game.scan_codes.is_empty());

    // Hold modifiers + regular keys, then release: non-modifiers MUST release before modifiers.
    KEY_LOG.with(|log| log.borrow_mut().clear());
    for code in [0xdbu8, 0x38, 0x1d, 0x20, 0x0f] {
        let mut p = [0u8; 24];
        p[4..7].copy_from_slice(&[16, 1, code]);
        game.ordered(&p);
    }
    KEY_LOG.with(|log| log.borrow_mut().clear());
    game.release_keyboard();
    assert!(game.scan_codes.is_empty());
    KEY_LOG.with(|log| {
        let events = log.borrow();
        assert_eq!(events.len(), 5);
        assert!(events.iter().all(|&(_, down)| !down));
        let last_non_mod = events
            .iter()
            .rposition(|&(code, _)| !Game::is_modifier_scan(code))
            .unwrap();
        let first_mod = events
            .iter()
            .position(|&(code, _)| Game::is_modifier_scan(code))
            .unwrap();
        assert!(last_non_mod < first_mod);
    });
}
