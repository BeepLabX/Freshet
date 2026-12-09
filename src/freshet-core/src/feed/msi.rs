//! Signed metadata for the single Windows x64 machine-install channel.
use super::{from_hex, verify};
use ring::digest::{Context, SHA256};
use serde::Deserialize;
use std::io::Read;

pub const MAX_LENGTH: u64 = 256 * 1024 * 1024;
pub const MAX_FEED: u64 = 1024 * 1024;

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Msi {
    product: String,
    role: String,
    platform: String,
    pub version: String,
    pub generation: u32,
    pub file_name: String,
    pub length: u64,
    #[serde(rename = "SHA256")]
    sha256: String,
}

#[derive(Deserialize)]
struct Feed {
    #[serde(rename = "Msi")]
    msi: Msi,
}

/// Windows Installer orders only these three numeric fields.
pub fn generation(version: &str) -> Option<u32> {
    let mut parts = version.split('.');
    let major: u8 = parts.next()?.parse().ok()?;
    let minor: u8 = parts.next()?.parse().ok()?;
    let patch: u16 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || format!("{major}.{minor}.{patch}") != version {
        return None;
    }
    Some((u32::from(major) << 24) | (u32::from(minor) << 16) | u32::from(patch))
}

pub fn signed(bytes: &[u8], signature: &str, key: Option<&str>) -> Result<Msi, String> {
    if bytes.len() as u64 > MAX_FEED { return Err("업데이트 목록이 너무 큽니다.".into()); }
    verify(bytes, signature, key).map_err(|e| e.to_string())?;
    let m = serde_json::from_slice::<Feed>(bytes).map_err(|e| e.to_string())?.msi;
    if m.product != "BeepLabX.Freshet" || m.role != "per-machine-msi" || m.platform != "win-x64"
        || generation(&m.version) != Some(m.generation)
        || m.file_name != format!("Freshet-{}-win-x64.msi", m.version)
        || !(1..=MAX_LENGTH).contains(&m.length)
        || m.sha256.len() != 64 || from_hex(&m.sha256).is_none()
    { return Err("Freshet MSI 업데이트 정보가 올바르지 않습니다.".into()); }
    Ok(m)
}

impl Msi {
    pub fn newer_than(&self, floor: &str) -> Result<bool, String> {
        let floor = generation(floor).ok_or("설치된 버전을 확인하지 못했습니다.")?;
        Ok(self.generation > floor)
    }

    pub fn verify_file(&self, input: impl Read) -> Result<(), String> {
        let mut reader = input.take(self.length + 1);
        let mut digest = Context::new(&SHA256);
        let mut size = 0;
        let mut buffer = [0; 64 * 1024];
        loop {
            let n = reader.read(&mut buffer).map_err(|e| e.to_string())?;
            if n == 0 { break; }
            digest.update(&buffer[..n]);
            size += n as u64;
        }
        if size != self.length || !super::to_hex(digest.finish().as_ref()).eq_ignore_ascii_case(&self.sha256) {
            return Err("MSI 길이 또는 SHA-256이 일치하지 않습니다.".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use serde_json::json;

    #[test]
    fn signed_machine_feed_binds_identity_bytes_and_version_floor() {
        let key = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
        let public = super::super::to_hex(key.public_key().as_ref());
        let data = b"test MSI";
        let mut feed = json!({"Assets": [], "Msi": {
            "Product":"BeepLabX.Freshet", "Role":"per-machine-msi", "Platform":"win-x64",
            "Version":"2.3.10", "Generation":generation("2.3.10"), "FileName":"Freshet-2.3.10-win-x64.msi",
            "Length":data.len(), "SHA256":super::super::to_hex(ring::digest::digest(&SHA256,data).as_ref())
        }});
        let parse = |f: &serde_json::Value| {
            let bytes = serde_json::to_vec(f).unwrap();
            signed(&bytes, &super::super::to_hex(key.sign(&bytes).as_ref()), Some(&public))
        };
        let m = parse(&feed).unwrap();
        assert!(m.newer_than("2.3.9").unwrap());
        assert!(!m.newer_than("2.3.11").unwrap());
        assert!(!m.newer_than("2.3.10").unwrap());
        assert!(m.newer_than("invalid").is_err());
        assert!(m.verify_file(&data[..]).is_ok());
        for bad in [&b"test msi"[..], &data[..7], &b"test MSI!"[..]] { assert!(m.verify_file(bad).is_err()); }
        for (k,v) in [("Role",json!("bridge")),("Product",json!("other")),("Platform",json!("win-arm64")),("Generation",json!(1)),("FileName",json!("../other.msi")),("Length",json!(0)),("Version",json!("2.3.65536"))] {
            let saved = feed["Msi"][k].clone();
            feed["Msi"][k] = v;
            assert!(parse(&feed).is_err());
            feed["Msi"][k] = saved;
        }
    }
}
