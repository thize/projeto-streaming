//! Rich clipboard codec (images, single files and long text up to ~4 MiB) for EXT1 `CLIP_BIN` (kind 32).
#![allow(dead_code)]

use crate::notice::Notice;
use std::path::{Path, PathBuf};

/// EXT1 kinds. Every version understands the first one, for text of up to `SHORT_TEXT` bytes.
pub const KIND_TEXT: u8 = 1;
pub const KIND_BIN: u8 = 32;
pub const SHORT_TEXT: usize = 16_384;

pub const SUB_PNG: u8 = 1;
pub const SUB_FILE: u8 = 2;
/// An older version ends the channel when it gets one of these. See `for_peer`.
pub const SUB_TEXT: u8 = 3;
pub const SUB_TEXT_PNG: u8 = 4;
pub const SUB_NOTICE: u8 = 5;
/// Codes of `SUB_NOTICE`. The first says that the sender understands subtypes 3 to 5.
pub const NEWER: u8 = 0;
pub const TOO_BIG: u8 = 1;
pub const ONE_FILE: u8 = 2;
pub const MAX_CLIP_BIN: usize = 4 * 1024 * 1024;
pub const MAX_PAYLOAD_BYTES: usize = 3_900_000;
const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipBin {
    Png(Vec<u8>),
    File { name: String, data: Vec<u8> },
    Text(String),
    TextPng { text: String, png: Vec<u8> },
    Notice(u8),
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

fn valid_text(text: &[u8]) -> Option<&str> {
    if !(1..=MAX_PAYLOAD_BYTES).contains(&text.len()) || text.contains(&0) {
        return None;
    }
    std::str::from_utf8(text).ok()
}

pub fn encode_text(text: &str) -> Option<Vec<u8>> {
    valid_text(text.as_bytes())?;
    Some([&[SUB_TEXT], text.as_bytes()].concat())
}

/// Both forms of the same copy, so the program that pastes picks the one it wants.
pub fn encode_text_png(text: &str, png: &[u8]) -> Option<Vec<u8>> {
    valid_text(text.as_bytes())?;
    if png.len() < 8 || !png.starts_with(PNG_SIG) || 5 + text.len() + png.len() > MAX_CLIP_BIN {
        return None;
    }
    let size = (text.len() as u32).to_be_bytes();
    Some([&[SUB_TEXT_PNG], &size[..], text.as_bytes(), png].concat())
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
        SUB_TEXT => Some(ClipBin::Text(valid_text(&raw[1..])?.to_owned())),
        SUB_TEXT_PNG => {
            let (size, rest) = raw[1..].split_first_chunk::<4>()?;
            let (text, png) = rest.split_at_checked(u32::from_be_bytes(*size) as usize)?;
            if png.len() < 8 || !png.starts_with(PNG_SIG) {
                return None;
            }
            Some(ClipBin::TextPng {
                text: valid_text(text)?.to_owned(),
                png: png.to_vec(),
            })
        }
        // A code this version does not know is only ignored.
        SUB_NOTICE if raw.len() == 2 => Some(ClipBin::Notice(raw[1])),
        _ => None,
    }
}

pub fn is_valid_wire(raw: &[u8]) -> bool {
    decode(raw).is_some()
}

/// Why something was not copied, when that is all the message says.
pub fn notice(raw: &[u8]) -> Option<Notice> {
    match raw {
        [SUB_NOTICE, TOO_BIG] => Some(Notice::TooBig),
        [SUB_NOTICE, ONE_FILE] => Some(Notice::OneFile),
        _ => None,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outgoing {
    Send(u8, Vec<u8>),
    /// The other computer needs an update to get this one.
    Outdated,
    Skip,
}

/// The form in which a valid `KIND_BIN` message goes to the other side. The app always writes the
/// newest one, and `newer` says whether the other side understands it.
pub fn for_peer(data: Vec<u8>, newer: bool) -> Outgoing {
    match data.first() {
        Some(&SUB_TEXT) if data.len() <= 1 + SHORT_TEXT => {
            Outgoing::Send(KIND_TEXT, data[1..].to_vec())
        }
        Some(&(SUB_TEXT | SUB_TEXT_PNG | SUB_NOTICE)) if !newer => match decode(&data) {
            Some(ClipBin::TextPng { text, .. })
                if text.len() <= SHORT_TEXT && !only_a_link(&text) =>
            {
                Outgoing::Send(KIND_TEXT, text.into_bytes())
            }
            Some(ClipBin::TextPng { png, .. }) => {
                encode_png(&png).map_or(Outgoing::Skip, |image| Outgoing::Send(KIND_BIN, image))
            }
            Some(ClipBin::Text(_)) => Outgoing::Outdated,
            _ => Outgoing::Skip,
        },
        _ => Outgoing::Send(KIND_BIN, data),
    }
}

/// The address or path that comes along with a copied image. The image is what the person wants.
fn only_a_link(text: &str) -> bool {
    let text = text.trim();
    if text.contains(['\n', '\r']) {
        return false;
    }
    let url = text.split_once(':').is_some_and(|(scheme, rest)| {
        scheme.len() > 1
            && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b))
            && (rest.starts_with("//") || scheme.eq_ignore_ascii_case("data"))
            && !rest.contains(char::is_whitespace)
    });
    let drive =
        matches!(text.as_bytes(), [letter, b':', b'\\' | b'/', ..] if letter.is_ascii_alphabetic());
    url || drive
        || ["/", "~/", "\\\\"]
            .iter()
            .any(|root| text.len() > root.len() && text.starts_with(root))
}

/// What a copy on this computer has. `file` is the encoded file or the code that says why it
/// cannot go, and `too_big` tells of a text or image left out for its size.
#[derive(Default)]
pub struct Copied {
    pub file: Option<Result<Vec<u8>, u8>>,
    pub text: Option<String>,
    pub png: Option<Vec<u8>>,
    pub too_big: bool,
}

/// The messages for a copy, in order, as (kind, data).
pub fn messages(copied: Copied) -> Vec<(u8, Vec<u8>)> {
    let mut too_big = copied.too_big;
    let mut fits = |size: usize| {
        too_big |= size > MAX_PAYLOAD_BYTES;
        (1..=MAX_PAYLOAD_BYTES).contains(&size)
    };
    let text = copied.text.filter(|text| fits(text.len()));
    let png = copied.png.filter(|png| fits(png.len()));
    let notice = |code| (KIND_BIN, vec![SUB_NOTICE, code]);
    let alone = |text: String| {
        if text.len() <= SHORT_TEXT {
            Some((KIND_TEXT, text.into_bytes()))
        } else {
            encode_text(&text).map(|data| (KIND_BIN, data))
        }
    };
    let (first, second) = match (copied.file, text, png) {
        (Some(Ok(file)), ..) => (Some((KIND_BIN, file)), None),
        // Never the image: it may be just the icon of the file.
        (Some(Err(code)), text, _) => (Some(notice(code)), text.and_then(alone)),
        (None, Some(text), png) => {
            let both = png.and_then(|png| encode_text_png(&text, &png));
            (
                both.map(|data| (KIND_BIN, data)).or_else(|| alone(text)),
                None,
            )
        }
        (None, None, png) => (
            too_big.then(|| notice(TOO_BIG)),
            png.and_then(|png| encode_png(&png))
                .map(|data| (KIND_BIN, data)),
        ),
    };
    first.into_iter().chain(second).collect()
}

/// Only one regular file goes across. The error is the code of the notice for anything else.
pub fn copied_file(count: usize, path: &Path) -> Result<Vec<u8>, u8> {
    let size = std::fs::metadata(path)
        .ok()
        .filter(|meta| count == 1 && meta.is_file())
        .ok_or(ONE_FILE)?
        .len();
    if size > MAX_PAYLOAD_BYTES as u64 {
        return Err(TOO_BIG);
    }
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| encode_file(name, &std::fs::read(path).ok()?))
        .ok_or(ONE_FILE)
}

/// `CF_UNICODETEXT` ends at the first NUL and breaks lines with CRLF, unlike the other systems.
fn text_from_windows(bytes: &[u8]) -> String {
    let units = bytes
        .as_chunks()
        .0
        .iter()
        .map(|unit| u16::from_le_bytes(*unit))
        .take_while(|unit| *unit != 0)
        // Enough to know that it is over the limit, even if every line is empty.
        .take(2 * MAX_PAYLOAD_BYTES + 1);
    char::decode_utf16(units)
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect::<String>()
        .replace("\r\n", "\n")
}

fn text_to_windows(text: &str) -> Vec<u8> {
    text.replace("\r\n", "\n")
        .replace('\n', "\r\n")
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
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

/// Enough for an 8K image. A small PNG can claim to be far larger than that.
#[cfg(feature = "ui")]
const MAX_PIXEL_BYTES: usize = 256 * 1024 * 1024;

/// A bitmap with transparency, for the programs that do not read "PNG", such as Paint.
#[cfg(feature = "ui")]
fn png_to_dibv5(png: &[u8]) -> Option<Vec<u8>> {
    let mut reader =
        image::ImageReader::with_format(std::io::Cursor::new(png), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_PIXEL_BYTES as u64);
    reader.limits(limits);
    let rgba = reader.decode().ok()?.into_rgba8();
    let (width, height) = rgba.dimensions();
    let mut header = [0u32; 31]; // BITMAPV5HEADER
    let size = u32::try_from(rgba.len()).ok()?;
    // Bottom-up, one plane of 32 bits. BI_RGB, so the pixels come right after the header.
    header[..6].copy_from_slice(&[124, width, height, 1 | 32 << 16, 0, size]);
    // Where blue, green, red and transparency are, and LCS_sRGB.
    header[10..15].copy_from_slice(&[0xff_0000, 0xff00, 0xff, 0xff00_0000, 0x7352_4742]);
    header[27] = 4; // LCS_GM_IMAGES
    let mut dib = Vec::with_capacity(124 + rgba.len());
    dib.extend(header.iter().flat_map(|word| word.to_le_bytes()));
    for row in rgba.rows().rev() {
        for pixel in row {
            let [r, g, b, a] = pixel.0;
            dib.extend_from_slice(&[b, g, r, a]);
        }
    }
    Some(dib)
}

#[cfg(feature = "ui")]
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
        || w.checked_mul(h)?.checked_mul(4)? > MAX_PIXEL_BYTES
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
    let mut png = Vec::new();
    image::ImageEncoder::write_image(
        image::codecs::png::PngEncoder::new(&mut png),
        &rgba,
        w as u32,
        h as u32,
        image::ExtendedColorType::Rgba8,
    )
    .ok()?;
    Some(png)
}

#[cfg(all(windows, feature = "ui"))]
mod win32 {
    use super::*;
    use std::ffi::c_void;
    use std::ptr::{copy_nonoverlapping, null_mut};

    const CF_DIB: u32 = 8;
    const CF_UNICODETEXT: u32 = 13;
    const CF_HDROP: u32 = 15;
    const CF_DIBV5: u32 = 17;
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
        fn GlobalFree(mem: *mut c_void) -> *mut c_void;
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
        /// Other programs look at a new copy at the same time, so it can be busy for a moment.
        fn open() -> Option<Self> {
            for attempt in 0..6 {
                if attempt > 0 {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                // SAFETY: null HWND associates with current task.
                if unsafe { OpenClipboard(null_mut()) } != 0 {
                    return Some(Self);
                }
            }
            None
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

    /// What `read` makes of the clipboard data in `format`. Needs the clipboard open.
    fn with_data<T>(format: u32, read: impl FnOnce(&[u8]) -> T) -> Option<T> {
        // SAFETY: the clipboard owns the memory, which stays valid until it closes.
        unsafe {
            if format == 0 || IsClipboardFormatAvailable(format) == 0 {
                return None;
            }
            let hmem = GetClipboardData(format);
            if hmem.is_null() {
                return None;
            }
            let len = GlobalSize(hmem);
            let ptr = GlobalLock(hmem) as *const u8;
            if ptr.is_null() {
                return None;
            }
            let out = read(std::slice::from_raw_parts(ptr, len));
            let _ = GlobalUnlock(hmem);
            Some(out)
        }
    }

    /// How many files were copied in Explorer, and the first one.
    fn copied_paths() -> Option<(usize, PathBuf)> {
        // SAFETY: the clipboard is open and the buffer has the size given with it.
        unsafe {
            if IsClipboardFormatAvailable(CF_HDROP) == 0 {
                return None;
            }
            let hdrop = GetClipboardData(CF_HDROP);
            if hdrop.is_null() {
                return None;
            }
            let count = DragQueryFileW(hdrop, u32::MAX, null_mut(), 0);
            if count == 0 {
                return None;
            }
            let chars = DragQueryFileW(hdrop, 0, null_mut(), 0).min(32_767);
            let mut buf = vec![0u16; chars as usize + 1];
            let got = DragQueryFileW(hdrop, 0, buf.as_mut_ptr(), chars + 1) as usize;
            let path = PathBuf::from(String::from_utf16_lossy(&buf[..got]));
            Some((count as usize, path))
        }
    }

    unsafe fn alloc_global_bytes(data: &[u8]) -> *mut c_void {
        // SAFETY: allocates moveable global block owned by clipboard upon SetClipboardData.
        let hmem = unsafe { GlobalAlloc(GMEM_MOVEABLE, data.len()) };
        if hmem.is_null() {
            return null_mut();
        }
        let dst = unsafe { GlobalLock(hmem) } as *mut u8;
        if dst.is_null() {
            unsafe { GlobalFree(hmem) };
            return null_mut();
        }
        unsafe {
            copy_nonoverlapping(data.as_ptr(), dst, data.len());
            let _ = GlobalUnlock(hmem);
        }
        hmem
    }

    /// Puts every form of one copy on the clipboard at once.
    fn put(forms: &[(u32, Vec<u8>)]) -> bool {
        let Some(_guard) = ClipGuard::open() else {
            return false;
        };
        if unsafe { EmptyClipboard() } == 0 {
            return false;
        }
        let mut any = false;
        for (format, data) in forms {
            // SAFETY: the clipboard is open, and it owns the memory once it takes it.
            unsafe {
                let hmem = alloc_global_bytes(data);
                if hmem.is_null() {
                    continue;
                }
                if SetClipboardData(*format, hmem).is_null() {
                    GlobalFree(hmem);
                } else {
                    any = true;
                }
            }
        }
        any
    }

    /// The messages for what was copied here, in order, as (kind, data).
    pub fn read_rich_bin() -> Vec<(u8, Vec<u8>)> {
        let Some(guard) = ClipGuard::open() else {
            return Vec::new();
        };
        let paths = copied_paths();
        let mut copied = Copied {
            text: with_data(CF_UNICODETEXT, text_from_windows),
            ..Default::default()
        };
        let mut dib = None;
        if paths.is_none() {
            copied.png = with_data(png_format(), <[u8]>::to_vec)
                .filter(|png| png.len() >= 8 && png.starts_with(PNG_SIG));
            if copied.png.is_none() {
                dib = with_data(CF_DIB, |bytes| {
                    (bytes.len() <= MAX_PIXEL_BYTES + 1024).then(|| bytes.to_vec())
                });
            }
        }
        drop(guard);
        // The slow part comes after the clipboard is free for the other programs.
        copied.file = paths.map(|(count, path)| copied_file(count, &path));
        if let Some(dib) = dib {
            copied.too_big = dib.is_none();
            copied.png = dib.and_then(|dib| dib_to_png(&dib));
        }
        messages(copied)
    }

    pub fn apply_rich_bin(item: ClipBin) -> bool {
        let image = |png: Vec<u8>| {
            let bitmap = png_to_dibv5(&png).map(|dib| (CF_DIBV5, dib));
            std::iter::once((png_format(), png)).chain(bitmap)
        };
        let forms: Vec<(u32, Vec<u8>)> = match item {
            ClipBin::Png(png) => image(png).collect(),
            ClipBin::Text(text) => vec![(CF_UNICODETEXT, text_to_windows(&text))],
            ClipBin::TextPng { text, png } => {
                std::iter::once((CF_UNICODETEXT, text_to_windows(&text)))
                    .chain(image(png))
                    .collect()
            }
            ClipBin::Notice(_) => return false,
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
                vec![(CF_HDROP, drop_bytes)]
            }
        };
        put(&forms)
    }
}

#[cfg(all(windows, feature = "ui"))]
#[allow(unused_imports)]
pub use win32::{apply_rich_bin, read_rich_bin};

#[cfg(any(test, target_os = "linux"))]
#[path = "linux_clipboard.rs"]
mod linux;
#[cfg(target_os = "linux")]
#[allow(unused_imports)]
pub use linux::{apply_rich_bin, read_rich_bin, sequence, write_text};

#[cfg(not(any(windows, target_os = "linux")))]
pub fn read_rich_bin() -> Vec<(u8, Vec<u8>)> {
    Vec::new()
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn apply_rich_bin(_item: ClipBin) -> bool {
    false
}

/// Only Linux needs help with plain text; elsewhere the toolkit writes it.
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

    fn png(size: usize) -> Vec<u8> {
        let mut png = PNG_SIG.to_vec();
        png.resize(size, 7);
        png
    }

    #[test]
    fn text_both_forms_and_notices_have_limits_and_refuse_garbage() {
        for text in ["a", "ação\n🔊", &"x".repeat(MAX_PAYLOAD_BYTES)] {
            let raw = encode_text(text).unwrap();
            assert_eq!(decode(&raw), Some(ClipBin::Text(text.to_owned())));
        }
        assert!(encode_text("").is_none() && encode_text("a\0b").is_none());
        assert!(encode_text(&"x".repeat(MAX_PAYLOAD_BYTES + 1)).is_none());
        let mut long = vec![b'x'; MAX_PAYLOAD_BYTES + 2];
        long[0] = SUB_TEXT;
        for bad in [
            &[SUB_TEXT][..],
            &[SUB_TEXT, 0],
            &[SUB_TEXT, b'a', 0, b'b'],
            &[SUB_TEXT, 0xff],
            &long,
        ] {
            assert!(!is_valid_wire(bad));
        }

        let both = encode_text_png("célula", &png(20)).unwrap();
        assert_eq!(both[..5], [SUB_TEXT_PNG, 0, 0, 0, 7]);
        assert_eq!(
            decode(&both),
            Some(ClipBin::TextPng {
                text: "célula".to_owned(),
                png: png(20),
            })
        );
        let room = MAX_CLIP_BIN - 5 - 1000;
        let full = encode_text_png(&"x".repeat(1000), &png(room)).unwrap();
        assert!(full.len() == MAX_CLIP_BIN && is_valid_wire(&full));
        assert!(encode_text_png(&"x".repeat(1000), &png(room + 1)).is_none());
        assert!(encode_text_png("", &png(20)).is_none());
        assert!(encode_text_png("a", b"not a png at all").is_none());
        for bad in [
            &[SUB_TEXT_PNG][..],
            &[SUB_TEXT_PNG, 0, 0, 0],
            &[SUB_TEXT_PNG, 0, 0, 0, 1],
            &[SUB_TEXT_PNG, 0, 0, 0, 1, b'a'],
            &[SUB_TEXT_PNG, 0xff, 0xff, 0xff, 0xff, b'a'],
            &[&[SUB_TEXT_PNG, 0, 0, 0, 0][..], &png(20)].concat(),
            &[&[SUB_TEXT_PNG, 0, 0, 0, 1, 0][..], &png(20)].concat(),
            &[&[SUB_TEXT_PNG, 0, 0, 0, 2, b'a'][..], &png(20)].concat(),
            &both[..both.len() - 13],
        ] {
            assert!(!is_valid_wire(bad));
        }

        for code in 0..=u8::MAX {
            assert_eq!(decode(&[SUB_NOTICE, code]), Some(ClipBin::Notice(code)));
        }
        assert!(!is_valid_wire(&[SUB_NOTICE]) && !is_valid_wire(&[SUB_NOTICE, 1, 2]));
        assert_eq!(notice(&[SUB_NOTICE, TOO_BIG]), Some(Notice::TooBig));
        assert_eq!(notice(&[SUB_NOTICE, ONE_FILE]), Some(Notice::OneFile));
        assert!(notice(&[SUB_NOTICE, NEWER]).is_none() && notice(&[SUB_NOTICE, 3]).is_none());
        assert!(!is_valid_wire(&[6, 1]) && !is_valid_wire(&[0, 1]));
    }

    #[test]
    fn an_older_version_gets_the_nearest_form_it_knows() {
        let image = Outgoing::Send(KIND_BIN, encode_png(&png(20)).unwrap());
        let short = |text: &str| Outgoing::Send(KIND_TEXT, text.into());
        let both = |text: &str| encode_text_png(text, &png(20)).unwrap();
        let limit = "é".repeat(SHORT_TEXT / 2);
        let long = format!("{limit}x");

        for text in [
            "A1\tB1",
            "nota: ver https://a.com",
            "a:b",
            "3/4",
            "/",
            &limit,
        ] {
            assert_eq!(for_peer(both(text), false), short(text));
        }
        for link in [
            "https://a.com/x.png?y=1",
            " file:///C:/a%20b.png\n",
            "data:image/png;base64,AAAA",
            "/Users/ana/minha foto.png",
            "~/foto.png",
            "C:\\fotos\\minha foto.png",
            "\\\\servidor\\foto.png",
            &long,
        ] {
            assert_eq!(for_peer(both(link), false), image, "{link:.40}");
        }
        assert_eq!(
            for_peer(encode_text(&long).unwrap(), false),
            Outgoing::Outdated
        );
        for code in [NEWER, TOO_BIG, ONE_FILE] {
            let raw = vec![SUB_NOTICE, code];
            assert_eq!(for_peer(raw.clone(), false), Outgoing::Skip);
            assert_eq!(for_peer(raw.clone(), true), Outgoing::Send(KIND_BIN, raw));
        }
        for raw in [both("A1"), both(&long), encode_text(&long).unwrap()] {
            assert_eq!(for_peer(raw.clone(), true), Outgoing::Send(KIND_BIN, raw));
        }
        for newer in [false, true] {
            assert_eq!(for_peer(encode_text(&limit).unwrap(), newer), short(&limit));
            for raw in [encode_png(&png(20)), encode_file("a.txt", b"a")] {
                let raw = raw.unwrap();
                assert_eq!(for_peer(raw.clone(), newer), Outgoing::Send(KIND_BIN, raw));
            }
        }
    }

    #[test]
    fn a_copy_becomes_the_right_messages() {
        let warn = |code| (KIND_BIN, vec![SUB_NOTICE, code]);
        let some = |text: &str| Some(text.to_owned());
        let huge = "x".repeat(MAX_PAYLOAD_BYTES + 1);
        let long = "x".repeat(SHORT_TEXT + 1);
        let sent = |file, text, png, too_big| {
            messages(Copied {
                file,
                text,
                png,
                too_big,
            })
        };
        let file = encode_file("a.txt", b"a").unwrap();
        let icon = Some(png(20));
        assert_eq!(
            sent(Some(Ok(file.clone())), some("a.txt"), icon.clone(), false),
            [(KIND_BIN, file)]
        );
        assert_eq!(
            sent(Some(Err(TOO_BIG)), some("a.txt"), icon.clone(), false),
            [warn(TOO_BIG), (KIND_TEXT, b"a.txt".to_vec())]
        );
        assert_eq!(
            sent(Some(Err(ONE_FILE)), None, icon.clone(), false),
            [warn(ONE_FILE)]
        );
        assert_eq!(
            sent(None, some("A1"), icon.clone(), false),
            [(KIND_BIN, encode_text_png("A1", &png(20)).unwrap())]
        );
        assert_eq!(
            sent(None, None, icon.clone(), false),
            [(KIND_BIN, encode_png(&png(20)).unwrap())]
        );
        assert_eq!(
            sent(None, some("A1"), None, false),
            [(KIND_TEXT, b"A1".to_vec())]
        );
        assert_eq!(
            sent(None, some(&long), None, false),
            [(KIND_BIN, encode_text(&long).unwrap())]
        );
        assert_eq!(sent(None, Some(huge.clone()), None, false), [warn(TOO_BIG)]);
        assert_eq!(
            sent(None, Some(huge), icon, false),
            [warn(TOO_BIG), (KIND_BIN, encode_png(&png(20)).unwrap())]
        );
        // The image that does not fit stays behind without a word when there is text.
        let big = || Some(png(MAX_PAYLOAD_BYTES + 1));
        for (image, too_big) in [(big(), false), (None, true)] {
            assert_eq!(
                sent(None, some("A1"), image.clone(), too_big),
                [(KIND_TEXT, b"A1".to_vec())]
            );
            assert_eq!(sent(None, None, image, too_big), [warn(TOO_BIG)]);
        }
        let half = "x".repeat(MAX_CLIP_BIN / 2);
        assert_eq!(
            sent(None, some(&half), Some(png(MAX_CLIP_BIN / 2)), false),
            [(KIND_BIN, encode_text(&half).unwrap())]
        );
        assert!(sent(None, some(""), None, false).is_empty());
        assert!(sent(None, None, None, false).is_empty());
    }

    #[test]
    fn only_one_regular_file_of_the_right_size_is_copied() {
        let dir = std::env::temp_dir().join(format!("stream-clip-file-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (small, big) = (dir.join("nota.txt"), dir.join("filme.bin"));
        std::fs::write(&small, b"ola").unwrap();
        std::fs::File::create(&big)
            .and_then(|file| file.set_len(MAX_PAYLOAD_BYTES as u64 + 1))
            .unwrap();
        assert_eq!(
            copied_file(1, &small).ok().as_deref().and_then(decode),
            Some(ClipBin::File {
                name: "nota.txt".to_owned(),
                data: b"ola".to_vec(),
            })
        );
        assert_eq!(copied_file(2, &small), Err(ONE_FILE));
        assert_eq!(copied_file(1, &big), Err(TOO_BIG));
        assert_eq!(copied_file(2, &big), Err(ONE_FILE));
        assert_eq!(copied_file(1, &dir), Err(ONE_FILE));
        assert_eq!(copied_file(1, &dir.join("sumiu.txt")), Err(ONE_FILE));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn windows_text_changes_only_the_line_breaks() {
        let wide = text_to_windows("ação\n🔊\r\nfim");
        assert_eq!(wide[wide.len() - 2..], [0, 0]);
        assert_eq!(text_from_windows(&wide), "ação\n🔊\nfim");
        assert_eq!(
            text_from_windows(&[wide.clone(), text_to_windows("lixo")].concat()),
            "ação\n🔊\nfim"
        );
        assert_eq!(text_from_windows(&[]), "");
        assert_eq!(text_from_windows(&[0x00, 0xd8, b'a', 0]), "\u{fffd}a");
        let breaks = text_to_windows(&"\n".repeat(MAX_PAYLOAD_BYTES + 5));
        assert_eq!(text_from_windows(&breaks).len(), MAX_PAYLOAD_BYTES + 1);
    }

    #[cfg(feature = "ui")]
    #[test]
    fn images_become_bitmaps_and_back() {
        let image = image::RgbaImage::from_fn(3, 2, |x, y| {
            image::Rgba([
                x as u8 * 40,
                y as u8 * 90,
                200,
                if x == 1 { 128 } else { 255 },
            ])
        });
        let encode = |image: &image::RgbaImage| {
            let mut png = Vec::new();
            image
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .unwrap();
            png
        };
        let dib = png_to_dibv5(&encode(&image)).unwrap();
        assert_eq!(dib.len(), 124 + 3 * 2 * 4);
        assert_eq!(dib[..4], 124u32.to_le_bytes());
        assert_eq!(dib[12..20], [1, 0, 32, 0, 0, 0, 0, 0]);
        assert_eq!(&dib[56..60], b"BGRs");
        assert_eq!(dib[108], 4);
        assert_eq!(dib[124..128], [200, 90, 0, 255], "the last row comes first");
        let back = dib_to_png(&dib).unwrap();
        assert_eq!(image::load_from_memory(&back).unwrap().into_rgba8(), image);

        assert!(png_to_dibv5(&png(200)).is_none() && dib_to_png(&dib[..130]).is_none());
        // The width and height it claims need more memory than the limit.
        let mut bomb = encode(&image);
        bomb[16..24].copy_from_slice(&[0, 0, 0x80, 0, 0, 0, 0x80, 0]);
        assert!(png_to_dibv5(&bomb).is_none());

        // A copy of the whole screen has no transparency and used to be over the limit.
        let (width, height) = (1920usize, 1080usize);
        let mut screen = vec![0u8; 40 + width * height * 4];
        screen[..4].copy_from_slice(&40u32.to_le_bytes());
        screen[4..8].copy_from_slice(&(width as u32).to_le_bytes());
        screen[8..12].copy_from_slice(&(height as u32).to_le_bytes());
        screen[12..16].copy_from_slice(&[1, 0, 32, 0]);
        let shot = dib_to_png(&screen).unwrap();
        assert!(shot.len() < MAX_PAYLOAD_BYTES);
        let shot = image::load_from_memory(&shot).unwrap().into_rgba8();
        assert_eq!(shot.get_pixel(9, 9).0, [0, 0, 0, 255]);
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
