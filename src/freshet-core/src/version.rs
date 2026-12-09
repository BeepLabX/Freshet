//! Conservative check that an installed version reached the target.

use std::cmp::Ordering;

fn known(value: &str) -> bool {
    let lower = value.to_lowercase();
    !value.is_empty() && !["unknown", "알 수 없음", "<", ">", "…"].iter().any(|x| lower.contains(x))
}

fn normalize(value: &str) -> &str {
    value.trim().trim_start_matches(['v', 'V'])
}

fn numeric_parts(value: &str) -> Option<Vec<&str>> {
    let parts: Vec<&str> = value.split('.').collect();
    parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())).then_some(parts)
}

fn compare_digits(a: &str, b: &str) -> Ordering {
    let (a, b) = (a.trim_start_matches('0'), b.trim_start_matches('0'));
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

fn compare_numeric(a: &str, b: &str) -> Option<Ordering> {
    let (a, b) = (numeric_parts(normalize(a))?, numeric_parts(normalize(b))?);
    for i in 0..a.len().max(b.len()) {
        let ord = compare_digits(a.get(i).copied().unwrap_or("0"), b.get(i).copied().unwrap_or("0"));
        if ord.is_ne() {
            return Some(ord);
        }
    }
    Some(Ordering::Equal)
}

pub(crate) fn strictly_newer(candidate: &str, installed: &str) -> bool {
    compare_numeric(candidate, installed) == Some(Ordering::Greater)
}

/// True when `after` equals `target`, or both are plain dotted numbers and
/// `after` is not lower. Prerelease and vendor versions are never ordered.
pub fn target_reached(after: &str, target: &str) -> bool {
    if !known(after) || !known(target) {
        return false;
    }
    let (after, target) = (normalize(after), normalize(target));
    if after.to_lowercase() == target.to_lowercase() {
        return true;
    }
    compare_numeric(after, target).is_some_and(|ord| !ord.is_lt())
}
