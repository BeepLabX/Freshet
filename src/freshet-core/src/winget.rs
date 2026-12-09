//! winget arguments and output interpretation that do not need a process.

use std::sync::LazyLock;

use regex::Regex;

use crate::model::{InstallUi, Package};
use crate::table;

#[derive(Debug, Clone, Default)]
pub struct CommandResult {
    pub exit_code: i32,
    pub output: String,
    pub error: String,
}

/// winget's "no applicable update" HRESULT.
pub const UPDATE_NOT_APPLICABLE: i32 = 0x8A15_002Bu32 as i32;

pub fn hex(code: i32) -> String {
    format!("0x{:08X}", code as u32)
}

#[derive(Debug)]
pub struct IncompletePackage;

impl std::fmt::Display for IncompletePackage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("패키지 정보가 불완전합니다. 목록을 새로 조회하세요.")
    }
}
impl std::error::Error for IncompletePackage {}

/// Arguments for updating exactly one package to the version the list showed.
/// Never `--all`, never a reboot switch.
pub fn upgrade_arguments(p: &Package, ui: InstallUi) -> Result<Vec<String>, IncompletePackage> {
    upgrade_arguments_for(p, ui, false)
}

/// The MSI property that installs for all users. Without it an MSI that can
/// install either way picks per-user under `/quiet` and refuses to update a
/// copy installed for everyone (DeckCraft: "pass ALLUSERS=1 to msiexec").
pub const ALL_USERS: &str = "ALLUSERS=1";

/// `upgrade_arguments`, plus `--custom ALLUSERS=1` when `all_users`: only for an
/// MSI or WiX installer, since other installers would take it as a bad switch.
/// `--custom` adds to winget's own switches; `--override` would replace them.
pub fn upgrade_arguments_for(p: &Package, ui: InstallUi, all_users: bool) -> Result<Vec<String>, IncompletePackage> {
    if !table::is_identifier(&p.id) || !table::is_identifier(&p.source) || p.available.trim().is_empty() || p.available.contains('…') {
        return Err(IncompletePackage);
    }
    let mut args: Vec<String> = ["upgrade", "--id", &p.id, "--exact", "--source", &p.source,
        "--accept-package-agreements", "--accept-source-agreements", "--disable-interactivity"]
        .iter().map(|s| s.to_string()).collect();
    // The Microsoft Store source always serves its current release; pinning only works for manifest sources.
    if !table::same_name(&p.source, "msstore") {
        args.push("--version".into());
        args.push(p.available.clone());
    }
    match ui {
        InstallUi::Silent => args.push("--silent".into()),
        InstallUi::Interactive => args.push("--interactive".into()),
        InstallUi::Default => {}
    }
    if all_users {
        args.push("--custom".into());
        args.push(ALL_USERS.into());
    }
    Ok(args)
}

pub fn scan_arguments(accept_source: bool) -> Vec<String> {
    let mut args = vec!["upgrade".to_string(), "--disable-interactivity".to_string()];
    if accept_source {
        args.push("--accept-source-agreements".into());
    }
    args
}

/// The updatable apps installed for all users (HKLM or a machine-wide MSI).
/// Works without administrator rights.
pub fn machine_scope_arguments(accept_source: bool) -> Vec<String> {
    let mut args: Vec<String> = ["list", "--upgrade-available", "--scope", "machine", "--disable-interactivity"].iter().map(|s| s.to_string()).collect();
    if accept_source {
        args.push("--accept-source-agreements".into());
    }
    args
}

/// `source/id` keys from `winget list --upgrade-available --scope machine`, or
/// `None` when the output can't be trusted. An empty answer is `Some(vec![])`.
pub fn interpret_machine_scope(result: &CommandResult) -> Option<Vec<String>> {
    if result.exit_code != 0 {
        return None;
    }
    let parsed = table::upgrades(&result.output);
    if !parsed.had_table && !KNOWN_EMPTY.is_match(&result.output) && !NOTHING_INSTALLED.is_match(&result.output) {
        return None;
    }
    Some(parsed.packages.iter().map(Package::hold_key).collect())
}

static NOTHING_INSTALLED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)No installed package found|일치하는 설치된 패키지를 찾을 수 없").unwrap());

pub fn list_arguments(p: &Package) -> Vec<String> {
    ["list", "--id", &p.id, "--exact", "--source", &p.source, "--disable-interactivity"].iter().map(|s| s.to_string()).collect()
}

pub fn show_arguments(p: &Package) -> Vec<String> {
    ["show", "--id", &p.id, "--exact", "--source", &p.source, "--version", &p.available, "--disable-interactivity"].iter().map(|s| s.to_string()).collect()
}

pub(crate) fn default_catalog_name(source: &str) -> Option<&'static str> {
    ["winget", "msstore"].into_iter().find(|name| table::same_name(source, name))
}

pub fn source_export_arguments(name: &str) -> Vec<String> {
    ["source", "export", "--name", name, "--disable-interactivity"].into_iter().map(str::to_owned).collect()
}

/// A source's display name can be reused for a different catalog.
pub fn is_default_catalog(name: &str, result: &CommandResult) -> bool {
    if result.exit_code != 0 {
        return false;
    }
    let Ok(source) = serde_json::from_str::<serde_json::Value>(&result.output) else {
        return false;
    };
    let (kind, url, id, data) = match name {
        "winget" => ("Microsoft.PreIndexed.Package", "https://cdn.winget.microsoft.com/cache", "Microsoft.Winget.Source_8wekyb3d8bbwe", "Microsoft.Winget.Source_8wekyb3d8bbwe"),
        "msstore" => ("Microsoft.Rest", "https://storeedgefd.dsx.mp.microsoft.com/v9.0", "StoreEdgeFD", ""),
        _ => return false,
    };
    source["Name"] == name
        && source["Type"] == kind
        && source["Arg"] == url
        && source["Identifier"] == id
        && source["Data"] == data
        && source["TrustLevel"].as_array().is_some_and(|levels| {
            levels.iter().any(|v| v == "Trusted")
                && (name == "msstore" || levels.iter().any(|v| v == "StoreOrigin"))
        })
}

static INSTALLER_TYPE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?im)^[ \t]*(?:Installer[ \t]+Type|설치[ \t]*관리자[ \t]*유형)[ \t]*:[ \t]*([A-Za-z0-9]+)").unwrap()
});

/// The installer type `winget show` reports, lowercased ("msi", "wix", "exe", …).
pub fn installer_type(show_output: &str) -> Option<String> {
    INSTALLER_TYPE.captures(show_output).map(|c| c[1].to_ascii_lowercase())
}

/// Windows Installer packages, which take MSI properties such as `ALLUSERS=1`.
pub fn is_msi(installer_type: &str) -> bool {
    matches!(installer_type, "msi" | "wix")
}

static KNOWN_EMPTY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)No (available upgrade|installed package)|No applicable upgrade|사용 가능한 업그레이드.*(없|찾)|업그레이드.*(없습니다|찾을 수 없)").unwrap()
});

#[derive(Debug)]
pub struct Scan {
    pub packages: Vec<Package>,
    pub skipped: usize,
    pub had_table: bool,
    /// `source/id` of the listed apps installed for all users, or `None`
    /// when that could not be read.
    pub machine_wide: Option<Vec<String>>,
}

#[derive(Debug)]
pub struct ScanFailed(pub i32);

impl std::fmt::Display for ScanFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "winget 목록을 읽지 못했습니다 ({}). 실행 로그에서 원본 약관 또는 네트워크 오류를 확인하세요.", hex(self.0))
    }
}
impl std::error::Error for ScanFailed {}

/// Turns `winget upgrade` output into packages. An error or a missing table is a
/// failure unless winget said in words that nothing needs updating.
pub fn interpret_scan(result: &CommandResult) -> Result<Scan, ScanFailed> {
    let parsed = table::upgrades(&result.output);
    let known_empty = result.exit_code == UPDATE_NOT_APPLICABLE || (result.exit_code == 0 && KNOWN_EMPTY.is_match(&result.output));
    if (result.exit_code != 0 || !parsed.had_table) && !known_empty {
        return Err(ScanFailed(result.exit_code));
    }
    Ok(Scan { packages: parsed.packages, skipped: parsed.skipped, had_table: parsed.had_table, machine_wide: None })
}

/// The installed version from `winget list --id X --exact`, or "" when not shown.
pub fn installed_version(p: &Package, result: &CommandResult) -> String {
    if result.exit_code != 0 {
        return String::new();
    }
    table::parse(&result.output, 3)
        .0
        .into_iter()
        .find(|c| table::same_name(&c[1], &p.id))
        .map(|c| c[2].clone())
        .unwrap_or_default()
}

static RESTART: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)업그레이드를 완료하려면 (?:애플리케이션|앱)을 다시 시작|restart (?:the |this )?application to complete|restart (?:the |this )?app to complete").unwrap()
});

/// winget's message that an MSIX update waits for the running app to restart.
pub fn requires_app_restart(text: &str) -> bool {
    RESTART.is_match(text)
}
