# 일괄 업데이트의 관리자 권한 승인

기준은 Freshet 2.2.1 `ace99c1`이다. 현재 코드는 정적으로 추적했고, 아래 횟수는 코드와 Windows 동작에서 계산했다. 실제 UAC나 설치는 실행하지 않았다.

**권고안은 한 번의 일괄 실행에만 살아 있는 승격 보조 프로세스(A)**다. 확인 화면에서 이번에 승인할 앱과 버전을 보여 주고, 대상이 있으면 설치 전에 Windows 승인을 한 번 요청한다. 일반 앱은 로그인한 사용자의 기존 권한으로 처리한다. winget이나 개별 설치 프로그램이 자체적으로 띄우는 권한 창은 여전히 나타날 수 있다. 보호된 보조 실행 파일과 신뢰할 수 있는 winget 실행 경로를 확보한 뒤 지원 대상부터 적용한다.

## v2.3 적용 범위

v2.3은 기존 `Freshet.exe`를 `--elevated-batch` 모드로 실행한다. 승인 대상이 있는 배치는 첫 앱을 실행하기 전에 Windows 승인을 요청한다. 거부하면 승격 대상은 모두 취소로 기록하고 일반 권한 앱은 원래 순서대로 계속 처리한다. 승인 대기 중 ‘현재 앱 완료 후 중지’를 누른 뒤 승인하면 보조 프로세스를 닫고 설치를 시작하지 않는다. 아래의 현재 동작과 설계 비교는 2.2.1을 기준으로 작성했다.

- 보조 프로세스의 파이프는 로컬에서만 연결할 수 있다. UI의 로그인 SID에 데이터 읽기·쓰기, 읽기 특성 조회, 동기화 권한을 부여한다. 보조 프로세스는 UI의 PID, 시작 시각, Windows 세션과 사용자 토큰을 확인하고, 계정의 분할 토큰은 연결된 로그인 토큰도 확인한다. UI는 파이프 서버를 `ShellExecuteExW`의 프로세스 핸들과 대조한다. 런타임에는 같은 계정의 UAC 동의가 필요하다. [Windows 명명 파이프 접근권](https://learn.microsoft.com/en-us/windows/win32/ipc/named-pipe-security-and-access-rights)
- UUID와 SHA-256으로 승인 요청을 메모리의 목록에 묶는다. 목록은 최대 512개, 1 MiB이며 문자열 제한은 300 UTF-16 코드 단위다. 승인 뒤에는 다음 항목 번호, 일반 앱을 실행하기 전의 유휴 시간 갱신, 종료만 받는다. 연결에는 15초, 초기 확인과 메시지 전송에는 10초 한도를 적용한다. 일반 앱의 60분 실행과 버전 조회 시간을 포함해 유휴 한도는 70분이다. 설치 도중 UI가 사라지거나 파이프가 끊기면 약 100ms 간격으로 감지해 보조 프로세스를 종료한다. 함께 종료되는 자식은 해당 Windows 작업 개체에 속한 프로세스다.
- UI는 확인 화면을 열기 전에 OS가 등록한 `Program Files\WindowsApps`의 App Installer로 관리자 권한 대상의 자격을 확인한다. 기본 `winget` 또는 `msstore` 원본의 실제 식별 정보, 머신 범위에 설치된 정확한 ID, 현재 제공되는 목표 버전과 설치 관리자 유형을 확인한다. 설치 버전과 목표 버전은 숫자 버전으로 비교하며 목표가 더 높아야 한다. 근거를 확인할 수 없는 앱은 이유를 알리고 선택에서 제외한다.
- 보조 프로세스는 각 관리자 권한 항목을 시작하기 직전에 승격된 상태로 같은 조회를 다시 실행한다. 요청 목록에는 설치 범위나 설치 관리자 유형을 담지 않는다. 설치 명령은 머신 범위와 정확한 ID로 제한하고 의존 패키지 처리를 건너뛴다. 기본 `winget`은 확인한 버전과 설치 관리자 유형을 지정한다. `msstore`는 2.2.1과 같이 버전 인자를 생략하므로 설치 시점의 최신 버전을 적용한다. WinGet의 조회와 설치는 별개 호출이므로 원본이나 설치 상태가 그 사이에 바뀌면 실행이 실패하거나 Store의 최신 버전이 달라질 수 있다. [WinGet 원본 관리](https://learn.microsoft.com/en-us/windows/package-manager/winget/source) [WinGet 설치 목록 필터](https://learn.microsoft.com/en-us/windows/package-manager/winget/list) [WinGet 업데이트 옵션](https://learn.microsoft.com/en-us/windows/package-manager/winget/upgrade)
- `--elevated-batch`와 구 `--elevated-upgrade`(즉시 종료) 진입은 Velopack 시작 훅과 Slint UI 초기화보다 먼저 분기한다. UI와 보조 프로세스는 `runas` 호출·실행 전에 현재 실행 파일이 보호된 모든 사용자용 설치 위치에 있는지 위치 게이트로 확인하며, 조건을 충족하지 않으면 승격 대상을 확인 화면 전에 제외하고 모든 경로에서 `runas`를 0회로 차단한다. `--preview`에서는 화면 확인용 모의 스위치(`--preview-protected-install`)만 제공하며 실제 실행에서는 설정이나 환경 변수로 켤 수 없다.

### 알려진 한계와 후속 과제

1. **치명 · 사용자 쓰기 가능 경로의 실행 파일 승격 · MSI 단일 채널 + 위치 게이트로 해결.** 앞으로는 모든 사용자용 MSI 단일 채널로 `Program Files`에 배포하며, UI와 `--elevated-batch` 보조 프로세스가 `runas` 호출·실행 전에 위치 게이트를 확인한다. 위치 게이트는 (1) Known Folder API(`FOLDERID_ProgramFiles` 계열)로 조회한 고정 드라이브 경로 아래에 있을 것, (2) 실행 파일과 모든 상위 폴더에 대해 신뢰된 소유자(`SYSTEM`·`Administrators`·`TrustedInstaller`)와 ACL·`AccessCheck` 유효 권한 기준으로 일반 사용자의 쓰기·삭제·이름 변경·권한 변경 권한이 없을 것, (3) 경로의 어느 구성 요소에도 재분석 지점(심볼릭 링크·정션 등)이 없을 것을 모두 요구한다. 조건을 만족하지 않는 사용자 폴더판이나 개발 빌드에서는 확인 화면 전에 승격 대상 앱을 선택에서 제외하고 사유를 안내하며, 일괄 경로·구 `--elevated-upgrade`·이력 재시도·저장된 관리자 설정 등 모든 경로에서 `runas` 호출이 0회가 된다. 일반 앱은 그대로 진행한다. **남은 사항:** 기존 사용자 폴더 설치본에서 모든 사용자용 MSI 설치본으로 처음 옮기는 1회의 이전에는 최초 신뢰(TOFU)가 남는다. 또한 코드 서명([F15](features.md#f15-설치-파일실행-파일-코드-서명))을 적용하지 않으므로, Windows UAC 권한 확인 창에 게시자가 ‘알 수 없는 게시자’로 표시된다.
2. **높음 · 호출자가 정한 계획으로 승격 작업 실행 · 해결됨.** 2.2.1에서는 `--elevated-upgrade`에 임의의 대상과 버전을 전달할 수 있었다. v2.3은 같은 계정·세션이 UAC를 거쳐 보조 프로세스를 직접 실행해도, 승격된 WinGet이 확인한 기본 원본의 기존 머신 범위 앱을 현재 제공 버전으로만 갱신한다. 피어 PID·세션 검증과 승인 목록 다이제스트는 정상 UI가 연 세션을 보호하는 보조 방어선이다.
3. **높음 · 머신 범위와 설치 관리자 적격성 · 해결됨.** 2.2.1에서는 사용자 설정으로 승격을 요청하면 범위 확인 없이 진행했다. v2.3은 머신 범위 목록과 같은 범위의 설치 관리자 조회를 직접 검증하고, 확인된 MSI/WiX에 `ALLUSERS=1`을 적용한다. 서비스 포함 MSIX 등 사용자 범위의 예외는 현재 WinGet 조회로 승격 필요를 독립적으로 확인할 수 있는 근거가 없으므로 확인 화면 전에 제외한다.

### Windows 수동 확인

실제 승인 확인은 스냅샷을 복구할 수 있는 Windows 테스트 VM에서 진행한다. 자동 확인은 `cargo test -p freshet local_pipe_checks_peers_and_limits_client_access`로 실행한다. 이 테스트는 일반 권한에서 다른 로그인 SID의 연결과 두 번째 서버 생성을 거부하고, 피어 세션 확인, 메시지 왕복, 읽기 시간 제한, 연결 종료를 확인한다.

1. 같은 계정으로 관리자 승인이 가능한 Windows 로그인으로 Freshet을 일반 권한에서 연다. 기본 winget 원본에서 업데이트 가능한 일반 앱 두 개와 관리자 앱 두 개를 준비하고, 확인 화면에서 일반 A → 관리자 B → 일반 C → 관리자 D 순서와 승인 안내를 확인한다.
2. 이 VM에서 배치를 승인한다. Freshet의 Windows 권한 확인이 첫 앱 전에 한 번 표시되고 배치가 A, B, C, D 순서로 진행되는지 확인한다. 별도 설치 프로그램 창은 WinGet 또는 설치 프로그램의 경로에서 나올 수 있다. 각 앱의 출력은 기존 로그에 한 번씩 기록되어야 한다. 설치와 버전 확인 사이에 ‘현재 앱 완료 후 중지’를 눌렀을 때 현재 앱까지 기록되고 이후 앱은 시작하지 않는지도 확인한다.
3. VM 스냅샷을 복구한 뒤 같은 배치의 승인을 거부한다. B와 D의 이력이 취소이고 종료 코드가 비어 있으며 A와 C가 순서대로 완료되는지 확인한다. 일반 앱만 선택한 배치에서는 Freshet 승인 창 없이 시작하는지 확인한다.
4. 별도 관리자 계정의 자격 증명을 요구하는 정책에서 배치를 승인해 승격 앱이 실행 전에 실패하는지 확인한다. 같은 계정의 VM에서는 설치가 진행되는 동안 테스트용 Freshet UI 프로세스만 종료해 보조 프로세스가 종료되고 이후 항목이 시작되지 않는지 확인한다. UI와 보조 프로세스는 작업 관리자 세부 정보의 명령줄에서 `--elevated-batch` 유무로 찾을 수 있다.
5. 원격 파이프 차단을 확인할 때는 별도 테스트 호스트에서 보조 프로세스 파이프의 UNC 이름에 연결을 시도한다. 연결 성공은 실패로 판단한다. 파이프 접근 정책은 원격 연결을 거부하며 정상 로컬 연결의 피어는 로그인 SID와 PID·세션 조건을 모두 충족해야 한다.
6. 기본 Microsoft Store 앱의 실패 이력에서 ‘관리자 권한으로 다시 시도’를 선택한다. 머신 범위와 현재 버전, 설치 관리자 유형을 확인할 수 있으면 확인 화면에 최신 버전 안내가 표시되어야 한다. 사용자 범위 앱과 사용자 추가 원본은 확인 화면을 열기 전에 제외 이유를 보여 주어야 한다. 혼합 목록에서 계속 진행하면 남은 선택만 표시하는지 확인한다.

## 현재 동작

### 확인 화면까지

1. 기본 UI는 보통 로그인한 사용자의 권한으로 시작한다. 현재 Windows 빌드 스크립트는 아이콘과 버전 리소스를 붙이며 관리자 실행 수준을 지정하지 않는다. UI의 단일 실행 뮤텍스는 1.x와 공유하며 `Local\Freshet-{사용자 이름}`이다. 권한 창의 소유 HWND는 플랫폼 코드에서 가져오고, 일반 파일·URL 열기에는 `open` 동사를 쓴다. 패키지용 보조 모드는 UI와 뮤텍스보다 먼저 분기하지만, 현재 분기보다 앞에서 Velopack 시작 루틴을 실행한다. `src/freshet-app/build.rs:4`, `src/freshet-app/src/main.rs:50`, `src/freshet-app/src/main.rs:73`, `src/freshet-app/src/platform.rs:194`, `src/freshet-app/src/platform.rs:205`, `src/freshet-app/src/platform.rs:250`
2. 조회는 패키지를 지정하지 않은 `winget upgrade --disable-interactivity`로 목록을 읽고, 후보가 있을 때 `winget list --upgrade-available --scope machine`을 추가 호출한다. 두 호출 모두 Freshet의 `runas`를 거치지 않는다. 두 번째 조회의 성공 결과는 `source/id`를 대소문자 구분 없이 대조한다. 오류나 해석할 수 없는 출력은 `None`이고, 목록 행의 `machine_wide`는 기본값 `false`에 머문다. 따라서 이 값만으로는 사용자 범위를 확인했다고 볼 수 없다. `src/freshet-core/src/process.rs:308`, `src/freshet-core/src/winget.rs:72`, `src/freshet-core/src/winget.rs:90`, `src/freshet-core/src/list.rs:115`, `src/freshet-core/src/list.rs:135`, `src/freshet-app/src/app.rs:707`
3. Freshet이 승격할 조건은 `AdminPackages`에 기억된 앱이거나, 모든 사용자용으로 감지됐고 `PlainPackages`에서 일반 권한을 선택하지 않은 앱이다. 행 메뉴로 켜거나 끌 수 있고, 이력의 ‘관리자 권한으로 다시 시도’는 앱 하나를 선택하고 다음 시도의 설정을 바꾼 뒤 확인 화면을 연다. 확인 화면은 이미 승격 대상 수와 모든 사용자용 앱 수를 보여 주며, 현재 안내는 해당 앱의 차례마다 UAC가 뜬다는 내용이다. `src/freshet-core/src/model.rs:486`, `src/freshet-core/src/model.rs:511`, `src/freshet-app/src/app.rs:917`, `src/freshet-app/src/app.rs:950`, `src/freshet-app/src/app.rs:1052`, `src/freshet-app/src/app.rs:1453`, `src/freshet-app/ui/app.slint:916`

### 설치와 권한 창

| 경로 | 확인한 동작과 UAC를 요청하는 주체 |
| --- | --- |
| **Freshet의 앱별 승격** | 앱이 큐 시작 시 승격·설치 범위·앱별 설치 모드·재시도 정보를 정리하고, 코어가 앱을 하나씩 처리한다. 승격으로 정해진 앱마다 `ShellExecuteExW`의 `runas`로 현재 `Freshet.exe --elevated-upgrade`를 새로 띄운다. UI의 HWND는 UAC 소유 창으로 전달된다. 보조 프로세스는 ID·소스·목표 버전·설치 모드로 winget 명령을 재구성해 한 앱을 처리하고 끝난다. `src/freshet-app/src/app.rs:1153`, `src/freshet-core/src/list.rs:350`, `src/freshet-core/src/engine.rs:128`, `src/freshet-app/src/platform.rs:194`, `src/freshet-app/src/main.rs:58`, `src/freshet-app/src/main.rs:129`, `src/freshet-core/src/process.rs:382`, `src/freshet-core/src/process.rs:424`, `src/freshet-core/src/process.rs:509` |
| **모든 사용자용 MSI/WiX** | 엔진은 모든 사용자용으로 감지된 앱의 설치 관리자 유형을 `winget show`로 읽는다. `msi`/`wix`이면 고정된 `--custom ALLUSERS=1`을 붙여 기존 시스템 범위 설치를 갱신한다. 유형 조회 실패, 기타 유형, `msstore`에서는 이 속성을 붙이지 않는다. 앱 설정에서 일반 권한을 선택해도 감지된 범위와 유형에 따라 이 속성은 붙는다. 업그레이드 요청에는 `--scope machine`이 따로 없다. `ALLUSERS=1`은 MSI 설치 범위를 지정하므로 일반 권한에서 Windows Installer가 추가 승인을 요구하거나 설치에 실패할 수 있다. `src/freshet-core/src/engine.rs:71`, `src/freshet-core/src/engine.rs:128`, `src/freshet-core/src/winget.rs:48`, `src/freshet-core/src/winget.rs:109`, `src/freshet-core/src/winget.rs:122` [Windows Installer 설치 범위](https://learn.microsoft.com/en-us/windows/win32/msi/installation-context), [Windows Installer의 UAC](https://learn.microsoft.com/en-us/windows/win32/msi/using-windows-installer-with-uac) |
| **winget이 설치 프로그램을 승격** | Freshet의 일반 실행은 winget을 현재 토큰으로 자식 실행한다. WinGet `v1.30.320`의 ShellExecute 설치 경로에서는 `elevationRequired`이고 winget 자체가 일반 권한이면 winget이 **설치 프로그램**에 `runas`를 요청한다. 이 경로에서 winget CLI가 관리자 권한으로 재시작되는 과정은 없다. 일부 설치 유형·범위는 승격된 호출자가 필요해 오류로 끝나기도 한다. 이 동작은 WinGet 구현 근거이며 각 PC의 WinGet 버전과 설치 프로그램에 따라 달라진다. `src/freshet-core/src/process.rs:139`, `src/freshet-core/src/process.rs:327`, `src/freshet-core/src/winget.rs:48` [WinGet 1.30.320 설치 프로그램 호출](https://github.com/microsoft/winget-cli/blob/v1.30.320/src/AppInstallerCLICore/Workflows/ShellExecuteInstallerHandler.cpp), [WinGet 1.30.320 설치 조건](https://github.com/microsoft/winget-cli/blob/v1.30.320/src/AppInstallerCLICore/Workflows/InstallFlow.cpp) |
| **설치 프로그램·Windows가 승격** | `elevatesSelf` 설치 프로그램의 자체 승격, EXE의 `requireAdministrator`, Windows의 레거시 설치 관리자 감지나 MSI 서비스가 별도 승인을 유발할 수 있다. 설치 프로그램이 자기 제거 프로그램이나 별도 업데이터를 실행하는 경우도 그 프로그램의 권한 경로를 따른다. 사용자 범위 앱도 UAC가 나타날 수 있다. Freshet의 `--silent`, `--interactive`, `--disable-interactivity`는 설치 UI 및 winget 상호작용을 제어하며 Windows 보안 데스크톱을 제어하지 않는다. `src/freshet-core/src/winget.rs:52`, `src/freshet-core/src/engine.rs:186` [WinGet 범위 관련 제한](https://learn.microsoft.com/en-us/windows/package-manager/winget/troubleshooting), [Windows의 UAC와 설치 관리자 감지](https://learn.microsoft.com/en-gb/windows/security/application-security/application-control/user-account-control/how-it-works), [Windows Installer의 UAC](https://learn.microsoft.com/en-us/windows/win32/msi/using-windows-installer-with-uac) |
| **승격 필요 오류·재시도** | winget의 `0x8A150019` 또는 서비스 포함 MSIX의 `0x80073D28`로 실패하면 앱이 다음 실행에 쓸 승격 설정을 기억한다. 모든 사용자용 앱이었다면 기존 일반 권한 예외도 이때 해제된다. 같은 배치에서 다시 실행하지 않으며, 사용자가 다음 실행을 시작해야 새 승격 요청이 발생한다. `1603`, `1925`, `1730` 등은 다른 원인도 가능해 재시도 안내에 쓰고 이 코드만으로 자동 기억하지 않는다. Freshet의 `runas`에서 `ERROR_CANCELLED`가 오면 해당 앱은 `cancelled`로 기록하고 다음 앱을 실행한다. winget이나 설치 프로그램 내부에서 받은 거부는 코드·출력으로만 전달되므로 앱의 `runas` 취소와 동일하게 분류되지 않을 수 있다. `src/freshet-core/src/explain.rs:24`, `src/freshet-core/src/model.rs:212`, `src/freshet-core/src/model.rs:520`, `src/freshet-app/src/app.rs:1262`, `src/freshet-core/src/process.rs:528`, `src/freshet-core/src/engine.rs:180`, `src/freshet-core/src/list.rs:350` |
| **Freshet 자체 업데이트** | 지원 배포는 `%LOCALAPPDATA%`의 사용자 설치다. 시작 시 Velopack을 초기화하고, 앱에서 목록 확인 후 사용자가 설치를 시작하면 다른 앱 업데이트 진행 여부를 검사한다. 자체 업데이트는 서명된 피드와 SHA-256을 요구하고 Velopack에 다운로드·검증과 종료 후 적용·재실행을 맡긴다. 이 코드에 Freshet의 패키지용 `runas` 호출은 없다. 정상 사용자 설치에서는 UAC 0회가 기대된다. Freshet을 winget에서 패키지로 직접 선택한 경우에는 위의 패키지 규칙이 적용된다. SmartScreen 경고는 UAC 횟수에서 제외한다. `README.md:11`, `.github/workflows/release.yml:77`, `src/freshet-app/src/main.rs:50`, `src/freshet-app/src/selfupdate.rs:11`, `src/freshet-app/src/selfupdate.rs:108`, `src/freshet-app/src/selfupdate.rs:166`, `src/freshet-app/src/app.rs:351` [Velopack 자체 업데이트](https://docs.velopack.io/integrating/overview) |

보조 프로세스는 자신의 `%LOCALAPPDATA%\Freshet\logs`에서 기록 ID에 해당하는 기존 파일에 출력하고, UI 측은 보조 프로세스 종료를 기다리며 로그 뒷부분을 읽는다. 다른 관리자 계정으로 자격 증명을 입력하면 보조 프로세스의 프로필과 App Installer 등록이 달라질 수 있다. 그러면 로그 파일을 열지 못해 설치 전에 실패하거나, 로그가 있더라도 winget이 로그인한 사용자의 설치 상태와 다른 정보를 볼 수 있다. 현재 경로는 같은 사용자로 승격할 때의 프로필 공유에 기대고 있다. `src/freshet-core/src/storage.rs:44`, `src/freshet-core/src/process.rs:215`, `src/freshet-core/src/process.rs:424`, `src/freshet-core/src/process.rs:538` [Windows 동의 및 자격 증명 프롬프트](https://learn.microsoft.com/en-gb/windows/security/application-security/application-control/user-account-control/how-it-works), [WinGet 사용자 등록](https://learn.microsoft.com/en-us/windows/package-manager/winget/)

설치 시작 전 기록과 로그를 생성하고, 설치 종료 후 UI와 같은 사용자 권한으로 버전을 최대 세 번 확인한다. 중지 버튼은 현재 설치와 버전 확인 이후 다음 앱을 막는다. 10분 동안 출력이 없으면 권한 창이나 설치 창을 확인하라고 안내하며, 설치 제한은 앱당 60분이다. 별도 승격 등으로 프로세스 트리 밖에서 실행된 설치 프로그램이 제한 시간 뒤에도 남을 수 있다. `src/freshet-core/src/engine.rs:109`, `src/freshet-core/src/engine.rs:143`, `src/freshet-core/src/engine.rs:186`, `src/freshet-core/src/process.rs:171`, `src/freshet-core/src/progress.rs:27`, `src/freshet-app/src/app.rs:1345`, `src/freshet-app/src/app.rs:1501`

### N개 업데이트 시 표시되는 권한 창

아래는 일반 권한으로 시작한 UI, 일반적인 Windows UAC 정책, 같은 계정으로 승격한다는 조건의 추정이다. `N`은 선택한 앱 수, `K`는 현재 코드가 승격으로 분류해 실제 `runas`까지 도달한 수, `E`는 그 실행에서 winget·설치 프로그램·Windows Installer가 별도로 표시한 권한 창 수다. 승인에 응답하기 전에 중지하거나 저장·시작 오류가 나면 남은 요청은 줄어든다. 정책이 승격을 자동 거부하거나 UI가 이미 높은 권한으로 시작한 경우 표시 횟수는 달라진다. 자식이 높은 토큰을 그대로 물려받으면 그 시작에 추가 UAC가 보통 필요 없다. [Windows의 UAC 정책과 토큰 상속](https://learn.microsoft.com/en-gb/windows/security/application-security/application-control/user-account-control/how-it-works)

| 시나리오 | Freshet UAC | 외부 UAC | 합계의 예 |
| --- | ---: | ---: | --- |
| 사용자용 앱 N개, 외부 승격 없음 | 0 | 0 | 0회 |
| Freshet 승격 대상 0개, 낮은 토큰의 winget이 `elevationRequired` 설치 프로그램 N개의 승격을 각각 요청 | 0 | N | 각 실행이 승격 요청까지 도달하면 N회 |
| Freshet 승격 대상 0개, N개 중 S개의 설치 프로그램이 각각 한 번 자체 승격 | 0 | S | S회. S가 N이면 N회 |
| 모든 사용자용 N개, 기본 설정, 승격 토큰으로 모두 실행 | N | 보통 0 | 통상 N회. MSI/WiX의 `ALLUSERS=1`은 별도 횟수를 더하지 않음 |
| 사용자 범위 또는 범위 미확인 앱 N개를 직접 관리자 권한으로 설정 | N | 보통 0 | 통상 N회. 설치 프로그램이 관리자 컨텍스트를 거부할 수도 있음 |
| 혼합 배치 중 K개 승격, 나머지 일반 실행 | K | E | `K + E`회. 5개 중 3개를 Freshet이 승격하고 나머지 중 하나가 자체 승격하면 4회 |
| machine MSI 앱 N개에 일반 권한 지정, 또는 범위 미확인 | 0 | E | 외부 승격 없이 실패하면 0회. 각 설치가 1회씩 직접 요구하면 N회. 범위 미확인이면 `ALLUSERS=1`도 붙지 않음 |
| 처음 본 앱 N개가 승격 필요 오류만 반환 | 0 | 0 | 첫 배치 0회. 다음에 N개를 선택해 관리자 권한으로 실행하면 통상 N회 |
| Freshet의 앱별 UAC를 모두 거부, 다른 일반 앱 없음 | K | 0 | 앱당 1회씩 K회 표시. K개 취소, 패키지 실행 0개 |
| Freshet 내장 자체 업데이트 | 0 | 통상 0 | 정상 사용자 설치에서 0회. winget 배치와 별도 |

`E`는 패키지별 설치·제거·의존성·별도 프로세스의 동작과 정책에 따라 달라진다. 현재 소스에는 이를 미리 세거나 표시 횟수를 제한하는 경로가 없다. 위의 N회 예시는 패키지마다 외부 창이 한 번인 조건이다. [WinGet 1.30.320의 의존성·설치 흐름](https://github.com/microsoft/winget-cli/blob/v1.30.320/src/AppInstallerCLICore/Workflows/InstallFlow.cpp)

## 설계안 비교

| 안 | Freshet이 요청하는 승격 | 혼합 배치 | 난이도 | 판단 |
| --- | --- | --- | --- | --- |
| A. 배치 전용 보조 프로세스 | 지원 승격 앱이 있으면 배치당 1회. 없으면 0회 | 원래 순서대로 일반 UI와 보조 프로세스에 분배 | L | 권고 |
| B. 앱 전체를 관리자 권한으로 재시작하는 옵션 | 재시작당 통상 1회 | 원래 일반 토큰에서 사용자 앱을 실행할 별도 경로 필요 | M, 혼합 지원 L | 기각 |
| C. 작업 스케줄러 최고 권한 작업 | 등록·설정 때 통상 1회. 이후 작업 호출에 0회 가능 | 일반 UI와 예약 작업에 분배. 계정·세션 연결을 추가로 관리 | L | 기각 |

A를 적용하면 지원 승격 대상 K개가 있는 정상 배치의 Freshet 요청은 K회에서 1회로 줄어든다. 실제 총횟수는 그 1회와 외부 권한 창의 합이다. 가령 지원 앱 세 개와 일반 앱 두 개 중 일반 앱 하나가 자체 승격하면 총 2회다. 브로커 준비에 필요한 승인은 별도로 계산한다.

### A. 배치 전용 보조 프로세스

**문제와 제안**  
현재는 대상마다 승인과 보조 프로세스 생성이 반복된다. 표준 권한 UI가 승인할 목록을 확정한 뒤, 승격 앱이 한 개 이상이면 고정된 보조 실행 파일에 `runas`를 한 번 호출한다. 보조 프로세스는 요청 순서에 따라 승격 대상만 한 개씩 처리하고 마지막 승격 항목이 끝나면 종료한다. 혼합 배치는 원래 순서를 유지한다. 가령 `일반 A → 승격 B → 일반 C → 승격 D`이면 일반 큐에서 A와 C, 보조 프로세스에서 B와 D를 차례로 실행한다. 각 설치와 버전 확인은 다음 앱과 겹치지 않는다. 패키지별 설치 창 설정을 적용하고, Freshet 자체 업데이트는 일반 UI의 별도 흐름으로 처리한다.

**대안과 기각 이유**  
명명 파이프로 상태와 결과를 보낸다. `ShellExecuteExW`의 `runas` 호출에는 `Command`처럼 상속할 표준 입출력 핸들을 지정하는 인터페이스가 없어 표준 입출력을 일괄 브로커 호출의 전제로 삼기 어렵다. 현재의 공유 로그는 구조화된 상태·종료 결과와 계정 검증에 맞지 않고, 승격 프로세스에 사용자 쓰기 가능 경로를 열게 한다. winget에 여러 앱을 한 번에 넘기면 앱마다 고정한 버전과 설치 모드, 순차 확인·중지 지점을 동일하게 유지하기 어렵다. `src/freshet-core/src/process.rs:139`, `src/freshet-core/src/process.rs:509`, `src/freshet-core/src/winget.rs:34`, `src/freshet-core/src/list.rs:347` [WinGet 업그레이드 명령](https://learn.microsoft.com/en-us/windows/package-manager/winget/upgrade)

**승인 범위와 프로세스 간 통신**

- 앱이 확인 화면에서 제시한 배치 계획에 패키지 ID, 신뢰 소스 식별자, 목표 버전, 설치 범위, 앱별 설치 모드와 순서를 담는다. 승인 요청의 시작 인자는 프로토콜 버전, 일회용 배치 식별자, 요청 프로세스 식별 정보, 확정 목록의 다이제스트로 제한한다. 승인 후 명명 파이프로 계획을 한 번 보내고, 브로커는 길이 제한·정규화·중복·다이제스트와 정책을 확인한 뒤 메모리에 고정한다. 다이제스트는 승인 요청과 수신 목록을 묶고, 실행 권한은 별도의 피어 검증과 패키지 검증으로 결정한다. 이후 UI는 다음 승인 항목의 번호나 중지만 요청할 수 있다. 항목 추가·버전 변경·재생·순서 위반은 거부한다.
- 승격 측에서 로컬 전용 파이프를 단일 인스턴스로 만든다. 명시적 DACL에 서버와 확인된 UI의 로그인 SID에 필요한 접근권만 부여하며, 원격 클라이언트를 거부한다. 같은 계정의 다른 프로세스도 접근을 시도할 수 있으므로 양쪽이 실제 연결의 PID와 Windows 세션, 프로세스 핸들의 생존·생성 정보를 확인한다. UI는 `ShellExecuteExW`로 받은 보조 프로세스 핸들과 서버를 대조한다. 연결·초기 확인·유휴 시간에 한도를 두고 배치가 끝나면 채널과 권한을 해제한다. PID나 파이프 이름만으로는 권한을 부여하지 않는다. [명명 파이프 보안과 로그인 SID](https://learn.microsoft.com/en-us/windows/win32/ipc/named-pipe-security-and-access-rights), [명명 파이프 생성 및 접근 설정](https://learn.microsoft.com/en-us/windows/win32/api/namedpipeapi/nf-namedpipeapi-createnamedpipew), [피어 프로세스·세션 조회](https://learn.microsoft.com/en-us/windows/win32/ipc/pipe-functions)
- 초기판은 같은 사용자로 동의해 연결된 관리자 토큰으로 승격하는 Windows 경로를 지원한다. 분할 토큰에는 별도 로그온 ID가 있을 수 있으므로 UI와 브로커의 로그온 ID가 항상 같다고 가정하지 않는다. 사용자 SID와 Windows 세션을 비교하고, 브로커에 연결된 제한 토큰과 UI 토큰의 로그온 정보를 대조한다. 다른 계정 자격 증명이나 별도 로그온을 쓰는 정책으로 이 연결을 확인할 수 없으면 설치 전에 종료하고 이유를 표시한다. 정책상 지원 조건을 충족할 수 없음을 사전에 알 수 있으면 승인을 요청하기 전에 안내한다. 일반 앱·설정·로그는 원래 토큰에서 처리한다. 여러 Windows 세션에서 머신 배치를 시작하면 시스템 범위 잠금으로 직렬화하거나 대기 안내 후 종료한다. 현재 사용자 이름 기반 뮤텍스는 이 역할에 사용하지 않는다. `src/freshet-app/src/platform.rs:250` [UAC의 연결된 로그온 세션](https://learn.microsoft.com/en-us/troubleshoot/windows-client/networking/mapped-drives-not-available-from-elevated-command), [Windows 동의 및 자격 증명 프롬프트](https://learn.microsoft.com/en-gb/windows/security/application-security/application-control/user-account-control/how-it-works)

**권한 경계와 호환성**

- 현재의 `%LOCALAPPDATA%` 아래 `current_exe()` 재실행, 사용자별 winget 별칭 우선 검색, 사용자 로그 직접 열기를 일괄 경계에 사용하지 않는다. 초기 배포안은 서명 검증한 별도 보조 바이너리를 관리자만 수정 가능한 경로에 명시적으로 설치하는 방식이다. 이 준비에는 별도의 초기 관리자 승인이 필요할 수 있고, 이후 배치마다 승인을 받는다. 보조 바이너리는 일반 권한 Velopack 업데이트로 교체하지 않는다. 호환 범위를 벗어난 브로커는 실행을 막고 별도 관리자 설치로 갱신한다. 자동 실행 작업이나 상주 프로세스는 등록하지 않는다. `README.md:11`, `docs/roadmap.md:7`, `src/freshet-core/src/process.rs:215`, `src/freshet-core/src/process.rs:430`, `src/freshet-core/src/process.rs:509`
- 브로커는 OS 등록과 패키지 ID·게시자, 관리자 보호 경로를 확인한 App Installer의 winget만 직접 실행한다. 고정 명령과 검증한 인자 배열로 호출하고, 셸 명령 문자열이나 UI가 넘긴 실행 경로·설치 파일·URL·환경변수·로그 경로·임의 플래그는 받지 않는다. 작업 디렉터리와 설치 임시 파일 등 승격 코드가 읽거나 쓰는 위치도 검증 대상이다. 사용자 수준의 설정·소스·다운로드 경로가 승격 명령을 바꿀 수 있는지 확인한다. `--source` 이름만으로는 소스를 인증할 수 없으므로 허용한 카탈로그 식별자와 해당 패키지의 실제 선택을 검증한다. 신뢰한 카탈로그·버전·설치 관리자 또는 의존성의 실행 범위를 확인할 수 없으면 그 항목을 일괄 승격에서 제외한다. 명령 제한과 파이프 검증은 승인 후 임의 요청의 범위를 줄인다. 이미 요청 UI를 제어하는 프로세스가 다이얼로그 표시나 승인 직전 계획을 바꿀 위험은 남는다. 서명된 보조 실행 파일의 Windows 승인과 제한된 패키지 지원 범위를 함께 적용한다. `src/freshet-core/src/process.rs:127`, `src/freshet-core/src/process.rs:215`, `src/freshet-core/src/winget.rs:48` [WinGet 소스 관리](https://learn.microsoft.com/en-us/windows/package-manager/winget/source)
- 처음에는 신뢰 소스에서 머신 설치와 갱신 대상을 확인한 항목부터 지원한다. 의존성 설치가 승인한 대상 밖으로 번지지 않게 확인 불가 항목은 제외한다. 범위가 겹치는 이중 설치, 사용자 범위만 지원하는 설치, `elevationProhibited`, `msstore`처럼 목표 버전을 고정할 수 없는 대상은 브로커에 넘기지 않는다. MSI의 `ALLUSERS=1`은 브로커가 재확인한 머신 설치와 MSI/WiX에만 붙인다. `--scope machine`을 승격 명령에 추가하려면 지원 버전과 설치 유형에서 사용자용 복제본으로 바뀌지 않는지를 먼저 검증한다. 저장된 관리자 설정은 권한 수요의 근거로 유지하고 브로커 적격성은 별도로 확인한다. WSL 같은 사례도 머신 범위와 해당 지원 경로를 확인한 뒤 포함한다. `src/freshet-core/src/engine.rs:71`, `src/freshet-core/src/winget.rs:55`, `src/freshet-core/src/model.rs:511` [WinGet 범위 선택 제한](https://learn.microsoft.com/en-us/windows/package-manager/winget/troubleshooting), [WinGet 1.30.320 관리자 컨텍스트 제한](https://github.com/microsoft/winget-cli/blob/v1.30.320/src/AppInstallerCLICore/Workflows/InstallFlow.cpp)
- 1.x 호환에는 새 설정값이 필요 없다. 배치 승인과 실행 계획은 메모리에만 두고 `preferences.json`과 이력 필드를 그대로 쓴다. 1.x가 설정을 다시 저장하면 기존 2.x 전용 필드를 잃을 수 있다는 현재 동작도 고려한다. 세 안 모두 승인이나 자격 증명을 설정에 저장할 이유가 없다. `src/Freshet/Models.cs:84`, `src/Freshet/Storage.cs:39`, `src/Freshet/Storage.cs:54`, `README.md:55`

**진행률·중지·기록**  
브로커가 승인 항목 번호와 함께 시작, stdout/stderr 조각, 종료 코드나 실행 오류를 보낸다. UI는 기존 `QueueEvent`로 행·작업 표시줄·로그를 갱신하고, 기록과 로그 저장이 준비된 뒤에만 해당 항목 시작을 요청한다. 버전 재확인과 최종 이력 저장은 기존 엔진에서 처리한다. ‘현재 앱 완료 후 중지’는 실행 중인 설치와 확인을 마친 뒤 다음 요청을 막는다. 승인 창을 기다리는 중 중지를 선택하면, 뒤늦게 승인되더라도 설치 요청 없이 연결을 닫는다. 인증 실패나 UI 종료 시 다음 항목은 시작하지 않는다. 통신이 설치 중 끊기면 브로커는 현재 작업을 앱당 제한 내에서 정리하고 종료한다. UI는 시작 여부 또는 성공 여부가 불분명한 항목을 확인 필요로 남기고, 재조회 전에는 재전송이나 자동 재시작을 하지 않는다. `src/freshet-core/src/engine.rs:112`, `src/freshet-core/src/engine.rs:143`, `src/freshet-core/src/storage.rs:138`, `src/freshet-core/src/list.rs:338`, `src/freshet-app/src/app.rs:1184`, `src/freshet-app/src/app.rs:1345`

**영향 범위와 확인 방법 · L**  
`src/freshet-core/src/{model,list,engine,winget,process}.rs`에서 계획·인자·큐와 기존 결과 처리를 재사용한다. `src/freshet-app/src/{app,main,backend,platform,preview}.rs`와 `src/freshet-app/ui/app.slint`에서 확인 화면·Win32 경계·모의 실행을 연결한다. 별도 브로커 진입점과 보호된 설치 패키징은 `src/freshet-app` 및 `.github/workflows/release.yml`에서 다룬다. 출시 전 단계에서 서명·설치 경로·업데이트 수명 주기를 검증한다. 실제 설치 없이 아래의 가짜 실행기와 로컬 파이프 테스트로 실행 횟수, 권한 분리, 중지 및 장애 처리를 확인한다.

### B. 앱 전체 관리자 재시작 옵션

**문제·제안·대안**  
앱별 UAC를 줄이기 위해 사용자가 명시적으로 옵션을 선택하면 승인된 배치 상태를 넘겨 UI 전체를 `runas`로 재시작한다. 범위와 토큰이 모두 맞는 전용 머신 배치라면 높은 토큰의 자식 winget이 재사용돼 재시작당 통상 1회다. 확인·재개를 구현하려면 같은 계정에서 기존 UI가 잡은 뮤텍스, 재실행 실패·거부, 창이 사라지는 동안의 취소, 미리보기 격리를 처리해야 한다. 혼합 실행을 위해 일반 UI나 별도 표준 토큰 실행기를 유지하면 구조가 A에 가까워진다. A는 높은 권한에서 실행되는 코드를 작은 범위로 제한할 수 있어 B를 기각한다. `src/freshet-app/src/main.rs:50`, `src/freshet-app/src/main.rs:73`, `src/freshet-app/src/platform.rs:250`

**위험·호환성·진행률**  
UI 전체에 저장·로그 열기·URL 열기·네트워크·자체 업데이트 등 높은 권한이 전파된다. 별도 자격 증명으로 시작하면 다른 HKCU와 프로필을 사용하고, 같은 사용자라도 사용자용 설치 관리자가 실패하거나 설치 위치를 바꿀 수 있다. 혼합 배치를 지원하려면 일반 앱을 원래 로그인 사용자의 표준 토큰으로 넘기고, 재시작 시 배치 인계 데이터를 한 번만 읽도록 하며, 원래 UI 프로세스와 세션을 인증해야 한다. 이 경우 파이프를 쓴다면 A와 같은 명시적 접근권·피어 검증이 필요하다. 고정 실행 경로와 구조화한 인계 외에 임의 경로·명령을 받으면 상승 범위가 커진다. 승인 거부 시 원래 창에서 재선택할 수 있게 한다. 재시작 성공 뒤의 동일 권한 큐는 기존 진행률·중지·로그 흐름을 재사용할 수 있다. 배치 인계는 별도 단기 상태로 처리하고 1.x 공용 설정에는 추가하지 않는다. `src/freshet-app/src/main.rs:85`, `src/freshet-app/src/platform.rs:205`, `src/freshet-app/src/selfupdate.rs:173` [WinGet 관리자 컨텍스트 제한](https://github.com/microsoft/winget-cli/blob/v1.30.320/src/AppInstallerCLICore/Workflows/InstallFlow.cpp)

**영향 범위와 확인 방법 · M, 혼합 시 L**  
`src/freshet-app/src/{main,platform,app,backend,selfupdate}.rs`와 `src/freshet-app/ui/app.slint`, `src/freshet-core/src/process.rs`에 영향이 있다. 채택한다면 모의 재시작으로 이전 창의 복구, 뮤텍스 인계, 계획 재사용 방지, 다른 사용자 토큰 거부, 일반 앱의 원래 토큰 실행, 자체 업데이트와의 동시 실행 방지를 검증한다.

### C. 작업 스케줄러의 최고 권한 작업

**문제·제안·대안**  
배치마다 승인을 받는 마찰을 없애기 위해 최초에 승인받아 `TASK_RUNLEVEL_HIGHEST`의 요청 시 실행 작업을 등록하는 안이다. 사용할 관리자 계정과 작업 실행 권한이 설정돼 있으면 이후 작업 시작마다 UAC가 필요하지 않을 수 있다. 작업 스케줄러의 실행 수준은 작업을 호출·수정·삭제할 수 있는 권한과 별도다. 한 번 승인한 권한이 이후에도 재사용되는 경로가 남고, 현재 Freshet 배포는 자동 실행 작업을 만들지 않는다. 실행 시점마다 사용자가 승인하는 A가 권한의 수명을 해당 배치로 제한하므로 C를 기각한다. `README.md:53`, `src/freshet-app/src/platform.rs:250` [작업 스케줄러 보안 컨텍스트 및 DACL](https://learn.microsoft.com/en-us/windows/win32/taskschd/security-contexts-for-running-tasks)

**위험·호환성·진행률**  
작업 호출자가 고른 인자·설치 목록이나 일반 사용자가 수정할 수 있는 바이너리·폴더는 지속적인 권한 상승 경로가 된다. 채택하더라도 작업과 바이너리의 수정권은 관리자에 한정하고, 호출권·요청 승인과 항목 검증을 따로 둬야 한다. 작업은 특정 관리자 주체의 권한을 쓰므로 UI의 원래 사용자 세션과 자동으로 같아지지 않는다. `SYSTEM`에서는 WinGet CLI가 지원되지 않는다. 로그온 세션이 다르면 설치 창이나 중지 요청을 사용자에게 연결하기 어렵고, 사용자용 앱은 별도의 일반 큐에서 처리해야 한다. 통신에는 A의 세션 검증과 파이프 ACL에 더해 실행한 작업 인스턴스를 해당 UI 요청에 묶는 확인이 필요하다. 예약 작업의 종료 상태만으로 앱별 진행률과 버전 확인을 처리할 수 없어 별도 통신과 중지 규칙이 필요하다. 자체 업데이트·제거·롤백에서 남은 작업을 정리해야 하며 공용 `preferences.json`의 1.x 읽기 호환만으로는 OS에 남은 작업을 처리할 수 없다. `src/Freshet/Models.cs:84`, `src/freshet-app/src/selfupdate.rs:173` [WinGet의 시스템 컨텍스트 제한](https://learn.microsoft.com/en-us/windows/package-manager/winget/troubleshooting), [작업 스케줄러 보안 컨텍스트 및 DACL](https://learn.microsoft.com/en-us/windows/win32/taskschd/security-contexts-for-running-tasks)

**영향 범위와 확인 방법 · L**  
`src/freshet-app/src/{platform,main,app,backend,selfupdate}.rs`, `src/freshet-app/ui/app.slint`, `src/freshet-core/src/process.rs`, 배포·제거 수명 주기인 `.github/workflows/release.yml`에 영향이 있다. 채택할 경우 가짜 스케줄러로 권한 없는 등록·호출, 등록 거부, 다른 세션의 실행 결과 거부, 요청 중복, 로그온 종료, 제거 뒤 작업 정리를 검증한다.

## 확인 화면과 승인 거부

- 알려진 관리자 대상 수와 브로커 지원 여부를 별도로 센다. 선택 7개 중 관리자 권한이 필요한 것으로 분류된 4개가 모두 지원된다면 ‘이번 실행에서 관리자 권한이 필요한 앱 4개 · 시작할 때 Windows 승인 1회’를 표시한다. 각 행에는 ‘모든 사용자용 설치’, ‘이전 실행에서 관리자 권한 필요’, ‘직접 지정’ 등 확인 가능한 이유를 보여 준다. 현재 `AdminPackages`에는 실패로 기억했는지 직접 켰는지 기록되지 않는다. 출처를 확인할 수 없는 항목은 ‘저장된 관리자 권한 설정’으로 표시한다. 기존 앱별 설정과 확인 화면의 대상 버전·설치 모드를 사용한다. `src/freshet-core/src/model.rs:295`, `src/freshet-core/src/model.rs:493`, `src/freshet-app/src/app.rs:1262`
- 관리자 대상 4개 중 3개만 지원한다면 ‘관리자 권한이 필요한 앱 4개 · 이번 일괄 승인 3개 · 앱별 승인 필요 1개’처럼 표시한다. 앱별 실행만 가능한 대상은 이번 일괄 실행에서 보류하고, 원하면 별도 확인을 거쳐 기존 개별 실행을 시작할 수 있게 한다. 범위 조회에 실패한 앱은 ‘설치 범위 확인 못 함’을 표시한다. 일반 경로에 남은 대상에는 ‘설치 프로그램에서 권한을 추가로 요청할 수 있습니다’를 안내한다. 관리자 대상이 0개인 배치는 Freshet 승인 없이 시작한다. 지원 여부가 바뀌거나 버전·범위가 달라지면 계획을 다시 확인 받거나 해당 앱을 보류한다.
- ‘업데이트 시작’을 누르면 배치를 동결하고, 대상을 실행하기 전에 ‘Windows 권한 확인을 기다리는 중’을 표시한다. `ERROR_CANCELLED`를 받으면 ‘관리자 권한 승인을 취소했습니다’와 함께 ‘일반 권한으로 예정된 앱만 계속’ 및 ‘이번 실행 끝내기’를 제공한다. 기본은 실행 종료다. UAC 거부로 시작하지 않은 앱은 결과 화면에 미실행으로 집계하고 재선택할 수 있게 한다. 앱별 이력에는 실행을 시작한 시도만 남긴다. 동의 없이 보조 프로세스를 다시 띄우거나 승격 대상을 일반 권한으로 돌리지 않는다. 브로커 실행·인증 오류는 사용자 거부와 다른 사유로 표시한다. `src/freshet-app/src/app.rs:1052`, `src/freshet-app/src/app.rs:1118`, `src/freshet-core/src/list.rs:326`, `src/freshet-core/src/process.rs:528`
- 일반 권한 실행 중에 새로운 승격 필요가 밝혀지면 해당 실패를 기록하고 현재 방식대로 다음 실행을 위해 기억한다. 그 실행에서 승인된 목록에 뒤늦게 넣지 않는다. `src/freshet-app/src/app.rs:1262`, `src/freshet-app/src/app.rs:1309`

## 구현 순서와 검증

1. **실행 계획과 확인 화면** — 확인 화면과 실행기가 같은 계획을 쓰도록 정리한다. 성공한 머신 조회의 미일치와 조회 실패를 구분하고, 승격 여부·이유·일괄 실행 적격성을 각각 표현한다. 우선 기존 경로와 모의 실행으로 계획과 집계를 확인한다.
2. **큐와 실행기 연결** — 승인 세션 시작·항목 실행·중지·종료를 가짜 `Commands`와 브로커로 연결한다. 완료된 항목의 이력, 종료 코드, 설치 전후 검증, 모드와 로그를 기존 형식으로 유지한다. 먼저 `--preview`에 승인·거부·연결 끊김을 재현하는 가짜 브로커를 붙인다.
3. **Windows 경계와 배포 검증** — 신뢰 경로의 설치·교체, 승격 대상의 권한·소스·설치 범위 검증, 파이프 ACL·피어 확인, 연결 및 실행 시간 제한을 붙인다. WinGet의 실제 선택을 승인 대상과 동일하게 유지할 수 있는지 검증하고, 일반 사용자에게 쓰기 가능한 경로가 실행에 개입하면 출시를 보류한다. 그 전까지 단일 승인 경로는 모의 실행에서만 사용한다.
4. **지원 범위 제한과 출시** — 명시적으로 승인한 머신 대상부터 일괄 지원한다. 일괄 실행을 지원하지 않는 승격 대상은 화면에서 앱별 승인과 판단 근거를 제공한다. 버전·정책·준비 상태가 맞지 않으면 시작 전에 안내한다. 설치 상태가 불확실한 실패 뒤에는 재조회와 사용자의 새 실행 결정을 기다린다.

**의존성**  
새 크레이트는 필요하지 않을 것으로 본다. Win32 파이프·토큰 기능은 이미 쓰는 `windows` 0.62.2의 기능 플래그를 늘려 사용한다. 배치 식별자에 기존 `uuid` 1.29.3, 다이제스트에 기존 `ring` 0.17.14, 구조화한 메시지 직렬화에 기존 `serde_json` 1.0.154를 잠금 파일 버전으로 재사용하는 안이다. `net` 없이 빌드하는 경우에도 브로커에 사용하는 다이제스트 기능이 포함되도록 의존성 범위를 확인한다. `src/freshet-core/Cargo.toml:10`, `src/freshet-core/Cargo.toml:15`, `src/freshet-core/Cargo.toml:30`, `src/freshet-app/Cargo.toml:31`, `Cargo.lock:3715`, `Cargo.lock:3999`, `Cargo.lock:4956`, `Cargo.lock:5470`

**`cargo test -p freshet-core --features net`에 추가할 예시**

| 가짜 실행기 입력 | 기대 결과 |
| --- | --- |
| 0개, 일반 앱만, `일반 A → 승격 B → 일반 C → 승격 D`, 지원 승격 대상 여러 개만 선택 | 승인 요청 카운터 각각 0, 0, 1, 1. 혼합 순서 유지. 일반 앱은 브로커에 전달되지 않고, 한 번에 설치 한 건만 실행 |
| 머신 범위 성공·빈 결과·파싱 실패, `PlainPackages`와 `AdminPackages`, MSI/WiX·EXE·Store, 범위 중복 | 확인 화면의 수와 실행 계획 일치. 일반 권한 MSI도 기존 규칙에 따라 `ALLUSERS=1` 유지. 브로커는 확인된 머신 MSI/WiX에만 속성을 추가 |
| 초기 승인 거부, 승인 대기 중 중지, 다른 계정으로 승인, 브로커 시작 오류 | 승인 재호출 0회. 승인 거부·계정 불일치 후 패키지 시작 0회. 사용자가 계속을 선택한 경우에만 일반 경로 실행. 거부·오류·미실행 구분 |
| 실행 중 표준 권한 앱이 `0x80073D28` 반환, 확인 이후 버전 또는 소스 변경 | 기억 동작은 유지하고 같은 실행에서 추가 승격하지 않음. 변경된 패키지에 대한 대체 버전·소스 실행 없음 |
| 크기 초과 메시지, 중복·순서 위반·재생, 등록되지 않은 소스, 잘못된 설치 모드, 승인 후 목표 버전·범위 변경 | 스폰 0회. 실행 결과가 아닌 검증 오류로 처리 |
| 현재 승격 앱 실행 중 사용자 중지, 앱당 시간 제한, 연결 끊김, 기록 쓰기 실패 | 다음 앱 시작 없음. 확인한 실행 결과만 기록. 중간 장애는 확인 필요로 표시하고 재조회 전 자동 재시도 없음 |
| stdout/stderr 조각, 성공·재시작·실패 코드, 기존 이력의 `RetryOf` | UI에는 진행 이벤트가 도착하고 파일에는 한 번만 기록. 원래 사용자의 조회로 실제 모의 버전을 확인. 기존 결과 분류 및 재시도 연결 유지 |

기존 `elevated_attempts`, `machine_wide_runs_elevated_unless_turned_off`, `machine_wide_msi_gets_all_users`와 큐 테스트를 회귀 기준으로 사용한다. `src/freshet-core/src/tests.rs:882`, `src/freshet-core/src/tests.rs:963`, `src/freshet-core/src/tests.rs:1096`, `src/freshet-core/src/tests.rs:1131`

Windows 쪽은 일반 권한 테스트 더블과 로컬 파이프만 사용해 승인 요청 호출 횟수, 시간 제한, 위조 피어·타 세션으로 모델링한 토큰 거부, 연결 종료와 결과 전송을 확인한다. `cargo run -p freshet -- --preview`로 혼합 목록·승인 문구·취소 후 계속·진행률·기록을 확인한다. 현재 미리보기부터 가짜 실행기이며 브로커 모의 응답도 실제 권한 창을 띄울 필요가 없다. 설정 형식을 바꾸게 되면 원본과 복구를 다루고 CI에서 `scripts/compat-1x.ps1`로 1.x 읽기를 확인한다. UAC 표시 횟수는 모의 호출 수와 문서화한 정책 전제에서 판단한다. 실제 패키지 업그레이드·관리자 권한 실행·Freshet 자체 설치와 업데이트는 이 설계 검증에 포함하지 않는다. `src/freshet-app/src/main.rs:85`, `src/freshet-app/src/preview.rs:144`, `src/freshet-app/src/preview.rs:164`, `scripts/compat-1x.ps1:1`
