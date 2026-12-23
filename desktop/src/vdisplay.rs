//! Dynamic virtual display creation on Windows via SudoVDA (primary) or ParsecVDD (fallback).
//! Self-contained so both `stream` and `launcher` binaries can include it without `mod display`.
use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    ffi::c_void,
    mem::size_of,
    ptr::{addr_of, null, null_mut},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Devices::{
            DeviceAndDriverInstallation::{
                DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, HDEVINFO, SP_DEVICE_INTERFACE_DATA,
                SP_DEVICE_INTERFACE_DETAIL_DATA_W, SetupDiDestroyDeviceInfoList,
                SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
                SetupDiGetDeviceInterfaceDetailW,
            },
            Display::{
                DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_MODE_INFO,
                DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
                DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QDC_ALL_PATHS,
                QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig, SDC_ALLOW_CHANGES, SDC_APPLY,
                SDC_USE_SUPPLIED_DISPLAY_CONFIG, SetDisplayConfig,
            },
        },
        Foundation::{
            CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE, LUID,
        },
        Graphics::Gdi::{
            CDS_UPDATEREGISTRY, ChangeDisplaySettingsExW, DEVMODEW, DISP_CHANGE_SUCCESSFUL,
            DISPLAY_DEVICE_ATTACHED_TO_DESKTOP, DISPLAY_DEVICEW, DISPLAYCONFIG_PATH_ACTIVE,
            DISPLAYCONFIG_PATH_MODE_IDX_INVALID, DM_DISPLAYFREQUENCY, DM_PELSHEIGHT, DM_PELSWIDTH,
            ENUM_CURRENT_SETTINGS, EnumDisplayDevicesW, EnumDisplaySettingsExW,
        },
        Storage::FileSystem::{
            CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_NO_BUFFERING, FILE_FLAG_OVERLAPPED,
            FILE_FLAG_WRITE_THROUGH, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
        },
        System::{
            IO::{DeviceIoControl, GetOverlappedResultEx, OVERLAPPED},
            Threading::CreateEventW,
        },
    },
    core::GUID,
};

// SudoVDA (SudoMaker Virtual Display Adapter, used by Apollo).
// {e5bcc234-1e0c-418a-a0d4-ef8b7501414d}
const SUVDA_INTERFACE_GUID: GUID = GUID::from_u128(0xe5bcc234_1e0c_418a_a0d4_ef8b7501414d);
const IOCTL_ADD_VIRTUAL_DISPLAY: u32 = 0x0022_2000;
const IOCTL_REMOVE_VIRTUAL_DISPLAY: u32 = 0x0022_2004;
const IOCTL_SET_RENDER_ADAPTER: u32 = 0x0022_2008;
const IOCTL_GET_WATCHDOG: u32 = 0x0022_200C;
const IOCTL_DRIVER_PING: u32 = 0x0022_2220;
const IOCTL_GET_PROTOCOL_VERSION: u32 = 0x0022_23FC;

// Parsec Virtual Display Adapter fallback (nomi-san/parsec-vdd).
// {00b41627-04c4-429e-a26e-0265cf50c8fa}
const PARSEC_INTERFACE_GUID: GUID = GUID::from_u128(0x00b41627_04c4_429e_a26e_0265cf50c8fa);
const VDD_IOCTL_ADD: u32 = 0x0022_e004;
const VDD_IOCTL_REMOVE: u32 = 0x0022_a008;
const VDD_IOCTL_UPDATE: u32 = 0x0022_a00c;
const VDD_IOCTL_SET_RENDER_ADAPTER: u32 = 0x0022_a014;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct SuvdaProtocolVersion {
    major: u8,
    minor: u8,
    incremental: u8,
    test_build: u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VirtualDisplayAddParams {
    width: u32,
    height: u32,
    refresh_rate: u32,
    monitor_guid: GUID,
    device_name: [u8; 14],
    serial_number: [u8; 14],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VirtualDisplayRemoveParams {
    monitor_guid: GUID,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct VirtualDisplayAddOut {
    adapter_luid: LUID,
    target_id: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VirtualDisplaySetRenderAdapterParams {
    adapter_luid: LUID,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct VirtualDisplayGetWatchdogOut {
    timeout: u32,
    countdown: u32,
}

#[derive(Clone, Copy)]
struct RawHandle(HANDLE);
// SAFETY: Win32 device handles are safe to share across threads for DeviceIoControl calls.
unsafe impl Send for RawHandle {}
unsafe impl Sync for RawHandle {}

impl RawHandle {
    fn close(self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            // SAFETY: caller owns the unique handle after ping thread joins.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

fn wide_to_string(slice: &[u16]) -> String {
    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    String::from_utf16_lossy(&slice[..end])
}

fn string_to_wide_fixed(s: &str) -> [u16; 32] {
    let mut out = [0u16; 32];
    for (dst, src) in out.iter_mut().take(31).zip(s.encode_utf16()) {
        *dst = src;
    }
    out
}

fn open_device_interface(guid: &GUID, overlapped: bool) -> Option<RawHandle> {
    // SAFETY: Standard SetupAPI enumeration with sized structs and checked return values.
    unsafe {
        let set: HDEVINFO = SetupDiGetClassDevsW(
            guid,
            null(),
            null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        );
        if set == -1isize || set == 0 {
            return None;
        }
        let mut found = None;
        let mut iface = SP_DEVICE_INTERFACE_DATA {
            cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
            ..Default::default()
        };
        let mut index = 0u32;
        while SetupDiEnumDeviceInterfaces(set, null(), guid, index, &mut iface) != 0 {
            index += 1;
            let mut required = 0u32;
            SetupDiGetDeviceInterfaceDetailW(set, &iface, null_mut(), 0, &mut required, null_mut());
            if required < size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32 {
                continue;
            }
            let mut buf = vec![0u8; required as usize];
            let detail = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
            (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(
                set,
                &iface,
                detail,
                required,
                &mut required,
                null_mut(),
            ) != 0
            {
                let path = addr_of!((*detail).DevicePath) as *const u16;
                let flags = FILE_ATTRIBUTE_NORMAL
                    | FILE_FLAG_NO_BUFFERING
                    | FILE_FLAG_WRITE_THROUGH
                    | if overlapped { FILE_FLAG_OVERLAPPED } else { 0 };
                let handle = CreateFileW(
                    path,
                    GENERIC_READ | GENERIC_WRITE,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    null(),
                    OPEN_EXISTING,
                    flags,
                    null_mut(),
                );
                if !handle.is_null() && handle != INVALID_HANDLE_VALUE {
                    found = Some(RawHandle(handle));
                    break;
                }
            }
        }
        SetupDiDestroyDeviceInfoList(set);
        found
    }
}

fn sudovda_ioctl(
    handle: RawHandle,
    code: u32,
    input: *const c_void,
    in_len: u32,
    output: *mut c_void,
    out_len: u32,
) -> Result<()> {
    let mut returned = 0u32;
    // SAFETY: handle is opened synchronously without FILE_FLAG_OVERLAPPED; buffers match sizes.
    let ok = unsafe {
        DeviceIoControl(
            handle.0,
            code,
            input,
            in_len,
            output,
            out_len,
            &mut returned,
            null_mut(),
        )
    };
    ensure!(
        ok != 0,
        "SudoVDA DeviceIoControl 0x{code:08x} failed: {}",
        std::io::Error::last_os_error()
    );
    Ok(())
}

fn sudovda_compatible(handle: RawHandle) -> bool {
    let mut ver = SuvdaProtocolVersion::default();
    if sudovda_ioctl(
        handle,
        IOCTL_GET_PROTOCOL_VERSION,
        null(),
        0,
        (&mut ver as *mut SuvdaProtocolVersion).cast(),
        size_of::<SuvdaProtocolVersion>() as u32,
    )
    .is_err()
    {
        return false;
    }
    ver.major == 0 && ver.minor >= 2
}

fn parsec_ioctl(handle: RawHandle, code: u32, data: &[u8]) -> Result<u32> {
    let mut in_buf = [0u8; 32];
    let n = data.len().min(in_buf.len());
    in_buf[..n].copy_from_slice(&data[..n]);
    let mut out_val = 0u32;
    let mut transferred = 0u32;
    // SAFETY: Overlapped event is created and closed in this scope.
    unsafe {
        let ev = CreateEventW(null(), 1, 0, null());
        ensure!(!ev.is_null(), "CreateEventW falhou para ParsecVDD");
        let mut ov = OVERLAPPED {
            hEvent: ev,
            ..Default::default()
        };
        let _ = DeviceIoControl(
            handle.0,
            code,
            in_buf.as_ptr().cast(),
            in_buf.len() as u32,
            (&mut out_val as *mut u32).cast(),
            size_of::<u32>() as u32,
            null_mut(),
            &mut ov,
        );
        let ok = GetOverlappedResultEx(handle.0, &ov, &mut transferred, 5000, 0);
        let err = std::io::Error::last_os_error();
        CloseHandle(ev);
        ensure!(
            ok != 0,
            "ParsecVDD DeviceIoControl 0x{code:08x} failed: {err}"
        );
    }
    Ok(out_val)
}

pub fn driver_name() -> Option<&'static str> {
    if let Some(h) = open_device_interface(&SUVDA_INTERFACE_GUID, false) {
        let ok = sudovda_compatible(h);
        h.close();
        if ok {
            return Some("SudoVDA");
        }
    }
    if let Some(h) = open_device_interface(&PARSEC_INTERFACE_GUID, true) {
        h.close();
        return Some("ParsecVDD");
    }
    None
}

pub fn driver_available() -> bool {
    driver_name().is_some()
}

/// Deterministic per-client monitor GUID + 13-char ASCII serial so Windows preserves layout
/// per client without colliding with Apollo's GUIDs.
pub fn derive_monitor_guid(peer_key: &[u8; 32]) -> (GUID, [u8; 14]) {
    let mut hasher = Sha256::new();
    hasher.update(b"stream-sudovda-v1:");
    hasher.update(peer_key);
    let digest = hasher.finalize();
    let d1 = u32::from_le_bytes([digest[0], digest[1], digest[2], digest[3]]);
    let d2 = u16::from_le_bytes([digest[4], digest[5]]);
    let d3 = (u16::from_le_bytes([digest[6], digest[7]]) & 0x0fff) | 0x4000;
    let mut d4 = [0u8; 8];
    d4.copy_from_slice(&digest[8..16]);
    d4[0] = (d4[0] & 0x3f) | 0x80;
    let guid = GUID {
        data1: d1,
        data2: d2,
        data3: d3,
        data4: d4,
    };

    let mut serial = [0u8; 14];
    let hex = format!(
        "{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6]
    );
    serial[..13].copy_from_slice(&hex.as_bytes()[..13]);
    (guid, serial)
}

/// Paths between desktops and monitors, with the modes they use.
fn query_paths(which: u32) -> Option<(Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>)> {
    let (mut path_count, mut mode_count) = (0u32, 0u32);
    // SAFETY: Standard QueryDisplayConfig sequence with freshly sized vectors.
    unsafe {
        if GetDisplayConfigBufferSizes(which, &mut path_count, &mut mode_count) != 0
            || path_count == 0
        {
            return None;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
        if QueryDisplayConfig(
            which,
            &mut path_count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            null_mut(),
        ) != 0
        {
            return None;
        }
        paths.truncate(path_count as usize);
        modes.truncate(mode_count as usize);
        Some((paths, modes))
    }
}

/// Adapter and number of one end of a path.
type End = (i32, u32, u32);
fn source_of(path: &DISPLAYCONFIG_PATH_INFO) -> End {
    let end = &path.sourceInfo;
    (end.adapterId.HighPart, end.adapterId.LowPart, end.id)
}
fn target_of(path: &DISPLAYCONFIG_PATH_INFO) -> End {
    let end = &path.targetInfo;
    target_end(end.adapterId, end.id)
}
/// Windows uses the high byte of the number while a monitor mirrors another one.
fn target_end(adapter: LUID, id: u32) -> End {
    (adapter.HighPart, adapter.LowPart, id & 0x00ff_ffff)
}

/// Active paths of `ours` that share no desktop with another monitor, and the other active ones.
fn split_active(
    paths: &[DISPLAYCONFIG_PATH_INFO],
    ours: impl Fn(End) -> bool,
) -> (Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_PATH_INFO>) {
    let (mut mine, others): (Vec<_>, Vec<_>) = paths
        .iter()
        .filter(|path| path.flags & DISPLAYCONFIG_PATH_ACTIVE != 0)
        .partition(|path| ours(target_of(path)));
    mine.retain(|path| {
        others
            .iter()
            .all(|other| source_of(other) != source_of(path))
    });
    (mine, others)
}

/// Monitors plugged in, whether they are on or off.
fn plugged_targets() -> BTreeSet<End> {
    query_paths(QDC_ALL_PATHS)
        .map(|(paths, _)| paths)
        .unwrap_or_default()
        .iter()
        .filter(|path| path.targetInfo.targetAvailable != 0)
        .map(target_of)
        .collect()
}

/// The active paths plus one for `ours`, on a desktop nobody uses. `None` when it already has its
/// own or is not plugged in yet.
fn with_target_on(
    paths: &[DISPLAYCONFIG_PATH_INFO],
    ours: impl Fn(End) -> bool,
) -> Option<Vec<DISPLAYCONFIG_PATH_INFO>> {
    let (mine, mut on) = split_active(paths, &ours);
    if !mine.is_empty() {
        return None;
    }
    let mut added = *paths.iter().find(|path| {
        path.targetInfo.targetAvailable != 0
            && ours(target_of(path))
            && on.iter().all(|other| source_of(other) != source_of(path))
    })?;
    added.flags |= DISPLAYCONFIG_PATH_ACTIVE;
    added.sourceInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
    added.targetInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
    on.push(added);
    Some(on)
}

/// Windows remembers the arrangement of each set of monitors, and in this one ours may be off or
/// mirroring another. The others stay as they are and nothing is saved.
fn turn_on(ours: impl Fn(End) -> bool) {
    let Some((paths, modes)) = query_paths(QDC_ALL_PATHS) else {
        return;
    };
    let Some(on) = with_target_on(&paths, ours) else {
        return;
    };
    // SAFETY: the counts are the lengths of the two buffers.
    let status = unsafe {
        SetDisplayConfig(
            on.len() as u32,
            on.as_ptr(),
            modes.len() as u32,
            modes.as_ptr(),
            SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES,
        )
    };
    eprintln!("virtual_display_turned_on status={status}");
}

/// Waits for Windows to turn the new monitor on, and turns it on when Windows does not.
fn wait_for_name(find: impl Fn() -> Option<String>, ours: impl Fn(End) -> bool) -> Option<String> {
    let start = Instant::now();
    let mut next = Duration::from_millis(500);
    while start.elapsed() < Duration::from_millis(3000) {
        if let Some(name) = find() {
            return Some(name);
        }
        if start.elapsed() >= next {
            turn_on(&ours);
            next = start.elapsed() + Duration::from_millis(700);
        }
        thread::sleep(Duration::from_millis(50));
    }
    None
}

fn get_added_display_name(ours: impl Fn(End) -> bool) -> Option<String> {
    let (paths, _) = query_paths(QDC_ONLY_ACTIVE_PATHS)?;
    for path in split_active(&paths, ours).0 {
        let mut source_name = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
        source_name.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
        source_name.header.size = size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
        source_name.header.adapterId = path.sourceInfo.adapterId;
        source_name.header.id = path.sourceInfo.id;
        // SAFETY: the header holds the type and the size of the whole structure.
        if unsafe { DisplayConfigGetDeviceInfo(&mut source_name.header) } == 0 {
            let name = wide_to_string(&source_name.viewGdiDeviceName);
            if !name.is_empty() {
                return Some(name);
            }
        }
    }
    None
}

fn attached_display_names() -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for i in 0..64u32 {
        let mut d = DISPLAY_DEVICEW {
            cb: size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        // SAFETY: structure initialized with ABI size.
        if unsafe { EnumDisplayDevicesW(null(), i, &mut d, 0) } == 0 {
            break;
        }
        if d.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP != 0 {
            names.insert(wide_to_string(&d.DeviceName));
        }
    }
    names
}

/// Size and refresh rate in use on the monitor.
fn active_mode(device_name: &[u16]) -> Option<DEVMODEW> {
    let mut dm = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    // SAFETY: the name is NUL terminated and the structure carries its size.
    let found =
        unsafe { EnumDisplaySettingsExW(device_name.as_ptr(), ENUM_CURRENT_SETTINGS, &mut dm, 0) };
    (found != 0).then_some(dm)
}

/// Windows reports rates such as 59 Hz for a 60 Hz mode.
fn mode_matches(actual: (u32, u32, u32), wanted: (u32, u32, u32)) -> bool {
    actual.0 == wanted.0 && actual.1 == wanted.1 && actual.2.abs_diff(wanted.2) <= 1
}

/// Returns true only when the monitor ends up in the requested mode.
fn apply_display_mode_best_effort(device_name: &str, width: u32, height: u32, fps: u32) -> bool {
    let wide = string_to_wide_fixed(device_name);
    let wanted = (width, height, fps);
    let Some(mut dm) = active_mode(&wide) else {
        eprintln!("virtual_display_mode_warn: {device_name} sem modo ativo");
        return false;
    };
    if (dm.dmPelsWidth, dm.dmPelsHeight, dm.dmDisplayFrequency) != wanted {
        dm.dmPelsWidth = width;
        dm.dmPelsHeight = height;
        dm.dmDisplayFrequency = fps;
        dm.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY;
        // SAFETY: updates the mode of the virtual monitor we just created.
        let status = unsafe {
            ChangeDisplaySettingsExW(wide.as_ptr(), &dm, null_mut(), CDS_UPDATEREGISTRY, null())
        };
        if status != DISP_CHANGE_SUCCESSFUL {
            eprintln!(
                "virtual_display_mode_warn: {device_name} {width}x{height}@{fps} status={status}"
            );
        }
    }
    let actual = active_mode(&wide).map(|m| (m.dmPelsWidth, m.dmPelsHeight, m.dmDisplayFrequency));
    let matched = actual.is_some_and(|actual| mode_matches(actual, wanted));
    if !matched {
        let (w, h, hz) = actual.unwrap_or_default();
        eprintln!(
            "virtual_display_mode_mismatch: {device_name} modo_real={w}x{h}@{hz} pedido={width}x{height}@{fps}"
        );
    }
    matched
}

fn sleep_interruptible(stop: &AtomicBool, total: Duration) {
    let step = Duration::from_millis(50);
    let deadline = Instant::now() + total;
    while !stop.load(Relaxed) {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        thread::sleep((deadline - now).min(step));
    }
}

enum Backend {
    SudoVda { handle: RawHandle, guid: GUID },
    ParsecVdd { handle: RawHandle, index: u32 },
}

pub struct VirtualDisplayGuard {
    device_name: String,
    matched: bool,
    backend: Option<Backend>,
    stop: Arc<AtomicBool>,
    ping_thread: Option<JoinHandle<()>>,
}

impl VirtualDisplayGuard {
    pub fn device_name(&self) -> &str {
        &self.device_name
    }

    /// The monitor is really in the size and rate that were asked for.
    pub fn matched_mode(&self) -> bool {
        self.matched
    }

    pub fn backend_name(&self) -> &'static str {
        match self.backend {
            Some(Backend::SudoVda { .. }) => "SudoVDA",
            Some(Backend::ParsecVdd { .. }) => "ParsecVDD",
            None => "unknown",
        }
    }
}

impl Drop for VirtualDisplayGuard {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(t) = self.ping_thread.take() {
            let _ = t.join();
        }
        if let Some(backend) = self.backend.take() {
            match backend {
                Backend::SudoVda { handle, guid } => {
                    let params = VirtualDisplayRemoveParams { monitor_guid: guid };
                    let _ = sudovda_ioctl(
                        handle,
                        IOCTL_REMOVE_VIRTUAL_DISPLAY,
                        (&params as *const VirtualDisplayRemoveParams).cast(),
                        size_of::<VirtualDisplayRemoveParams>() as u32,
                        null_mut(),
                        0,
                    );
                    handle.close();
                }
                Backend::ParsecVdd { handle, index } => {
                    let idx_be = ((index as u16) & 0xff) << 8 | (((index as u16) >> 8) & 0xff);
                    let _ = parsec_ioctl(handle, VDD_IOCTL_REMOVE, &idx_be.to_ne_bytes());
                    let _ = parsec_ioctl(handle, VDD_IOCTL_UPDATE, &[]);
                    handle.close();
                }
            }
        }
    }
}

fn create_sudovda(
    width: u32,
    height: u32,
    fps: u32,
    peer_key: &[u8; 32],
    render_luid: Option<(i32, u32)>,
) -> Result<VirtualDisplayGuard> {
    let handle = open_device_interface(&SUVDA_INTERFACE_GUID, false)
        .context("SudoVDA não está disponível")?;
    if !sudovda_compatible(handle) {
        handle.close();
        bail!("versão de protocolo do SudoVDA incompatível");
    }
    if let Some((high, low)) = render_luid {
        let p = VirtualDisplaySetRenderAdapterParams {
            adapter_luid: LUID {
                LowPart: low,
                HighPart: high,
            },
        };
        let _ = sudovda_ioctl(
            handle,
            IOCTL_SET_RENDER_ADAPTER,
            (&p as *const VirtualDisplaySetRenderAdapterParams).cast(),
            size_of::<VirtualDisplaySetRenderAdapterParams>() as u32,
            null_mut(),
            0,
        );
    }
    let mut wd = VirtualDisplayGetWatchdogOut::default();
    let timeout_secs = if sudovda_ioctl(
        handle,
        IOCTL_GET_WATCHDOG,
        null(),
        0,
        (&mut wd as *mut VirtualDisplayGetWatchdogOut).cast(),
        size_of::<VirtualDisplayGetWatchdogOut>() as u32,
    )
    .is_ok()
    {
        wd.timeout
    } else {
        3
    };
    let _ = sudovda_ioctl(handle, IOCTL_DRIVER_PING, null(), 0, null_mut(), 0);
    let stop = Arc::new(AtomicBool::new(false));
    let ping_thread = if timeout_secs > 0 {
        let interval = Duration::from_millis((u64::from(timeout_secs) * 1000 / 3).max(250));
        let stop_bg = stop.clone();
        Some(
            thread::Builder::new()
                .name("sudovda-ping".into())
                .spawn(move || {
                    while !stop_bg.load(Relaxed) {
                        let _ = sudovda_ioctl(handle, IOCTL_DRIVER_PING, null(), 0, null_mut(), 0);
                        sleep_interruptible(&stop_bg, interval);
                    }
                })?,
        )
    } else {
        None
    };

    let (guid, serial) = derive_monitor_guid(peer_key);
    let mut dev_name = [0u8; 14];
    dev_name[..6].copy_from_slice(b"Stream");
    let params = VirtualDisplayAddParams {
        width,
        height,
        // SudoVDA expects refresh rate in millihertz (matching Apollo src/process.cpp).
        refresh_rate: fps.saturating_mul(1000),
        monitor_guid: guid,
        device_name: dev_name,
        serial_number: serial,
    };
    let mut out = VirtualDisplayAddOut::default();
    if let Err(err) = sudovda_ioctl(
        handle,
        IOCTL_ADD_VIRTUAL_DISPLAY,
        (&params as *const VirtualDisplayAddParams).cast(),
        size_of::<VirtualDisplayAddParams>() as u32,
        (&mut out as *mut VirtualDisplayAddOut).cast(),
        size_of::<VirtualDisplayAddOut>() as u32,
    ) {
        stop.store(true, Relaxed);
        if let Some(t) = ping_thread {
            let _ = t.join();
        }
        handle.close();
        return Err(err).context("falha ao criar monitor virtual no SudoVDA");
    }

    let added = target_end(out.adapter_luid, out.target_id);
    let found = wait_for_name(
        || get_added_display_name(|target| target == added),
        |target| target == added,
    );
    let Some(device_name) = found else {
        stop.store(true, Relaxed);
        if let Some(t) = ping_thread {
            let _ = t.join();
        }
        let rm = VirtualDisplayRemoveParams { monitor_guid: guid };
        let _ = sudovda_ioctl(
            handle,
            IOCTL_REMOVE_VIRTUAL_DISPLAY,
            (&rm as *const VirtualDisplayRemoveParams).cast(),
            size_of::<VirtualDisplayRemoveParams>() as u32,
            null_mut(),
            0,
        );
        handle.close();
        bail!(
            "SudoVDA criou target_id={} mas o Windows não expôs o nome do monitor",
            out.target_id
        );
    };

    let matched = apply_display_mode_best_effort(&device_name, width, height, fps);
    Ok(VirtualDisplayGuard {
        device_name,
        matched,
        backend: Some(Backend::SudoVda { handle, guid }),
        stop,
        ping_thread,
    })
}

fn create_parsec(
    width: u32,
    height: u32,
    fps: u32,
    render_luid: Option<(i32, u32)>,
) -> Result<VirtualDisplayGuard> {
    let handle = open_device_interface(&PARSEC_INTERFACE_GUID, true)
        .context("ParsecVDD não está disponível")?;
    let before = attached_display_names();
    let plugged = plugged_targets();
    if let Some((high, low)) = render_luid {
        let mut buf = [0u8; 9];
        buf[1..5].copy_from_slice(&low.to_le_bytes());
        buf[5..9].copy_from_slice(&high.to_le_bytes());
        let _ = parsec_ioctl(handle, VDD_IOCTL_SET_RENDER_ADAPTER, &buf);
    }
    let index = match parsec_ioctl(handle, VDD_IOCTL_ADD, &[]) {
        Ok(i) => i,
        Err(err) => {
            handle.close();
            return Err(err).context("falha ao criar monitor virtual no ParsecVDD");
        }
    };
    let _ = parsec_ioctl(handle, VDD_IOCTL_UPDATE, &[]);
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = stop.clone();
    let ping_thread = Some(
        thread::Builder::new()
            .name("parsec-vdd-ping".into())
            .spawn(move || {
                while !stop_bg.load(Relaxed) {
                    let _ = parsec_ioctl(handle, VDD_IOCTL_UPDATE, &[]);
                    sleep_interruptible(&stop_bg, Duration::from_millis(80));
                }
            })?,
    );

    let found = wait_for_name(
        || {
            attached_display_names()
                .into_iter()
                .find(|name| !before.contains(name))
        },
        |target| !plugged.contains(&target),
    );
    let Some(device_name) = found else {
        stop.store(true, Relaxed);
        if let Some(t) = ping_thread {
            let _ = t.join();
        }
        let idx_be = ((index as u16) & 0xff) << 8 | (((index as u16) >> 8) & 0xff);
        let _ = parsec_ioctl(handle, VDD_IOCTL_REMOVE, &idx_be.to_ne_bytes());
        let _ = parsec_ioctl(handle, VDD_IOCTL_UPDATE, &[]);
        handle.close();
        bail!("ParsecVDD não expôs um novo monitor ativo");
    };

    let matched = apply_display_mode_best_effort(&device_name, width, height, fps);
    Ok(VirtualDisplayGuard {
        device_name,
        matched,
        backend: Some(Backend::ParsecVdd { handle, index }),
        stop,
        ping_thread,
    })
}

pub fn create(
    width: u32,
    height: u32,
    fps: u32,
    peer_key: &[u8; 32],
    render_luid: Option<(i32, u32)>,
) -> Result<VirtualDisplayGuard> {
    let w = width.clamp(640, 7680);
    let h = height.clamp(360, 4320);
    let hz = fps.clamp(10, 500);
    if open_device_interface(&SUVDA_INTERFACE_GUID, false).is_some_and(|h| {
        let ok = sudovda_compatible(h);
        h.close();
        ok
    }) {
        match create_sudovda(w, h, hz, peer_key, render_luid) {
            Ok(g) => return Ok(g),
            Err(err) => eprintln!("sudovda_create_failed: {err:#}"),
        }
    }
    create_parsec(w, h, hz, render_luid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abi_struct_sizes_match_sudovda() {
        assert_eq!(size_of::<SuvdaProtocolVersion>(), 4);
        assert_eq!(size_of::<VirtualDisplayAddParams>(), 56);
        assert_eq!(size_of::<VirtualDisplayRemoveParams>(), 16);
        assert_eq!(size_of::<VirtualDisplayAddOut>(), 12);
        assert_eq!(size_of::<VirtualDisplaySetRenderAdapterParams>(), 8);
        assert_eq!(size_of::<VirtualDisplayGetWatchdogOut>(), 8);
    }

    #[test]
    fn a_monitor_windows_left_off_gets_a_free_desktop() {
        let path = |source, target, flags, plugged| {
            let mut path = DISPLAYCONFIG_PATH_INFO::default();
            (path.sourceInfo.id, path.targetInfo.id) = (source, target);
            (path.flags, path.targetInfo.targetAvailable) = (flags, plugged);
            path
        };
        let ours = |target: End| target.2 == 9;
        let mut paths = vec![
            path(0, 5, DISPLAYCONFIG_PATH_ACTIVE, 1),
            path(0, 9, 0, 1),
            path(1, 5, 0, 1),
            path(1, 9, 0, 1),
        ];
        let on = with_target_on(&paths, ours).unwrap();
        let ends: Vec<_> = on
            .iter()
            .map(|p| (source_of(p).2, target_of(p).2))
            .collect();
        assert_eq!(ends, [(0, 5), (1, 9)]);
        assert!(on.iter().all(|p| p.flags & DISPLAYCONFIG_PATH_ACTIVE != 0));
        // Already on.
        assert!(with_target_on(&on, ours).is_none());
        // Mirroring the other one, with the number Windows gives it then.
        paths[1].flags = DISPLAYCONFIG_PATH_ACTIVE;
        (paths[1].targetInfo.id, paths[3].targetInfo.id) = (0x0600_0009, 0x0600_0009);
        assert!(split_active(&paths, ours).0.is_empty());
        let on = with_target_on(&paths, ours).unwrap();
        let ends: Vec<_> = on
            .iter()
            .map(|p| (source_of(p).2, target_of(p).2))
            .collect();
        assert_eq!(ends, [(0, 5), (1, 9)]);
        // Not plugged in yet.
        paths[1].targetInfo.targetAvailable = 0;
        paths[3].targetInfo.targetAvailable = 0;
        assert!(with_target_on(&paths, ours).is_none());
    }

    #[test]
    fn mode_needs_the_same_size_and_a_close_rate() {
        assert!(mode_matches((1920, 1080, 59), (1920, 1080, 60)));
        assert!(!mode_matches((1920, 1080, 58), (1920, 1080, 60)));
        assert!(!mode_matches((2560, 1440, 60), (1920, 1080, 60)));
        assert!(!mode_matches((1920, 1200, 60), (1920, 1080, 60)));
    }

    #[test]
    fn derive_monitor_guid_is_deterministic_and_distinct() {
        let (g1, s1) = derive_monitor_guid(&[1u8; 32]);
        let (g2, s2) = derive_monitor_guid(&[1u8; 32]);
        let (g3, _) = derive_monitor_guid(&[2u8; 32]);
        assert_eq!(
            (g1.data1, g1.data2, g1.data3, g1.data4),
            (g2.data1, g2.data2, g2.data3, g2.data4)
        );
        assert_eq!(s1, s2);
        assert_eq!(s1[13], 0);
        assert_ne!(g1.data1, g3.data1);
        assert_eq!(g1.data3 & 0xf000, 0x4000);
        assert_eq!(g1.data4[0] & 0xc0, 0x80);
    }
}
