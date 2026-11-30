//! Everything the window asks of the outside world, behind one trait so the
//! preview build and CI can run the real UI without running winget.

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use freshet_core::engine::Commands;
use freshet_core::metadata::{Cancelled, DownloadMetadata, SizeEstimate};
use freshet_core::model::{InstallUi, Package};
use freshet_core::process::Winget;
use freshet_core::winget::{CommandResult, Scan};

use crate::icons::{self, Icon};

pub type BoxError = Box<dyn std::error::Error + Send + Sync>;

pub trait Backend: Send + Sync + 'static {
    fn scan(&self, accept_source: bool, progress: &mut dyn FnMut(&str), cancel: &AtomicBool) -> Result<(Scan, CommandResult), BoxError>;
    fn commands(&self) -> &dyn Commands;
    fn estimate(&self, p: &Package, cancel: &AtomicBool) -> Result<SizeEstimate, Cancelled>;
    fn icons(&self, packages: &[Package], cancelled: &dyn Fn() -> bool) -> Vec<Option<Icon>>;
    /// Pause between version re-checks after an install.
    fn delay(&self);
    /// For each package, whether the app looks like it is running.
    fn running(&self, packages: &[Package]) -> Vec<bool>;
    /// `winget show` for the available version: its release notes.
    fn show(&self, p: &Package, cancel: &AtomicBool) -> Result<CommandResult, BoxError> {
        self.commands().run(&freshet_core::winget::show_arguments(p), &mut |_| {}, Duration::from_secs(60), cancel)
    }
}

/// The installer-selection context the size cache is keyed by: winget picks
/// an installer by architecture and UI language.
fn machine_context() -> String {
    format!("{}|{}|{}", std::env::consts::ARCH, ui_language(), std::env::consts::OS)
}

#[cfg(windows)]
fn ui_language() -> String {
    use windows::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};
    let mut buf = [0u16; 85];
    let len = unsafe { LCIDToLocaleName(GetUserDefaultUILanguage() as u32, Some(&mut buf), 0) };
    if len > 1 { String::from_utf16_lossy(&buf[..len as usize - 1]) } else { String::new() }
}

#[cfg(not(windows))]
fn ui_language() -> String {
    std::env::var("LANG").unwrap_or_default()
}

/// winget, plus the program-file check that only the app can make: it reads
/// the registry and the disk.
struct Installed(Winget);

impl Commands for Installed {
    fn run(&self, args: &[String], progress: &mut dyn FnMut(&str), timeout: Duration, cancel: &AtomicBool) -> Result<CommandResult, BoxError> {
        self.0.run(args, progress, timeout, cancel)
    }
    fn run_elevated(&self, p: &Package, ui: InstallUi, all_users: bool, log: &Path, progress: &mut dyn FnMut(&str), timeout: Duration) -> Result<CommandResult, BoxError> {
        self.0.run_elevated(p, ui, all_users, log, progress, timeout)
    }
    fn installed_version(&self, p: &Package) -> Result<String, BoxError> {
        self.0.installed_version(p)
    }
    fn installed_program(&self, p: &Package) -> Option<String> {
        icons::installed_program(p)
    }
}

pub struct Real {
    winget: Winget,
    commands: Installed,
    metadata: DownloadMetadata,
    #[cfg(feature = "net")]
    head: freshet_core::net::HttpHead,
}

impl Real {
    pub fn new(root: std::path::PathBuf) -> Self {
        Self {
            winget: Winget,
            commands: Installed(Winget),
            metadata: DownloadMetadata::new(Some(root), machine_context()),
            #[cfg(feature = "net")]
            head: Default::default(),
        }
    }
}

#[cfg(not(feature = "net"))]
struct NoNetwork;

#[cfg(not(feature = "net"))]
impl freshet_core::metadata::Head for NoNetwork {
    fn head(&self, _: &url::Url, _: Duration) -> Result<freshet_core::metadata::HeadResponse, String> {
        Err("이 빌드는 용량 조회를 하지 않습니다.".into())
    }
}

impl Backend for Real {
    fn scan(&self, accept_source: bool, progress: &mut dyn FnMut(&str), cancel: &AtomicBool) -> Result<(Scan, CommandResult), BoxError> {
        self.winget.scan(accept_source, progress, cancel)
    }

    fn commands(&self) -> &dyn Commands {
        &self.commands
    }

    fn estimate(&self, p: &Package, cancel: &AtomicBool) -> Result<SizeEstimate, Cancelled> {
        #[cfg(feature = "net")]
        let head = &self.head;
        #[cfg(not(feature = "net"))]
        let head = &NoNetwork;
        self.metadata.estimate(&self.winget, head, p, cancel)
    }

    fn icons(&self, packages: &[Package], cancelled: &dyn Fn() -> bool) -> Vec<Option<Icon>> {
        icons::load(packages, cancelled)
    }

    fn delay(&self) {
        std::thread::sleep(Duration::from_secs(2));
    }

    fn running(&self, packages: &[Package]) -> Vec<bool> {
        crate::running::check(packages)
    }
}
