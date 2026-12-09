//! Live stage of one update, read from winget's output. winget writes
//! carriage-return progress and can split any message between chunks, so a
//! bounded tail is kept and the UI samples the latest stage.

use std::sync::LazyLock;
use std::time::{Duration, Instant};

use regex::Regex;

use crate::sizes::{self, Amount};
use crate::winget::requires_app_restart;

static INSTALLING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)패키지 설치를 시작|Starting package install|Successfully installed|설치 성공").unwrap());
static VERIFIED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)해시를 확인|installer hash verified").unwrap());
static DOWNLOADING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)다운로드 중|Downloading").unwrap());
static TRANSFER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?P<done>[\d.,]+)\s*(?P<u1>[KMGT]?i?B)\s*/\s*(?P<total>[\d.,]+)\s*(?P<u2>[KMGT]?i?B)").unwrap()
});

/// After this long without new output, the window points at a prompt that may be waiting unseen.
pub const QUIET_WARNING: Duration = Duration::from_secs(10 * 60);

/// The note for an update that has printed nothing new for `quiet`. Nothing is
/// stopped: the 60-minute ceiling still decides when an installer is given up on.
pub fn quiet_note(quiet: Duration) -> Option<&'static str> {
    (quiet >= QUIET_WARNING)
        .then_some("10분 넘게 새 진행 표시가 없습니다. 작업 표시줄에서 Windows 권한 확인 창이나 설치 창이 깜빡이는지 확인하세요. 응답이 없으면 60분이 지난 뒤 실패로 기록합니다.")
}

#[derive(Debug, Clone)]
pub struct UpdateProgress {
    tail: String,
    rank: u8,
    phase: String,
    detail: String,
    /// When output last arrived; a spinner alone doesn't count.
    heard: Instant,
}

impl Default for UpdateProgress {
    fn default() -> Self {
        Self { tail: String::new(), rank: 0, phase: "준비 중".into(), detail: "업데이트 정보를 확인하고 있습니다.".into(), heard: Instant::now() }
    }
}

fn display_size(value: &str, unit: &str) -> String {
    // Ambiguous locale separators are left out, never guessed into a total.
    let Some(amount) = Amount::parse(value) else {
        return "전송량 확인 중".into();
    };
    let first = unit.chars().next().map(|c| c.to_ascii_uppercase()).unwrap_or('B');
    let power = "KMGT".find(first).map(|i| i as u32 + 1).unwrap_or(0);
    let factor: u128 = if unit.contains(['i', 'I']) { 1024 } else { 1000 };
    sizes::format(amount.times(factor.pow(power)))
}

impl UpdateProgress {
    pub fn awaiting_elevation(&mut self) {
        self.set(0, "Windows 권한 확인 대기 중", "Windows 권한 확인 창에서 이번 업데이트를 승인하세요.".into());
    }

    fn set(&mut self, rank: u8, phase: &str, detail: String) {
        if rank >= self.rank {
            self.rank = rank;
            self.phase = phase.into();
            self.detail = detail;
        }
    }

    pub fn feed(&mut self, chunk: &str) {
        if chunk.chars().any(char::is_alphanumeric) {
            self.heard = Instant::now();
        }
        self.tail.push_str(chunk);
        if self.tail.chars().count() > 12_000 {
            let skip = self.tail.chars().count() - 8_000;
            self.tail = self.tail.chars().skip(skip).collect();
        }
        if requires_app_restart(&self.tail) {
            self.set(4, "앱 재시작 필요", "앱을 완전히 종료한 뒤 다시 열어야 업데이트가 적용됩니다.".into());
        } else if INSTALLING.is_match(&self.tail) {
            self.set(3, "설치 중", "설치 프로그램이 작업 중입니다. 별도 설치 창이 열렸다면 안내를 확인하세요.".into());
        } else if VERIFIED.is_match(&self.tail) {
            self.set(2, "설치 파일 확인", "다운로드한 설치 파일의 무결성을 확인했습니다.".into());
        } else if let Some(m) = TRANSFER.captures_iter(&self.tail).last() {
            let detail = format!("{} / {} · winget 전송 표시", display_size(&m["done"], &m["u1"]), display_size(&m["total"], &m["u2"]));
            self.set(1, "다운로드 중", detail);
        } else if DOWNLOADING.is_match(&self.tail) {
            self.set(1, "다운로드 중", "설치 파일을 받고 있습니다. 전송량은 winget이 제공할 때 표시합니다.".into());
        }
    }

    pub fn verify(&mut self) {
        self.set(5, "설치 버전 확인", "목표 버전이 실제로 설치됐는지 확인하고 있습니다.".into());
    }

    /// The stage and its detail, or the quiet note once output has stopped for a while.
    pub fn snapshot(&self) -> (String, String) {
        let quiet = quiet_note(self.heard.elapsed()).filter(|_| self.rank < 5);
        (self.phase.clone(), quiet.map_or_else(|| self.detail.clone(), str::to_string))
    }

    /// Whether the quiet note is showing.
    pub fn is_quiet(&self) -> bool {
        self.rank < 5 && quiet_note(self.heard.elapsed()).is_some()
    }
}
