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

/// What the in-window caption buttons should show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CaptionState {
    /// 0 none, 1 minimize, 2 maximize, 3 close (as `Caption.hover` in caption.slint).
    pub hover: i32,
    pub pressed: i32,
    pub active: bool,
    pub maximized: bool,
}

/// Other platforms keep the system frame.
#[cfg(not(windows))]
pub fn custom_caption(_: &slint::Window, _: impl Fn(CaptionState) + 'static) -> bool {
    false
}

#[cfg(not(windows))]
pub fn caption_command(_: &slint::Window, _: i32) {}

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
    static DWM_ERROR_LOGGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    fn is_dwm_unsupported(err: &windows::core::Error) -> bool {
        use windows::Win32::Foundation::{E_INVALIDARG, E_NOTIMPL, ERROR_NOT_SUPPORTED};
        let code = err.code();
        code == E_INVALIDARG || code == E_NOTIMPL || code == windows::core::HRESULT::from_win32(ERROR_NOT_SUPPORTED.0)
    }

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
                let dark_result = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as *const _, 4);
                // Windows 10 ignores these two; the frame then stays the system default.
                let caption_result = DwmSetWindowAttribute(hwnd, DWMWA_CAPTION_COLOR, &caption as *const _ as *const _, 4);
                let text_result = DwmSetWindowAttribute(hwnd, DWMWA_TEXT_COLOR, &text as *const _ as *const _, 4);
                if let Some(path) = crate::CAPTION_LOG.get() {
                    let errors: Vec<_> = [("dark", dark_result), ("caption", caption_result), ("text", text_result)]
                        .into_iter()
                        .filter_map(|(name, result)| match result {
                            Err(e) if !is_dwm_unsupported(&e) => Some(format!("{name}: {e}")),
                            _ => None,
                        })
                        .collect();
                    if !errors.is_empty() && !DWM_ERROR_LOGGED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                        crate::log_caption_failure(path, &format!("DWM {}", errors.join(", ")));
                    }
                }
            }
        });
    }

    // ---- Title bar ----
    // The client area grows over the caption, as in Windows 11 Settings, Terminal or
    // VS Code, while the window keeps its native frame: shadow, resize edges, Aero Snap
    // and the system menu all stay Windows' own. Hit-testing reports the drawn buttons
    // as the system ones, so hovering maximize still opens snap layouts; their clicks
    // come back here and go out as the usual system commands.

    use std::cell::{Cell, RefCell};
    use std::sync::atomic::{AtomicIsize, Ordering};
    use windows::Win32::Foundation::{LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging as wm;

    /// Logical sizes; caption.slint draws with the same ones.
    const CAPTION_HEIGHT: f64 = 40.0;
    const BUTTON_WIDTH: f64 = 46.0;

    // ponytail: 단일 창 전제, 다중 창이면 HWND별 상태로
    static PREV_PROC: AtomicIsize = AtomicIsize::new(0);

    type CaptionSink = Box<dyn Fn(CaptionState)>;

    thread_local! {
        static CAPTION: Cell<CaptionState> = Cell::new(CaptionState { active: true, ..Default::default() });
        static CAPTION_SINK: RefCell<Option<CaptionSink>> = RefCell::new(None);
    }

    /// Takes over drawing the caption, or returns an error while retaining the system frame.
    pub fn custom_caption(window: &slint::Window, sink: impl Fn(CaptionState) + 'static) -> Result<(), String> {
        let hwnd = hwnd(window).ok_or("Win32 HWND를 얻지 못했습니다")?;
        if PREV_PROC.load(Ordering::Relaxed) != 0 {
            return Err("이미 설치된 창 프로시저가 있습니다".into());
        }
        CAPTION_SINK.with(|s| *s.borrow_mut() = Some(Box::new(sink)));
        unsafe {
            let prev = wm::SetWindowLongPtrW(hwnd, wm::GWLP_WNDPROC, caption_proc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT as usize as isize);
            if prev == 0 {
                let error = windows::Win32::Foundation::GetLastError();
                CAPTION_SINK.with(|s| *s.borrow_mut() = None);
                return Err(format!("SetWindowLongPtrW: {error:?}"));
            }
            PREV_PROC.store(prev, Ordering::Relaxed);
            set_caption(|c| {
                c.maximized = wm::IsZoomed(hwnd).as_bool();
                c.active = wm::GetForegroundWindow() == hwnd;
            });
            // Asks for WM_NCCALCSIZE again, now answered by caption_proc.
            if let Err(e) = wm::SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                wm::SWP_FRAMECHANGED | wm::SWP_NOMOVE | wm::SWP_NOSIZE | wm::SWP_NOZORDER | wm::SWP_NOACTIVATE | wm::SWP_NOOWNERZORDER,
            ) {
                wm::SetWindowLongPtrW(hwnd, wm::GWLP_WNDPROC, prev);
                PREV_PROC.store(0, Ordering::Relaxed);
                CAPTION_SINK.with(|s| *s.borrow_mut() = None);
                return Err(format!("SetWindowPos(SWP_FRAMECHANGED): {e}"));
            }
        }
        Ok(())
    }

    /// Minimize, maximize/restore or close, as the system buttons would (1, 2, 3).
    pub fn caption_command(window: &slint::Window, kind: i32) {
        if let Some(hwnd) = hwnd(window) {
            post_command(hwnd, kind);
        }
    }

    fn post_command(hwnd: HWND, kind: i32) {
        let command = match kind {
            1 => wm::SC_MINIMIZE,
            2 if unsafe { wm::IsZoomed(hwnd) }.as_bool() => wm::SC_RESTORE,
            2 => wm::SC_MAXIMIZE,
            3 => wm::SC_CLOSE,
            _ => return,
        };
        unsafe {
            let _ = wm::PostMessageW(Some(hwnd), wm::WM_SYSCOMMAND, WPARAM(command as usize), LPARAM(0));
        }
    }

    /// Updates the state and hands it to the UI on its next turn, not from inside the
    /// window procedure, where winit or Slint may be partway through something.
    fn set_caption(change: impl FnOnce(&mut CaptionState)) {
        let before = CAPTION.with(Cell::get);
        let mut after = before;
        change(&mut after);
        if after == before {
            return;
        }
        CAPTION.with(|c| c.set(after));
        let _ = slint::invoke_from_event_loop(move || {
            CAPTION_SINK.with(|s| {
                if let Some(sink) = s.borrow().as_ref() {
                    sink(after);
                }
            })
        });
    }

    fn dpi_metric(hwnd: HWND, index: wm::SYSTEM_METRICS_INDEX) -> i32 {
        use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
        unsafe { GetSystemMetricsForDpi(index, GetDpiForWindow(hwnd)) }
    }

    /// The resize edge's thickness, which the caption used to hold at the top.
    fn frame_thickness(hwnd: HWND) -> i32 {
        dpi_metric(hwnd, wm::SM_CYFRAME) + dpi_metric(hwnd, wm::SM_CXPADDEDBORDER)
    }

    /// The caption button under a hit-test code: 1 minimize, 2 maximize, 3 close, 0 none.
    fn button_of(hit: usize) -> i32 {
        match hit as u32 {
            wm::HTMINBUTTON => 1,
            wm::HTMAXBUTTON => 2,
            wm::HTCLOSE => 3,
            _ => 0,
        }
    }

    /// What lies under a point in the client area's top strip, if anything special.
    fn caption_hit(hwnd: HWND, lparam: LPARAM) -> Option<u32> {
        use windows::Win32::Graphics::Gdi::ScreenToClient;
        use windows::Win32::UI::HiDpi::GetDpiForWindow;
        let mut pt = POINT { x: (lparam.0 & 0xFFFF) as i16 as i32, y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32 };
        let mut client = RECT::default();
        unsafe {
            if !ScreenToClient(hwnd, &mut pt).as_bool() || wm::GetClientRect(hwnd, &mut client).is_err() {
                return None;
            }
        }
        let scale = unsafe { GetDpiForWindow(hwnd) }.max(96) as f64 / 96.0;
        if pt.y < 0 || pt.y >= (CAPTION_HEIGHT * scale).round() as i32 {
            return None;
        }
        let maximized = unsafe { wm::IsZoomed(hwnd) }.as_bool();
        let edge = frame_thickness(hwnd);
        let from_right = client.right - pt.x;
        if !maximized && pt.y < edge {
            return Some(if pt.x < edge {
                wm::HTTOPLEFT
            } else if from_right <= edge {
                wm::HTTOPRIGHT
            } else {
                wm::HTTOP
            });
        }
        let button = (BUTTON_WIDTH * scale).round() as i32;
        Some(match from_right {
            r if r > 0 && r <= button => wm::HTCLOSE,
            r if r > button && r <= 2 * button => wm::HTMAXBUTTON,
            r if r > 2 * button && r <= 3 * button => wm::HTMINBUTTON,
            _ => wm::HTCAPTION,
        })
    }

    unsafe extern "system" fn caption_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent};
        // SAFETY: PREV_PROC holds the procedure this one replaced, set before it was installed.
        let prev: wm::WNDPROC = unsafe { std::mem::transmute::<isize, wm::WNDPROC>(PREV_PROC.load(Ordering::Relaxed)) };
        let call = |w: WPARAM, l: LPARAM| unsafe {
            if prev.is_some() { wm::CallWindowProcW(prev, hwnd, msg, w, l) } else { wm::DefWindowProcW(hwnd, msg, w, l) }
        };
        match msg {
            // Keep the side and bottom edges, give the top to the client area. A
            // maximized window hangs over the screen edge by the frame, so skip that.
            wm::WM_NCCALCSIZE if wparam.0 != 0 => {
                // SAFETY: with wparam TRUE, lparam points at NCCALCSIZE_PARAMS.
                let params = unsafe { &mut *(lparam.0 as *mut wm::NCCALCSIZE_PARAMS) };
                let top = params.rgrc[0].top;
                let result = call(wparam, lparam);
                let maximized = unsafe { wm::IsZoomed(hwnd) }.as_bool();
                params.rgrc[0].top = top + if maximized { frame_thickness(hwnd) } else { 0 };
                result
            }
            wm::WM_NCHITTEST => {
                let hit = call(wparam, lparam);
                if hit.0 != wm::HTCLIENT as isize {
                    return hit;
                }
                match caption_hit(hwnd, lparam) {
                    Some(h) => LRESULT(h as isize),
                    None => hit,
                }
            }
            wm::WM_NCMOUSEMOVE => {
                let kind = button_of(wparam.0);
                set_caption(|c| {
                    c.hover = kind;
                    if c.pressed != kind {
                        c.pressed = 0;
                    }
                });
                if kind != 0 {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE | TME_NONCLIENT,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    unsafe {
                        let _ = TrackMouseEvent(&mut track);
                    }
                }
                // Passed on: over maximize, this is what opens Windows 11 snap layouts.
                call(wparam, lparam)
            }
            wm::WM_NCMOUSELEAVE => {
                set_caption(|c| {
                    c.hover = 0;
                    c.pressed = 0;
                });
                call(wparam, lparam)
            }
            // Taken here: the default handling would draw the old system buttons.
            wm::WM_NCLBUTTONDOWN | wm::WM_NCLBUTTONDBLCLK if button_of(wparam.0) != 0 => {
                let kind = button_of(wparam.0);
                set_caption(|c| {
                    c.hover = kind;
                    c.pressed = kind;
                });
                LRESULT(0)
            }
            wm::WM_NCLBUTTONUP if button_of(wparam.0) != 0 => {
                let kind = button_of(wparam.0);
                let pressed = CAPTION.with(Cell::get).pressed;
                set_caption(|c| c.pressed = 0);
                if pressed == kind {
                    post_command(hwnd, kind);
                }
                LRESULT(0)
            }
            wm::WM_ACTIVATE => {
                let active = (wparam.0 & 0xFFFF) as u32 != wm::WA_INACTIVE;
                set_caption(|c| c.active = active);
                call(wparam, lparam)
            }
            wm::WM_SIZE => {
                let maximized = wparam.0 as u32 == wm::SIZE_MAXIMIZED;
                set_caption(|c| {
                    c.maximized = maximized;
                    c.hover = 0;
                    c.pressed = 0;
                });
                call(wparam, lparam)
            }
            wm::WM_NCDESTROY => {
                let old = PREV_PROC.swap(0, Ordering::Relaxed);
                if old != 0 {
                    unsafe {
                        let _ = wm::SetWindowLongPtrW(hwnd, wm::GWLP_WNDPROC, old);
                    }
                }
                CAPTION_SINK.with(|s| *s.borrow_mut() = None);
                CAPTION.with(|c| c.set(CaptionState { active: true, ..Default::default() }));
                call(wparam, lparam)
            }
            _ => call(wparam, lparam),
        }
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
pub use win::{alert, caption_command, clear_notification, computer_name, custom_caption, notify, open, save_file_dialog, single_instance, style_title_bar, system_look, taskbar_progress, window_handle};
