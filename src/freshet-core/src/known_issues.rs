//! Apps whose update through winget is known to break them right now. Freshet
//! hides each one once, the first time a scan lists it, and shows why in the
//! hidden list. The user can still unhide it. Remove an entry once the app's
//! own installer is fixed.

use crate::model::Package;
use crate::table::same_name;

pub struct KnownIssue {
    pub id: &'static str,
    pub source: &'static str,
    /// Shown on the note icon in the hidden list.
    pub note: &'static str,
}

pub const KNOWN_ISSUES: &[KnownIssue] = &[KnownIssue {
    id: "StablyAI.Orca",
    source: "winget",
    note: "업데이트하면 Orca가 삭제되는 버그가 있습니다. Orca 설치 프로그램이 기존 버전을 지운 뒤 새 버전을 설치하지 못하고도 성공을 알립니다. 새 버전은 Orca 공식 전체 설치본으로 설치하세요.",
}];

pub fn known_issue(id: &str, source: &str) -> Option<&'static KnownIssue> {
    KNOWN_ISSUES.iter().find(|k| same_name(k.id, id) && same_name(k.source, source))
}

pub fn for_package(p: &Package) -> Option<&'static KnownIssue> {
    known_issue(&p.id, &p.source)
}
