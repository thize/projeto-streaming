//! Optional ViGEmBus adapter. Never installs or upgrades a driver.
use anyhow::{Context, Result, ensure};
use quinn::Connection;
use std::{
    pin::Pin,
    time::{Duration, Instant},
};
use vigem_client::{Client, TargetId, XButtons, XGamepad, XRequestNotification, Xbox360Wired};
use windows_sys::Win32::UI::Input::XboxController::*;
type Pad = Xbox360Wired<Client>;
struct Slot {
    notification: Option<Pin<Box<XRequestNotification>>>,
    pad: Pad,
    last: Instant,
    neutral: bool,
    ready: Instant,
}
impl Slot {
    fn connect() -> Result<Self> {
        let mut pad = Pad::new(
            Client::connect().context("ViGEm connect")?,
            TargetId::XBOX360_WIRED,
        );
        pad.plugin().context("ViGEm plug")?;
        pad.wait_ready().context("ViGEm ready")?;
        // Some drivers report readiness before the first XUSB report can be submitted.
        for attempt in 0..25 {
            match pad.update(&XGamepad::default()) {
                Ok(()) => break,
                Err(vigem_client::Error::WinError(259) | vigem_client::Error::TargetNotReady)
                    if attempt < 24 =>
                {
                    std::thread::sleep(Duration::from_millis(20))
                }
                Err(e) => return Err(e).context("ViGEm initial state"),
            }
        }
        let notification = pad.request_notification().ok().map(|v| {
            let mut request = Box::pin(v);
            request.as_mut().request();
            request
        });
        Ok(Self {
            notification,
            pad,
            last: Instant::now(),
            neutral: true,
            ready: Instant::now() + Duration::from_millis(300),
        })
    }
}
impl Drop for Slot {
    fn drop(&mut self) {
        let _ = self.pad.update(&XGamepad::default());
        let _ = self.pad.unplug();
    }
}
pub struct Pads {
    slots: [Option<Slot>; 4],
    seq: [u32; 4],
    active: [bool; 4],
    allowed: bool,
    desktop: bool,
    unavailable: bool,
    client: bool,
    pid: u32,
    last_rumble: [Option<Instant>; 4],
    last_sample: Instant,
}
fn newer(id: u32, old: u32) -> bool {
    (id.wrapping_sub(old) as i32) > 0
}
fn wire(seq: u32, slot: usize, g: XINPUT_GAMEPAD, attached: bool) -> [u8; 19] {
    let mut p = [0; 19];
    p[..4].copy_from_slice(&seq.to_be_bytes());
    p[4] = 7;
    p[5] = slot as u8;
    p[6] = u8::from(attached);
    p[7..9].copy_from_slice(&g.wButtons.to_be_bytes());
    p[9] = g.bLeftTrigger;
    p[10] = g.bRightTrigger;
    for (i, v) in [g.sThumbLX, g.sThumbLY, g.sThumbRX, g.sThumbRY]
        .into_iter()
        .enumerate()
    {
        p[11 + 2 * i..13 + 2 * i].copy_from_slice(&v.to_be_bytes())
    }
    p
}
fn parse(p: &[u8]) -> Option<XGamepad> {
    if p.len() != 19 || p[4] != 7 || p[5] >= 4 || p[6] > 1 {
        return None;
    }
    let s = |i: usize| i16::from_be_bytes([p[i], p[i + 1]]);
    Some(XGamepad {
        buttons: XButtons(u16::from_be_bytes([p[7], p[8]])),
        left_trigger: p[9],
        right_trigger: p[10],
        thumb_lx: s(11),
        thumb_ly: s(13),
        thumb_rx: s(15),
        thumb_ry: s(17),
    })
}
fn read(i: usize) -> Option<XINPUT_STATE> {
    let mut state = XINPUT_STATE::default();
    // SAFETY: XInput owns no reference after returning.
    (unsafe { XInputGetState(i as u32, &mut state) } == 0).then_some(state)
}
fn rumble(i: usize, l: u8, r: u8) {
    let v = XINPUT_VIBRATION {
        wLeftMotorSpeed: l as u16 * 257,
        wRightMotorSpeed: r as u16 * 257,
    };
    // SAFETY: i is a validated controller slot, v stays alive through the call.
    unsafe {
        XInputSetState(i as u32, &v);
    }
}
impl Pads {
    pub fn new(client: bool, pid: u32, allow: bool) -> Self {
        Self {
            slots: Default::default(),
            seq: [0; 4],
            active: [false; 4],
            desktop: false,
            unavailable: false,
            allowed: allow && pid != 0 && std::env::var("STREAM_VIRTUAL_PAD").as_deref() == Ok("1"),
            client,
            pid,
            last_rumble: [None; 4],
            last_sample: Instant::now(),
        }
    }
    pub fn enable_desktop(&mut self) {
        self.desktop = true;
        self.allowed = (!self.client || self.pid != 0)
            && std::env::var("STREAM_VIRTUAL_PAD").as_deref() != Ok("0");
    }
    pub fn receive(&mut self, p: &[u8]) -> Result<()> {
        if !self.allowed {
            return Ok(());
        }
        if self.client {
            if p.len() == 8 && p[4] == 8 && p[5] < 4 && crate::controls::foreground(self.pid) {
                let i = p[5] as usize;
                if self.active[i] {
                    rumble(i, p[6], p[7]);
                    self.last_rumble[i] = Some(Instant::now());
                }
            }
        } else if let Some(g) = parse(p) {
            let i = p[5] as usize;
            let seq = u32::from_be_bytes(p[..4].try_into()?);
            if !newer(seq, self.seq[i]) {
                return Ok(());
            }
            self.seq[i] = seq;
            if p[6] == 0 {
                self.slots[i] = None;
                return Ok(());
            }
            if self.unavailable || (!self.desktop && !crate::controls::foreground(self.pid)) {
                return Ok(());
            }
            if self.slots[i].is_none() {
                match Slot::connect() {
                    Ok(slot) => self.slots[i] = Some(slot),
                    Err(e) if self.desktop => {
                        self.unavailable = true;
                        println!("pad-unavailable");
                        eprintln!("Controle Xbox indisponível: {e:#}");
                        return Ok(());
                    }
                    Err(e) => return Err(e),
                }
            }
            if let Some(s) = &mut self.slots[i] {
                if Instant::now() < s.ready {
                    return Ok(());
                }
                if let Err(e) = s.pad.update(&g) {
                    if self.desktop {
                        self.slots[i] = None;
                        self.unavailable = true;
                        println!("pad-unavailable");
                        return Ok(());
                    }
                    return Err(e).context("ViGEm report");
                }
                s.last = Instant::now();
                s.neutral = false;
            }
        }
        Ok(())
    }
    pub fn tick(&mut self, c: &Connection, ticket: Option<[u8; 16]>) -> Result<()> {
        if !self.allowed {
            return Ok(());
        }
        let focus = (self.desktop && !self.client) || crate::controls::foreground(self.pid);
        if self.client {
            if self.last_sample.elapsed() < Duration::from_millis(4) {
                return Ok(());
            }
            self.last_sample = Instant::now();
            for i in 0..4 {
                let state = if focus { read(i) } else { None };
                if self.last_rumble[i]
                    .is_some_and(|t| state.is_none() || t.elapsed() > Duration::from_millis(500))
                {
                    rumble(i, 0, 0);
                    self.last_rumble[i] = None
                }
                if state.is_none() && !self.active[i] {
                    continue;
                }
                self.active[i] = state.is_some();
                self.seq[i] = self.seq[i].wrapping_add(1);
                crate::room::input(
                    c,
                    ticket,
                    &wire(
                        self.seq[i],
                        i,
                        state.unwrap_or_default().Gamepad,
                        self.active[i],
                    ),
                )?;
            }
        } else {
            for (i, item) in self.slots.iter_mut().enumerate() {
                if let Some(s) = item {
                    if s.last.elapsed() > Duration::from_secs(2) {
                        *item = None;
                        continue;
                    }
                    if (!focus || s.last.elapsed() > Duration::from_millis(120)) && !s.neutral {
                        s.pad.update(&XGamepad::default())?;
                        s.neutral = true;
                    }
                    if let Some(req) = &mut s.notification
                        && let Some(event) = req.as_mut().poll(false).context("ViGEm feedback")?
                    {
                        if focus {
                            c.send_datagram(
                                vec![0, 0, 0, 0, 8, i as u8, event.large_motor, event.small_motor]
                                    .into(),
                            )?;
                        }
                        req.as_mut().request();
                    }
                }
            }
        }
        Ok(())
    }
}
impl Drop for Pads {
    fn drop(&mut self) {
        for i in 0..4 {
            if self.last_rumble[i].is_some() {
                rumble(i, 0, 0)
            }
        }
    }
}
pub fn check(count: usize) -> Result<()> {
    ensure!((1..=4).contains(&count), "1..4");
    ensure!(
        (0..4).all(|i| read(i).is_none()),
        "ensaio isolado requer todos os slots XInput livres"
    );
    let mut pads = Vec::new();
    for i in 0..count {
        let mut s = Slot::connect()?;
        std::thread::sleep(s.ready.saturating_duration_since(Instant::now()));
        let g = XGamepad {
            buttons: XButtons(0x1000),
            left_trigger: 123,
            thumb_lx: 12000 + i as i16,
            ..Default::default()
        };
        s.pad.update(&g).context("ViGEm report")?;
        std::thread::sleep(Duration::from_millis(180));
        let found = (0..4)
            .find(|j| {
                read(*j).is_some_and(|v| {
                    v.Gamepad.sThumbLX == g.thumb_lx
                        && v.Gamepad.wButtons == 0x1000
                        && v.Gamepad.bLeftTrigger == 123
                })
            })
            .context("estado XInput não confirmado")?;
        let mut feedback = false;
        if let Some(req) = s.notification.as_mut() {
            rumble(found, 121, 88);
            for _ in 0..25 {
                if let Some(n) = req.as_mut().poll(false).context("ViGEm feedback")? {
                    feedback = n.large_motor == 121 && n.small_motor == 88;
                    req.as_mut().request();
                    if feedback {
                        break;
                    }
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            rumble(found, 0, 0);
        }
        println!("pad={i} xinput={found} feedback={feedback}");
        pads.push(s)
    }
    drop(pads);
    std::thread::sleep(Duration::from_millis(400));
    ensure!((0..4).all(|i| read(i).is_none()), "slot ainda ativo");
    println!("released={count}");
    Ok(())
}
#[test]
fn roundtrip() {
    for i in 0..4 {
        let g = XINPUT_GAMEPAD {
            wButtons: 123,
            bLeftTrigger: 45,
            bRightTrigger: 67,
            sThumbLX: -32768,
            sThumbLY: 99,
            sThumbRX: -345,
            sThumbRY: 32767,
        };
        let p = wire(1, i, g, true);
        let s = parse(&p).unwrap();
        assert_eq!(
            (s.thumb_lx, s.thumb_ry, s.left_trigger, s.buttons.raw),
            (-32768, 32767, 45, 123)
        );
        assert!(parse(&p[..18]).is_none())
    }
}
