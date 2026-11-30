// Windows look-and-feel glue. Other platforms get neutral defaults so the UI
// can be built and screenshotted on Linux CI.
use slint::Color;

pub struct HighContrast {
    pub window: Color,
    pub control: Color,
    pub window_text: Color,
    pub gray_text: Color,
    pub highlight: Color,
    pub hot_track: Color,
    pub highlight_text: Color,
}

pub struct Look {
    pub dark: bool,
    pub high_contrast: Option<HighContrast>,
    pub reduce_motion: bool,
}

/// The window's native handle as a number, for prompts that should sit in front of it.
#[cfg(not(windows))]
pub fn window_handle(_: &slint::Window) -> isize {
    0
}

#[cfg(not(windows))]
pub fn system_look() -> Look {
    Look { dark: false, high_contrast: None, reduce_motion: false }
}

#[cfg(not(windows))]
pub fn computer_name() -> String {
    std::env::var("HOSTNAME").unwrap_or_else(|_| "이 PC".into())
}

#[cfg(not(windows))]
pub fn style_title_bar(_: &slint::Window, _: Color, _: Color, _: bool) {}

#[cfg(not(windows))]
pub fn open(target: &str) -> Result<(), String> {
    std::process::Command::new("xdg-open").arg(target).spawn().map(drop).map_err(|e| e.to_string())
}

#[cfg(not(windows))]
pub fn save_file_dialog(_: &slint::Window, default_name: &str) -> Option<std::path::PathBuf> {
    Some(std::env::temp_dir().join(default_name))
}

/// Held for the life of the process; `None` when another Freshet runs.
#[cfg(not(windows))]
pub fn single_instance() -> Option<()> {
    Some(())
}

#[cfg(not(windows))]
pub fn alert(text: &str) {
    eprintln!("{text}");
}

#[cfg(not(windows))]
pub fn taskbar_progress(_: &slint::Window, _: Option<(u64, u64)>) {}

#[cfg(not(windows))]
pub fn notify(_: &slint::Window, _: &str, _: &str) -> bool {
    false
}

#[cfg(not(windows))]
pub fn clear_notification(_: &slint::Window) {}

/// Flashes the taskbar button when the window isn't the active one.
pub fn attention(window: &slint::Window) {
    use slint::winit_030::WinitWindowAccessor;
    use slint::winit_030::winit::window::UserAttentionType;
    window.with_winit_window(|w| w.request_user_attention(Some(UserAttentionType::Informational)));
}

#[cfg(windows)]
mod win {
    use super::*;
    use slint::winit_030::WinitWindowAccessor;
    use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::{COLORREF, HWND};
    use windows::Win32::Graphics::Dwm::{
        DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
    };
    use windows::Win32::Graphics::Gdi::{
        COLOR_3DFACE, COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_HOTLIGHT, COLOR_WINDOW,
        COLOR_WINDOWTEXT, GetSysColor, SYS_COLOR_INDEX,
    };
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows::Win32::System::SystemInformation::{ComputerNameDnsHostname, GetComputerNameExW};
    use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
    use windows::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    };
    use windows::core::{BOOL, PWSTR, w};

    fn sys(index: SYS_COLOR_INDEX) -> Color {
        let c = unsafe { GetSysColor(index) };
        Color::from_rgb_u8((c & 0xFF) as u8, ((c >> 8) & 0xFF) as u8, ((c >> 16) & 0xFF) as u8)
    }

    fn apps_use_light_theme() -> bool {
        let mut value: u32 = 1;
        let mut size = std::mem::size_of::<u32>() as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
                w!("AppsUseLightTheme"),
                RRF_RT_REG_DWORD,
                None,
                Some(&mut value as *mut u32 as *mut _),
                Some(&mut size),
            )
        };
        status.is_err() || value != 0
    }

    pub fn system_look() -> Look {
        let mut hc = HIGHCONTRASTW { cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
        let hc_on = unsafe {
            SystemParametersInfoW(
                SPI_GETHIGHCONTRAST,
                hc.cbSize,
                Some(&mut hc as *mut _ as *mut _),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        }
        .is_ok()
            && hc.dwFlags.contains(HCF_HIGHCONTRASTON);
        let mut animate = BOOL(1);
        let _ = unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some(&mut animate as *mut _ as *mut _),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        };
        Look {
            dark: !apps_use_light_theme(),
            reduce_motion: !animate.as_bool(),
            high_contrast: hc_on.then(|| HighContrast {
                window: sys(COLOR_WINDOW),
                control: sys(COLOR_3DFACE),
                window_text: sys(COLOR_WINDOWTEXT),
                gray_text: sys(COLOR_GRAYTEXT),
                highlight: sys(COLOR_HIGHLIGHT),
                hot_track: sys(COLOR_HOTLIGHT),
                highlight_text: sys(COLOR_HIGHLIGHTTEXT),
            }),
        }
    }

    pub fn computer_name() -> String {
        let mut buf = [0u16; 256];
        let mut len = buf.len() as u32;
        match unsafe { GetComputerNameExW(ComputerNameDnsHostname, Some(PWSTR(buf.as_mut_ptr())), &mut len) } {
            Ok(()) => String::from_utf16_lossy(&buf[..len as usize]),
            Err(_) => "이 PC".into(),
        }
    }

    fn colorref(c: Color) -> COLORREF {
        COLORREF(c.red() as u32 | (c.green() as u32) << 8 | (c.blue() as u32) << 16)
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn hwnd(window: &slint::Window) -> Option<HWND> {
        window.with_winit_window(|w| match w.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(h) => Some(HWND(h.hwnd.get() as *mut _)),
            _ => None,
        })?
    }

    pub fn window_handle(window: &slint::Window) -> isize {
        hwnd(window).map_or(0, |h| h.0 as isize)
    }

    /// Opens a file, folder or URL with its default handler. Callers pass
    /// only paths Freshet owns or fixed addresses, never text it has read.
    pub fn open(target: &str) -> Result<(), String> {
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let target = wide(target);
        let r = unsafe { ShellExecuteW(None, w!("open"), windows::core::PCWSTR(target.as_ptr()), None, None, SW_SHOWNORMAL) };
        // ShellExecute reports success as a value above 32.
        if r.0 as isize > 32 { Ok(()) } else { Err(format!("열지 못했습니다 (코드 {}).", r.0 as isize)) }
    }

    pub fn save_file_dialog(window: &slint::Window, default_name: &str) -> Option<std::path::PathBuf> {
        use windows::Win32::UI::Controls::Dialogs::{GetSaveFileNameW, OFN_EXPLORER, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW};
        let mut file = [0u16; 1024];
        let name: Vec<u16> = default_name.encode_utf16().take(file.len() - 1).collect();
        file[..name.len()].copy_from_slice(&name);
        let filter = wide("CSV 파일 (*.csv)\0*.csv\0");
        let ext = wide("csv");
        let mut ofn = OPENFILENAMEW {
            lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: hwnd(window).unwrap_or_default(),
            lpstrFilter: windows::core::PCWSTR(filter.as_ptr()),
            lpstrFile: PWSTR(file.as_mut_ptr()),
            nMaxFile: file.len() as u32,
            lpstrDefExt: windows::core::PCWSTR(ext.as_ptr()),
            Flags: OFN_EXPLORER | OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
            ..Default::default()
        };
        if !unsafe { GetSaveFileNameW(&mut ofn) }.as_bool() {
            return None;
        }
        let len = file.iter().position(|&c| c == 0).unwrap_or(file.len());
        Some(std::path::PathBuf::from(String::from_utf16_lossy(&file[..len])))
    }

    pub struct Instance(windows::Win32::Foundation::HANDLE);

    impl Drop for Instance {
        fn drop(&mut self) {
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(self.0);
            }
        }
    }

    /// The same per-user mutex name as 1.x, so 1.x and 2.0 never run together.
    pub fn single_instance() -> Option<Instance> {
        use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
        use windows::Win32::System::Threading::CreateMutexW;
        let user = std::env::var("USERNAME").unwrap_or_default();
        let name = wide(&format!("Local\\Freshet-{user}"));
        let handle = unsafe { CreateMutexW(None, true, windows::core::PCWSTR(name.as_ptr())) }.ok()?;
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(handle);
            }
            return None;
        }
        Some(Instance(handle))
    }

    /// A plain system message, for when the window itself cannot be shown.
    pub fn alert(text: &str) {
        use windows::Win32::UI::WindowsAndMessaging::{MB_ICONINFORMATION, MB_OK, MessageBoxW};
        let text = wide(text);
        unsafe {
            MessageBoxW(None, windows::core::PCWSTR(text.as_ptr()), w!("Freshet"), MB_OK | MB_ICONINFORMATION);
        }
    }

    // Keep the native frame (snap layouts, resize, accessibility) and only tint it.
    pub fn style_title_bar(window: &slint::Window, caption: Color, text: Color, dark: bool) {
        window.with_winit_window(|w| {
            let Ok(handle) = w.window_handle() else {
                return;
            };
            let RawWindowHandle::Win32(h) = handle.as_raw() else {
                return;
            };
            let hwnd = HWND(h.hwnd.get() as *mut _);
            let dark = BOOL::from(dark);
            let caption = colorref(caption);
            let text = colorref(text);
            unsafe {
                let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as *const _, 4);
                // Windows 10 ignores these two; the frame then stays the system default.
                let _ = DwmSetWindowAttribute(hwnd, DWMWA_CAPTION_COLOR, &caption as *const _ as *const _, 4);
                let _ = DwmSetWindowAttribute(hwnd, DWMWA_TEXT_COLOR, &text as *const _ as *const _, 4);
            }
        });
    }

    /// The run's progress on the taskbar button; `None` clears it.
    pub fn taskbar_progress(window: &slint::Window, progress: Option<(u64, u64)>) {
        use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
        use windows::Win32::UI::Shell::{ITaskbarList3, TBPF_NOPROGRESS, TBPF_NORMAL, TaskbarList};
        let Some(hwnd) = hwnd(window) else { return };
        unsafe {
            // winit has already set up COM on this thread.
            let Ok(list) = CoCreateInstance::<_, ITaskbarList3>(&TaskbarList, None, CLSCTX_INPROC_SERVER) else {
                return;
            };
            if list.HrInit().is_err() {
                return;
            }
            let _ = match progress {
                Some((done, total)) => list.SetProgressState(hwnd, TBPF_NORMAL).and_then(|_| list.SetProgressValue(hwnd, done, total.max(1))),
                None => list.SetProgressState(hwnd, TBPF_NOPROGRESS),
            };
        }
    }

    const TRAY_ID: u32 = 1;

    fn fill(dst: &mut [u16], text: &str) {
        let room = dst.len() - 1;
        for (d, c) in dst.iter_mut().zip(text.encode_utf16().take(room)) {
            *d = c;
        }
    }

    /// A Windows notification, shown only while another window is in front.
    /// It needs a notification-area icon; `clear_notification` takes it away.
    pub fn notify(window: &slint::Window, title: &str, text: &str) -> bool {
        use windows::Win32::Foundation::HINSTANCE;
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::UI::Shell::{NIF_ICON, NIF_INFO, NIF_TIP, NIIF_USER, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW};
        use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, LoadIconW};
        let Some(hwnd) = hwnd(window) else {
            return false;
        };
        if unsafe { GetForegroundWindow() } == hwnd {
            return false;
        }
        let Ok(module) = (unsafe { GetModuleHandleW(None) }) else {
            return false;
        };
        // The exe's own icon (resource 1, see build.rs).
        let icon = unsafe { LoadIconW(Some(HINSTANCE(module.0)), windows::core::PCWSTR(1 as *const u16)) }.unwrap_or_default();
        let mut data = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_ID,
            uFlags: NIF_ICON | NIF_TIP | NIF_INFO,
            hIcon: icon,
            dwInfoFlags: NIIF_USER,
            ..Default::default()
        };
        fill(&mut data.szTip, "Freshet");
        fill(&mut data.szInfoTitle, title);
        fill(&mut data.szInfo, text);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &data);
            Shell_NotifyIconW(NIM_ADD, &data).as_bool()
        }
    }

    pub fn clear_notification(window: &slint::Window) {
        use windows::Win32::UI::Shell::{NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW};
        let Some(hwnd) = hwnd(window) else { return };
        let data = NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: TRAY_ID, ..Default::default() };
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &data);
        }
    }
}

#[cfg(windows)]
pub use win::{alert, clear_notification, computer_name, notify, open, save_file_dialog, single_instance, style_title_bar, system_look, taskbar_progress, window_handle};
