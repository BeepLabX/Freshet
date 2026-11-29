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
    pub fn new() -> Option<Self> {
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
    use std::sync::mpsc::Sender;

    use velopack::bundle::Manifest;
    use velopack::download::{self, HttpOptions};
    use velopack::sources::{HttpSource, UpdateSource};
    use velopack::{Error, UpdateCheck, UpdateInfo, UpdateManager, VelopackAsset, VelopackAssetFeed};

    /// Stable releases only: GitHub's "latest" skips pre-releases.
    const FEED: &str = "https://github.com/BeepLabX/Freshet/releases/latest/download/";
    const PUBLIC_KEY: Option<&str> = option_env!("FRESHET_UPDATE_PUBKEY");

    fn feed_url() -> String {
        // Checks of the updater itself point a test build at a local feed.
        #[cfg(feature = "verify")]
        if let Ok(url) = std::env::var("FRESHET_UPDATE_FEED") {
            return url;
        }
        FEED.to_string()
    }

    struct SignedSource {
        base: String,
        packages: HttpSource,
    }

    impl SignedSource {
        fn fetch(&self, name: &str) -> Result<String, Error> {
            let url = url::Url::parse(&self.base)?.join(name)?;
            let options = HttpOptions { TimeoutMilliseconds: 30_000, ..Default::default() };
            download::download_url_as_string(url.as_str(), Some(&options))
        }
    }

    impl UpdateSource for SignedSource {
        fn get_release_feed(&self, channel: &str, _: &Manifest, _: &str) -> Result<VelopackAssetFeed, Error> {
            let name = format!("releases.{channel}.json");
            let json = self.fetch(&name)?;
            let signature = self.fetch(&format!("{name}.sig"))?;
            freshet_core::feed::verify(json.as_bytes(), &signature, PUBLIC_KEY).map_err(|e| Error::Other(e.to_string()))?;
            let mut feed: VelopackAssetFeed = serde_json::from_str(&json)?;
            // Without SHA-256 Velopack falls back to SHA-1; such entries are not used.
            feed.Assets.retain(|a| a.SHA256.len() == 64);
            Ok(feed)
        }

        fn download_release_entry(&self, asset: &VelopackAsset, local_file: &Path, progress: Option<Sender<i16>>) -> Result<(), Error> {
            self.packages.download_release_entry(asset, local_file, progress)
        }
    }

    pub struct Updater {
        manager: UpdateManager,
    }

    impl Updater {
        /// `None` for a build that isn't installed or has no release key.
        pub fn new() -> Option<Self> {
            PUBLIC_KEY?;
            let base = feed_url();
            let source = SignedSource { packages: HttpSource::new(&base), base };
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
