// OBS Virtual Camera x64 shared-memory ABI (win-dshow/shared-memory-queue.c).
// Only one producer per interactive Windows session. No injection into OBS.
const W: usize = 640;
const H: usize = 360;
#[cfg(any(windows, test))]
const PIXELS: usize = W * H;
#[cfg(any(windows, test))]
const SIZE: usize = PIXELS * 3 / 2;

pub fn decode(bytes: &[u8]) -> Option<image::RgbImage> {
    use image::ImageDecoder;
    let decoder = image::codecs::jpeg::JpegDecoder::new(std::io::Cursor::new(bytes)).ok()?;
    if decoder.dimensions() != (W as u32, H as u32) {
        return None;
    }
    Some(image::DynamicImage::from_decoder(decoder).ok()?.into_rgb8())
}

// Limited range BT.601 with 2x2 chroma averaging, interleaved U/V.
#[cfg(any(windows, test))]
fn nv12(rgb: &[u8]) -> Vec<u8> {
    assert_eq!(rgb.len(), PIXELS * 3);
    let mut frame = vec![0; SIZE];
    for y in (0..H).step_by(2) {
        for x in (0..W).step_by(2) {
            let p = y * W + x;
            let (mut u, mut v) = (0, 0);
            for i in [p, p + 1, p + W, p + W + 1] {
                let r = rgb[i * 3] as i32;
                let g = rgb[i * 3 + 1] as i32;
                let b = rgb[i * 3 + 2] as i32;
                frame[i] = (16 + ((66 * r + 129 * g + 25 * b + 128) >> 8)) as u8;
                u += -38 * r - 74 * g + 112 * b;
                v += 112 * r - 94 * g - 18 * b;
            }
            let uv = PIXELS + y / 2 * W + x;
            frame[uv] = (128 + ((u + 512) >> 10)) as u8;
            frame[uv + 1] = (128 + ((v + 512) >> 10)) as u8;
        }
    }
    frame
}
#[cfg(windows)]
pub mod obs {
    use super::*;
    use std::{
        ptr,
        sync::atomic::{AtomicU32, Ordering},
        time::Instant,
    };
    use windows_sys::Win32::{Foundation::*, System::Memory::*};
    const HEADER: usize = 96;
    const SLOT: usize = SIZE + 32;
    const TOTAL: usize = HEADER + 3 * SLOT;

    pub struct Camera {
        mapping: HANDLE,
        view: MEMORY_MAPPED_VIEW_ADDRESS,
        index: u32,
        start: Instant,
    }
    impl Camera {
        pub fn open() -> Option<Self> {
            let name: Vec<u16> = "OBSVirtualCamVideo\0".encode_utf16().collect();
            // SAFETY: create a fresh, zeroed page-backed mapping. Never attach to an existing writer.
            unsafe {
                let mapping = CreateFileMappingW(
                    INVALID_HANDLE_VALUE,
                    ptr::null(),
                    PAGE_READWRITE,
                    0,
                    TOTAL as u32,
                    name.as_ptr(),
                );
                if mapping.is_null() {
                    return None;
                }
                if GetLastError() == ERROR_ALREADY_EXISTS {
                    CloseHandle(mapping);
                    return None;
                }
                let view = MapViewOfFile(mapping, FILE_MAP_WRITE, 0, 0, TOTAL);
                if view.Value.is_null() {
                    CloseHandle(mapping);
                    return None;
                }
                let cam = Self {
                    mapping,
                    view,
                    index: 0,
                    start: Instant::now(),
                };
                for i in 0..3 {
                    cam.set(12 + i * 4, (HEADER + i * SLOT) as u32);
                }
                cam.set(28, W as u32);
                cam.set(32, H as u32);
                cam.set(40, 10_000_000 / 15);
                cam.set(8, 1);
                Some(cam)
            }
        }
        fn set(&self, offset: usize, n: u32) {
            // SAFETY: only aligned header offsets, mapping alive for self's lifetime.
            unsafe {
                AtomicU32::from_ptr(self.view.Value.byte_add(offset).cast())
                    .store(n, Ordering::Release);
            }
        }
        pub fn publish(&mut self, image: &image::RgbImage) {
            let bytes = nv12(image.as_raw());
            self.index = self.index.wrapping_add(1);
            self.set(0, self.index);
            let slot = HEADER + self.index as usize % 3 * SLOT;
            // SAFETY: indices and lengths are computed locally, never taken from shared memory.
            unsafe {
                let addr = self.view.Value.byte_add(slot);
                addr.cast::<u64>()
                    .write_volatile(self.start.elapsed().as_nanos() as u64);
                ptr::copy_nonoverlapping(bytes.as_ptr(), addr.byte_add(32).cast(), SIZE);
            }
            self.set(4, self.index);
            self.set(8, 2);
        }
    }
    impl Drop for Camera {
        fn drop(&mut self) {
            self.set(8, 3);
            // SAFETY: producer owns these two resources and releases both exactly once.
            unsafe {
                ptr::write_bytes(
                    self.view.Value.byte_add(HEADER).cast::<u8>(),
                    0,
                    TOTAL - HEADER,
                );
                UnmapViewOfFile(self.view);
                CloseHandle(self.mapping);
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn jpeg_dimensions_and_camera_planes() {
        for (w, h, ok) in [(640, 360, true), (320, 240, false)] {
            let mut data = Vec::new();
            image::codecs::jpeg::JpegEncoder::new(&mut data)
                .encode(
                    &vec![255; w * h * 3],
                    w as u32,
                    h as u32,
                    image::ExtendedColorType::Rgb8,
                )
                .unwrap();
            assert_eq!(decode(&data).is_some(), ok);
        }
        assert!(decode(b"not an image").is_none());
        for (color, y, uv) in [
            ([0, 0, 0], 16, [128, 128]),
            ([255, 255, 255], 235, [128, 128]),
            ([255, 0, 0], 82, [90, 240]),
        ] {
            let output = nv12(&color.repeat(PIXELS));
            assert!(output[..PIXELS].iter().all(|n| *n == y));
            assert!(output[PIXELS..].as_chunks::<2>().0.iter().all(|c| *c == uv));
        }
    }
}
