//! Foreground-only Windows Ink output. The host chooses whether injection is available.
use windows_sys::Win32::{
    Foundation::POINT,
    UI::{Controls::*, Input::Pointer::*, WindowsAndMessaging::*},
};
#[derive(Default)]
pub struct Pen {
    handle: HSYNTHETICPOINTERDEVICE,
    contact: bool,
    location: POINT,
}
impl Pen {
    pub fn update(&mut self, point: POINT, fields: &[u8]) {
        if fields.len() != 6 || fields[0] != 1 {
            return self.release();
        }
        let pressure = u16::from_be_bytes([fields[1], fields[2]]);
        let x = fields[3] as i8;
        let y = fields[4] as i8;
        if pressure > 1024 || x.unsigned_abs() > 90 || y.unsigned_abs() > 90 {
            return self.release();
        }
        if self.handle.is_null() {
            // SAFETY: one synthetic pen scoped to this session, destroyed on drop.
            self.handle = unsafe { CreateSyntheticPointerDevice(PT_PEN, 1, POINTER_FEEDBACK_NONE) };
            if self.handle.is_null() {
                return;
            }
        }
        self.location = point;
        let flags = if self.contact {
            POINTER_FLAG_UPDATE
        } else {
            POINTER_FLAG_DOWN
        };
        let info = POINTER_PEN_INFO {
            pointerInfo: POINTER_INFO {
                pointerType: PT_PEN,
                pointerId: 1,
                ptPixelLocation: point,
                pointerFlags: flags | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT,
                ..Default::default()
            },
            penMask: PEN_MASK_PRESSURE | PEN_MASK_TILT_X | PEN_MASK_TILT_Y,
            pressure: pressure.into(),
            tiltX: x.into(),
            tiltY: y.into(),
            ..Default::default()
        };
        if self.send(info) {
            self.contact = true;
        }
    }
    fn send(&self, info: POINTER_PEN_INFO) -> bool {
        let packet = POINTER_TYPE_INFO {
            r#type: PT_PEN,
            Anonymous: POINTER_TYPE_INFO_0 { penInfo: info },
        };
        // SAFETY: one initialized PT_PEN packet with a live owned device handle.
        unsafe { InjectSyntheticPointerInput(self.handle, &packet, 1) != 0 }
    }
    pub fn release(&mut self) {
        if self.contact {
            self.send(POINTER_PEN_INFO {
                pointerInfo: POINTER_INFO {
                    pointerType: PT_PEN,
                    pointerId: 1,
                    ptPixelLocation: self.location,
                    pointerFlags: POINTER_FLAG_UP,
                    ..Default::default()
                },
                ..Default::default()
            });
            self.contact = false;
        }
    }
}
impl Drop for Pen {
    fn drop(&mut self) {
        self.release();
        if !self.handle.is_null() {
            // SAFETY: this object uniquely owns the device.
            unsafe { DestroySyntheticPointerDevice(self.handle) };
        }
    }
}
