//! Apps Freshet advises against updating through winget. The list lives in
//! `data/known-issues.json`: a copy is built in, and Freshet fetches the
//! current file from the repository at start, so an entry added or removed
//! there takes effect without a release. Two kinds:
//!
//! - `issues`: updating through winget is known to break the app right now.
//!   Freshet hides each one once, the first time a scan lists it, and shows
//!   why in the hidden list. The user can still unhide it.
//! - `self_updating` / `not_self_updating`: corrections to the automatic
//!   detection of apps that update themselves (see [`crate::self_updaters`]).
//!   What happens to those follows the user's setting.
//!
//! The file can only hide apps and show notes; it never installs or runs
//! anything, so it is not signed. Bad entries are dropped, not the whole file.

use serde::Deserialize;

use crate::model::Package;
use crate::table::same_name;

/// The built-in copy, used until a fetched or cached list replaces it.
pub const BUNDLED: &str = include_str!("../../../data/known-issues.json");
/// The current list on the default branch.
pub const REMOTE_URL: &str = "https://raw.githubusercontent.com/BeepLabX/Freshet/main/data/known-issues.json";
/// Name of the cached copy in Freshet's data folder.
pub const CACHE_FILE: &str = "known-issues.json";
/// Anything larger is not a list Freshet wrote.
pub const MAX_BYTES: u64 = 256 * 1024;
/// The file format this build reads. A newer format is ignored, not misread.
const FORMAT: u64 = 1;
const MAX_NOTE: usize = 600;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownIssue {
    pub id: String,
    pub source: String,
    /// Shown on the note icon in the hidden list.
    pub note: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KnownIssues {
    /// `YYYY-MM-DD` from the file; the newer of the built-in and cached copies wins.
    pub updated: String,
    pub issues: Vec<KnownIssue>,
    /// `source/id` keys the detection misses.
    pub self_updating: Vec<String>,
    /// `source/id` keys the detection wrongly flags.
    pub not_self_updating: Vec<String>,
}

#[derive(Deserialize)]
struct Raw {
    format: u64,
    #[serde(default)]
    updated: Option<serde_json::Value>,
    #[serde(default)]
    issues: Option<Vec<serde_json::Value>>,
    #[serde(default)]
    self_updating: Option<Vec<serde_json::Value>>,
    #[serde(default)]
    not_self_updating: Option<Vec<serde_json::Value>>,
}

#[derive(Deserialize)]
struct RawIssue {
    id: String,
    #[serde(default = "winget")]
    source: String,
    note: String,
}

fn winget() -> String {
    "winget".into()
}

fn plain(text: &str, max: usize) -> String {
    text.chars().filter(|c| !c.is_control() || *c == '\n').take(max).collect::<String>().trim().to_string()
}

fn keys(values: Option<Vec<serde_json::Value>>) -> Vec<String> {
    values
        .unwrap_or_default()
        .into_iter()
        .filter_map(|v| v.as_str().map(|s| plain(s, 200)))
        .filter(|k| k.split_once('/').is_some_and(|(s, id)| !s.is_empty() && !id.is_empty()))
        .collect()
}

impl KnownIssues {
    /// `None` for anything that isn't a list in a format this build reads.
    pub fn parse(text: &str) -> Option<Self> {
        if text.len() as u64 > MAX_BYTES {
            return None;
        }
        let raw: Raw = serde_json::from_str(text).ok()?;
        if raw.format != FORMAT {
            return None;
        }
        let issues = raw
            .issues
            .unwrap_or_default()
            .into_iter()
            .filter_map(|v| serde_json::from_value::<RawIssue>(v).ok())
            .map(|r| KnownIssue { id: plain(&r.id, 200), source: plain(&r.source, 40), note: plain(&r.note, MAX_NOTE) })
            .filter(|k| !k.id.is_empty() && !k.source.is_empty() && !k.note.is_empty())
            .collect();
        let updated = raw.updated.as_ref().and_then(|v| v.as_str()).map(|s| plain(s, 10)).filter(|s| s.len() == 10 && s.bytes().all(|b| b.is_ascii_digit() || b == b'-')).unwrap_or_default();
        Some(Self { updated, issues, self_updating: keys(raw.self_updating), not_self_updating: keys(raw.not_self_updating) })
    }

    pub fn bundled() -> Self {
        Self::parse(BUNDLED).expect("the built-in known-issues list parses")
    }

    /// The list to start with: the cached copy, unless the built-in one is newer.
    pub fn starting(cached: Option<&str>) -> Self {
        let bundled = Self::bundled();
        match cached.and_then(Self::parse) {
            Some(c) if c.updated >= bundled.updated => c,
            _ => bundled,
        }
    }

    pub fn find(&self, id: &str, source: &str) -> Option<&KnownIssue> {
        self.issues.iter().find(|k| same_name(&k.id, id) && same_name(&k.source, source))
    }

    pub fn for_package(&self, p: &Package) -> Option<&KnownIssue> {
        self.find(&p.id, &p.source)
    }

    /// Whether `p` updates itself: the detection's answer, corrected by the list.
    pub fn self_updating(&self, p: &Package, detected: bool) -> bool {
        let key = p.hold_key();
        let listed = |keys: &[String]| keys.iter().any(|k| same_name(k, &key));
        if listed(&self.not_self_updating) {
            false
        } else {
            detected || listed(&self.self_updating)
        }
    }
}
