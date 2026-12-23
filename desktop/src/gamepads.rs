//! Optional ViGEmBus adapter. Never installs or upgrades a driver.
use anyhow::{Context, Result, ensure};
use quinn::Connection;
use std::{
    pin::Pin,
    sync::mpsc,
    thread::JoinHandle,
    time::{Duration, Instant},
};
use stream_access::pad::{self, Silence};
use vigem_client::{Client, TargetId, XButtons, XGamepad, XRequestNotification, Xbox360Wired};
use windows_sys::Win32::UI::Input::XboxController::*;

/// A plugged virtual controller. Dropping it releases everything and unplugs it.
struct Virtual {
    notification: Option<Pin<Box<XRequestNotification>>>,
    target: Xbox360Wired<Client>,
}
impl Virtual {
    fn connect() -> Result<Self> {
        let mut target = Xbox360Wired::new(
            Client::connect().context("ViGEm connect")?,
            TargetId::XBOX360_WIRED,
        );
        target.plugin().context("ViGEm plug")?;
        target.wait_ready().context("ViGEm ready")?;
        // Some drivers report readiness before the first XUSB report can be submitted.
        for attempt in 0..25 {
            match target.update(&XGamepad::default()) {
                Ok(()) => break,
                Err(vigem_client::Error::WinError(259) | vigem_client::Error::TargetNotReady)
                    if attempt < 24 =>
                {
                    std::thread::sleep(Duration::from_millis(20))
                }
                Err(e) => return Err(e).context("ViGEm initial state"),
            }
        }
        let notification = target.request_notification().ok().map(|v| {
            let mut request = Box::pin(v);
            request.as_mut().request();
            request
        });
        Ok(Self {
            notification,
            target,
        })
    }
}
impl Drop for Virtual {
    fn drop(&mut self) {
        let _ = self.target.update(&XGamepad::default());
        let _ = self.target.unplug();
    }
}

type Report = (pad::State, Instant);
enum Event {
    Rumble(usize, u8, u8),
    Failed(usize, anyhow::Error),
}

/// Plugging a controller takes up to half a second and every report is a driver call, so each
/// one lives in its own thread and never holds up the keyboard and mouse loop.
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
            // Unplug the controller that left before its slot is used again.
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
fn serve(i: usize, queue: &mpsc::Receiver<Report>, events: &mpsc::Sender<Event>) -> Result<()> {
    let mut pad = Virtual::connect()?;
    let mut watch = pad::Watch::new(Instant::now());
    // Only the latest state still matters after the time spent connecting.
    let mut waiting = queue.try_iter().last();
    loop {
        let next = match waiting.take() {
            Some(report) => Ok(report),
            None => queue.recv_timeout(Duration::from_millis(15)),
        };
        match next {
            Ok((state, at)) => {
                if watch.report(&state, at, Instant::now()) {
                    pad.target
                        .update(&gamepad(&state))
                        .context("ViGEm report")?;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
        }
        match watch.check(Instant::now()) {
            Silence::Fine => {}
            Silence::Release => pad
                .target
                .update(&XGamepad::default())
                .context("ViGEm release")?,
            Silence::Remove => return Ok(()),
        }
        if let Some(request) = &mut pad.notification
            && let Some(event) = request.as_mut().poll(false).context("ViGEm feedback")?
        {
            let _ = events.send(Event::Rumble(i, event.large_motor, event.small_motor));
            request.as_mut().request();
        }
    }
}

pub struct Pads {
    slots: [Option<Slot>; 4],
    leaving: [Option<JoinHandle<()>>; 4],
    events: (mpsc::Sender<Event>, mpsc::Receiver<Event>),
    seq: [u32; 4],
    active: [bool; 4],
    sender: pad::Sender,
    allowed: bool,
    desktop: bool,
    unavailable: bool,
    client: bool,
    pid: u32,
    last_rumble: [Option<Instant>; 4],
    vibration: [pad::Rumble; 4],
    last_sample: Instant,
}
fn newer(id: u32, old: u32) -> bool {
    (id.wrapping_sub(old) as i32) > 0
}
fn encode(g: &XINPUT_GAMEPAD) -> pad::State {
    let mut state = pad::NEUTRAL;
    state[1..3].copy_from_slice(&g.wButtons.to_be_bytes());
    state[3] = g.bLeftTrigger;
    state[4] = g.bRightTrigger;
    for (i, v) in [g.sThumbLX, g.sThumbLY, g.sThumbRX, g.sThumbRY]
        .into_iter()
        .enumerate()
    {
        state[5 + 2 * i..7 + 2 * i].copy_from_slice(&v.to_be_bytes())
    }
    state
}
fn parse(p: &[u8]) -> Option<pad::State> {
    if p.len() != 19 || p[4] != 7 || p[5] >= 4 || p[6] > 1 {
        return None;
    }
    p[6..].try_into().ok()
}
fn gamepad(state: &pad::State) -> XGamepad {
    let s = |i: usize| i16::from_be_bytes([state[i], state[i + 1]]);
    XGamepad {
        buttons: XButtons(u16::from_be_bytes([state[1], state[2]])),
        left_trigger: state[3],
        right_trigger: state[4],
        thumb_lx: s(5),
        thumb_ly: s(7),
        thumb_rx: s(9),
        thumb_ry: s(11),
    }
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
            leaving: Default::default(),
            events: mpsc::channel(),
            seq: [0; 4],
            active: [false; 4],
            sender: Default::default(),
            desktop: false,
            unavailable: false,
            allowed: allow && pid != 0 && std::env::var("STREAM_VIRTUAL_PAD").as_deref() == Ok("1"),
            client,
            pid,
            last_rumble: [None; 4],
            vibration: Default::default(),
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
        } else if let Some(state) = parse(p) {
            let i = p[5] as usize;
            let seq = u32::from_be_bytes(p[..4].try_into()?);
            if !newer(seq, self.seq[i]) {
                return Ok(());
            }
            self.seq[i] = seq;
            if state[0] == 0 {
                if let Some(slot) = self.slots[i].take() {
                    self.leaving[i] = Some(slot.worker);
                }
                self.vibration[i].clear();
                return Ok(());
            }
            if self.unavailable {
                return Ok(());
            }
            if self.desktop || crate::controls::foreground(self.pid) {
                self.apply(i, state);
            } else if self.slots[i].is_some() {
                // The game lost the focus on the host: release, but keep the controller plugged.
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
    fn vibrate(&mut self, c: &Connection, i: usize, focus: bool) -> Result<()> {
        if let Some([large, small]) = self.vibration[i].poll(focus, Instant::now()) {
            c.send_datagram(vec![0, 0, 0, 0, 8, i as u8, large, small].into())?;
        }
        Ok(())
    }
    pub fn tick(&mut self, c: &Connection, ticket: Option<[u8; 16]>) -> Result<()> {
        if !self.allowed {
            return Ok(());
        }
        let focus = (self.desktop && !self.client) || crate::controls::foreground(self.pid);
        if self.client {
            let now = Instant::now();
            if now.duration_since(self.last_sample) < Duration::from_millis(4) {
                return Ok(());
            }
            self.last_sample = now;
            for i in 0..4 {
                let state = read(i);
                self.active[i] = state.is_some();
                if self.last_rumble[i].is_some_and(|t| {
                    !focus || state.is_none() || t.elapsed() > Duration::from_millis(500)
                }) {
                    rumble(i, 0, 0);
                    self.last_rumble[i] = None
                }
                // Without focus the controller stays attached with nothing pressed, so switching
                // windows does not unplug it from the game.
                self.sender.set(
                    i,
                    match state {
                        Some(state) if focus => encode(&state.Gamepad),
                        Some(_) => pad::NEUTRAL,
                        None => [0; 13],
                    },
                );
            }
            for packet in self.sender.poll(now) {
                crate::room::input(c, ticket, &packet)?;
            }
        } else {
            while let Ok(event) = self.events.1.try_recv() {
                match event {
                    Event::Rumble(i, large, small) if self.slots[i].is_some() => {
                        self.vibration[i].set([large, small], Instant::now());
                        // At once, so a pulse shorter than the tick is not lost.
                        self.vibrate(c, i, focus)?;
                    }
                    Event::Rumble(..) => {}
                    Event::Failed(i, e) => {
                        self.slots[i] = None;
                        self.vibration[i].clear();
                        if !self.desktop {
                            return Err(e);
                        }
                        self.unavailable = true;
                        println!("pad-unavailable");
                        eprintln!("Controle Xbox indisponível: {e:#}");
                    }
                }
            }
            for i in 0..4 {
                self.vibrate(c, i, focus)?;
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
        // Closing every queue first lets the workers unplug at the same time.
        let mut workers: Vec<_> = self.leaving.iter_mut().filter_map(Option::take).collect();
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
pub fn check(count: usize) -> Result<()> {
    ensure!((1..=4).contains(&count), "1..4");
    ensure!(
        (0..4).all(|i| read(i).is_none()),
        "ensaio isolado requer todos os slots XInput livres"
    );
    let mut pads = Vec::new();
    for i in 0..count {
        let mut s = Virtual::connect()?;
        // XInput takes a while to list the new controller.
        std::thread::sleep(Duration::from_millis(300));
        let g = XGamepad {
            buttons: XButtons(0x1000),
            left_trigger: 123,
            thumb_lx: 12000 + i as i16,
            ..Default::default()
        };
        s.target.update(&g).context("ViGEm report")?;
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
        let mut sender = pad::Sender::default();
        sender.set(i, encode(&g));
        let p = sender.poll(Instant::now()).next().unwrap();
        assert_eq!(p[5] as usize, i);
        let s = gamepad(&parse(&p).unwrap());
        assert_eq!(
            (s.thumb_lx, s.thumb_ry, s.left_trigger, s.buttons.raw),
            (-32768, 32767, 45, 123)
        );
        assert!(parse(&p[..18]).is_none())
    }
}
