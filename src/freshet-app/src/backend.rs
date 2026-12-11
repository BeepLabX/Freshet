//! Everything the window asks of the outside world, behind one trait so the
//! preview build and CI can run the real UI without running winget.

use std::sync::atomic::AtomicBool;
use std::time::Duration;

use freshet_core::elevation::Target;
use freshet_core::engine::{Commands, ElevatedBatch};
use freshet_core::metadata::{Cancelled, DownloadMetadata, SizeEstimate};
use freshet_core::model::Package;
use freshet_core::process::Winget;
use freshet_core::winget::{CommandResult, Scan};

use crate::icons::{self, Icon};

pub type BoxError = Box<dyn std::error::Error + Send + Sync>;

pub const ELEVATION_INSTALL_REQUIRED: &str = "관리자 권한이 필요한 앱은 Program Files에 설치한 Freshet에서만 업데이트할 수 있습니다. 다운로드 페이지의 MSI 설치 파일로 Freshet을 설치하세요.";

#[cfg(windows)]
mod install_location;

/// The one rule for anything run elevated from this copy (batch helper, self-update):
/// Program Files, only administrators can change it, no reparse points.
#[cfg(windows)]
pub fn protected_install() -> bool {
    install_location::ProtectedExe::current().is_ok()
}

/// The user-facing reason when Freshet is in Program Files but a folder on the
/// way is not protected; `None` otherwise (including when it is not installed there).
#[cfg(windows)]
pub fn unsafe_install_path() -> Option<String> {
    install_location::ProtectedExe::current().err()
        .filter(|e| e.is::<install_location::UnsafePath>())
        .map(|e| e.to_string())
}

#[cfg(not(windows))]
pub fn unsafe_install_path() -> Option<String> {
    None
}

/// First thing in every elevated mode (`--elevated-batch`, `--install-msi`): refuse
/// outside the protected install, then stop trusting the user's environment, which
/// an elevated process inherits from the user profile (HKCU\Environment) and which
/// winget, installers and msiexec inherit in turn. Working folder and PATH become
/// the OS folders from the shell's known-folder API, proxy variables go, and
/// TEMP/TMP point to `<install folder>\tmp` (administrators only, like the folder;
/// emptied here, removed by the MSI on uninstall).
#[cfg(windows)]
pub fn harden_elevated() -> Result<(), BoxError> {
    use windows::Win32::UI::Shell::{FOLDERID_System, FOLDERID_Windows};
    install_location::ProtectedExe::current()?;
    let system = elevation::known_folder(&FOLDERID_System)?;
    let windows = elevation::known_folder(&FOLDERID_Windows)?;
    std::env::set_current_dir(&system)?;
    let tmp = std::env::current_exe()?.parent().ok_or("설치 폴더를 찾지 못했습니다.")?.join("tmp");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp)?;
    // SAFETY: called on the main thread before any other thread starts.
    unsafe {
        for name in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY"] {
            std::env::remove_var(name);
        }
        std::env::set_var("SystemRoot", &windows);
        std::env::set_var("windir", &windows);
        std::env::set_var("ComSpec", format!("{system}\\cmd.exe"));
        std::env::set_var("PATH", format!("{system};{windows};{system}\\Wbem;{system}\\WindowsPowerShell\\v1.0\\"));
        std::env::set_var("TEMP", &tmp);
        std::env::set_var("TMP", &tmp);
    }
    Ok(())
}

pub trait Backend: Send + Sync + 'static {
    fn scan(&self, accept_source: bool, progress: &mut dyn FnMut(&str), cancel: &AtomicBool) -> Result<(Scan, CommandResult), BoxError>;
    fn commands(&self) -> &dyn Commands;
    fn estimate(&self, p: &Package, cancel: &AtomicBool) -> Result<SizeEstimate, Cancelled>;
    fn icons(&self, packages: &[Package], cancelled: &dyn Fn() -> bool) -> Vec<Option<Icon>>;
    /// Pause between version re-checks after an install.
    fn delay(&self);
    /// For each package, whether the app looks like it is running.
    fn running(&self, packages: &[Package]) -> Vec<bool>;
    /// For each package, whether its install looks like it updates itself.
    fn self_updating(&self, packages: &[Package]) -> Vec<bool> {
        vec![false; packages.len()]
    }
    /// Whether this installation is allowed to elevate at all.
    fn elevation_allowed(&self) -> Result<(), BoxError> {
        Ok(())
    }
    /// The preview uses simulated packages and never runs a live preflight.
    fn check_elevation(&self, target: &Target) -> Result<(), BoxError> {
        self.elevation_allowed()?;
        target.validate()
    }
    /// `winget show` for the available version: its release notes.
    fn show(&self, p: &Package, cancel: &AtomicBool) -> Result<CommandResult, BoxError> {
        self.commands().run(&freshet_core::winget::show_arguments(p), &mut |_| {}, Duration::from_secs(60), cancel)
    }
}

/// The installer-selection context the size cache is keyed by: winget picks
/// an installer by architecture and UI language.
fn machine_context() -> String {
    format!("{}|{}|{}", std::env::consts::ARCH, ui_language(), std::env::consts::OS)
}

#[cfg(windows)]
fn ui_language() -> String {
    use windows::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};
    let mut buf = [0u16; 85];
    let len = unsafe { LCIDToLocaleName(GetUserDefaultUILanguage() as u32, Some(&mut buf), 0) };
    if len > 1 { String::from_utf16_lossy(&buf[..len as usize - 1]) } else { String::new() }
}

#[cfg(not(windows))]
fn ui_language() -> String {
    std::env::var("LANG").unwrap_or_default()
}

/// winget, plus the program-file check that only the app can make: it reads
/// the registry and the disk.
struct Installed(Winget);

impl Commands for Installed {
    fn run(&self, args: &[String], progress: &mut dyn FnMut(&str), timeout: Duration, cancel: &AtomicBool) -> Result<CommandResult, BoxError> {
        self.0.run(args, progress, timeout, cancel)
    }
    fn start_elevated_batch(&self, targets: &[Target]) -> Result<Option<Box<dyn ElevatedBatch>>, BoxError> {
        #[cfg(windows)]
        {
            Ok(Some(Box::new(elevation::Session::start(targets)?)))
        }
        #[cfg(not(windows))]
        {
            let _ = targets;
            Err("관리자 권한 실행은 Windows에서만 합니다.".into())
        }
    }
    fn installed_version(&self, p: &Package) -> Result<String, BoxError> {
        self.0.installed_version(p)
    }
    fn installed_program(&self, p: &Package) -> Option<String> {
        icons::installed_program(p)
    }
}

pub struct Real {
    winget: Winget,
    commands: Installed,
    metadata: DownloadMetadata,
    #[cfg(feature = "net")]
    head: freshet_core::net::HttpHead,
}

impl Real {
    pub fn new(root: std::path::PathBuf) -> Self {
        Self {
            winget: Winget,
            commands: Installed(Winget),
            metadata: DownloadMetadata::new(Some(root), machine_context()),
            #[cfg(feature = "net")]
            head: Default::default(),
        }
    }
}

#[cfg(not(feature = "net"))]
struct NoNetwork;

#[cfg(not(feature = "net"))]
impl freshet_core::metadata::Head for NoNetwork {
    fn head(&self, _: &url::Url, _: Duration) -> Result<freshet_core::metadata::HeadResponse, String> {
        Err("이 빌드는 용량 조회를 하지 않습니다.".into())
    }
}

impl Backend for Real {
    fn scan(&self, accept_source: bool, progress: &mut dyn FnMut(&str), cancel: &AtomicBool) -> Result<(Scan, CommandResult), BoxError> {
        self.winget.scan(accept_source, progress, cancel)
    }

    fn commands(&self) -> &dyn Commands {
        &self.commands
    }

    fn estimate(&self, p: &Package, cancel: &AtomicBool) -> Result<SizeEstimate, Cancelled> {
        #[cfg(feature = "net")]
        let head = &self.head;
        #[cfg(not(feature = "net"))]
        let head = &NoNetwork;
        self.metadata.estimate(&self.winget, head, p, cancel)
    }

    fn icons(&self, packages: &[Package], cancelled: &dyn Fn() -> bool) -> Vec<Option<Icon>> {
        icons::load(packages, cancelled)
    }

    fn delay(&self) {
        std::thread::sleep(Duration::from_secs(2));
    }

    fn running(&self, packages: &[Package]) -> Vec<bool> {
        crate::running::check(packages)
    }

    fn self_updating(&self, packages: &[Package]) -> Vec<bool> {
        crate::running::self_updating(packages)
    }

    fn elevation_allowed(&self) -> Result<(), BoxError> {
        #[cfg(windows)]
        {
            install_location::ProtectedExe::current().map(|_| ())
        }
        #[cfg(not(windows))]
        {
            Err("관리자 권한 실행은 Windows에서만 합니다.".into())
        }
    }

    fn check_elevation(&self, target: &Target) -> Result<(), BoxError> {
        #[cfg(windows)]
        {
            elevation::check_elevation(target)
        }
        #[cfg(not(windows))]
        {
            let _ = target;
            Err("관리자 권한 실행은 Windows에서만 합니다.".into())
        }
    }
}


pub fn elevated_batch(args: &[String]) -> i32 {
    #[cfg(windows)]
    {
        if harden_elevated().is_err() {
            return 1;
        }
        let code = i32::from(elevation::serve(args).is_err());
        // What installers left in TEMP; the next elevated start empties it too.
        if let Ok(tmp) = std::env::var("TEMP") {
            let _ = std::fs::remove_dir_all(&tmp);
        }
        code
    }
    #[cfg(not(windows))]
    {
        let _ = args;
        1
    }
}

#[cfg(windows)]
mod elevation {
    use super::*;
    use std::io;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::path::Path;
    use std::sync::atomic::Ordering;
    use std::time::Instant;

    use freshet_core::elevation::{self as plan, MAX_PLAN_BYTES};
    use freshet_core::engine::{ElevationCancelled, ElevationInterrupted};
    use freshet_core::process;
    use windows::Win32::Foundation::{
        ERROR_CANCELLED, ERROR_FILE_NOT_FOUND, ERROR_IO_PENDING, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED,
        FILETIME, HANDLE, HLOCAL, HWND, LocalFree, WAIT_OBJECT_0, WAIT_TIMEOUT,
    };
    use windows::Win32::Security::Authorization::{
        ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
    use windows::Win32::Security::{
        GetTokenInformation, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, TOKEN_ELEVATION,
        TOKEN_GROUPS, TOKEN_INFORMATION_CLASS, TOKEN_LINKED_TOKEN, TOKEN_QUERY, TOKEN_USER,
        TokenElevation, TokenLinkedToken, TokenLogonSid, TokenUser,
    };
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_READ_ATTRIBUTES,
        FILE_READ_DATA, FILE_SHARE_MODE, FILE_WRITE_DATA, OPEN_EXISTING, PIPE_ACCESS_DUPLEX,
        ReadFile, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT, SYNCHRONIZE, WriteFile,
    };
    use windows::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoTaskMemFree, CoUninitialize,
    };
    use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
    };
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, GetNamedPipeClientSessionId,
        GetNamedPipeServerProcessId, GetNamedPipeServerSessionId, PIPE_REJECT_REMOTE_CLIENTS, PeekNamedPipe,
    };
    use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    use windows::Win32::System::Threading::{
        CreateEventW, GetCurrentProcess, GetExitCodeProcess, GetProcessId, GetProcessTimes, OpenProcess,
        OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, WaitForMultipleObjects,
        WaitForSingleObject,
    };
    use windows::Win32::UI::Shell::{
        FOLDERID_ProgramFiles, FOLDERID_System, KNOWN_FOLDER_FLAG, SEE_MASK_NOASYNC,
        SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, SHGetKnownFolderPath, ShellExecuteExW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    use windows::core::{GUID, HSTRING, PCWSTR, PWSTR, w};

    const CONNECT: Duration = Duration::from_secs(15);
    const IO: Duration = Duration::from_secs(10);
    // A normal app can run for an hour and then need version rechecks.
    const IDLE: Duration = Duration::from_secs(70 * 60);
    const MAX_REPLY: usize = 16 * 1024;
    const RUN: u8 = 1;
    const KEEP_ALIVE: u8 = 2;
    const END: u8 = 3;
    const READY: u8 = 4;
    const PROGRESS: u8 = 5;
    const EXIT_CODE: u8 = 6;
    const FAILED: u8 = 7;
    const TIMED_OUT: u8 = 8;
    const CLIENT_ACCESS: u32 = (FILE_READ_DATA.0 | FILE_WRITE_DATA.0 | FILE_READ_ATTRIBUTES.0) | SYNCHRONIZE.0;

    pub(super) fn own(handle: HANDLE) -> Result<OwnedHandle, BoxError> {
        if handle.is_invalid() {
            return Err(windows::core::Error::from_thread().into());
        }
        // A successful Win32 call transferred ownership of this handle.
        Ok(unsafe { OwnedHandle::from_raw_handle(handle.0) })
    }

    pub(super) fn raw(handle: &OwnedHandle) -> HANDLE {
        HANDLE(handle.as_raw_handle())
    }

    fn session_id(pid: u32) -> Result<u32, BoxError> {
        let mut session = 0;
        unsafe { ProcessIdToSessionId(pid, &mut session)? };
        Ok(session)
    }

    fn creation_time(process: HANDLE) -> Result<u64, BoxError> {
        let (mut creation, mut exit, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        unsafe { GetProcessTimes(process, &mut creation, &mut exit, &mut kernel, &mut user)? };
        Ok((u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime))
    }

    fn token(process: HANDLE) -> Result<OwnedHandle, BoxError> {
        let mut token = HANDLE::default();
        unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token)? };
        own(token)
    }

    pub(super) fn token_info<T: Default>(token: &OwnedHandle, class: TOKEN_INFORMATION_CLASS) -> Result<T, BoxError> {
        let mut data = T::default();
        let mut length = 0;
        unsafe { GetTokenInformation(raw(token), class, Some((&mut data as *mut T).cast()), size_of::<T>() as u32, &mut length)? };
        Ok(data)
    }

    fn token_sid(token: &OwnedHandle, class: TOKEN_INFORMATION_CLASS) -> Result<String, BoxError> {
        let mut length = 0;
        // GetTokenInformation sizes the buffer, which must be pointer-aligned.
        let _ = unsafe { GetTokenInformation(raw(token), class, None, 0, &mut length) };
        if length < size_of::<TOKEN_USER>() as u32 {
            return Err("Windows 토큰의 SID를 확인하지 못했습니다.".into());
        }
        let mut buffer = vec![0usize; (length as usize).div_ceil(size_of::<usize>())];
        unsafe { GetTokenInformation(raw(token), class, Some(buffer.as_mut_ptr().cast()), length, &mut length)? };
        let sid: PSID = if class == TokenLogonSid {
            if (length as usize) < size_of::<TOKEN_GROUPS>() {
                return Err("Windows 토큰의 로그인 SID를 확인하지 못했습니다.".into());
            }
            let groups = unsafe { &*buffer.as_ptr().cast::<TOKEN_GROUPS>() };
            if groups.GroupCount != 1 {
                return Err("Windows 토큰의 로그인 SID를 확인하지 못했습니다.".into());
            }
            groups.Groups[0].Sid
        } else {
            unsafe { (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid }
        };
        sid_string(sid)
    }

    pub(super) fn sid_string(sid: PSID) -> Result<String, BoxError> {
        let mut string = PWSTR::null();
        unsafe { ConvertSidToStringSidW(sid, &mut string)? };
        let result = unsafe { string.to_string() };
        unsafe { let _ = LocalFree(Some(HLOCAL(string.0.cast()))); }
        Ok(result?)
    }

    fn check_ui_token(process: &OwnedHandle) -> Result<String, BoxError> {
        let ui = token(raw(process))?;
        let helper = token(unsafe { GetCurrentProcess() })?;
        let ui_logon = token_sid(&ui, TokenLogonSid)?;
        let wrong_token = "같은 Windows 계정의 로그인에서 관리자 권한을 승인해야 합니다.";
        if token_info::<TOKEN_ELEVATION>(&helper, TokenElevation)?.TokenIsElevated == 0
            || token_sid(&ui, TokenUser)? != token_sid(&helper, TokenUser)?
        {
            return Err(wrong_token.into());
        }
        if token_sid(&helper, TokenLogonSid)? != ui_logon {
            let linked = token_info::<TOKEN_LINKED_TOKEN>(&helper, TokenLinkedToken)
                .and_then(|linked| own(linked.LinkedToken))
                .map_err(|_| wrong_token)?;
            if token_sid(&linked, TokenLogonSid)? != ui_logon {
                return Err(wrong_token.into());
            }
        }
        Ok(ui_logon)
    }

    pub(super) fn known_folder(id: &GUID) -> Result<String, BoxError> {
        let path = unsafe { SHGetKnownFolderPath(id, KNOWN_FOLDER_FLAG(0), None)? };
        let result = unsafe { path.to_string() };
        unsafe { CoTaskMemFree(Some(path.0.cast())); }
        Ok(result?)
    }

    fn check_target<'a>(target: &'a Target, winget_exe: &Path, system: &Path) -> Result<plan::VerifiedTarget<'a>, BoxError> {
        target.verify(|args| {
            process::run_program_in(winget_exe, args, system, &mut |_| {}, Duration::from_secs(30), &AtomicBool::new(false))
                .map_err(|error| format!("관리자 권한 업데이트의 설치 정보를 조회하지 못했습니다. {error}").into())
        })
    }

    pub(super) fn check_elevation(target: &Target) -> Result<(), BoxError> {
        install_location::ProtectedExe::current()?;
        target.validate()?;
        let winget = process::locate_registered_winget(&known_folder(&FOLDERID_ProgramFiles)?)?;
        let system = known_folder(&FOLDERID_System)?;
        check_target(target, &winget, Path::new(&system)).map(|_| ())
    }

    fn sha256(bytes: &[u8]) -> Result<[u8; 32], BoxError> {
        let mut digest = [0u8; 32];
        unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut digest).ok()? };
        Ok(digest)
    }

    fn pipe_name(batch_id: &str) -> HSTRING {
        HSTRING::from(format!(r"\\.\pipe\Freshet.Elevation.{batch_id}"))
    }

    fn create_server(name: &HSTRING, logon_sid: &str) -> Result<OwnedHandle, BoxError> {
        // Write data excludes FILE_APPEND_DATA, which would let the client create another instance.
        // The owner ACE removes its implicit WRITE_DAC. The medium label permits the UI to write.
        let sddl = HSTRING::from(format!("D:P(D;;WD;;;OW)(A;;0x{CLIENT_ACCESS:x};;;{logon_sid})S:(ML;;NW;;;ME)"));
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(&sddl, SDDL_REVISION_1, &mut descriptor, None)? };
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: false.into(),
        };
        let result = own(unsafe {
            CreateNamedPipeW(name, PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_REJECT_REMOTE_CLIENTS, 1, 64 * 1024, 64 * 1024, 0, Some(&attributes))
        });
        unsafe { let _ = LocalFree(Some(HLOCAL(descriptor.0))); }
        result
    }

    fn open_client(name: &HSTRING, process: &OwnedHandle) -> Result<OwnedHandle, BoxError> {
        let deadline = Instant::now() + CONNECT;
        loop {
            match unsafe {
                CreateFileW(name, CLIENT_ACCESS, FILE_SHARE_MODE(0), None, OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION, None)
            } {
                Ok(handle) => return own(handle),
                Err(e) if [ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY].iter().any(|code| e.code() == code.to_hresult()) => {}
                Err(e) => return Err(e.into()),
            }
            let exited = if Instant::now() >= deadline {
                unsafe { WaitForSingleObject(raw(process), 0) == WAIT_OBJECT_0 }
            } else {
                match unsafe { WaitForSingleObject(raw(process), 50) } {
                    WAIT_TIMEOUT => continue,
                    waited => waited == WAIT_OBJECT_0,
                }
            };
            let base = "관리자 권한 보조 프로세스와 연결하지 못했습니다. 같은 Windows 계정으로 승인했는지 확인하세요.";
            if exited {
                let mut code = 0u32;
                if unsafe { GetExitCodeProcess(raw(process), &mut code) }.is_ok() {
                    return Err(format!("{base} (종료 코드 {code})").into());
                }
            }
            return Err(base.into());
        }
    }

    struct Pipe {
        handle: OwnedHandle,
        peer: OwnedHandle,
    }

    impl Pipe {
        fn authenticate(&self, server: bool, expected_session: u32) -> Result<(), BoxError> {
            let (mut pid, mut session) = (0, 0);
            unsafe {
                let pipe = raw(&self.handle);
                if server {
                    GetNamedPipeClientProcessId(pipe, &mut pid)?;
                    GetNamedPipeClientSessionId(pipe, &mut session)?;
                } else {
                    GetNamedPipeServerProcessId(pipe, &mut pid)?;
                    GetNamedPipeServerSessionId(pipe, &mut session)?;
                }
                if pid == 0 || pid != GetProcessId(raw(&self.peer)) || session != expected_session
                    || WaitForSingleObject(raw(&self.peer), 0) != WAIT_TIMEOUT
                {
                    return Err("관리자 권한 연결 상대를 확인하지 못했습니다.".into());
                }
            }
            Ok(())
        }

        fn io(&self, deadline: Instant, operation: impl FnOnce(HANDLE, &mut OVERLAPPED) -> windows::core::Result<()>) -> Result<usize, BoxError> {
            if deadline <= Instant::now() {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "관리자 권한 연결 시간이 초과되었습니다.").into());
            }
            let pipe = raw(&self.handle);
            let event = own(unsafe { CreateEventW(None, true, false, PCWSTR::null())? })?;
            let mut overlapped = OVERLAPPED { hEvent: raw(&event), ..Default::default() };
            match operation(pipe, &mut overlapped) {
                Ok(()) => {}
                Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => return Ok(0),
                Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
                    let remaining = deadline.saturating_duration_since(Instant::now()).as_millis() as u32;
                    let waited = unsafe { WaitForMultipleObjects(&[raw(&event), raw(&self.peer)], false, remaining) };
                    if waited != WAIT_OBJECT_0 {
                        // Operation, buffer and event must remain alive until cancellation completes.
                        unsafe {
                            let _ = CancelIoEx(pipe, Some(&overlapped));
                            let _ = GetOverlappedResult(pipe, &overlapped, &mut 0, true);
                        }
                        return if waited == WAIT_TIMEOUT {
                            Err(io::Error::new(io::ErrorKind::TimedOut, "관리자 권한 연결 시간이 초과되었습니다.").into())
                        } else {
                            Err("관리자 권한 연결 상대가 종료되었습니다.".into())
                        };
                    }
                }
                Err(e) => return Err(e.into()),
            }
            let mut transferred = 0;
            unsafe { GetOverlappedResult(pipe, &overlapped, &mut transferred, false)? };
            Ok(transferred as usize)
        }

        fn read_exact(&self, mut bytes: &mut [u8], deadline: Instant) -> Result<(), BoxError> {
            while !bytes.is_empty() {
                let read = self.io(deadline, |pipe, overlapped| unsafe { ReadFile(pipe, Some(bytes), None, Some(overlapped)) })?;
                if read == 0 {
                    return Err("관리자 권한 연결이 닫혔습니다.".into());
                }
                bytes = &mut bytes[read..];
            }
            Ok(())
        }

        fn receive(&self, max: usize, deadline: Instant) -> Result<Vec<u8>, BoxError> {
            let mut header = [0; 4];
            self.read_exact(&mut header, deadline)?;
            let len = u32::from_le_bytes(header) as usize;
            if len == 0 || len > max {
                return Err("관리자 권한 연결 메시지의 길이가 올바르지 않습니다.".into());
            }
            let mut bytes = vec![0; len];
            self.read_exact(&mut bytes, deadline)?;
            Ok(bytes)
        }

        fn send(&self, bytes: &[u8]) -> Result<(), BoxError> {
            let mut frame = Vec::with_capacity(4 + bytes.len());
            frame.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            frame.extend_from_slice(bytes);
            let wrote = self.io(Instant::now() + IO, |pipe, overlapped| unsafe { WriteFile(pipe, Some(&frame), None, Some(overlapped)) })?;
            if wrote != frame.len() {
                return Err("관리자 권한 연결 메시지를 끝까지 전송하지 못했습니다.".into());
            }
            Ok(())
        }

        fn reply(&self, kind: u8, bytes: &[u8]) -> Result<(), BoxError> {
            let mut reply = Vec::with_capacity(1 + bytes.len());
            reply.push(kind);
            reply.extend_from_slice(bytes);
            self.send(&reply)
        }
    }

    fn launch(params: &HSTRING, directory: &HSTRING) -> Result<OwnedHandle, BoxError> {
        install_location::launch_checked(install_location::ProtectedExe::current(), |path| {
            let exe = HSTRING::from(path.as_os_str());
            let mut info = SHELLEXECUTEINFOW {
                cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
                fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
                hwnd: HWND(process::elevated::OWNER_WINDOW.load(Ordering::Relaxed) as *mut _),
                lpVerb: w!("runas"),
                lpFile: PCWSTR(exe.as_ptr()),
                lpParameters: PCWSTR(params.as_ptr()),
                lpDirectory: PCWSTR(directory.as_ptr()),
                nShow: SW_HIDE.0,
                ..Default::default()
            };
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok()? };
            let launched = unsafe { ShellExecuteExW(&mut info) };
            unsafe { CoUninitialize() };
            match launched {
                Ok(()) => own(info.hProcess),
                Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => Err(Box::new(ElevationCancelled)),
                Err(e) => Err(format!("관리자 권한으로 실행하지 못했습니다: {e}").into()),
            }
        })
    }

    pub(super) struct Session {
        pipe: Option<Pipe>,
        count: usize,
    }

    impl Session {
        pub(super) fn start(targets: &[Target]) -> Result<Self, BoxError> {
            let batch_id = uuid::Uuid::new_v4().simple().to_string();
            let bytes = plan::encode(&batch_id, targets)?;
            let digest = sha256(&bytes)?.iter().map(|b| format!("{b:02x}")).collect::<String>();
            let pid = std::process::id();
            let session = session_id(pid)?;
            let created = creation_time(unsafe { GetCurrentProcess() })?;
            let params = HSTRING::from(format!("{} {} {batch_id} {pid} {created:016x} {digest}", plan::SWITCH, plan::VERSION));
            let peer = launch(&params, &HSTRING::from(known_folder(&FOLDERID_System)?))?;
            let handle = open_client(&pipe_name(&batch_id), &peer)?;
            let pipe = Pipe { handle, peer };
            pipe.authenticate(false, session)?;
            pipe.send(&bytes)?;
            let reply = pipe.receive(MAX_REPLY, Instant::now() + IO)?;
            match reply.as_slice() {
                [READY] => Ok(Self { pipe: Some(pipe), count: targets.len() }),
                [FAILED, text @ ..] => Err(std::str::from_utf8(text)?.to_owned().into()),
                _ => Err("관리자 권한 업데이트 목록을 승인하지 못했습니다.".into()),
            }
        }

        fn request(pipe: &Pipe, index: usize, progress: &mut dyn FnMut(&str), timeout: Duration) -> Result<Result<CommandResult, BoxError>, BoxError> {
            let deadline = Instant::now() + timeout + Duration::from_secs(120);
            pipe.reply(RUN, &(index as u32).to_le_bytes())?;
            let mut output = String::new();
            loop {
                let reply = pipe.receive(MAX_REPLY, deadline)?;
                match reply.as_slice() {
                    [PROGRESS, text @ ..] => {
                        let text = std::str::from_utf8(text)?;
                        progress(text);
                        output.push_str(text);
                    }
                    [EXIT_CODE, a, b, c, d] => {
                        let exit_code = i32::from_le_bytes([*a, *b, *c, *d]);
                        return Ok(Ok(CommandResult { exit_code, output, error: String::new() }));
                    }
                    [TIMED_OUT] => return Ok(Err(process::TIMED_OUT.into())),
                    [FAILED, text @ ..] => return Ok(Err(std::str::from_utf8(text)?.to_owned().into())),
                    _ => return Err("관리자 권한 연결 응답이 올바르지 않습니다.".into()),
                }
            }
        }
    }

    impl ElevatedBatch for Session {
        fn keep_alive(&mut self) {
            if let Some(pipe) = &self.pipe && pipe.send(&[KEEP_ALIVE]).is_err() {
                self.pipe = None;
            }
        }

        fn run(&mut self, index: usize, progress: &mut dyn FnMut(&str), timeout: Duration) -> Result<CommandResult, BoxError> {
            let pipe = self.pipe.as_ref().ok_or("관리자 권한 연결이 종료되었습니다. 목록을 새로 조회하세요.")?;
            match Self::request(pipe, index, progress, timeout) {
                Ok(result) => {
                    if index + 1 == self.count {
                        let _ = pipe.send(&[END]);
                        self.pipe = None;
                    }
                    result
                }
                Err(e) => {
                    self.pipe = None;
                    Err(Box::new(ElevationInterrupted(e.to_string())))
                }
            }
        }
    }

    impl Drop for Session {
        fn drop(&mut self) {
            if let Some(pipe) = &self.pipe {
                let _ = pipe.send(&[END]);
            }
        }
    }

    fn set_child_cleanup(job: &OwnedHandle, enabled: bool) -> Result<(), BoxError> {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        if enabled {
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        }
        unsafe { SetInformationJobObject(raw(job), JobObjectExtendedLimitInformation, (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(), size_of_val(&limits) as u32)? };
        Ok(())
    }

    fn protect_children() -> Result<OwnedHandle, BoxError> {
        let job = own(unsafe { CreateJobObjectW(None, PCWSTR::null())? })?;
        set_child_cleanup(&job, true)?;
        unsafe { AssignProcessToJobObject(raw(&job), GetCurrentProcess())? };
        Ok(job)
    }

    fn upgrade_target(pipe: &Pipe, target: &Target, winget_exe: &Path, system: &Path) -> Result<CommandResult, BoxError> {
        let cancel = AtomicBool::new(false);
        let mut progress = |text: &str| {
            if pipe.reply(PROGRESS, text.as_bytes()).is_err() {
                std::process::exit(1);
            }
        };
        let verified = check_target(target, winget_exe, system)?;
        progress(&format!("모든 사용자용 설치 · 설치 관리자 유형 {}\n", verified.installer()));
        let args = verified.arguments()?;
        process::run_program_in(winget_exe, &args, system, &mut progress, Duration::from_secs(60 * 60), &cancel)
    }

    fn serve_targets(pipe: &Pipe, targets: &[Target], winget_exe: &Path, system: &Path, active: &AtomicBool) -> Result<(), BoxError> {
        pipe.send(&[READY])?;
        for (index, target) in targets.iter().enumerate() {
            loop {
                let request = pipe.receive(5, Instant::now() + IDLE)?;
                match request.as_slice() {
                    [KEEP_ALIVE] => continue,
                    [END] => return Ok(()),
                    [RUN, a, b, c, d] if u32::from_le_bytes([*a, *b, *c, *d]) as usize == index => break,
                    _ => return Err("승인한 관리자 권한 업데이트 순서가 올바르지 않습니다.".into()),
                }
            }
            active.store(true, Ordering::Release);
            let result = upgrade_target(pipe, target, winget_exe, system);
            active.store(false, Ordering::Release);
            match result {
                Ok(result) => pipe.reply(EXIT_CODE, &result.exit_code.to_le_bytes())?,
                Err(e) if e.to_string() == process::TIMED_OUT => pipe.send(&[TIMED_OUT])?,
                Err(e) => pipe.reply(FAILED, e.to_string().as_bytes())?,
            }
        }
        // The acknowledgement guarantees that the final reply was read.
        if pipe.receive(1, Instant::now() + IO)? != [END] {
            return Err("관리자 권한 업데이트를 마무리하지 못했습니다.".into());
        }
        Ok(())
    }

    pub(super) fn serve(args: &[String]) -> Result<(), BoxError> {
        let [version, batch_id, pid, created, digest] = args else {
            return Err("관리자 권한 시작 인자가 올바르지 않습니다.".into());
        };
        if version != plan::VERSION || !plan::lower_hex(batch_id, 32) || !plan::lower_hex(created, 16)
            || !plan::lower_hex(digest, 64) || pid.len() > 10 || !pid.bytes().all(|b| b.is_ascii_digit())
        {
            return Err("관리자 권한 시작 인자가 올바르지 않습니다.".into());
        }
        if let Ok(system) = known_folder(&FOLDERID_System) {
            let _ = std::env::set_current_dir(&system);
        }
        install_location::ProtectedExe::current()?;
        let (pid, created) = (pid.parse()?, u64::from_str_radix(created, 16)?);
        let mut expected_digest = [0; 32];
        for (index, byte) in expected_digest.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&digest[index * 2..index * 2 + 2], 16)?;
        }
        let session = session_id(std::process::id())?;
        let peer = own(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, pid)? })?;
        if session_id(pid)? != session || creation_time(raw(&peer))? != created
            || unsafe { WaitForSingleObject(raw(&peer), 0) } != WAIT_TIMEOUT
        {
            return Err("업데이트를 요청한 Freshet 프로세스를 확인하지 못했습니다.".into());
        }
        let logon = check_ui_token(&peer)?;
        let handle = create_server(&pipe_name(batch_id), &logon)?;
        let pipe = Pipe { handle, peer };
        pipe.io(Instant::now() + CONNECT, |pipe, overlapped| unsafe { ConnectNamedPipe(pipe, Some(overlapped)) })?;
        pipe.authenticate(true, session)?;
        let bytes = pipe.receive(MAX_PLAN_BYTES, Instant::now() + IO)?;
        let ready = (|| -> Result<_, BoxError> {
            let targets = plan::approve(&bytes, batch_id, &expected_digest, sha256)?;
            let winget = process::locate_registered_winget(&known_folder(&FOLDERID_ProgramFiles)?)?;
            let system = known_folder(&FOLDERID_System)?;
            Ok((targets, winget, system, protect_children()?))
        })();
        let (targets, winget, system, job) = match ready {
            Ok(ready) => ready,
            Err(e) => {
                pipe.reply(FAILED, e.to_string().as_bytes())?;
                let _ = pipe.receive(1, Instant::now() + IO);
                return Err(e);
            }
        };
        let done = AtomicBool::new(false);
        let active = AtomicBool::new(false);
        let result = std::thread::scope(|scope| {
            scope.spawn(|| {
                // This also watches for a disconnected UI while winget is silent.
                while !done.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(100));
                    if active.load(Ordering::Acquire)
                        && (unsafe { WaitForSingleObject(raw(&pipe.peer), 0) } != WAIT_TIMEOUT
                            || unsafe { PeekNamedPipe(raw(&pipe.handle), None, 0, None, None, None) }.is_err())
                    {
                        std::process::exit(1);
                    }
                }
            });
            let result = serve_targets(&pipe, &targets, &winget, Path::new(&system), &active);
            done.store(true, Ordering::Relaxed);
            result
        });
        if result.is_ok() {
            // Normal completion or Stop has let the current installer finish.
            set_child_cleanup(&job, false)?;
        }
        result
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use windows::Win32::Foundation::ERROR_ACCESS_DENIED;

        #[test]
        fn local_pipe_checks_peers_and_limits_client_access() {
            let pid = std::process::id();
            let same_process = || own(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, pid).unwrap() }).unwrap();
            let current = token(unsafe { GetCurrentProcess() }).unwrap();
            let logon = token_sid(&current, TokenLogonSid).unwrap();
            let session = session_id(pid).unwrap();
            let name = pipe_name(&uuid::Uuid::new_v4().simple().to_string());

            let wrong_logon = create_server(&name, "S-1-5-5-0-0").unwrap();
            assert_eq!(unsafe {
                CreateFileW(&name, CLIENT_ACCESS, FILE_SHARE_MODE(0), None, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, None)
            }.unwrap_err().code(), ERROR_ACCESS_DENIED.to_hresult());
            drop(wrong_logon);

            let handle = create_server(&name, &logon).unwrap();
            // A second server cannot be created even without the first-instance flag.
            let second = own(unsafe {
                CreateNamedPipeW(&name, PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED,
                    PIPE_REJECT_REMOTE_CLIENTS, 1, 64 * 1024, 64 * 1024, 0, None)
            });
            assert_eq!(second.unwrap_err().downcast::<windows::core::Error>().unwrap().code(), ERROR_ACCESS_DENIED.to_hresult());
            assert!(create_server(&name, &logon).is_err());
            let server = Pipe { handle, peer: same_process() };
            let client_peer = same_process();
            let client = Pipe { handle: open_client(&name, &client_peer).unwrap(), peer: client_peer };

            server.io(Instant::now() + CONNECT, |pipe, overlapped| unsafe { ConnectNamedPipe(pipe, Some(overlapped)) }).unwrap();
            client.authenticate(false, session).unwrap();
            server.authenticate(true, session).unwrap();
            assert!(server.authenticate(true, session.wrapping_add(1)).is_err());

            let timeout = server.receive(5, Instant::now() + Duration::from_millis(25)).unwrap_err();
            assert_eq!(timeout.downcast_ref::<io::Error>().unwrap().kind(), io::ErrorKind::TimedOut);
            client.send(&[RUN, 0, 0, 0, 0]).unwrap();
            assert_eq!(server.receive(5, Instant::now() + IO).unwrap(), [RUN, 0, 0, 0, 0]);
            server.reply(EXIT_CODE, &0i32.to_le_bytes()).unwrap();
            assert_eq!(client.receive(MAX_REPLY, Instant::now() + IO).unwrap(), [EXIT_CODE, 0, 0, 0, 0]);
            drop(client);
            assert!(server.receive(5, Instant::now() + IO).is_err());
            assert!(unsafe { PeekNamedPipe(raw(&server.handle), None, 0, None, None, None) }.is_err());
        }

        #[test]
        fn open_client_reports_exit_code_when_helper_exits_early() {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;

            let cmd = Path::new(&known_folder(&FOLDERID_System).unwrap()).join("cmd.exe");
            let mut child = std::process::Command::new(cmd)
                .args(["/c", "exit", "7"])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .unwrap();
            assert_eq!(child.wait().unwrap().code(), Some(7));
            let handle = OwnedHandle::from(child);
            let name = pipe_name(&uuid::Uuid::new_v4().simple().to_string());
            let err = open_client(&name, &handle).unwrap_err().to_string();
            assert_eq!(
                err,
                "관리자 권한 보조 프로세스와 연결하지 못했습니다. 같은 Windows 계정으로 승인했는지 확인하세요. (종료 코드 7)"
            );
        }
    }
}

#[cfg(test)]
mod gate_tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use freshet_core::elevation::{Target, review_rejections};
    use freshet_core::engine::{Attempt, Commands, ElevatedBatch};
    use freshet_core::list::{QueueEvent, run_queue};
    use freshet_core::model::{InstallUi, Package, Preferences};
    use freshet_core::storage::Storage;

    use super::*;
    use crate::preview::Preview;

    fn pkg(id: &str, source: &str) -> Package {
        Package {
            name: id.into(),
            id: id.into(),
            source: source.into(),
            installed: "1.0".into(),
            available: "2.0".into(),
        }
    }

    struct GatedCommands {
        runas_calls: AtomicUsize,
        plain_runs: std::sync::Mutex<Vec<String>>,
    }

    impl Commands for GatedCommands {
        fn start_elevated_batch(&self, _targets: &[Target]) -> Result<Option<Box<dyn ElevatedBatch>>, BoxError> {
            #[cfg(windows)]
            {
                install_location::launch_checked(install_location::ProtectedExe::current(), |_| {
                    self.runas_calls.fetch_add(1, Ordering::SeqCst);
                    unreachable!("runas must never be called when install location gate is false");
                })
            }
            #[cfg(not(windows))]
            {
                Err(ELEVATION_INSTALL_REQUIRED.into())
            }
        }

        fn run(&self, args: &[String], _: &mut dyn FnMut(&str), _: Duration, _: &AtomicBool) -> Result<CommandResult, BoxError> {
            let id = args.iter().position(|a| a == "--id").and_then(|i| args.get(i + 1)).cloned().unwrap_or_default();
            self.plain_runs.lock().unwrap().push(id);
            Ok(CommandResult::default())
        }

        fn installed_version(&self, p: &Package) -> Result<String, BoxError> {
            Ok(p.available.clone())
        }
    }

    #[test]
    fn gate_false_triggers_zero_runas_across_all_paths() {
        let root = std::env::temp_dir().join(format!("freshet-gate-test-{}", uuid::Uuid::new_v4().simple()));
        let storage = Storage::open(&root).unwrap();
        let real = Real::new(root.clone());

        let plain_a = pkg("Plain.A", "winget");
        let machine_b = pkg("Machine.B", "winget");
        let plain_c = pkg("Plain.C", "winget");
        let saved_admin_d = pkg("SavedAdmin.D", "winget");
        let mut prefs = Preferences::default();
        prefs.admin_packages.push(saved_admin_d.hold_key());
        assert!(prefs.runs_elevated(&machine_b, true));
        assert!(prefs.runs_elevated(&saved_admin_d, false));
        assert!(!prefs.runs_elevated(&plain_a, false));

        // 1. History retry path: elevation_allowed blocks before saving prefs or running runas.
        assert_eq!(real.elevation_allowed().unwrap_err().to_string(), ELEVATION_INSTALL_REQUIRED);

        // 2. Pre-review filter (batch + machine-wide + saved admin preference): rejects elevated rows before confirmation.
        let rows = [(&plain_a, false), (&machine_b, true), (&plain_c, false), (&saved_admin_d, false)];
        let selection: Vec<(usize, Option<Target>)> = rows.iter().enumerate().map(|(i, (p, mw))| {
            let target = prefs.runs_elevated(p, *mw).then(|| Target::new(p, &Attempt::plain(InstallUi::Silent)));
            (i, target)
        }).collect();
        let excluded = review_rejections(&selection, |target| real.check_elevation(target));
        assert_eq!(excluded.iter().map(|(i, _)| *i).collect::<Vec<_>>(), [1, 3]);
        assert!(excluded.iter().all(|(_, reason)| reason == ELEVATION_INSTALL_REQUIRED));

        // 3. Remaining plain apps proceed normally with 0 runas calls.
        let gated = GatedCommands { runas_calls: AtomicUsize::new(0), plain_runs: Default::default() };
        let remaining = [plain_a.clone(), plain_c.clone()];
        let (tally, err) = run_queue(&storage, &gated, &remaining, &|_| Attempt::plain(InstallUi::Silent), &AtomicBool::new(false), &|| {}, &mut |event| {
            assert!(!matches!(event, QueueEvent::AwaitingElevation));
        });
        assert!(err.is_none());
        assert_eq!(tally.succeeded, 2);
        assert_eq!(gated.runas_calls.load(Ordering::SeqCst), 0);
        assert_eq!(*gated.plain_runs.lock().unwrap(), ["Plain.A", "Plain.C"]);

        // 4. Defense-in-depth batch execution: even if elevated items reach run_queue, runas is 0 and plain apps still run.
        let gated_mixed = GatedCommands { runas_calls: AtomicUsize::new(0), plain_runs: Default::default() };
        let all = [plain_a.clone(), machine_b.clone(), plain_c.clone(), saved_admin_d.clone()];
        let (tally, err) = run_queue(
            &storage,
            &gated_mixed,
            &all,
            &|p| Attempt { elevated: prefs.runs_elevated(p, p.id == "Machine.B"), ..Attempt::plain(InstallUi::Silent) },
            &AtomicBool::new(false),
            &|| {},
            &mut |_| {},
        );
        assert!(err.is_none());
        assert_eq!(gated_mixed.runas_calls.load(Ordering::SeqCst), 0);
        assert_eq!((tally.succeeded, tally.failed), (2, 2));
        assert_eq!(*gated_mixed.plain_runs.lock().unwrap(), ["Plain.A", "Plain.C"]);

        // 5. Real backend start_elevated_batch and legacy single run_elevated both refuse without runas.
        let target_b = Target::new(&machine_b, &Attempt::plain(InstallUi::Silent));
        assert_eq!(real.commands().start_elevated_batch(&[target_b]).err().unwrap().to_string(), ELEVATION_INSTALL_REQUIRED);
        let log = root.join("legacy.log");
        std::fs::write(&log, "").unwrap();
        assert!(real.commands().run_elevated(&machine_b, InstallUi::Silent, true, &log, &mut |_| {}, Duration::from_secs(1)).is_err());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn preview_mock_switch_controls_preview_gate_only() {
        let root = std::env::temp_dir().join(format!("freshet-preview-gate-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let log = root.join("preview.log");
        std::fs::write(&log, "").unwrap();

        let winget_target = Target::new(&pkg("Google.Chrome", "winget"), &Attempt::plain(InstallUi::Silent));
        let custom_target = Target::new(&pkg("Custom.App", "private"), &Attempt::plain(InstallUi::Silent));

        let off = Preview::new(12, false);
        assert_eq!(off.elevation_allowed().unwrap_err().to_string(), ELEVATION_INSTALL_REQUIRED);
        assert_eq!(off.check_elevation(&winget_target).unwrap_err().to_string(), ELEVATION_INSTALL_REQUIRED);
        assert_eq!(
            off.commands().run_elevated(&pkg("Google.Chrome", "winget"), InstallUi::Silent, true, &log, &mut |_| {}, Duration::from_secs(1)).unwrap_err().to_string(),
            ELEVATION_INSTALL_REQUIRED
        );

        let on = Preview::new(12, true);
        assert!(on.elevation_allowed().is_ok());
        assert!(on.check_elevation(&winget_target).is_ok());
        assert!(on.check_elevation(&custom_target).is_err());

        let _ = std::fs::remove_dir_all(&root);
    }
}
