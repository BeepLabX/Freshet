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

    // Keep the native frame (snap layouts, resize, accessibility) and only tint it.
    pub fn style_title_bar(window: &slint::Window, caption: Color, text: Color, dark: bool) {
        window.with_winit_window(|w| {
            let Ok(handle) = w.window_handle() else { return };
            let RawWindowHandle::Win32(h) = handle.as_raw() else { return };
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
}

#[cfg(windows)]
pub use win::{computer_name, style_title_bar, system_look};
