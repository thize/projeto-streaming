//! Share the per-user Startup shortcut with windows/setup/Stream.iss.
use anyhow::{Result, ensure};
use std::{
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        System::Com::{
            CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IPersistFile, STGM_READ,
        },
        UI::{
            Shell::{
                FOLDERID_Startup, IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellLink,
            },
            WindowsAndMessaging::SW_SHOWMINNOACTIVE,
        },
    },
    core::{HSTRING, Interface, w},
};

fn shortcut() -> Result<PathBuf> {
    // SAFETY: the shell allocates a terminated path. Copy it before releasing it.
    unsafe {
        let folder = SHGetKnownFolderPath(&FOLDERID_Startup, KF_FLAG_DEFAULT, None)?;
        let path = OsString::from_wide(folder.as_wide());
        CoTaskMemFree(Some(folder.0.cast()));
        Ok(PathBuf::from(path).join("Stream.lnk"))
    }
}

fn link() -> Result<IShellLinkW> {
    // SAFETY: GPUI initializes OLE on the window thread that handles the menu.
    Ok(unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)? })
}

fn owned(path: &Path, exe: &Path) -> Result<bool> {
    if !path.try_exists()? {
        return Ok(false);
    }
    let link = link()?;
    let mut buf = [0u16; 260];
    // SAFETY: the link and filename outlive Load. GetPath takes a bounded
    // buffer and does not need file metadata or interactive resolution.
    unsafe {
        link.cast::<IPersistFile>()?
            .Load(&HSTRING::from(path.as_os_str()), STGM_READ)?;
        link.GetPath(&mut buf, std::ptr::null_mut(), 0)?;
    }
    let len = buf.iter().position(|&ch| ch == 0).unwrap_or(buf.len());
    let target = PathBuf::from(OsString::from_wide(&buf[..len]));
    // The shell can expand 8.3 components in a shortcut's target.
    let matches = |expected: &Path| {
        target == expected
            || matches!((target.canonicalize(), expected.canonicalize()), (Ok(a), Ok(b)) if a == b)
    };
    ensure!(
        matches(exe) || matches(&exe.with_file_name("Iniciar.cmd")),
        "Startup shortcut belongs to another installation"
    );
    Ok(true)
}

fn toggle_at(path: &Path, exe: &Path) -> Result<()> {
    if owned(path, exe)? {
        std::fs::remove_file(path)?;
        return Ok(());
    }
    let link = link()?;
    let script = exe.with_file_name("Iniciar.cmd");
    let icon = exe.with_file_name("Stream.ico");
    // SAFETY: these calls copy their input strings into the local COM object.
    unsafe {
        // Packaged builds probe the encoder before launching. Standalone
        // development builds can start directly from the executable.
        if script.is_file() {
            link.SetPath(&HSTRING::from(script.as_os_str()))?;
            link.SetShowCmd(SW_SHOWMINNOACTIVE)?;
        } else {
            link.SetPath(&HSTRING::from(exe.as_os_str()))?;
        }
        link.SetWorkingDirectory(&HSTRING::from(exe.parent().unwrap().as_os_str()))?;
        link.SetArguments(w!("--tray"))?;
        let icon = if icon.is_file() { icon.as_path() } else { exe };
        link.SetIconLocation(&HSTRING::from(icon.as_os_str()), 0)?;
        link.cast::<IPersistFile>()?
            .Save(&HSTRING::from(path.as_os_str()), true)?;
    }
    Ok(())
}

pub(super) fn enabled() -> Result<bool> {
    owned(&shortcut()?, &std::env::current_exe()?)
}

pub(super) fn toggle() -> Result<()> {
    toggle_at(&shortcut()?, &std::env::current_exe()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

    #[test]
    fn startup_respects_installer_and_portable_copies() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("Stream tray {}", std::process::id()));
        std::fs::create_dir(&dir)?;
        let exe = dir.join("launcher.exe");
        std::fs::write(&exe, "")?;
        let path = dir.join("Stream.lnk");
        let script = dir.join("Iniciar.cmd");
        // SAFETY: this test thread owns its COM apartment and only writes
        // links inside its own temporary directory.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            for packaged in [false, true] {
                if packaged {
                    std::fs::write(&script, "")?;
                }
                assert!(!owned(&path, &exe)?);
                toggle_at(&path, &exe)?;
                assert!(owned(&path, &exe)?);
                assert!(toggle_at(&path, &dir.join("other/launcher.exe")).is_err());
                let link = link()?;
                link.cast::<IPersistFile>()?
                    .Load(&HSTRING::from(path.as_os_str()), STGM_READ)?;
                let mut args = [0; 16];
                link.GetArguments(&mut args)?;
                assert_eq!(&args[..7], "--tray\0".encode_utf16().collect::<Vec<_>>());
                let mut target = [0; 260];
                link.GetPath(&mut target, std::ptr::null_mut(), 0)?;
                let len = target.iter().position(|&ch| ch == 0).unwrap();
                let expected = if packaged { &script } else { &exe };
                let actual = PathBuf::from(OsString::from_wide(&target[..len]));
                assert_eq!(actual.canonicalize()?, expected.canonicalize()?);
                toggle_at(&path, &exe)?;
                assert!(!path.exists());
            }
            CoUninitialize();
        }
        std::fs::remove_file(script)?;
        std::fs::remove_file(exe)?;
        std::fs::remove_dir(dir)?;
        Ok(())
    }
}
