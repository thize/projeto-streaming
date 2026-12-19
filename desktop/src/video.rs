use anyhow::{Context, Result, ensure};
use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
pub fn run() -> Result<()> {
    use crate::health::{Session, Stage};
    let mut report = Session::start("video", Stage::Adapter);
    let path = std::env::current_exe()?
        .with_file_name("native")
        .join("stream_video.dll");
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: The isolated player loads only the sibling bridge and system libraries.
    // No module unload while the player or a libav worker may still be running.
    let module = unsafe {
        LoadLibraryExW(
            wide.as_ptr(),
            std::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    };
    ensure!(
        !module.is_null(),
        "Falha ao carregar o adaptador D3D11: {}",
        std::io::Error::last_os_error()
    );
    // SAFETY: windows/native.cpp exports this exact C entry point.
    let play: unsafe extern "C" fn() -> i32 = unsafe {
        let symbol = GetProcAddress(module, c"stream_play".as_ptr().cast())
            .context("stream_play ausente")?;
        std::mem::transmute(symbol)
    };
    report.stage(Stage::Decode);
    let result = unsafe { play() };
    ensure!(result == 0, "player D3D11 encerrou com código {result}");
    report.success();
    Ok(())
}
