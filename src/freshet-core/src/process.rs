//! Runs winget. Port of `Winget.RunAsync`/`Locate`: no console window, UTF-8
//! output streamed to the caller as it arrives, and on timeout or cancel the
//! whole process tree is ended, not just winget itself.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::engine::Commands;
use crate::model::Package;
use crate::table;
use crate::winget::{self, CommandResult, Scan};

use crate::engine::BoxError;

pub const TIMED_OUT: &str = "winget 작업 시간이 초과되었습니다. 네트워크 상태와 로그를 확인하세요.";
pub const CANCELLED: &str = "작업이 취소되었습니다.";

/// Decodes UTF-8 across read boundaries, keeping a split character for the next chunk.
#[derive(Default)]
struct Utf8Stream {
    pending: Vec<u8>,
}

impl Utf8Stream {
    fn push(&mut self, bytes: &[u8]) -> String {
        self.pending.extend_from_slice(bytes);
        let valid = match std::str::from_utf8(&self.pending) {
            Ok(_) => self.pending.len(),
            // An incomplete sequence at the end waits; anything else is invalid and replaced now.
            Err(e) if e.error_len().is_none() => e.valid_up_to(),
            Err(_) => self.pending.len(),
        };
        let text = String::from_utf8_lossy(&self.pending[..valid]).into_owned();
        self.pending.drain(..valid);
        text
    }

    fn finish(&mut self) -> String {
        let text = String::from_utf8_lossy(&self.pending).into_owned();
        self.pending.clear();
        text
    }
}

enum Chunk {
    Out(String),
    Err(String),
}

fn reader(mut source: impl Read + Send + 'static, out: bool, sender: mpsc::Sender<Chunk>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut buffer = [0u8; 4096];
        let mut decoder = Utf8Stream::default();
        let wrap = |s: String| if out { Chunk::Out(s) } else { Chunk::Err(s) };
        while let Ok(n) = source.read(&mut buffer) {
            if n == 0 {
                break;
            }
            let text = decoder.push(&buffer[..n]);
            if !text.is_empty() && sender.send(wrap(text)).is_err() {
                return;
            }
        }
        let rest = decoder.finish();
        if !rest.is_empty() {
            let _ = sender.send(wrap(rest));
        }
    })
}

/// Ends the child and everything it started.
struct Tree {
    #[cfg(windows)]
    job: Option<windows::Win32::Foundation::HANDLE>,
}

impl Tree {
    #[cfg(windows)]
    fn new(child: &Child) -> Self {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW};
        // No kill-on-close: if Freshet itself stops, a running installer is left to finish.
        let job = unsafe { CreateJobObjectW(None, None) }.ok();
        if let Some(job) = job
            && unsafe { AssignProcessToJobObject(job, HANDLE(child.as_raw_handle())) }.is_err()
        {
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(job);
            }
            return Self { job: None };
        }
        Self { job }
    }

    #[cfg(not(windows))]
    fn new(_: &Child) -> Self {
        Self {}
    }

    fn end(&self, child: &mut Child) {
        #[cfg(windows)]
        if let Some(job) = self.job {
            unsafe {
                let _ = windows::Win32::System::JobObjects::TerminateJobObject(job, 1);
            }
        }
        let _ = child.kill();
    }
}

#[cfg(windows)]
impl Drop for Tree {
    fn drop(&mut self) {
        if let Some(job) = self.job.take() {
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(job);
            }
        }
    }
}

/// The working folder for everything Freshet starts. Installers can leave a
/// process running (an app's own updater, for one) that keeps the folder it
/// was started in; Windows can't remove a folder that is any process's current
/// folder. So it must never be Freshet's install folder, which the installer
/// and self-update replace.
pub fn neutral_dir() -> PathBuf {
    let system = std::env::var_os("SystemRoot").map(|r| PathBuf::from(r).join("System32"));
    system.filter(|d| d.is_dir()).unwrap_or_else(std::env::temp_dir)
}

/// Runs a program and returns its exit code and cleaned output. `progress`
/// gets each cleaned chunk of stdout and stderr as it arrives.
pub fn run_program(program: &Path, args: &[String], progress: &mut dyn FnMut(&str), timeout: Duration, cancel: &AtomicBool) -> Result<CommandResult, BoxError> {
    run_program_in(program, args, &neutral_dir(), progress, timeout, cancel)
}

pub fn run_program_in(program: &Path, args: &[String], directory: &Path, progress: &mut dyn FnMut(&str), timeout: Duration, cancel: &AtomicBool) -> Result<CommandResult, BoxError> {
    let mut command = Command::new(program);
    command.args(args).current_dir(directory).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn()?;
    let tree = Tree::new(&child);
    let (sender, chunks) = mpsc::channel();
    let readers = [
        reader(child.stdout.take().expect("piped"), true, sender.clone()),
        reader(child.stderr.take().expect("piped"), false, sender),
    ];
    let deadline = Instant::now() + timeout;
    let (mut output, mut errors) = (String::new(), String::new());
    let mut stopped: Option<&str> = None;
    let mut take = |chunk: Chunk, progress: &mut dyn FnMut(&str)| {
        let text = match chunk {
            Chunk::Out(t) => {
                output.push_str(&t);
                t
            }
            Chunk::Err(t) => {
                errors.push_str(&t);
                t
            }
        };
        progress(&table::clean(&text));
    };
    let status = loop {
        match chunks.recv_timeout(Duration::from_millis(100)) {
            Ok(chunk) => take(chunk, progress),
            Err(mpsc::RecvTimeoutError::Timeout | mpsc::RecvTimeoutError::Disconnected) => {}
        }
        if stopped.is_none() {
            if cancel.load(Ordering::Relaxed) {
                stopped = Some(CANCELLED);
            } else if Instant::now() >= deadline {
                stopped = Some(TIMED_OUT);
            }
            if stopped.is_some() {
                tree.end(&mut child);
            }
        }
        if let Some(status) = child.try_wait()? {
            break status;
        }
    };
    // Readers end when every process holding the pipes has exited. After a
    // stop, a child that escaped the tree must not keep Freshet waiting.
    let mut drain_until = stopped.map_or(deadline, |_| Instant::now() + Duration::from_secs(5));
    loop {
        if Instant::now() >= drain_until {
            if stopped.is_some() {
                break;
            }
            stopped = Some(TIMED_OUT);
            tree.end(&mut child);
            drain_until = Instant::now() + Duration::from_secs(5);
        }
        match chunks.recv_timeout(drain_until.saturating_duration_since(Instant::now())) {
            Ok(chunk) => take(chunk, progress),
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
    for r in readers {
        if stopped.is_none() || r.is_finished() {
            let _ = r.join();
        }
    }
    if let Some(reason) = stopped {
        return Err(reason.into());
    }
    let exit_code = status.code().unwrap_or(-1);
    Ok(CommandResult { exit_code, output: table::clean(&output), error: table::clean(&errors) })
}

/// winget.exe from the current user's app execution alias, or from the
/// OS-registered App Installer package; never an arbitrary PATH executable.
#[cfg(windows)]
pub fn locate_winget() -> Result<PathBuf, BoxError> {
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default();
    let alias = local.join("Microsoft").join("WindowsApps").join("winget.exe");
    if alias.is_file() {
        return Ok(alias);
    }
    locate_registered_winget(&std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into()))
}

/// Elevated execution uses the OS's protected Program Files folder and never
/// resolves the user's app execution alias.
#[cfg(windows)]
pub fn locate_registered_winget(program_files: &str) -> Result<PathBuf, BoxError> {
    let mut names = registry::package_names();
    names.retain(|n| n.starts_with("Microsoft.DesktopAppInstaller_") && n.ends_with("__8wekyb3d8bbwe"));
    names.sort_unstable_by(|a, b| b.cmp(a));
    for name in names {
        if let Some(root) = registry::package_root(&name)
            && package_root_under(&root, &name, program_files)
            && Path::new(&root).join("winget.exe").is_file()
        {
            return Ok(Path::new(&root).join("winget.exe"));
        }
    }
    Err("winget이 준비되지 않았습니다. 앱 설치 관리자를 설치·복구한 뒤 다시 확인하세요.".into())
}

#[cfg(not(windows))]
pub fn locate_winget() -> Result<PathBuf, BoxError> {
    Err("winget은 Windows에서만 실행합니다.".into())
}

/// A package root is trusted only when it is exactly Program Files\WindowsApps\<package>.
pub fn trusted_package_root(root: &str, package_name: &str) -> bool {
    let program_files = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into());
    package_root_under(root, package_name, &program_files)
}

fn package_root_under(root: &str, package_name: &str, program_files: &str) -> bool {
    let root = root.trim();
    let absolute = root.len() > 2 && root.as_bytes()[1] == b':' && root.as_bytes()[2] == b'\\' || root.starts_with(r"\\");
    if !absolute || root.split('\\').any(|part| part == ".." || part == ".") {
        return false;
    }
    if !package_name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_')) {
        return false;
    }
    let expected = format!(r"{}\WindowsApps\{package_name}", program_files.trim_end_matches('\\'));
    table::same_name(root.trim_end_matches('\\'), &expected)
}

#[cfg(windows)]
mod registry {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, KEY_READ, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW};
    use windows::core::{HSTRING, PCWSTR, PWSTR, w};

    const PACKAGES: PCWSTR = w!(r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages");

    pub fn package_names() -> Vec<String> {
        let mut names = Vec::new();
        let mut key = HKEY::default();
        if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PACKAGES, None, KEY_READ, &mut key) } != ERROR_SUCCESS {
            return names;
        }
        let mut buffer = [0u16; 512];
        for index in 0.. {
            let mut len = buffer.len() as u32;
            if unsafe { RegEnumKeyExW(key, index, Some(PWSTR(buffer.as_mut_ptr())), &mut len, None, None, None, None) } != ERROR_SUCCESS {
                break;
            }
            names.push(String::from_utf16_lossy(&buffer[..len as usize]));
        }
        unsafe {
            let _ = RegCloseKey(key);
        }
        names
    }

    pub fn package_root(name: &str) -> Option<String> {
        let mut key = HKEY::default();
        if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PACKAGES, None, KEY_READ, &mut key) } != ERROR_SUCCESS {
            return None;
        }
        let mut buffer = vec![0u16; 1024];
        let mut size = (buffer.len() * 2) as u32;
        let found = unsafe {
            RegGetValueW(key, &HSTRING::from(name), w!("PackageRootFolder"), RRF_RT_REG_SZ, None, Some(buffer.as_mut_ptr().cast()), Some(&mut size))
        };
        unsafe {
            let _ = RegCloseKey(key);
        }
        if found != ERROR_SUCCESS {
            return None;
        }
        let chars = (size as usize / 2).saturating_sub(1);
        Some(String::from_utf16_lossy(&buffer[..chars]))
    }
}

/// The real winget, resolved again for each run as 1.x does.
#[derive(Debug, Default, Clone, Copy)]
pub struct Winget;

impl Winget {
    /// `winget upgrade` with a three-minute ceiling. The raw result is returned
    /// too, for the scan log.
    pub fn scan(&self, accept_source: bool, progress: &mut dyn FnMut(&str), cancel: &AtomicBool) -> Result<(Scan, CommandResult), BoxError> {
        let result = self.run(&winget::scan_arguments(accept_source), progress, Duration::from_secs(3 * 60), cancel)?;
        let mut scan = winget::interpret_scan(&result)?;
        if !scan.packages.is_empty() {
            // Which of them are installed for all users: those update only with
            // administrator rights. Best effort; a failure leaves it unknown.
            progress("\n[모든 사용자용 설치 확인] winget list --upgrade-available --scope machine\n");
            scan.machine_wide = self
                .run(&winget::machine_scope_arguments(accept_source), progress, Duration::from_secs(2 * 60), cancel)
                .ok()
                .and_then(|r| winget::interpret_machine_scope(&r));
        }
        Ok((scan, result))
    }
}

impl Commands for Winget {
    fn run(&self, args: &[String], progress: &mut dyn FnMut(&str), timeout: Duration, cancel: &AtomicBool) -> Result<CommandResult, BoxError> {
        run_program(&locate_winget()?, args, progress, timeout, cancel)
    }

    fn installed_version(&self, p: &Package) -> Result<String, BoxError> {
        let r = self.run(&winget::list_arguments(p), &mut |_| {}, Duration::from_secs(60), &AtomicBool::new(false))?;
        Ok(winget::installed_version(p, &r))
    }
}

/// The window the Windows approval prompt belongs to.
pub mod elevated {
    pub static OWNER_WINDOW: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_split_across_reads() {
        let text = "설치 중 ✓";
        let bytes = text.as_bytes();
        let mut d = Utf8Stream::default();
        let mut out = String::new();
        for b in bytes {
            out.push_str(&d.push(std::slice::from_ref(b)));
        }
        out.push_str(&d.finish());
        assert_eq!(out, text);
        let mut d = Utf8Stream::default();
        assert_eq!(d.push(b"a\xFFb"), "a\u{FFFD}b");
    }

    #[test]
    fn package_root_must_be_exactly_windowsapps() {
        let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into());
        let name = "Microsoft.DesktopAppInstaller_1.0_x64__8wekyb3d8bbwe";
        assert!(trusted_package_root(&format!(r"{pf}\WindowsApps\{name}"), name));
        assert!(trusted_package_root(&format!(r"{pf}\windowsapps\{name}\"), name));
        assert!(!trusted_package_root(&format!(r"{pf}\WindowsApps\{name}\..\Evil"), name));
        assert!(!trusted_package_root(r"D:\Evil\WindowsApps", name));
        assert!(!trusted_package_root("relative", name));
        assert!(!trusted_package_root("", name));
    }

    #[cfg(unix)]
    fn sh(script: &str, timeout: Duration, cancel: &AtomicBool) -> (Result<CommandResult, BoxError>, Vec<String>) {
        let mut seen = Vec::new();
        let r = run_program(Path::new("/bin/sh"), &["-c".into(), script.into()], &mut |t| seen.push(t.to_string()), timeout, cancel);
        (r, seen)
    }

    #[cfg(unix)]
    #[test]
    fn streams_output_and_keeps_exit_code() {
        let (r, seen) = sh("printf '\\033[32m첫 줄\\033[0m\\n'; printf 'err\\n' >&2; exit 3", Duration::from_secs(10), &AtomicBool::new(false));
        let r = r.unwrap();
        assert_eq!(r.exit_code, 3);
        assert_eq!(r.output, "첫 줄\n");
        assert_eq!(r.error, "err\n");
        assert!(seen.iter().any(|s| s.contains("첫 줄")) && !seen.concat().contains('\u{1b}'));
    }

    #[cfg(unix)]
    #[test]
    fn timeout_and_cancel_end_the_process() {
        let started = Instant::now();
        let (r, _) = sh("exec sleep 30", Duration::from_millis(300), &AtomicBool::new(false));
        assert_eq!(r.unwrap_err().to_string(), TIMED_OUT);
        assert!(started.elapsed() < Duration::from_secs(10));
        let (r, _) = sh("exec sleep 30", Duration::from_secs(60), &AtomicBool::new(true));
        assert_eq!(r.unwrap_err().to_string(), CANCELLED);
    }
}
