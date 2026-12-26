//! Virtual devices through `/dev/uinput`, with plain ioctls.
use super::{Injector, Surface, code, gamepads};
use anyhow::{Context, Result};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    os::{fd::AsRawFd, unix::fs::OpenOptionsExt},
    time::{Duration, Instant},
};
use stream_access::pad;

const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_REL: u16 = 2;
const EV_ABS: u16 = 3;
const EV_FF: u16 = 0x15;
const EV_UINPUT: u16 = 0x101;
const UI_FF_UPLOAD: u16 = 1;
const UI_FF_ERASE: u16 = 2;
const REL_X: u16 = 0;
const REL_Y: u16 = 1;
const REL_HWHEEL: u16 = 6;
const REL_WHEEL: u16 = 8;
const REL_WHEEL_HI_RES: u16 = 11;
const REL_HWHEEL_HI_RES: u16 = 12;
const ABS_X: u16 = 0;
const ABS_Y: u16 = 1;
const ABS_Z: u16 = 2;
const ABS_RX: u16 = 3;
const ABS_RY: u16 = 4;
const ABS_RZ: u16 = 5;
const ABS_HAT0X: u16 = 0x10;
const ABS_HAT0Y: u16 = 0x11;
const FF_RUMBLE: u16 = 0x50;
const BUS_USB: u16 = 3;
const BUS_VIRTUAL: u16 = 6;
const INPUT_PROP_POINTER: u16 = 0;

#[repr(C)]
struct Setup {
    bustype: u16,
    vendor: u16,
    product: u16,
    version: u16,
    name: [u8; 80],
    effects: u32,
}

#[repr(C)]
struct AbsSetup {
    code: u16,
    value: i32,
    minimum: i32,
    maximum: i32,
    fuzz: i32,
    flat: i32,
    resolution: i32,
}

/// `struct ff_effect`; the union holds a pointer, hence the alignment.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Effect {
    kind: u16,
    id: i16,
    direction: u16,
    trigger: [u16; 2],
    length: u16,
    delay: u16,
    data: [u64; 4],
}

#[repr(C)]
#[derive(Default)]
struct Upload {
    request: u32,
    result: i32,
    effect: Effect,
    old: Effect,
}

#[repr(C)]
#[derive(Default)]
struct Erase {
    request: u32,
    result: i32,
    effect: u32,
}

const _: () = assert!(size_of::<Setup>() == 92 && size_of::<AbsSetup>() == 28);
const _: () = assert!(size_of::<Effect>() == 48 && size_of::<Upload>() == 104);

const WRITE: u32 = 1;
const READ_WRITE: u32 = 3;
const fn request(direction: u32, number: u32, size: usize) -> u32 {
    (direction << 30) | ((size as u32) << 16) | ((b'U' as u32) << 8) | number
}
const UI_DEV_CREATE: u32 = request(0, 1, 0);
const UI_DEV_DESTROY: u32 = request(0, 2, 0);
const UI_DEV_SETUP: u32 = request(WRITE, 3, size_of::<Setup>());
const UI_ABS_SETUP: u32 = request(WRITE, 4, size_of::<AbsSetup>());
const UI_SET_EVBIT: u32 = request(WRITE, 100, 4);
const UI_SET_KEYBIT: u32 = request(WRITE, 101, 4);
const UI_SET_RELBIT: u32 = request(WRITE, 102, 4);
const UI_SET_ABSBIT: u32 = request(WRITE, 103, 4);
const UI_SET_FFBIT: u32 = request(WRITE, 107, 4);
const UI_SET_PROPBIT: u32 = request(WRITE, 110, 4);
const UI_BEGIN_FF_UPLOAD: u32 = request(READ_WRITE, 200, size_of::<Upload>());
const UI_END_FF_UPLOAD: u32 = request(WRITE, 201, size_of::<Upload>());
const UI_BEGIN_FF_ERASE: u32 = request(READ_WRITE, 202, size_of::<Erase>());
const UI_END_FF_ERASE: u32 = request(WRITE, 203, size_of::<Erase>());

struct Device(File);
impl Device {
    fn open() -> Result<Self> {
        OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open("/dev/uinput")
            .map(Self)
            .context("sem acesso a /dev/uinput")
    }

    fn control<T>(&self, request: u32, argument: *mut T) -> Result<()> {
        // SAFETY: each request is paired with the structure whose size it encodes.
        let done = unsafe { libc::ioctl(self.0.as_raw_fd(), request as libc::Ioctl, argument) };
        anyhow::ensure!(done >= 0, "uinput: {}", std::io::Error::last_os_error());
        Ok(())
    }

    fn set(&self, request: u32, values: impl IntoIterator<Item = u16>) -> Result<()> {
        for value in values {
            // SAFETY: these requests take the value itself, not a pointer.
            let done = unsafe {
                libc::ioctl(
                    self.0.as_raw_fd(),
                    request as libc::Ioctl,
                    libc::c_int::from(value),
                )
            };
            anyhow::ensure!(done >= 0, "uinput: {}", std::io::Error::last_os_error());
        }
        Ok(())
    }

    fn create(&self, name: &str, id: [u16; 4], effects: u32) -> Result<()> {
        let [bustype, vendor, product, version] = id;
        let mut setup = Setup {
            bustype,
            vendor,
            product,
            version,
            name: [0; 80],
            effects,
        };
        setup.name[..name.len().min(79)].copy_from_slice(&name.as_bytes()[..name.len().min(79)]);
        self.control(UI_DEV_SETUP, &raw mut setup)?;
        self.control(UI_DEV_CREATE, std::ptr::null_mut::<u8>())
    }

    fn axis(&self, code: u16, minimum: i32, maximum: i32, flat: i32) -> Result<()> {
        let mut setup = AbsSetup {
            code,
            value: 0,
            minimum,
            maximum,
            fuzz: 0,
            flat,
            resolution: 0,
        };
        self.control(UI_ABS_SETUP, &raw mut setup)
    }

    fn write(&mut self, kind: u16, code: u16, value: i32) -> bool {
        // SAFETY: input_event is plain data and zero is valid for every field.
        let mut event: libc::input_event = unsafe { std::mem::zeroed() };
        event.type_ = kind;
        event.code = code;
        event.value = value;
        // SAFETY: the slice covers exactly the event, which outlives it.
        let bytes = unsafe {
            std::slice::from_raw_parts((&raw const event).cast::<u8>(), size_of_val(&event))
        };
        self.0.write_all(bytes).is_ok()
    }

    fn sync(&mut self) -> bool {
        self.write(EV_SYN, 0, 0)
    }

    fn read(&mut self) -> Option<libc::input_event> {
        // SAFETY: input_event is plain data and zero is valid for every field.
        let mut event: libc::input_event = unsafe { std::mem::zeroed() };
        // SAFETY: the slice covers exactly the event, which outlives it.
        let bytes = unsafe {
            std::slice::from_raw_parts_mut((&raw mut event).cast::<u8>(), size_of_val(&event))
        };
        matches!(self.0.read(bytes), Ok(n) if n == bytes.len()).then_some(event)
    }
}
impl Drop for Device {
    fn drop(&mut self) {
        let _ = self.control(UI_DEV_DESTROY, std::ptr::null_mut::<u8>());
    }
}

const BUTTONS: [u16; 5] = [
    code::BTN_LEFT,
    code::BTN_RIGHT,
    code::BTN_MIDDLE,
    code::BTN_SIDE,
    code::BTN_EXTRA,
];

/// Keyboard, absolute pointer and mouse. Two pointers, because libinput treats a device as one
/// or the other.
pub struct Desk<S> {
    keyboard: Device,
    tablet: Device,
    mouse: Device,
    /// Which device took each held button, so that the release goes to the same one.
    held: [Option<bool>; 5],
    notches: [super::Notches; 2],
    surface: S,
}

impl<S: FnMut() -> Surface + Send> Desk<S> {
    pub fn create(surface: S) -> Result<Self> {
        let keyboard = Device::open()?;
        keyboard.set(UI_SET_EVBIT, [EV_KEY])?;
        keyboard.set(UI_SET_KEYBIT, 1..=248)?;
        keyboard.create("Stream keyboard", [BUS_VIRTUAL, 0x1209, 0x5374, 1], 0)?;

        let tablet = Device::open()?;
        tablet.set(UI_SET_EVBIT, [EV_KEY, EV_ABS])?;
        tablet.set(UI_SET_KEYBIT, BUTTONS)?;
        tablet.set(UI_SET_ABSBIT, [ABS_X, ABS_Y])?;
        tablet.set(UI_SET_PROPBIT, [INPUT_PROP_POINTER])?;
        tablet.axis(ABS_X, 0, 65535, 0)?;
        tablet.axis(ABS_Y, 0, 65535, 0)?;
        tablet.create(
            "Stream absolute pointer",
            [BUS_VIRTUAL, 0x1209, 0x5375, 1],
            0,
        )?;

        let mouse = Device::open()?;
        mouse.set(UI_SET_EVBIT, [EV_KEY, EV_REL])?;
        mouse.set(UI_SET_KEYBIT, BUTTONS)?;
        mouse.set(
            UI_SET_RELBIT,
            [
                REL_X,
                REL_Y,
                REL_WHEEL,
                REL_HWHEEL,
                REL_WHEEL_HI_RES,
                REL_HWHEEL_HI_RES,
            ],
        )?;
        mouse.create("Stream mouse", [BUS_VIRTUAL, 0x1209, 0x5376, 1], 0)?;
        Ok(Self {
            keyboard,
            tablet,
            mouse,
            held: Default::default(),
            notches: Default::default(),
            surface,
        })
    }
}

impl<S: FnMut() -> Surface + Send> Injector for Desk<S> {
    fn key(&mut self, code: u16, down: bool) -> bool {
        self.keyboard.write(EV_KEY, code, i32::from(down)) && self.keyboard.sync()
    }

    fn button(&mut self, code: u16, down: bool, absolute: bool) -> bool {
        let Some(i) = BUTTONS.iter().position(|b| *b == code) else {
            return false;
        };
        let absolute = if down {
            absolute
        } else {
            self.held[i].unwrap_or(absolute)
        };
        let device = if absolute {
            &mut self.tablet
        } else {
            &mut self.mouse
        };
        let sent = device.write(EV_KEY, code, i32::from(down)) && device.sync();
        if sent {
            self.held[i] = down.then_some(absolute);
        }
        sent
    }

    fn move_to(&mut self, x: u16, y: u16) -> bool {
        let (x, y) = (self.surface)().absolute(x, y);
        self.tablet.write(EV_ABS, ABS_X, x)
            && self.tablet.write(EV_ABS, ABS_Y, y)
            && self.tablet.sync()
    }

    fn move_by(&mut self, dx: i32, dy: i32) -> bool {
        self.mouse.write(EV_REL, REL_X, dx)
            && self.mouse.write(EV_REL, REL_Y, dy)
            && self.mouse.sync()
    }

    fn wheel(&mut self, vertical: i32, horizontal: i32) {
        for (i, value, fine, coarse) in [
            (0, vertical, REL_WHEEL_HI_RES, REL_WHEEL),
            (1, horizontal, REL_HWHEEL_HI_RES, REL_HWHEEL),
        ] {
            if value == 0 {
                continue;
            }
            self.mouse.write(EV_REL, fine, value);
            let notches = self.notches[i].add(value);
            if notches != 0 {
                self.mouse.write(EV_REL, coarse, notches);
            }
        }
        self.mouse.sync();
    }
}

#[derive(Clone, Copy, Default)]
struct Rumble {
    /// Large and small motor.
    level: [u8; 2],
    length: u16,
    until: Option<Instant>,
    playing: bool,
}

/// An "Xbox 360" controller with the layout of the `xpad` driver.
pub struct Gamepad {
    device: Device,
    effects: [Rumble; 16],
    told: [u8; 2],
}

impl Gamepad {
    pub fn create() -> Result<Self> {
        let device = Device::open()?;
        device.set(UI_SET_EVBIT, [EV_KEY, EV_ABS, EV_FF])?;
        device.set(UI_SET_KEYBIT, gamepads::buttons(0).0.map(|(code, _)| code))?;
        device.set(
            UI_SET_ABSBIT,
            [
                ABS_X, ABS_Y, ABS_RX, ABS_RY, ABS_Z, ABS_RZ, ABS_HAT0X, ABS_HAT0Y,
            ],
        )?;
        for axis in [ABS_X, ABS_Y, ABS_RX, ABS_RY] {
            device.axis(axis, -32768, 32767, 128)?;
        }
        for axis in [ABS_Z, ABS_RZ] {
            device.axis(axis, 0, 255, 0)?;
        }
        for axis in [ABS_HAT0X, ABS_HAT0Y] {
            device.axis(axis, -1, 1, 0)?;
        }
        device.set(UI_SET_FFBIT, [FF_RUMBLE])?;
        device.create(
            "Microsoft X-Box 360 pad",
            [BUS_USB, 0x045e, 0x028e, 0x110],
            16,
        )?;
        Ok(Self {
            device,
            effects: Default::default(),
            told: [0; 2],
        })
    }

    pub fn report(&mut self, state: &pad::State) -> Result<()> {
        let mask = u16::from_be_bytes([state[1], state[2]]);
        let (keys, hat_x, hat_y) = gamepads::buttons(mask);
        let mut sent = true;
        for (code, down) in keys {
            sent &= self.device.write(EV_KEY, code, i32::from(down));
        }
        let axes = gamepads::axes(state);
        for (code, value) in [ABS_X, ABS_Y, ABS_RX, ABS_RY, ABS_Z, ABS_RZ]
            .into_iter()
            .zip(axes)
        {
            sent &= self.device.write(EV_ABS, code, value);
        }
        sent &= self.device.write(EV_ABS, ABS_HAT0X, hat_x);
        sent &= self.device.write(EV_ABS, ABS_HAT0Y, hat_y);
        sent &= self.device.sync();
        anyhow::ensure!(sent, "uinput recusou o relatório do controle");
        Ok(())
    }

    /// Answers the effect requests of the system and returns the motor levels when they change.
    pub fn rumble(&mut self) -> Option<[u8; 2]> {
        while let Some(event) = self.device.read() {
            match (event.type_, event.code) {
                (EV_UINPUT, UI_FF_UPLOAD) => {
                    let mut upload = Upload {
                        request: event.value as u32,
                        ..Default::default()
                    };
                    if self
                        .device
                        .control(UI_BEGIN_FF_UPLOAD, &raw mut upload)
                        .is_ok()
                    {
                        let effect = upload.effect;
                        if let Some(slot) = self.effects.get_mut(effect.id as usize)
                            && effect.kind == FF_RUMBLE
                        {
                            let motors = effect.data[0].to_ne_bytes();
                            let high = |i: usize| {
                                (u16::from_ne_bytes([motors[i], motors[i + 1]]) >> 8) as u8
                            };
                            slot.level = [high(0), high(2)];
                            slot.length = effect.length;
                        }
                        upload.result = 0;
                        let _ = self.device.control(UI_END_FF_UPLOAD, &raw mut upload);
                    }
                }
                (EV_UINPUT, UI_FF_ERASE) => {
                    let mut erase = Erase {
                        request: event.value as u32,
                        ..Default::default()
                    };
                    if self
                        .device
                        .control(UI_BEGIN_FF_ERASE, &raw mut erase)
                        .is_ok()
                    {
                        if let Some(slot) = self.effects.get_mut(erase.effect as usize) {
                            *slot = Rumble::default();
                        }
                        erase.result = 0;
                        let _ = self.device.control(UI_END_FF_ERASE, &raw mut erase);
                    }
                }
                (EV_FF, id) => {
                    if let Some(slot) = self.effects.get_mut(usize::from(id)) {
                        slot.playing = event.value > 0;
                        slot.until = (slot.playing && slot.length > 0).then(|| {
                            Instant::now() + Duration::from_millis(u64::from(slot.length))
                        });
                    }
                }
                _ => {}
            }
        }
        let now = Instant::now();
        let mut level = [0u8; 2];
        for slot in &mut self.effects {
            slot.playing &= slot.until.is_none_or(|until| now < until);
            if slot.playing {
                level = [level[0].max(slot.level[0]), level[1].max(slot.level[1])];
            }
        }
        (level != self.told).then(|| {
            self.told = level;
            level
        })
    }
}
