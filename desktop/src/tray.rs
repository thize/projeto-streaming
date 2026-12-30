//! The regular launcher owns one notification icon and one host per installation.
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    cell::Cell,
    hash::{DefaultHasher, Hash, Hasher},
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::{
            ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, WAIT_OBJECT_0, WPARAM,
        },
        System::{
            LibraryLoader::GetModuleHandleW,
            Threading::{CreateEventW, SetEvent, WaitForSingleObject},
        },
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    w,
};
mod startup;

const TRAY_MESSAGE: u32 = WM_APP + 1;
const ICON_ID: u32 = 1;
const RETRY_TIMER: usize = 0x5354;
const OPEN: usize = 1;
const SETTINGS: usize = 2;
const QUIT: usize = 3;
const LOGIN: usize = 4;
const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;

// A native menu may run inside GPUI's own event dispatch. Defer navigation to
// the launcher's next poll on the same thread, outside the window procedure.
thread_local! {
    static SETTINGS_REQUESTED: Cell<bool> = const { Cell::new(false) };
}

pub struct Tray {
    reopen: OwnedHandle,
    hwnd: HWND,
}

impl Tray {
    pub fn claim(background: bool) -> io::Result<Option<Self>> {
        // A named auto-reset event also covers a second launch during startup,
        // before the first window exists. Separate portable installs stay independent.
        let mut hash = DefaultHasher::new();
        std::env::current_exe()?.hash(&mut hash);
        let name: Vec<_> = format!("Local\\Stream.Launcher.{:016x}\0", hash.finish())
            .encode_utf16()
            .collect();
        // SAFETY: the event name is terminated, and the successful handle is owned once.
        unsafe {
            let handle = CreateEventW(null(), 0, 0, name.as_ptr());
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let existing = GetLastError() == ERROR_ALREADY_EXISTS;
            let reopen = OwnedHandle::from_raw_handle(handle);
            if existing {
                if !background && SetEvent(handle) == 0 {
                    return Err(io::Error::last_os_error());
                }
                return Ok(None);
            }
            Ok(Some(Self {
                reopen,
                hwnd: null_mut(),
            }))
        }
    }

    pub fn attach(mut self, window: &mut gpui::Window) -> Self {
        if let Ok(handle) = HasWindowHandle::window_handle(window)
            && let RawWindowHandle::Win32(win) = handle.as_raw()
        {
            self.hwnd = win.hwnd.get() as HWND;
            install(self.hwnd);
        } else {
            window.activate_window();
        }
        self
    }

    pub fn poll_settings(&self) -> bool {
        // SAFETY: this nonblocking wait borrows the event for the duration of the call.
        if unsafe { WaitForSingleObject(self.reopen.as_raw_handle(), 0) } == WAIT_OBJECT_0 {
            show(self.hwnd);
        }
        SETTINGS_REQUESTED.replace(false)
    }
}

fn install(hwnd: HWND) {
    // SAFETY: called on the GPUI window's owning thread. GPUI loads the same
    // resource for its window class. The system owns this LR_SHARED small icon.
    unsafe {
        let icon = LoadImageW(
            GetModuleHandleW(null()),
            std::ptr::without_provenance(1),
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_SHARED,
        );
        let created = RegisterWindowMessageW(w!("TaskbarCreated"));
        if icon.is_null()
            || created == 0
            || SetWindowSubclass(hwnd, Some(window_proc), created as usize, icon as usize) == 0
        {
            crate::session_log::info("launcher", "notification icon unavailable");
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            return;
        }
        SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, icon as isize);
        register(hwnd, icon);
    }
}

fn data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: ICON_ID,
        ..Default::default()
    }
}

fn register(hwnd: HWND, icon: HICON) -> bool {
    let mut info = data(hwnd);
    info.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
    info.hIcon = icon;
    info.uCallbackMessage = TRAY_MESSAGE;
    for (dst, src) in info.szTip.iter_mut().zip("Stream".encode_utf16()) {
        *dst = src;
    }
    // SAFETY: Explorer copies the initialized data synchronously. TaskbarCreated
    // also fires on DPI changes where the old icon can still be registered.
    unsafe {
        if Shell_NotifyIconW(NIM_MODIFY, &info) == 0 {
            if Shell_NotifyIconW(NIM_ADD, &info) == 0 {
                SetTimer(hwnd, RETRY_TIMER, 3000, None);
                if IsWindowVisible(hwnd) == 0 {
                    ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                }
                return false;
            }
            info.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            Shell_NotifyIconW(NIM_SETVERSION, &info);
        }
        KillTimer(hwnd, RETRY_TIMER);
    }
    true
}

fn show(hwnd: HWND) {
    // SAFETY: only the launcher's own top-level window is used.
    unsafe {
        ShowWindow(
            hwnd,
            if IsIconic(hwnd) != 0 {
                SW_RESTORE
            } else {
                SW_SHOW
            },
        );
        // STARTF_USESHOWWINDOW can override the first ShowWindow with SW_HIDE
        // when the app was launched in the background at login.
        if IsWindowVisible(hwnd) == 0 {
            ShowWindow(hwnd, SW_SHOW);
        }
        SetForegroundWindow(hwnd);
    }
}

fn menu(hwnd: HWND, mut point: POINT) -> usize {
    // SAFETY: the menu and its strings outlive the modal call. The owner is
    // brought to the foreground so clicking elsewhere dismisses the menu.
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return OPEN;
        }
        AppendMenuW(menu, MF_STRING, OPEN, w!("Abrir Stream"));
        AppendMenuW(menu, MF_STRING, SETTINGS, w!("Configurações"));
        let login_flags = match startup::enabled() {
            Ok(true) => MF_CHECKED,
            Ok(false) => MF_UNCHECKED,
            Err(_) => MF_GRAYED,
        };
        AppendMenuW(
            menu,
            MF_STRING | login_flags,
            LOGIN,
            w!("Iniciar com o Windows"),
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, MF_STRING, QUIT, w!("Sair do Stream"));
        SetMenuDefaultItem(menu, OPEN as u32, 0);
        if point.x == -1 && point.y == -1 {
            GetCursorPos(&mut point);
        }
        SetForegroundWindow(hwnd);
        let command = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
            point.x,
            point.y,
            0,
            hwnd,
            null(),
        );
        DestroyMenu(menu);
        PostMessageW(hwnd, WM_NULL, 0, 0);
        if command == 0 {
            Shell_NotifyIconW(NIM_SETFOCUS, &data(hwnd));
        }
        command as usize
    }
}

fn detach(hwnd: HWND, id: usize) {
    // SAFETY: the callback, ID and shell identifier match the owning window.
    unsafe {
        RemoveWindowSubclass(hwnd, Some(window_proc), id);
        KillTimer(hwnd, RETRY_TIMER);
        Shell_NotifyIconW(NIM_DELETE, &data(hwnd));
    }
}

// Version 4 packs the icon ID into the high word. Only use raw button
// releases as a fallback when Explorer did not accept NIM_SETVERSION.
fn tray_event(lp: LPARAM) -> u32 {
    let event = lp as u32 & 0xffff;
    match (lp as u32 >> 16, event) {
        (ICON_ID, NIN_SELECT | NIN_KEYSELECT | WM_CONTEXTMENU)
        | (0, WM_LBUTTONUP | WM_RBUTTONUP) => event,
        _ => WM_NULL,
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    created: usize,
    icon: usize,
) -> LRESULT {
    // SAFETY: comctl32 supplies our subclass ID and shared icon. Keep GPUI's
    // original procedure for all other events, including the final WM_CLOSE.
    unsafe {
        match msg {
            WM_CLOSE if register(hwnd, icon as HICON) => {
                ShowWindow(hwnd, SW_HIDE);
                return 0;
            }
            WM_DESTROY => detach(hwnd, created),
            TRAY_MESSAGE => {
                let command = match tray_event(lp) {
                    NIN_SELECT | NIN_KEYSELECT | WM_LBUTTONUP => OPEN,
                    WM_CONTEXTMENU => menu(
                        hwnd,
                        POINT {
                            x: wp as i16 as i32,
                            y: (wp >> 16) as i16 as i32,
                        },
                    ),
                    WM_RBUTTONUP => menu(hwnd, POINT { x: -1, y: -1 }),
                    _ => return 0,
                };
                match command {
                    OPEN | SETTINGS => {
                        SETTINGS_REQUESTED.set(command == SETTINGS);
                        show(hwnd);
                    }
                    LOGIN => {
                        if let Err(e) = startup::toggle() {
                            crate::session_log::info("launcher", &format!("login: {e}"));
                            MessageBoxW(
                                hwnd,
                                w!("Não foi possível mudar a inicialização com o Windows."),
                                w!("Stream"),
                                MB_ICONWARNING,
                            );
                        }
                    }
                    QUIT => {
                        detach(hwnd, created);
                        PostMessageW(hwnd, WM_CLOSE, 0, 0);
                    }
                    _ => {}
                }
                return 0;
            }
            _ if msg as usize == created || (msg == WM_TIMER && wp == RETRY_TIMER) => {
                register(hwnd, icon as HICON);
                return 0;
            }
            _ => {}
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_action_per_click_even_when_the_shell_sends_both_events() {
        let v4 = |event| ((ICON_ID << 16) | event) as LPARAM;
        for event in [NIN_SELECT, NIN_KEYSELECT, WM_CONTEXTMENU] {
            assert_eq!(tray_event(v4(event)), event);
        }
        for event in [WM_LBUTTONUP, WM_RBUTTONUP] {
            assert_eq!(tray_event(v4(event)), WM_NULL);
            assert_eq!(tray_event(event as LPARAM), event);
        }
    }

    #[test]
    fn a_second_launch_signals_the_first_even_before_window_creation() {
        let first = Tray::claim(false).unwrap().unwrap();
        assert!(Tray::claim(true).unwrap().is_none());
        // A delayed login launch must not bring an already running app to the front.
        assert!(!first.poll_settings());
        assert!(Tray::claim(false).unwrap().is_none());
        // SAFETY: both waits borrow the same live event.
        unsafe {
            assert_eq!(
                WaitForSingleObject(first.reopen.as_raw_handle(), 0),
                WAIT_OBJECT_0
            );
            assert_eq!(
                WaitForSingleObject(first.reopen.as_raw_handle(), 0),
                windows_sys::Win32::Foundation::WAIT_TIMEOUT
            );
        }
        drop(first);
        assert!(Tray::claim(false).unwrap().is_some());
    }
}
