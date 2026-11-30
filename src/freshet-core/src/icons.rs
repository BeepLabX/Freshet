//! Matching a package to the icon of the installed app. The pure half of
//! `AppIcons`: name normalisation, matching and reference parsing. Reading the
//! registry and drawing icons is the app's job.

use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;

use crate::model::Package;
use crate::table::same_name;

/// One installed app that can lend its icon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledIcon {
    pub name: String,
    pub identifier: String,
    /// `path,index` from DisplayIcon, or `shell:AppsFolder\<id>` for a Start menu app.
    pub reference: String,
    pub shell_item: bool,
}

impl InstalledIcon {
    pub fn new(name: impl Into<String>, identifier: impl Into<String>, reference: impl Into<String>) -> Self {
        Self { name: name.into(), identifier: identifier.into(), reference: reference.into(), shell_item: false }
    }
}

static ARCH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\s*[\(（](?:x64|x86|64.bit|32.bit|arm64)[\)）]").unwrap());
static VERSION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\s+v?\d+(?:\.\d+){1,}(?:\s|$).*$").unwrap());
static NOT_ALNUM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\p{L}\p{N}]").unwrap());

fn full_name(value: &str) -> String {
    NOT_ALNUM.replace_all(&value.to_lowercase(), "").into_owned()
}

/// "Notion 7.39.0 (x64)" and "Notion" both become "notion".
pub fn normalize_name(name: &str) -> String {
    let name = ARCH.replace_all(name, "");
    let name = VERSION.replace_all(&name, "");
    full_name(&name)
}

fn unique_by_reference<'a>(items: impl Iterator<Item = &'a InstalledIcon>) -> Vec<&'a InstalledIcon> {
    let mut seen = HashSet::new();
    // Distinct registrations may point to the same icon (HKLM/HKCU or both views).
    items.filter(|e| seen.insert(e.reference.to_uppercase())).collect()
}

/// The one installed app this package is, or `None` when it is not certain.
pub fn match_icon<'a>(p: &Package, entries: &'a [InstalledIcon]) -> Option<&'a InstalledIcon> {
    let ids: Vec<_> = entries.iter().filter(|e| same_name(&e.identifier, &p.id)).collect();
    if ids.len() == 1 {
        return Some(ids[0]);
    }
    let exact = unique_by_reference(entries.iter().filter(|e| full_name(&e.name) == full_name(&p.name)));
    if exact.len() == 1 {
        return Some(exact[0]);
    }
    let name = normalize_name(&p.name);
    if name.chars().count() < 2 {
        return None;
    }
    let unique = unique_by_reference(entries.iter().filter(|e| normalize_name(&e.name) == name));
    (unique.len() == 1).then(|| unique[0])
}

/// `%VAR%` expansion as Windows does it: unknown variables stay as written.
pub fn expand_env(text: &str, lookup: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) if end > 0 => match lookup(&after[..end]) {
                Some(value) => {
                    out.push_str(&value);
                    rest = &after[end + 1..];
                }
                None => {
                    out.push('%');
                    out.push_str(&after[..end]);
                    rest = &after[end..];
                }
            },
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

static REFERENCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"^(?:"([^"]+)"|(.+?))(?:\s*,\s*(-?\d+))?$"#).unwrap());

/// A local icon file and resource index. Network paths, URLs and command
/// lines are refused, so nothing is ever run or fetched for an icon.
pub fn parse_reference(reference: &str, lookup: impl Fn(&str) -> Option<String>) -> Option<(String, i32)> {
    let expanded = expand_env(reference.trim(), lookup);
    let found = REFERENCE.captures(&expanded)?;
    let path = found.get(1).or(found.get(2))?.as_str().trim().to_string();
    let b = path.as_bytes();
    let qualified = b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/');
    if !qualified || path.contains('"') {
        return None;
    }
    let file = path.rsplit(['\\', '/']).next().unwrap_or("");
    let extension = file.rfind('.').map(|i| file[i..].to_ascii_lowercase()).unwrap_or_default();
    if !matches!(extension.as_str(), ".exe" | ".dll" | ".ico" | ".lnk") {
        return None;
    }
    let index = found.get(3).and_then(|m| m.as_str().parse().ok()).unwrap_or(0);
    Some((path, index))
}

/// The app's own program file from its uninstall entry's DisplayIcon, when it
/// is an `.exe` that `exists`. `None` when the entry is unknown, points
/// elsewhere, or the file is gone. Compared before and after an update, it
/// tells an installer that removed the app from one that replaced it.
pub fn installed_program(p: &Package, entries: &[InstalledIcon], lookup: impl Fn(&str) -> Option<String>, exists: impl Fn(&str) -> bool) -> Option<String> {
    let entry = match_icon(p, entries)?;
    let (path, _) = parse_reference(&entry.reference, lookup)?;
    (path.to_ascii_lowercase().ends_with(".exe") && exists(&path)).then_some(path)
}

/// Mostly-white icons get a dark tile so they stay visible. `bgra` is
/// 4 bytes per pixel.
pub fn needs_dark_background(bgra: &[u8]) -> bool {
    let (mut visible, mut white) = (0usize, 0usize);
    for px in bgra.chunks_exact(4) {
        if px[3] > 32 {
            visible += 1;
            if px[0] > 225 && px[1] > 225 && px[2] > 225 {
                white += 1;
            }
        }
    }
    visible > 0 && white as f64 > visible as f64 * 0.8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn references() {
        assert_eq!(parse_reference("\"C:\\Program Files\\한글 앱\\app.exe\",-2", none), Some(("C:\\Program Files\\한글 앱\\app.exe".into(), -2)), "Quoted icon references preserve Unicode paths and resource index");
        assert!(parse_reference(r"\\server\share\app.exe", none).is_none() && parse_reference("https://example.test/a.ico", none).is_none() && parse_reference(r"C:\app.exe --run", none).is_none(), "Remote paths and command strings are never executed as icons");
        assert_eq!(parse_reference(r"C:\a\b.ico", none), Some((r"C:\a\b.ico".into(), 0)));
        assert_eq!(parse_reference(r"C:\a\b.EXE , 3", none), Some((r"C:\a\b.EXE".into(), 3)));
        assert!(parse_reference(r"C:relative.exe", none).is_none());
        let env = |k: &str| (k.eq_ignore_ascii_case("ProgramFiles")).then(|| r"C:\Program Files".to_string());
        assert_eq!(parse_reference(r"%ProgramFiles%\Git\git.exe,0", env).unwrap().0, r"C:\Program Files\Git\git.exe");
        assert_eq!(expand_env("%UNKNOWN%\\a%", env), "%UNKNOWN%\\a%");
        assert_eq!(expand_env("100%%", env), "100%%");
    }

    #[test]
    fn matching() {
        let p = Package { name: "Git".into(), id: "Git.Git".into(), ..Default::default() };
        let registry = [InstalledIcon::new("Git version 1", "Git.Git", r"C:\Git\git.exe"), InstalledIcon::new("Other", "Other.App", r"C:\Other\app.exe")];
        assert_eq!(match_icon(&p, &registry).unwrap().identifier, "Git.Git", "Exact package identifier wins icon matching");
        let notion = Package { name: "Notion 7.39.0".into(), id: "Notion.Notion".into(), ..Default::default() };
        assert!(match_icon(&notion, &[InstalledIcon::new("Notion", "random", r"C:\Notion\Notion.exe")]).is_some(), "Versioned display names can match a unique installed app");
        assert!(match_icon(&notion, &[InstalledIcon::new("Notion", "a", r"C:\A\a.exe"), InstalledIcon::new("Notion", "b", r"C:\B\b.exe")]).is_none(), "Ambiguous icon matches use a fallback");
        assert!(match_icon(&notion, &[InstalledIcon::new("Notion", "a", r"C:\A\a.exe"), InstalledIcon::new("Notion", "b", r"c:\a\A.exe")]).is_some(), "Same icon from two registrations is one match");
        assert_eq!(normalize_name("7-Zip 24.08 (x64)"), "7zip");
        assert_eq!(normalize_name("카카오톡"), "카카오톡");
    }

    #[test]
    fn white_icons() {
        assert!(needs_dark_background(&[255, 255, 255, 255]), "White icons receive a visible contrasting background");
        assert!(!needs_dark_background(&[10, 20, 30, 255]));
        assert!(!needs_dark_background(&[255, 255, 255, 0]), "Transparent pixels do not count");
    }
}
