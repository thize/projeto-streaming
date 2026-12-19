//! Perfil restrito a um jogo local em primeiro plano. Sem teclas arbitrárias.
use std::time::Instant;
use windows_sys::Win32::{
    Foundation::POINT,
    Graphics::Gdi::ClientToScreen,
    UI::{
        Input::{KeyboardAndMouse::*, XboxController::*},
        WindowsAndMessaging::*,
    },
};
const KEYS: [u16; 7] = [VK_W, VK_A, VK_S, VK_D, VK_SPACE, VK_E, VK_F];
pub fn foreground(pid: u32) -> bool {
    let mut current = 0;
    // SAFETY: current é gravável durante a chamada. PID zero nunca concede controle.
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), &mut current);
    }
    pid != 0 && current == pid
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
}
impl Game {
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
        }
    }
    #[cfg(test)]
    fn emit(_e: INPUT) -> bool {
        !FAIL_EVENT.with(|v| v.replace(false))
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
        ] {
            if (self.buttons ^ next) & bit != 0 {
                let mi = MOUSEINPUT {
                    dwFlags: if next & bit != 0 { down } else { up },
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
        self.touch.expire(self.pid);
        if self.rx.active() {
            self.rx.expire(Instant::now(), foreground(self.pid));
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
        self.set_buttons(0);
        self.set(0)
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
thread_local! {static FAIL_EVENT:std::cell::Cell<bool>=const {std::cell::Cell::new(false)};}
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
