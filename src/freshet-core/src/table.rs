//! winget prints fixed-width tables whose columns are aligned by terminal cell
//! width, so Korean names take two cells per character. Port of `WingetTable`.

use std::sync::LazyLock;

use regex::Regex;
use unicode_general_category::{GeneralCategory, get_general_category};

use crate::model::Package;

static ANSI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x1B\[[0-?]*[ -/]*[@-~]").unwrap());

/// Strips terminal colour sequences and backspaces from winget output.
pub fn clean(text: &str) -> String {
    ANSI.replace_all(text, "").replace('\u{8}', "")
}

fn wide(code: u32) -> bool {
    matches!(code,
        0x1100..=0x115F | 0x2329..=0x232A | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF |
        0xFE10..=0xFE19 | 0xFE30..=0xFE6F | 0xFF01..=0xFF60 | 0xFFE0..=0xFFE6 | 0x1F300..=0x1FAFF |
        0x20000..=0x3FFFF)
}

/// Terminal cells taken by one character: 0 for combining marks and format characters.
pub fn char_width(c: char) -> usize {
    match get_general_category(c) {
        GeneralCategory::NonspacingMark | GeneralCategory::Format => 0,
        _ if wide(c as u32) => 2,
        _ => 1,
    }
}

pub fn display_width(text: &str) -> usize {
    text.chars().map(char_width).sum()
}

fn slice(text: &str, start: usize, end: usize) -> String {
    let mut out = String::new();
    let mut position = 0;
    for c in text.chars() {
        if position >= end {
            break;
        }
        if position >= start {
            out.push(c);
        }
        position += char_width(c);
    }
    out.trim().to_string()
}

const KNOWN_HEADERS: [&str; 10] = ["장치 ID", "사용 가능", "이름", "버전", "원본", "Name", "Id", "Version", "Available", "Source"];

fn starts_with_ignore_case(chars: &[char], at: usize, label: &str) -> Option<usize> {
    let mut i = at;
    for l in label.chars() {
        let c = *chars.get(i)?;
        if !c.to_lowercase().eq(l.to_lowercase()) {
            return None;
        }
        i += 1;
    }
    Some(i)
}

/// Char offsets of known column labels that stand alone between whitespace.
/// Compact `list --id --exact` tables can put only one space between labels,
/// and localized labels contain spaces themselves.
fn known_header_starts(chars: &[char]) -> Vec<usize> {
    let mut found = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let free_before = i == 0 || chars[i - 1].is_whitespace();
        let hit = free_before
            .then(|| {
                KNOWN_HEADERS.iter().find_map(|label| {
                    starts_with_ignore_case(chars, i, label)
                        .filter(|&end| end == chars.len() || chars[end].is_whitespace())
                })
            })
            .flatten();
        match hit {
            Some(end) => {
                found.push(i);
                i = end;
            }
            None => i += 1,
        }
    }
    found
}

/// Char offsets of header cells separated by two or more spaces.
fn spaced_header_starts(chars: &[char]) -> Vec<usize> {
    let mut found = Vec::new();
    let mut i = 0;
    'outer: while i < chars.len() {
        if chars[i].is_whitespace() {
            i += 1;
            continue;
        }
        // `i` moves only right before `continue 'outer`, which restarts the scan.
        #[allow(clippy::mut_range_bound)]
        for j in i..chars.len() {
            if chars[j].is_whitespace() {
                continue;
            }
            let at_end = j + 1 == chars.len();
            let gap = chars.get(j + 1) == Some(&' ') && chars.get(j + 2) == Some(&' ');
            if at_end || gap {
                found.push(i);
                i = j + 1;
                continue 'outer;
            }
        }
        i += 1;
    }
    found
}

fn is_separator(line: &str) -> bool {
    let t = line.trim();
    t.len() >= 10 && t.chars().all(|c| c == '-')
}

/// Rows of the tables in `text` with at least `minimum_columns` filled leading cells,
/// and whether any table header was found at all.
pub fn parse(text: &str, minimum_columns: usize) -> (Vec<Vec<String>>, bool) {
    let normalized = clean(text).replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let mut rows = Vec::new();
    let mut starts: Option<Vec<usize>> = None;
    let mut had_table = false;
    for (i, line) in lines.iter().enumerate() {
        if i > 0 && is_separator(line) {
            let header: Vec<char> = lines[i - 1].chars().collect();
            let known = known_header_starts(&header);
            let offsets = if known.len() >= minimum_columns { known } else { spaced_header_starts(&header) };
            let widths: Vec<usize> = offsets.iter().map(|&o| header[..o].iter().copied().map(char_width).sum()).collect();
            if widths.len() < minimum_columns {
                starts = None;
                continue;
            }
            starts = Some(widths);
            had_table = true;
            continue;
        }
        let Some(cols) = &starts else { continue };
        if line.trim().is_empty() {
            continue;
        }
        let cells: Vec<String> = cols
            .iter()
            .enumerate()
            .map(|(n, &s)| slice(line, s, cols.get(n + 1).copied().unwrap_or(usize::MAX)))
            .collect();
        if cells.len() >= minimum_columns && cells[..minimum_columns].iter().all(|c| !c.is_empty()) {
            rows.push(cells);
        }
    }
    (rows, had_table)
}

pub struct Upgrades {
    pub packages: Vec<Package>,
    pub skipped: usize,
    pub had_table: bool,
}

/// Packages from `winget upgrade`. Rows with truncated or malformed cells are
/// counted as skipped rather than guessed.
pub fn upgrades(text: &str) -> Upgrades {
    let (rows, had_table) = parse(text, 5);
    let mut skipped = 0;
    let mut packages: Vec<Package> = Vec::new();
    for c in rows {
        if !is_identifier(&c[1]) || !is_identifier(&c[4]) || c[2].chars().any(char::is_whitespace) || c[3].chars().any(char::is_whitespace) {
            skipped += 1;
            continue;
        }
        if packages.iter().any(|p| p.id == c[1] && p.source == c[4]) {
            continue;
        }
        packages.push(Package { name: c[0].clone(), id: c[1].clone(), installed: c[2].clone(), available: c[3].clone(), source: c[4].clone() });
    }
    Upgrades { packages, skipped, had_table }
}

/// A winget package id or source name that is safe to pass back as one argument.
pub fn is_identifier(value: &str) -> bool {
    !value.trim().is_empty()
        && value.encode_utf16().count() <= 300
        && !value.contains('…')
        && !value.contains("...")
        && !value.starts_with('-')
        && !value.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Case-insensitive comparison of ids and sources, as winget treats them.
pub fn same_name(a: &str, b: &str) -> bool {
    a.chars().flat_map(char::to_uppercase).eq(b.chars().flat_map(char::to_uppercase))
}
