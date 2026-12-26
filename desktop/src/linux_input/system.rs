//! Picks how input reaches this system: uinput, the RemoteDesktop portal or XTest.
use super::{Focus, Injector, Notches, Surface, code, descends, uinput};
use crate::{linux_host, linux_portal};
use anyhow::{Context, Result, bail, ensure};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::mpsc;
use x11rb::{
    connection::Connection,
    protocol::{
        xproto::{AtomEnum, ConnectionExt as _, Window},
        xtest::ConnectionExt as _,
    },
    rust_connection::RustConnection,
};

/// Without a known geometry, positions pass through unchanged.
const WHOLE: Surface = Surface {
    x: 0,
    y: 0,
    width: 65536,
    height: 65536,
    desktop_width: 65536,
    desktop_height: 65536,
};

struct Screen {
    connection: RustConnection,
    root: Window,
}
impl Screen {
    fn open() -> Result<Self> {
        let display = std::env::var("DISPLAY").unwrap_or_default();
        ensure!(linux_host::local_display(&display), "sem tela X11 local");
        let (connection, screen) = x11rb::connect(Some(&display))?;
        let root = connection.setup().roots[screen].root;
        Ok(Self { connection, root })
    }

    /// The captured part of the desktop, which may change size during a session.
    fn surface(&self, region: Option<linux_host::Region>) -> Option<Surface> {
        let root = self.connection.get_geometry(self.root).ok()?.reply().ok()?;
        let (width, height) = (u32::from(root.width), u32::from(root.height));
        let (x, y, w, h) = region.unwrap_or((0, 0, width, height));
        Some(Surface {
            x,
            y,
            width: w,
            height: h,
            desktop_width: width,
            desktop_height: height,
        })
    }
}

type Surfaces = Box<dyn FnMut() -> Surface + Send>;

/// Reads the X geometry at most twice a second.
fn surfaces() -> Surfaces {
    // XWayland reports the size of the whole Wayland desktop, which the portal does not tell.
    let (region, known) = match linux_host::current_source("desktop") {
        Ok(linux_host::Source::X11 { region, .. }) => (region, true),
        Ok(linux_host::Source::Portal) => {
            let area = linux_portal::area();
            (area, area.is_some())
        }
        _ => (None, false),
    };
    let screen = known.then(Screen::open).and_then(Result::ok);
    let mut cached: Option<(Instant, Surface)> = None;
    Box::new(move || {
        if let Some((at, surface)) = cached
            && at.elapsed() < Duration::from_millis(500)
        {
            return surface;
        }
        let surface = screen
            .as_ref()
            .and_then(|s| s.surface(region))
            .filter(Surface::fits)
            .unwrap_or(WHOLE);
        cached = Some((Instant::now(), surface));
        surface
    })
}

const KEY_PRESS: u8 = 2;
const KEY_RELEASE: u8 = 3;
const BUTTON_PRESS: u8 = 4;
const BUTTON_RELEASE: u8 = 5;
const MOTION: u8 = 6;

/// The window of one program on the X server, XWayland included. A native Wayland window in front
/// leaves the server without an active one.
struct Front {
    screen: Screen,
    active: u32,
    owner: u32,
    pid: u32,
    seen: Option<(Instant, Option<Surface>)>,
}
impl Front {
    fn open(pid: u32) -> Result<Self> {
        let screen = Screen::open().context("o perfil Jogo precisa de uma tela X11")?;
        let atom = |name: &[u8]| -> Result<u32> {
            Ok(screen.connection.intern_atom(false, name)?.reply()?.atom)
        };
        let (active, owner) = (atom(b"_NET_ACTIVE_WINDOW")?, atom(b"_NET_WM_PID")?);
        Ok(Self {
            screen,
            active,
            owner,
            pid,
            seen: None,
        })
    }

    fn number(&self, window: Window, property: u32, kind: AtomEnum) -> Option<u32> {
        let reply = self
            .screen
            .connection
            .get_property(false, window, property, kind, 0, 1)
            .ok()?
            .reply()
            .ok()?;
        reply.value32()?.next()
    }

    fn look(&self) -> Option<Surface> {
        let connection = &self.screen.connection;
        let root = self.screen.root;
        let window = match self.number(root, self.active, AtomEnum::WINDOW) {
            Some(window) => window,
            // Without a window manager only the keyboard focus is known.
            None => connection.get_input_focus().ok()?.reply().ok()?.focus,
        };
        if window <= 1 || window == root {
            return None;
        }
        let owner = self.number(window, self.owner, AtomEnum::CARDINAL)?;
        if !descends(owner, self.pid, parent) {
            return None;
        }
        let size = connection.get_geometry(window).ok()?.reply().ok()?;
        let corner = connection
            .translate_coordinates(window, root, 0, 0)
            .ok()?
            .reply()
            .ok()?;
        self.screen.surface(Some((
            i32::from(corner.dst_x),
            i32::from(corner.dst_y),
            u32::from(size.width),
            u32::from(size.height),
        )))
    }

    fn surface(&mut self) -> Option<Surface> {
        if let Some((at, surface)) = self.seen
            && at.elapsed() < Duration::from_millis(10)
        {
            return surface;
        }
        let surface = self.look();
        self.seen = Some((Instant::now(), surface));
        surface
    }
}

fn parent(pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The name comes in parentheses and may hold spaces.
    stat.rsplit_once(')')?
        .1
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()
}

pub fn game_pid() -> u32 {
    std::env::var("STREAM_GAME_PID")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(0)
}

pub fn focus(pid: u32) -> Result<Focus> {
    let mut front = Front::open(pid)?;
    Ok(Box::new(move || front.surface().is_some()))
}

/// Input for one game. Positions are relative to its window.
pub fn game(pid: u32) -> Result<(Box<dyn Injector>, Focus)> {
    let front = Arc::new(Mutex::new(Front::open(pid)?));
    let area = {
        let front = front.clone();
        move || -> Surfaces {
            let front = front.clone();
            Box::new(move || {
                let mut front = front.lock().unwrap_or_else(|e| e.into_inner());
                front.surface().unwrap_or(WHOLE)
            })
        }
    };
    let sink = open_with(&area)?;
    let focus = Box::new(move || {
        let mut front = front.lock().unwrap_or_else(|e| e.into_inner());
        front.surface().is_some()
    });
    Ok((sink, focus))
}

struct XTest {
    screen: Screen,
    surface: Surfaces,
    notches: [Notches; 2],
}
impl XTest {
    fn open(surface: Surfaces) -> Result<Self> {
        let screen = Screen::open()?;
        screen
            .connection
            .xtest_get_version(2, 2)?
            .reply()
            .context("o servidor X não tem XTest")?;
        Ok(Self {
            screen,
            surface,
            notches: Default::default(),
        })
    }

    fn send(&self, kind: u8, detail: u8, x: i32, y: i32) -> bool {
        let coordinate = |v: i32| v.clamp(i16::MIN.into(), i16::MAX.into()) as i16;
        let root = if kind == MOTION && detail == 0 {
            self.screen.root
        } else {
            x11rb::NONE
        };
        self.screen
            .connection
            .xtest_fake_input(kind, detail, 0, root, coordinate(x), coordinate(y), 0)
            .is_ok()
            && self.screen.connection.flush().is_ok()
    }
}
impl Injector for XTest {
    fn key(&mut self, code: u16, down: bool) -> bool {
        // X key codes are the Linux ones plus eight.
        let Ok(code) = u8::try_from(code + 8) else {
            return false;
        };
        self.send(if down { KEY_PRESS } else { KEY_RELEASE }, code, 0, 0)
    }

    fn button(&mut self, button: u16, down: bool, _absolute: bool) -> bool {
        let number = match button {
            code::BTN_LEFT => 1,
            code::BTN_MIDDLE => 2,
            code::BTN_RIGHT => 3,
            code::BTN_SIDE => 8,
            code::BTN_EXTRA => 9,
            _ => return false,
        };
        self.send(
            if down { BUTTON_PRESS } else { BUTTON_RELEASE },
            number,
            0,
            0,
        )
    }

    fn move_to(&mut self, x: u16, y: u16) -> bool {
        let (x, y) = (self.surface)().pixel(x, y);
        self.send(MOTION, 0, x, y)
    }

    fn move_by(&mut self, dx: i32, dy: i32) -> bool {
        self.send(MOTION, 1, dx, dy)
    }

    fn wheel(&mut self, vertical: i32, horizontal: i32) {
        // Buttons 4 to 7: up, down, left, right.
        for (i, value, positive, negative) in [(0, vertical, 4, 5), (1, horizontal, 7, 6)] {
            let notches = self.notches[i].add(value);
            let button = if notches > 0 { positive } else { negative };
            for _ in 0..notches.unsigned_abs().min(20) {
                self.send(BUTTON_PRESS, button, 0, 0);
                self.send(BUTTON_RELEASE, button, 0, 0);
            }
        }
    }
}

struct Portal {
    events: mpsc::UnboundedSender<linux_portal::Event>,
    /// The portal counts from the corner of the captured screen, a game from its window.
    window: Option<Surfaces>,
    notches: [Notches; 2],
}
impl Portal {
    fn send(&self, event: linux_portal::Event) -> bool {
        self.events.send(event).is_ok()
    }
}
impl Injector for Portal {
    fn key(&mut self, code: u16, down: bool) -> bool {
        self.send(linux_portal::Event::Key(code, down))
    }
    fn button(&mut self, code: u16, down: bool, _absolute: bool) -> bool {
        self.send(linux_portal::Event::Button(code, down))
    }
    fn move_to(&mut self, x: u16, y: u16) -> bool {
        let at = match self.window.as_mut() {
            Some(window) => {
                let window = window();
                match linux_portal::area() {
                    Some(screen) => window.inside(screen, x, y),
                    // A shared window has no position: only the one of the game itself will do.
                    None => linux_portal::picture()
                        .is_some_and(|(size, _)| size == Some((window.width, window.height)))
                        .then_some((x, y)),
                }
            }
            None => Some((x, y)),
        };
        at.is_some_and(|(x, y)| self.send(linux_portal::Event::Absolute(x, y)))
    }
    fn move_by(&mut self, dx: i32, dy: i32) -> bool {
        self.send(linux_portal::Event::Relative(dx, dy))
    }
    fn wheel(&mut self, vertical: i32, horizontal: i32) {
        let (v, h) = (
            self.notches[0].add(vertical),
            self.notches[1].add(horizontal),
        );
        if v != 0 || h != 0 {
            self.send(linux_portal::Event::Wheel(v, h));
        }
    }
}

fn portal(window: Option<Surfaces>) -> Result<Box<dyn Injector>> {
    let events = linux_portal::input().context("o portal não liberou o controle")?;
    Ok(Box::new(Portal {
        events,
        window,
        notches: Default::default(),
    }))
}

/// The kernel devices cover the whole desktop. With a portal picture of unknown place the pointer
/// would land somewhere the other person cannot see.
fn placed() -> bool {
    if !matches!(
        linux_host::current_source("desktop"),
        Ok(linux_host::Source::Portal)
    ) || linux_portal::area().is_some()
    {
        return true;
    }
    match linux_portal::picture() {
        Some((_, true)) => false,
        Some((Some((width, height)), false)) => Screen::open()
            .ok()
            .and_then(|s| s.surface(None))
            .is_none_or(|all| (all.width, all.height) == (width, height)),
        _ => true,
    }
}

fn virtual_devices(surface: Surfaces) -> Result<Box<dyn Injector>> {
    ensure!(
        placed(),
        "o sistema não informou onde fica a imagem compartilhada"
    );
    Ok(Box::new(uinput::Desk::create(surface)?))
}

/// `STREAM_LINUX_INPUT` forces one of uinput, portal, xtest or none.
pub fn open() -> Result<Box<dyn Injector>> {
    connect(&surfaces, &|| None)
}

fn open_with(area: &dyn Fn() -> Surfaces) -> Result<Box<dyn Injector>> {
    connect(area, &|| Some(area()))
}

fn connect(
    area: &dyn Fn() -> Surfaces,
    window: &dyn Fn() -> Option<Surfaces>,
) -> Result<Box<dyn Injector>> {
    let forced = std::env::var("STREAM_LINUX_INPUT").unwrap_or_default();
    if linux_portal::refused() {
        bail!("o controle foi recusado no aviso do sistema");
    }
    let found: (&str, Box<dyn Injector>) = match forced.as_str() {
        "uinput" => ("uinput", virtual_devices(area())?),
        "portal" => ("portal", portal(window())?),
        "xtest" => ("xtest", Box::new(XTest::open(area())?)),
        "none" => bail!("controle desativado por STREAM_LINUX_INPUT"),
        // The compositor puts a portal pointer on the shared screen, whatever the other ones are.
        _ if linux_host::wayland() && linux_portal::input().is_some() => {
            ("portal", portal(window())?)
        }
        _ => {
            if let Ok(devices) = virtual_devices(area()) {
                ("uinput", devices)
            } else if let Ok(portal) = portal(window()) {
                ("portal", portal)
            } else if !linux_host::wayland() {
                (
                    "xtest",
                    Box::new(XTest::open(area()).context("sem /dev/uinput nem XTest")?),
                )
            } else {
                bail!("sem acesso a /dev/uinput e sem controle pelo portal")
            }
        }
    };
    eprintln!("linux_input={}", found.0);
    Ok(found.1)
}
