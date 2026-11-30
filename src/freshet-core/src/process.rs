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
use crate::model::{InstallUi, Package};
use crate::table;
use crate::winget::{self, CommandResult, Scan};

type BoxError = Box<dyn std::error::Error + Send + Sync>;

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
    let mut command = Command::new(program);
    command.args(args).current_dir(neutral_dir()).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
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
    let drain_until = stopped.map(|_| Instant::now() + Duration::from_secs(5));
    loop {
        let next = match drain_until {
            None => chunks.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected),
            Some(until) => chunks.recv_timeout(until.saturating_duration_since(Instant::now())),
        };
        match next {
            Ok(chunk) => take(chunk, progress),
            Err(_) => break,
        }
    }
    for r in readers {
        if drain_until.is_none() || r.is_finished() {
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
    let mut names = registry::package_names();
    names.retain(|n| n.starts_with("Microsoft.DesktopAppInstaller_") && n.ends_with("__8wekyb3d8bbwe"));
    names.sort_unstable_by(|a, b| b.cmp(a));
    for name in names {
        if let Some(root) = registry::package_root(&name)
            && trusted_package_root(&root, &name)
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
    let root = root.trim();
    let absolute = root.len() > 2 && root.as_bytes()[1] == b':' && root.as_bytes()[2] == b'\\' || root.starts_with(r"\\");
    if !absolute || root.split('\\').any(|part| part == ".." || part == ".") {
        return false;
    }
    let program_files = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into());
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

    fn run_elevated(&self, p: &Package, ui: InstallUi, all_users: bool, log: &Path, progress: &mut dyn FnMut(&str), timeout: Duration) -> Result<CommandResult, BoxError> {
        elevated::run(p, ui, all_users, log, progress, timeout)
    }

    fn installed_version(&self, p: &Package) -> Result<String, BoxError> {
        let r = self.run(&winget::list_arguments(p), &mut |_| {}, Duration::from_secs(60), &AtomicBool::new(false))?;
        Ok(winget::installed_version(p, &r))
    }
}

/// Updating one package with administrator rights. Freshet starts a copy of
/// itself through Windows' administrator prompt (`--elevated-upgrade`); that
/// copy rebuilds the same checked winget command from the package fields,
/// runs it hidden and appends the output to the attempt's existing log, where
/// this side reads it as it grows. Nothing else runs elevated.
pub mod elevated {
    use super::*;
    use std::fs::OpenOptions;
    use std::io::Write;

    /// The helper's own failures, outside winget's and installers' codes.
    pub const HELPER_FAILED: i32 = 0x4652_0001;
    pub const HELPER_TIMED_OUT: i32 = 0x4652_0002;
    /// The command-line switch that starts the helper.
    pub const SWITCH: &str = "--elevated-upgrade";
    const NOTE: &str = "[Freshet] ";

    /// A window the administrator prompt belongs to, so it comes to the front.
    pub static OWNER_WINDOW: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

    fn mode(ui: InstallUi) -> &'static str {
        match ui {
            InstallUi::Silent => "silent",
            InstallUi::Default => "default",
            InstallUi::Interactive => "interactive",
        }
    }

    fn is_record_id(text: &str) -> bool {
        text.len() == 32 && text.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    /// The record ID of a log in Freshet's own log folder, the only kind the helper writes to.
    fn record_of(log: &Path) -> Option<String> {
        let id = log.file_stem()?.to_str()?;
        let expected = crate::storage::default_root().join("logs").join(format!("{id}.log"));
        (is_record_id(id) && log == expected).then(|| id.to_string())
    }

    /// What the elevated copy is started with: only the fields that rebuild the command.
    pub fn arguments(p: &Package, ui: InstallUi, all_users: bool, record: &str) -> Vec<String> {
        let mut args: Vec<String> = [SWITCH, "--id", &p.id, "--source", &p.source, "--version", &p.available, "--mode", mode(ui), "--record", record].iter().map(|s| s.to_string()).collect();
        if all_users {
            args.push(ALL_USERS_SWITCH.into());
        }
        args
    }

    /// Tells the helper to add `ALLUSERS=1`. A flag, so no property text crosses the elevation boundary.
    pub const ALL_USERS_SWITCH: &str = "--all-users";

    /// One argument quoted the way Windows splits a command line.
    pub fn quote(arg: &str) -> String {
        if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
            return arg.into();
        }
        let mut out = String::from('"');
        let mut slashes = 0;
        for c in arg.chars() {
            match c {
                '\\' => slashes += 1,
                '"' => {
                    out.push_str(&"\\".repeat(slashes * 2 + 1));
                    out.push('"');
                    slashes = 0;
                }
                _ => {
                    out.push_str(&"\\".repeat(slashes));
                    out.push(c);
                    slashes = 0;
                }
            }
        }
        out.push_str(&"\\".repeat(slashes * 2));
        out.push('"');
        out
    }

    /// The helper, in the elevated copy. It only appends to a log the
    /// non-elevated side already created, and only runs `winget upgrade` for
    /// one package with the same checks as a normal update.
    pub fn main(args: &[String]) -> i32 {
        let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned().unwrap_or_default();
        let record = value("--record");
        if !is_record_id(&record) {
            return HELPER_FAILED;
        }
        let log = crate::storage::default_root().join("logs").join(format!("{record}.log"));
        let Ok(mut file) = OpenOptions::new().append(true).open(&log) else {
            return HELPER_FAILED;
        };
        let mut say = |text: &str| {
            let _ = file.write_all(text.as_bytes());
        };
        let ui = match value("--mode").as_str() {
            "silent" => InstallUi::Silent,
            "default" => InstallUi::Default,
            "interactive" => InstallUi::Interactive,
            _ => {
                say(&format!("\n{NOTE}설치 방식 값이 올바르지 않습니다.\n"));
                return HELPER_FAILED;
            }
        };
        let p = Package { name: String::new(), id: value("--id"), source: value("--source"), installed: String::new(), available: value("--version") };
        let all_users = args.iter().any(|a| a == ALL_USERS_SWITCH);
        let result = winget::upgrade_arguments_for(&p, ui, all_users)
            .map_err(BoxError::from)
            .and_then(|a| Ok((locate_winget()?, a)))
            .and_then(|(winget, a)| run_program(&winget, &a, &mut |t| say(t), Duration::from_secs(60 * 60), &AtomicBool::new(false)));
        match result {
            Ok(r) => r.exit_code,
            Err(e) if e.to_string() == TIMED_OUT => HELPER_TIMED_OUT,
            Err(e) => {
                let _ = OpenOptions::new().append(true).open(&log).and_then(|mut f| f.write_all(format!("\n{NOTE}{e}\n").as_bytes()));
                HELPER_FAILED
            }
        }
    }

    /// The helper's last note in its output, for its own failures.
    fn helper_note(output: &str) -> String {
        output.lines().rev().find_map(|l| l.strip_prefix(NOTE)).unwrap_or("관리자 권한 실행 중 오류가 났습니다. 원본 로그를 확인하세요.").trim().to_string()
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    /// Reads what the helper appended since `from`.
    fn tail(log: &Path, from: &mut u64, decoder: &mut Utf8Stream) -> String {
        use std::io::{Seek, SeekFrom};
        let Ok(mut f) = std::fs::File::open(log) else {
            return String::new();
        };
        if f.seek(SeekFrom::Start(*from)).is_err() {
            return String::new();
        }
        let mut bytes = Vec::new();
        if f.read_to_end(&mut bytes).is_ok() {
            *from += bytes.len() as u64;
        }
        decoder.push(&bytes)
    }

    /// The exit code the helper ended with, as winget's result or an error.
    pub fn result(code: i32, output: String) -> Result<CommandResult, BoxError> {
        match code {
            HELPER_TIMED_OUT => Err(TIMED_OUT.into()),
            HELPER_FAILED => Err(helper_note(&output).into()),
            _ => Ok(CommandResult { exit_code: code, output, error: String::new() }),
        }
    }

    #[cfg(not(windows))]
    pub fn run(_: &Package, _: InstallUi, _: bool, _: &Path, _: &mut dyn FnMut(&str), _: Duration) -> Result<CommandResult, BoxError> {
        Err("관리자 권한 실행은 Windows에서만 합니다.".into())
    }

    #[cfg(windows)]
    pub fn run(p: &Package, ui: InstallUi, all_users: bool, log: &Path, progress: &mut dyn FnMut(&str), timeout: Duration) -> Result<CommandResult, BoxError> {
        use crate::engine::ElevationCancelled;
        use std::sync::atomic::Ordering;
        use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, HWND, WAIT_OBJECT_0};
        use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx};
        use windows::Win32::System::Threading::{GetExitCodeProcess, TerminateProcess, WaitForSingleObject};
        use windows::Win32::UI::Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
        use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
        use windows::core::{HSTRING, PCWSTR, w};

        let record = record_of(log).ok_or("관리자 권한 실행에 쓸 로그 위치가 올바르지 않습니다.")?;
        let exe = std::env::current_exe()?;
        let line = arguments(p, ui, all_users, &record).iter().map(|a| quote(a)).collect::<Vec<_>>().join(" ");
        let (file, params) = (HSTRING::from(exe.as_os_str()), HSTRING::from(line));
        let folder = HSTRING::from(super::neutral_dir().as_os_str());
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
            hwnd: HWND(OWNER_WINDOW.load(Ordering::Relaxed) as *mut _),
            lpVerb: w!("runas"),
            lpFile: PCWSTR(file.as_ptr()),
            lpParameters: PCWSTR(params.as_ptr()),
            lpDirectory: PCWSTR(folder.as_ptr()),
            nShow: SW_HIDE.0,
            ..Default::default()
        };
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        }
        if let Err(e) = unsafe { ShellExecuteExW(&mut info) } {
            if e.code() == ERROR_CANCELLED.to_hresult() {
                return Err(Box::new(ElevationCancelled));
            }
            return Err(format!("관리자 권한으로 실행하지 못했습니다: {e}").into());
        }
        let process = info.hProcess;
        if process.is_invalid() {
            return Err("관리자 권한으로 시작한 설치를 확인하지 못했습니다.".into());
        }
        // The helper's own ceiling ends winget first; this one only covers a helper that hangs.
        let deadline = Instant::now() + timeout + Duration::from_secs(60);
        let mut from = std::fs::metadata(log).map(|m| m.len()).unwrap_or(0);
        let (mut decoder, mut output) = (Utf8Stream::default(), String::new());
        let mut read = |output: &mut String, decoder: &mut Utf8Stream| {
            let text = tail(log, &mut from, decoder);
            if !text.is_empty() {
                progress(&text);
                output.push_str(&text);
            }
        };
        let finished = loop {
            let waited = unsafe { WaitForSingleObject(process, 500) };
            read(&mut output, &mut decoder);
            if waited == WAIT_OBJECT_0 {
                break true;
            }
            if Instant::now() >= deadline {
                break false;
            }
        };
        let mut code = 0u32;
        let got = finished && unsafe { GetExitCodeProcess(process, &mut code) }.is_ok();
        unsafe {
            if !finished {
                // May be refused for an elevated process; the helper's own timeout still applies.
                let _ = TerminateProcess(process, 1);
            }
            let _ = CloseHandle(process);
        }
        read(&mut output, &mut decoder);
        output.push_str(&decoder.finish());
        if !finished {
            return Err(TIMED_OUT.into());
        }
        if !got {
            return Err("관리자 권한으로 실행한 설치의 결과 코드를 읽지 못했습니다.".into());
        }
        result(code as i32, output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elevated_command_line_round_trips() {
        use elevated::quote;
        assert_eq!(quote("Google.Chrome"), "Google.Chrome");
        assert_eq!(quote("a b"), "\"a b\"");
        assert_eq!(quote(""), "\"\"");
        assert_eq!(quote(r#"say "hi""#), r#""say \"hi\"""#);
        assert_eq!(quote(r"C:\dir with space\"), r#""C:\dir with space\\""#);
        let p = Package { name: "x".into(), id: "Microsoft.WSL".into(), source: "winget".into(), installed: "2.7.14.0".into(), available: "3.0.5".into() };
        let args = elevated::arguments(&p, InstallUi::Silent, false, "0123456789abcdef0123456789abcdef");
        assert_eq!(args.join(" "), "--elevated-upgrade --id Microsoft.WSL --source winget --version 3.0.5 --mode silent --record 0123456789abcdef0123456789abcdef");
    }

    #[test]
    fn elevated_helper_refuses_bad_input() {
        // No valid record: nothing is opened or run.
        assert_eq!(elevated::main(&["--record".into(), "../../evil".into()]), elevated::HELPER_FAILED);
        assert_eq!(elevated::main(&[]), elevated::HELPER_FAILED);
        // A well-formed record with no existing log: never creates one.
        assert_eq!(elevated::main(&["--record".into(), "ffffffffffffffffffffffffffffffff".into()]), elevated::HELPER_FAILED);
        // Helper exit codes map back to errors with its note.
        assert!(elevated::result(elevated::HELPER_TIMED_OUT, String::new()).unwrap_err().to_string() == TIMED_OUT);
        assert_eq!(elevated::result(elevated::HELPER_FAILED, "x\n[Freshet] 패키지 정보가 불완전합니다.\n".into()).unwrap_err().to_string(), "패키지 정보가 불완전합니다.");
        assert_eq!(elevated::result(0, "ok".into()).unwrap().exit_code, 0);
    }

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
