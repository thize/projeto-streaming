//! Rich clipboard codec (PNG images and single files up to ~4 MiB) for EXT1 `CLIP_BIN` (kind 32).
#![allow(dead_code)]

use std::path::{Path, PathBuf};

pub const SUB_PNG: u8 = 1;
pub const SUB_FILE: u8 = 2;
pub const MAX_CLIP_BIN: usize = 4 * 1024 * 1024;
pub const MAX_PAYLOAD_BYTES: usize = 3_900_000;
const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipBin {
    Png(Vec<u8>),
    File { name: String, data: Vec<u8> },
}

pub fn valid_basename(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.contains('\\')
        && !name.chars().any(|c| c.is_control())
}

pub fn encode_png(png: &[u8]) -> Option<Vec<u8>> {
    if png.len() < 8 || png.len() + 1 > MAX_CLIP_BIN || !png.starts_with(PNG_SIG) {
        return None;
    }
    let mut out = Vec::with_capacity(1 + png.len());
    out.push(SUB_PNG);
    out.extend_from_slice(png);
    Some(out)
}

pub fn encode_file(name: &str, data: &[u8]) -> Option<Vec<u8>> {
    if !valid_basename(name) || data.len() > MAX_PAYLOAD_BYTES {
        return None;
    }
    let total = 3 + name.len() + data.len();
    if total > MAX_CLIP_BIN {
        return None;
    }
    let mut out = Vec::with_capacity(total);
    out.push(SUB_FILE);
    out.extend_from_slice(&(name.len() as u16).to_be_bytes());
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(data);
    Some(out)
}

pub fn decode(raw: &[u8]) -> Option<ClipBin> {
    if raw.len() < 2 || raw.len() > MAX_CLIP_BIN {
        return None;
    }
    match raw[0] {
        SUB_PNG => {
            let png = &raw[1..];
            if png.len() < 8 || !png.starts_with(PNG_SIG) {
                return None;
            }
            Some(ClipBin::Png(png.to_vec()))
        }
        SUB_FILE => {
            if raw.len() < 3 {
                return None;
            }
            let nlen = usize::from(u16::from_be_bytes([raw[1], raw[2]]));
            if nlen == 0 || nlen > 255 || raw.len() < 3 + nlen {
                return None;
            }
            let name = std::str::from_utf8(&raw[3..3 + nlen]).ok()?;
            if !valid_basename(name) {
                return None;
            }
            let data = &raw[3 + nlen..];
            if data.len() > MAX_PAYLOAD_BYTES {
                return None;
            }
            Some(ClipBin::File {
                name: name.to_owned(),
                data: data.to_vec(),
            })
        }
        _ => None,
    }
}

pub fn is_valid_wire(raw: &[u8]) -> bool {
    decode(raw).is_some()
}

pub fn save_unique_file(dir: &Path, name: &str, data: &[u8]) -> std::io::Result<PathBuf> {
    if !valid_basename(name) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "invalid clipboard filename",
        ));
    }
    std::fs::create_dir_all(dir)?;
    let candidate = dir.join(name);
    if !candidate.exists() {
        std::fs::write(&candidate, data)?;
        return Ok(candidate);
    }
    let p = Path::new(name);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or(name);
    let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("");
    for i in 1u32..1000 {
        let alt = if ext.is_empty() {
            format!("{stem} ({i})")
        } else {
            format!("{stem} ({i}).{ext}")
        };
        let path = dir.join(alt);
        if !path.exists() {
            std::fs::write(&path, data)?;
            return Ok(path);
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "too many duplicate files",
    ))
}

#[cfg(windows)]
fn downloads_clipboard_dir() -> Option<PathBuf> {
    let profile = std::env::var_os("USERPROFILE")?;
    Some(
        PathBuf::from(profile)
            .join("Downloads")
            .join("Stream Clipboard"),
    )
}

#[cfg(windows)]
fn crc32(data: &[u8]) -> u32 {
    let mut c: u32 = 0xffff_ffff;
    for &b in data {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 != 0 {
                (c >> 1) ^ 0xedb8_8320
            } else {
                c >> 1
            };
        }
    }
    !c
}

#[cfg(windows)]
fn adler32(data: &[u8]) -> u32 {
    let (mut s1, mut s2): (u32, u32) = (1, 0);
    for &b in data {
        s1 = (s1 + u32::from(b)) % 65521;
        s2 = (s2 + s1) % 65521;
    }
    (s2 << 16) | s1
}

#[cfg(windows)]
fn push_png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let c = crc32(&out[start..]);
    out.extend_from_slice(&c.to_be_bytes());
}

#[cfg(windows)]
fn rgba_to_png_stored(width: u32, height: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let row_bytes = (width as usize).checked_mul(4)?;
    let expected = row_bytes.checked_mul(height as usize)?;
    if width == 0 || height == 0 || rgba.len() != expected {
        return None;
    }
    let raw_len = (row_bytes + 1).checked_mul(height as usize)?;
    if raw_len > MAX_PAYLOAD_BYTES {
        return None;
    }
    let mut raw = Vec::with_capacity(raw_len);
    for y in 0..height as usize {
        raw.push(0); // Filter: None
        raw.extend_from_slice(&rgba[y * row_bytes..(y + 1) * row_bytes]);
    }
    let mut zlib = Vec::with_capacity(raw.len() + 64);
    zlib.extend_from_slice(&[0x78, 0x01]);
    let chunks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (idx, ch) in chunks.iter().enumerate() {
        let last = u8::from(idx + 1 == chunks.len());
        zlib.push(last);
        let len = ch.len() as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(ch);
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut out = Vec::with_capacity(zlib.len() + 64);
    out.extend_from_slice(PNG_SIG);
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA
    push_png_chunk(&mut out, b"IHDR", &ihdr);
    push_png_chunk(&mut out, b"IDAT", &zlib);
    push_png_chunk(&mut out, b"IEND", &[]);
    if out.len() > MAX_PAYLOAD_BYTES {
        return None;
    }
    Some(out)
}

#[cfg(windows)]
fn dib_to_png(dib: &[u8]) -> Option<Vec<u8>> {
    if dib.len() < 40 {
        return None;
    }
    let hdr_size = u32::from_le_bytes(dib[0..4].try_into().ok()?) as usize;
    if hdr_size < 40 || hdr_size > dib.len() {
        return None;
    }
    let width = i32::from_le_bytes(dib[4..8].try_into().ok()?);
    let raw_h = i32::from_le_bytes(dib[8..12].try_into().ok()?);
    let bpp = u16::from_le_bytes(dib[14..16].try_into().ok()?);
    let compression = u32::from_le_bytes(dib[16..20].try_into().ok()?);
    let clr_used = u32::from_le_bytes(dib[32..36].try_into().ok()?) as usize;
    if width <= 0 || raw_h == 0 || (bpp != 24 && bpp != 32) {
        return None;
    }
    // Accept BI_RGB (0) or BI_BITFIELDS (3) with standard BGRA header.
    if compression != 0 && !(compression == 3 && bpp == 32) {
        return None;
    }
    let w = width as usize;
    let h = raw_h.unsigned_abs() as usize;
    let top_down = raw_h < 0;
    let mut off = hdr_size + clr_used.saturating_mul(4);
    if compression == 3 && hdr_size == 40 {
        off = off.saturating_add(12);
    }
    let bpp_bytes = usize::from(bpp / 8);
    let stride = (w.checked_mul(bpp_bytes)? + 3) & !3;
    let pixels_len = stride.checked_mul(h)?;
    if off.checked_add(pixels_len)? > dib.len()
        || w.checked_mul(h)?.checked_mul(4)? > MAX_PAYLOAD_BYTES
    {
        return None;
    }
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        let src_y = if top_down { y } else { h - 1 - y };
        let src_row = &dib[off + src_y * stride..off + src_y * stride + w * bpp_bytes];
        let dst_row = &mut rgba[y * w * 4..(y + 1) * w * 4];
        for x in 0..w {
            let s = &src_row[x * bpp_bytes..];
            let d = &mut dst_row[x * 4..x * 4 + 4];
            d[0] = s[2];
            d[1] = s[1];
            d[2] = s[0];
            d[3] = if bpp == 32 && s[3] != 0 { s[3] } else { 255 };
        }
    }
    rgba_to_png_stored(w as u32, h as u32, &rgba)
}

#[cfg(windows)]
mod win32 {
    use super::*;
    use std::ffi::c_void;
    use std::ptr::{copy_nonoverlapping, null_mut};

    const CF_DIB: u32 = 8;
    const CF_HDROP: u32 = 15;
    const GMEM_MOVEABLE: u32 = 0x0002;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn OpenClipboard(hwnd: *mut c_void) -> i32;
        fn CloseClipboard() -> i32;
        fn EmptyClipboard() -> i32;
        fn GetClipboardData(format: u32) -> *mut c_void;
        fn SetClipboardData(format: u32, mem: *mut c_void) -> *mut c_void;
        fn RegisterClipboardFormatW(name: *const u16) -> u32;
        fn IsClipboardFormatAvailable(format: u32) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalAlloc(flags: u32, bytes: usize) -> *mut c_void;
        fn GlobalLock(mem: *mut c_void) -> *mut c_void;
        fn GlobalUnlock(mem: *mut c_void) -> i32;
        fn GlobalSize(mem: *mut c_void) -> usize;
    }

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn DragQueryFileW(hdrop: *mut c_void, i_file: u32, lpsz_file: *mut u16, cch: u32) -> u32;
    }

    struct ClipGuard;
    impl ClipGuard {
        fn open() -> Option<Self> {
            // SAFETY: null HWND associates with current task.
            if unsafe { OpenClipboard(null_mut()) } != 0 {
                Some(Self)
            } else {
                None
            }
        }
    }
    impl Drop for ClipGuard {
        fn drop(&mut self) {
            // SAFETY: paired with successful OpenClipboard.
            unsafe {
                let _ = CloseClipboard();
            }
        }
    }

    fn png_format() -> u32 {
        let wide: [u16; 4] = [b'P' as u16, b'N' as u16, b'G' as u16, 0];
        // SAFETY: NUL-terminated static UTF-16 string.
        unsafe { RegisterClipboardFormatW(wide.as_ptr()) }
    }

    unsafe fn read_global_bytes(hmem: *mut c_void) -> Option<Vec<u8>> {
        if hmem.is_null() {
            return None;
        }
        // SAFETY: handle obtained from GetClipboardData while clipboard is open.
        let len = unsafe { GlobalSize(hmem) };
        if len == 0 || len > MAX_CLIP_BIN + 1024 * 1024 {
            return None;
        }
        let ptr = unsafe { GlobalLock(hmem) } as *const u8;
        if ptr.is_null() {
            return None;
        }
        let bytes = unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec();
        unsafe {
            let _ = GlobalUnlock(hmem);
        }
        Some(bytes)
    }

    unsafe fn alloc_global_bytes(data: &[u8]) -> *mut c_void {
        // SAFETY: allocates moveable global block owned by clipboard upon SetClipboardData.
        let hmem = unsafe { GlobalAlloc(GMEM_MOVEABLE, data.len()) };
        if hmem.is_null() {
            return null_mut();
        }
        let dst = unsafe { GlobalLock(hmem) } as *mut u8;
        if dst.is_null() {
            return null_mut();
        }
        unsafe {
            copy_nonoverlapping(data.as_ptr(), dst, data.len());
            let _ = GlobalUnlock(hmem);
        }
        hmem
    }

    pub fn read_rich_bin() -> Option<Vec<u8>> {
        let _guard = ClipGuard::open()?;
        // 1. Prefer single file copied in Explorer (CF_HDROP).
        if unsafe { IsClipboardFormatAvailable(CF_HDROP) } != 0 {
            let hdrop = unsafe { GetClipboardData(CF_HDROP) };
            if !hdrop.is_null() {
                let count = unsafe { DragQueryFileW(hdrop, u32::MAX, null_mut(), 0) };
                if count == 1 {
                    let chars = unsafe { DragQueryFileW(hdrop, 0, null_mut(), 0) };
                    if chars > 0 && chars < 4096 {
                        let mut buf = vec![0u16; chars as usize + 1];
                        let got = unsafe { DragQueryFileW(hdrop, 0, buf.as_mut_ptr(), chars + 1) };
                        if got > 0 {
                            let path =
                                PathBuf::from(String::from_utf16_lossy(&buf[..got as usize]));
                            if let Ok(meta) = std::fs::metadata(&path)
                                && meta.is_file()
                                && meta.len() as usize <= MAX_PAYLOAD_BYTES
                                && let Some(name) = path.file_name().and_then(|s| s.to_str())
                                && let Ok(data) = std::fs::read(&path)
                                && let Some(encoded) = encode_file(name, &data)
                            {
                                return Some(encoded);
                            }
                        }
                    }
                }
            }
        }
        // 2. Registered "PNG" clipboard format.
        let png_fmt = png_format();
        if png_fmt != 0 && unsafe { IsClipboardFormatAvailable(png_fmt) } != 0 {
            let hmem = unsafe { GetClipboardData(png_fmt) };
            if let Some(bytes) = unsafe { read_global_bytes(hmem) }
                && let Some(encoded) = encode_png(&bytes)
            {
                return Some(encoded);
            }
        }
        // 3. Standard CF_DIB fallback (uncompressed 24/32-bit -> stored PNG).
        if unsafe { IsClipboardFormatAvailable(CF_DIB) } != 0 {
            let hmem = unsafe { GetClipboardData(CF_DIB) };
            if let Some(bytes) = unsafe { read_global_bytes(hmem) }
                && let Some(png) = dib_to_png(&bytes)
                && let Some(encoded) = encode_png(&png)
            {
                return Some(encoded);
            }
        }
        None
    }

    pub fn apply_rich_bin(raw: &[u8]) -> bool {
        let Some(item) = decode(raw) else {
            return false;
        };
        match item {
            ClipBin::Png(png) => {
                let png_fmt = png_format();
                if png_fmt == 0 {
                    return false;
                }
                let Some(_guard) = ClipGuard::open() else {
                    return false;
                };
                if unsafe { EmptyClipboard() } == 0 {
                    return false;
                }
                let hmem = unsafe { alloc_global_bytes(&png) };
                if hmem.is_null() {
                    return false;
                }
                !unsafe { SetClipboardData(png_fmt, hmem) }.is_null()
            }
            ClipBin::File { name, data } => {
                let Some(dir) = downloads_clipboard_dir() else {
                    return false;
                };
                let Ok(path) = save_unique_file(&dir, &name, &data) else {
                    return false;
                };
                let Some(path_str) = path.to_str() else {
                    return false;
                };
                let mut drop_bytes = Vec::with_capacity(20 + (path_str.len() + 2) * 2);
                // DROPFILES header (20 bytes): pFiles=20, pt=(0,0), fNC=0, fWide=1
                drop_bytes.extend_from_slice(&20u32.to_le_bytes());
                drop_bytes.extend_from_slice(&0i32.to_le_bytes());
                drop_bytes.extend_from_slice(&0i32.to_le_bytes());
                drop_bytes.extend_from_slice(&0i32.to_le_bytes());
                drop_bytes.extend_from_slice(&1i32.to_le_bytes());
                for ch in path_str.encode_utf16() {
                    drop_bytes.extend_from_slice(&ch.to_le_bytes());
                }
                drop_bytes.extend_from_slice(&0u16.to_le_bytes()); // string NUL
                drop_bytes.extend_from_slice(&0u16.to_le_bytes()); // list terminator NUL
                let Some(_guard) = ClipGuard::open() else {
                    return false;
                };
                if unsafe { EmptyClipboard() } == 0 {
                    return false;
                }
                let hmem = unsafe { alloc_global_bytes(&drop_bytes) };
                if hmem.is_null() {
                    return false;
                }
                !unsafe { SetClipboardData(CF_HDROP, hmem) }.is_null()
            }
        }
    }
}

#[cfg(windows)]
#[allow(unused_imports)]
pub use win32::{apply_rich_bin, read_rich_bin};

#[cfg(any(test, target_os = "linux"))]
#[path = "linux_clipboard.rs"]
mod linux;
#[cfg(target_os = "linux")]
#[allow(unused_imports)]
pub use linux::{apply_rich_bin, read_rich_bin, read_text, sequence, write_text};

#[cfg(not(any(windows, target_os = "linux")))]
pub fn read_rich_bin() -> Option<Vec<u8>> {
    None
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn apply_rich_bin(_raw: &[u8]) -> bool {
    false
}

/// Only Linux needs help with plain text; elsewhere the toolkit reads and writes it.
#[cfg(not(target_os = "linux"))]
pub fn read_text() -> Option<String> {
    None
}

#[cfg(not(target_os = "linux"))]
pub fn write_text(_text: &str) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_decodes_png_and_file_and_rejects_traversal() {
        let mut fake_png = PNG_SIG.to_vec();
        fake_png.extend_from_slice(&[0, 0, 0, 13]);
        let enc_png = encode_png(&fake_png).expect("png encode");
        assert_eq!(decode(&enc_png), Some(ClipBin::Png(fake_png.clone())));
        assert!(encode_png(b"not-a-png").is_none());

        let enc_file = encode_file("nota.txt", b"ola stream").expect("file encode");
        assert_eq!(
            decode(&enc_file),
            Some(ClipBin::File {
                name: "nota.txt".to_owned(),
                data: b"ola stream".to_vec(),
            })
        );
        for bad in ["", ".", "..", "../evil.txt", "a/b.txt", "a\\b.txt", "x\0y"] {
            assert!(encode_file(bad, b"x").is_none(), "must reject {bad:?}");
        }
        assert!(encode_file("big.bin", &vec![0u8; MAX_PAYLOAD_BYTES + 1]).is_none());
    }

    #[test]
    fn save_unique_file_deduplicates_safely() {
        let dir = std::env::temp_dir().join(format!("stream-clip-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let p1 = save_unique_file(&dir, "doc.txt", b"one").unwrap();
        let p2 = save_unique_file(&dir, "doc.txt", b"two").unwrap();
        assert_ne!(p1, p2);
        assert_eq!(std::fs::read(&p1).unwrap(), b"one");
        assert_eq!(std::fs::read(&p2).unwrap(), b"two");
        assert!(save_unique_file(&dir, "../escape", b"bad").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
