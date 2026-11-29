//! The non-UI checks from the C# self-test (`Program.cs`, `MetadataTests.cs`),
//! ported case by case with the same names so the two can be compared.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs;
use std::time::Duration;

use crate::engine::{self, Commands, Hooks};
use crate::model::{HiddenPackage, HistoryEntry, Package, Preferences};
use crate::progress::UpdateProgress;
use crate::sizes::{self, SizeState};
use crate::storage::{Storage, export_csv};
use crate::table;
use crate::version::target_reached;
use crate::winget::{self, CommandResult, UPDATE_NOT_APPLICABLE};

fn row(cells: &[&str]) -> String {
    let widths = [51, 40, 20, 20, 12];
    cells.iter().enumerate().map(|(i, c)| format!("{c}{}", " ".repeat(2.max(widths[i] as isize - table::display_width(c) as isize) as usize))).collect::<String>().trim_end().to_string()
}

fn korean_fixture() -> String {
    format!(
        "{}\n{}\n{}\n{}\n{}\n{}\n4 업그레이드를 사용할 수 있습니다.\n",
        row(&["이름", "장치 ID", "버전", "사용 가능", "원본"]),
        "-".repeat(143),
        row(&["Linux용 Windows 하위 시스템", "Microsoft.WSL", "2.7.13.0", "2.7.14", "winget"]),
        row(&["긴 이름 …", "Microsoft.DotNet.DesktopRuntime.10", "10.0.13", "10.0.14", "winget"]),
        row(&["잘린 ID", "Microsoft.VeryLong…", "1.0", "2.0", "winget"]),
        row(&["Store App", "9ABCDEF12345", "1.0", "2.0", "msstore"]),
    )
}

fn packages() -> Vec<Package> {
    table::upgrades(&format!("\u{1b}[32m{}\u{1b}[0m", korean_fixture())).packages
}

#[test]
fn korean_table_ansi_sequences_truncated_id_rejected() {
    let parsed = table::upgrades(&format!("\u{1b}[32m{}\u{1b}[0m", korean_fixture()));
    assert!(parsed.had_table && parsed.packages.len() == 3 && parsed.skipped == 1);
    // CJK display width aligns the version columns
    assert_eq!(parsed.packages[0].id, "Microsoft.WSL");
    assert_eq!(parsed.packages[0].installed, "2.7.13.0");
    // Long package IDs remain intact
    assert_eq!(parsed.packages[1].id, "Microsoft.DotNet.DesktopRuntime.10");
    // Source is preserved
    assert_eq!(parsed.packages[2].source, "msstore");
}

#[test]
fn english_table_headers() {
    let english = format!("{}\n{}\n{}", row(&["Name", "Id", "Version", "Available", "Source"]), "-".repeat(143), row(&["Git", "Git.Git", "2.0", "3.0", "winget"]));
    let p = table::upgrades(&english).packages;
    assert_eq!(p.len(), 1);
    assert_eq!(p[0].available, "3.0");
}

#[test]
fn compact_installed_version_tables() {
    let (rows, _) = table::parse("이름 장치 ID 버전     사용 가능\n-------------------------------\nGit  Git.Git 2.55.0.5 2.56.0.3\n", 3);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0][1], "Git.Git");
    assert_eq!(rows[0][2], "2.55.0.5");
    let (rows, _) = table::parse("Name Id      Version\n--------------------\nGit  Git.Git 2.55.0.5\n", 3);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0][2], "2.55.0.5");
}

#[test]
fn errors_are_not_an_empty_update_list() {
    assert!(!table::upgrades("Network error: 0x80072EE7").had_table);
    assert!(winget::interpret_scan(&CommandResult { exit_code: 0, output: "Network error: 0x80072EE7".into(), error: String::new() }).is_err());
    assert!(winget::interpret_scan(&CommandResult { exit_code: 0, output: "No available upgrade found.".into(), error: String::new() }).unwrap().packages.is_empty());
    assert!(winget::interpret_scan(&CommandResult { exit_code: UPDATE_NOT_APPLICABLE, output: String::new(), error: String::new() }).is_ok());
}

#[test]
fn malformed_identifiers_rejected() {
    assert!(!table::is_identifier("--all"));
    assert!(!table::is_identifier("Git.Git\n--all"));
}

#[test]
fn upgrade_arguments_exact_id_source_version_no_all_or_reboot() {
    let p = packages();
    let args = winget::upgrade_arguments(&p[0], true).unwrap();
    let at = |flag: &str| args[args.iter().position(|a| a == flag).unwrap() + 1].clone();
    assert!(args.contains(&"--exact".into()) && args.contains(&"--silent".into()));
    assert_eq!(at("--id"), "Microsoft.WSL");
    assert_eq!(at("--version"), "2.7.14");
    assert!(!args.contains(&"--all".into()) && !args.contains(&"--allow-reboot".into()));
    // Installer UI preference
    assert!(!winget::upgrade_arguments(&p[0], false).unwrap().contains(&"--silent".into()));
    // Store packages are not pinned to a version
    assert!(!winget::upgrade_arguments(&p[2], true).unwrap().contains(&"--version".into()));
}

fn store(dir: &tempfile::TempDir, name: &str) -> Storage {
    Storage::open(dir.path().join(name)).unwrap()
}

fn sample_preferences() -> Preferences {
    Preferences {
        silent_install: false,
        excluded_ids: vec!["winget/Git.Git".into()],
        hidden_packages: vec![HiddenPackage { name: "Git".into(), id: "Git.Git".into(), source: "winget".into() }],
        ..Default::default()
    }
}

#[test]
fn preferences_round_trip_and_recovery() {
    let dir = tempfile::tempdir().unwrap();
    let data = store(&dir, "data");
    let p = sample_preferences();
    data.save_preferences(&p).unwrap();
    let read = data.read_preferences().unwrap();
    assert!(!read.silent_install && read.excluded_ids.len() == 1, "Preferences and held packages round trip");
    data.save_preferences(&p).unwrap(); // The second save leaves preferences.json.bak.
    let path = data.root().join("preferences.json");
    fs::write(&path, "{ broken").unwrap();
    assert!(!data.read_preferences().unwrap().silent_install && data.root().join("preferences.json.corrupt").exists(), "Damaged preferences fall back to the backup and keep the damaged copy");
    let bak = data.root().join("preferences.json.bak");
    let good_backup = fs::read(&bak).unwrap();
    data.save_preferences(&data.read_preferences().unwrap()).unwrap();
    assert_eq!(fs::read(&bak).unwrap(), good_backup, "Saving recovered preferences retains a valid backup");
    fs::write(&path, "{ broken again").unwrap();
    let recovered = data.read_preferences().unwrap();
    assert!(!recovered.silent_install && recovered.excluded_ids == p.excluded_ids && recovered.hidden_packages == p.hidden_packages, "A second corruption still recovers held/hidden packages and settings");
    assert_eq!(fs::read_to_string(data.root().join("preferences.json.corrupt")).unwrap(), "{ broken");
    let copies: Vec<String> = fs::read_dir(data.root()).unwrap().filter_map(|e| e.ok()).filter(|e| e.file_name().to_string_lossy().starts_with("preferences.json.corrupt")).map(|e| fs::read_to_string(e.path()).unwrap()).collect();
    assert!(copies.iter().any(|c| c == "{ broken again"), "Repeated recovery preserves both damaged originals");

    let invalid = ["null", r#"{"HiddenPackages":null}"#, r#"{"ExcludedIds":null}"#, r#"{"ExcludedIds":[null]}"#,
        r#"{"HiddenPackages":[null]}"#, r#"{"HiddenPackages":[{"Name":"App","Source":"winget"}]}"#,
        r#"{"HiddenPackages":[{"Name":"App","Id":"Test.App","Source":null}]}"#,
        r#"{"HiddenPackages":[{"Name":null,"Id":"Test.App","Source":"winget"}]}"#,
        r#"{"HiddenPackages":[{"Name":"App","Id":"","Source":"winget"}]}"#, r#"{"LastScan":null}"#];
    for (i, text) in invalid.iter().enumerate() {
        let s = store(&dir, &format!("invalid-preferences-{i}"));
        let path = s.root().join("preferences.json");
        fs::write(&path, text).unwrap();
        fs::write(s.root().join("preferences.json.bak"), &good_backup).unwrap();
        let restored = s.read_preferences().unwrap();
        assert!(!restored.silent_install && restored.excluded_ids == p.excluded_ids && restored.hidden_packages == p.hidden_packages, "Invalid preference values recover from backup: {i}");
        assert_eq!(&fs::read_to_string(s.root().join("preferences.json.corrupt")).unwrap(), text, "and preserve the original: {i}");
    }

    let s = store(&dir, "no-preference-backup");
    let path = s.root().join("preferences.json");
    fs::write(&path, r#"{"HiddenPackages":null}"#).unwrap();
    let defaults = s.read_preferences().unwrap();
    assert!(defaults.hidden_packages.is_empty() && defaults.excluded_ids.is_empty() && s.root().join("preferences.json.corrupt").exists(), "Invalid preferences without a backup return safe defaults");
    fs::write(s.root().join("preferences.json.bak"), r#"{"ExcludedIds":null}"#).unwrap();
    let defaults = s.read_preferences().unwrap();
    assert!(defaults.hidden_packages.is_empty() && defaults.excluded_ids.is_empty(), "An invalid backup also falls back to safe defaults");
}

#[test]
fn legacy_settings_keep_original_bytes_as_backup() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir, "legacy-preferences");
    let path = s.root().join("preferences.json");
    let legacy = r#"{"SilentInstall":false,"ScanOnLaunch":false,"ReduceMotion":true,"ExcludedIds":["winget/Legacy.App"]}"#;
    fs::write(&path, legacy).unwrap();
    let mut old = s.read_preferences().unwrap();
    old.hidden_packages.push(HiddenPackage { name: "Legacy".into(), id: "Legacy.App".into(), source: "winget".into() });
    s.save_preferences(&old).unwrap();
    let rt = s.read_preferences().unwrap();
    assert!(!rt.silent_install && !rt.scan_on_launch && rt.reduce_motion && rt.excluded_ids == ["winget/Legacy.App"]);
    assert_eq!(fs::read_to_string(s.root().join("preferences.json.bak")).unwrap(), legacy);
}

#[test]
fn csharp_written_preferences_are_read() {
    // Bytes as System.Text.Json writes them in 1.x (non-ASCII escaped, indented).
    let written = "{\n  \"ReduceMotion\": false,\n  \"SilentInstall\": true,\n  \"ScanOnLaunch\": true,\n  \"LastScan\": \"\\uC624\\uB298 09:12\",\n  \"ExcludedIds\": [\n    \"winget/Git.Git\"\n  ],\n  \"HiddenPackages\": [\n    {\n      \"Name\": \"\\uCE74\\uCE74\\uC624\\uD1A1\",\n      \"Id\": \"Kakao.KakaoTalk\",\n      \"Source\": \"winget\"\n    }\n  ]\n}";
    let p = Preferences::parse(&format!("\u{FEFF}{written}").trim_start_matches('\u{FEFF}')).unwrap();
    assert_eq!(p.last_scan, "오늘 09:12");
    assert_eq!(p.hidden_packages[0].name, "카카오톡");
    assert_eq!(p.excluded_ids, ["winget/Git.Git"]);
}

#[test]
fn scan_logs_pruned_newest_kept() {
    let dir = tempfile::tempdir().unwrap();
    let data = store(&dir, "data");
    for i in 0..35 {
        fs::write(data.logs().join(format!("scan-20260101-0000{i:02}-x.log")), "").unwrap();
    }
    data.prune_scan_logs(30);
    let left = fs::read_dir(data.logs()).unwrap().count();
    assert_eq!(left, 30);
    assert!(data.logs().join("scan-20260101-000034-x.log").exists());
}

#[test]
fn unfinished_records_recover_as_interrupted_and_csv_is_guarded() {
    let dir = tempfile::tempdir().unwrap();
    let data = store(&dir, "data");
    let mut entry = HistoryEntry { name: "=test".into(), before: "1".into(), target: "2".into(), ..Default::default() };
    data.save_entry(&entry).unwrap();
    let h = data.read_history();
    assert_eq!(h.len(), 1);
    assert_eq!(h[0].outcome, "interrupted");
    entry.outcome = "success".into();
    entry.after = "2".into();
    data.save_entry(&entry).unwrap();
    let csv = dir.path().join("test.csv");
    export_csv(&csv, &data.read_history()).unwrap();
    assert!(fs::read_to_string(&csv).unwrap().contains("'=test"), "CSV formula injection protection");
}

#[test]
fn csharp_written_history_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let data = store(&dir, "data");
    let json = r#"{
  "RecordId": "0f8fad5bd9cb469fa165708167f2a1b7",
  "Started": "2026-11-10T21:04:11.5208531+09:00",
  "Finished": "2026-11-10T21:05:02.0012345+09:00",
  "Computer": "DESKTOP-1",
  "Name": "Git",
  "Id": "Git.Git",
  "Source": "winget",
  "Before": "2.55.0",
  "Target": "2.56.0",
  "After": "2.56.0",
  "Outcome": "success",
  "ExitCode": -1978335189,
  "LogFile": "C:\\Users\\a\\AppData\\Local\\Freshet\\logs\\0f8fad5bd9cb469fa165708167f2a1b7.log",
  "Detail": null,
  "When": "2026.11.10  21:04",
  "VersionChange": "2.55.0  \u2192  2.56.0",
  "OutcomeText": "\uC644\uB8CC \u00B7 \uBC84\uC804 \uD655\uC778"
}"#;
    fs::write(data.history_path("0f8fad5bd9cb469fa165708167f2a1b7"), json).unwrap();
    let h = data.read_history();
    assert_eq!(h.len(), 1);
    assert_eq!(h[0].exit_code, Some(UPDATE_NOT_APPLICABLE));
    assert_eq!(h[0].detail, "");
    assert_eq!(crate::model::dotnet_time::format(&h[0].started), "2026-11-10T21:04:11.5208531+09:00");
    // Round trip keeps the 1.x shape.
    let back: serde_json::Value = serde_json::from_str(&h[0].to_json()).unwrap();
    assert_eq!(back["Started"], "2026-11-10T21:04:11.5208531+09:00");
    assert_eq!(back["OutcomeText"], "완료 · 버전 확인");
}

#[derive(Default)]
struct TestCommands {
    exit: RefCell<i32>,
    after: RefCell<String>,
    fail: RefCell<bool>,
    output: RefCell<String>,
    versions: RefCell<VecDeque<String>>,
}

impl Commands for TestCommands {
    fn run(&self, _: &[String], progress: &mut dyn FnMut(&str), _: Duration) -> Result<CommandResult, Box<dyn std::error::Error + Send + Sync>> {
        if *self.fail.borrow() {
            return Err("simulated process launch error".into());
        }
        progress("simulated installer output\n");
        Ok(CommandResult { exit_code: *self.exit.borrow(), output: self.output.borrow().clone(), error: String::new() })
    }
    fn installed_version(&self, _: &Package) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
        Ok(self.versions.borrow_mut().pop_front().unwrap_or_else(|| self.after.borrow().clone()))
    }
}

fn run(storage: &Storage, fake: &TestCommands, p: &Package) -> HistoryEntry {
    engine::execute(storage, fake, p, true, Hooks { started: &mut |_| {}, progress: &mut |_| {}, verifying: &mut || {}, delay: &|| {} }).unwrap()
}

#[test]
fn simulated_installer_outcomes() {
    let dir = tempfile::tempdir().unwrap();
    let storage = store(&dir, "engine-data");
    let p = &packages()[0];
    let fake = TestCommands { output: RefCell::new("simulated installer output".into()), after: RefCell::new("2.7.14".into()), ..Default::default() };
    let done = run(&storage, &fake, p);
    assert!(done.outcome == "success" && done.before == "2.7.13.0" && done.after == "2.7.14" && done.finished.is_some(), "Simulated installer: changed version is recorded as success");
    assert!(fs::read_to_string(&done.log_file).unwrap().contains("simulated installer"), "Installer output persists in the per-update log");
    let case = |after: &str, output: &str| {
        *fake.after.borrow_mut() = after.into();
        *fake.output.borrow_mut() = output.into();
        run(&storage, &fake, p)
    };
    assert_eq!(case("2.7.13.0", "simulated installer output").outcome, "unverified", "Exit zero with unchanged version needs verification");
    assert_eq!(case("", "simulated installer output").outcome, "unverified", "Missing installed version is not counted as success");
    assert_eq!(case("2.7.13.1", "simulated installer output").outcome, "unverified", "Changed version below target is not success");
    let deferred = case("2.7.13.0", "설치되었습니다. 업그레이드를 완료하려면 애플리케이션을 다시 시작하세요.");
    assert!(deferred.outcome == "app-restart" && !deferred.outcome_text().contains("완료"), "Deferred MSIX activation is not reported as complete");
    assert_eq!(case("2.7.13.0", "Successfully installed. Restart the application to complete the upgrade.").outcome, "app-restart", "English deferred application restart signal");
    assert_eq!(case("2.7.14", "Successfully installed. Restart the application to complete the upgrade.").outcome, "success", "Actual target version confirmation takes precedence over restart advice");
    *fake.output.borrow_mut() = "simulated installer output".into();
    *fake.versions.borrow_mut() = VecDeque::from(["2.7.13.0".to_string(), "2.7.13.0".into(), "2.7.14".into()]);
    assert!(run(&storage, &fake, p).outcome == "success" && fake.versions.borrow().is_empty(), "Version registration delay is retried before result classification");
    *fake.exit.borrow_mut() = UPDATE_NOT_APPLICABLE;
    let failed = run(&storage, &fake, p);
    assert!(failed.outcome == "failed" && failed.exit_code == Some(UPDATE_NOT_APPLICABLE), "Installer failure preserves HRESULT");
    assert!(failed.detail.contains("0x8A15002B"));
    *fake.exit.borrow_mut() = 3010;
    assert_eq!(run(&storage, &fake, p).outcome, "reboot", "Reboot-needed result is recorded separately");
    *fake.fail.borrow_mut() = true;
    assert_eq!(run(&storage, &fake, p).outcome, "failed", "Process launch errors produce a finished failure record");
}

#[test]
fn conservative_target_comparison() {
    assert!(target_reached("v2.7.14.0", "2.7.14"));
    assert!(target_reached("2.7.15", "2.7.14"));
    assert!(!target_reached("unknown", "2.7.14"));
    assert!(!target_reached("2.7.14-beta", "2.7.14"));
    assert!(target_reached("10.0.100000000000000000001", "10.0.9"), "arbitrarily long numeric parts");
    assert!(!HistoryEntry { outcome: "unverified".into(), ..Default::default() }.outcome_text().contains("완료"), "Legacy unverified history no longer claims completion");
}

#[test]
fn legacy_deferred_history_reinterpreted_without_rewriting() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir, "legacy-history");
    let legacy = HistoryEntry { outcome: "unverified".into(), exit_code: Some(0), ..Default::default() };
    s.save_entry(&legacy).unwrap();
    let path = s.history_path(&legacy.record_id);
    let original = fs::read(&path).unwrap();
    fs::write(s.log_path(&legacy.record_id), "설치되었습니다. 업그레이드를 완료하려면 애플리케이션을 다시 시작하세요.").unwrap();
    assert_eq!(s.read_history()[0].outcome, "app-restart");
    assert_eq!(fs::read(&path).unwrap(), original);
}

#[test]
fn progress_stages() {
    let mut progress = UpdateProgress::default();
    progress.feed("Downloading\r 5.0 Mi");
    progress.feed("B / 10.0 MiB");
    let (phase, detail) = progress.snapshot();
    assert!(phase == "다운로드 중" && detail.contains("5.2 MB / 10.5 MB"), "Split carriage-return download output converts binary units to decimal MB: {detail}");
    progress.feed("\nStarting package install...");
    progress.feed("\r10 MB / 10 MB");
    assert_eq!(progress.snapshot().0, "설치 중", "Late transfer output cannot regress the installation stage");
    progress.verify();
    assert_eq!(progress.snapshot().0, "설치 버전 확인", "Verification is a distinct progress stage");
    let mut p = UpdateProgress::default();
    p.feed("1,5 MB / 3,0 MB");
    assert!(p.snapshot().1.contains("전송량 확인 중"), "Locale separators are not guessed");
}

#[test]
fn sizes_and_summary() {
    assert!(sizes::format_bytes(1_000) == "1 KB" && sizes::format_bytes(1_000_000) == "1 MB" && sizes::format_bytes(1_000_000_000) == "1 GB", "Decimal KB/MB/GB unit boundaries");
    assert_eq!(sizes::format_bytes(66_837_216), "66.8 MB", "File size uses familiar decimal units");
    assert_eq!(sizes::format_bytes(0), "0 KB");
    assert_eq!(sizes::format_bytes(999), "999 B");
    assert_eq!(sizes::format_bytes(1_250_000), "1.3 MB", "half rounds away from zero");
    use SizeState::*;
    assert_eq!(sizes::summary([Known(66_837_216), Known(16_800_000)]), "예상 다운로드 약 83.6 MB", "Selected package sizes are summed");
    assert!(sizes::summary([Known(66_837_216), Unavailable]).contains("66.8 MB · 용량 미확인 1개"), "Unknown packages remain visible beside the known total");
    assert_eq!(sizes::summary([Unavailable]), "예상 다운로드 · 용량 미확인 1개", "All unknown sizes never appear as zero download");
    assert!(sizes::summary([Pending]).contains("조회 중 1개"));
    assert_eq!(sizes::summary([]), "예상 다운로드 —");
}

#[test]
fn hidden_matching_is_case_insensitive_per_source() {
    let h = HiddenPackage { name: "A".into(), id: "Visible.A".into(), source: "winget".into() };
    let same = Package { id: "visible.a".into(), source: "WINGET".into(), ..Default::default() };
    let other = Package { id: "Visible.A".into(), source: "msstore".into(), ..Default::default() };
    assert!(h.matches(&same) && !h.matches(&other));
}

#[test]
fn installed_version_from_list_output() {
    let p = Package { id: "Git.Git".into(), source: "winget".into(), ..Default::default() };
    let r = CommandResult { exit_code: 0, output: "Name Id      Version\n--------------------\nGit  git.git 2.55.0.5\n".into(), error: String::new() };
    assert_eq!(winget::installed_version(&p, &r), "2.55.0.5");
}
