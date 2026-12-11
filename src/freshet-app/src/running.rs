//! Running-app check for the review dialog: each uninstall entry's folder
//! against the folders processes run from. Read-only; nothing is closed.

use freshet_core::icons::InstalledIcon;
use freshet_core::model::Package;
use freshet_core::running::running;

pub fn check(packages: &[Package]) -> Vec<bool> {
    running(packages, &sys::app_folders(), &sys::process_paths())
}

/// For each package, whether its install folder carries a self-updater
/// (Squirrel, Velopack, electron-updater). Read-only.
pub fn self_updating(packages: &[Package]) -> Vec<bool> {
    let apps = sys::app_folders();
    packages
        .iter()
        .map(|p| {
            freshet_core::icons::match_icon(p, &apps).is_some_and(|app| {
                let folder = std::path::Path::new(&app.reference);
                let entries: Vec<String> = std::fs::read_dir(folder).map(|d| d.filter_map(|e| e.ok()).take(500).map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
                let yml = folder.join("resources").join("app-update.yml").is_file();
                freshet_core::self_updaters::detect(&entries, yml).is_some()
            })
        })
        .collect()
}

#[cfg(not(windows))]
mod sys {
    use super::InstalledIcon;
    pub fn app_folders() -> Vec<InstalledIcon> {
        Vec::new()
    }
    pub fn process_paths() -> Vec<String> {
        Vec::new()
    }
}

#[cfg(windows)]
mod sys {
    use super::InstalledIcon;
    use freshet_core::running::app_folder;
    use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS};
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
    use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY, RegCloseKey, RegEnumKeyExW, RegOpenKeyExW};
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
    use windows::core::{PWSTR, w};

    use crate::icons::registry_value;

    pub fn app_folders() -> Vec<InstalledIcon> {
        let env = |name: &str| std::env::var(name).ok();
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
                    let name = registry_value(uninstall, &sub, w!("DisplayName")).unwrap_or_default();
                    let location = registry_value(uninstall, &sub, w!("InstallLocation")).unwrap_or_default();
                    let icon = registry_value(uninstall, &sub, w!("DisplayIcon")).unwrap_or_default();
                    let id = registry_value(uninstall, &sub, w!("WinGetPackageIdentifier")).unwrap_or(key_name);
                    if let Some(folder) = app_folder(&location, &icon, &env).filter(|_| !name.is_empty()) {
                        result.push(InstalledIcon::new(name, id, folder));
                    }
                }
                unsafe {
                    let _ = RegCloseKey(uninstall);
                }
            }
        }
        result
    }

    /// Full paths of the processes this user may query. Others are skipped.
    pub fn process_paths() -> Vec<String> {
        let mut result = Vec::new();
        let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else { return result };
        let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = unsafe { Process32FirstW(snapshot, &mut entry) }.is_ok();
        while more {
            if entry.th32ProcessID != 0
                && let Ok(process) = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, entry.th32ProcessID) }
            {
                let mut buffer = [0u16; 1024];
                let mut len = buffer.len() as u32;
                if unsafe { QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut len) }.is_ok() {
                    result.push(String::from_utf16_lossy(&buffer[..len as usize]));
                }
                unsafe {
                    let _ = CloseHandle(process);
                }
            }
            more = unsafe { Process32NextW(snapshot, &mut entry) }.is_ok();
        }
        unsafe {
            let _ = CloseHandle(snapshot);
        }
        result
    }
}
