//! Change notes from `winget show`: the manifest's release notes and their link.

use std::sync::LazyLock;

use regex::Regex;
use url::Url;

/// Labels vary with winget's display language, so both are matched loosely.
static NOTES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^([ \t]*)(?:Release[ \t]+Notes|릴리스[ \t]*(?:정보|노트|메모))[ \t]*:[ \t]*(.*?)[ \t]*$").unwrap());
static NOTES_URL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?im)^[ \t]*(?:Release[ \t]+Notes[ \t]+Url|릴리스[ \t]*(?:정보|노트|메모)[ \t]*URL)[ \t]*:[ \t]*(\S+)[ \t]*\r?$").unwrap());

/// The most a dialog shows; the link has the rest.
const LIMIT: usize = 6000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeNotes {
    pub text: String,
    /// Only http(s) links are offered.
    pub url: Option<Url>,
    /// No notes section was found, so `text` is winget's whole answer.
    pub raw: bool,
}

pub fn parse(show: &str) -> ChangeNotes {
    let url = NOTES_URL.captures(show).and_then(|c| Url::parse(&c[1]).ok()).filter(|u| matches!(u.scheme(), "http" | "https"));
    let lines: Vec<&str> = show.lines().map(|l| l.trim_end_matches('\r')).collect();
    let mut text = None;
    for (i, line) in lines.iter().enumerate() {
        let Some(c) = NOTES.captures(line) else { continue };
        let indent = c[1].chars().count();
        let mut body: Vec<String> = Vec::new();
        if !c[2].is_empty() {
            body.push(c[2].to_string());
        }
        // The block is every following line indented deeper than its label.
        let mut strip = None;
        for next in &lines[i + 1..] {
            let depth = next.chars().take_while(|c| *c == ' ' || *c == '\t').count();
            if next.trim().is_empty() {
                body.push(String::new());
                continue;
            }
            if depth <= indent {
                break;
            }
            let cut = *strip.get_or_insert(depth);
            body.push(next.chars().skip(cut.min(depth)).collect());
        }
        let joined = body.join("\n").trim().to_string();
        if !joined.is_empty() {
            text = Some(joined);
        }
        break;
    }
    let (text, raw) = match text {
        Some(t) => (t, false),
        None if url.is_some() => (String::new(), false),
        None => (show.trim().to_string(), true),
    };
    ChangeNotes { text: shorten(text), url, raw }
}

fn shorten(text: String) -> String {
    if text.chars().count() <= LIMIT {
        return text;
    }
    let mut cut: String = text.chars().take(LIMIT).collect();
    cut.push_str("\n…");
    cut
}
