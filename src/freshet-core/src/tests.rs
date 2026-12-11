//! The non-UI checks from the C# self-test (`Program.cs`, `MetadataTests.cs`),
//! ported case by case with the same names so the two can be compared.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs;
use std::io::Write;
use std::time::Duration;

use crate::engine::{self, Attempt, Commands, ElevationCancelled, Hooks};
use crate::model::{HiddenPackage, HistoryEntry, InstallUi, Package, Preferences};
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
    let args = winget::upgrade_arguments(&p[0], InstallUi::Silent).unwrap();
    let at = |flag: &str| args[args.iter().position(|a| a == flag).unwrap() + 1].clone();
    assert!(args.contains(&"--exact".into()) && args.contains(&"--silent".into()));
    assert_eq!(at("--id"), "Microsoft.WSL");
    assert_eq!(at("--version"), "2.7.14");
    assert!(!args.contains(&"--all".into()) && !args.contains(&"--allow-reboot".into()));
    // Installer UI preference
    assert!(!winget::upgrade_arguments(&p[0], InstallUi::Default).unwrap().contains(&"--silent".into()));
    // Store packages are not pinned to a version
    assert!(!winget::upgrade_arguments(&p[2], InstallUi::Silent).unwrap().contains(&"--version".into()));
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
    let p = Preferences::parse(format!("\u{FEFF}{written}").trim_start_matches('\u{FEFF}')).unwrap();
    assert_eq!(p.last_scan, "오늘 09:12");
    assert_eq!(p.hidden_packages[0].name, "카카오톡");
    assert_eq!(p.excluded_ids, ["winget/Git.Git"]);
}

#[test]
fn new_preference_fields_are_lenient_and_compatible() {
    // A 2.0 file with one bad entry in each new list keeps everything else.
    let text = r#"{"SilentInstall":true,"ExcludedIds":["winget/Git.Git"],
        "SkippedVersions":[{"Key":"winget/A","Version":"2"},{"Key":"winget/B"},null,7],
        "InstallModes":[{"Key":"winget/A","Mode":"interactive"},{"Key":"winget/B","Mode":"loud"},{"Key":"","Mode":"silent"}]}"#;
    let p = Preferences::parse(text).unwrap();
    assert!(p.silent_install && p.excluded_ids == ["winget/Git.Git"], "Bad new entries never cost holds or settings");
    assert_eq!(p.skipped_versions.len(), 1);
    assert_eq!(p.install_modes.len(), 1);
    // A 1.x file has neither list.
    let old = Preferences::parse(r#"{"SilentInstall":false}"#).unwrap();
    assert!(old.skipped_versions.is_empty() && old.install_modes.is_empty());
    // What 2.0 writes still has every field 1.x reads, under the same names.
    let written = serde_json::to_value(&p).unwrap();
    for key in ["ReduceMotion", "SilentInstall", "ScanOnLaunch", "LastScan", "ExcludedIds", "HiddenPackages"] {
        assert!(written.get(key).is_some(), "{key} is still written");
    }
}

#[test]
fn install_mode_per_app_over_the_global_setting() {
    let a = Package { name: "A".into(), id: "A".into(), source: "winget".into(), installed: "1".into(), available: "2".into() };
    let b = Package { id: "B".into(), ..a.clone() };
    let mut p = Preferences { silent_install: true, ..Default::default() };
    assert_eq!(p.install_ui(&a), InstallUi::Silent);
    p.silent_install = false;
    assert_eq!(p.install_ui(&a), InstallUi::Default);
    p.install_modes.push(crate::model::InstallChoice { key: "WINGET/a".into(), mode: "interactive".into() });
    assert_eq!(p.install_ui(&a), InstallUi::Interactive, "A remembered choice matches the hold key case-insensitively");
    assert_eq!(p.install_ui(&b), InstallUi::Default);
    let args = winget::upgrade_arguments(&a, InstallUi::Interactive).unwrap();
    assert!(args.contains(&"--interactive".into()) && !args.contains(&"--silent".into()) && args.contains(&"--disable-interactivity".into()));
    assert!(!winget::upgrade_arguments(&a, InstallUi::Default).unwrap().iter().any(|x| x == "--interactive" || x == "--silent"));
}

#[test]
fn change_notes_from_show_output() {
    let en = "Found Git [Git.Git]\r\nVersion: 2.47.1\r\nPublisher: The Git Development Community\r\nRelease Notes:\r\n  Fixes:\r\n    - a crash\r\n\r\n  - faster\r\nRelease Notes Url: https://github.com/git-for-windows/git/releases/tag/v2.47.1\r\nInstaller:\r\n  Installer Type: inno\r\n";
    let n = crate::notes::parse(en);
    assert_eq!(n.text, "Fixes:\n  - a crash\n\n- faster");
    assert_eq!(n.url.unwrap().as_str(), "https://github.com/git-for-windows/git/releases/tag/v2.47.1");
    assert!(!n.raw);
    let ko = "찾음 Git [Git.Git]\n버전: 2.47.1\n릴리스 정보: 한 줄 메모\n릴리스 정보 URL: javascript:alert(1)\n";
    let n = crate::notes::parse(ko);
    assert!(n.text == "한 줄 메모" && n.url.is_none(), "A Korean label is read and a non-web link is dropped");
    let none = "Found App [Some.App]\nVersion: 3\n";
    let n = crate::notes::parse(none);
    assert!(n.raw && n.text.starts_with("Found App"), "Without a notes section the whole answer shows");
    let only_link = "Release Notes Url: https://example.com/notes\n";
    let n = crate::notes::parse(only_link);
    assert!(!n.raw && n.text.is_empty() && n.url.is_some());
}

#[test]
fn running_apps_by_install_folder() {
    use crate::icons::InstalledIcon;
    use crate::running::{app_folder, running};
    let env = |name: &str| -> Option<String> {
        Some(match name {
            "SystemRoot" => r"C:\Windows",
            "ProgramFiles" | "ProgramW6432" => r"C:\Program Files",
            "ProgramFiles(x86)" => r"C:\Program Files (x86)",
            "ProgramData" => r"C:\ProgramData",
            "USERPROFILE" => r"C:\Users\me",
            "LOCALAPPDATA" => r"C:\Users\me\AppData\Local",
            "APPDATA" => r"C:\Users\me\AppData\Roaming",
            _ => return None,
        }.to_string())
    };
    assert_eq!(app_folder(r"C:\Program Files\Git\", "", &env).as_deref(), Some(r"c:\program files\git\"));
    assert_eq!(app_folder("", r#""%LOCALAPPDATA%\Programs\Notion\Notion.exe",0"#, &env).as_deref(), Some(r"c:\users\me\appdata\local\programs\notion\"));
    for broad in [r"C:\Program Files", r"C:\Users\me\AppData\Local\Programs", r"C:\Windows\System32\x", r"C:\Tools", r"\\server\share\app"] {
        assert_eq!(app_folder(broad, "", &env), None, "{broad} is too broad or not local");
    }
    assert_eq!(app_folder("", r"C:\Windows\System32\shell32.dll,3", &env), None);

    let pkg = |name: &str, id: &str| Package { name: name.into(), id: id.into(), source: "winget".into(), installed: "1".into(), available: "2".into() };
    let apps = [InstalledIcon::new("Git", "Git.Git", r"c:\program files\git\"), InstalledIcon::new("Notion", "Notion.Notion", r"c:\users\me\appdata\local\programs\notion\")];
    let processes = [r"C:\Program Files\Git\usr\bin\bash.exe".to_string(), r"C:\Program Files\Gitter\gitter.exe".to_string()];
    assert_eq!(running(&[pkg("Git", "Git.Git"), pkg("Notion", "Notion.Notion"), pkg("Other", "X.Y")], &apps, &processes), [true, false, false], "A process under the folder counts; a sibling folder with a longer name does not");
}

#[cfg(feature = "net")]
#[test]
fn update_feed_signature() {
    use crate::feed::{FeedError, to_hex, verify};
    use ring::signature::{Ed25519KeyPair, KeyPair};
    let pair = Ed25519KeyPair::from_seed_unchecked(&[7u8; 32]).unwrap();
    let public = to_hex(pair.public_key().as_ref());
    let feed = br#"{"Assets":[{"PackageId":"BeepLabX.Freshet","Version":"2.0.1","Type":"Full","FileName":"BeepLabX.Freshet-2.0.1-full.nupkg","SHA256":"ab"}]}"#;
    let sig = to_hex(pair.sign(feed).as_ref());
    assert_eq!(verify(feed, &sig, Some(&public)), Ok(()));
    assert_eq!(verify(feed, &format!("{sig}\n"), Some(&public)), Ok(()), "A trailing newline in the .sig file is fine");
    let mut tampered = feed.to_vec();
    tampered[60] ^= 1;
    assert_eq!(verify(&tampered, &sig, Some(&public)), Err(FeedError::BadSignature), "A changed feed is refused");
    let other = Ed25519KeyPair::from_seed_unchecked(&[8u8; 32]).unwrap();
    assert_eq!(verify(feed, &to_hex(other.sign(feed).as_ref()), Some(&public)), Err(FeedError::BadSignature), "Another key's signature is refused");
    assert_eq!(verify(feed, "zz", Some(&public)), Err(FeedError::Malformed));
    assert_eq!(verify(feed, "", Some(&public)), Err(FeedError::Malformed), "A missing signature is refused");
    assert_eq!(verify(feed, &sig, None), Err(FeedError::NoKey), "A build without a key never trusts a feed");
    assert_eq!(verify(feed, &sig, Some("1234")), Err(FeedError::NoKey));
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
    elevated_calls: RefCell<usize>,
    decline: RefCell<bool>,
    /// What `installed_program` returns, call by call; `None` once empty.
    programs: RefCell<VecDeque<Option<String>>>,
    all_users: RefCell<bool>,
    show: RefCell<String>,
    calls: RefCell<Vec<Vec<String>>>,
}

impl Commands for TestCommands {
    fn run(&self, args: &[String], progress: &mut dyn FnMut(&str), _: Duration, _: &std::sync::atomic::AtomicBool) -> Result<CommandResult, Box<dyn std::error::Error + Send + Sync>> {
        if *self.fail.borrow() {
            return Err("simulated process launch error".into());
        }
        self.calls.borrow_mut().push(args.to_vec());
        if args.first().is_some_and(|a| a == "show") {
            return Ok(CommandResult { exit_code: 0, output: self.show.borrow().clone(), error: String::new() });
        }
        progress("simulated installer output\n");
        Ok(CommandResult { exit_code: *self.exit.borrow(), output: self.output.borrow().clone(), error: String::new() })
    }
    fn installed_version(&self, _: &Package) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
        Ok(self.versions.borrow_mut().pop_front().unwrap_or_else(|| self.after.borrow().clone()))
    }
    fn installed_program(&self, _: &Package) -> Option<String> {
        self.programs.borrow_mut().pop_front().flatten()
    }
    fn run_elevated(
        &self,
        _: &Package,
        _: InstallUi,
        all_users: bool,
        log: &std::path::Path,
        progress: &mut dyn FnMut(&str),
        _: Duration,
    ) -> Result<CommandResult, Box<dyn std::error::Error + Send + Sync>> {
        if *self.decline.borrow() {
            return Err(Box::new(ElevationCancelled));
        }
        *self.elevated_calls.borrow_mut() += 1;
        *self.all_users.borrow_mut() = all_users;
        // The helper appends to the log itself.
        fs::OpenOptions::new().append(true).open(log)?.write_all(b"elevated installer output\n")?;
        progress("elevated installer output\n");
        Ok(CommandResult { exit_code: *self.exit.borrow(), output: self.output.borrow().clone(), error: String::new() })
    }
}

fn run(storage: &Storage, fake: &TestCommands, p: &Package) -> HistoryEntry {
    engine::execute(storage, fake, p, &Attempt::plain(InstallUi::Silent), Hooks { started: &mut |_| {}, progress: &mut |_| {}, verifying: &mut || {}, delay: &|| {} }).unwrap()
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
fn installer_that_removes_the_app_is_not_success() {
    let dir = tempfile::tempdir().unwrap();
    let storage = store(&dir, "removed-app");
    let p = &packages()[0];
    let exe = r"C:\Users\u\AppData\Local\Programs\app\App.exe".to_string();
    let fake = TestCommands { after: RefCell::new("2.7.14".into()), ..Default::default() };
    *fake.programs.borrow_mut() = VecDeque::from([Some(exe.clone()), None]);
    let gone = run(&storage, &fake, p);
    assert!(gone.outcome == "failed" && gone.exit_code == Some(0) && gone.detail.contains(&exe), "Uninstall entry at the target but program file gone: {gone:?}");
    assert!(fs::read_to_string(&gone.log_file).unwrap().contains("[실행 파일 확인]"));
    *fake.programs.borrow_mut() = VecDeque::from([Some(exe.clone()), Some(exe.replace("app", "app-2"))]);
    assert_eq!(run(&storage, &fake, p).outcome, "success", "A program that moved is still there");
    *fake.programs.borrow_mut() = VecDeque::from([None, None]);
    assert_eq!(run(&storage, &fake, p).outcome, "success", "No program known before the update: nothing to compare");
}

#[test]
fn known_issue_apps_are_hidden_once() {
    use crate::known_issues::KnownIssues;
    let known = KnownIssues::bundled();
    let none = |_: &Package| false;
    let orca = Package { name: "Orca".into(), id: "StablyAI.Orca".into(), source: "winget".into(), installed: "1.4.281".into(), available: "1.4.282".into() };
    let other = packages()[0].clone();
    let mut prefs = Preferences::default();
    let done = prefs.auto_hide(&[other.clone(), orca.clone()], &known, &none);
    assert!(done.changed && done.known == vec!["Orca".to_string()], "First sight of a known-issue app hides it");
    assert!(prefs.hidden_packages.len() == 1 && prefs.hidden_packages[0].matches(&orca));
    assert!(!prefs.auto_hide(&[orca.clone()], &known, &none).changed, "Already handled");
    prefs.hidden_packages.clear();
    assert!(!prefs.auto_hide(&[orca.clone()], &known, &none).changed && prefs.hidden_packages.is_empty(), "An app the user unhid stays visible");
    let back = Preferences::parse(&serde_json::to_string(&prefs).unwrap()).unwrap();
    assert_eq!(back.known_issues_hidden, vec!["winget/StablyAI.Orca".to_string()], "The once-only mark survives a save");
    assert!(known.find("stablyai.orca", "WINGET").is_some() && known.for_package(&other).is_none());
    assert!(known.find("discord.discord", "winget").is_some(), "Discord's updater breaks after a winget upgrade");
}

#[test]
fn known_issues_list_parses_leniently() {
    use crate::known_issues::KnownIssues;
    let bundled = KnownIssues::bundled();
    assert!(bundled.updated.len() == 10 && !bundled.issues.is_empty(), "The built-in list is valid");
    let text = r#"{"format":1,"updated":"2099-01-01","issues":[{"id":"A.B","note":"broken"},{"id":"","note":"x"},{"note":"no id"},7],"self_updating":["winget/C.D","bad"],"not_self_updating":["winget/E.F"]}"#;
    let list = KnownIssues::parse(text).unwrap();
    assert_eq!(list.issues.len(), 1, "Bad entries are dropped, not the file");
    assert_eq!(list.issues[0].source, "winget", "Source defaults to winget");
    assert_eq!(list.self_updating, vec!["winget/C.D".to_string()]);
    assert!(KnownIssues::parse(r#"{"format":2,"issues":[]}"#).is_none(), "A newer format is not misread");
    assert!(KnownIssues::parse("not json").is_none());
    assert!(KnownIssues::parse(&format!("{{\"format\":1,\"x\":\"{}\"}}", "a".repeat(300 * 1024))).is_none(), "Oversized files are refused");
    assert_eq!(KnownIssues::starting(Some(text)).updated, "2099-01-01", "A newer cache wins");
    assert_eq!(KnownIssues::starting(Some(r#"{"format":1,"updated":"2000-01-01","issues":[]}"#)), bundled, "An older cache loses to the built-in list");
    assert_eq!(KnownIssues::starting(Some("garbage")), bundled);
    let c = Package { name: "C".into(), id: "C.D".into(), source: "winget".into(), ..Default::default() };
    let e = Package { name: "E".into(), id: "E.F".into(), source: "winget".into(), ..Default::default() };
    assert!(list.self_updating(&c, false) && !list.self_updating(&e, true), "The list corrects the detection both ways");
}

#[test]
fn self_updating_apps_follow_the_setting() {
    use crate::known_issues::KnownIssues;
    let known = KnownIssues::default();
    let slack = Package { name: "Slack".into(), id: "SlackTechnologies.Slack".into(), source: "winget".into(), ..Default::default() };
    let other = packages()[0].clone();
    let detect = |p: &Package| p.id == slack.id;
    let mut prefs = Preferences::default();
    assert_eq!(prefs.self_updating_apps, "hide", "Hiding is the default");
    let done = prefs.auto_hide(&[other.clone(), slack.clone()], &known, &detect);
    assert_eq!(done.self_updating, vec!["Slack".to_string()]);
    assert!(prefs.hidden_as_self_updating(&prefs.hidden_packages[0]));
    prefs.hidden_packages.clear();
    assert!(!prefs.auto_hide(&[slack.clone()], &known, &detect).changed, "An app the user unhid stays visible");

    let mut prefs = Preferences::default();
    prefs.hidden_packages.push(crate::model::HiddenPackage { name: "Slack".into(), id: slack.id.clone(), source: "winget".into() });
    assert!(!prefs.auto_hide(&[slack.clone()], &known, &detect).changed && prefs.self_updating_hidden.is_empty(), "An app the user hid is not taken over");

    let mut prefs = Preferences::default();
    prefs.auto_hide(&[slack.clone()], &known, &detect);
    assert!(prefs.set_self_updating_apps("keep") && prefs.hidden_packages.is_empty() && prefs.self_updating_hidden.is_empty(), "Keep brings back what Freshet hid");
    assert!(!prefs.auto_hide(&[slack.clone()], &known, &detect).changed, "Keep hides nothing");
    let back = Preferences::parse(&prefs.to_json()).unwrap();
    assert_eq!(back.self_updating_apps, "keep", "The choice survives a save");
    assert!(prefs.set_self_updating_apps("hide") && prefs.auto_hide(&[slack.clone()], &known, &detect).changed, "Hide applies at the next scan");
    assert!(!prefs.set_self_updating_apps("bogus"));
    assert_eq!(Preferences::parse(r#"{"SelfUpdatingApps":"weird"}"#).unwrap().self_updating_apps, "hide");
}

#[test]
fn installed_program_from_display_icon() {
    use crate::icons::{InstalledIcon, installed_program};
    let p = &packages()[0];
    let entries = [InstalledIcon::new(p.name.clone(), p.id.clone(), r"%LOCALAPPDATA%\Programs\app\App.exe,0")];
    let env = |k: &str| (k == "LOCALAPPDATA").then(|| r"C:\Users\u\AppData\Local".to_string());
    let path = r"C:\Users\u\AppData\Local\Programs\app\App.exe";
    assert_eq!(installed_program(p, &entries, env, |f| f == path).as_deref(), Some(path));
    assert_eq!(installed_program(p, &entries, env, |_| false), None, "A missing file is no program");
    let icon = [InstalledIcon::new(p.name.clone(), p.id.clone(), r"C:\a\app.ico")];
    assert_eq!(installed_program(p, &icon, env, |_| true), None, "Only an .exe counts");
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

mod metadata {
    use std::cell::{Cell, RefCell};
    use std::net::IpAddr;
    use std::sync::atomic::AtomicBool;
    use std::time::Duration;

    use url::Url;

    use crate::engine::Commands;
    use crate::metadata::{DownloadMetadata, Head, HeadResponse, ProbeError, is_public_address, is_safe_url, parse_installer_url, probe};
    use crate::model::Package;
    use crate::winget::CommandResult;

    fn response(status: u16, length: Option<u64>, kind: &str) -> HeadResponse {
        HeadResponse { status, location: None, content_type: Some(kind.into()), content_length: length }
    }

    /// Records each request; the fake has no way to return a body, like 1.x's NeverReadContent.
    struct FakeHeaders<F: Fn(&Url) -> Result<HeadResponse, String>> {
        factory: F,
        urls: RefCell<Vec<String>>,
    }
    impl<F: Fn(&Url) -> Result<HeadResponse, String>> FakeHeaders<F> {
        fn new(factory: F) -> Self {
            Self { factory, urls: RefCell::new(Vec::new()) }
        }
    }
    impl<F: Fn(&Url) -> Result<HeadResponse, String>> Head for FakeHeaders<F> {
        fn head(&self, url: &Url, _: Duration) -> Result<HeadResponse, String> {
            self.urls.borrow_mut().push(url.to_string());
            (self.factory)(url)
        }
    }

    #[derive(Default)]
    struct FakeShow {
        calls: Cell<usize>,
        exit: i32,
        last: RefCell<Vec<String>>,
    }
    impl Commands for FakeShow {
        fn run(&self, args: &[String], _: &mut dyn FnMut(&str), _: Duration, _: &AtomicBool) -> Result<CommandResult, Box<dyn std::error::Error + Send + Sync>> {
            self.calls.set(self.calls.get() + 1);
            *self.last.borrow_mut() = args.to_vec();
            Ok(CommandResult { exit_code: self.exit, output: "Installer Url: https://downloads.test/setup.exe\n".into(), error: String::new() })
        }
        fn installed_version(&self, _: &Package) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
            Ok(String::new())
        }
    }

    fn no() -> AtomicBool {
        AtomicBool::new(false)
    }
    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn installer_url_and_address_policy() {
        assert_eq!(parse_installer_url("Publisher Url: https://wrong.test/\n  Installer Url: https://downloads.test/setup.exe\n").unwrap().host_str(), Some("downloads.test"), "Only the labelled installer URL is parsed");
        assert_eq!(parse_installer_url("  설치 관리자 URL: https://downloads.test/setup.exe\r\n").unwrap().path(), "/setup.exe", "Korean installer URL field");
        assert!(parse_installer_url("Release Notes Url: https://wrong.test/").is_none(), "Homepages and release notes cannot become installer estimates");
        assert!(!is_safe_url(&url("http://downloads.test/a")) && !is_safe_url(&url("https://127.0.0.1/a")) && !is_safe_url(&url("https://user:password@downloads.test/a")), "HTTP, private targets and credential-bearing URLs rejected");
        assert!(!is_safe_url(&url("https://localhost/a")) && !is_safe_url(&url("https://printer.local/a")) && !is_safe_url(&url("https://downloads.test:8443/a")));
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        assert!(!is_public_address(ip("::ffff:192.168.1.1")) && !is_public_address(ip("fe80::1")) && is_public_address(ip("8.8.8.8")), "DNS connection policy covers IPv4-mapped and link-local addresses");
        for private in ["10.1.2.3", "172.16.0.1", "172.31.255.255", "100.64.0.1", "198.18.0.1", "169.254.1.1", "224.0.0.1", "0.1.2.3", "::1", "::", "fc00::1", "ff02::1"] {
            assert!(!is_public_address(ip(private)), "{private}");
        }
        for public in ["172.32.0.1", "100.128.0.1", "2606:4700::1111"] {
            assert!(is_public_address(ip(public)), "{public}");
        }
    }

    #[test]
    fn estimate_cache_and_exact_version() {
        let dir = tempfile::tempdir().unwrap();
        let handler = FakeHeaders::new(|_| Ok(response(200, Some(66_837_216), "application/octet-stream")));
        let commands = FakeShow::default();
        let mut p = Package { name: "Git".into(), id: "Git.Git".into(), source: "winget".into(), installed: "1.0".into(), available: "2.0".into() };
        let service = DownloadMetadata::new(Some(dir.path().into()), "X64|ko-KR|10.0.26100");
        let estimate = service.estimate(&commands, &handler, &p, &no()).unwrap();
        assert!(estimate.bytes == Some(66_837_216) && handler.urls.borrow().len() == 1, "Successful HEAD estimate reads no installer body");
        let last = commands.last.borrow().clone();
        assert!(last.contains(&"--exact".into()) && last[last.iter().position(|a| a == "--version").unwrap() + 1] == "2.0", "Metadata query uses the selected exact target version");
        service.estimate(&commands, &handler, &p, &no()).unwrap();
        assert_eq!(commands.calls.get(), 1, "Unchanged package uses the local size cache");
        p.available = "3.0".into();
        service.estimate(&commands, &handler, &p, &no()).unwrap();
        assert_eq!(commands.calls.get(), 2, "Changing target version invalidates the size cache");
        p.installed = "1.1".into();
        service.estimate(&commands, &handler, &p, &no()).unwrap();
        assert_eq!(commands.calls.get(), 3, "Changing installed context invalidates the size cache");

        let cached = FakeShow::default();
        let offline = FakeHeaders::new(|_| panic!("Network should not be used"));
        let restarted = DownloadMetadata::new(Some(dir.path().into()), "X64|ko-KR|10.0.26100");
        assert!(restarted.estimate(&cached, &offline, &p, &no()).unwrap().bytes == Some(66_837_216) && cached.calls.get() == 0, "Successful size cache survives an app restart");

        let failing = FakeShow { exit: 1, ..Default::default() };
        let none = FakeHeaders::new(|_| panic!("No request expected"));
        assert_eq!(DownloadMetadata::new(None, "").estimate(&failing, &none, &p, &no()).unwrap().bytes, None, "winget show failure does not trigger an unrelated network probe");
    }

    #[test]
    fn csharp_written_cache_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let now = crate::model::dotnet_time::format(&chrono::Utc::now().fixed_offset());
        std::fs::write(dir.path().join("download-size-cache-v1.json"), format!(r#"[{{"Key":"WINGET|Git.Git|1.0|2.0|ctx","Bytes":42,"CheckedAt":"{now}"}},{{"Key":"winget|Old|1|2|ctx","Bytes":1,"CheckedAt":"2020-01-01T00:00:00.0000000+00:00"}}]"#)).unwrap();
        let service = DownloadMetadata::new(Some(dir.path().into()), "ctx");
        let p = Package { id: "git.git".into(), source: "winget".into(), installed: "1.0".into(), available: "2.0".into(), ..Default::default() };
        let none = FakeHeaders::new(|_| panic!("cached"));
        assert_eq!(service.estimate(&FakeShow::default(), &none, &p, &no()).unwrap().bytes, Some(42), "Cache keys compare ignoring case, as in 1.x");
    }

    #[test]
    fn probe_rules() {
        for (status, length, kind, name) in [
            (405, None, "application/octet-stream", "HEAD refusal stays unknown and never falls back to GET"),
            (200, None, "application/octet-stream", "Missing Content-Length stays unknown"),
            (200, Some(500), "text/html; charset=utf-8", "HTML error pages are not counted as installers"),
            (200, Some(500), "application/json", "JSON error pages are not counted as installers"),
        ] {
            let fake = FakeHeaders::new(move |_| Ok(response(status, length, kind)));
            assert_eq!(probe(&fake, url("https://downloads.test/a"), &no()).unwrap().bytes, None, "{name}");
            assert_eq!(fake.urls.borrow().len(), 1, "{name}");
        }
        let zero = FakeHeaders::new(|_| Ok(response(200, Some(0), "application/octet-stream")));
        assert_eq!(probe(&zero, url("https://downloads.test/a"), &no()).unwrap().bytes, Some(0), "Explicit zero Content-Length differs from missing length");

        let redirects = Cell::new(0);
        let relative = FakeHeaders::new(|_| {
            redirects.set(redirects.get() + 1);
            Ok(if redirects.get() == 1 { HeadResponse { location: Some("/final".into()), ..response(302, None, "") } } else { response(200, Some(42_000), "application/octet-stream") })
        });
        assert!(probe(&relative, url("https://downloads.test/a"), &no()).unwrap().bytes == Some(42_000) && redirects.get() == 2, "Relative HTTPS redirect is resolved without a body download");
        assert_eq!(relative.urls.borrow()[1], "https://downloads.test/final");

        let private = FakeHeaders::new(|_| Ok(HeadResponse { location: Some("https://192.168.1.1/a".into()), ..response(302, None, "") }));
        assert!(probe(&private, url("https://downloads.test/a"), &no()).unwrap().bytes.is_none() && private.urls.borrow().len() == 1, "Private redirect is blocked before making another request");
        let downgrade = FakeHeaders::new(|_| Ok(HeadResponse { location: Some("http://downloads.test/a".into()), ..response(301, None, "") }));
        assert!(probe(&downgrade, url("https://downloads.test/a"), &no()).unwrap().bytes.is_none() && downgrade.urls.borrow().len() == 1, "HTTPS to HTTP redirect is blocked");
        let looping = FakeHeaders::new(|_| Ok(HeadResponse { location: Some("/again".into()), ..response(307, None, "") }));
        assert!(probe(&looping, url("https://downloads.test/a"), &no()).unwrap().note.contains("이동 횟수") && looping.urls.borrow().len() == 6, "At most six hops");

        let cancelled = AtomicBool::new(true);
        let any = FakeHeaders::new(|_| Ok(response(200, Some(1), "application/octet-stream")));
        assert_eq!(probe(&any, url("https://downloads.test/a"), &cancelled), Err(ProbeError::Cancelled), "Metadata probes honor cancellation");
        assert!(any.urls.borrow().is_empty());
    }
}

#[cfg(feature = "net")]
#[test]
fn real_client_refuses_to_connect_to_local_names() {
    use crate::metadata::Head;
    let err = crate::net::HttpHead::default().head(&url::Url::parse("https://localhost/a").unwrap(), Duration::from_secs(5)).unwrap_err();
    assert!(err.contains("공개 배포 서버 주소만"), "{err}");
}

/// `PackageManagementTests.cs` and `QueueTests.cs`, minus what only the WPF
/// window can show (row heights, menus, screenshots).
mod list {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;
    use crate::list::{QueueEvent, UpdateList, run_queue};
    use crate::model::Tone;

    fn package(id: &str, source: &str) -> Package {
        Package { name: id.into(), id: id.into(), source: source.into(), installed: "1".into(), available: "2".into() }
    }

    fn saving(storage: &Storage) -> impl FnMut(&Preferences) -> std::io::Result<()> + '_ {
        |p| storage.save_preferences(p)
    }

    #[test]
    fn package_management() {
        let dir = tempfile::tempdir().unwrap();
        let storage = store(&dir, "preview-data");
        let mut prefs = Preferences::default();
        let mut list = UpdateList::from_scan(vec![package("Visible.A", "winget"), package("Visible.B", "winget"), package("Other.C", "winget")], &prefs, &[]);
        list.toggle_hold(1, &mut prefs, &mut saving(&storage)).unwrap();
        list.toggle_all("Visible");
        let sel = |l: &UpdateList| l.rows.iter().map(|r| r.selected).collect::<Vec<_>>();
        assert!(sel(&list) == [true, false, false] && list.header("Visible") == Some(true), "Header selects filtered eligible apps and excludes held apps");
        assert_eq!(list.header(""), None, "Header shows partial selection after the filter changes");
        list.toggle_all("");
        assert_eq!(sel(&list), [true, false, true], "Header selects all eligible apps from a partial selection");
        list.toggle_all("");
        assert!(sel(&list) == [false, false, false] && list.header("") == Some(false), "Header clears all visible eligible selections");
        assert_eq!(list.visible(""), [0, 2, 1], "Held rows sort after the others");
        assert_eq!(list.rows[1].status, "보류됨");
        list.rows[0].size = SizeState::Known(2_000_000);
        list.rows[2].size = SizeState::Unavailable;
        list.select(0, true);
        list.select(1, true);
        assert_eq!(list.size_summary(), "예상 다운로드 약 2 MB", "The size line counts selected, non-held rows only");
        list.select(0, false);

        list.hide(1, &mut prefs, &mut saving(&storage)).unwrap();
        assert_eq!(list.visible(""), [0, 2], "Hide removes an app from the update list and adds it to the manager");
        list.select(0, true);
        list.hide(0, &mut prefs, &mut saving(&storage)).unwrap();
        assert!(!list.rows[0].selected && !list.rows[0].can_select() && list.available_count() == 1 && list.selected().is_empty(), "Hiding a selected app updates selection and visible counts");

        let persisted = storage.read_preferences().unwrap();
        assert!(persisted.hidden_packages.len() == 2 && persisted.excluded_ids.len() == 1, "Hidden and held settings persist independently");
        assert!(storage.root().join("preferences.json.bak").exists(), "Preference writes retain the previous file as a backup");

        let mut prefs = persisted.clone();
        let mut fresh = UpdateList::from_scan(vec![package("visible.a", "WINGET"), package("Visible.A", "msstore"), package("Visible.B", "winget")], &prefs, &[]);
        assert!(fresh.visible("") == [1], "Reload and scan exclude hidden identities case-insensitively without hiding another source");
        let b = persisted.hidden_packages.iter().find(|h| h.id == "Visible.B").unwrap().clone();
        fresh.restore_hidden(&[b], &mut prefs, &mut saving(&storage)).unwrap();
        let released = &fresh.rows[2];
        assert!(released.excluded && !released.selected && !released.hidden, "Unhiding retains the original hold and does not select the app");
        let mut empty = UpdateList::from_scan(Vec::new(), &prefs, &[]);
        assert_eq!(prefs.hidden_packages.len(), 1, "Hidden manager retains packages absent from the current winget result");
        let all = prefs.hidden_packages.clone();
        empty.restore_hidden(&all, &mut prefs, &mut saving(&storage)).unwrap();
        assert!(storage.read_preferences().unwrap().hidden_packages.is_empty(), "Restore all clears persisted hidden identities even when packages are absent");

        fresh.clear_holds(&mut prefs, &mut saving(&storage)).unwrap();
        assert!(fresh.rows.iter().all(|r| !r.excluded && r.status == "업데이트 가능") && storage.read_preferences().unwrap().excluded_ids.is_empty());
    }

    #[test]
    fn skipped_version_and_failed_retry() {
        let dir = tempfile::tempdir().unwrap();
        let storage = store(&dir, "skip");
        let mut prefs = Preferences::default();
        let mut list = UpdateList::from_scan(vec![package("A", "winget"), package("B", "winget"), package("C", "winget")], &prefs, &[]);
        list.select(0, true);
        list.toggle_skip(0, &mut prefs, &mut saving(&storage)).unwrap();
        let r = &list.rows[0];
        assert!(r.skipped && !r.selected && !r.can_select() && r.status == "2 건너뜀", "A skipped version can't be selected and says so");
        assert_eq!(list.visible(""), [1, 2, 0], "Skipped rows sort with held ones");
        list.toggle_hold(0, &mut prefs, &mut saving(&storage)).unwrap();
        assert_eq!(list.rows[0].status, "보류됨", "A hold shows over a skip");
        list.toggle_hold(0, &mut prefs, &mut saving(&storage)).unwrap();
        assert_eq!(list.rows[0].status, "2 건너뜀", "Releasing the hold shows the skip again");

        let mut prefs = storage.read_preferences().unwrap();
        assert_eq!(prefs.skipped_versions.len(), 1, "The skip persists");
        assert!(UpdateList::from_scan(vec![package("A", "winget")], &prefs, &[]).rows[0].skipped, "and applies on the next scan");
        let mut newer = package("A", "winget");
        newer.available = "3".into();
        assert!(prefs.prune_skips(std::slice::from_ref(&newer)) && prefs.skipped_versions.is_empty(), "A newer version drops the skip");
        assert!(!UpdateList::from_scan(vec![newer], &prefs, &[]).rows[0].skipped);

        let failed = HistoryEntry { id: "B".into(), source: "winget".into(), before: "1".into(), target: "2".into(), outcome: "failed".into(), ..Default::default() };
        let mut list = UpdateList::from_scan(vec![package("A", "winget"), package("B", "winget")], &prefs, &[failed]);
        assert_eq!(list.failed_count("", None), 1);
        assert_eq!(list.failed_count("", Some(&["A".into()])), 0, "A failure from before the last run is left out when the run is named");
        assert_eq!(list.failed_count("", Some(&["b".into()])), 1);
        assert_eq!(list.select_failed("", None), 1);
        assert_eq!(list.selected(), [1], "Retry selects only the failed rows");
    }

    #[test]
    fn failed_save_rolls_back() {
        let mut prefs = Preferences::default();
        let mut list = UpdateList::from_scan(vec![package("A", "winget")], &prefs, &[]);
        let mut fail = |_: &Preferences| Err(std::io::Error::other("disk full"));
        assert!(list.toggle_hold(0, &mut prefs, &mut fail).is_err());
        assert!(list.hide(0, &mut prefs, &mut fail).is_err());
        assert!(prefs == Preferences::default() && !list.rows[0].excluded && !list.rows[0].hidden, "A failed save changes neither the settings nor the list");
    }

    #[test]
    fn rescan_carries_the_last_outcome() {
        let prefs = Preferences::default();
        let attempt = |outcome: &str, before: &str| HistoryEntry { id: "a".into(), source: "WINGET".into(), before: before.into(), target: "2".into(), outcome: outcome.into(), ..Default::default() };
        let list = UpdateList::from_scan(vec![package("A", "winget")], &prefs, &[attempt("app-restart", "1"), attempt("failed", "1")]);
        assert!(list.rows[0].status == "앱 재시작 필요" && list.rows[0].tone == Tone::Warning, "The newest attempt at the same version change shows again");
        let list = UpdateList::from_scan(vec![package("A", "winget")], &prefs, &[attempt("failed", "0.9")]);
        assert_eq!(list.rows[0].status, "업데이트 가능", "An attempt at another version change does not");
        let list = UpdateList::from_scan(vec![package("A", "winget")], &prefs, &[attempt("success", "1")]);
        assert_eq!(list.rows[0].status, "업데이트 가능");
    }

    #[derive(Default)]
    struct QueueCommands {
        calls: RefCell<usize>,
    }

    impl Commands for QueueCommands {
        fn run(&self, args: &[String], progress: &mut dyn FnMut(&str), _: Duration, _: &AtomicBool) -> Result<CommandResult, Box<dyn std::error::Error + Send + Sync>> {
            let id = &args[args.iter().position(|a| a == "--id").unwrap() + 1];
            *self.calls.borrow_mut() += 1;
            progress("Downloading\r 12 MB / 24 MB");
            Ok(match id.as_str() {
                "Restart" => CommandResult { exit_code: 0, output: "설치되었습니다. 업그레이드를 완료하려면 애플리케이션을 다시 시작하세요.".into(), error: String::new() },
                "Failure" => CommandResult { exit_code: -1, output: String::new(), error: "simulated installer failure".into() },
                _ => CommandResult { exit_code: 0, output: "Successfully installed".into(), error: String::new() },
            })
        }
        fn installed_version(&self, p: &Package) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
            Ok(if p.id == "Success" { "2.0" } else { "1.0" }.into())
        }
    }

    fn queued(id: &str) -> Package {
        Package { name: id.into(), id: id.into(), source: "winget".into(), installed: "1.0".into(), available: "2.0".into() }
    }

    type Calls = std::rc::Rc<RefCell<Vec<String>>>;

    #[derive(Default)]
    struct BatchCommands {
        calls: Calls,
        decline: bool,
    }

    struct FakeBatch {
        calls: Calls,
        targets: Vec<crate::elevation::Target>,
    }

    impl engine::ElevatedBatch for FakeBatch {
        fn run(&mut self, index: usize, progress: &mut dyn FnMut(&str), _: Duration) -> Result<CommandResult, engine::BoxError> {
            let id = self.targets[index].package().id;
            self.calls.borrow_mut().push(format!("elevated {id}"));
            progress("모의 승격 설치 로그\n");
            Ok(CommandResult::default())
        }
    }

    impl Commands for BatchCommands {
        fn start_elevated_batch(&self, targets: &[crate::elevation::Target]) -> Result<Option<Box<dyn engine::ElevatedBatch>>, engine::BoxError> {
            let ids: Vec<_> = targets.iter().map(|target| target.package().id).collect();
            self.calls.borrow_mut().push(format!("runas {}", ids.join(" ")));
            if self.decline {
                return Err(Box::new(engine::ElevationCancelled));
            }
            Ok(Some(Box::new(FakeBatch { calls: self.calls.clone(), targets: targets.to_vec() })))
        }

        fn run(&self, args: &[String], _: &mut dyn FnMut(&str), _: Duration, _: &AtomicBool) -> Result<CommandResult, engine::BoxError> {
            let id = &args[args.iter().position(|arg| arg == "--id").unwrap() + 1];
            self.calls.borrow_mut().push(format!("plain {id}"));
            Ok(CommandResult::default())
        }

        fn installed_version(&self, p: &Package) -> Result<String, engine::BoxError> {
            self.calls.borrow_mut().push(format!("verify {}", p.id));
            Ok(p.available.clone())
        }
    }

    #[test]
    fn queue_without_elevated_targets_skips_approval() {
        let dir = tempfile::tempdir().unwrap();
        let storage = store(&dir, "plain-batch");
        let fake = BatchCommands::default();
        let (tally, error) = run_queue(&storage, &fake, &[queued("A")], &|_| Attempt::plain(InstallUi::Silent), &AtomicBool::new(false), &|| {}, &mut |e| {
            assert!(!matches!(e, QueueEvent::AwaitingElevation));
        });
        assert!(error.is_none());
        assert_eq!(tally.succeeded, 1);
        assert_eq!(*fake.calls.borrow(), ["plain A", "verify A"]);
    }

    #[test]
    fn mixed_queue_uses_one_approval_and_keeps_order() {
        let dir = tempfile::tempdir().unwrap();
        let storage = store(&dir, "mixed-batch");
        let fake = BatchCommands::default();
        let queue = [
            queued("A"),
            Package { source: "msstore".into(), ..queued("9N0DX20HK701") },
            queued("C"),
            queued("D"),
        ];
        let attempt = |p: &Package| Attempt { elevated: matches!(p.id.as_str(), "9N0DX20HK701" | "D"), ..Attempt::plain(InstallUi::Silent) };
        let mut finished = Vec::new();
        let mut approvals = 0;
        let (tally, error) = run_queue(&storage, &fake, &queue, &attempt, &AtomicBool::new(false), &|| {}, &mut |e| match e {
            QueueEvent::AwaitingElevation => approvals += 1,
            QueueEvent::Finished(_, h) => finished.push(h.clone()),
            _ => {}
        });
        assert!(error.is_none());
        assert_eq!(approvals, 1);
        assert_eq!(tally.succeeded, 4);
        assert_eq!(*fake.calls.borrow(), ["runas 9N0DX20HK701 D", "plain A", "verify A", "elevated 9N0DX20HK701", "verify 9N0DX20HK701", "plain C", "verify C", "elevated D", "verify D"]);
        assert!(finished[1].elevated);
        assert_eq!(finished[1].source, "msstore");
        let log = fs::read_to_string(&finished[1].log_file).unwrap();
        assert_eq!(log.matches("모의 승격 설치 로그").count(), 1);
    }

    #[test]
    fn declined_approval_records_all_elevated_items_and_runs_plain_items() {
        let dir = tempfile::tempdir().unwrap();
        let storage = store(&dir, "declined-batch");
        let fake = BatchCommands { decline: true, ..Default::default() };
        let queue = ["A", "B", "C", "D"].map(queued);
        let attempt = |p: &Package| Attempt { elevated: matches!(p.id.as_str(), "A" | "C"), ..Attempt::plain(InstallUi::Silent) };
        let mut finished = Vec::new();
        let (tally, error) = run_queue(&storage, &fake, &queue, &attempt, &AtomicBool::new(false), &|| {}, &mut |e| {
            if let QueueEvent::Finished(_, h) = e {
                finished.push((h.id.clone(), h.outcome.clone(), h.exit_code));
            }
        });
        assert!(error.is_none());
        assert_eq!((tally.cancelled, tally.succeeded), (2, 2));
        assert_eq!(*fake.calls.borrow(), ["runas A C", "plain B", "verify B", "plain D", "verify D"]);
        assert_eq!(finished.iter().map(|(id, outcome, code)| (id.as_str(), outcome.as_str(), *code)).collect::<Vec<_>>(),
            [("A", "cancelled", None), ("B", "success", Some(0)), ("C", "cancelled", None), ("D", "success", Some(0))]);
        let history = storage.read_history();
        assert_eq!(history.iter().filter(|h| h.outcome == "cancelled" && h.elevated).count(), 2);
    }

    #[test]
    fn blocked_install_gate_records_failure_and_runs_plain_items_without_runas() {
        struct BlockedGate {
            calls: Calls,
        }
        impl Commands for BlockedGate {
            fn start_elevated_batch(&self, _: &[crate::elevation::Target]) -> Result<Option<Box<dyn engine::ElevatedBatch>>, engine::BoxError> {
                Err("관리자 권한이 필요한 앱은 모든 사용자용 설치판에서 업데이트할 수 있습니다.".into())
            }
            fn run(&self, args: &[String], _: &mut dyn FnMut(&str), _: Duration, _: &AtomicBool) -> Result<CommandResult, engine::BoxError> {
                let id = &args[args.iter().position(|arg| arg == "--id").unwrap() + 1];
                self.calls.borrow_mut().push(format!("plain {id}"));
                Ok(CommandResult::default())
            }
            fn installed_version(&self, p: &Package) -> Result<String, engine::BoxError> {
                self.calls.borrow_mut().push(format!("verify {}", p.id));
                Ok(p.available.clone())
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let storage = store(&dir, "blocked-gate-batch");
        let fake = BlockedGate { calls: Default::default() };
        let queue = ["A", "B", "C", "D"].map(queued);
        let attempt = |p: &Package| Attempt { elevated: matches!(p.id.as_str(), "B" | "D"), ..Attempt::plain(InstallUi::Silent) };
        let mut finished = Vec::new();
        let (tally, error) = run_queue(&storage, &fake, &queue, &attempt, &AtomicBool::new(false), &|| {}, &mut |e| {
            if let QueueEvent::Finished(_, h) = e {
                finished.push((h.id.clone(), h.outcome.clone(), h.detail.clone()));
            }
        });
        assert!(error.is_none());
        assert_eq!((tally.succeeded, tally.failed), (2, 2));
        assert_eq!(*fake.calls.borrow(), ["plain A", "verify A", "plain C", "verify C"]);
        assert_eq!(finished[1].1, "failed");
        assert!(finished[1].2.contains("모든 사용자용 설치판"));
        assert_eq!(finished[3].1, "failed");
        assert!(finished[3].2.contains("모든 사용자용 설치판"));
    }

    #[test]
    fn queue() {
        let dir = tempfile::tempdir().unwrap();
        let storage = store(&dir, "queue-data");
        let fake = QueueCommands::default();
        let queue = [queued("Success"), queued("Restart"), queued("Failure")];
        let mut progress = UpdateProgress::default();
        let mut history = Vec::new();
        let (tally, error) = run_queue(&storage, &fake, &queue, &|_| Attempt::plain(InstallUi::Silent), &AtomicBool::new(false), &|| {}, &mut |e| match e {
            QueueEvent::Progress(t) => progress.feed(t),
            QueueEvent::Finished(_, h) => history.insert(0, h.clone()),
            _ => {}
        });
        assert_eq!(progress.snapshot().0, "다운로드 중", "Live queue displays parsed download stage");
        assert!(error.is_none() && tally.summary().contains("완료 1개 · 앱 재시작 필요 1개"), "Batch summary separates confirmed installs from pending activation");
        assert_eq!(tally.summary(), "완료 1개 · 앱 재시작 필요 1개 · 적용 확인 필요 0개 · 실패 1개");

        // The automatic rescan no longer lists the installed package.
        let list = UpdateList::from_scan(vec![queued("Restart"), queued("Failure")], &Preferences::default(), &history);
        assert!(list.rows.len() == 2 && list.rows.iter().all(|r| r.package.id != "Success"), "Automatic scan removes the installed package from the update list");
        assert!(list.rows.iter().all(|r| !r.selected), "Refreshed candidates require a new explicit selection");
        assert_eq!(list.rows[0].status, "앱 재시작 필요", "Pending activation remains in refreshed list with actionable status");
        assert_eq!(list.rows[1].status, "실패", "Failed package remains in refreshed list");

        let fake = QueueCommands::default();
        let stop = AtomicBool::new(false);
        let (tally, _) = run_queue(&storage, &fake, &[queued("Success"), queued("Failure")], &|_| Attempt::plain(InstallUi::Silent), &stop, &|| {}, &mut |e| {
            if let QueueEvent::Started(_) = e {
                stop.store(true, Ordering::Relaxed);
            }
        });
        assert!(*fake.calls.borrow() == 1 && tally.summary().contains("미실행 1개"), "Stop finishes current app and skips remainder");
    }

    #[test]
    fn queue_stops_when_history_cannot_be_written() {
        let dir = tempfile::tempdir().unwrap();
        let storage = store(&dir, "broken");
        fs::remove_dir_all(storage.root().join("history")).unwrap();
        fs::write(storage.root().join("history"), "").unwrap();
        let fake = QueueCommands::default();
        let (tally, error) = run_queue(&storage, &fake, &[queued("Success")], &|_| Attempt::plain(InstallUi::Silent), &AtomicBool::new(false), &|| {}, &mut |_| {});
        assert!(error.is_some() && *fake.calls.borrow() == 0 && tally.done == 0, "No installer starts when history cannot be saved");
    }
}

#[test]
fn fixture_is_what_2_0_writes() {
    // CI hands this file to the C# 1.x app to check that 1.x still opens it.
    let fixture = include_str!("../../../tests/fixtures/preferences-2.0.json");
    let p = Preferences::parse(fixture).unwrap();
    assert_eq!(p.skipped_versions.len(), 1);
    assert_eq!(p.install_modes.len(), 1);
    assert!(p.prerelease_updates && p.admin_packages.len() == 1 && p.plain_packages.len() == 1 && p.theme == "dark" && p.known_issues_hidden.len() == 1);
    assert!(p.self_updating_apps == "keep" && p.self_updating_hidden.len() == 1);
    assert_eq!(p.to_json().trim_end(), fixture.trim_end(), "the fixture matches 2.0's own output");
}

#[test]
fn failure_reasons() {
    let running = HistoryEntry { outcome: "failed".into(), exit_code: Some(0x8A150101u32 as i32), ..Default::default() };
    assert_eq!(running.outcome_line(), "실패 · 앱이 실행 중");
    assert_eq!(running.failure().unwrap().next, "앱을 완전히 닫고 다시 시도하세요.");
    let unknown = HistoryEntry { outcome: "failed".into(), exit_code: Some(1234), ..Default::default() };
    assert_eq!(unknown.outcome_line(), "실패", "An unknown code shows no guessed reason");
    assert!(unknown.failure().unwrap().next.contains("원본 로그"));
    let done = HistoryEntry { outcome: "success".into(), exit_code: Some(0x8A150101u32 as i32), ..Default::default() };
    assert!(done.failure().is_none() && done.outcome_line() == "완료 · 버전 확인", "Only failures get a reason");
}

#[test]
fn admin_needed_failures() {
    let wsl = HistoryEntry { outcome: "failed".into(), exit_code: Some(0x80073D28u32 as i32), ..Default::default() };
    assert_eq!(wsl.outcome_line(), "실패 · 관리자 권한 필요", "WSL's MSIX code reads as needing administrator rights");
    assert!(wsl.needed_admin());
    let winget_admin = HistoryEntry { outcome: "failed".into(), exit_code: Some(0x8A150019u32 as i32), ..Default::default() };
    assert!(winget_admin.needed_admin());
    let msi = HistoryEntry { outcome: "failed".into(), exit_code: Some(1603), ..Default::default() };
    assert!(!msi.needed_admin() && msi.outcome_line() == "실패 · 설치 프로그램 오류", "A generic installer failure is explained but not taken as an admin need");
    let denied = HistoryEntry { outcome: "failed".into(), exit_code: Some(0x80070005u32 as i32), ..Default::default() };
    assert!(!denied.needed_admin(), "Access denied can be antivirus: not remembered as an admin need");
    let done = HistoryEntry { outcome: "success".into(), exit_code: Some(0x80073D28u32 as i32), ..Default::default() };
    assert!(!done.needed_admin());
    let elevated = HistoryEntry { outcome: "success".into(), elevated: true, ..Default::default() };
    assert_eq!(elevated.outcome_line(), "완료 · 버전 확인 · 관리자 권한");
    let cancelled = HistoryEntry { outcome: "cancelled".into(), elevated: true, ..Default::default() };
    assert!(cancelled.failure().is_none() && cancelled.outcome_text() == "취소됨" && cancelled.tone() == crate::model::Tone::Muted, "A declined prompt is a cancel, not a failure");
}

#[test]
fn elevated_attempts() {
    let dir = tempfile::tempdir().unwrap();
    let storage = store(&dir, "elevated-data");
    let p = &packages()[0];
    let fake = TestCommands { after: RefCell::new("2.7.14".into()), ..Default::default() };
    let attempt = Attempt { ui: InstallUi::Silent, elevated: true, retry_of: "0123456789abcdef0123456789abcdef".into(), machine_wide: false };
    let go = || engine::execute(&storage, &fake, p, &attempt, Hooks { started: &mut |_| {}, progress: &mut |_| {}, verifying: &mut || {}, delay: &|| {} }).unwrap();
    let done = go();
    assert_eq!(*fake.elevated_calls.borrow(), 1, "An elevated attempt goes through the elevated runner only");
    assert!(done.outcome == "success" && done.elevated && done.retry_of == attempt.retry_of, "The installed version is still checked, and the retry link is kept");
    let log = fs::read_to_string(&done.log_file).unwrap();
    assert!(log.contains("관리자 권한으로 실행") && log.matches("elevated installer output").count() == 1, "The helper's output is in the log once");
    let saved = storage.read_history().into_iter().find(|h| h.record_id == done.record_id).unwrap();
    assert!(saved.elevated && saved.retry_of == attempt.retry_of, "Both fields survive a save");

    *fake.decline.borrow_mut() = true;
    let declined = go();
    assert!(declined.outcome == "cancelled" && declined.exit_code.is_none() && declined.detail.contains("취소"), "A declined prompt is recorded as cancelled, not failed");

    // Plain attempts write neither field, so 1.x sees the same history shape as before.
    *fake.decline.borrow_mut() = false;
    let plain = run(&storage, &fake, p);
    let json = fs::read_to_string(dir.path().join("elevated-data").join("history").join(format!("{}.json", plain.record_id))).unwrap();
    assert!(!json.contains("Elevated") && !json.contains("RetryOf"));
    let old: HistoryEntry = serde_json::from_str(r#"{"RecordId":"x","Outcome":"failed","RetryOf":null}"#).unwrap();
    assert!(!old.elevated && old.retry_of.is_empty(), "Older entries read without the new fields");
}

#[test]
fn admin_and_prerelease_preferences() {
    let p = Preferences::default();
    assert!(!p.prerelease_updates, "Pre-release updates are off unless turned on");
    let parsed = Preferences::parse(r#"{"PrereleaseUpdates":"yes","AdminPackages":["winget/Microsoft.WSL", 3, ""]}"#).unwrap();
    assert!(!parsed.prerelease_updates && parsed.admin_packages == ["winget/Microsoft.WSL"], "Bad values in the new fields are dropped, not fatal");
    let parsed = Preferences::parse(r#"{"PrereleaseUpdates":true}"#).unwrap();
    assert!(parsed.prerelease_updates);
    assert_eq!(p.theme, "system", "The look follows Windows unless chosen");
    for (json, theme) in [(r#"{"Theme":"dark"}"#, "dark"), (r#"{"Theme":"light"}"#, "light"), (r#"{"Theme":"blue"}"#, "system"), (r#"{"Theme":3}"#, "system"), (r#"{"Theme":null}"#, "system")] {
        assert_eq!(Preferences::parse(json).unwrap().theme, theme, "{json}");
    }
    let mut themed = Preferences::default();
    themed.theme = "dark".into();
    assert_eq!(Preferences::parse(&themed.to_json()).unwrap().theme, "dark", "The chosen look survives a save");
    let mut prefs = Preferences::default();
    let wsl = Package { name: "WSL".into(), id: "Microsoft.WSL".into(), source: "winget".into(), installed: "2.7.14.0".into(), available: "3.0.5".into() };
    assert!(!prefs.needs_admin(&wsl));
    assert!(prefs.set_needs_admin(&wsl, true) && prefs.needs_admin(&wsl) && !prefs.set_needs_admin(&wsl, true));
    let upper = Package { id: "MICROSOFT.WSL".into(), ..wsl.clone() };
    assert!(prefs.needs_admin(&upper), "Matched like holds, ignoring case");
    assert!(prefs.set_needs_admin(&upper, false) && prefs.admin_packages.is_empty());
}

#[test]
fn quiet_installs_get_a_hint() {
    use crate::progress::{QUIET_WARNING, quiet_note};
    assert!(quiet_note(Duration::from_secs(9 * 60 + 59)).is_none());
    assert!(quiet_note(QUIET_WARNING).unwrap().contains("권한 확인 창"));
    let mut p = UpdateProgress::default();
    p.feed("\r-\r\\\r|\r/");
    assert!(!p.is_quiet(), "Fresh progress is not quiet");
}

#[cfg(feature = "net")]
#[test]
fn prerelease_feed_choice() {
    use crate::feed::newest_signed_release;
    let feed = |tag: &str, draft: bool, at: &str, signed: bool| {
        let assets = if signed { r#"[{"name":"releases.win.json"},{"name":"releases.win.json.sig"}]"# } else { r#"[{"name":"Freshet-1.0.1.zip"}]"# };
        format!(r#"{{"tag_name":"{tag}","draft":{draft},"prerelease":true,"published_at":{at},"assets":{assets}}}"#)
    };
    let list = format!(
        "[{},{},{},{}]",
        feed("v2.1.0-beta.1", true, "null", true),
        feed("v2.0.0-alpha.3", false, r#""2026-11-29T23:26:55Z""#, true),
        feed("v1.0.2", false, r#""2026-12-01T00:00:00Z""#, false),
        feed("v2.0.0", false, r#""2026-11-30T10:00:00Z""#, true)
    );
    assert_eq!(newest_signed_release(&list, "releases.win.json").as_deref(), Some("v2.0.0"), "Newest signed, published release; drafts and 1.x releases are passed over");
    let unsigned = format!("[{}]", feed("v2.0.0", false, r#""2026-11-30T10:00:00Z""#, false));
    assert_eq!(newest_signed_release(&unsigned, "releases.win.json"), None);
    let odd = format!("[{}]", feed("v2/../../x", false, r#""2026-11-30T10:00:00Z""#, true));
    assert_eq!(newest_signed_release(&odd, "releases.win.json"), None, "A tag that isn't a plain version is never put in a URL");
    assert_eq!(newest_signed_release("not json", "releases.win.json"), None);
}

/// Programs Freshet starts (winget, and whatever an installer leaves running)
/// never sit in the folder Freshet was started from, which may be its install folder.
#[test]
fn programs_start_outside_freshets_folder() {
    let neutral = crate::process::neutral_dir();
    assert!(neutral.is_dir());
    #[cfg(windows)]
    {
        let cmd = std::path::PathBuf::from(std::env::var_os("ComSpec").expect("ComSpec"));
        let args = ["/c".to_string(), "cd".to_string()];
        let r = crate::process::run_program(&cmd, &args, &mut |_| {}, Duration::from_secs(30), &std::sync::atomic::AtomicBool::new(false)).unwrap();
        assert_eq!(r.output.trim().to_lowercase(), neutral.to_string_lossy().to_lowercase());
    }
}

#[test]
fn machine_wide_installs() {
    // Real output of `winget list --upgrade-available --scope machine` (winget 1.30, Korean UI).
    let output = "이름                                          장치 ID              버전        사용 가능    원본\n\
--------------------------------------------------------------------------------------------------\n\
DeckCraft                                     ArtCraft.DeckCraft   0.19.1      0.20.0       winget\n\
Google Play Games                             Google.PlayGames     26.11.281.2 159.0.8140.0 winget\n\
Microsoft Build of OpenJDK  17.0.21.1+2 (x64) Microsoft.OpenJDK.17 17.0.21.102 17.0.21.103  winget\n\
PowerShell 7.6.10.0-x64                       Microsoft.PowerShell 7.6.10.0    7.7.0.0      winget\n\
4 업그레이드를 사용할 수 있습니다.\n\
1 패키지에 확인할 수 없는 버전 번호가 있습니다. 모든 결과를 보려면 --include-unknown 사용하세요.\n";
    let ok = |output: &str, exit_code: i32| winget::interpret_machine_scope(&CommandResult { exit_code, output: output.into(), error: String::new() });
    let keys = ok(output, 0).expect("a table is a trusted answer");
    assert_eq!(keys, ["winget/ArtCraft.DeckCraft", "winget/Google.PlayGames", "winget/Microsoft.OpenJDK.17", "winget/Microsoft.PowerShell"]);
    assert_eq!(ok("입력 조건과 일치하는 설치된 패키지를 찾을 수 없습니다.\n", 0), Some(vec![]), "None installed for all users is an answer");
    assert_eq!(ok("No installed package found matching input criteria.\n", 0), Some(vec![]));
    assert_eq!(ok(output, 0x8A150014u32 as i32), None, "A failed query leaves the scope unknown");
    assert_eq!(ok("something unexpected\n", 0), None, "Unrecognised output leaves the scope unknown");
    assert_eq!(winget::machine_scope_arguments(false).join(" "), "list --upgrade-available --scope machine --disable-interactivity");

    let mut list = crate::list::UpdateList::from_scan(
        vec![
            Package { name: "DeckCraft".into(), id: "ArtCraft.DeckCraft".into(), source: "winget".into(), installed: "0.19.1".into(), available: "0.20.0".into() },
            Package { name: "Orca".into(), id: "Orca.Orca".into(), source: "winget".into(), installed: "1".into(), available: "2".into() },
        ],
        &Preferences::default(),
        &[],
    );
    list.mark_machine_wide(&["WINGET/artcraft.deckcraft".to_string()]);
    assert!(list.rows[0].machine_wide && !list.rows[1].machine_wide, "Matched case-insensitively, others stay per-user");
}

#[test]
fn machine_wide_runs_elevated_unless_turned_off() {
    let deck = Package { name: "DeckCraft".into(), id: "ArtCraft.DeckCraft".into(), source: "winget".into(), installed: "0.19.1".into(), available: "0.20.0".into() };
    let orca = Package { name: "Orca".into(), id: "Orca.Orca".into(), source: "winget".into(), installed: "1".into(), available: "2".into() };
    let mut prefs = Preferences::default();
    assert!(prefs.runs_elevated(&deck, true) && !prefs.runs_elevated(&orca, false), "Installed for all users means administrator rights by default");
    assert!(!prefs.set_elevated(&deck, true, true), "Already on: nothing to save");

    assert!(prefs.set_elevated(&deck, true, false));
    assert!(!prefs.runs_elevated(&deck, true) && prefs.plain_packages == ["winget/ArtCraft.DeckCraft"], "Turning it off is remembered");
    let saved = Preferences::parse(&prefs.to_json()).unwrap();
    assert_eq!(saved.plain_packages, prefs.plain_packages, "The choice survives a save");
    assert!(prefs.set_elevated(&deck, true, true) && prefs.plain_packages.is_empty() && prefs.admin_packages.is_empty(), "Back on: machine-wide needs no extra entry");

    assert!(prefs.set_elevated(&orca, false, true) && prefs.runs_elevated(&orca, false), "A per-user app can still be set by hand");
    assert!(prefs.set_elevated(&orca, false, false) && prefs.admin_packages.is_empty() && prefs.plain_packages.is_empty());

    let old = Preferences::parse(r#"{"AdminPackages":["winget/Microsoft.WSL"]}"#).unwrap();
    assert!(old.plain_packages.is_empty(), "Older files read without the new field");
    let bad = Preferences::parse(r#"{"PlainPackages":["winget/X", 3, ""]}"#).unwrap();
    assert_eq!(bad.plain_packages, ["winget/X"], "Bad entries are dropped, not fatal");
}

#[test]
fn machine_wide_failure_advice() {
    for code in [1603, 0x8A150049u32 as i32, 0x8A150030u32 as i32] {
        let plain = HistoryEntry { outcome: "failed".into(), exit_code: Some(code), ..Default::default() };
        assert!(plain.failure().unwrap().next.contains("관리자 권한으로 다시 시도"), "{code:#X}: suggest an elevated retry");
        let elevated = HistoryEntry { elevated: true, ..plain.clone() };
        assert_eq!(elevated.failure().unwrap().next, crate::explain::ELEVATED_STILL_FAILED, "{code:#X}: elevated already, so suggest something else");
    }
    let uninstall = HistoryEntry { outcome: "failed".into(), exit_code: Some(0x8A150030u32 as i32), ..Default::default() };
    assert_eq!(uninstall.outcome_line(), "실패 · 이전 버전 제거 실패");
}

#[test]
fn machine_wide_msi_gets_all_users() {
    let p = Package { name: "DeckCraft".into(), id: "ArtCraft.DeckCraft".into(), source: "winget".into(), installed: "0.19.1".into(), available: "0.20.0".into() };
    let args = winget::upgrade_arguments_for(&p, InstallUi::Silent, true).unwrap();
    assert!(args.ends_with(&["--custom".to_string(), "ALLUSERS=1".into()]) && !args.contains(&"--override".into()), "Added to winget's switches, never replacing them");
    assert!(!winget::upgrade_arguments(&p, InstallUi::Silent).unwrap().contains(&"--custom".into()));

    // `winget show` as winget 1.30 prints it in Korean and in English.
    assert_eq!(winget::installer_type("찾음 DeckCraft [ArtCraft.DeckCraft]\n설치 관리자:\n  설치 관리자 유형: wix\n  설치 관리자 URL: https://x/y.msi\n").as_deref(), Some("wix"));
    assert_eq!(winget::installer_type("Installer:\n  Installer Type: exe\n").as_deref(), Some("exe"));
    assert_eq!(winget::installer_type("Installer:\n  No applicable installer found; see logs for more details.\n"), None);
    assert!(winget::is_msi("msi") && winget::is_msi("wix") && !winget::is_msi("exe") && !winget::is_msi("burn"));

    let dir = tempfile::tempdir().unwrap();
    let storage = store(&dir, "all-users-data");
    let fake = TestCommands { after: RefCell::new("0.20.0".into()), show: RefCell::new("  Installer Type: wix\n".into()), ..Default::default() };
    let go = |machine_wide: bool, elevated: bool| {
        fake.calls.borrow_mut().clear();
        let attempt = Attempt { ui: InstallUi::Silent, elevated, retry_of: String::new(), machine_wide };
        engine::execute(&storage, &fake, &p, &attempt, Hooks { started: &mut |_| {}, progress: &mut |_| {}, verifying: &mut || {}, delay: &|| {} }).unwrap()
    };
    let done = go(true, true);
    assert!(done.outcome == "success" && *fake.all_users.borrow(), "A machine-wide MSI runs elevated with ALLUSERS=1");
    assert!(fs::read_to_string(&done.log_file).unwrap().contains("ALLUSERS=1 전달"), "The log says why");

    go(true, false);
    let upgrade = fake.calls.borrow().iter().find(|a| a[0] == "upgrade").cloned().unwrap();
    assert!(upgrade.contains(&"ALLUSERS=1".into()), "Also when the user turned administrator rights off");

    go(false, false);
    assert!(fake.calls.borrow().iter().all(|a| a[0] != "show" && !a.contains(&"ALLUSERS=1".into())), "Per-user apps: no extra query, no property");

    *fake.show.borrow_mut() = "  Installer Type: exe\n".into();
    go(true, true);
    assert!(!*fake.all_users.borrow(), "An EXE installer never gets an MSI property");

    *fake.show.borrow_mut() = String::new();
    let unknown = go(true, true);
    assert!(!*fake.all_users.borrow() && unknown.outcome == "success", "Unknown type: update as before");
}
