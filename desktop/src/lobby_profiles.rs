use serde::{Deserialize, Serialize};
use std::{net::SocketAddr, path::PathBuf};
#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Host {
    pub address: SocketAddr,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub paired: Option<String>,
    #[serde(default)]
    pub mac: Option<String>,
    #[serde(default)]
    pub overlay: bool,
    #[serde(default)]
    pub listen: bool,
}
pub struct Library {
    pub hosts: Vec<Host>,
    path: Option<PathBuf>,
}
impl Library {
    pub fn load(args: &[String]) -> anyhow::Result<Self> {
        let mut result = if let [option, path] = args
            && option == "--library"
        {
            let path = PathBuf::from(path);
            anyhow::ensure!(path.metadata()?.len() <= 16384);
            Self {
                hosts: serde_json::from_slice(&std::fs::read(&path)?)?,
                path: Some(path),
            }
        } else {
            let addresses = if args.is_empty() {
                vec!["127.0.0.1:4343".to_owned()]
            } else {
                args.to_vec()
            };
            let mut hosts = vec![];
            for raw in addresses {
                hosts.push(Host {
                    address: raw.parse()?,
                    name: String::new(),
                    favorite: false,
                    paired: None,
                    mac: None,
                    overlay: false,
                    listen: false,
                });
            }
            Self { hosts, path: None }
        };
        anyhow::ensure!(
            (1..=8).contains(&result.hosts.len()),
            "informe de um a oito hosts"
        );
        for h in &result.hosts {
            anyhow::ensure!(
                h.address.port() > 0
                    && h.name.chars().count() <= 36
                    && !h.name.chars().any(char::is_control)
            )
        }
        result.hosts.sort_by_key(|h| !h.favorite);
        Ok(result)
    }
    pub fn save(&self) -> anyhow::Result<()> {
        use std::io::Write;
        if let Some(path) = &self.path {
            let tmp = path.with_extension(format!("{}.tmp", rand::random::<u64>()));
            let mut f = std::fs::File::create_new(&tmp)?;
            f.write_all(&serde_json::to_vec_pretty(&self.hosts)?)?;
            f.sync_all()?;
            drop(f);
            std::fs::rename(tmp, path)?;
        }
        Ok(())
    }
}
#[cfg(windows)]
pub fn gamepad() -> u16 {
    use windows_sys::Win32::UI::{Input::XboxController::*, WindowsAndMessaging::*};
    let mut pid = 0;
    let mut pad = XINPUT_STATE::default();
    // SAFETY: poll only our own focused window and a stack-allocated XInput state.
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
        if pid == std::process::id() && XInputGetState(0, &mut pad) == 0 {
            return pad.Gamepad.wButtons;
        }
    }
    0
}

/// The same button bits as XInput, read from every pad under `/dev/input`.
#[cfg(target_os = "linux")]
pub fn gamepad() -> u16 {
    linux_pad::buttons()
}

#[cfg(any(test, target_os = "linux"))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod linux_pad {
    const BTN_SOUTH: u16 = 0x130;
    const BTN_EAST: u16 = 0x131;
    /// `BTN_X` and `BTN_Y` as the Xbox and Steam Deck drivers report them.
    const BTN_X: u16 = 0x133;
    const BTN_Y: u16 = 0x134;
    const BTN_DPAD_UP: u16 = 0x220;
    const BTN_DPAD_DOWN: u16 = 0x221;

    /// `keys` is the `EVIOCGKEY` bitmap; the axes are -1, 0 or 1.
    pub fn mask(keys: &[u8], hat: i32, stick: i32) -> u16 {
        let held = |code: u16| {
            keys.get(usize::from(code / 8))
                .is_some_and(|byte| byte & (1 << (code % 8)) != 0)
        };
        let mut mask = 0;
        for (on, bit) in [
            (held(BTN_DPAD_UP) || hat < 0 || stick < 0, 1),
            (held(BTN_DPAD_DOWN) || hat > 0 || stick > 0, 2),
            (held(BTN_SOUTH), 4096),
            (held(BTN_EAST), 8192),
            (held(BTN_X), 16384),
            (held(BTN_Y), 32768),
        ] {
            if on {
                mask |= bit;
            }
        }
        mask
    }

    /// Past half of the way from the centre.
    pub fn direction(value: i32, min: i32, max: i32) -> i32 {
        let quarter = (i64::from(max) - i64::from(min)) / 4;
        if i64::from(value) <= i64::from(min) + quarter {
            -1
        } else if i64::from(value) >= i64::from(max) - quarter {
            1
        } else {
            0
        }
    }

    #[cfg(target_os = "linux")]
    pub fn buttons() -> u16 {
        use std::{
            fs::File,
            os::{fd::AsRawFd, unix::fs::OpenOptionsExt},
            sync::Mutex,
            time::{Duration, Instant},
        };
        const KEY_BYTES: usize = 0x300 / 8;
        const ABS_Y: u32 = 1;
        const ABS_HAT0Y: u32 = 0x11;
        /// `_IOC(_IOC_READ, 'E', nr, size)`.
        const fn read_request(nr: u32, size: usize) -> libc::Ioctl {
            ((2u32 << 30) | ((size as u32) << 16) | ((b'E' as u32) << 8) | nr) as libc::Ioctl
        }
        /// `EVIOCGKEY` (0x18) and `EVIOCGBIT(EV_KEY)` (0x21).
        fn bitmap(file: &File, nr: u32) -> Option<[u8; KEY_BYTES]> {
            let mut bits = [0u8; KEY_BYTES];
            // SAFETY: the kernel writes at most the size encoded in the request.
            let done = unsafe {
                libc::ioctl(
                    file.as_raw_fd(),
                    read_request(nr, KEY_BYTES),
                    bits.as_mut_ptr(),
                )
            };
            (done >= 0).then_some(bits)
        }
        fn axis(file: &File, axis: u32) -> i32 {
            // value, minimum, maximum, fuzz, flat, resolution
            let mut info = [0i32; 6];
            // SAFETY: `input_absinfo` is six 32-bit integers.
            let done = unsafe {
                libc::ioctl(
                    file.as_raw_fd(),
                    read_request(0x40 + axis, size_of::<[i32; 6]>()),
                    info.as_mut_ptr(),
                )
            };
            if done < 0 || info[1] >= info[2] {
                0
            } else {
                direction(info[0], info[1], info[2])
            }
        }
        /// A pad is what has the south face button.
        fn is_pad(file: &File) -> bool {
            bitmap(file, 0x21).is_some_and(|bits| mask(&bits, 0, 0) & 4096 != 0)
        }
        fn scan() -> Vec<File> {
            std::fs::read_dir("/dev/input")
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| e.file_name().to_string_lossy().starts_with("event"))
                .filter_map(|e| {
                    File::options()
                        .read(true)
                        .custom_flags(libc::O_NONBLOCK)
                        .open(e.path())
                        .ok()
                })
                .filter(is_pad)
                .collect()
        }
        static PADS: Mutex<Option<(Instant, Vec<File>)>> = Mutex::new(None);
        let Ok(mut pads) = PADS.lock() else { return 0 };
        if pads
            .as_ref()
            .is_none_or(|(at, _)| at.elapsed() > Duration::from_secs(3))
        {
            *pads = Some((Instant::now(), scan()));
        }
        pads.iter().flat_map(|(_, list)| list).fold(0, |all, pad| {
            bitmap(pad, 0x18).map_or(all, |keys| {
                all | mask(&keys, axis(pad, ABS_HAT0Y), axis(pad, ABS_Y))
            })
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn buttons_and_axes_become_launcher_bits() {
            let mut keys = [0u8; 96];
            keys[usize::from(BTN_SOUTH / 8)] |= 1 << (BTN_SOUTH % 8);
            assert_eq!(mask(&keys, 0, 0), 4096);
            assert_eq!(mask(&[], -1, 0), 1);
            assert_eq!(mask(&[], 0, 1), 2);
            assert_eq!(direction(0, -32768, 32767), 0);
            assert_eq!(direction(-30000, -32768, 32767), -1);
            assert_eq!(direction(1, -1, 1), 1);
            assert_eq!(direction(200, 0, 255), 1);
        }
    }
}

fn default_listen() -> bool {
    true
}

/// Persistent record of a previously paired computer (Moonlight/Artemis model).
/// Never holds credentials or guest passwords; secrets stay sealed in the OS Vault.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SavedDevice {
    pub address: SocketAddr,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub fingerprint: Option<String>,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub overlay: bool,
    #[serde(default = "default_listen")]
    pub listen: bool,
    #[serde(default)]
    pub mac: Option<String>,
    #[serde(default)]
    pub last_connected: u64,
}

impl SavedDevice {
    pub fn display_name(&self) -> String {
        if self.name.is_empty() {
            format!("Computador {}", self.address.ip())
        } else {
            self.name.clone()
        }
    }

    pub fn vault_id(&self) -> Option<String> {
        self.fingerprint
            .as_deref()
            .filter(|fp| fp.len() == 64 && fp.bytes().all(|b| b.is_ascii_hexdigit()))
            .map(|fp| format!("lan-{}", &fp[..40]))
    }
}

pub struct SavedDevices {
    pub devices: Vec<SavedDevice>,
    path: Option<PathBuf>,
}

impl SavedDevices {
    const MAX_DEVICES: usize = 32;
    const MAX_BYTES: u64 = 65536;

    pub fn default_path() -> Option<PathBuf> {
        let base = std::env::var_os(if cfg!(windows) {
            "LOCALAPPDATA"
        } else {
            "HOME"
        })?;
        Some(
            PathBuf::from(base)
                .join("stream")
                .join("saved_devices.json"),
        )
    }

    pub fn load_default() -> Self {
        match Self::default_path() {
            Some(path) => Self::load_from(path),
            None => Self {
                devices: Vec::new(),
                path: None,
            },
        }
    }

    pub fn load_from(path: PathBuf) -> Self {
        let mut store = Self {
            devices: Vec::new(),
            path: Some(path.clone()),
        };
        let Ok(meta) = path.metadata() else {
            return store;
        };
        if !meta.is_file() || meta.len() > Self::MAX_BYTES {
            return store;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            return store;
        };
        let Ok(raw) = serde_json::from_slice::<Vec<SavedDevice>>(&bytes) else {
            return store;
        };
        let mut seen = std::collections::HashSet::new();
        for mut dev in raw {
            if dev.address.port() == 0 || !seen.insert(dev.address) {
                continue;
            }
            dev.name = Self::sanitize_name(&dev.name);
            dev.fingerprint = Self::valid_fingerprint(dev.fingerprint.as_deref());
            store.devices.push(dev);
            if store.devices.len() >= Self::MAX_DEVICES {
                break;
            }
        }
        store.sort();
        store
    }

    fn sanitize_name(raw: &str) -> String {
        raw.chars()
            .filter(|c| !c.is_control())
            .collect::<String>()
            .trim()
            .chars()
            .take(48)
            .collect()
    }

    fn valid_fingerprint(raw: Option<&str>) -> Option<String> {
        let s = raw?.trim();
        (s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())).then(|| s.to_ascii_lowercase())
    }

    fn sort(&mut self) {
        self.devices.sort_by(|a, b| {
            b.favorite
                .cmp(&a.favorite)
                .then_with(|| b.last_connected.cmp(&a.last_connected))
                .then_with(|| a.address.to_string().cmp(&b.address.to_string()))
        });
    }

    pub fn save(&self) -> anyhow::Result<()> {
        use std::io::Write;
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension(format!("{}.tmp", rand::random::<u64>()));
        let mut f = std::fs::File::create_new(&tmp)?;
        f.write_all(&serde_json::to_vec_pretty(&self.devices)?)?;
        f.sync_all()?;
        drop(f);
        if let Err(err) = std::fs::rename(&tmp, path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(err.into());
        }
        Ok(())
    }

    pub fn find(&self, address: SocketAddr) -> Option<&SavedDevice> {
        self.devices.iter().find(|d| d.address == address)
    }

    pub fn contains_address(&self, address: SocketAddr) -> bool {
        self.find(address).is_some()
    }

    #[allow(dead_code)]
    pub fn remember(
        &mut self,
        address: SocketAddr,
        fingerprint: Option<String>,
        now_secs: u64,
    ) -> anyhow::Result<()> {
        self.remember_named(address, fingerprint, None, now_secs)
    }

    pub fn remember_named(
        &mut self,
        address: SocketAddr,
        fingerprint: Option<String>,
        name: Option<&str>,
        now_secs: u64,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(address.port() > 0, "porta inválida");
        let fp = Self::valid_fingerprint(fingerprint.as_deref());
        let clean_name = name.map(Self::sanitize_name).filter(|s| !s.is_empty());
        if let Some(idx) = self
            .devices
            .iter()
            .position(|d| (fp.is_some() && d.fingerprint == fp) || d.address == address)
        {
            self.devices[idx].address = address;
            if let Some(ref f) = fp {
                self.devices[idx].fingerprint = Some(f.clone());
            }
            if self.devices[idx].name.is_empty()
                && let Some(ref n) = clean_name
            {
                self.devices[idx].name = n.clone();
            }
            self.devices[idx].last_connected = now_secs;
            // Remove any duplicate address if a host's IP moved onto an older entry.
            let mut i = 0;
            self.devices.retain(|d| {
                let keep = i == idx || d.address != address;
                i += 1;
                keep
            });
        } else {
            self.devices.push(SavedDevice {
                address,
                name: clean_name.unwrap_or_default(),
                fingerprint: fp,
                favorite: false,
                overlay: false,
                listen: true,
                mac: None,
                last_connected: now_secs,
            });
            if self.devices.len() > Self::MAX_DEVICES {
                self.sort();
                if let Some(drop_idx) = self.devices.iter().rposition(|d| !d.favorite) {
                    self.devices.remove(drop_idx);
                } else {
                    self.devices.pop();
                }
            }
        }
        self.sort();
        self.save()
    }

    /// Keeps the network card address the computer sent, so it can be woken later.
    pub fn learn_card(&mut self, address: SocketAddr, mac: &str) -> anyhow::Result<()> {
        if let Some(dev) = self.devices.iter_mut().find(|d| d.address == address)
            && dev.mac.as_deref() != Some(mac)
        {
            dev.mac = Some(mac.to_owned());
            self.save()?;
        }
        Ok(())
    }

    #[allow(dead_code)]
    pub fn rename(&mut self, address: SocketAddr, name: &str) -> anyhow::Result<()> {
        if let Some(dev) = self.devices.iter_mut().find(|d| d.address == address) {
            dev.name = Self::sanitize_name(name);
            self.save()?;
        }
        Ok(())
    }

    pub fn toggle_favorite(&mut self, address: SocketAddr) -> anyhow::Result<()> {
        if let Some(dev) = self.devices.iter_mut().find(|d| d.address == address) {
            dev.favorite = !dev.favorite;
            self.sort();
            self.save()?;
        }
        Ok(())
    }

    #[allow(dead_code)]
    pub fn toggle_overlay(&mut self, address: SocketAddr) -> anyhow::Result<()> {
        if let Some(dev) = self.devices.iter_mut().find(|d| d.address == address) {
            dev.overlay = !dev.overlay;
            self.save()?;
        }
        Ok(())
    }

    pub fn forget(&mut self, address: SocketAddr) -> anyhow::Result<Option<SavedDevice>> {
        let Some(idx) = self.devices.iter().position(|d| d.address == address) else {
            return Ok(None);
        };
        let removed = self.devices.remove(idx);
        self.save()?;
        Ok(Some(removed))
    }
}

#[test]
fn rejects_invalid_hosts() {
    assert!(Library::load(&["127.0.0.1:0".into()]).is_err());
    assert!(Library::load(&["127.0.0.1:1".into(); 1]).is_ok());
}

#[test]
fn saved_devices_persist_dedup_by_fingerprint_and_forget() {
    let dir = std::env::temp_dir().join(format!("stream-saved-{}", rand::random::<u64>()));
    let path = dir.join("saved_devices.json");
    let fp = "a".repeat(64);
    let mut store = SavedDevices::load_from(path.clone());
    assert!(store.devices.is_empty());

    let tailscale: SocketAddr = "100.64.10.42:4343".parse().unwrap();
    let lan: SocketAddr = "192.168.1.50:4343".parse().unwrap();
    let other: SocketAddr = "192.168.1.99:4343".parse().unwrap();

    store.remember(tailscale, Some(fp.clone()), 100).unwrap();
    store.remember(other, None, 200).unwrap();
    store.toggle_favorite(tailscale).unwrap();
    store.toggle_overlay(tailscale).unwrap();

    // Reload simulates full launcher restart: devices remain permanently saved.
    let mut reloaded = SavedDevices::load_from(path.clone());
    assert_eq!(reloaded.devices.len(), 2);
    assert_eq!(reloaded.devices[0].address, tailscale);
    assert!(reloaded.devices[0].favorite && reloaded.devices[0].overlay);
    assert_eq!(
        reloaded.devices[0].vault_id(),
        Some(format!("lan-{}", &fp[..40]))
    );

    // Same host certificate arriving on a new LAN IP updates address while keeping preferences.
    reloaded.learn_card(tailscale, "02:ab:00:01:02:03").unwrap();
    let mut reloaded = SavedDevices::load_from(path.clone());
    reloaded.remember(lan, Some(fp.clone()), 300).unwrap();
    assert_eq!(
        reloaded.devices[0].mac.as_deref(),
        Some("02:ab:00:01:02:03")
    );
    assert_eq!(reloaded.devices.len(), 2);
    assert_eq!(reloaded.devices[0].address, lan);
    assert!(reloaded.devices[0].favorite && reloaded.devices[0].overlay);

    // Explicit forget removes permanently across restarts.
    let removed = reloaded.forget(lan).unwrap().expect("removed device");
    assert_eq!(removed.vault_id(), Some(format!("lan-{}", &fp[..40])));
    let final_load = SavedDevices::load_from(path);
    assert_eq!(final_load.devices.len(), 1);
    assert_eq!(final_load.devices[0].address, other);

    let _ = std::fs::remove_dir_all(&dir);
}
