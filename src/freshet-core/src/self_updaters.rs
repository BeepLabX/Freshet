//! Apps that update themselves. When winget runs such an app's installer
//! alongside its own updater, the two can disagree about what is installed
//! (Discord's "InconsistentInstallerState", Orca's removed program). Freshet
//! looks only for markers specific to per-user self-updating installs, so a
//! hit is rarely wrong; anything it misses or misreads is corrected in the
//! known-issues list.

/// What gave a self-updating app away, from the names directly in its folder
/// and whether `resources\app-update.yml` exists there.
pub fn detect(entries: &[String], has_app_update_yml: bool) -> Option<&'static str> {
    let has = |name: &str| entries.iter().any(|e| e.eq_ignore_ascii_case(name));
    let versioned = entries.iter().any(|e| {
        let e = e.to_ascii_lowercase();
        e.strip_prefix("app-").is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
    });
    if has("Update.exe") && (versioned || has("packages")) {
        // Squirrel.Windows (Discord, Slack, Teams classic, …).
        Some("Squirrel")
    } else if has("Update.exe") && has("current") {
        // Velopack, Squirrel's successor.
        Some("Velopack")
    } else if has_app_update_yml {
        // electron-builder's NSIS install with electron-updater.
        Some("electron-updater")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::detect;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn finds_self_updating_installs_only() {
        assert_eq!(detect(&names(&["app-1.0.9273", "packages", "Update.exe", "app.ico"]), false), Some("Squirrel"), "Discord's folder");
        assert_eq!(detect(&names(&["update.exe", "APP-2.1.0"]), false), Some("Squirrel"));
        assert_eq!(detect(&names(&["Update.exe", "current", "packages"]), false), Some("Squirrel"));
        assert_eq!(detect(&names(&["Update.exe", "current"]), false), Some("Velopack"));
        assert_eq!(detect(&names(&["Orca.exe", "resources", "Uninstall Orca.exe"]), true), Some("electron-updater"));
        assert_eq!(detect(&names(&["Update.exe", "bin"]), false), None, "An Update.exe alone is not enough");
        assert_eq!(detect(&names(&["app-data", "Update.exe"]), false), None, "app- must carry a version");
        assert_eq!(detect(&names(&["Code.exe", "resources"]), false), None);
    }
}
