//! Runs one package update and classifies the result. Port of `UpdateEngine`.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use crate::elevation::Target;
use crate::model::{HistoryEntry, InstallUi, Package, now};
use crate::storage::Storage;
use crate::version::target_reached;
use crate::winget::{CommandResult, hex, upgrade_arguments_for};

pub type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// An approved session accepts only the next index in its fixed target list.
pub trait ElevatedBatch {
    fn keep_alive(&mut self) {}
    fn run(&mut self, index: usize, progress: &mut dyn FnMut(&str), timeout: Duration) -> Result<CommandResult, BoxError>;
}

/// The process boundary, faked in tests so no real installer ever runs.
pub trait Commands {
    fn run(&self, args: &[String], progress: &mut dyn FnMut(&str), timeout: Duration, cancel: &AtomicBool) -> Result<CommandResult, Box<dyn std::error::Error + Send + Sync>>;
    fn installed_version(&self, p: &Package) -> Result<String, Box<dyn std::error::Error + Send + Sync>>;
    /// The app's program file if it is on disk now (see
    /// [`crate::icons::installed_program`]). `None` where it can't be told.
    fn installed_program(&self, p: &Package) -> Option<String> {
        let _ = p;
        None
    }
    /// Opens the one real approval session. Preview uses its per-item simulator.
    fn start_elevated_batch(&self, _: &[Target]) -> Result<Option<Box<dyn ElevatedBatch>>, BoxError> {
        Ok(None)
    }
    /// Per-item simulation used by preview and tests.
    fn run_elevated(
        &self,
        p: &Package,
        ui: InstallUi,
        all_users: bool,
        log: &Path,
        progress: &mut dyn FnMut(&str),
        timeout: Duration,
    ) -> Result<CommandResult, Box<dyn std::error::Error + Send + Sync>> {
        let _ = (p, ui, all_users, log, progress, timeout);
        Err("이 환경에서는 관리자 권한으로 실행할 수 없습니다.".into())
    }
}

/// The user said no to Windows' administrator prompt. Nothing ran.
#[derive(Debug)]
pub struct ElevationCancelled;

impl std::fmt::Display for ElevationCancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Windows 권한 확인 창에서 취소해 설치하지 않았습니다.")
    }
}
impl std::error::Error for ElevationCancelled {}

/// The channel failed after an install was requested; its outcome is unknown.
#[derive(Debug)]
pub struct ElevationInterrupted(pub String);

impl std::fmt::Display for ElevationInterrupted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "관리자 권한 연결이 끊겨 설치 결과를 확인하지 못했습니다. 목록을 새로 조회하세요. {}", self.0)
    }
}
impl std::error::Error for ElevationInterrupted {}

/// How one package is to be updated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attempt {
    pub ui: InstallUi,
    /// Run winget with administrator rights, for this package only.
    pub elevated: bool,
    /// The record ID of the attempt this retries, if any.
    pub retry_of: String,
    /// Installed for all users: an MSI is then told so with `ALLUSERS=1`.
    pub machine_wide: bool,
}

impl Attempt {
    pub fn plain(ui: InstallUi) -> Self {
        Self { ui, elevated: false, retry_of: String::new(), machine_wide: false }
    }
}

/// Whether to pass `ALLUSERS=1`: for an app installed for all users whose new
/// installer is an MSI. Asks `winget show`; if that fails, nothing is added.
pub fn all_users(
    p: &Package,
    show: impl FnOnce(&[String]) -> Option<CommandResult>,
    note: &mut dyn FnMut(&str),
) -> bool {
    if crate::table::same_name(&p.source, "msstore") {
        return false;
    }
    let kind = show(&crate::winget::show_arguments(p)).filter(|r| r.exit_code == 0).and_then(|r| crate::winget::installer_type(&r.output));
    let on = kind.as_deref().is_some_and(crate::winget::is_msi);
    let note_text = match &kind {
        Some(k) if on => format!("모든 사용자용 설치 · 설치 관리자 유형 {k} → {} 전달\n", crate::winget::ALL_USERS),
        Some(k) => format!("모든 사용자용 설치 · 설치 관리자 유형 {k}\n"),
        None => "모든 사용자용 설치 · 설치 관리자 유형을 확인하지 못함\n".into(),
    };
    note(&note_text);
    on
}

pub struct Hooks<'a> {
    pub started: &'a mut dyn FnMut(&HistoryEntry),
    pub progress: &'a mut dyn FnMut(&str),
    pub verifying: &'a mut dyn FnMut(),
    /// Pause between version re-checks; 2 s in the app, none in tests.
    pub delay: &'a dyn Fn(),
}

pub fn default_delay() {
    std::thread::sleep(Duration::from_secs(2));
}

fn append(path: &str, text: &str) -> io::Result<()> {
    OpenOptions::new().append(true).create(true).open(path)?.write_all(text.as_bytes())
}

fn is_reboot(code: i32) -> bool {
    code == 3010 || code == 1641
}

/// Updates one package. An error before the installer starts (history or log
/// not writable) is returned as is; after that, every outcome is recorded.
/// An update is never cancelled once its installer runs; only the timeout ends it.
pub fn execute(storage: &Storage, commands: &dyn Commands, p: &Package, attempt: &Attempt, hooks: Hooks) -> io::Result<HistoryEntry> {
    execute_item(storage, commands, p, attempt, Elevation::Simulate, hooks)
}

pub(crate) enum Elevation<'a> {
    Simulate,
    Batch(&'a mut dyn ElevatedBatch, usize),
    Rejected(&'a BoxError),
}

pub(crate) fn execute_item(storage: &Storage, commands: &dyn Commands, p: &Package, attempt: &Attempt, elevation: Elevation<'_>, hooks: Hooks) -> io::Result<HistoryEntry> {
    let mut entry = HistoryEntry::for_package(p);
    entry.elevated = attempt.elevated;
    entry.retry_of = attempt.retry_of.clone();
    entry.log_file = storage.log_path(&entry.record_id).to_string_lossy().into_owned();
    // If durable history cannot be written, never start an installer.
    storage.save_entry(&entry)?;
    let how = if attempt.elevated { "관리자 권한으로 실행\n" } else { "" };
    fs::write(&entry.log_file, format!("Freshet · {}\n{} [{}] {} -> {}\n{how}\n", crate::model::dotnet_time::format(&entry.started), p.id, p.source, p.installed, p.available))?;
    (hooks.started)(&entry);

    let log = entry.log_file.clone();
    // Some installers remove the old version, fail to put the new one in place
    // and still report success; the uninstall entry then shows the new version.
    let program_before = if matches!(elevation, Elevation::Rejected(_)) { None } else { commands.installed_program(p) };
    let run = || -> Result<(), BoxError> {
        // Fixed 60-minute ceiling, as in 1.x.
        let timeout = Duration::from_secs(60 * 60);
        let mut progress = |text: &str| {
            let _ = append(&log, text);
            (hooks.progress)(text);
        };
        let result = match elevation {
            Elevation::Rejected(error) if error.is::<ElevationCancelled>() => return Err(Box::new(ElevationCancelled)),
            Elevation::Rejected(error) => return Err(error.to_string().into()),
            Elevation::Batch(batch, index) => batch.run(index, &mut progress, timeout)?,
            Elevation::Simulate => {
                let all_users = attempt.machine_wide && all_users(
                    p,
                    |args| commands.run(args, &mut |_| {}, Duration::from_secs(60), &AtomicBool::new(false)).ok(),
                    &mut |note| { let _ = append(&log, note); },
                );
                let args = upgrade_arguments_for(p, attempt.ui, all_users)?;
                if attempt.elevated {
                    commands.run_elevated(p, attempt.ui, all_users, Path::new(&log), hooks.progress, timeout)?
                } else {
                    commands.run(&args, &mut progress, timeout, &AtomicBool::new(false))?
                }
            }
        };
        entry.exit_code = Some(result.exit_code);
        append(&log, &format!("\n[winget 종료 코드] {}\n", hex(result.exit_code)))?;
        if result.exit_code == 0 || is_reboot(result.exit_code) {
            (hooks.verifying)();
            let restart_app = crate::winget::requires_app_restart(&format!("{}\n{}", result.output, result.error));
            for attempt in 0..3 {
                match commands.installed_version(p) {
                    Ok(v) => {
                        entry.after = v;
                        entry.detail.clear();
                    }
                    Err(e) => entry.detail = format!("버전 재확인 실패: {e}"),
                }
                append(&log, &format!("[버전 확인 {}/3] 설치={}, 목표={} {}\n", attempt + 1, entry.after, entry.target, entry.detail))?;
                if target_reached(&entry.after, &entry.target) || restart_app || is_reboot(result.exit_code) {
                    break;
                }
                if attempt < 2 {
                    (hooks.delay)();
                }
            }
            let reached = target_reached(&entry.after, &entry.target);
            entry.outcome = if is_reboot(result.exit_code) { "reboot" } else if reached { "success" } else if restart_app { "app-restart" } else { "unverified" }.into();
            if let Some(program) = program_before.as_deref().filter(|_| matches!(entry.outcome.as_str(), "success" | "unverified"))
                && commands.installed_program(p).is_none()
            {
                append(&log, &format!("[실행 파일 확인] 설치 전에 있던 {program} 이(가) 없습니다.\n"))?;
                entry.outcome = "failed".into();
                entry.detail = format!("설치 프로그램은 성공을 알렸지만 앱 실행 파일({program})이 사라졌습니다. 앱이 제거된 상태일 수 있습니다. 앱이 실행 중이었거나 앱 자체 업데이트와 겹쳤을 수 있으니, 앱의 공식 설치본으로 다시 설치하세요.");
            }
            if entry.detail.is_empty() {
                entry.detail = match entry.outcome.as_str() {
                    "success" => "목표 버전 이상이 설치된 것을 확인했습니다.",
                    "app-restart" => "실행 중인 앱 때문에 업데이트 적용이 대기 중입니다. 해당 앱을 완전히 종료한 뒤 다시 열고 목록을 새로고침하세요. 이전 버전이 계속 표시되면 앱을 닫은 상태에서 다시 업데이트하세요.",
                    "reboot" => "Windows를 다시 시작한 뒤 설치된 버전을 확인하세요.",
                    _ => "업데이트 적용을 확인하지 못했습니다. 목표 버전과 일치하지 않아 완료로 집계하지 않습니다. 실행 로그를 확인하세요.",
                }
                .into();
            }
        } else {
            entry.outcome = "failed".into();
            entry.detail = format!("winget 종료 코드 {}. 원본 로그를 확인하세요.", hex(result.exit_code));
        }
        Ok(())
    };
    if let Err(e) = run() {
        entry.outcome = if e.is::<ElevationCancelled>() { "cancelled" } else if e.is::<ElevationInterrupted>() { "unverified" } else { "failed" }.into();
        entry.detail = e.to_string();
        if entry.detail == crate::process::TIMED_OUT {
            // An installer started with its own elevation isn't in winget's process tree, so it can outlive the timeout.
            entry.detail = "60분 안에 끝나지 않아 중단했습니다. 설치 프로그램이 아직 남아 있을 수 있습니다. 작업 표시줄에서 설치 창이나 권한 확인 창을 확인하고, 없으면 PC를 다시 시작한 뒤 다시 시도하세요.".into();
        }
    }
    entry.finished = Some(now());
    storage.save_entry(&entry)?;
    append(&entry.log_file, &format!("\n\n[{}] {}\n확인된 버전: {}\n", entry.outcome_text(), entry.detail, entry.after))?;
    Ok(entry)
}
