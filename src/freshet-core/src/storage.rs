//! Settings, history and logs under %LOCALAPPDATA%\Freshet, in the same layout
//! and recovery rules as 1.x: a damaged file is kept, never overwritten.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::model::{HistoryEntry, Preferences, dotnet_time};
use crate::winget::requires_app_restart;

#[derive(Debug, Clone)]
pub struct Storage {
    root: PathBuf,
}

fn read_text(path: &Path) -> io::Result<String> {
    let bytes = fs::read(path)?;
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    Ok(String::from_utf8_lossy(bytes).into_owned())
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

/// Antivirus and indexers briefly lock freshly written files; retry before failing.
fn retry<T>(mut op: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let mut attempt = 1;
    loop {
        match op() {
            Ok(v) => return Ok(v),
            Err(e) if attempt < 5 && matches!(e.kind(), io::ErrorKind::PermissionDenied | io::ErrorKind::Other | io::ErrorKind::ResourceBusy) => {
                std::thread::sleep(Duration::from_millis(50 * attempt));
                attempt += 1;
            }
            Err(e) => return Err(e),
        }
    }
}

pub fn default_root() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("Freshet")
}

impl Storage {
    pub fn open(root: impl Into<PathBuf>) -> io::Result<Self> {
        let root = root.into();
        fs::create_dir_all(root.join("logs"))?;
        fs::create_dir_all(root.join("history"))?;
        Ok(Self { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }

    fn preferences_path(&self) -> PathBuf {
        self.root.join("preferences.json")
    }

    /// Reads settings. A damaged file is copied aside as `.corrupt` (never
    /// replacing an earlier copy) and the backup is restored when it is valid.
    pub fn read_preferences(&self) -> io::Result<Preferences> {
        let path = self.preferences_path();
        if !path.exists() {
            return Ok(Preferences::default());
        }
        if let Ok(p) = Preferences::parse(&read_text(&path)?) {
            return Ok(p);
        }
        let mut damaged = with_suffix(&path, ".corrupt");
        if damaged.exists() {
            damaged = with_suffix(&damaged, &format!("-{}", uuid::Uuid::new_v4().simple()));
        }
        fs::copy(&path, &damaged)?;
        let backup_path = with_suffix(&path, ".bak");
        if !backup_path.exists() {
            return Ok(Preferences::default());
        }
        let backup = read_text(&backup_path)?;
        match Preferences::parse(&backup) {
            Ok(p) => {
                // Restore the primary file so the next save cannot back up the damaged original.
                atomic_write(&path, &backup)?;
                Ok(p)
            }
            Err(_) => Ok(Preferences::default()),
        }
    }

    /// Saves settings, keeping the previous file as `preferences.json.bak`.
    pub fn save_preferences(&self, p: &Preferences) -> io::Result<()> {
        let path = self.preferences_path();
        let temp = with_suffix(&path, ".tmp");
        fs::write(&temp, p.to_json())?;
        if path.exists() {
            let backup = with_suffix(&path, ".bak");
            let backup_temp = with_suffix(&backup, ".tmp");
            fs::copy(&path, &backup_temp)?;
            retry(|| fs::rename(&backup_temp, &backup))?;
        }
        retry(|| fs::rename(&temp, &path))
    }

    pub fn prune_scan_logs(&self, keep: usize) {
        let Ok(dir) = fs::read_dir(self.logs()) else { return };
        let mut names: Vec<String> = dir
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| n.starts_with("scan-") && n.ends_with(".log"))
            .collect();
        // Names start with a sortable timestamp, so name order is time order.
        names.sort_unstable_by(|a, b| b.cmp(a));
        for old in names.into_iter().skip(keep) {
            let _ = fs::remove_file(self.logs().join(old));
        }
    }

    pub fn history_path(&self, record_id: &str) -> PathBuf {
        self.root.join("history").join(format!("{record_id}.json"))
    }

    pub fn log_path(&self, record_id: &str) -> PathBuf {
        self.logs().join(format!("{record_id}.log"))
    }

    pub fn save_entry(&self, h: &HistoryEntry) -> io::Result<()> {
        atomic_write(&self.history_path(&h.record_id), &h.to_json())
    }

    /// All history, newest first. Unreadable files stay on disk untouched.
    pub fn read_history(&self) -> Vec<HistoryEntry> {
        let mut result = Vec::new();
        let Ok(dir) = fs::read_dir(self.root.join("history")) else { return result };
        for file in dir.filter_map(Result::ok).map(|e| e.path()) {
            if file.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let Ok(text) = read_text(&file) else { continue };
            let Ok(Some(mut entry)) = serde_json::from_str::<Option<HistoryEntry>>(&text) else { continue };
            if entry.outcome == "running" {
                entry.outcome = "interrupted".into();
                entry.detail = "이전 실행이 완료되기 전에 종료되었습니다. 설치 상태를 다시 조회하세요.".into();
                let _ = self.save_entry(&entry);
            }
            // Reinterpret legacy deferred installs for display only; the original files stay as they are.
            let guid = entry.record_id.len() == 32 && entry.record_id.bytes().all(|b| b.is_ascii_hexdigit());
            if entry.outcome == "unverified" && entry.exit_code == Some(0) && guid {
                let log = self.log_path(&entry.record_id);
                let small = fs::metadata(&log).map(|m| m.len() <= 1_000_000).unwrap_or(false);
                if small && read_text(&log).map(|t| requires_app_restart(&t)).unwrap_or(false) {
                    entry.outcome = "app-restart".into();
                    entry.detail.push_str("\n로그 재판독: winget이 앱 재시작을 요청했습니다. 해당 앱을 완전히 종료하고 다시 연 뒤 목록을 새로고침하세요. 원본 이력은 변경하지 않았습니다.");
                }
            }
            result.push(entry);
        }
        result.sort_by_key(|e| std::cmp::Reverse(e.started));
        result
    }
}

/// Writes through a temporary file so a crash never leaves half a file.
pub fn atomic_write(path: &Path, content: &str) -> io::Result<()> {
    let temp = with_suffix(path, ".tmp");
    fs::write(&temp, content)?;
    retry(|| fs::rename(&temp, path))
}

fn csv_quote(value: &str) -> String {
    // Spreadsheet programs must not interpret package names as formulas.
    let guarded = if value.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{value}") } else { value.to_string() };
    format!("\"{}\"", guarded.replace('"', "\"\""))
}

const NEWLINE: &str = if cfg!(windows) { "\r\n" } else { "\n" };

pub fn export_csv(path: &Path, entries: &[HistoryEntry]) -> io::Result<()> {
    let mut out = String::from("\u{FEFF}시간,PC,프로그램,패키지 ID,원본,이전 버전,목표 버전,확인된 버전,결과,종료 코드,세부 정보");
    out.push_str(NEWLINE);
    for h in entries {
        let exit = h.exit_code.map(|c| c.to_string()).unwrap_or_default();
        let cells = [dotnet_time::format(&h.started), h.computer.clone(), h.name.clone(), h.id.clone(), h.source.clone(), h.before.clone(),
            h.target.clone(), h.after.clone(), h.outcome_text().to_string(), exit, h.detail.clone()];
        out.push_str(&cells.iter().map(|c| csv_quote(c)).collect::<Vec<_>>().join(","));
        out.push_str(NEWLINE);
    }
    let mut f = fs::File::create(path)?;
    f.write_all(out.as_bytes())
}
