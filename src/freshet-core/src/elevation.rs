//! The fixed package list exchanged by the two ends of a batch.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::engine::{Attempt, BoxError};
use crate::model::{InstallUi, Package};
use crate::winget::{self, CommandResult, IncompletePackage, default_catalog_name, upgrade_arguments_for};

pub const SWITCH: &str = "--elevated-batch";
pub const VERSION: &str = "1";
pub const MAX_PLAN_BYTES: usize = 1024 * 1024;
const MAX_TARGETS: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    id: String,
    source: String,
    version: String,
    pub ui: InstallUi,
}

impl Target {
    pub fn new(p: &Package, attempt: &Attempt) -> Self {
        Self {
            id: p.id.clone(),
            source: default_catalog_name(&p.source).unwrap_or(&p.source).into(),
            version: p.available.trim().into(),
            ui: attempt.ui,
        }
    }

    pub fn package(&self) -> Package {
        Package {
            name: String::new(),
            id: self.id.clone(),
            source: self.source.clone(),
            installed: String::new(),
            available: self.version.clone(),
        }
    }

    /// Only the two built-in catalogs are eligible for administrator batches.
    pub fn validate(&self) -> Result<(), BoxError> {
        upgrade_arguments_for(&self.package(), self.ui, false)?;
        if default_catalog_name(&self.source) != Some(self.source.as_str()) {
            return Err("관리자 권한 일괄 업데이트는 기본 winget 및 Microsoft Store 원본만 지원합니다.".into());
        }
        if self.version.encode_utf16().count() > 300
            || self.version != self.version.trim()
            || self.version.starts_with('-')
            || self.version.chars().any(char::is_control)
            || self.version.contains("...")
            || self.id.contains(['"', '\\', '/'])
        {
            return Err("관리자 권한 업데이트의 패키지 정보가 올바르지 않습니다.".into());
        }
        Ok(())
    }

    /// Uses live winget data in the calling context. The broker runs this again
    /// under its own token before building an upgrade command.
    pub fn verify(&self, mut run: impl FnMut(&[String]) -> Result<CommandResult, BoxError>) -> Result<VerifiedTarget<'_>, BoxError> {
        self.validate()?;
        let source = run(&winget::source_export_arguments(&self.source))?;
        if !winget::is_default_catalog(&self.source, &source) {
            return Err("기본 원본의 식별 정보 또는 신뢰 설정을 확인하지 못했습니다.".into());
        }
        let package = self.package();
        let mut list = winget::list_arguments(&package);
        list.push("--upgrade-available".into());
        let mut machine = list.clone();
        machine.extend(["--scope".into(), "machine".into()]);
        let installed = run(&machine)?;
        let Some((before, available)) = installed_upgrade(&package, &installed) else {
            let user = run(&list)?;
            return Err(if installed_upgrade(&package, &user).is_some() {
                "모든 사용자용 설치를 확인하지 못했습니다. 사용자 범위 앱은 일반 권한으로 업데이트하세요."
            } else {
                "이 ID의 설치와 사용 가능한 업데이트를 확인하지 못했습니다. 목록을 새로 조회하세요."
            }.into());
        };
        if available != self.version {
            return Err("요청한 버전이 현재 원본의 업데이트 버전과 다릅니다. 목록을 새로 조회하세요.".into());
        }
        if !crate::version::strictly_newer(&available, &before) {
            return Err("현재 설치 버전보다 새 버전인지 확인하지 못했습니다.".into());
        }
        let mut show: Vec<_> = ["show", "--id", &self.id, "--exact", "--source", &self.source, "--scope", "machine", "--disable-interactivity"]
            .into_iter().map(str::to_owned).collect();
        if self.source == "winget" {
            show.extend(["--version".into(), self.version.clone()]);
        }
        let shown = run(&show)?;
        let installer = (shown.exit_code == 0).then(|| winget::installer_type(&shown.output)).flatten()
            .filter(|kind| matches!(kind.as_str(), "exe" | "inno" | "nullsoft" | "burn" | "msi" | "wix" | "msix" | "appx" | "zip" | "portable" | "msstore"))
            .ok_or("모든 사용자용 업데이트에 사용할 설치 관리자 유형을 확인하지 못했습니다.")?;
        Ok(VerifiedTarget { target: self, installer })
    }
}

fn installed_upgrade(package: &Package, result: &CommandResult) -> Option<(String, String)> {
    if result.exit_code != 0 {
        return None;
    }
    // With an explicit source, winget can omit the Source column.
    let (rows, _) = crate::table::parse(&result.output, 4);
    let mut matches = rows.into_iter().filter(|row| {
        crate::table::same_name(&row[1], &package.id)
            && row.get(4).is_none_or(|source| crate::table::same_name(source, &package.source))
    });
    let row = matches.next()?;
    matches.next().is_none().then(|| (row[2].clone(), row[3].clone()))
}

pub struct VerifiedTarget<'a> {
    target: &'a Target,
    installer: String,
}

impl VerifiedTarget<'_> {
    pub fn installer(&self) -> &str {
        &self.installer
    }

    pub fn arguments(&self) -> Result<Vec<String>, IncompletePackage> {
        let target = self.target;
        let winget_source = target.source == "winget";
        let mut args = upgrade_arguments_for(&target.package(), target.ui, winget_source && winget::is_msi(&self.installer))?;
        args.extend(["--scope".into(), "machine".into(), "--skip-dependencies".into()]);
        if winget_source {
            args.extend(["--installer-type".into(), self.installer.clone()]);
        }
        Ok(args)
    }
}

/// Filters the selected rows before the UI builds its confirmation screen.
/// Plain items have no elevation target and retain their place in the list.
pub fn review_rejections(selection: &[(usize, Option<Target>)], mut check: impl FnMut(&Target) -> Result<(), BoxError>) -> Vec<(usize, String)> {
    selection.iter().filter_map(|(row, target)| {
        let target = target.as_ref()?;
        check(target).err().map(|error| (*row, error.to_string()))
    }).collect()
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan<T> {
    batch_id: String,
    targets: T,
}

pub fn lower_hex(value: &str, len: usize) -> bool {
    value.len() == len && value.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn validate(batch_id: &str, targets: &[Target]) -> Result<(), BoxError> {
    if !lower_hex(batch_id, 32) || targets.is_empty() || targets.len() > MAX_TARGETS {
        return Err("관리자 권한 업데이트 목록이 올바르지 않습니다.".into());
    }
    let mut seen = HashSet::new();
    for target in targets {
        target.validate()?;
        let id = target.id.chars().flat_map(char::to_uppercase).collect::<String>();
        if !seen.insert((target.source.as_str(), id)) {
            return Err("관리자 권한 업데이트 목록에 중복 항목이 있습니다.".into());
        }
    }
    Ok(())
}

pub fn encode(batch_id: &str, targets: &[Target]) -> Result<Vec<u8>, BoxError> {
    validate(batch_id, targets)?;
    let bytes = serde_json::to_vec(&Plan { batch_id: batch_id.into(), targets })?;
    if bytes.len() > MAX_PLAN_BYTES {
        return Err("관리자 권한 업데이트 목록이 너무 큽니다.".into());
    }
    Ok(bytes)
}

/// The platform supplies SHA-256 so the Windows broker also works without HTTPS support.
pub fn approve(
    bytes: &[u8],
    batch_id: &str,
    expected_digest: &[u8; 32],
    sha256: impl FnOnce(&[u8]) -> Result<[u8; 32], BoxError>,
) -> Result<Vec<Target>, BoxError> {
    if bytes.len() > MAX_PLAN_BYTES || &sha256(bytes)? != expected_digest {
        return Err("Windows 승인 요청과 업데이트 목록이 일치하지 않습니다.".into());
    }
    let plan: Plan<Vec<Target>> = serde_json::from_slice(bytes)?;
    if plan.batch_id != batch_id {
        return Err("Windows 승인 요청과 업데이트 배치 ID가 일치하지 않습니다.".into());
    }
    validate(&plan.batch_id, &plan.targets)?;
    Ok(plan.targets)
}

#[cfg(all(test, feature = "net"))]
mod tests {
    use super::*;
    use crate::winget::is_default_catalog;

    const BATCH_ID: &str = "0123456789abcdef0123456789abcdef";

    fn sha256(bytes: &[u8]) -> Result<[u8; 32], BoxError> {
        Ok(ring::digest::digest(&ring::digest::SHA256, bytes).as_ref().try_into()?)
    }

    fn test_plan() -> Vec<u8> {
        let p = Package {
            name: "WSL".into(),
            id: "Microsoft.WSL".into(),
            source: "WinGet".into(),
            installed: "1.0".into(),
            available: " 2.0 ".into(),
        };
        encode(BATCH_ID, &[Target::new(&p, &Attempt::plain(InstallUi::Silent))]).unwrap()
    }

    const WINGET: &str = r#"{"Arg":"https://cdn.winget.microsoft.com/cache","Data":"Microsoft.Winget.Source_8wekyb3d8bbwe","Identifier":"Microsoft.Winget.Source_8wekyb3d8bbwe","Name":"winget","TrustLevel":["Trusted","StoreOrigin"],"Type":"Microsoft.PreIndexed.Package"}"#;
    const MSSTORE: &str = r#"{"Arg":"https://storeedgefd.dsx.mp.microsoft.com/v9.0","Data":"","Identifier":"StoreEdgeFD","Name":"msstore","TrustLevel":["Trusted"],"Type":"Microsoft.Rest"}"#;

    fn mock_result(args: &[String], machine: Option<(&str, &str)>, user: Option<(&str, &str)>, installer: &str) -> Result<CommandResult, BoxError> {
        let arg = |name| args.iter().position(|arg| arg == name).map(|index| args[index + 1].as_str());
        let output = match args[0].as_str() {
            "source" if arg("--name") == Some("winget") => WINGET.into(),
            "source" if arg("--name") == Some("msstore") => MSSTORE.into(),
            "list" => {
                assert!(args.iter().any(|arg| arg == "--exact"));
                assert!(args.iter().any(|arg| arg == "--upgrade-available"));
                let versions = if arg("--scope") == Some("machine") { machine } else { user };
                let Some((before, after)) = versions else {
                    return Ok(CommandResult { exit_code: 1, ..Default::default() });
                };
                format!("{:<15}{:<25}{:<12}{:<12}Source\n----------------------------------------------------------------------\n{:<15}{:<25}{:<12}{:<12}{}\n",
                    "Name", "Id", "Version", "Available", "Test App", arg("--id").unwrap(), before, after, arg("--source").unwrap())
            }
            "show" => {
                assert_eq!(arg("--scope"), Some("machine"));
                if arg("--source") == Some("msstore") {
                    assert_eq!(arg("--version"), None);
                }
                format!("Installer Type: {installer}")
            }
            _ => panic!("unexpected command {args:?}"),
        };
        Ok(CommandResult { output, ..Default::default() })
    }

    fn target(id: &str, source: &str) -> Target {
        let p = Package { id: id.into(), source: source.into(), available: "2.0".into(), ..Default::default() };
        Target::new(&p, &Attempt { machine_wide: true, ..Attempt::plain(InstallUi::Interactive) })
    }

    #[test]
    fn approved_targets_bind_batch_id_and_digest() {
        let bytes = test_plan();
        let digest = sha256(&bytes).unwrap();
        let approved = approve(&bytes, BATCH_ID, &digest, sha256).unwrap();
        assert_eq!(approved[0].package().available, "2.0");
        assert_eq!(approved[0].package().source, "winget");

        let mut changed = bytes.clone();
        let version = changed.windows(3).position(|part| part == b"2.0").unwrap();
        changed[version] = b'3';
        assert!(approve(&changed, BATCH_ID, &digest, sha256).is_err());
        assert!(approve(&bytes, "0123456789abcdef0123456789abcdee", &digest, sha256).is_err());
    }

    #[test]
    fn microsoft_store_uses_the_unpinned_single_update_arguments() {
        let target = target("9N0DX20HK701", "MSStore");
        let bytes = encode(BATCH_ID, &[target]).unwrap();
        let approved = approve(&bytes, BATCH_ID, &sha256(&bytes).unwrap(), sha256).unwrap();
        let target = &approved[0];
        assert_eq!(target.package().source, "msstore");
        let verified = target.verify(|args| mock_result(args, Some(("1.0", "2.0")), None, "msstore")).unwrap();
        let mut expected = upgrade_arguments_for(&target.package(), InstallUi::Interactive, false).unwrap();
        expected.extend(["--scope", "machine", "--skip-dependencies"].map(str::to_owned));
        assert_eq!(verified.arguments().unwrap(), expected);
    }

    #[test]
    fn custom_sources_are_ineligible_even_with_a_builtin_display_name() {
        let target = target("Vendor.App", "private");
        assert!(target.validate().unwrap_err().to_string().contains("기본 winget 및 Microsoft Store"));
        assert!(target.verify(|_| panic!("custom source queried")).is_err());
        assert!(encode(BATCH_ID, &[target]).is_err());

        let mut source = CommandResult { output: MSSTORE.into(), ..Default::default() };
        assert!(is_default_catalog("msstore", &source));
        assert!(!is_default_catalog("winget", &source));
        source.output = source.output.replace("storeedgefd.dsx.mp.microsoft.com", "example.com");
        assert!(!is_default_catalog("msstore", &source));
    }

    #[test]
    fn verified_upgrade_requires_an_installed_machine_target_and_current_newer_version() {
        let target = target("Vendor.App", "winget");
        for (machine, user, expected) in [
            (None, None, "이 ID의 설치와 사용 가능한 업데이트"),
            (None, Some(("1.0", "2.0")), "사용자 범위"),
            (Some(("3.0", "2.0")), None, "현재 설치 버전보다 새 버전"),
            (Some(("2.0.0", "2.0")), None, "현재 설치 버전보다 새 버전"),
            (Some(("1.0", "3.0")), None, "현재 원본의 업데이트 버전과 다릅니다"),
        ] {
            let error = target.verify(|args| mock_result(args, machine, user, "msi")).err().unwrap();
            assert!(error.to_string().contains(expected), "{error}");
        }
        assert!(target.verify(|args| mock_result(args, Some(("1.0", "2.0")), None, "unknown")).is_err());

        let verified = target.verify(|args| mock_result(args, Some(("1.0", "2.0")), None, "msi")).unwrap();
        let args = verified.arguments().unwrap();
        for pair in [["--scope", "machine"], ["--version", "2.0"], ["--installer-type", "msi"], ["--custom", "ALLUSERS=1"]] {
            assert!(args.windows(2).any(|w| w == pair));
        }
        assert!(args.iter().any(|arg| arg == "--skip-dependencies"));
    }

    #[test]
    fn scoped_korean_list_can_omit_the_source_column() {
        let package = Package { id: "Google.PlayGames".into(), source: "winget".into(), ..Default::default() };
        let result = CommandResult {
            output: "이름              장치 ID          버전        사용 가능\n-----------------------------------------------------------\nGoogle Play Games Google.PlayGames 26.11.949.1 159.0.8140.0\n1 업그레이드를 사용할 수 있습니다.\n".into(),
            ..Default::default()
        };
        assert_eq!(installed_upgrade(&package, &result), Some(("26.11.949.1".into(), "159.0.8140.0".into())));
    }

    #[test]
    fn mixed_review_excludes_ineligible_elevation_rows_before_confirmation() {
        let selection = [
            (0, None),
            (1, Some(target("Vendor.User", "winget"))),
            (2, Some(target("Vendor.Machine", "winget"))),
            (3, Some(target("Vendor.Custom", "custom"))),
            (4, None),
        ];
        let rejected = review_rejections(&selection, |target| {
            let machine = (target.package().id == "Vendor.Machine").then_some(("1.0", "2.0"));
            target.verify(|args| mock_result(args, machine, Some(("1.0", "2.0")), "msi")).map(|_| ())
        });
        assert_eq!(rejected.iter().map(|(row, _)| *row).collect::<Vec<_>>(), [1, 3]);
        assert!(rejected[0].1.contains("사용자 범위"));
        assert!(rejected[1].1.contains("기본 winget 및 Microsoft Store"));
    }

    #[test]
    fn valid_digest_does_not_authorize_invalid_input() {
        let original: serde_json::Value = serde_json::from_slice(&test_plan()).unwrap();
        for (key, value) in [
            ("id", "-another-switch"),
            ("source", "private"),
            ("source", "winget\ncustom"),
            ("version", "--override"),
            ("version", "2.0\0"),
            ("version", "2.0 "),
            ("ui", "unrecognized"),
            ("custom", "arbitrary arguments"),
            ("machine_wide", "true"),
        ] {
            let mut plan = original.clone();
            plan["targets"][0][key] = value.into();
            let bytes = serde_json::to_vec(&plan).unwrap();
            assert!(approve(&bytes, BATCH_ID, &sha256(&bytes).unwrap(), sha256).is_err(), "{key}: {value:?}");
        }
        let mut duplicate = original.clone();
        let mut other_case = original["targets"][0].clone();
        other_case["id"] = "microsoft.wsl".into();
        duplicate["targets"].as_array_mut().unwrap().push(other_case);
        let bytes = serde_json::to_vec(&duplicate).unwrap();
        assert!(approve(&bytes, BATCH_ID, &sha256(&bytes).unwrap(), sha256).is_err());

        let too_large = vec![0; MAX_PLAN_BYTES + 1];
        assert!(approve(&too_large, BATCH_ID, &[0; 32], |_| panic!("oversized plan hashed")).is_err());
    }
}
