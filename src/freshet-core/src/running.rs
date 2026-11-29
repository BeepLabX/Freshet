//! Which apps in the queue look like they're running, so the review can warn
//! before an installer closes them or fails on a locked file. A best guess:
//! an app counts as running when a process runs from its install folder.

use crate::icons::{InstalledIcon, expand_env, match_icon, parse_reference};
use crate::model::Package;

/// Folders many apps share. A process there says nothing about one app.
const SHARED: [&str; 9] = ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "ProgramData", "USERPROFILE", "LOCALAPPDATA", "APPDATA", "LOCALAPPDATA\\Programs"];

fn normalize(path: &str) -> String {
    let mut p = path.trim().trim_matches('"').replace('/', "\\").to_lowercase();
    while p.ends_with('\\') {
        p.pop();
    }
    p.push('\\');
    p
}

fn shared(lookup: &dyn Fn(&str) -> Option<String>) -> Vec<String> {
    SHARED
        .iter()
        .filter_map(|name| match name.split_once('\\') {
            Some((var, rest)) => lookup(var).map(|v| format!("{v}\\{rest}")),
            None => lookup(name),
        })
        .map(|p| normalize(&p))
        .collect()
}

/// The app's own folder from its uninstall entry: InstallLocation, else the
/// folder of its DisplayIcon. `None` for anything too broad to tell apps apart.
pub fn app_folder(install_location: &str, display_icon: &str, lookup: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let location = expand_env(install_location, lookup);
    let folder = if !location.trim().is_empty() {
        normalize(&location)
    } else {
        let (path, _) = parse_reference(display_icon, lookup)?;
        let path = normalize(&path);
        let path = path.trim_end_matches('\\');
        normalize(&path[..path.rfind('\\')?])
    };
    let b = folder.as_bytes();
    if b.len() < 3 || !b[0].is_ascii_alphabetic() || b[1] != b':' || b[2] != b'\\' {
        return None;
    }
    let depth = folder[3..].split('\\').filter(|c| !c.is_empty()).count();
    let roots = shared(lookup);
    let windows = lookup("SystemRoot").map(|w| normalize(&w));
    if depth < 2 || roots.contains(&folder) || windows.is_some_and(|w| folder.starts_with(&w)) {
        return None;
    }
    Some(folder)
}

/// For each package, whether a process runs from its folder. `apps` carry the
/// folder from [`app_folder`] as their reference.
pub fn running(packages: &[Package], apps: &[InstalledIcon], processes: &[String]) -> Vec<bool> {
    let processes: Vec<String> = processes.iter().map(|p| p.to_lowercase().replace('/', "\\")).collect();
    packages
        .iter()
        .map(|p| match_icon(p, apps).is_some_and(|app| processes.iter().any(|exe| exe.starts_with(&app.reference))))
        .collect()
}
