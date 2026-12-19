//! Two contacts with independent lifetimes. All coordinates are scoped to the
//! foreground game client area. A missing final release expires independently.
use std::time::{Duration, Instant};
use windows_sys::Win32::{
    Foundation::{POINT, RECT},
    Graphics::Gdi::ClientToScreen,
    UI::{Controls::*, Input::Pointer::*, WindowsAndMessaging::*},
};
#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Finger {
    x: u16,
    y: u16,
    pressure: u16,
}
type State = [Option<Finger>; 2];
fn decode(data: &[u8]) -> Option<(u32, State)> {
    if data.len() != 24 || data[4] != 15 || data[5] & !3 != 0 || data[14] > 1 {
        return None;
    }
    let word = |i: usize| u16::from_be_bytes([data[i], data[i + 1]]);
    let mut state = [None; 2];
    for (i, point) in state.iter_mut().enumerate() {
        if data[14] == 1 && data[5] & (1 << i) != 0 {
            let pressure = word(18 + 2 * i);
            if pressure > 1024 {
                return None;
            }
            *point = Some(Finger {
                x: word(6 + 4 * i),
                y: word(8 + 4 * i),
                pressure,
            });
        }
    }
    Some((u32::from_be_bytes(data[..4].try_into().ok()?), state))
}
#[derive(Default)]
pub struct Touch {
    handle: HSYNTHETICPOINTERDEVICE,
    last: Option<(u32, Instant)>,
    points: [Option<POINT>; 2],
}
fn flags(old: bool, new: bool) -> u32 {
    match (old, new) {
        (false, false) => 0,
        (true, false) => POINTER_FLAG_UP,
        (false, true) => POINTER_FLAG_DOWN | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT,
        (true, true) => POINTER_FLAG_UPDATE | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT,
    }
}
impl Touch {
    fn apply(&mut self, next: [Option<POINT>; 2], state: State) {
        let mut batch = [POINTER_TYPE_INFO::default(); 2];
        let mut n = 0;
        for i in 0..2 {
            let Some(point) = next[i].or(self.points[i]) else {
                continue;
            };
            let mut contact = POINTER_TOUCH_INFO {
                pointerInfo: POINTER_INFO {
                    pointerType: PT_TOUCH,
                    pointerId: i as u32 + 1,
                    ptPixelLocation: point,
                    pointerFlags: flags(self.points[i].is_some(), next[i].is_some()),
                    ..Default::default()
                },
                ..Default::default()
            };
            if let Some(f) = state[i] {
                contact.touchMask = TOUCH_MASK_PRESSURE;
                contact.pressure = f.pressure.into();
            }
            batch[n] = POINTER_TYPE_INFO {
                r#type: PT_TOUCH,
                Anonymous: POINTER_TYPE_INFO_0 { touchInfo: contact },
            };
            n += 1;
        }
        if n == 0 {
            return;
        }
        // SAFETY: the device is local to the session, and each frame includes
        // every active pointer and each ending pointer exactly once.
        unsafe {
            if self.handle.is_null() {
                self.handle = CreateSyntheticPointerDevice(PT_TOUCH, 2, POINTER_FEEDBACK_NONE);
            }
            if !self.handle.is_null()
                && InjectSyntheticPointerInput(self.handle, batch.as_ptr(), n as u32) != 0
            {
                self.points = next;
            }
        }
    }
    pub fn receive(&mut self, pid: u32, data: &[u8]) {
        let Some((seq, state)) = decode(data) else {
            return;
        };
        if self
            .last
            .is_some_and(|(prior, _)| seq.wrapping_sub(prior) as i32 <= 0)
        {
            return;
        }
        self.last = Some((seq, Instant::now()));
        if !super::controls::foreground(pid) || state == [None; 2] {
            return self.release();
        }
        let mut next = [None; 2];
        // SAFETY: query a client rectangle and reject any contact over another window.
        unsafe {
            let hwnd = GetForegroundWindow();
            let mut rect = RECT::default();
            let mut origin = POINT::default();
            if GetClientRect(hwnd, &mut rect) == 0
                || ClientToScreen(hwnd, &mut origin) == 0
                || rect.right < 2
                || rect.bottom < 2
            {
                return self.release();
            }
            for (i, f) in state.iter().enumerate() {
                if let Some(f) = f {
                    let point = POINT {
                        x: origin.x + (i64::from(f.x) * i64::from(rect.right - 1) / 65535) as i32,
                        y: origin.y + (i64::from(f.y) * i64::from(rect.bottom - 1) / 65535) as i32,
                    };
                    if WindowFromPoint(point) != hwnd {
                        return self.release();
                    }
                    next[i] = Some(point);
                }
            }
            if GetForegroundWindow() != hwnd || !super::controls::foreground(pid) {
                return self.release();
            }
        }
        self.apply(next, state)
    }
    fn release(&mut self) {
        self.apply([None; 2], [None; 2]);
    }
    pub fn expire(&mut self, pid: u32) {
        if self.points.iter().any(Option::is_some)
            && (self
                .last
                .is_none_or(|(_, when)| when.elapsed() > Duration::from_millis(120))
                || !super::controls::foreground(pid))
        {
            self.release();
        }
    }
}
impl Drop for Touch {
    fn drop(&mut self) {
        self.release();
        if !self.handle.is_null() {
            // SAFETY: single owner of a successful CreateSyntheticPointerDevice.
            unsafe { DestroySyntheticPointerDevice(self.handle) };
        }
    }
}
#[test]
fn two_fingers_are_independent() {
    let mut data = [0; 24];
    data[4] = 15;
    data[5] = 3;
    data[14] = 1;
    data[6..8].copy_from_slice(&50000u16.to_be_bytes());
    data[13] = 9;
    data[20] = 4;
    let (_, state) = decode(&data).unwrap();
    assert_eq!(state[0].unwrap().x, 50000);
    assert_eq!(state[1].unwrap().y, 9);
    assert_eq!(state[1].unwrap().pressure, 1024);
    data[21] = 1;
    assert!(decode(&data).is_none());
    data[5] = 1;
    assert!(decode(&data).unwrap().1[1].is_none());
    data[14] = 0;
    assert_eq!(decode(&data).unwrap().1, [None; 2]);
    assert_eq!(flags(true, false), POINTER_FLAG_UP);
    assert_ne!(flags(false, true) & POINTER_FLAG_DOWN, 0);
    assert_ne!(flags(true, true) & POINTER_FLAG_UPDATE, 0);
}
