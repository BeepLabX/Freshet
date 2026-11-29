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
