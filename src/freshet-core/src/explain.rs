//! Plain-language reasons for a failed update, from winget's exit code.
//! Codes and meanings: winget-cli doc/windows/package-manager/winget/returnCodes.md;
//! MSIX (0x80073Dxx/0x80073Cxx) and Windows Installer (16xx) codes as winget passes
//! an installer's own code through.

/// Why it failed, in a few words, and what to do next.
pub struct Reason {
    pub short: &'static str,
    pub next: &'static str,
}

const CLOSE_APP: &str = "앱을 완전히 닫고 다시 시도하세요.";
const RETRY_LATER: &str = "잠시 후 다시 시도하세요.";
const CHECK_NETWORK: &str = "인터넷 연결을 확인한 뒤 다시 시도하세요.";
const REFRESH: &str = "새로고침해서 지금 설치된 버전을 확인하세요.";
const BY_HAND: &str = "앱 제작사의 안내에 따라 직접 업데이트하세요.";
const READ_LOG: &str = "원본 로그에서 설치 프로그램이 남긴 내용을 확인한 뒤 다시 시도하세요.";
const AS_ADMIN: &str = "관리자 권한 설치는 Freshet 2.3(모든 사용자용 설치)에서 지원합니다. Freshet 2.3을 설치하거나 앱을 직접 업데이트하세요.";

const ADMIN_OR_LOG: &str = "모든 사용자용으로 설치된 앱은 관리자 권한이 있어야 바꿀 수 있습니다. 관리자 권한 설치는 Freshet 2.3(모든 사용자용 설치)에서 지원합니다. 그래도 실패하면 원본 로그를 확인하세요.";
/// The same failures when the attempt already had administrator rights.
pub const ELEVATED_STILL_FAILED: &str = "관리자 권한으로도 실패했습니다. 앱을 완전히 닫고 PC를 다시 시작한 뒤 다시 시도하세요. 계속되면 원본 로그에서 설치 프로그램이 남긴 내용을 확인하세요.";

/// Windows Installer and winget codes that a machine-wide install gives when run
/// without administrator rights, though other causes give them too:
/// 1603 (fatal error), 1925/1730 (needs admin to install/remove),
/// MSI install failed, and running the old version's uninstaller failed.
pub fn may_need_admin(code: i32) -> bool {
    matches!(code as u32, 1603 | 1925 | 1730 | 0x8A150049 | 0x8A150030)
}

/// winget's "command requires administrator privileges".
const REQUIRES_ADMIN: u32 = 0x8A150019;
/// ERROR_PACKAGED_SERVICE_REQUIRES_ADMIN_PRIVILEGES: an MSIX package with a
/// system service (WSL, for one) installs only from an elevated process.
const PACKAGE_REQUIRES_ADMIN: u32 = 0x80073D28;

/// The update can only install with administrator rights, so the next try runs elevated.
pub fn needs_admin(code: i32) -> bool {
    matches!(code as u32, REQUIRES_ADMIN | PACKAGE_REQUIRES_ADMIN)
}

/// A reason for winget's exit code, or `None` when the code isn't one of the known failures.
pub fn exit_code(code: i32) -> Option<Reason> {
    let (short, next) = match code as u32 {
        0x8A150101 => ("앱이 실행 중", CLOSE_APP),
        0x8A150103 => ("파일이 사용 중", "이 앱과 관련된 프로그램을 모두 닫고 다시 시도하세요."),
        0x8A150111 => ("다른 프로그램이 사용 중", "이 앱을 쓰는 다른 프로그램을 닫고 다시 시도하세요."),
        0x8A150102 => ("다른 설치가 진행 중", "다른 설치가 끝난 뒤 다시 시도하세요."),
        0x8A150105 => ("저장 공간 부족", "디스크 공간을 비운 뒤 다시 시도하세요."),
        0x8A150106 => ("메모리 부족", "다른 프로그램을 닫고 다시 시도하세요."),
        0x8A150107 => ("인터넷 연결 필요", CHECK_NETWORK),
        0x8A150008 => ("내려받기 실패", CHECK_NETWORK),
        0x8A150011 => ("설치 파일 검증 실패", "내려받은 파일이 winget에 등록된 값과 달라 설치하지 않았습니다. winget 목록이 고쳐진 뒤 다시 시도하세요."),
        0x8A15010A => ("PC 다시 시작 필요", "PC를 다시 시작한 뒤 다시 시도하세요."),
        0x8A15010C => ("설치 취소됨", "설치 창에서 취소되었습니다. 원하면 다시 시도하세요."),
        0x8A15010D => ("다른 버전이 설치됨", REFRESH),
        0x8A15010E => ("더 높은 버전이 설치됨", REFRESH),
        0x8A15002B => ("적용할 업데이트 없음", REFRESH),
        0x8A15010F => ("조직 정책으로 차단", "이 PC의 관리자에게 문의하세요."),
        0x8A150104 => ("필요한 구성 요소 없음", READ_LOG),
        0x8A150110 => ("구성 요소 설치 실패", READ_LOG),
        0x8A15006B => ("구성 요소 내려받기 실패", CHECK_NETWORK),
        0x8A150113 => ("이 PC에서 지원 안 함", "이 앱은 이 Windows에서 업데이트할 수 없습니다."),
        0x8A150114 => ("덮어쓰기 업데이트 미지원", BY_HAND),
        0x8A15008E => ("설치 방식이 바뀜", BY_HAND),
        0x8A150010 => ("맞는 설치 파일 없음", "이 PC에 맞는 설치 파일이 아직 없습니다. 나중에 다시 확인하세요."),
        0x8A150068 => ("버전 고정됨", "winget에서 이 앱의 버전 고정(pin)을 풀어야 업데이트됩니다."),
        REQUIRES_ADMIN | PACKAGE_REQUIRES_ADMIN => ("관리자 권한 필요", AS_ADMIN),
        0x80070005 => ("접근 거부", "백신 프로그램이 설치를 막았거나 관리자 권한이 필요할 수 있습니다. 관리자 권한 설치는 Freshet 2.3(모든 사용자용 설치)에서 지원합니다."),
        0x80073D02 => ("앱이 실행 중", CLOSE_APP),
        0x80073CF3 => ("필요한 구성 요소 없음", READ_LOG),
        0x80073CFB => ("같은 버전이 이미 있음", REFRESH),
        0x80073D06 => ("더 높은 버전이 설치됨", REFRESH),
        0x80070070 => ("저장 공간 부족", "디스크 공간을 비운 뒤 다시 시도하세요."),
        1602 => ("설치 취소됨", "설치 창에서 취소되었습니다. 원하면 다시 시도하세요."),
        1618 => ("다른 설치가 진행 중", "다른 설치가 끝난 뒤 다시 시도하세요."),
        1638 => ("다른 버전이 설치됨", REFRESH),
        1925 | 1730 => ("관리자 권한 필요", ADMIN_OR_LOG),
        1603 => ("설치 프로그램 오류", ADMIN_OR_LOG),
        0x80073CF9 => ("설치 프로그램 오류", READ_LOG),
        0x8A150049 => ("MSI 설치 실패", ADMIN_OR_LOG),
        0x8A150030 => ("이전 버전 제거 실패", ADMIN_OR_LOG),
        0x8A15006D => ("서비스 사용 중", RETRY_LATER),
        0x8A15001E => ("Store 설치 실패", "Microsoft Store 앱에서 직접 업데이트해 보세요."),
        0x8A150108 => ("설치 중 오류", "앱 제작사의 지원 안내를 확인하세요."),
        0x8A150006 | 0x8A150115 => ("설치 프로그램 오류", READ_LOG),
        _ => return None,
    };
    Some(Reason { short, next })
}
