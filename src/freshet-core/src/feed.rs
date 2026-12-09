//! The self-update feed is trusted only with a valid Ed25519 signature from
//! Freshet's release key. The feed lists each package's SHA-256, which the
//! updater checks after download, so a valid signature covers the packages too.

use ring::signature::{ED25519, UnparsedPublicKey};

#[derive(Debug, PartialEq, Eq)]
pub enum FeedError {
    /// No release key in this build: self-update stays off.
    NoKey,
    /// The signature file is not 64 bytes of hex.
    Malformed,
    /// The feed was changed, or signed with another key.
    BadSignature,
}

impl std::fmt::Display for FeedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            FeedError::NoKey => "이 빌드에는 업데이트 서명 키가 없습니다.",
            FeedError::Malformed => "업데이트 목록의 서명 형식이 올바르지 않습니다.",
            FeedError::BadSignature => "업데이트 목록의 서명이 맞지 않아 사용하지 않았습니다.",
        })
    }
}

impl std::error::Error for FeedError {}

pub fn from_hex(text: &str) -> Option<Vec<u8>> {
    let text = text.trim();
    if !text.len().is_multiple_of(2) || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok()).collect()
}

pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Checks `signature` (hex) over the exact feed bytes with `public_key` (hex).
pub fn verify(feed: &[u8], signature: &str, public_key: Option<&str>) -> Result<(), FeedError> {
    let key = public_key.and_then(from_hex).filter(|k| k.len() == 32).ok_or(FeedError::NoKey)?;
    let sig = from_hex(signature).filter(|s| s.len() == 64).ok_or(FeedError::Malformed)?;
    UnparsedPublicKey::new(&ED25519, key).verify(feed, &sig).map_err(|_| FeedError::BadSignature)
}

/// From GitHub's release list (`/repos/{owner}/{repo}/releases`), the tag of
/// the newest published release, pre-releases included, that carries a signed
/// `feed_name` (e.g. `releases.win.json`). Drafts and releases without the
/// signed feed (1.x) are passed over. The tag is used only as a path segment
/// and must be a plain version tag; the feed's signature is checked as usual.
pub fn newest_signed_release(list_json: &str, feed_name: &str) -> Option<String> {
    let releases: Vec<serde_json::Value> = serde_json::from_str(list_json).ok()?;
    let signature = format!("{feed_name}.sig");
    let has = |r: &serde_json::Value, name: &str| r["assets"].as_array().is_some_and(|a| a.iter().any(|x| x["name"].as_str() == Some(name)));
    let plain_tag = |t: &str| t.len() <= 64 && t.starts_with('v') && t.bytes().all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b));
    releases
        .iter()
        .filter(|r| r["draft"].as_bool() == Some(false) && has(r, feed_name) && has(r, &signature))
        .filter_map(|r| Some((r["published_at"].as_str()?, r["tag_name"].as_str().filter(|t| plain_tag(t))?)))
        .max_by(|a, b| a.0.cmp(b.0))
        .map(|(_, tag)| tag.to_string())
}

pub mod msi;
