//! Runs one package update and classifies the result. Port of `UpdateEngine`.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use crate::model::{HistoryEntry, InstallUi, Package, now};
use crate::storage::Storage;
use crate::version::target_reached;
use crate::winget::{CommandResult, hex, upgrade_arguments};

/// The process boundary, faked in tests so no real installer ever runs.
pub trait Commands {
    fn run(&self, args: &[String], progress: &mut dyn FnMut(&str), timeout: Duration, cancel: &AtomicBool) -> Result<CommandResult, Box<dyn std::error::Error + Send + Sync>>;
    fn installed_version(&self, p: &Package) -> Result<String, Box<dyn std::error::Error + Send + Sync>>;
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
pub fn execute(storage: &Storage, commands: &dyn Commands, p: &Package, ui: InstallUi, hooks: Hooks) -> io::Result<HistoryEntry> {
    let mut entry = HistoryEntry::for_package(p);
    entry.log_file = storage.log_path(&entry.record_id).to_string_lossy().into_owned();
    // If durable history cannot be written, never start an installer.
    storage.save_entry(&entry)?;
    fs::write(&entry.log_file, format!("Freshet · {}\n{} [{}] {} -> {}\n\n", crate::model::dotnet_time::format(&entry.started), p.id, p.source, p.installed, p.available))?;
    (hooks.started)(&entry);

    let log = entry.log_file.clone();
    let mut run = || -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let args = upgrade_arguments(p, ui)?;
        // Fixed 60-minute ceiling, as in 1.x.
        let result = commands.run(&args, &mut |text| {
            let _ = append(&log, text);
            (hooks.progress)(text);
        }, Duration::from_secs(60 * 60), &AtomicBool::new(false))?;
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
        entry.outcome = "failed".into();
        entry.detail = e.to_string();
    }
    entry.finished = Some(now());
    storage.save_entry(&entry)?;
    append(&entry.log_file, &format!("\n\n[{}] {}\n확인된 버전: {}\n", entry.outcome_text(), entry.detail, entry.after))?;
    Ok(entry)
}
