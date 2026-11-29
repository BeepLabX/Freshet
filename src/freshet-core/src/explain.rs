//! Plain-language reasons for a failed update, from winget's exit code.
//! Codes and meanings: winget-cli doc/windows/package-manager/winget/returnCodes.md.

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
        0x8A150019 => ("관리자 권한 필요", "관리자 권한이 있어야 설치되는 업데이트입니다."),
        0x8A15006D => ("서비스 사용 중", RETRY_LATER),
        0x8A15001E => ("Store 설치 실패", "Microsoft Store 앱에서 직접 업데이트해 보세요."),
        0x8A150108 => ("설치 중 오류", "앱 제작사의 지원 안내를 확인하세요."),
        0x8A150006 | 0x8A150049 | 0x8A150115 => ("설치 프로그램 오류", READ_LOG),
        _ => return None,
    };
    Some(Reason { short, next })
}
