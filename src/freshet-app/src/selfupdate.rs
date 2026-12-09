//! Freshet updating itself. Release builds install per machine from a signed MSI
//! (Program Files, administrators only). The UI only finds and offers an update;
//! the elevated copy fetches the signed feed itself and checks the exact MSI bytes
//! in an administrator-only folder before msiexec sees them.
//! 2.0–2.2 (per-user, Velopack) are not moved here; 2.2.2 points users to the MSI
//! download and the first start of the MSI copy removes the per-user one.
//! Settings and history live in %LOCALAPPDATA%\Freshet and are never touched.
#[cfg(all(windows, feature = "net"))]
mod machine;
#[cfg(all(windows, feature = "net"))]
mod online;
#[cfg(all(windows, feature = "net"))]
pub use machine::remove_per_user;
#[cfg(all(windows, feature = "net"))]
pub use online::{Info, Updater, version};

#[cfg(not(all(windows, feature = "net")))]
pub fn remove_per_user() -> bool {
    false
}

/// Runs before anything else in `main`. `Some(code)`: exit with it.
pub fn early(args: &[String]) -> Option<i32> {
    #[cfg(all(windows, feature = "net"))]
    if args.get(1).map(String::as_str) == Some(machine::INSTALL_SWITCH) {
        return Some(match args.get(2).map(String::as_str) {
            Some(ch @ ("stable" | "prerelease")) if args.len() == 3 => match crate::backend::harden_elevated().map_err(|e| e.to_string()).and_then(|()| machine::install(ch == "prerelease")) {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!("{e}");
                    1
                }
            },
            _ => 2,
        });
    }
    let _ = args;
    None
}

#[cfg(not(all(windows, feature = "net")))]
mod offline {
    pub struct Updater;
    pub struct Info;
    pub fn version(_: &Info) -> String {
        String::new()
    }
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
}
#[cfg(not(all(windows, feature = "net")))]
pub use offline::{Info, Updater, version};

/// CI check (throwaway VM) of the first-start removal of a 2.2.x per-user copy:
/// prints what decides it. 0 when something was removed.
#[cfg(all(windows, feature = "net", feature = "verify"))]
pub fn remove_per_user_test() -> i32 {
    println!("remove-per-user: eligible {} elevated {}", machine::eligible(), machine::elevated());
    let removed = machine::remove_per_user();
    println!("remove-per-user: removed {removed}");
    i32::from(!removed)
}

/// CI check of the real release feed without installing anything: finds where
/// the feed is read from and checks its signature and MSI entry against
/// `public_key`. Prints one line; 0 when valid.
#[cfg(all(windows, feature = "net", feature = "verify"))]
pub fn feed_check(prerelease: bool, public_key: &str) -> i32 {
    let checked = online::base(prerelease).and_then(|base| {
        let json = online::read_url(&format!("{base}releases.win.json"), freshet_core::feed::msi::MAX_FEED)?;
        let sig = String::from_utf8(online::read_url(&format!("{base}releases.win.json.sig"), 256)?).map_err(|e| e.to_string())?;
        freshet_core::feed::verify(&json, &sig, Some(public_key)).map_err(|e| e.to_string())?;
        // Releases before the MSI channel carry only Velopack assets: signed, but nothing to offer.
        let msi = freshet_core::feed::msi::signed(&json, &sig, Some(public_key)).map(|m| m.version).unwrap_or_else(|_| "none".into());
        Ok((base, msi))
    });
    match checked {
        Ok((base, version)) => {
            println!("feed-check: {base} signed, MSI {version}");
            0
        }
        Err(e) => {
            println!("feed-check: refused: {e}");
            3
        }
    }
}
