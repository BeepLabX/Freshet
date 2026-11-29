//! Expected download size from the installer URL winget shows, read with a
//! HEAD request only. Port of `DownloadMetadata`: same URL and address rules,
//! same notes, same 12-hour cache file.

use std::collections::HashMap;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use chrono::{DateTime, FixedOffset, Local, Utc};
use regex::Regex;
use serde::{Deserialize, Serialize};
use url::{Host, Url};

use crate::engine::Commands;
use crate::model::{Package, dotnet_time};
use crate::table;
use crate::winget::{hex, show_arguments};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SizeEstimate {
    pub bytes: Option<u64>,
    pub note: String,
}

impl SizeEstimate {
    fn unknown(note: impl Into<String>) -> Self {
        Self { bytes: None, note: note.into() }
    }
}

/// The user or the app gave up waiting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cancelled;

/// What a HEAD request told us, before any policy is applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadResponse {
    pub status: u16,
    pub location: Option<String>,
    pub content_type: Option<String>,
    pub content_length: Option<u64>,
}

/// The network boundary, faked in tests. `head` must never read a body and
/// must only connect to addresses `is_public_address` accepts.
pub trait Head {
    fn head(&self, url: &Url, timeout: Duration) -> Result<HeadResponse, String>;
}

pub fn is_public_address(address: IpAddr) -> bool {
    let address = match address {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(IpAddr::V6(v6)),
        v4 => v4,
    };
    match address {
        IpAddr::V4(v4) => {
            let b = v4.octets();
            !matches!(b[0], 0 | 10 | 127)
                && b[0] < 224
                && !(b[0] == 169 && b[1] == 254)
                && !(b[0] == 172 && (16..=31).contains(&b[1]))
                && !(b[0] == 192 && b[1] == 168)
                && !(b[0] == 100 && (64..=127).contains(&b[1]))
                && !(b[0] == 198 && matches!(b[1], 18 | 19))
        }
        // Global unicast only (2000::/3); excludes loopback, link-local, site-local and multicast.
        IpAddr::V6(v6) => v6.octets()[0] & 0xE0 == 0x20,
    }
}

pub fn is_safe_url(url: &Url) -> bool {
    if url.scheme() != "https" || url.port_or_known_default() != Some(443) || !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    match url.host() {
        Some(Host::Domain(d)) => {
            let d = d.trim_end_matches('.').to_ascii_lowercase();
            !d.is_empty() && d != "localhost" && !d.ends_with(".local")
        }
        Some(Host::Ipv4(a)) => is_public_address(IpAddr::V4(a)),
        Some(Host::Ipv6(a)) => is_public_address(IpAddr::V6(a)),
        None => false,
    }
}

static INSTALLER_URL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?im)^[ \t]*(?:Installer[ \t]+Url|설치[ \t]*관리자[ \t]*URL)[ \t]*:[ \t]*(https?://\S+)[ \t]*\r?$").unwrap()
});

/// Only the labelled installer field, never a homepage or release-note URL.
pub fn parse_installer_url(text: &str) -> Option<Url> {
    let cleaned = table::clean(text);
    let found = INSTALLER_URL.captures(&cleaned)?;
    Url::parse(found[1].trim()).ok()
}

/// HEAD only, at most six hops and fifteen seconds; a redirect is checked
/// before it is followed.
pub fn probe(head: &dyn Head, mut url: Url, cancel: &AtomicBool) -> Result<SizeEstimate, ProbeError> {
    let deadline = Instant::now() + Duration::from_secs(15);
    for _ in 0..6 {
        if cancel.load(Ordering::Relaxed) {
            return Err(ProbeError::Cancelled);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(ProbeError::Failed("응답 시간이 초과되었습니다.".into()));
        }
        if !is_safe_url(&url) {
            return Ok(SizeEstimate::unknown("용량 조회는 공개 HTTPS 배포 서버만 지원합니다."));
        }
        let response = head.head(&url, left).map_err(ProbeError::Failed)?;
        if matches!(response.status, 301 | 302 | 303 | 307 | 308) {
            let Some(location) = response.location else {
                return Ok(SizeEstimate::unknown("다운로드 서버가 이동 주소를 제공하지 않았습니다."));
            };
            url = url.join(&location).map_err(|e| ProbeError::Failed(e.to_string()))?;
            continue;
        }
        if !(200..300).contains(&response.status) {
            return Ok(SizeEstimate::unknown(format!("서버에서 용량 조회를 지원하지 않습니다 (HTTP {}).", response.status)));
        }
        let media = response.content_type.as_deref().map(|t| t.split(';').next().unwrap_or("").trim().to_ascii_lowercase());
        if media.as_deref().is_some_and(|m| m.starts_with("text/") || m.contains("json")) {
            return Ok(SizeEstimate::unknown("설치 파일 대신 안내 페이지가 반환되어 용량을 표시하지 않습니다."));
        }
        return Ok(match response.content_length {
            Some(length) => SizeEstimate { bytes: Some(length), note: "HEAD 응답의 설치 파일 용량입니다. 실제 설치 파일 선택에 따라 달라질 수 있으며 추가 다운로드·의존 패키지는 포함하지 않습니다.".into() },
            None => SizeEstimate::unknown("서버가 설치 파일 크기를 제공하지 않았습니다. 파일 본문은 다운로드하지 않았습니다."),
        });
    }
    Ok(SizeEstimate::unknown("다운로드 서버의 이동 횟수가 너무 많아 용량을 확인하지 못했습니다."))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeError {
    Cancelled,
    Failed(String),
}

/// One cached size, in the same file and shape 1.x writes.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct CachedSize {
    key: String,
    bytes: i64,
    #[serde(with = "dotnet_time")]
    checked_at: DateTime<FixedOffset>,
}

const FRESH: chrono::TimeDelta = chrono::TimeDelta::hours(12);

pub struct DownloadMetadata {
    cache_path: Option<PathBuf>,
    /// Keyed by the lower-cased key; 1.x compares keys ignoring case.
    cache: Mutex<HashMap<String, CachedSize>>,
    /// Machine context that also decides which installer winget picks
    /// (architecture, UI language, OS version).
    context: String,
}

impl DownloadMetadata {
    pub fn new(root: Option<PathBuf>, context: impl Into<String>) -> Self {
        let cache_path = root.map(|r| r.join("download-size-cache-v1.json"));
        let mut cache = HashMap::new();
        if let Some(path) = &cache_path
            && std::fs::metadata(path).is_ok_and(|m| m.len() <= 512_000)
            && let Ok(text) = std::fs::read_to_string(path)
            && let Ok(entries) = serde_json::from_str::<Vec<CachedSize>>(text.trim_start_matches('\u{FEFF}'))
        {
            let now = Utc::now().fixed_offset();
            for c in entries {
                if !c.key.trim().is_empty() && c.bytes >= 0 && c.checked_at > now - FRESH && c.checked_at <= now + chrono::TimeDelta::minutes(5) {
                    cache.insert(c.key.to_lowercase(), c);
                }
            }
        }
        Self { cache_path, cache: Mutex::new(cache), context: context.into() }
    }

    fn key(&self, p: &Package) -> String {
        [p.source.as_str(), &p.id, &p.installed, &p.available, &self.context].join("|")
    }

    pub fn estimate(&self, commands: &dyn Commands, head: &dyn Head, p: &Package, cancel: &AtomicBool) -> Result<SizeEstimate, Cancelled> {
        if cancel.load(Ordering::Relaxed) {
            return Err(Cancelled);
        }
        let key = self.key(p);
        if let Some(found) = self.cache.lock().unwrap().get(&key.to_lowercase())
            && found.checked_at > Utc::now().fixed_offset() - FRESH
        {
            let when = found.checked_at.with_timezone(&Local).format("%m.%d %H:%M");
            return Ok(SizeEstimate { bytes: Some(found.bytes as u64), note: format!("HEAD로 확인한 설치 파일 용량 · {when} 조회 캐시. 추가 다운로드와 의존 패키지는 별도입니다.") });
        }
        if !table::is_identifier(&p.id) || !table::is_identifier(&p.source) || p.available.trim().is_empty() {
            return Ok(SizeEstimate::unknown("패키지 정보가 불완전합니다."));
        }
        let failed = |e: &dyn std::fmt::Display| SizeEstimate::unknown(format!("용량을 확인하지 못했습니다. 서버·네트워크 상태에 따라 달라집니다. {e}"));
        let shown = match commands.run(&show_arguments(p), &mut |_| {}, Duration::from_secs(50), cancel) {
            Ok(r) => r,
            Err(_) if cancel.load(Ordering::Relaxed) => return Err(Cancelled),
            Err(e) => return Ok(failed(&e)),
        };
        if shown.exit_code != 0 {
            return Ok(SizeEstimate::unknown(format!("설치 파일 정보 조회 실패 ({}). 업데이트 자체는 시도할 수 있습니다.", hex(shown.exit_code))));
        }
        let Some(url) = parse_installer_url(&shown.output) else {
            return Ok(SizeEstimate::unknown("winget이 설치 파일 URL을 제공하지 않았습니다. Store 앱 또는 별도 설치 방식일 수 있습니다."));
        };
        let estimate = match probe(head, url, cancel) {
            Ok(e) => e,
            Err(ProbeError::Cancelled) => return Err(Cancelled),
            Err(ProbeError::Failed(e)) => return Ok(failed(&e)),
        };
        if let Some(size) = estimate.bytes {
            let mut cache = self.cache.lock().unwrap();
            cache.insert(key.to_lowercase(), CachedSize { key, bytes: size as i64, checked_at: Utc::now().fixed_offset() });
            if let Some(path) = &self.cache_path {
                let mut entries: Vec<&CachedSize> = cache.values().collect();
                entries.sort_by_key(|e| std::cmp::Reverse(e.checked_at));
                entries.truncate(256);
                let _ = crate::storage::atomic_write(path, &serde_json::to_string(&entries).expect("cache serializes"));
            }
        }
        Ok(estimate)
    }
}
