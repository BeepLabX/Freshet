//! Data shared with the 1.x app. JSON field names and shapes match what the C#
//! version writes, so both versions can read each other's files.

use chrono::{DateTime, FixedOffset, Local, SecondsFormat};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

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
            _ => "실행 중",
        }
    }

    pub fn tone(&self) -> Tone {
        match self.outcome.as_str() {
            "success" => Tone::Success,
            "failed" => Tone::Danger,
            "running" => Tone::Accent,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Preferences {
    pub reduce_motion: bool,
    pub silent_install: bool,
    pub scan_on_launch: bool,
    pub last_scan: String,
    pub excluded_ids: Vec<String>,
    pub hidden_packages: Vec<HiddenPackage>,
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
        })
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("preferences serialize")
    }
}
