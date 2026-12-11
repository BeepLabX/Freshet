//! Data shared with the 1.x app. JSON field names and shapes match what the C#
//! version writes, so both versions can read each other's files.

use chrono::{DateTime, FixedOffset, Local, SecondsFormat};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::known_issues::KnownIssues;
use crate::table::same_name;

/// One row of `winget upgrade`. Runtime only; never written to disk.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Package {
    pub name: String,
    pub id: String,
    pub installed: String,
    pub available: String,
    pub source: String,
}

impl Package {
    /// The "source/id" key 1.x uses for held packages.
    pub fn hold_key(&self) -> String {
        format!("{}/{}", self.source, self.id)
    }
}

/// Seven fractional digits and an offset, like .NET's round-trip ("O") format.
pub mod dotnet_time {
    use super::*;

    pub fn format(t: &DateTime<FixedOffset>) -> String {
        let base = t.to_rfc3339_opts(SecondsFormat::Secs, false);
        let (date_time, offset) = base.split_at(19);
        format!("{date_time}.{:07}{offset}", t.timestamp_subsec_nanos() / 100)
    }

    pub fn serialize<S: Serializer>(t: &DateTime<FixedOffset>, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&format(t))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<DateTime<FixedOffset>, D::Error> {
        let text = String::deserialize(d)?;
        DateTime::parse_from_rfc3339(&text).map_err(serde::de::Error::custom)
    }

    pub mod option {
        use super::*;

        pub fn serialize<S: Serializer>(t: &Option<DateTime<FixedOffset>>, s: S) -> Result<S::Ok, S::Error> {
            match t {
                Some(t) => super::serialize(t, s),
                None => s.serialize_none(),
            }
        }

        pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<DateTime<FixedOffset>>, D::Error> {
            Option::<String>::deserialize(d)?
                .map(|text| DateTime::parse_from_rfc3339(&text).map_err(serde::de::Error::custom))
                .transpose()
        }
    }
}

pub fn now() -> DateTime<FixedOffset> {
    Local::now().fixed_offset()
}

pub fn computer_name() -> String {
    std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_default()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Success,
    Danger,
    Accent,
    Warning,
    /// Neutral status text, such as a held package.
    Muted,
}

/// One update attempt, stored as history/<RecordId>.json.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct HistoryEntry {
    #[serde(default = "new_record_id")]
    pub record_id: String,
    #[serde(with = "dotnet_time", default = "now")]
    pub started: DateTime<FixedOffset>,
    #[serde(with = "dotnet_time::option", default)]
    pub finished: Option<DateTime<FixedOffset>>,
    #[serde(default = "computer_name")]
    pub computer: String,
    #[serde(default, deserialize_with = "null_as_empty")]
    pub name: String,
    #[serde(default, deserialize_with = "null_as_empty")]
    pub id: String,
    #[serde(default, deserialize_with = "null_as_empty")]
    pub source: String,
    #[serde(default, deserialize_with = "null_as_empty")]
    pub before: String,
    #[serde(default, deserialize_with = "null_as_empty")]
    pub target: String,
    #[serde(default, deserialize_with = "null_as_empty")]
    pub after: String,
    #[serde(default = "running")]
    pub outcome: String,
    #[serde(default)]
    pub exit_code: Option<i32>,
    #[serde(default, deserialize_with = "null_as_empty")]
    pub log_file: String,
    #[serde(default, deserialize_with = "null_as_empty")]
    pub detail: String,
    // 2.0 additions, written only when set.
    /// Ran with administrator rights.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub elevated: bool,
    /// The failed or cancelled attempt this one retries.
    #[serde(default, deserialize_with = "null_as_empty", skip_serializing_if = "String::is_empty")]
    pub retry_of: String,
}

/// 1.x can write null strings; read them as empty.
fn null_as_empty<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(d)?.unwrap_or_default())
}

fn new_record_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

fn running() -> String {
    "running".into()
}

impl Default for HistoryEntry {
    fn default() -> Self {
        Self {
            record_id: new_record_id(),
            started: now(),
            finished: None,
            computer: computer_name(),
            name: String::new(),
            id: String::new(),
            source: String::new(),
            before: String::new(),
            target: String::new(),
            after: String::new(),
            outcome: running(),
            exit_code: None,
            log_file: String::new(),
            detail: String::new(),
            elevated: false,
            retry_of: String::new(),
        }
    }
}

impl HistoryEntry {
    pub fn for_package(p: &Package) -> Self {
        Self { name: p.name.clone(), id: p.id.clone(), source: p.source.clone(), before: p.installed.clone(), target: p.available.clone(), ..Default::default() }
    }

    pub fn when(&self) -> String {
        self.started.with_timezone(&Local).format("%Y.%m.%d  %H:%M").to_string()
    }

    pub fn version_change(&self) -> String {
        let after = if self.after.trim().is_empty() { format!("{} (목표)", self.target) } else { self.after.clone() };
        format!("{}  →  {after}", self.before)
    }

    pub fn outcome_text(&self) -> &'static str {
        match self.outcome.as_str() {
            "success" => "완료 · 버전 확인",
            "unverified" => "적용 확인 안 됨",
            "app-restart" => "앱 재시작 필요",
            "reboot" => "다시 시작 필요",
            "failed" => "실패",
            "interrupted" => "중단 · 확인 필요",
            "cancelled" => "취소됨",
            _ => "실행 중",
        }
    }

    /// For a failed update: why, in plain words, and what to do next.
    pub fn failure(&self) -> Option<crate::explain::Reason> {
        if self.outcome != "failed" {
            return None;
        }
        let mut reason = self.exit_code.and_then(crate::explain::exit_code).unwrap_or(crate::explain::Reason {
            short: "",
            next: "원본 로그에서 자세한 내용을 확인한 뒤 다시 시도하세요.",
        });
        if self.elevated && self.exit_code.is_some_and(crate::explain::may_need_admin) {
            reason.next = crate::explain::ELEVATED_STILL_FAILED;
        }
        Some(reason)
    }

    /// The result column: the outcome, with the reason when one is known.
    pub fn outcome_line(&self) -> String {
        let mut line = match self.failure() {
            Some(r) if !r.short.is_empty() => format!("{} · {}", self.outcome_text(), r.short),
            _ => self.outcome_text().into(),
        };
        if self.elevated {
            line.push_str(" · 관리자 권한");
        }
        line
    }

    /// A failure whose code says only an elevated install works.
    pub fn needed_admin(&self) -> bool {
        self.outcome == "failed" && self.exit_code.is_some_and(crate::explain::needs_admin)
    }

    pub fn tone(&self) -> Tone {
        match self.outcome.as_str() {
            "success" => Tone::Success,
            "failed" => Tone::Danger,
            "running" => Tone::Accent,
            "cancelled" => Tone::Muted,
            _ => Tone::Warning,
        }
    }

    /// JSON as 1.x writes it, including its read-only display fields.
    pub fn to_json(&self) -> String {
        let mut value = serde_json::to_value(self).expect("history serializes");
        let map = value.as_object_mut().expect("object");
        map.insert("When".into(), self.when().into());
        map.insert("VersionChange".into(), self.version_change().into());
        map.insert("OutcomeText".into(), self.outcome_text().into());
        serde_json::to_string_pretty(&value).expect("history serializes")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct HiddenPackage {
    pub name: String,
    pub id: String,
    pub source: String,
}

impl HiddenPackage {
    pub fn matches(&self, p: &Package) -> bool {
        same_name(&self.id, &p.id) && same_name(&self.source, &p.source)
    }
}

/// What [`Preferences::auto_hide`] did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct AutoHidden {
    pub changed: bool,
    /// Names newly moved to the hidden list for a known issue.
    pub known: Vec<String>,
    /// Names newly moved there for updating themselves.
    pub self_updating: Vec<String>,
}

/// How an installer is asked to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InstallUi {
    /// `--silent`.
    Silent,
    /// No switch: the installer's own default.
    Default,
    /// `--interactive`: the installer shows its window and options.
    Interactive,
}

/// A version the user chose to skip. Newer versions show again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct SkippedVersion {
    /// `source/id`, as for holds.
    pub key: String,
    pub version: String,
}

/// An installer mode remembered for one app, over the global setting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct InstallChoice {
    pub key: String,
    /// "silent" or "interactive".
    pub mode: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Preferences {
    pub reduce_motion: bool,
    pub silent_install: bool,
    pub scan_on_launch: bool,
    pub last_scan: String,
    pub excluded_ids: Vec<String>,
    pub hidden_packages: Vec<HiddenPackage>,
    // 2.0 additions. 1.x ignores unknown fields when it reads the file.
    pub skipped_versions: Vec<SkippedVersion>,
    pub install_modes: Vec<InstallChoice>,
    /// Freshet's own updates include pre-releases.
    pub prerelease_updates: bool,
    /// `source/id` of apps that install only with administrator rights.
    pub admin_packages: Vec<String>,
    /// `source/id` of apps installed for all users that the user chose to
    /// update without administrator rights anyway.
    pub plain_packages: Vec<String>,
    /// "system" follows Windows; "light" or "dark" fixes the look.
    pub theme: String,
    /// `source/id` of apps hidden once for a known issue, so an app the user
    /// unhid stays visible.
    pub known_issues_hidden: Vec<String>,
    /// Apps that update themselves: "hide" moves each to the hidden list the
    /// first time a scan lists it; "keep" leaves them and marks them instead.
    pub self_updating_apps: String,
    /// `source/id` of apps hidden once for updating themselves, so an app the
    /// user unhid stays visible, and "keep" can bring the rest back.
    pub self_updating_hidden: Vec<String>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            reduce_motion: false,
            silent_install: true,
            scan_on_launch: true,
            last_scan: "아직 조회하지 않았습니다".into(),
            excluded_ids: Vec::new(),
            hidden_packages: Vec::new(),
            skipped_versions: Vec::new(),
            install_modes: Vec::new(),
            prerelease_updates: false,
            admin_packages: Vec::new(),
            plain_packages: Vec::new(),
            theme: "system".into(),
            known_issues_hidden: Vec::new(),
            self_updating_apps: "hide".into(),
            self_updating_hidden: Vec::new(),
        }
    }
}

/// preferences.json as read, before validation. Missing fields take defaults;
/// explicit nulls and blank identities are invalid, as in 1.x.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct RawPreferences {
    #[serde(default, deserialize_with = "present")]
    reduce_motion: Field<bool>,
    #[serde(default, deserialize_with = "present")]
    silent_install: Field<bool>,
    #[serde(default, deserialize_with = "present")]
    scan_on_launch: Field<bool>,
    #[serde(default, deserialize_with = "present")]
    last_scan: Field<String>,
    #[serde(default, deserialize_with = "present")]
    excluded_ids: Field<Vec<Option<String>>>,
    #[serde(default, deserialize_with = "present")]
    hidden_packages: Field<Vec<Option<RawHidden>>>,
    // Newer fields: a bad entry is dropped instead of failing the whole file,
    // so holds and hidden apps are never lost over them.
    #[serde(default)]
    skipped_versions: Option<Vec<serde_json::Value>>,
    #[serde(default)]
    install_modes: Option<Vec<serde_json::Value>>,
    #[serde(default)]
    prerelease_updates: Option<serde_json::Value>,
    #[serde(default)]
    admin_packages: Option<Vec<serde_json::Value>>,
    #[serde(default)]
    plain_packages: Option<Vec<serde_json::Value>>,
    #[serde(default)]
    theme: Option<serde_json::Value>,
    #[serde(default)]
    known_issues_hidden: Option<Vec<serde_json::Value>>,
    #[serde(default)]
    self_updating_apps: Option<serde_json::Value>,
    #[serde(default)]
    self_updating_hidden: Option<Vec<serde_json::Value>>,
}

fn lenient<T: serde::de::DeserializeOwned>(values: Option<Vec<serde_json::Value>>, valid: impl Fn(&T) -> bool) -> Vec<T> {
    values.unwrap_or_default().into_iter().filter_map(|v| serde_json::from_value(v).ok()).filter(|v| valid(v)).collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct RawHidden {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    source: Option<String>,
}

/// Distinguishes a missing field from an explicit `null`.
#[derive(Default)]
enum Field<T> {
    #[default]
    Missing,
    Null,
    Value(T),
}

fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Field<T>, D::Error> {
    Ok(match Option::<T>::deserialize(d)? {
        Some(v) => Field::Value(v),
        None => Field::Null,
    })
}

#[derive(Debug)]
pub struct InvalidPreferences(pub String);

impl std::fmt::Display for InvalidPreferences {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for InvalidPreferences {}

impl Preferences {
    pub fn parse(text: &str) -> Result<Self, InvalidPreferences> {
        let invalid = || InvalidPreferences("설정 파일에 유효하지 않은 값이 있습니다.".into());
        let raw: Option<RawPreferences> = serde_json::from_str(text).map_err(|e| InvalidPreferences(e.to_string()))?;
        let raw = raw.ok_or_else(|| InvalidPreferences("설정 값이 없습니다.".into()))?;
        let defaults = Preferences::default();
        fn take<T>(f: Field<T>, default: T) -> Result<T, InvalidPreferences> {
            match f {
                Field::Missing => Ok(default),
                Field::Null => Err(InvalidPreferences("설정 파일에 유효하지 않은 값이 있습니다.".into())),
                Field::Value(v) => Ok(v),
            }
        }
        let last_scan = take(raw.last_scan, defaults.last_scan)?;
        let excluded = match raw.excluded_ids {
            Field::Missing => Vec::new(),
            Field::Null => return Err(invalid()),
            Field::Value(v) => v.into_iter().map(|id| id.filter(|s| !s.trim().is_empty()).ok_or_else(invalid)).collect::<Result<_, _>>()?,
        };
        let hidden = match raw.hidden_packages {
            Field::Missing => Vec::new(),
            Field::Null => return Err(invalid()),
            Field::Value(v) => v
                .into_iter()
                .map(|h| {
                    let h = h.ok_or_else(invalid)?;
                    let filled = |s: Option<String>| s.filter(|s| !s.trim().is_empty()).ok_or_else(invalid);
                    Ok(HiddenPackage { name: filled(h.name)?, id: filled(h.id)?, source: filled(h.source)? })
                })
                .collect::<Result<_, _>>()?,
        };
        Ok(Preferences {
            reduce_motion: take(raw.reduce_motion, defaults.reduce_motion)?,
            silent_install: take(raw.silent_install, defaults.silent_install)?,
            scan_on_launch: take(raw.scan_on_launch, defaults.scan_on_launch)?,
            last_scan,
            excluded_ids: excluded,
            hidden_packages: hidden,
            skipped_versions: lenient(raw.skipped_versions, |v: &SkippedVersion| !v.key.trim().is_empty() && !v.version.trim().is_empty()),
            install_modes: lenient(raw.install_modes, |v: &InstallChoice| !v.key.trim().is_empty() && matches!(v.mode.as_str(), "silent" | "interactive")),
            prerelease_updates: raw.prerelease_updates.and_then(|v| v.as_bool()).unwrap_or(false),
            admin_packages: lenient(raw.admin_packages, |v: &String| !v.trim().is_empty()),
            plain_packages: lenient(raw.plain_packages, |v: &String| !v.trim().is_empty()),
            theme: raw.theme.as_ref().and_then(|v| v.as_str()).filter(|v| matches!(*v, "system" | "light" | "dark")).unwrap_or("system").into(),
            known_issues_hidden: lenient(raw.known_issues_hidden, |v: &String| !v.trim().is_empty()),
            self_updating_apps: raw.self_updating_apps.as_ref().and_then(|v| v.as_str()).filter(|v| matches!(*v, "hide" | "keep")).unwrap_or("hide").into(),
            self_updating_hidden: lenient(raw.self_updating_hidden, |v: &String| !v.trim().is_empty()),
        })
    }

    /// Hides apps Freshet advises against updating, each once: apps on the
    /// known-issues list always, apps that update themselves when the setting
    /// is "hide". An app the user unhid, or hid on their own, is left as it is.
    pub fn auto_hide(&mut self, packages: &[Package], known: &KnownIssues, self_updating: &dyn Fn(&Package) -> bool) -> AutoHidden {
        let mut done = AutoHidden::default();
        for p in packages {
            let key = p.hold_key();
            let marked = |keys: &[String]| keys.iter().any(|k| same_name(k, &key));
            let hidden = self.hidden_packages.iter().any(|h| h.matches(p));
            if known.for_package(p).is_some() {
                if marked(&self.known_issues_hidden) {
                    continue;
                }
                if !hidden {
                    self.hidden_packages.push(HiddenPackage { name: p.name.clone(), id: p.id.clone(), source: p.source.clone() });
                    done.known.push(p.name.clone());
                }
                self.known_issues_hidden.push(key);
                done.changed = true;
            } else if self.self_updating_apps == "hide" && self_updating(p) && !hidden && !marked(&self.self_updating_hidden) && !marked(&self.known_issues_hidden) {
                self.hidden_packages.push(HiddenPackage { name: p.name.clone(), id: p.id.clone(), source: p.source.clone() });
                self.self_updating_hidden.push(key);
                done.self_updating.push(p.name.clone());
                done.changed = true;
            }
        }
        done
    }

    /// Whether `h` is in the hidden list because Freshet found it updates itself.
    pub fn hidden_as_self_updating(&self, h: &HiddenPackage) -> bool {
        let key = format!("{}/{}", h.source, h.id);
        self.self_updating_hidden.iter().any(|k| same_name(k, &key))
    }

    /// Switches how apps that update themselves are handled. Switching to
    /// "keep" brings back the ones Freshet hid; switching to "hide" hides them
    /// at the next scan. Returns whether anything changed.
    pub fn set_self_updating_apps(&mut self, mode: &str) -> bool {
        if !matches!(mode, "hide" | "keep") || self.self_updating_apps == mode {
            return false;
        }
        self.self_updating_apps = mode.into();
        if mode == "keep" {
            let marks = std::mem::take(&mut self.self_updating_hidden);
            self.hidden_packages.retain(|h| {
                let key = format!("{}/{}", h.source, h.id);
                !marks.iter().any(|k| same_name(k, &key))
            });
        }
        true
    }

    /// The installer mode for `p`: its remembered choice, else the global setting.
    pub fn install_ui(&self, p: &Package) -> InstallUi {
        let key = p.hold_key();
        match self.install_modes.iter().find(|c| same_name(&c.key, &key)).map(|c| c.mode.as_str()) {
            Some("silent") => InstallUi::Silent,
            Some("interactive") => InstallUi::Interactive,
            _ if self.silent_install => InstallUi::Silent,
            _ => InstallUi::Default,
        }
    }

    /// The remembered choice for `p`, if any: "silent" or "interactive".
    pub fn install_choice(&self, p: &Package) -> Option<&str> {
        let key = p.hold_key();
        self.install_modes.iter().find(|c| same_name(&c.key, &key)).map(|c| c.mode.as_str())
    }

    /// `p` is remembered as installing only with administrator rights.
    pub fn needs_admin(&self, p: &Package) -> bool {
        let key = p.hold_key();
        self.admin_packages.iter().any(|k| same_name(k, &key))
    }

    /// Remembers or forgets that `p` needs administrator rights. Returns whether anything changed.
    pub fn set_needs_admin(&mut self, p: &Package, on: bool) -> bool {
        if self.needs_admin(p) == on {
            return false;
        }
        let key = p.hold_key();
        self.admin_packages.retain(|k| !same_name(k, &key));
        if on {
            self.admin_packages.push(key);
        }
        true
    }

    /// The user turned administrator rights off for an app installed for all users.
    pub fn prefers_plain(&self, p: &Package) -> bool {
        let key = p.hold_key();
        self.plain_packages.iter().any(|k| same_name(k, &key))
    }

    /// Whether `p` is updated with administrator rights: when remembered as
    /// needing them, or when it is installed for all users (`machine_wide`)
    /// and the user hasn't turned that off.
    pub fn runs_elevated(&self, p: &Package, machine_wide: bool) -> bool {
        self.needs_admin(p) || (machine_wide && !self.prefers_plain(p))
    }

    /// Turns administrator rights on or off for `p`, so that `runs_elevated`
    /// gives `on`. Returns whether anything changed.
    pub fn set_elevated(&mut self, p: &Package, machine_wide: bool, on: bool) -> bool {
        let before = (self.admin_packages.clone(), self.plain_packages.clone());
        let key = p.hold_key();
        self.plain_packages.retain(|k| !same_name(k, &key));
        if on {
            if !machine_wide {
                self.set_needs_admin(p, true);
            }
        } else {
            self.set_needs_admin(p, false);
            if machine_wide {
                self.plain_packages.push(key);
            }
        }
        (self.admin_packages.clone(), self.plain_packages.clone()) != before
    }

    pub fn is_skipped(&self, p: &Package) -> bool {
        let key = p.hold_key();
        self.skipped_versions.iter().any(|s| same_name(&s.key, &key) && s.version == p.available)
    }

    /// Drops skips that a scan shows are behind: the app now offers another version.
    pub fn prune_skips(&mut self, scanned: &[Package]) -> bool {
        let before = self.skipped_versions.len();
        self.skipped_versions.retain(|s| !scanned.iter().any(|p| same_name(&p.hold_key(), &s.key) && p.available != s.version));
        self.skipped_versions.len() != before
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("preferences serialize")
    }
}
