# Freshet 관리자 권한 브로커의 설치와 실행

**권고안은 D다.** v2.2.1의 단건 승격과 v2.3의 일괄 승격에서 사용자별 설치본을 다시 실행하는 경로를 먼저 닫는다. 사용자별 Velopack 배포에서는 일반 권한 업데이트를 제공한다. 일괄 승인이 필요한 사용자는 모든 사용자용 MSI를 선택한다. MSI는 일반 권한 UI와 작은 전용 브로커를 관리자만 변경할 수 있는 위치에 설치한다. 브로커는 배치마다 한 번 승인을 받고 종료하며, 설치·교체·제거는 Windows Installer가 담당한다.

**인증서 구매 판단.** 조직이 이미 신뢰하는 관리 배포 경로와 독립적으로 고정한 릴리스 키가 있으면 Authenticode 인증서 없이 D를 운영할 수 있다. 일반 사용자에게 직접 배포하고 UAC에서 Freshet 게시자를 식별하게 하려면 인증서를 구입해 MSI와 실행 파일에 서명하는 쪽을 권한다. 인증서를 구입해도 보호 경로와 최초 설치 검증은 필요하다. 둘 다 준비할 수 없는 환경에서는 일반 권한 모드만 출시한다.

## 현재 신뢰 경계

| 확인한 구현 | 보장 범위 |
| --- | --- |
| 2.2.1의 `src/freshet-core/src/process.rs`에 있는 `elevated::run` 계열 코드와 `--elevated-upgrade`, v2.3 작업 트리의 `src/freshet-app/src/backend.rs`에 있는 `launch`와 `--elevated-batch` | 두 경로 모두 `current_exe()`를 `ShellExecuteExW`의 `runas` 대상으로 넘긴다. 사용자별 설치 위치는 `%LOCALAPPDATA%\BeepLabX.Freshet`이다. v2.3의 프로세스 핸들·파이프 검사는 이미 실행된 이미지의 출처를 증명하지 못한다. [v2.3 승격 설계](elevation.md) |
| `tools/feed-sign`, `release/update-key.pub`, `src/freshet-core/src/feed.rs`, `src/freshet-app/src/selfupdate.rs`, `.github/workflows/release.yml` | 릴리스 시 서명하는 것은 `releases.win.json` 원문이다. 릴리스 빌드가 내장 공개 키로 서명을 검사하고, SHA-256이 있는 패키지를 Velopack이 다운로드·검증한다. 설치 후 디스크에 있는 PE, 최초 Setup.exe, 새 MSI·독립 브로커는 이 절차만으로 실행 시점에 인증되지 않는다. [릴리스 키와 산출물](../../release/README.md) |

공격자는 로그인한 사용자와 같은 중간 무결성으로 임의 코드를 실행한다. 사용자 파일·HKCU·환경 변수·UI의 표시와 인자를 바꾸고 독자적으로 UAC를 요청할 수 있다. 관리자 토큰, Windows 보호 디렉터리에 대한 쓰기 권한, 릴리스 서명 키는 없다. OS와 사전에 확보한 관리자 배포 경로를 신뢰한다. 목표는 **정상 Freshet 승인에서 선택되는 관리자 코드와 그 종속 파일을 이 공격자가 정하지 못하게 하는 것**이다. 감염된 UI가 전혀 다른 프로그램의 승인을 유도하거나 허용된 작업을 요청하는 위험은 남는다. UAC의 게시자는 배치 안의 개별 패키지나 사용자 의사를 인증하지 않는다. [Windows UAC 동작](https://learn.microsoft.com/en-us/windows/security/application-security/application-control/user-account-control/how-it-works)

| 공격 경로 | 현재 또는 잘못 설계했을 때의 결과 | 권고안의 차단 조건 |
| --- | --- | --- |
| EXE 교체 | 사용자 소유 디렉터리에서 다음 실행의 이미지를 바꿀 수 있다. 원래 앱 아이콘과 사용자 승인이 있어도 관리자 코드가 달라진다. | OS Known Folder API로 네이티브 Program Files의 고정 위치를 구한다. MSI가 폴더와 파일을 관리자/SYSTEM 소유로 만들고 일반 사용자에게 읽기·실행만 준다. 조상 폴더의 자식 삭제·이름 변경, 개체 소유권·DACL 변경도 금지해야 한다. 기존 경로의 소유자·유효 권한·재분석 지점이 기대와 다르면 설치/승격을 중단한다. |
| DLL 및 검색 경로 | 서명된 EXE도 사용자 폴더의 DLL을 로드하면 그 코드가 관리자 권한을 얻는다. 정적 import는 Rust `main` 전에 해석된다. | 단독 네이티브 EXE에 시스템 DLL만 정적 import하도록 빌드하고 전이 의존성과 delay-load를 검사한다. 지원 OS에서 `/DEPENDENTLOADFLAG:0x800`을 적용하고 런타임도 System32로 제한한다. 사설 DLL이 필요해지면 MSI 보호 파일로 포함해 별도 검토한다. 로더 경로가 바뀌는 OS·아키텍처는 실측 후 지원한다. [정적 import 검색 설정](https://learn.microsoft.com/en-us/cpp/build/reference/dependentloadflag?view=msvc-170), [DLL 검색 보안](https://learn.microsoft.com/en-us/windows/win32/desktop/dlls/dynamic-link-library-security) |
| 설정·환경·작업 디렉터리 | 절대 EXE 경로라도 자식이 PATH·프로필·사용자 설정으로 코드나 설치 소스를 선택하면 승격에 이용될 수 있다. 특권 로그나 임시 파일의 목적지를 UI가 지정하는 것도 위험하다. | 시작 작업 디렉터리와 자식 CWD는 OS API로 구한 보호 디렉터리로 지정한다. 사용자 PATH, TEMP, 프로필, 테스트용 경로·피드 재지정을 신뢰하지 않는다. 자식에 필요한 환경을 허용 목록으로 구성하고, 특권 임시 공간은 제한된 DACL로 새로 만든다. 브로커는 HKCU/사용자 설정을 실행 정책으로 쓰지 않는다. 사용자의 WinGet 설정·원본·하위 설치기가 실행 경로를 바꿀 수 있는 조합은 검증할 때까지 제외한다. |
| 업데이트 경로 | 다운로드 직후 검사해도 사용자 캐시에서 다시 열면 검사한 파일과 실행 파일이 달라질 수 있다. 이전의 취약한 정상 서명본도 재생할 수 있다. | MSI와 그 내부 파일을 하나의 승인된 릴리스로 묶는다. 보호된 설치 주체가 **보호 디렉터리에 완전히 복사한 결과물**의 제품·용도·플랫폼·해시·버전을 검사한 후 동일한 보호 파일을 설치한다. 배포 정책에 허용 버전 하한을 둔다. 키나 허용 버전을 사용자 설정에서 읽지 않는다. |
| 최초 설치 | 설치 전에는 보호 브로커도 내장 키도 없다. 교체된 UI가 내놓은 설치기·검증기·공개 키를 처음 받아들이면 TOFU이며, 이미 침해된 장치에서는 최초 UAC 한 번으로 공격자가 승격될 수 있다. | 관리자 배포 시스템에 사전에 고정한 키/해시와 보호 스테이징을 사용한다. 직접 배포는 아래 B의 독립된 관리자 검증 절차를 사용한다. 최초 기준점을 독립적으로 확보할 수 없으면 사용자 설치본의 일괄 승인 기능을 닫아 둔다. |

경로 검사는 설치 관리자가 보호된 부모 아래 새 개체를 직접 만들 때부터 적용한다. 사용자 제공 임시 파일을 이동해 소유자·ACL·하드링크를 가져오지 않는다. 기존 개체가 있으면 핸들로 실제 볼륨·파일·부모와 재분석 여부를 확인하고, 검증부터 실행까지 일반 사용자가 파일이나 조상을 교체할 수 없어야 한다. 문자열 접두어 검사나 UI가 계산한 해시만으로 이 조건을 충족할 수 없다.

## 배포안 비교

횟수는 같은 계정의 분할 토큰, 보안 데스크톱과 일반적인 동의 정책을 전제로 한 **Freshet 작업에 대한 승인 요청 수**다. 설치 관리자가 별도로 여는 창, 관리 시스템이 이미 가진 토큰, 자동 거부·별도 자격 증명 정책에 따라 사용자가 보는 창 수는 달라진다. 일반 권한 항목만 처리하는 Freshet 배치는 모두 0회다. [UAC 정책과 기본값](https://learn.microsoft.com/en-us/windows/security/application-security/application-control/user-account-control/settings-and-configuration/)

| 안 | 최초 신뢰와 첫 사용 | 앱/브로커 갱신 및 이후 UAC | 난이도와 주된 잔여 위험 |
| --- | --- | --- | --- |
| A. 사용자별 UI + Program Files 브로커, Ed25519 자체 교체 | 독립적으로 신뢰한 설치기가 먼저 승격되어 보호 사본을 검증·설치하고 같은 토큰으로 첫 배치를 실행해야 총 1회다. 사용자별 UI/동봉 무서명 설치기를 먼저 승격하면 TOFU이며 채택 불가다. | UI 갱신 0회. 호환 브로커는 배치당 1회. 보호된 기존 브로커가 새 브로커를 검증해 다음 배치용으로 설치하면 해당 배치의 추가 UAC는 0회, 독립 정비는 1회다. 필수 보안 수정 전에는 이전 브로커가 배치를 실행하지 않는다. | 높음. 최초 신뢰를 따로 제공해야 하며, 모든 컴퓨터에 특권 업데이트 코드와 복구 절차가 새로 생긴다. |
| B. Authenticode + 보호된 Windows 검증 수단 | 사전 배포한 관리자 정책/검증 절차에 제품과 게시자 키를 고정한다. 보호된 Windows 암호화 라이브러리로 검사한다. 관리자가 검증·설치를 한 세션에서 하면 설치 1회, 이후 첫 배치 1회다. 신뢰된 전용 설치기가 배치까지 처리하는 A와 결합할 때만 총 1회가 가능하다. | D와 결합하면 브로커가 바뀌는 MSI당 1회, 배치당 1회. A와 결합하면 A와 같은 횟수에 Authenticode 검사를 추가한다. 사용자별 UI만 갱신하면 0회다. | 중상. 인증서·타임스탬프·갱신·폐기 운영이 필요하다. 검증을 생략할 수 있는 UI나 범용 Microsoft 실행기를 먼저 승격하면 보호 효과가 없다. |
| C. 보호된 WinGet/시스템 프로그램만 직접 승격 | Windows와 관리자 범위 App Installer의 보호된 패키지 등록이 최초 기준점이다. Freshet 브로커 TOFU는 없다. 시스템 API에서 위치와 패키지 ID·게시자를 확인한다. 사용자 실행 별칭은 제외한다. | Freshet 갱신 0회. WinGet은 OS/App Installer 배포 경로로 갱신한다. 직접 `runas`를 N개 호출하면 일반적으로 N회다. | 파일 교체 차단은 낮음, 동등한 일괄 정책·진행률 제공은 높음. 범용 WinGet/시스템 프로그램은 변조된 호출자가 고른 인자를 받으므로 엄격한 배치 경계를 제공하지 못한다. |
| D. 모든 사용자용 MSI에서만 일괄 승인 **(권고)** | 신뢰된 관리자 배포가 검증한 MSI를 Program Files에 설치한다. TOFU가 아니다. 일반 PC의 임의 다운로드·무검증 MSI는 TOFU이므로 제외한다. 대화형 설치 1회와 첫 배치 1회가 서로 구분된다. | 해당 배포의 UI와 브로커를 MSI 한 트랜잭션으로 갱신할 때 1회, 별도 배치 1회. 관리 도구가 설치하면 설치·갱신의 대화형 UAC는 0회다. Velopack UI 갱신은 0회이며 MSI 산출물에는 적용하지 않는다. | 중상. 두 설치 채널의 버전·복구·공존 테스트가 필요하다. 브로커의 자체 패치 권한은 사라지지만 MSI의 원본·복구·게시자 정책이 신뢰 경계에 들어간다. |

### 설치·마이그레이션·복구에서 생기는 차이

- **A** — 갱신 후보는 사용자 권한에서 내려받을 수 있다. 보호 브로커는 크기를 제한한 바이트를 관리자 전용의 새 파일로 받은 뒤, 기존 `feed::verify`와 내장 릴리스 키로 전용 매니페스트 원문을 검증한다. 서명 범위에는 고정된 제품·역할·CPU·채널·프로토콜·단조 증가 세대·정확한 길이와 SHA-256을 넣는다. 다른 서명 데이터의 재사용, 미리보기 혼입, 이전 세대 재설치를 거부한다. 임의 URL·출력 경로·아카이브 추출을 허용하지 않는다. 실행 중 EXE 덮어쓰기는 피한다. 보호 경로의 작은 고정 실행기와 버전별 이미지, 관리자 전용 활성 버전 상태를 두고 잠금 아래 새 슬롯 검증 후 원자적으로 전환한다. 중단 시 이전 허용 버전을 유지하고 취약·폐기 세대는 직접 실행할 수 없게 제거하거나 실행을 차단한다. 고정 실행기 자체 손상·키 유출은 독립 설치기로 복구한다. 1.x·기존 Velopack 사용자는 새 UI로 이동한 뒤 명시적으로 설치한다. 사용자별 제거와 분리한 관리자 제거(대화형 1회)로 마지막 사용자의 추정에 따른 공유 브로커 삭제를 막는다.
- **B** — `System32\wintrust.dll`의 `WinVerifyTrust(WINTRUST_ACTION_GENERIC_VERIFY_V2)` 결과가 0인 경우만 인정하고, 검증한 서명자의 공개 키 SHA-256 또는 인증서 SHA-256 지문을 관리자 정책의 허용 목록과 대조한다. 체인·코드 서명 용도·신뢰 가능한 타임스탬프와 폐기 상태를 정책에 포함한다. 폐기 상태를 확인할 수 없으면 신규 설치·갱신을 보류한다. 키 교대는 미리 인증한 새 지문을 보호 정책에 추가한 뒤 이전 지문을 해제한다. **검사를 강제할 주체가 필요하다.** 신뢰된 관리 에이전트가 보호 위치에서 검증하고 같은 경로의 설치를 수행하거나, 독립적으로 시작한 관리자 세션이 보호된 OS 도구와 별도로 입수한 핀을 사용한다. 같은 사용자 UI가 PowerShell 검증 명령·스크립트·예상 지문을 전부 정하거나 결과를 받은 후 사용자 경로를 다시 `runas`하는 방식은 탈락이다. 기본 UAC는 특정 Freshet 지문을 강제하지 않는다. 일반 사용자가 보안 데스크톱의 정확한 게시자를 보고 승인하는 절차는 오인 위험을 낮추지만 이런 강제 정책과 같은 보장을 주지 않는다. 1.x·기존 사용자는 신뢰된 설치 채널에서 첫 서명본을 받는다. 제거는 보호된 설치 제품의 제거(대화형 1회), 복구는 같은 정책을 통과한 MSI 재설치로 한다. 잘못된 핀이나 만료에 따른 서비스 중단 가능성이 있다. [WinVerifyTrust 반환값](https://learn.microsoft.com/en-us/windows/win32/api/wintrust/nf-wintrust-winverifytrust), [MSI 서명 범위](https://learn.microsoft.com/en-us/windows/win32/msi/digital-signatures-and-windows-installer)
- **C** — UAC에는 Freshet 대신 App Installer/Windows 구성 요소에 해당하는 이름·게시자가 보일 수 있다. 실제 문자열은 OS·언어·버전에 따라 확인한다. “Microsoft라고 뜨면 승인”을 가르치면 다른 프로그램이 띄운 요청까지 승인하기 쉽다. `ShellExecuteExW`의 프로세스 핸들은 종료 감지에 쓰고, 진행률은 이용 가능한 공식 진행 이벤트나 일반 권한 후속 조회로 받는다. 그런 채널이 없으면 ‘실행 중’과 확인된 종료 상태만 표시한다. stdout을 얻으려고 승격 셸이나 사용자 지정 출력 파일을 추가하지 않는다. `winget upgrade --all`은 선택 목록과 의미가 다르고, 호출자가 고른 매니페스트나 옵션까지 받는 실행기는 대상 독립 검증을 충족하지 않는다. 이 안의 안전한 축소형은 Freshet을 일반 권한으로 실행하고 각 설치기의 자체 UAC에 맡기는 방식이다. 1.x·기존 사용자는 새 UI로 일반 업데이트를 계속하고 과거 승격 설정을 실행하지 않는다. 별도 제거 대상은 없으며 App Installer가 없거나 검증에 실패하면 일반 모드에서 사유를 표시한다. [WinGet upgrade의 입력 범위](https://learn.microsoft.com/en-us/windows/package-manager/winget/upgrade), [ShellExecuteEx의 실행 방식](https://learn.microsoft.com/en-us/windows/win32/shell/launch)
- **D** — 관리자는 감염된 사용자 세션과 독립된 관리 콘솔/배포 시스템에서 공식 MSI를 확보하고, 사전에 고정한 Ed25519 공개 키로 전용 릴리스 매니페스트와 MSI 해시·허용 버전을 검증한다. 관리자만 쓸 수 있는 원본 저장소나 스테이징을 설치 완료까지 유지한다. 인증서가 있으면 B의 검증을 추가한다. MSI는 per-machine 설치만 제공하며 내부 CAB에 파일을 담고 사용자 제공 transform·패치·원본 경로·설치 위치 재지정을 관리 배포에서 허용하지 않는다. 사용자 쓰기 가능 경로의 실행이나 특권 custom action 없이 표준 설치 작업을 사용한다. 복구·제거·업그레이드에도 검증된 원본과 보호된 MSI 캐시를 사용한다. `AlwaysInstallElevated` 정책은 필요 없다. 제거는 Windows 설치된 앱 또는 조직 관리에서 수행(대화형 관리자 작업 1회)하고, 다른 사용자 프로필에 있는 설정·이력은 건드리지 않는다. [Windows Installer 원본 관리](https://learn.microsoft.com/en-us/windows/win32/msi/managing-installation-sources), [Windows Installer 롤백](https://learn.microsoft.com/en-us/windows/win32/msi/rollback-installation)

인증서 없는 D에서는 관리자가 미리 배포한 실제 브로커도 UAC에서 ‘알 수 없는 게시자’로 표시될 수 있다. 공격자가 따로 띄운 비슷한 요청을 사용자가 구분하기 어렵다는 비용이 남는다. 조직의 실행 정책으로 허용 파일을 강제할 수 있는지 확인하고, 그런 환경이 없는 일반 사용자에게 모르는 게시자를 승인하라고 안내하지 않는다. 인증서가 있다면 공지한 게시자명과 설치 위치를 확인할 수 있게 한다. 인증서·릴리스 키 유출 또는 관리자 자체의 침해에는 이 파일 보호 설계 밖의 키 폐기와 관리 배포 복구가 필요하다. [UAC의 게시자 표시](https://learn.microsoft.com/en-us/windows/security/application-security/application-control/user-account-control/how-it-works), [App Control 실행 정책](https://learn.microsoft.com/en-us/windows/security/application-security/application-control/app-control-for-business/design/select-types-of-rules-to-create)

## D에서 브로커가 할 일

1. **배치 하나를 연다.** MSI의 고정된 `FreshetBroker.exe`만 승격한다. 브로커는 머신 설치·버전 하한·보호 경로·토큰을 확인하고, 로컬 전용 파이프에서 v2.3의 로그인 SID, PID·생성 시각·세션, 프로세스 핸들 양방향 대조와 길이 제한을 재사용한다. 요청 프로세스가 같은 머신 설치의 UI 이미지인지 핸들과 보호 경로로 확인한다. 중간 무결성 UI 자체는 침해될 수 있으므로 이 검사는 작업 허가의 근거가 될 수 없다. 다른 계정의 관리자 자격 증명, 프로토콜 불일치, 끊긴 연결은 실행을 중단한다.
2. **허용된 업데이트를 독립적으로 판정한다.** 병행 개발 중인 검증 로직을 브로커 안에서 호출한다. 이미 머신 범위로 설치된 앱, 허용 카탈로그, 현재 제공 버전, 지원 설치기라는 사실을 보호된 WinGet·머신 상태로 실행 직전에 재확인한다. 확인할 수 없는 항목은 실행하지 않는다. 요청에는 제한된 식별자·모드·순서만 둔다. 소스 주소, 로컬 매니페스트, 임의 명령·추가 인자·환경·파일 경로는 프로토콜에 넣지 않는다. 승인 뒤 실행할 대상 목록은 불변으로 유지한다.
3. **고정된 자식만 실행하고 결과를 반환한다.** 등록된 Microsoft App Installer의 실제 보호 경로에서 WinGet을 실행한다. 확인한 대상에 대해 브로커가 직접 인자 배열을 구성한다. UI로 보내는 이벤트는 항목 번호·진행·종료 결과로 제한한다. 취소·시간 초과·UI 소멸 때에는 다음 항목을 시작하지 않고 세션을 닫는다. 로그·설정·이력은 일반 권한 UI가 기록한다. 브로커에는 네트워크 다운로더, 자체 업데이트, Slint/Velopack 시작 훅, 플러그인, 설치/제거 명령, 범용 프로세스 실행, 서비스·예약 작업·상시 특권 IPC가 필요하지 않다.

## 구현 순서와 출시 판정

| 단계 | 후속 구현의 영향 파일 | 완료 조건 |
| --- | --- | --- |
| 1. 기존 승격 차단 | `src/freshet-core/src/{process,engine}.rs`, `src/freshet-app/src/{main,backend,app}.rs`, `src/freshet-app/ui/app.slint` | 2.2.1 긴급 수정과 v2.3 양쪽에서 일괄·단건·재시도·저장된 관리자 설정을 따라가도 사용자 경로 `runas` 호출이 0회다. 일반 앱은 계속 처리하고 관리자 전용 항목에는 사유를 표시한다. 수정본이 배포·적용되기 전의 구버전은 여전히 취약하므로 해당 사용자는 Freshet 승격 요청을 거절하도록 릴리스 공지한다. |
| 2. 브로커 분리 | `src/freshet-app` 아래 전용 Rust 바이너리와 Windows 어댑터, `src/freshet-app/{Cargo.toml,build.rs}`, v2.3의 `src/freshet-core/src/elevation.rs`·`winget.rs`·`process.rs` | 순수 정책은 core, Windows IPC·로더·토큰은 app 하위에 둔다. 일반 UI 훅 없이 진입하고 실제 PE import를 확인한다. 보호된 머신 배포 식별과 프로토콜이 일치할 때만 머신 UI에서 기능이 열린다. Velopack UI는 같은 PC에 MSI가 있어도 기능을 제공하지 않는다. |
| 3. MSI와 릴리스 구성 | 새 MSI 정의와 `scripts/package.ps1`, `.github/workflows/{release,ci,selfupdate}.yml`, `tools/feed-sign`, `src/freshet-core/src/feed.rs`, `release/`, `src/freshet-app/src/selfupdate.rs` | MSI 전용 서명 매니페스트는 A와 같은 제품·역할 구분에 MSI 최종 바이트의 해시를 담고 기존 Ed25519 도구로 서명한다. Authenticode 사용 시 EXE 서명 → MSI 패키징·서명 → 최종 해시·Ed25519 서명 순서다. MSI는 Velopack 설치 훅·자동 갱신을 시작하지 않는다. CI는 테스트용 키를 구분하고 실제 서명 키는 배포 비밀 저장소에서만 사용한다. |
| 4. 전환·공존·제거 | `src/freshet-app/src/{app,main,selfupdate}.rs`, MSI 정의, `scripts/compat-1x.ps1`, 사용자 문서 | 1.x 소스에는 기능을 추가하지 않는다. 1.x/Velopack 실행을 끝낸 뒤 MSI를 명시적으로 선택한다. 기존 사용자 프로필에서 일반 권한 UI만 설정·이력을 연다. 원본 보존, 기존 단일 인스턴스 규칙, 설치 채널별 바로 가기·제거 항목을 확인한다. 이전 UI·설치 폴더를 MSI가 승격해서 실행하거나 자동 삭제하지 않는다. 구버전 제거는 사용자에게 별도 선택으로 제공한다. |
| 5. 검증과 배포 | `src/freshet-core/src/tests.rs`, Windows 어댑터 테스트, `src/freshet-app/src/preview.rs`, CI 일회용 Windows VM | 아래 기준을 통과한 사전 릴리스를 먼저 확인한 후 정식 릴리스를 게시한다. 대상 검증을 포함한 브로커가 준비되지 않았으면 1단계의 일반 모드로 출시한다. |

**테스트.** 이 문서는 설계이며 아래 항목은 구현 후의 합격 기준이다.

- 개발 PC에서는 `cargo test -p freshet-core --features net`과 일반 권한 어댑터 모의를 실행한다. 다른 키·용도·CPU, 오래된 세대, 변조한 최종 바이트, 불일치한 프로토콜·계정·피어, 불안전한 ACL/재분석 지점이 주어지면 승인 또는 자식 실행 수가 각각 해당 단계에서 0인지 검사한다. 가짜 WinGet으로 정상 혼합 배치의 승인 요청 1회, 취소 시 관리자 자식 0개, 진행·종료·이력 한 번 기록을 확인한다. `cargo run -p freshet -- --preview`로 비활성 사유와 취소 이후 일반 항목 진행을 확인한다.
- **CI 일회용 Windows VM**에서만 실제 Freshet 설치·갱신·복구·제거를 검증한다. `scripts/selfupdate-e2e.ps1`은 기존 Velopack 전용 검증으로 유지하고 MSI 설치·업그레이드 검증을 별도로 둔다. 테스트 키와 모의 설치 대상만 쓰며 실제 패키지 업그레이드는 하지 않는다. 새 설치, 기존 1.x/Velopack과 공존, 두 사용자, 잠긴 파일/재부팅, 실패 주입과 재시도, 제거 후 사용자별 데이터 보존을 확인한다. 1.x 설정 형식에 영향이 있으면 `scripts/compat-1x.ps1`로 원본과 읽기 호환을 검증한다.
- 스냅샷이 있는 **동일한 CI 일회용 VM의 대화형 세션**에서 보안 데스크톱의 실제 이름·게시자·경로, 첫 설치와 배치의 승인 횟수, 거절, 다른 계정 자격 증명 거부를 수동 확인한다. 일반 사용자 토큰으로 EXE·DLL·부모 디렉터리의 쓰기/삭제/이름 변경이 거부되는지 점검한다. 사용자별 UI 파일 교체를 모의해도 승인된 이미지가 고정된 보호 EXE인지, 오염된 PATH·CWD·설정에서 실제 로드 모듈이 허용 위치인지 OS 추적으로 확인한다. 설치 실행은 보호된 가짜 WinGet을 쓰는 테스트 전용 빌드에서만 모의하고, 배포 빌드에서는 실제 모듈·경로·읽기 전용 조회까지만 확인한다.

**롤백.** MSI 갱신 중 중단되면 Windows Installer의 롤백을 사용하고 다음 실행에서 UI·브로커의 설치 상태와 호환 버전을 다시 확인한다. 일치하지 않으면 일반 모드만 연다. 보안 결함이 발견되면 배포 관리자가 머신 정책으로 브로커 실행을 차단하고 수정 MSI를 배포하거나 제품을 제거한다. 기능 롤백은 마지막으로 검증한 안전한 동작을 더 높은 릴리스 세대로 다시 패키징한다. 취약한 구버전 MSI·브로커나 예전 `current_exe` 승격으로 되돌아가지 않는다. 불완전한 제3자 패키지 작업은 재조회한 뒤 사용자가 다시 선택한다.

**결정할 사항.** 조직 관리 배포만 먼저 지원하면 인증서 비용 없이 D를 도입할 수 있다. 공개 배포에서 확인된 게시자 표기가 필요하면 인증서 비용·갱신·폐기 운영을 승인해야 한다. MSI 채널을 유지할 여력이 없다면 사용자별 배포의 일반 모드로 1단계를 먼저 제공한다. 첫 배치의 설치 포함 UAC 1회를 필수로 삼으려면 독립적인 최초 설치 주체와 A의 특권 업데이트 수명 주기까지 별도 개발해야 한다.

## 결정: MSI 단일 채널 (v2.3)

사용자 결정(2026-12): 공개 배포도 **모든 사용자용 MSI 하나로 전환**하고, **코드 서명 인증서는 지금 도입하지 않는다.** 그래서 위의 D를 다음처럼 줄여 구현했다.

- **설치.** `release/Freshet.wxs`(WiX 5.0.2, MS-RL, 빌드 도구로만 쓰며 배포물에 포함되지 않음. 6.x 라이선스 조건 때문에 올리지 않음). `ALLUSERS=1`, `Program Files\Freshet`, 업그레이드는 `afterInstallExecute`(공유 구성 요소를 유지해 `update` 폴더의 MSI를 읽는 동안 지우지 않음), 제거 때 `update`·`tmp` 폴더를 표준 RemoveFile/RemoveFolder로 삭제, 폴더 ACL `O:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FRFX;;;BU)`, HKLM `Software\BeepLabX\Freshet\Version`, 고정 UpgradeCode, custom action 없음(`scripts/inspect-msi.ps1`로 확인). Velopack MSI 템플릿은 특권 custom action이 있어 쓰지 않았다.
- **별도 브로커 바이너리는 두지 않는다.** 같은 `Freshet.exe`가 보호된 설치 위치에서 실행될 때만 승격 모드(`--elevated-batch`, `--install-msi`)를 연다. 위치 게이트(`backend::install_location`)는 Known Folder Program Files 아래, 사용자 쓰기 불가, 재분석 지점 없음을 확인한다.
- **자체 업데이트.** 일반 권한 UI는 서명된 목록을 확인하고 미리 내려받아 검증만 한다. 적용은 `runas Freshet.exe --install-msi stable|prerelease`이며, 승격된 복사본이 서명 목록을 직접 다시 받고, 등록된 설치 버전보다 높은 MSI만 `<설치 폴더>\update`(설치 폴더의 상속 ACL: 쓰기·삭제는 관리자와 SYSTEM만, Users는 읽기·실행)에 내려받아 길이·SHA-256을 확인한 뒤 `System32\msiexec.exe /i … /passive /norestart`를 실행한다. UI가 넘긴 경로·파일은 쓰지 않는다. 일반 권한 대기 프로세스가 HKLM 등록 버전이 적용 전 값에서 바뀌면 앱을 다시 실행한다(승격 단계가 목록을 다시 받으므로 UI가 본 버전보다 새 버전이 설치될 수 있음).
- **승격 프로세스 격리.** 두 승격 모드(`--elevated-batch`, `--install-msi`)는 맨 먼저 `backend::harden_elevated`를 거친다. 보호 위치가 아니면 중단하고, 작업 폴더를 System32로, `PATH`·`SystemRoot`·`windir`·`ComSpec`을 Known Folder API로 구한 OS 폴더로 바꾸고, 프록시 변수를 지우고, `TEMP`/`TMP`를 `<설치 폴더>\tmp`(사용자 쓰기 불가)로 바꾼다. winget·설치 프로그램·msiexec는 이 환경을 물려받는다. 일괄 승격이 끝나면 `tmp`를 비운다. 모든 모드에서 `SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)`와 링크 옵션 `/DEPENDENTLOADFLAG:0x800`으로 DLL을 System32에서만 읽는다.
- **릴리스 비밀 키.** `FRESHET_FEED_KEY`는 수동 실행(`workflow_dispatch`)에만 주입한다. `claude/**` 푸시의 시험 실행은 일회용 키로 서명하고, `selfupdate` 워크플로는 비밀 키를 받지 않는다.
- **2.0~2.2는 자동으로 옮기지 않는다**(2026-12 사용자 결정). 사용자별 Velopack 채널의 마지막 빌드 2.2.2는 사용자 폴더의 관리자 재실행 경로를 없애고, 다운로드 페이지 링크만 안내한다(다운로드·설치 없음). 이후 모든 릴리스는 2.0~2.2가 2.2.2를 받을 수 있게 2.2.2 nupkg를 목록에 남기며, 릴리스 워크플로는 현재 Latest 릴리스(같은 2.2.2 nupkg를 담음, 이전 릴리스는 삭제)의 목록 서명을 릴리스 공개 키로 확인한 뒤 포함한다. 사용자가 MSI를 직접 설치하고 처음 일반 권한으로 실행하면 `selfupdate::remove_per_user`가 그 사용자 권한으로 `%LOCALAPPDATA%\BeepLabX.Freshet\Update.exe --uninstall --silent`를 실행하고 남은 폴더를 지운다. 사용자 쓰기 가능 폴더이므로 승격된 Freshet에서는 실행하지 않는다. MSI 자체는 사용자 폴더를 건드리지 않는다(특권 custom action 금지).

**남는 위험과 한계.**

- 첫 MSI 설치는 사용자가 받은 파일을 직접 승인하는 것이다. 배포 페이지의 SHA-256으로 확인할 수 있지만, 인증서가 없으므로 침해된 PC에서 바꿔치기된 설치 파일을 UAC가 구분해 주지는 않는다.
- 인증서가 없어 UAC에 **‘알 수 없는 게시자’**로 표시된다. 사용자가 다른 프로그램이 띄운 비슷한 요청과 구분하기 어렵다. 인증서를 도입하면 B의 검증을 추가한다.
- MSI 복구(repair)는 원본으로 `update` 폴더의 MSI를 찾는다. 다음 업데이트가 그 폴더를 비우므로, 복구가 필요하면 배포 페이지의 MSI로 다시 설치한다.
- 재실행 대기는 10분 제한이다. MSI가 더 오래 걸리면 사용자가 직접 실행한다.
- 실제 설치·업데이트·이전 검증은 `scripts/selfupdate-e2e.ps1`(CI 일회용 VM 전용)에서만 한다. 개발 PC에서는 빌드·단위 테스트·`inspect-msi.ps1`까지만 확인한다.
