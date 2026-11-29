//! Download sizes in decimal units, rounded the way .NET's "0.#" format rounds.

/// An exact non-negative decimal: `mantissa / 10^scale`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Amount {
    mantissa: u128,
    scale: u32,
}

impl Amount {
    pub fn bytes(bytes: u64) -> Self {
        Self { mantissa: bytes as u128, scale: 0 }
    }

    /// Parses digits with at most one decimal point and nothing else,
    /// like `decimal.TryParse` with only `AllowDecimalPoint`.
    pub fn parse(text: &str) -> Option<Self> {
        let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
        let all = || whole.chars().chain(fraction.chars());
        if whole.len() + fraction.len() == 0 || !all().all(|c| c.is_ascii_digit()) || fraction.len() > 20 || whole.len() > 18 {
            return None;
        }
        let mantissa = all().fold(0u128, |n, c| n * 10 + c.to_digit(10).unwrap() as u128);
        Some(Self { mantissa, scale: fraction.len() as u32 })
    }

    pub fn times(self, factor: u128) -> Self {
        Self { mantissa: self.mantissa.saturating_mul(factor), scale: self.scale }
    }

    fn at_least(self, bytes: u128) -> bool {
        self.mantissa >= bytes.saturating_mul(10u128.pow(self.scale))
    }

    fn is_zero(self) -> bool {
        self.mantissa == 0
    }

    /// Tenths of `self / unit`, rounded half away from zero.
    fn tenths(self, unit: u128) -> u128 {
        let den = unit * 10u128.pow(self.scale);
        (self.mantissa * 20 + den) / (2 * den)
    }
}

/// "66.8 MB", "1 GB", "0 KB" — decimal units, one optional decimal place.
pub fn format(amount: Amount) -> String {
    let (unit_bytes, unit) = if amount.at_least(1_000_000_000) {
        (1_000_000_000, "GB")
    } else if amount.at_least(1_000_000) {
        (1_000_000, "MB")
    } else if amount.at_least(1_000) {
        (1_000, "KB")
    } else {
        (1, if amount.is_zero() { "KB" } else { "B" })
    };
    let tenths = amount.tenths(unit_bytes);
    if tenths.is_multiple_of(10) { format!("{} {unit}", tenths / 10) } else { format!("{}.{} {unit}", tenths / 10, tenths % 10) }
}

pub fn format_bytes(bytes: u64) -> String {
    format(Amount::bytes(bytes))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeState {
    Pending,
    Known(u64),
    Unavailable,
}

/// The footer line for a set of packages' estimated sizes. Unknown sizes are
/// counted next to the known total and never shown as zero.
pub fn summary(sizes: impl IntoIterator<Item = SizeState>) -> String {
    let (mut count, mut total, mut known, mut pending) = (0usize, 0u64, 0usize, 0usize);
    for s in sizes {
        count += 1;
        match s {
            SizeState::Known(b) => {
                known += 1;
                total = total.saturating_add(b);
            }
            SizeState::Pending => pending += 1,
            SizeState::Unavailable => {}
        }
    }
    if count == 0 {
        return "예상 다운로드 —".into();
    }
    let unknown = count - known - pending;
    let mut parts = vec![if known == 0 { "예상 다운로드".to_string() } else { format!("예상 다운로드 약 {}", format_bytes(total)) }];
    if unknown > 0 {
        parts.push(format!("용량 미확인 {unknown}개"));
    }
    if pending > 0 {
        parts.push(format!("조회 중 {pending}개"));
    }
    parts.join(" · ")
}
