//! Freshet updating itself (installed builds only), through Velopack.
//!
//! The release feed is used only with a valid signature from Freshet's
//! release key (`FRESHET_UPDATE_PUBKEY` at build time). The feed carries each
//! package's SHA-256, which Velopack checks after download, and Velopack's
//! updater swaps the app folder only once the new version is fully in place.
//! Settings and history live in %LOCALAPPDATA%\Freshet, outside the app
//! folder (%LOCALAPPDATA%\BeepLabX.Freshet), so an update never touches them.

/// Handles Velopack's install/update hooks. Must run first in `main`.
pub fn startup() {
    #[cfg(feature = "net")]
    velopack::VelopackApp::build().run();
}

#[cfg(feature = "net")]
pub use imp::Updater;
#[cfg(feature = "net")]
pub type Info = velopack::UpdateInfo;

/// Builds without networking never update themselves.
#[cfg(not(feature = "net"))]
pub struct Updater;
#[cfg(not(feature = "net"))]
pub struct Info;

#[cfg(not(feature = "net"))]
#[allow(dead_code)]
impl Updater {
    pub fn new(_: std::sync::Arc<std::sync::atomic::AtomicBool>) -> Option<Self> {
        None
    }
    pub fn current(&self) -> String {
        String::new()
    }
    pub fn check(&self) -> Result<Option<Info>, String> {
        Ok(None)
    }
    pub fn download(&self, _: &Info, _: std::sync::mpsc::Sender<i16>) -> Result<(), String> {
        Err(String::new())
    }
    pub fn apply_after_exit(&self, _: &Info) -> Result<(), String> {
        Err(String::new())
    }
}

/// The version an update offers, for the sidebar card.
#[cfg(feature = "net")]
pub fn version(info: &Info) -> String {
    info.TargetFullRelease.Version.clone()
}
#[cfg(not(feature = "net"))]
pub fn version(_: &Info) -> String {
    String::new()
}

#[cfg(feature = "net")]
mod imp {
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::Sender;
    use std::sync::{Arc, Mutex};

    use velopack::bundle::Manifest;
    use velopack::download::{self, HttpHeader, HttpOptions};
    use velopack::sources::{HttpSource, UpdateSource};
    use velopack::{Error, UpdateCheck, UpdateInfo, UpdateManager, VelopackAsset, VelopackAssetFeed};

    /// Stable releases only: GitHub's "latest" skips pre-releases.
    const FEED: &str = "https://github.com/BeepLabX/Freshet/releases/latest/download/";
    /// With pre-releases on: the newest release that carries a signed feed.
    const RELEASES: &str = "https://github.com/BeepLabX/Freshet/releases/download/";
    const RELEASE_LIST: &str = "https://api.github.com/repos/BeepLabX/Freshet/releases?per_page=30";
    const PUBLIC_KEY: Option<&str> = option_env!("FRESHET_UPDATE_PUBKEY");

    fn options() -> HttpOptions {
        let header = |name: &str, value: &str| HttpHeader { Name: name.into(), Value: value.into() };
        HttpOptions {
            TimeoutMilliseconds: 30_000,
            // GitHub's API refuses requests without a User-Agent.
            Headers: vec![header("User-Agent", &format!("Freshet/{}", env!("CARGO_PKG_VERSION"))), header("Accept", "application/vnd.github+json")],
        }
    }

    fn fetch(base: &str, name: &str) -> Result<String, Error> {
        let url = url::Url::parse(base)?.join(name)?;
        download::download_url_as_string(url.as_str(), Some(&options()))
    }

    /// Where the feed for `channel` is read from now.
    pub(super) fn feed_base(prerelease: bool, channel: &str) -> Result<String, Error> {
        // Checks of the updater itself point a test build at a local feed.
        #[cfg(feature = "verify")]
        if let Ok(url) = std::env::var("FRESHET_UPDATE_FEED") {
            return Ok(url);
        }
        if !prerelease {
            return Ok(FEED.to_string());
        }
        let list = download::download_url_as_string(RELEASE_LIST, Some(&options()))?;
        // No signed release in the list: the stable feed, as with the setting off.
        Ok(match freshet_core::feed::newest_signed_release(&list, &format!("releases.{channel}.json")) {
            Some(tag) => format!("{RELEASES}{tag}/"),
            None => FEED.to_string(),
        })
    }

    /// The feed at `base`, used only with a valid signature from `key`.
    pub(super) fn signed_feed(base: &str, channel: &str, key: Option<&str>) -> Result<VelopackAssetFeed, Error> {
        let name = format!("releases.{channel}.json");
        let json = fetch(base, &name)?;
        let signature = fetch(base, &format!("{name}.sig"))?;
        freshet_core::feed::verify(json.as_bytes(), &signature, key).map_err(|e| Error::Other(e.to_string()))?;
        let mut feed: VelopackAssetFeed = serde_json::from_str(&json)?;
        // Without SHA-256 Velopack falls back to SHA-1; such entries are not used.
        feed.Assets.retain(|a| a.SHA256.len() == 64);
        Ok(feed)
    }

    struct SignedSource {
        prerelease: Arc<AtomicBool>,
        /// The base the last feed came from; its packages download from there.
        base: Mutex<String>,
    }

    impl UpdateSource for SignedSource {
        fn get_release_feed(&self, channel: &str, _: &Manifest, _: &str) -> Result<VelopackAssetFeed, Error> {
            let base = feed_base(self.prerelease.load(Ordering::Relaxed), channel)?;
            let feed = signed_feed(&base, channel, PUBLIC_KEY)?;
            *self.base.lock().unwrap() = base;
            Ok(feed)
        }

        fn download_release_entry(&self, asset: &VelopackAsset, local_file: &Path, progress: Option<Sender<i16>>) -> Result<(), Error> {
            let base = self.base.lock().unwrap().clone();
            HttpSource::new(&base).download_release_entry(asset, local_file, progress)
        }
    }

    pub struct Updater {
        manager: UpdateManager,
    }

    impl Updater {
        /// `None` for a build that isn't installed or has no release key.
        /// `prerelease` is read at every check, so the setting applies at once.
        pub fn new(prerelease: Arc<AtomicBool>) -> Option<Self> {
            PUBLIC_KEY?;
            let source = SignedSource { prerelease, base: Mutex::new(FEED.to_string()) };
            UpdateManager::new(source, None, None).ok().filter(|m| !m.get_is_portable()).map(|manager| Self { manager })
        }

        #[cfg_attr(not(feature = "verify"), allow(dead_code))]
        pub fn current(&self) -> String {
            self.manager.get_current_version_as_string()
        }

        pub fn check(&self) -> Result<Option<UpdateInfo>, String> {
            match self.manager.check_for_updates() {
                Ok(UpdateCheck::UpdateAvailable(info)) => Ok(Some(*info)),
                Ok(_) => Ok(None),
                Err(e) => Err(e.to_string()),
            }
        }

        /// Downloads and checks the package; `progress` gets 0–100.
        pub fn download(&self, info: &UpdateInfo, progress: Sender<i16>) -> Result<(), String> {
            self.manager.download_updates(info, Some(progress)).map_err(|e| e.to_string())
        }

        /// Starts the updater, which waits for this process to exit, swaps in
        /// the new version and starts it. The caller then closes the window.
        pub fn apply_after_exit(&self, info: &UpdateInfo) -> Result<(), String> {
            self.manager.wait_exit_then_apply_updates(info, false, true, Vec::<String>::new()).map_err(|e| e.to_string())
        }
    }
}

/// CI check of the real release feed without installing anything: finds where
/// the feed is read from (pre-releases on or off) and checks its signature
/// against `public_key`. Prints one line; 0 when the signature is valid.
#[cfg(all(feature = "net", feature = "verify"))]
pub fn feed_check(prerelease: bool, public_key: &str) -> i32 {
    let base = match imp::feed_base(prerelease, "win") {
        Ok(b) => b,
        Err(e) => {
            println!("feed-check: no feed location: {e}");
            return 2;
        }
    };
    match imp::signed_feed(&base, "win", Some(public_key)) {
        Ok(feed) => {
            let versions: Vec<_> = feed.Assets.iter().map(|a| a.Version.clone()).collect();
            println!("feed-check: {base} signed, versions {}", versions.join(", "));
            0
        }
        Err(e) => {
            println!("feed-check: {base} refused: {e}");
            3
        }
    }
}
