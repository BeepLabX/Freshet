//! `--preview`: the real window over sample data. Nothing is installed, no
//! winget command runs, and settings live in a throwaway folder.

use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use freshet_core::engine::Commands;
use freshet_core::metadata::{Cancelled, SizeEstimate};
use freshet_core::model::{HiddenPackage, HistoryEntry, InstallChoice, InstallUi, Package, Preferences, SkippedVersion, now};
use freshet_core::storage::Storage;
use freshet_core::winget::{CommandResult, Scan};

use crate::backend::{Backend, BoxError, ELEVATION_INSTALL_REQUIRED};
use crate::icons::Icon;

const NAMES: &[(&str, &str, &str)] = &[
    ("Google Chrome", "Google.Chrome", "winget"),
    ("Visual Studio Code", "Microsoft.VisualStudioCode", "winget"),
    ("카카오톡", "Kakao.KakaoTalk", "winget"),
    ("7-Zip", "7zip.7zip", "winget"),
    ("Notepad++", "Notepad++.Notepad++", "winget"),
    ("PowerToys", "Microsoft.PowerToys", "winget"),
    ("반디집", "Bandisoft.Bandizip", "winget"),
    ("Windows Terminal", "9N0DX20HK701", "msstore"),
    ("OBS Studio", "OBSProject.OBSStudio", "winget"),
    ("네이버 웨일", "Naver.Whale", "winget"),
    ("Orca", "StablyAI.Orca", "winget"),
];

pub struct Preview {
    packages: Vec<Package>,
    installed: Mutex<HashSet<String>>,
    protected_install: bool,
}

impl Preview {
    pub fn new(rows: usize, protected_install: bool) -> Self {
        let packages = (0..rows)
            .map(|i| {
                let (name, id, source) = NAMES[i % NAMES.len()];
                let round = i / NAMES.len();
                Package {
                    name: if round == 0 { name.into() } else { format!("{name} {}", round + 1) },
                    id: if round == 0 { id.into() } else { format!("{id}.{}", round + 1) },
                    source: source.into(),
                    installed: format!("{}.{}.{}", 1 + i % 4, i % 10, 100 + i),
                    available: format!("{}.{}.{}", 2 + i % 4, i % 10, 200 + i),
                }
            })
            .collect();
        Self { packages, installed: Mutex::new(HashSet::new()), protected_install }
    }

    /// Sample settings and history in the throwaway folder: one held app, one
    /// hidden app and a few past results, so every screen has something to show.
    pub fn seed(&self, storage: &Storage, prefs: &mut Preferences) {
        if let Some(p) = self.packages.get(5) {
            prefs.excluded_ids.push(p.hold_key());
        }
        if let Some(p) = self.packages.get(9) {
            prefs.hidden_packages.push(HiddenPackage { name: p.name.clone(), id: p.id.clone(), source: p.source.clone() });
        }
        if let Some(p) = self.packages.get(11) {
            prefs.skipped_versions.push(SkippedVersion { key: p.hold_key(), version: p.available.clone() });
        }
        if let Some(p) = self.packages.get(2) {
            prefs.install_modes.push(InstallChoice { key: p.hold_key(), mode: "interactive".into() });
        }
        // The sample failure below needed administrator rights.
        if let Some(p) = self.packages.get(7) {
            prefs.admin_packages.push(p.hold_key());
        }
        let _ = storage.save_preferences(prefs);
        for (i, outcome) in [(0, "success"), (3, "app-restart"), (7, "failed"), (1, "success")] {
            let Some(p) = self.packages.get(i) else {
                continue;
            };
            let mut h = HistoryEntry::for_package(p);
            h.started = now() - chrono::Duration::hours(30 - i as i64);
            h.finished = Some(h.started + chrono::Duration::minutes(2));
            h.outcome = outcome.into();
            h.after = if outcome == "success" { p.available.clone() } else { p.installed.clone() };
            // 0x80073D28: the package installs only with administrator rights.
            h.exit_code = Some(if outcome == "failed" { 0x80073D28u32 as i32 } else { 0 });
            h.detail = "미리보기 데이터입니다.".into();
            let _ = storage.save_entry(&h);
        }
    }

    fn wait(cancel: &AtomicBool, total: Duration) -> bool {
        let steps = (total.as_millis() / 50).max(1);
        for _ in 0..steps {
            if cancel.load(Ordering::Relaxed) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        true
    }
}

impl Backend for Preview {
    fn scan(&self, _: bool, progress: &mut dyn FnMut(&str), cancel: &AtomicBool) -> Result<(Scan, CommandResult), BoxError> {
        progress("미리보기: winget을 실행하지 않습니다.\n");
        if !Self::wait(cancel, Duration::from_millis(300)) {
            return Err(freshet_core::process::CANCELLED.into());
        }
        let done = self.installed.lock().unwrap();
        let packages = self.packages.iter().filter(|p| !done.contains(&p.id)).cloned().collect();
        // Sample apps installed for all users, so the review shows the administrator note.
        let machine_wide = Some(self.packages.iter().filter(|p| matches!(p.id.as_str(), "Google.Chrome" | "7zip.7zip")).map(Package::hold_key).collect());
        Ok((Scan { packages, skipped: 0, had_table: true, machine_wide }, CommandResult { exit_code: 0, output: String::new(), error: String::new() }))
    }

    fn commands(&self) -> &dyn Commands {
        self
    }

    fn elevation_allowed(&self) -> Result<(), BoxError> {
        if !self.protected_install {
            return Err(ELEVATION_INSTALL_REQUIRED.into());
        }
        Ok(())
    }

    fn check_elevation(&self, target: &freshet_core::elevation::Target) -> Result<(), BoxError> {
        self.elevation_allowed()?;
        target.validate()
    }

    fn estimate(&self, p: &Package, cancel: &AtomicBool) -> Result<SizeEstimate, Cancelled> {
        if !Self::wait(cancel, Duration::from_millis(40)) {
            return Err(Cancelled);
        }
        let n = p.id.bytes().map(u64::from).sum::<u64>();
        Ok(if n % 7 == 3 {
            SizeEstimate { bytes: None, note: "미리보기 데이터: 서버가 크기를 알려 주지 않은 경우입니다.".into() }
        } else {
            SizeEstimate { bytes: Some((n % 240 + 2) * 1_000_000), note: "미리보기 데이터입니다.".into() }
        })
    }

    fn icons(&self, packages: &[Package], _: &dyn Fn() -> bool) -> Vec<Option<Icon>> {
        packages.iter().map(|_| None).collect()
    }

    fn running(&self, packages: &[Package]) -> Vec<bool> {
        std::thread::sleep(Duration::from_millis(150));
        packages.iter().map(|p| p.id.len() % 4 == 1).collect()
    }

    /// Visual Studio Code stands in for an app that updates itself.
    fn self_updating(&self, packages: &[Package]) -> Vec<bool> {
        packages.iter().map(|p| p.id.starts_with("Microsoft.VisualStudioCode")).collect()
    }

    fn delay(&self) {}
}

impl Commands for Preview {
    fn run(&self, args: &[String], progress: &mut dyn FnMut(&str), _: Duration, _: &AtomicBool) -> Result<CommandResult, BoxError> {
        let id = args.iter().position(|a| a == "--id").and_then(|i| args.get(i + 1)).cloned().unwrap_or_default();
        if args.first().is_some_and(|a| a == "show") {
            std::thread::sleep(Duration::from_millis(200));
            let name = self.packages.iter().find(|p| p.id == id).map_or(id.as_str(), |p| p.name.as_str());
            let output = format!(
                "Found {name} [{id}]\nVersion: 2.0\nRelease Notes:\n  미리보기 데이터입니다.\n  - 시작 속도를 개선했습니다.\n  - 일부 화면에서 글자가 잘리던 문제를 고쳤습니다.\nRelease Notes Url: https://example.com/{id}/releases\n"
            );
            return Ok(CommandResult { exit_code: 0, output, error: String::new() });
        }
        for step in ["Downloading  4 MB / 24 MB\r", "Downloading 16 MB / 24 MB\r", "Successfully verified installer hash\n", "Starting package install...\n"] {
            progress(step);
            std::thread::sleep(Duration::from_millis(500));
        }
        progress("Successfully installed\n");
        self.installed.lock().unwrap().insert(id);
        Ok(CommandResult { exit_code: 0, output: "Successfully installed".into(), error: String::new() })
    }

    /// No prompt and nothing elevated: the same simulated install, written to the log as the helper would.
    fn run_elevated(&self, p: &Package, ui: InstallUi, all_users: bool, log: &std::path::Path, progress: &mut dyn FnMut(&str), timeout: Duration) -> Result<CommandResult, BoxError> {
        self.elevation_allowed()?;
        let args = freshet_core::winget::upgrade_arguments_for(p, ui, all_users)?;
        let mut file = std::fs::OpenOptions::new().append(true).open(log)?;
        let mut both = |t: &str| {
            use std::io::Write;
            let _ = file.write_all(t.as_bytes());
            progress(t);
        };
        both("미리보기: 관리자 권한 확인 창을 띄우지 않습니다.\n");
        self.run(&args, &mut both, timeout, &AtomicBool::new(false))
    }

    fn installed_version(&self, p: &Package) -> Result<String, BoxError> {
        Ok(if self.installed.lock().unwrap().contains(&p.id) { p.available.clone() } else { p.installed.clone() })
    }
}
