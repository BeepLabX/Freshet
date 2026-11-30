//! App icons for the update list, as 1.x does it: the uninstall entry's
//! DisplayIcon first, then the Start menu's app list, then a fallback tile.
//! Runs on its own thread; only pixel buffers cross back to the UI.

use freshet_core::icons::{InstalledIcon, match_icon, needs_dark_background};
use freshet_core::model::Package;
use slint::{Rgba8Pixel, SharedPixelBuffer};

pub struct Icon {
    pub pixels: SharedPixelBuffer<Rgba8Pixel>,
    pub dark_tile: bool,
}

/// One icon per package, `None` where only the fallback fits.
pub fn load(packages: &[Package], cancelled: &dyn Fn() -> bool) -> Vec<Option<Icon>> {
    let registry = sys::read_registry();
    let mut result: Vec<Option<Icon>> = Vec::with_capacity(packages.len());
    let mut missing = Vec::new();
    for (i, p) in packages.iter().enumerate() {
        if cancelled() {
            return result;
        }
        let found = match_icon(p, &registry).and_then(|m| sys::load_reference(&m.reference));
        if found.is_none() {
            missing.push(i);
        }
        result.push(found.map(icon));
    }
    if !missing.is_empty() {
        let shell = sys::read_shell_apps(cancelled);
        for i in missing {
            if cancelled() {
                break;
            }
            result[i] = match_icon(&packages[i], &shell).and_then(|m| sys::load_shell_image(&m.reference)).map(icon);
        }
    }
    result
}

/// The app's program file if it is on disk now, from its uninstall entry.
pub fn installed_program(p: &Package) -> Option<String> {
    freshet_core::icons::installed_program(p, &sys::read_registry(), |name| std::env::var(name).ok(), |path| std::path::Path::new(path).is_file())
}

/// 32x32 straight-alpha BGRA in, RGBA buffer out.
fn icon(bgra: Vec<u8>) -> Icon {
    let dark_tile = needs_dark_background(&bgra);
    let mut pixels = SharedPixelBuffer::<Rgba8Pixel>::new(SIZE as u32, SIZE as u32);
    for (dst, src) in pixels.make_mut_slice().iter_mut().zip(bgra.chunks_exact(4)) {
        *dst = Rgba8Pixel { r: src[2], g: src[1], b: src[0], a: src[3] };
    }
    Icon { pixels, dark_tile }
}

const SIZE: i32 = 32;

#[cfg(windows)]
pub use sys::value as registry_value;

#[cfg(not(windows))]
mod sys {
    use super::InstalledIcon;
    pub fn read_registry() -> Vec<InstalledIcon> {
        Vec::new()
    }
    pub fn read_shell_apps(_: &dyn Fn() -> bool) -> Vec<InstalledIcon> {
        Vec::new()
    }
    pub fn load_reference(_: &str) -> Option<Vec<u8>> {
        None
    }
    pub fn load_shell_image(_: &str) -> Option<Vec<u8>> {
        None
    }
}

#[cfg(windows)]
mod sys {
    use super::{InstalledIcon, SIZE};
    use freshet_core::icons::parse_reference;
    use windows::Win32::Foundation::{ERROR_SUCCESS, SIZE as WinSize};
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDIBits, GetObjectW, HBITMAP, HGDIOBJ,
    };
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW,
    };
    use windows::Win32::UI::Shell::{
        BHID_EnumItems, ExtractIconExW, IEnumShellItems, IShellItem, IShellItemImageFactory, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
        SIIGBF_ICONONLY, SIIGBF_RESIZETOFIT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};
    use windows::core::{HSTRING, PCWSTR, PWSTR, w};

    fn env(name: &str) -> Option<String> {
        std::env::var(name).ok()
    }

    pub fn value(key: HKEY, sub: &[u16], name: PCWSTR) -> Option<String> {
        let mut buffer = vec![0u16; 2048];
        let mut size = (buffer.len() * 2) as u32;
        let ok = unsafe { RegGetValueW(key, PCWSTR(sub.as_ptr()), name, RRF_RT_REG_SZ, None, Some(buffer.as_mut_ptr().cast()), Some(&mut size)) } == ERROR_SUCCESS;
        ok.then(|| String::from_utf16_lossy(&buffer[..(size as usize / 2).saturating_sub(1)]))
    }

    pub fn read_registry() -> Vec<InstalledIcon> {
        let mut result = Vec::new();
        for hive in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
            for view in [KEY_WOW64_64KEY, KEY_WOW64_32KEY] {
                let mut uninstall = HKEY::default();
                if unsafe { RegOpenKeyExW(hive, w!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall"), None, KEY_READ | view, &mut uninstall) } != ERROR_SUCCESS {
                    continue;
                }
                let mut name_buffer = [0u16; 256];
                for index in 0.. {
                    let mut len = name_buffer.len() as u32;
                    if unsafe { RegEnumKeyExW(uninstall, index, Some(PWSTR(name_buffer.as_mut_ptr())), &mut len, None, None, None, None) } != ERROR_SUCCESS {
                        break;
                    }
                    let mut sub: Vec<u16> = name_buffer[..len as usize].to_vec();
                    let key_name = String::from_utf16_lossy(&sub);
                    sub.push(0);
                    let name = value(uninstall, &sub, w!("DisplayName")).unwrap_or_default();
                    let icon = value(uninstall, &sub, w!("DisplayIcon")).unwrap_or_default();
                    let id = value(uninstall, &sub, w!("WinGetPackageIdentifier")).unwrap_or(key_name);
                    if !name.is_empty() && parse_reference(&icon, env).is_some() {
                        result.push(InstalledIcon::new(name, id, icon));
                    }
                }
                unsafe {
                    let _ = RegCloseKey(uninstall);
                }
            }
        }
        result
    }

    /// Reads a 32bpp bitmap top-down as BGRA.
    fn bitmap_bgra(bitmap: HBITMAP) -> Option<(Vec<u8>, i32, i32)> {
        let mut info = BITMAP::default();
        if unsafe { GetObjectW(HGDIOBJ(bitmap.0), size_of::<BITMAP>() as i32, Some((&mut info as *mut BITMAP).cast())) } == 0 {
            return None;
        }
        let (width, height) = (info.bmWidth, info.bmHeight.abs());
        let mut header = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: width, biHeight: -height, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() },
            ..Default::default()
        };
        let mut pixels = vec![0u8; (width * height * 4) as usize];
        let dc = unsafe { CreateCompatibleDC(None) };
        let lines = unsafe { GetDIBits(dc, bitmap, 0, height as u32, Some(pixels.as_mut_ptr().cast()), &mut header, DIB_RGB_COLORS) };
        unsafe {
            let _ = DeleteDC(dc);
        }
        (lines == height).then_some((pixels, width, height))
    }

    /// Nearest-neighbour to 32x32; icons are already close to that size.
    fn fit(pixels: Vec<u8>, width: i32, height: i32) -> Vec<u8> {
        if width == SIZE && height == SIZE {
            return pixels;
        }
        let mut out = vec![0u8; (SIZE * SIZE * 4) as usize];
        for y in 0..SIZE {
            for x in 0..SIZE {
                let (sx, sy) = (x * width / SIZE, y * height / SIZE);
                let s = ((sy * width + sx) * 4) as usize;
                let d = ((y * SIZE + x) * 4) as usize;
                out[d..d + 4].copy_from_slice(&pixels[s..s + 4]);
            }
        }
        out
    }

    fn icon_bgra(icon: HICON) -> Option<Vec<u8>> {
        let mut info = ICONINFO::default();
        unsafe { GetIconInfo(icon, &mut info) }.ok()?;
        let color = bitmap_bgra(info.hbmColor);
        let mask = bitmap_bgra(info.hbmMask);
        unsafe {
            let _ = DeleteObject(HGDIOBJ(info.hbmColor.0));
            let _ = DeleteObject(HGDIOBJ(info.hbmMask.0));
        }
        let (mut pixels, width, height) = color?;
        // Old icons carry no alpha; take it from the AND mask (black = opaque).
        if pixels.chunks_exact(4).all(|p| p[3] == 0)
            && let Some((mask, mw, mh)) = mask
            && mw == width
            && mh >= height
        {
            for (p, m) in pixels.chunks_exact_mut(4).zip(mask.chunks_exact(4)) {
                p[3] = if m[0] == 0 { 255 } else { 0 };
            }
        }
        Some(fit(pixels, width, height))
    }

    pub fn load_reference(reference: &str) -> Option<Vec<u8>> {
        let (path, index) = parse_reference(reference, env)?;
        if !std::path::Path::new(&path).is_file() {
            return None;
        }
        let (mut large, mut small) = (HICON::default(), HICON::default());
        let count = unsafe { ExtractIconExW(&HSTRING::from(path.as_str()), index, Some(&mut large), Some(&mut small), 1) };
        let handle = if !large.is_invalid() { large } else { small };
        let result = if count == 0 || handle.is_invalid() { None } else { icon_bgra(handle) };
        unsafe {
            if !large.is_invalid() {
                let _ = DestroyIcon(large);
            }
            if !small.is_invalid() && small != large {
                let _ = DestroyIcon(small);
            }
        }
        result
    }

    struct Com;
    impl Com {
        fn start() -> Option<Self> {
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok().then_some(Com)
        }
    }
    impl Drop for Com {
        fn drop(&mut self) {
            unsafe { CoUninitialize() };
        }
    }

    fn display_name(item: &IShellItem, kind: windows::Win32::UI::Shell::SIGDN) -> Option<String> {
        let name: PWSTR = unsafe { item.GetDisplayName(kind) }.ok()?;
        let text = unsafe { name.to_string() }.ok();
        unsafe { CoTaskMemFree(Some(name.0 as *const _)) };
        text
    }

    pub fn read_shell_apps(cancelled: &dyn Fn() -> bool) -> Vec<InstalledIcon> {
        let mut result = Vec::new();
        let Some(_com) = Com::start() else { return result };
        let Ok(folder) = (unsafe { SHCreateItemFromParsingName::<_, _, IShellItem>(w!("shell:AppsFolder"), None) }) else { return result };
        let Ok(items) = (unsafe { folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) }) else { return result };
        loop {
            if cancelled() {
                break;
            }
            let mut slot = [None];
            let mut fetched = 0u32;
            if unsafe { items.Next(&mut slot, Some(&mut fetched)) }.is_err() || fetched == 0 {
                break;
            }
            let Some(item) = slot[0].take() else { break };
            if let (Some(name), Some(path)) = (display_name(&item, SIGDN_NORMALDISPLAY), display_name(&item, SIGDN_PARENTRELATIVEPARSING))
                && !name.is_empty()
                && !path.is_empty()
            {
                result.push(InstalledIcon { name, identifier: path.clone(), reference: format!(r"shell:AppsFolder\{path}"), shell_item: true });
            }
        }
        result
    }

    pub fn load_shell_image(parsing_name: &str) -> Option<Vec<u8>> {
        let _com = Com::start()?;
        let factory: IShellItemImageFactory = unsafe { SHCreateItemFromParsingName(&HSTRING::from(parsing_name), None) }.ok()?;
        let bitmap = unsafe { factory.GetImage(WinSize { cx: SIZE, cy: SIZE }, SIIGBF_ICONONLY | SIIGBF_RESIZETOFIT) }.ok()?;
        let result = bitmap_bgra(bitmap);
        unsafe {
            let _ = DeleteObject(HGDIOBJ(bitmap.0));
        }
        let (mut pixels, width, height) = result?;
        // The shell hands back premultiplied alpha.
        for p in pixels.chunks_exact_mut(4) {
            let a = p[3] as u32;
            if a > 0 && a < 255 {
                for c in &mut p[..3] {
                    *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
        Some(fit(pixels, width, height))
    }
}
