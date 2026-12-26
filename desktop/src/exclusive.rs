//! Changes the viewer asked for on this computer that last only while a session does: no sound
//! here, and only the virtual screen on. A helper process owns each change and undoes it when its
//! pipe closes, so it also comes back after this process is killed.
use crate::display::Worker;
use anyhow::{Context, Result, ensure};
use std::{
    path::PathBuf,
    ptr::{null, null_mut},
    sync::{Arc, Mutex, Weak},
};
use windows_sys::Win32::Devices::Display::*;

/// Sessions of the same device overlap for a moment when it reconnects. They share the change,
/// or the older one would undo it for the newer one.
type Shared = Mutex<Option<(String, Weak<Worker>)>>;

fn share(slot: &Shared, name: &str, start: impl FnOnce() -> Result<Worker>) -> Result<Arc<Worker>> {
    let mut slot = slot.lock().unwrap();
    if let Some((owner, worker)) = slot.as_ref()
        && let Some(worker) = worker.upgrade()
    {
        ensure!(owner == name, "outra sessão já usa este recurso");
        return Ok(worker);
    }
    let worker = Arc::new(start()?);
    *slot = Some((name.to_owned(), Arc::downgrade(&worker)));
    Ok(worker)
}

fn state(name: &str) -> Result<PathBuf> {
    let root =
        PathBuf::from(std::env::var_os("LOCALAPPDATA").context("perfil local")?).join("stream");
    std::fs::create_dir_all(&root)?;
    Ok(root.join(name))
}
const MUTED: &str = "muted-outputs.txt";
const SCREENS: &str = "screens-off";

fn capture_exe() -> Result<PathBuf> {
    Ok(std::env::current_exe()?
        .with_file_name("native")
        .join("capture.exe"))
}

/// Turns the sound of this computer off. The capture still hears it.
pub fn silence() -> Result<Arc<Worker>> {
    static ACTIVE: Shared = Mutex::new(None);
    share(&ACTIVE, "", || {
        let ledger = state(MUTED)?;
        Worker::launch_env(
            capture_exe()?,
            &["--quiet", "hold"],
            &[(
                "STREAM_QUIET_LEDGER",
                ledger.to_str().context("pasta local")?,
            )],
        )
    })
}

/// Turns every screen off except `device`, which is the virtual one.
pub fn alone(device: &str) -> Result<Arc<Worker>> {
    static ACTIVE: Shared = Mutex::new(None);
    share(&ACTIVE, device, || {
        Worker::launch(std::env::current_exe()?, &["alone-worker", device])
    })
}

/// Undoes what a power cut left behind. Does nothing after a normal end.
pub fn recover() {
    crate::flat_pointer::recover();
    if state(MUTED).is_ok_and(|ledger| ledger.exists()) {
        let restored = (|| -> Result<()> {
            use std::os::windows::process::CommandExt;
            let status = std::process::Command::new(capture_exe()?)
                .args(["--quiet", "restore"])
                .env("STREAM_QUIET_LEDGER", state(MUTED)?)
                .creation_flags(0x08000000)
                .status()?;
            ensure!(status.success(), "{status}");
            Ok(())
        })();
        if let Err(e) = restored {
            eprintln!("som deste computador não voltou — {e:#}");
        }
    }
    if let Ok(mark) = state(SCREENS)
        && mark.exists()
        && usual_screens()
    {
        let _ = std::fs::remove_file(mark);
    }
}

#[derive(Clone)]
struct Screens {
    paths: Vec<DISPLAYCONFIG_PATH_INFO>,
    modes: Vec<DISPLAYCONFIG_MODE_INFO>,
}
impl Screens {
    fn active() -> Result<Self> {
        // The arrangement can change between the two calls.
        for _ in 0..5 {
            let (mut paths, mut modes) = (0, 0);
            // SAFETY: both counts are valid for writing.
            let sized = unsafe {
                GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &raw mut paths, &raw mut modes)
            };
            ensure!(sized == 0, "arranjo de telas indisponível {sized}");
            let mut screens = Self {
                paths: vec![Default::default(); paths as usize],
                modes: vec![Default::default(); modes as usize],
            };
            // SAFETY: the counts are the lengths of the two buffers.
            let read = unsafe {
                QueryDisplayConfig(
                    QDC_ONLY_ACTIVE_PATHS,
                    &raw mut paths,
                    screens.paths.as_mut_ptr(),
                    &raw mut modes,
                    screens.modes.as_mut_ptr(),
                    null_mut(),
                )
            };
            if read == 0 {
                screens.paths.truncate(paths as usize);
                screens.modes.truncate(modes as usize);
                return Ok(screens);
            }
        }
        anyhow::bail!("arranjo de telas não parou de mudar")
    }

    /// The same arrangement with one screen, which becomes the main one.
    fn only(&self, keep: impl Fn(&DISPLAYCONFIG_PATH_INFO) -> bool) -> Result<Self> {
        let mut screens = self.clone();
        screens.paths.retain(keep);
        ensure!(screens.paths.len() == 1, "monitor virtual fora do arranjo");
        // SAFETY: the query without virtual modes always fills this member.
        let source = unsafe { screens.paths[0].sourceInfo.Anonymous.modeInfoIdx } as usize;
        let mode = screens
            .modes
            .get_mut(source)
            .filter(|m| m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE)
            .context("modo do monitor virtual ausente")?;
        // SAFETY: the type was checked above.
        let position = unsafe { &mut mode.Anonymous.sourceMode.position };
        (position.x, position.y) = (0, 0);
        Ok(screens)
    }

    /// Never saved: after a restart Windows goes back to the usual arrangement by itself.
    fn apply(&self) -> Result<()> {
        // SAFETY: the counts are the lengths of the two buffers.
        let status = unsafe {
            SetDisplayConfig(
                self.paths.len() as u32,
                self.paths.as_ptr(),
                self.modes.len() as u32,
                self.modes.as_ptr(),
                SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES,
            )
        };
        ensure!(status == 0, "arranjo de telas recusado {status}");
        Ok(())
    }
}

/// Goes back to the arrangement Windows keeps for the screens that are plugged in.
fn usual_screens() -> bool {
    [SDC_USE_DATABASE_CURRENT, SDC_TOPOLOGY_EXTEND]
        .into_iter()
        // SAFETY: these flags take no arrays.
        .any(|which| unsafe { SetDisplayConfig(0, null(), 0, null(), SDC_APPLY | which) } == 0)
}

fn shows(path: &DISPLAYCONFIG_PATH_INFO, device: &str) -> bool {
    let mut name = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
            size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
            adapterId: path.sourceInfo.adapterId,
            id: path.sourceInfo.id,
        },
        ..Default::default()
    };
    // SAFETY: the header holds the type and the size of the whole structure.
    let found = unsafe { DisplayConfigGetDeviceInfo(&raw mut name.header) } == 0;
    let end = name.viewGdiDeviceName.iter().position(|c| *c == 0);
    let text = String::from_utf16_lossy(&name.viewGdiDeviceName[..end.unwrap_or(32)]);
    found && text.eq_ignore_ascii_case(device)
}

pub fn alone_worker(device: &str) -> Result<()> {
    use std::io::{Read, Write};
    let before = Screens::active()?;
    let only = before.only(|path| shows(path, device))?;
    let mark = state(SCREENS)?;
    std::fs::write(&mark, b"")?;
    let applied = if before.paths.len() > 1 {
        only.apply()
    } else {
        Ok(())
    };
    if applied.is_ok() {
        let mut stdout = std::io::stdout().lock();
        // The host may be gone already. The screens still have to come back.
        let _ = stdout.write_all(b"READY\n").and_then(|()| stdout.flush());
        let _ = std::io::stdin().read(&mut [0u8; 1]);
    }
    // A screen may have been unplugged in the meantime.
    if before.apply().is_ok() || usual_screens() {
        let _ = std::fs::remove_file(mark);
    }
    applied
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arrangement() -> Screens {
        let mut paths = [DISPLAYCONFIG_PATH_INFO::default(); 2];
        let mut modes = [DISPLAYCONFIG_MODE_INFO::default(); 4];
        for (i, path) in paths.iter_mut().enumerate() {
            path.sourceInfo.id = i as u32;
            path.sourceInfo.Anonymous.modeInfoIdx = i as u32 * 2;
            modes[i * 2].infoType = DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE;
            modes[i * 2].Anonymous.sourceMode.position.x = i as i32 * 1920;
        }
        Screens {
            paths: paths.to_vec(),
            modes: modes.to_vec(),
        }
    }

    #[test]
    fn the_virtual_screen_becomes_the_main_one() {
        let before = arrangement();
        let only = before.only(|path| path.sourceInfo.id == 1).unwrap();
        assert_eq!(only.paths.len(), 1);
        // SAFETY: the entry is a source mode.
        let at = |s: &Screens| unsafe { s.modes[2].Anonymous.sourceMode.position.x };
        assert_eq!((at(&only), at(&before)), (0, 1920));
        assert!(before.only(|_| false).is_err());
        assert!(before.only(|_| true).is_err());
    }
}
