use super::machine;
use freshet_core::feed::{self, msi};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;

pub(super) const KEY: Option<&str> = option_env!("FRESHET_UPDATE_PUBKEY");
const LATEST: &str = "https://github.com/BeepLabX/Freshet/releases/latest/download/";
const LIST: &str = "https://api.github.com/repos/BeepLabX/Freshet/releases?per_page=30";

pub struct Info {
    pub(super) msi: msi::Msi,
    base: String,
    pub(super) prerelease: bool,
    pub(super) cache: PathBuf,
}
impl Drop for Info {
    fn drop(&mut self) { let _ = std::fs::remove_file(&self.cache); }
}

pub fn version(info: &Info) -> String { info.msi.version.clone() }

pub(super) fn read_url(url: &str, limit: u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    freshet_core::net::release_download(url)?.take(limit + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > limit { return Err("업데이트 응답이 너무 큽니다.".into()); }
    Ok(bytes)
}

pub(super) fn base(prerelease: bool) -> Result<String, String> {
    #[cfg(feature = "verify")]
    if let Ok(test) = std::env::var("FRESHET_UPDATE_FEED") { return Ok(test); }
    if prerelease {
        let list = read_url(LIST, 4 * 1024 * 1024)?;
        if let Some(tag) = feed::newest_signed_release(std::str::from_utf8(&list).map_err(|e| e.to_string())?, "releases.win.json") {
            return Ok(format!("https://github.com/BeepLabX/Freshet/releases/download/{tag}/"));
        }
    }
    Ok(LATEST.into())
}

pub struct Updater { prerelease: Arc<AtomicBool> }

impl Updater {
    pub fn new(prerelease: Arc<AtomicBool>) -> Option<Self> {
        KEY?;
        machine::eligible().then_some(Self { prerelease })
    }

    #[cfg_attr(not(feature = "verify"), allow(dead_code))]
    pub fn current(&self) -> String { machine::floor().unwrap_or_default() }

    pub fn check(&self) -> Result<Option<Info>, String> {
        let prerelease = self.prerelease.load(Ordering::Relaxed);
        let base = base(prerelease)?;
        let json = read_url(&format!("{base}releases.win.json"), msi::MAX_FEED)?;
        let sig = String::from_utf8(read_url(&format!("{base}releases.win.json.sig"), 256)?).map_err(|e| e.to_string())?;
        let msi = msi::signed(&json, &sig, KEY)?;
        if !msi.newer_than(&machine::floor()?)? { return Ok(None); }
        let cache = std::env::temp_dir().join(format!("Freshet-{}.msi", uuid::Uuid::new_v4()));
        Ok(Some(Info { base, prerelease, msi, cache }))
    }

    pub fn download(&self, offer: &Info, progress: Sender<i16>) -> Result<(), String> {
        let url = format!("{}{}", offer.base, offer.msi.file_name);
        let mut input = freshet_core::net::release_download(&url)?.take(offer.msi.length + 1);
        // The UI owns this cache. The helper never opens a UI-supplied pathname.
        let _ = std::fs::remove_file(&offer.cache);
        let mut file = OpenOptions::new().write(true).create_new(true).open(&offer.cache).map_err(|e| e.to_string())?;
        let mut buf = [0; 65536];
        let mut size = 0;
        let mut last = 0;
        loop {
            let n = input.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 { break; }
            file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            size += n as u64;
            let percent = (size * 100 / offer.msi.length).min(100);
            if percent != last { let _ = progress.send(percent as i16); last = percent; }
        }
        drop(file);
        offer.msi.verify_file(File::open(&offer.cache).map_err(|e| e.to_string())?)
    }

    pub fn apply_after_exit(&self, info: &Info) -> Result<(), String> { machine::apply(info) }
}
