//! Opt-in mode leases on already attached Windows displays. Never installs an IDD.
use anyhow::{Context, Result, ensure};
use engine::journal::{Devices, Journal, Resource};
use sha2::{Digest, Sha256};
use std::{fs::File, path::PathBuf, ptr::null};
use windows_sys::Win32::Graphics::Gdi::*;
fn text(s: &[u16]) -> String {
    String::from_utf16_lossy(&s[..s.iter().position(|v| *v == 0).unwrap_or(s.len())])
}
fn mode(w: u32, h: u32, hz: u32) -> u64 {
    u64::from(w) << 32 | u64::from(h) << 16 | u64::from(hz)
}
fn unpack(n: u64) -> (u32, u32, u32) {
    ((n >> 32) as u32, (n >> 16) as u16 as u32, n as u16 as u32)
}
fn parse(s: &str) -> Result<u64> {
    let (size, hz) = s.split_once('@').context("largura x altura @ Hz")?;
    let (w, h) = size.split_once('x').context("dimensões")?;
    let (w, h, hz) = (w.parse()?, h.parse()?, hz.parse()?);
    ensure!((640..=16384).contains(&w) && (480..=8640).contains(&h) && (24..=500).contains(&hz));
    Ok(mode(w, h, hz))
}
struct Screen {
    device: DISPLAY_DEVICEW,
    key: String,
    monitor: String,
    has_monitor_node: bool,
}
fn adapter_monitor_id(d: &DISPLAY_DEVICEW) -> String {
    let id = text(&d.DeviceID);
    let desc = text(&d.DeviceString);
    if id.is_empty() && desc.is_empty() {
        format!("adapter:{}", text(&d.DeviceName))
    } else {
        format!("adapter:{id}|{desc}")
    }
}
fn is_virtual_label(combined_lower: &str) -> bool {
    combined_lower.contains("mttvdd")
        || combined_lower.contains("sudomaker")
        || combined_lower.contains("sudovda")
        || combined_lower.contains("parsec")
        || combined_lower.contains("virtual display")
        || combined_lower.contains("iddsampledriver")
        || combined_lower.contains("vdd")
}
impl Screen {
    fn is_virtual(&self) -> bool {
        let combined = format!(
            "{}|{}|{}",
            text(&self.device.DeviceString),
            text(&self.device.DeviceID),
            self.monitor
        )
        .to_ascii_lowercase();
        is_virtual_label(&combined)
    }
    fn all() -> Vec<Self> {
        let mut outputs = Vec::new();
        for i in 0..64 {
            let mut d = DISPLAY_DEVICEW {
                cb: size_of::<DISPLAY_DEVICEW>() as u32,
                ..Default::default()
            };
            // SAFETY: structures are initialized with the ABI size, strings come from Win32.
            if unsafe { EnumDisplayDevicesW(null(), i, &mut d, 0) } == 0 {
                break;
            }
            if d.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP == 0 {
                continue;
            }
            let mut monitor = DISPLAY_DEVICEW {
                cb: d.cb,
                ..Default::default()
            };
            let (monitor_id, has_monitor_node) =
                if unsafe { EnumDisplayDevicesW(d.DeviceName.as_ptr(), 0, &mut monitor, 1) } != 0 {
                    let id = text(&monitor.DeviceID);
                    if !id.is_empty() {
                        (id, true)
                    } else if Self::read_mode(&d.DeviceName).is_ok() {
                        (adapter_monitor_id(&d), false)
                    } else {
                        continue;
                    }
                } else if Self::read_mode(&d.DeviceName).is_ok() {
                    // Virtual/headless display adapters (e.g. SudoMaker Virtual Display Adapter)
                    // have no child PnP monitor node; identify them by their adapter metadata.
                    (adapter_monitor_id(&d), false)
                } else {
                    continue;
                };
            let identity = [text(&d.DeviceName), text(&d.DeviceID), monitor_id.clone()].join("|");
            let key = format!("{:x}", Sha256::digest(identity));
            outputs.push(Self {
                device: d,
                key,
                monitor: monitor_id,
                has_monitor_node,
            });
        }
        outputs
    }
    fn read(&self) -> Result<DEVMODEW> {
        Self::read_mode(&self.device.DeviceName)
    }
    fn read_mode(name: &[u16; 32]) -> Result<DEVMODEW> {
        let mut result = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        // SAFETY: no private driver buffer requested.
        ensure!(
            unsafe { EnumDisplaySettingsExW(name.as_ptr(), ENUM_CURRENT_SETTINGS, &mut result, 0) }
                != 0
        );
        Ok(result)
    }
}
impl Devices for Screen {
    fn current(&self, r: Resource) -> Result<u64> {
        ensure!(r == Resource::Display);
        let d = self.read()?;
        Ok(mode(d.dmPelsWidth, d.dmPelsHeight, d.dmDisplayFrequency))
    }
    fn assign(&mut self, r: Resource, n: u64) -> Result<()> {
        ensure!(
            r == Resource::Display && Self::all().iter().any(|s| s.key == self.key),
            "saída removida"
        );
        let mut d = self.read()?;
        (d.dmPelsWidth, d.dmPelsHeight, d.dmDisplayFrequency) = unpack(n);
        d.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY;
        for flags in [CDS_TEST, CDS_FULLSCREEN] {
            // SAFETY: test the exact mode first, never persist it to the registry.
            let status = unsafe {
                ChangeDisplaySettingsExW(
                    self.device.DeviceName.as_ptr(),
                    &d,
                    std::ptr::null_mut(),
                    flags,
                    null(),
                )
            };
            ensure!(status == DISP_CHANGE_SUCCESSFUL, "modo recusado {status}");
        }
        Ok(())
    }
}
fn outputs() -> Result<Vec<(u32, String)>> {
    let exe = std::env::current_exe()?
        .with_file_name("native")
        .join("capture.exe");
    let response = std::process::Command::new(exe).arg("--outputs").output()?;
    ensure!(response.status.success(), "consulta de saídas DXGI falhou");
    let list = String::from_utf8(response.stdout)?;
    list.lines()
        .map(|line| {
            let (index, name) = line.split_once(' ').context("saída DXGI inválida")?;
            Ok((index.parse()?, name.into()))
        })
        .collect()
}
fn match_output(routes: &[(u32, String)], name: &str, hint: Option<u32>) -> Result<u32> {
    let mut matching = routes.iter().filter(|(_, n)| n.eq_ignore_ascii_case(name));
    let (index, _) = matching
        .next()
        .context("tela fora do adaptador DXGI da captura")?;
    ensure!(
        matching.next().is_none() && *index < 32,
        "saída DXGI ambígua"
    );
    ensure!(
        hint.is_none_or(|v| v == *index),
        "STREAM_MONITOR e STREAM_DISPLAY_KEY indicam telas diferentes"
    );
    Ok(*index)
}
pub fn capture_target() -> Result<(u32, String, String)> {
    capture_target_for(None)
}
pub fn capture_target_for(key_override: Option<&str>) -> Result<(u32, String, String)> {
    let routes = outputs()?;
    let hint = if key_override.is_some() {
        None
    } else {
        std::env::var("STREAM_MONITOR")
            .ok()
            .map(|v| v.parse::<u32>())
            .transpose()?
    };
    let env_key = std::env::var("STREAM_DISPLAY_KEY").ok();
    let key = key_override.or(env_key.as_deref());
    let screen = Screen::all()
        .into_iter()
        .find(|s| {
            if let Some(k) = key {
                return s.key == k;
            }
            let name = text(&s.device.DeviceName);
            routes
                .iter()
                .any(|(id, n)| *id == hint.unwrap_or(0) && name.eq_ignore_ascii_case(n))
        })
        .context("tela solicitada indisponível")?;
    let name = text(&screen.device.DeviceName);
    let index = match_output(&routes, &name, hint)?;
    ensure!(!screen.monitor.is_empty(), "identidade de tela ausente");
    Ok((index, name, screen.monitor))
}
/// Current size of the monitor this session captures.
pub fn source_size(key_override: Option<&str>) -> Option<(u16, u16)> {
    let (_, _, w, h) = DesktopTarget::selected_for(key_override).ok()?.bounds()?;
    Some((w.try_into().ok()?, h.try_into().ok()?))
}
pub(crate) type Bounds = (i32, i32, u32, u32);

/// Pin the GDI name and monitor interface before any display mode lease.
/// DXGI indices are only used for initial selection, never for subsequent input.
pub(crate) enum DesktopTarget {
    Physical {
        name: [u16; 32],
        monitor: String,
        has_monitor_node: bool,
    },
    #[cfg(test)]
    Simulated(Option<Bounds>),
}

impl DesktopTarget {
    #[allow(dead_code)]
    pub(crate) fn selected() -> Result<Self> {
        Self::selected_for(None)
    }
    pub(crate) fn selected_for(key_override: Option<&str>) -> Result<Self> {
        let screens = Screen::all();
        let screen = if key_override.is_none()
            && screens.len() == 1
            && std::env::var_os("STREAM_MONITOR").is_none()
            && std::env::var_os("STREAM_DISPLAY_KEY").is_none()
        {
            &screens[0]
        } else {
            let (_, name, monitor) = capture_target_for(key_override)?;
            screens
                .iter()
                .find(|s| {
                    text(&s.device.DeviceName).eq_ignore_ascii_case(&name)
                        && s.monitor.eq_ignore_ascii_case(&monitor)
                })
                .context("monitor indisponível")?
        };
        ensure!(!screen.monitor.is_empty(), "identidade de tela ausente");
        let target = Self::Physical {
            name: screen.device.DeviceName,
            monitor: screen.monitor.clone(),
            has_monitor_node: screen.has_monitor_node,
        };
        target
            .bounds()
            .context("geometria do monitor indisponível")?;
        Ok(target)
    }

    pub(crate) fn bounds(&self) -> Option<Bounds> {
        match self {
            #[cfg(test)]
            Self::Simulated(bounds) => *bounds,
            Self::Physical {
                name,
                monitor,
                has_monitor_node,
            } => {
                let d = Screen::read_mode(name).ok()?;
                let fields = DM_POSITION | DM_PELSWIDTH | DM_PELSHEIGHT;
                if d.dmFields & fields != fields {
                    return None;
                }
                // SAFETY: the display settings union includes DM_POSITION.
                let origin = unsafe { d.Anonymous1.Anonymous2.dmPosition };
                let current_id = if *has_monitor_node {
                    let mut current = DISPLAY_DEVICEW {
                        cb: size_of::<DISPLAY_DEVICEW>() as u32,
                        ..Default::default()
                    };
                    // SAFETY: name was copied from EnumDisplayDevicesW and the output
                    // structure is sized. Check identity after reading the geometry.
                    if unsafe { EnumDisplayDevicesW(name.as_ptr(), 0, &mut current, 1) } == 0
                        || current.StateFlags & DISPLAY_DEVICE_ACTIVE == 0
                    {
                        return None;
                    }
                    text(&current.DeviceID)
                } else {
                    let target_name = text(name);
                    let mut matched = None;
                    for i in 0..64 {
                        let mut dev = DISPLAY_DEVICEW {
                            cb: size_of::<DISPLAY_DEVICEW>() as u32,
                            ..Default::default()
                        };
                        if unsafe { EnumDisplayDevicesW(null(), i, &mut dev, 0) } == 0 {
                            break;
                        }
                        if dev.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP != 0
                            && text(&dev.DeviceName).eq_ignore_ascii_case(&target_name)
                        {
                            matched = Some(adapter_monitor_id(&dev));
                            break;
                        }
                    }
                    matched?
                };
                verified_bounds(
                    monitor,
                    &current_id,
                    (origin.x, origin.y, d.dmPelsWidth, d.dmPelsHeight),
                )
            }
        }
    }
}

fn verified_bounds(expected: &str, current: &str, bounds: Bounds) -> Option<Bounds> {
    let (x, y, w, h) = bounds;
    if expected.is_empty() || !current.eq_ignore_ascii_case(expected) || w < 2 || h < 2 {
        return None;
    }
    x.checked_add(i32::try_from(w - 1).ok()?)?;
    y.checked_add(i32::try_from(h - 1).ok()?)?;
    Some(bounds)
}

#[test]
fn input_rechecks_monitor_identity_and_physical_extent() {
    let bounds = (-1920, 100, 1920, 1080);
    assert_eq!(verified_bounds("Panel-A", "panel-a", bounds), Some(bounds));
    assert_eq!(verified_bounds("Panel-A", "Panel-B", bounds), None);
    assert_eq!(verified_bounds("", "", bounds), None);
    let adapter_id = "adapter:root\\sudomaker\\sudovda|SudoMaker Virtual Display Adapter";
    assert_eq!(
        verified_bounds(adapter_id, adapter_id, (0, 0, 1440, 900)),
        Some((0, 0, 1440, 900))
    );
    assert!(is_virtual_label(&adapter_id.to_ascii_lowercase()));
    assert!(is_virtual_label("parsec virtual display adapter"));
    assert!(!is_virtual_label("nvidia geforce rtx 4070 super"));
    for bad in [
        (0, 0, 1, 1080),
        (0, 0, 1920, 0),
        (i32::MAX, 0, 2, 2),
        (0, i32::MAX, 2, 2),
    ] {
        assert_eq!(verified_bounds("A", "A", bad), None);
    }
}
pub fn has_virtual_display() -> bool {
    crate::vdisplay::driver_available() || Screen::all().iter().any(Screen::is_virtual)
}

pub fn has_active_display() -> bool {
    !Screen::all().is_empty() && outputs().is_ok_and(|o| !o.is_empty())
}

pub fn adapter_luid() -> Option<(i32, u32)> {
    use std::os::windows::process::CommandExt;
    let exe = std::env::current_exe()
        .ok()?
        .with_file_name("native")
        .join("capture.exe");
    let out = std::process::Command::new(exe)
        .arg("--adapter-luid")
        .creation_flags(0x08000000)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8(out.stdout).ok()?;
    let mut parts = text.split_whitespace();
    let high = parts.next()?.parse::<i32>().ok()?;
    let low = parts.next()?.parse::<u32>().ok()?;
    Some((high, low))
}

pub fn wait_for_display_ready(device_name: &str, timeout: std::time::Duration) -> Result<String> {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        if let Some(screen) = Screen::all()
            .into_iter()
            .find(|s| text(&s.device.DeviceName).eq_ignore_ascii_case(device_name))
        {
            let target = DesktopTarget::Physical {
                name: screen.device.DeviceName,
                monitor: screen.monitor.clone(),
                has_monitor_node: screen.has_monitor_node,
            };
            if target.bounds().is_some()
                && outputs().is_ok_and(|routes| {
                    routes
                        .iter()
                        .any(|(_, n)| n.eq_ignore_ascii_case(device_name))
                })
            {
                return Ok(screen.key);
            }
        }
        if std::time::Instant::now() >= deadline {
            anyhow::bail!("monitor virtual {device_name} não ficou disponível no DXGI a tempo");
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

pub fn list() -> Result<()> {
    let routes = outputs().unwrap_or_default();
    for d in Screen::all() {
        let (w, h, hz) = unpack(d.current(Resource::Display)?);
        println!(
            "{} {} {}x{}@{} {} dxgi={}",
            d.key,
            text(&d.device.DeviceName),
            w,
            h,
            hz,
            text(&d.device.DeviceString),
            match_output(&routes, &text(&d.device.DeviceName), None)
                .map_or_else(|_| "indisponível".to_owned(), |id| id.to_string())
        );
    }
    Ok(())
}
pub struct Lease {
    screen: Screen,
    journal: Journal,
    _lock: File,
}
impl Lease {
    fn acquire(key: &str) -> Result<Self> {
        let screen = Screen::all()
            .into_iter()
            .find(|s| s.key == key)
            .context("saída não encontrada")?;
        let root = PathBuf::from(std::env::var_os("LOCALAPPDATA").context("perfil local")?)
            .join("stream/modes");
        std::fs::create_dir_all(&root)?;
        let lock = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(root.join(format!("{key}.lock")))?;
        lock.try_lock()?;
        let journal = Journal::load(&root.join(format!("{key}.jsonl")))?;
        Ok(Self {
            screen,
            journal,
            _lock: lock,
        })
    }
    pub fn restore(key: &str) -> Result<()> {
        let mut lease = Self::acquire(key)?;
        lease.journal.restore(&mut lease.screen)
    }
    fn begin(source: &str) -> Result<Option<Self>> {
        if std::env::var("STREAM_PRIVATE_WINDOW").as_deref() == Ok("1") {
            ensure!(
                source == "window" && std::env::var_os("STREAM_HWND").is_some(),
                "privacidade exige janela explícita"
            );
        }
        let Ok(requested) = std::env::var("STREAM_DISPLAY_MODE") else {
            return Ok(None);
        };
        ensure!(source != "demo", "demo não altera telas");
        let desired = parse(&requested)?;
        let mut lease = Self::acquire(&std::env::var("STREAM_DISPLAY_KEY")?)?;
        lease.journal.restore(&mut lease.screen)?;
        if lease.screen.current(Resource::Display)? != desired {
            lease
                .journal
                .reserve(&mut lease.screen, &[(Resource::Display, desired)])?;
            ensure!(
                lease.screen.current(Resource::Display)? == desired,
                "modo solicitado não foi aplicado"
            );
        }
        Ok(Some(lease))
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        if let Err(e) = self.journal.restore(&mut self.screen) {
            eprintln!("restauração pendente — {e}")
        }
    }
}
#[test]
fn display_identity_beats_enumeration_order() {
    let routes = vec![(0, "DISPLAY5".to_string()), (1, "DISPLAY2".to_string())];
    assert_eq!(match_output(&routes, "display2", None).unwrap(), 1);
    assert!(match_output(&routes, "DISPLAY5", Some(1)).is_err());
    assert!(match_output(&routes, "DISPLAY1", None).is_err());
    assert!(match_output(&[routes[0].clone(), routes[0].clone()], "DISPLAY5", None).is_err());
}
#[test]
fn validates_modes() {
    assert_eq!(unpack(parse("3440x1440@144").unwrap()), (3440, 1440, 144));
    for invalid in ["0x0@0", "3840x2160@99999", "1080p"] {
        assert!(parse(invalid).is_err())
    }
}

// One worker owns the journal and lives until EOF on an anonymous pipe. It also
// restores after an abrupt host exit, without depending on Rust unwinding there.
pub fn worker(source: &str) -> Result<()> {
    use std::io::{Read, Write};
    ensure!(matches!(source, "window" | "desktop"));
    let lease = Lease::begin(source)?.context("modo ausente")?;
    let mut stdout = std::io::stdout().lock();
    stdout.write_all(b"READY\n")?;
    stdout.flush()?;
    let _ = std::io::stdin().read(&mut [0u8; 1]);
    drop(lease);
    Ok(())
}
pub struct Worker(std::process::Child);
impl Worker {
    pub fn launch(exe: PathBuf, args: &[&str]) -> Result<Self> {
        Self::launch_env(exe, args, &[])
    }
    pub fn launch_env(exe: PathBuf, args: &[&str], extra_env: &[(&str, &str)]) -> Result<Self> {
        use std::io::Read;
        use std::process::{Command, Stdio};
        let mut cmd = Command::new(exe);
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let mut worker = Self(
            cmd.args(args)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()?,
        );
        let mut signal = [0; 6];
        worker
            .0
            .stdout
            .take()
            .unwrap()
            .read_exact(&mut signal)
            .context("proteção da tela indisponível")?;
        ensure!(
            &signal == b"READY\n" || &signal == b"READY\r",
            "resposta da proteção de tela inválida"
        );
        Ok(worker)
    }
    fn check(&mut self) -> Result<()> {
        ensure!(
            self.0.try_wait()?.is_none(),
            "proteção de tela encerrada localmente"
        );
        Ok(())
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        let _ = self.0.wait();
    }
}
#[derive(Default)]
pub struct Session {
    // Field order ensures the cover exits before the mode is restored.
    cover: Option<Worker>,
    mode: Option<Worker>,
    virtual_created: bool,
}
impl Session {
    pub fn matched_mode(&self) -> bool {
        self.mode.is_some() || self.virtual_created
    }
    pub fn begin(source: &str) -> Result<Self> {
        Self::begin_with_target(
            source,
            None,
            false,
            std::env::var("STREAM_ALLOW_CLIENT_DISPLAY_MODE").as_deref() == Ok("1"),
            None,
        )
    }
    #[allow(dead_code)]
    pub fn begin_with(
        source: &str,
        client_mode: Option<&str>,
        prefer_virtual: bool,
        allow_client_mode: bool,
    ) -> Result<Self> {
        Self::begin_with_target(source, client_mode, prefer_virtual, allow_client_mode, None)
    }
    pub fn begin_with_target(
        source: &str,
        client_mode: Option<&str>,
        prefer_virtual: bool,
        allow_client_mode: bool,
        created_virtual_key: Option<&str>,
    ) -> Result<Self> {
        let mut session = Self::default();
        let key = std::env::var("STREAM_COVER_KEY").ok();
        let host_mode = std::env::var_os("STREAM_DISPLAY_MODE").is_some();
        let allow_client_mode = allow_client_mode
            && std::env::var("STREAM_ALLOW_CLIENT_DISPLAY_MODE").as_deref() != Ok("0");
        if std::env::var("STREAM_PRIVATE_WINDOW").as_deref() == Ok("1") {
            ensure!(
                source == "window"
                    && std::env::var("STREAM_HWND")
                        .ok()
                        .and_then(|s| s.parse::<usize>().ok())
                        .is_some_and(|v| v != 0),
                "privacidade exige janela explícita"
            );
        }
        let want_client_mode = !host_mode
            && created_virtual_key.is_none()
            && (allow_client_mode || prefer_virtual)
            && client_mode.is_some();
        if !host_mode && !want_client_mode && created_virtual_key.is_none() && key.is_none() {
            return Ok(session);
        }
        ensure!(
            matches!(source, "window" | "desktop"),
            "demo não altera telas"
        );
        if source == "desktop" {
            capture_target_for(created_virtual_key)?;
        }
        if created_virtual_key.is_some() {
            session.virtual_created = true;
        } else if host_mode {
            session.mode = Some(Worker::launch(
                std::env::current_exe()?,
                &["display-worker", source],
            )?);
        } else if let Some(requested_mode) =
            client_mode.filter(|_| allow_client_mode || prefer_virtual)
        {
            let virtual_key = if prefer_virtual && std::env::var_os("STREAM_DISPLAY_KEY").is_none()
            {
                Screen::all()
                    .into_iter()
                    .find(Screen::is_virtual)
                    .map(|s| s.key)
            } else {
                None
            };
            let resolved_key = std::env::var("STREAM_DISPLAY_KEY")
                .ok()
                .or(virtual_key)
                .or_else(|| {
                    allow_client_mode
                        .then(|| {
                            capture_target().ok().and_then(|(_, name, monitor)| {
                                Screen::all()
                                    .into_iter()
                                    .find(|s| {
                                        text(&s.device.DeviceName).eq_ignore_ascii_case(&name)
                                            && s.monitor.eq_ignore_ascii_case(&monitor)
                                    })
                                    .map(|s| s.key)
                            })
                        })
                        .flatten()
                });
            if let Some(target_key) = resolved_key {
                match Worker::launch_env(
                    std::env::current_exe()?,
                    &["display-worker", source],
                    &[
                        ("STREAM_DISPLAY_MODE", requested_mode),
                        ("STREAM_DISPLAY_KEY", &target_key),
                    ],
                ) {
                    Ok(w) => session.mode = Some(w),
                    Err(e) => {
                        eprintln!(
                            "modo de tela solicitado ({requested_mode}) recusado; usando escala: {e}"
                        );
                    }
                }
            }
        }
        if let Some(key) = key {
            let screen = Screen::all()
                .into_iter()
                .find(|s| s.key == key)
                .context("tela a cobrir ausente")?;
            let name = text(&screen.device.DeviceName);
            if source == "desktop" {
                let (_, captured, _) = capture_target_for(created_virtual_key)?;
                ensure!(
                    !captured.eq_ignore_ascii_case(&name),
                    "a tela capturada não pode ser coberta"
                );
            } else {
                ensure!(
                    std::env::var("STREAM_PRIVATE_WINDOW").as_deref() == Ok("1"),
                    "ative a janela privada antes da cobertura"
                );
            }
            let exe = std::env::current_exe()?
                .with_file_name("native")
                .join("capture.exe");
            session.cover = Some(Worker::launch(exe, &["--cover", &name])?);
        }
        Ok(session)
    }
    pub fn check(&mut self) -> Result<()> {
        if let Some(worker) = &mut self.mode {
            worker.check()?
        }
        if let Some(worker) = &mut self.cover {
            worker.check()?
        }
        Ok(())
    }
}
