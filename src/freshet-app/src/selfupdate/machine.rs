//! The per-machine install: where it lives, and the elevated step that installs a
//! verified MSI. Only Freshet.exe in Program Files (administrator-only) is ever
//! started with administrator rights here, and it trusts nothing the UI sends but
//! the channel name: it fetches the signed feed itself, downloads the MSI into an
//! administrator-only folder and checks those exact bytes before msiexec sees them.
use super::online::{self, Info, KEY};
use freshet_core::feed::msi;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

pub const INSTALL_SWITCH: &str = "--install-msi";

fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    let p = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) }.ok()?;
    let path = unsafe { p.to_string() }.ok().map(PathBuf::from);
    unsafe { CoTaskMemFree(Some(p.0 as *const _)) };
    path
}

/// `C:\Program Files\Freshet\Freshet.exe`, from the OS rather than the environment.
pub fn machine_exe() -> Option<PathBuf> {
    known_folder(&windows::Win32::UI::Shell::FOLDERID_ProgramFiles).map(|p| p.join("Freshet").join("Freshet.exe"))
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a.as_os_str().eq_ignore_ascii_case(b.as_os_str()),
        _ => false,
    }
}

/// This copy is the per-machine install, in a folder only administrators can change
/// (the same gate as the batch helper).
pub fn eligible() -> bool {
    std::env::current_exe().ok().zip(machine_exe()).is_some_and(|(me, machine)| same_file(&me, &machine)) && crate::backend::protected_install()
}

pub(super) fn elevated() -> bool {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    let mut token = HANDLE::default();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.is_err() {
        return true; // unknown: treat as elevated and do nothing
    }
    let mut e = TOKEN_ELEVATION::default();
    let mut len = 0;
    let ok = unsafe { GetTokenInformation(token, TokenElevation, Some((&raw mut e).cast()), std::mem::size_of::<TOKEN_ELEVATION>() as u32, &mut len) };
    unsafe {
        let _ = CloseHandle(token);
    }
    ok.is_err() || e.TokenIsElevated != 0
}

/// 2.0–2.2 installed per user (Velopack) into %LOCALAPPDATA%\BeepLabX.Freshet and
/// are not updated to 2.3. The first normal start of the per-machine copy removes
/// that copy with its own uninstaller, with this user's rights only: it is a
/// user-writable folder, so nothing from it ever runs elevated. Settings and
/// history (%LOCALAPPDATA%\Freshet) stay. True when something was removed.
pub fn remove_per_user() -> bool {
    if !eligible() || elevated() {
        return false;
    }
    let Some(root) = known_folder(&windows::Win32::UI::Shell::FOLDERID_LocalAppData).map(|p| p.join("BeepLabX.Freshet")) else {
        return false;
    };
    if !root.is_dir() {
        return false;
    }
    let update = root.join("Update.exe");
    if update.is_file()
        && let Ok(mut child) = Command::new(&update).args(["--uninstall", "--silent"]).current_dir(freshet_core::process::neutral_dir()).spawn()
    {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while child.try_wait().ok().flatten().is_none() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    }
    // Whatever the uninstaller left (it cannot delete itself while running).
    let _ = std::fs::remove_dir_all(&root);
    true
}

/// The version Windows Installer registered (HKLM, administrators only).
fn installed_version() -> Option<String> {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6464KEY, RegGetValueW};
    use windows::core::w;
    let mut buf = [0u16; 64];
    let mut len = std::mem::size_of_val(&buf) as u32;
    let ok = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, w!("Software\\BeepLabX\\Freshet"), w!("Version"), RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY, None, Some(buf.as_mut_ptr().cast()), Some(&mut len))
    };
    ok.is_ok().then(|| String::from_utf16_lossy(&buf[..(len as usize / 2).saturating_sub(1)]))
}

/// Offers must be newer than this.
pub fn floor() -> Result<String, String> {
    Ok(installed_version().unwrap_or_else(|| env!("CARGO_PKG_VERSION").into()))
}

fn system32(exe: &str) -> Result<PathBuf, String> {
    known_folder(&windows::Win32::UI::Shell::FOLDERID_System).map(|p| p.join(exe)).ok_or_else(|| "시스템 폴더를 찾지 못했습니다.".into())
}

/// Runs `file` with administrator rights and waits for its exit code.
fn run_as_admin(file: &Path, params: &str) -> Result<u32, String> {
    use std::sync::atomic::Ordering;
    use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, HWND};
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx};
    use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
    use windows::Win32::UI::Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, PCWSTR, w};

    let (file, params) = (HSTRING::from(file.as_os_str()), HSTRING::from(params));
    let folder = HSTRING::from(system32("")?.as_os_str());
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        hwnd: HWND(freshet_core::process::elevated::OWNER_WINDOW.load(Ordering::Relaxed) as *mut _),
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        lpDirectory: PCWSTR(folder.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    }
    if let Err(e) = unsafe { ShellExecuteExW(&mut info) } {
        return Err(if e.code() == ERROR_CANCELLED.to_hresult() { "관리자 권한 승인이 취소되었습니다.".into() } else { format!("관리자 권한으로 실행하지 못했습니다: {e}") });
    }
    if info.hProcess.is_invalid() {
        return Err("관리자 권한으로 시작한 설치를 확인하지 못했습니다.".into());
    }
    let mut code = 1u32;
    unsafe {
        WaitForSingleObject(info.hProcess, INFINITE);
        let _ = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
    }
    Ok(code)
}

/// Starts Freshet again once Windows Installer has registered a version other than
/// `old` (the elevated step reads the feed itself, so it may install a newer one
/// than the UI offered). A non-elevated PowerShell polls the per-machine
/// registration, so nothing waits inside the folder msiexec replaces.
// ponytail: polls for up to 10 minutes; no relaunch if the install takes longer.
fn relaunch_when_installed(old: &str, exe: &Path) {
    let exe = exe.to_string_lossy().replace('\'', "''");
    let old = old.replace('\'', "''");
    let script = format!(
        "$d=(Get-Date).AddMinutes(10); while((Get-Date) -lt $d){{ $v=(Get-ItemProperty 'HKLM:\\Software\\BeepLabX\\Freshet' -ErrorAction SilentlyContinue).Version; if($v -and $v -ne '{old}'){{ Start-Sleep 3; Start-Process -FilePath '{exe}'; break }}; Start-Sleep 2 }}"
    );
    if let Ok(ps) = system32("WindowsPowerShell\\v1.0\\powershell.exe") {
        let _ = Command::new(ps).args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &script]).current_dir(freshet_core::process::neutral_dir()).spawn();
    }
}

/// UI side: one administrator prompt; the elevated copy installs, then this
/// process closes and Freshet starts again from the new version.
pub fn apply(info: &Info) -> Result<(), String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let channel = if info.prerelease { "prerelease" } else { "stable" };
    let old = floor()?;
    match run_as_admin(&me, &format!("{INSTALL_SWITCH} {channel}"))? {
        0 => {
            relaunch_when_installed(&old, &me);
            Ok(())
        }
        code => Err(format!("업데이트 설치를 준비하지 못했습니다. (코드 {code})")),
    }
}

/// Elevated side. `prerelease` is the only input taken from the UI.
pub fn install(prerelease: bool) -> Result<(), String> {
    if !eligible() {
        return Err("모든 사용자용 설치에서만 업데이트를 설치합니다.".into());
    }
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let base = online::base(prerelease)?;
    let json = online::read_url(&format!("{base}releases.win.json"), msi::MAX_FEED)?;
    let sig = String::from_utf8(online::read_url(&format!("{base}releases.win.json.sig"), 256)?).map_err(|e| e.to_string())?;
    let offer = msi::signed(&json, &sig, KEY)?;
    if !offer.newer_than(&floor()?)? {
        return Err("설치된 버전보다 새 버전이 아닙니다.".into());
    }
    // Inside the install folder: administrators and SYSTEM only, inherited from the MSI's ACL.
    let staging = me.parent().ok_or("설치 폴더를 찾지 못했습니다.")?.join("update");
    if staging.exists() {
        std::fs::remove_dir_all(&staging).map_err(|e| e.to_string())?;
    }
    std::fs::create_dir(&staging).map_err(|e| e.to_string())?;
    let path = staging.join(&offer.file_name);
    {
        let url = format!("{base}{}", offer.file_name);
        let mut input = freshet_core::net::release_download(&url)?.take(offer.length + 1);
        let mut file = OpenOptions::new().write(true).create_new(true).open(&path).map_err(|e| e.to_string())?;
        let mut buf = [0; 65536];
        loop {
            let n = input.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        }
    }
    offer.verify_file(File::open(&path).map_err(|e| e.to_string())?)?;
    // Not waited for: msiexec replaces this very file, so this process ends first.
    Command::new(system32("msiexec.exe")?)
        .arg("/i")
        .arg(&path)
        .args(["/passive", "/norestart"])
        .current_dir(system32("")?)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn floor_is_a_version() {
        let f = super::floor().unwrap();
        assert!(freshet_core::feed::msi::generation(&f).is_some());
    }
}
