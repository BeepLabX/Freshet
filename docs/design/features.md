# Freshet 추가 기능 연구 및 로드맵 제안

> 기준 시점: Freshet `v2.2.1` (`origin/main` `ace99c1`)  
> 문서 성격: **설계 연구 문서** (구현 없음, 소스 코드 미수정)  
> 사실 구분: Freshet 현재 동작은 저장소 파일의 `파일:줄`을 직접 확인한 사실이며, 타사 제품 기능 및 외부 API(WinGet COM, Windows System Restore, Slint i18n 등)는 공개 문서·웹 검색 기반 정보로 구분해 기술한다.

---

## 1. 현재 기능 목록 및 로드맵 기준선

### 1.1 현재 구현된 기능 목록 (코드·문서 확인 기준)

| 영역 | 현재 기능 | 근거 위치 |
| --- | --- | --- |
| **목록 조회·검색** | `winget upgrade` UTF-8 비창 실행, 한/영 고정폭 표 파싱(잘린 항목 안전 제외), `winget list --upgrade-available --scope machine`으로 모든 사용자용 앱 판별, 이름·ID 검색, `F5`/`Ctrl+F`/`Ctrl+A` 단축키 | `src/freshet-core/src/process.rs:139-213, 311-324`, `src/freshet-core/src/table.rs:53-188`, `src/freshet-core/src/winget.rs:72-101, 153-160`, `src/freshet-app/ui/app.slint:1020-1035` |
| **패키지 제어 (행 메뉴)** | 보류(`ExcludedIds`), 숨김(`HiddenPackages`) 및 숨김 해제 화면, 이 버전 건너뛰기(`SkippedVersions`, 더 새 버전 시 자동 해제), 변경 내역 보기(`winget show` 파싱), 앱별 설치 창 모드(`Silent`/`Interactive`/설정 따름), 관리자 권한 설치 개별 지정 | `src/freshet-core/src/model.rs:240-305, 470-547`, `src/freshet-core/src/list.rs:195-299`, `src/freshet-core/src/notes.rs:25-71`, `src/freshet-app/src/app.rs:908-1011`, `src/freshet-app/ui/app.slint:154-174` |
| **알려진 문제 자동 보호** | 업데이트 시 깨지는 패키지(`KNOWN_ISSUES`, 예: `StablyAI.Orca`) 최초 발견 시 1회 자동 숨김 및 사유 팝업 안내(사용자가 해제 가능) | `src/freshet-core/src/known_issues.rs:16-28`, `src/freshet-core/src/model.rs:453-467`, `src/freshet-app/src/app.rs:703-705, 733-735` |
| **용량·아이콘 메타데이터** | `winget show`의 `Installer Url`을 공개 HTTPS + 공인 IP 전용 `HEAD` 요청(최대 6홉, 15초, 3워커, 12시간 캐시 `download-size-cache-v1.json`)으로 조회, 미확인 값을 0으로 합산하지 않음. 레지스트리 `DisplayIcon`·시작 메뉴 `AppsFolder` 기반 로컬 아이콘 추출 및 흰색 아이콘 다크 타일 처리 | `src/freshet-core/src/metadata.rs:53-231`, `src/freshet-core/src/net.rs:17-69`, `src/freshet-core/src/sizes.rs:66-99`, `src/freshet-core/src/icons.rs:51-142`, `src/freshet-app/src/icons.rs:15-54`, `docs/download-size-and-icons.md:1-19` |
| **업데이트 전 확인 창** | 선택 목록·예상 용량 합계·앱별 설치 창·관리자 권한 안내, `Uninstall` 레지스트리 폴더와 실행 프로세스 경로 대조로 실행 중 앱 경고, 사용 조건 동의 체크 후 시작 | `src/freshet-core/src/running.rs:33-64`, `src/freshet-app/src/running.rs:8-95`, `src/freshet-app/src/app.rs:1052-1123`, `src/freshet-app/ui/app.slint:906-938` |
| **실행·권한·진행 표시** | 선택 앱 순차 실행(현재 앱 완료 후 중지), `ALLUSERS=1` 자동 판단(MSI/WiX), 패키지 단위 UAC 승격(`--elevated-upgrade` + `ShellExecuteExW` `runas`), UAC 취소 시 `cancelled` 분리 기록, 10분 무응답 시 숨은 창 안내·60분 타임아웃, 작업 표시줄 진행률·완료 시 비활성 창 풍선 알림(60초 후 제거) | `src/freshet-core/src/engine.rs:73-198`, `src/freshet-core/src/list.rs:347-375`, `src/freshet-core/src/process.rs:347-578`, `src/freshet-core/src/progress.rs:21-103`, `src/freshet-app/src/platform.rs:543-614` |
| **업데이트 후 검증·오류 설명** | 종료 코드 0/3010/1641 시 `winget list` 최대 3회 재조회(2초 간격)로 `완료`·`앱 재시작 필요`·`다시 시작 필요`·`적용 확인 안 됨` 구분, 실행 전/후 `.exe` 존속 검사로 사일런트 삭제 탐지, 40여 종 종료 코드를 쉬운 말·다음 행동으로 설명, `실패한 앱 다시 선택` 및 `관리자 권한으로 다시 시도`(`retry_of` 연결) | `src/freshet-core/src/engine.rs:143-180`, `src/freshet-core/src/version.rs:24-40`, `src/freshet-core/src/explain.rs:28-91`, `src/freshet-core/src/list.rs:227-248`, `src/freshet-app/src/app.rs:1406-1472` |
| **이력·설정·복구·호환** | `%LOCALAPPDATA%\Freshet`에 이력 JSON·로그(조회 로그 30개 유지)·설정(`preferences.json` + `.bak` + 손상 시 `.corrupt` 보존) 저장, CSV 내보내기(수식 인젝션 방어 + UTF-8 BOM), 1.x 설정 역호환 유지 | `src/freshet-core/src/storage.rs:44-196`, `src/freshet-core/src/model.rs:84-120, 283-449`, `docs/usage.txt:81-95` |
| **자체 업데이트** | Velopack 기반 앱 시작 시 및 6시간 주기 확인, Ed25519 서명(`releases.win.json.sig`) + SHA-256 검증, 사전 릴리스 채널 토글, 앱 종료 후 원자적 교체 | `src/freshet-core/src/feed.rs:42-64`, `src/freshet-app/src/selfupdate.rs:11-202`, `src/freshet-app/src/app.rs:238-398` |
| **UI·테마·접근성** | Slint 기반 단일 인스턴스(`Local\Freshet-{user}`) 데스크톱 창, Windows 11 스타일 커스텀 제목표시줄(네이티브 스냅/리사이즈 유지), 시스템·라이트·다크·Windows 고대비 모드·움직임 줄이기, UIA 접근성 역할/라벨 | `src/freshet-app/src/platform.rs:141-175, 251-264, 276-540`, `src/freshet-app/ui/theme.slint:1-50`, `src/freshet-app/ui/caption.slint:1-62`, `src/freshet-app/ui/widgets.slint:51-241` |

### 1.2 `docs/roadmap.md` 기존 검토 항목 현황

`docs/roadmap.md:5-9`에는 일정이 미정인 다음 5개 항목이 등재되어 있다.

1. **2.0 정식 릴리스 뒤 1.x 소스 정리** (`src/Freshet` 및 1.x 전용 스크립트 삭제, 공용 글꼴·아이콘 이동) — 유지보수 작업.
2. **창을 닫은 뒤에도 새 업데이트를 알려 주는 백그라운드 알림** (도입 여부 미정) — 본 문서 **F1**에서 분석.
3. **설치 파일·실행 파일 코드 서명** — 본 문서 **F15**에서 분석.
4. **영어 UI** — 본 문서 **F14**에서 분석.
5. **WinGet 구조화 API(COM)로 표 출력 파싱 대체** — 본 문서 **F16**에서 분석.

---

## 2. 경쟁·유사 제품 비교 조사

> 외부 제품 정보는 공식 문서 및 공개 자료(웹 검색)를 기준으로 정리했으며, Freshet 열만 저장소 코드 확인 사실이다. 제3자 바이너리·에셋은 사용하지 않았다.

| 비교 항목 | **Freshet 2.2.1** | **UniGetUI** (구 WingetUI) | **Microsoft Store** | **Patch My PC Home Updater** | **Chocolatey GUI** | **Topgrade** | **Ninite** (Free / Pro) |
| --- | --- | --- | --- | --- | --- | --- | --- |
| **패키지 소스** | winget (`winget`, `msstore`) | 다중(WinGet, Scoop, Choco, Pip, Npm 등) | Store(MSIX/일부 Win32) | 자체 큐레이션 500+ 앱 | Chocolatey 저장소 | 시스템 전체(winget, scoop, OS, 언어 도구 등) | 자체 큐레이션 목록 |
| **백그라운드 알림 / 트레이** | 없음(완료 시에만 일시 풍선) | 트레이 상주, 주기적 확인 및 토스트 알림 | OS 백그라운드 자동 확인·알림 | 트레이/스케줄 실행 | 백그라운드 서비스 옵션(`useBackgroundService`) | CLI 도구(실행 종료 시 데스크톱 알림 옵션) | Free 없음 / Pro 에이전트 |
| **예약 / 자동 업데이트** | 없음(수동 실행) | 내장 스케줄러(체크·자동 업데이트·백업 주기) | 기본 자동 업데이트 | 내장 일간/주간 스케줄러 | GUI 내장 스케줄 없음(작업 스케줄러 연동) | 외부 작업 스케줄러 필요 | Free 없음 / Pro 정책 기반 자동 |
| **버전 고정 / 건너뛰기** | 보류, 단일 버전 건너뛰기, 숨김(winget pin 미연동) | 패키지별 업데이트 무시/고정(Pin) 지원 | 지원 안 함(최신만) | 앱별 자동 업데이트/스캔 비활성화 | GUI에서 Pin/Unpin 지원 | 매니저 단위 비활성화(`--disable`), 개별 앱 pin 미흡 | Free 미선택 / Pro 버전 제어 |
| **업데이트 전 복원 지점** | 없음 | 미지원(패키지 목록 백업만) | 없음 | **지원**(업데이트 전 시스템 복원 지점 생성 옵션) | 없음 | 없음 | 없음 |
| **실패 재시도 / 롤백** | 수동 `실패한 앱 다시 선택`·`관리자 재시도`, 자동 재시도/롤백 없음 | 재시도/관리자 재시도 지원 | 자동 재시도 | 재시도 지원 | 수동 재시도 | 실패 시 대화형 재시도(`--no-retry`로 비활성화) | Pro 재시도 정책 |
| **실행 중 앱 처리** | 사전 탐지·경고 + `app-restart` 사후 안내 | 설치 전 대상 프로세스 종료 옵션(강제 종료 포함) | 사용 중 지연 후 재시작 요청 | 업데이트 전 실행 중 앱 자동 종료 옵션 | 패키지 스크립트 의존 | 매니저별 처리(강제 종료 없음) | 다음 재부팅·종료 시 처리 |
| **변경 내역 / 릴리스 노트** | 행 메뉴 `변경 내역 보기`(`winget show` + URL) | 패키지 상세 정보·매니페스트/URL 표시 | 스토어 상세 페이지 "새로운 기능" | 릴리스 노트/웹 링크 일부 | 패키지 메타데이터·릴리스 노트 탭 | 없음(CLI 출력 위주) | 없음 |
| **업데이트 후 검증** | **강함**(`winget list` 3회 재확인 + `.exe` 존속 확인) | 매니저 반환 코드 위주 | OS 배포 상태(`DeploymentProgress`) | 설치 버전 재스캔 | Choco 패키지 상태 확인 | CLI 종료 코드 위주 | Pro 에이전트 실시간 감사 |
| **내보내기 / 가져오기 (PC 이전)** | 이력 CSV 내보내기만(목록·설정 없음) | JSON 번들 내보내기/가져오기 + 자동 백업 보관 | 계정 기반 라이브러리(유료/무료 앱) | 앱 선택/설정 내보내기·가져오기 | `.config` XML 내보내기/가져오기 | 설정(`topgrade.toml`)만 | Free 커스텀 EXE / Pro 중앙 콘솔 |
| **프록시 / 네트워크 제어** | 미지원(`net.rs` `.proxy(None)` 고정) | 프록시 URL·인증·매니저별 호환 설정 | Windows 시스템 프록시·계량 연결 준수 | 시스템 프록시 | Choco CLI 프록시 설정 상속 | 환경 변수·하위 도구 위임 | 시스템/에이전트 프록시 |
| **다국어 (영어 포함)** | 한국어 전용 | 다국어 커뮤니티 번역(JSON) | OS 언어 추종 | 영어 중심 일부 다국어 | 다국어 리소스 지원 | 영어 CLI | 영어 |
| **코드 서명** | 미서명(SmartScreen 경고) | 서명됨(프로젝트 인증서/SignPath 등) | MS 서명 | 서명됨 | 서명됨 | 릴리스 아티팩트 중심 | 서명됨 |
| **구현 기술·경량성** | Rust + Slint (`~20MB`, 전용 8.2MB) | C# + WinUI 3 (상대적으로 무거움) | UWP / WinAppSDK | .NET 데스크톱 | C# + WPF | Rust CLI | 네이티브 소형 스텁 |

**비교 시사점:**
- **Freshet만의 강점**은 `winget`의 불완전한 성공 보고를 그대로 믿지 않고 **설치 후 버전 재조회 + `.exe` 소멸 탐지 + 쉬운 한국어 오류 풀이 + 경량성(`33ms` 재시작, `8.2MB` 전용 메모리)**을 갖춘 점이다.
- 반면 UniGetUI·Patch My PC·Chocolatey GUI 대비 **예약/알림, 목록 내보내기/가져오기, 프록시/네트워크 제어, 코드 서명, 다국어, `winget pin` 연동**이 비어 있다.
- 단, UniGetUI처럼 다중 패키지 매니저·강제 프로세스 킬·과다한 옵션을 들이면 Freshet의 "단순하고 예측 가능한 업데이트 관리" 원칙이 훼손되므로 선별 도입이 필수적이다.

---

## 3. 후보 기능 도출 및 상세 설계 평가 (16개)

각 후보는 현재 코드 기준 구현 상태를 **[이미 있음 / 부분 / 없음]**으로 표기하고, 연관된 선행/병행 설계 축(**[권한] 관리자 권한 1회 승인**, **[UI] UI 재설계**, **[제목] 제목표시줄**)과의 관계를 명시한다.

---

### F1. 창 닫은 뒤 백그라운드 알림 (트레이 상주 / 정기 확인)
- **기존 구현 여부**: **부분** (`docs/roadmap.md:6` 검토 항목. 현재 완료 알림은 앱 실행 중 비활성 창일 때만 60초간 트레이 풍선으로 표시되며(`src/freshet-app/src/platform.rs:573-614`, `src/freshet-app/src/app.rs:1333-1337`), 창을 닫으면 프로세스가 종료됨(`src/freshet-app/src/app.rs:1501-1510`).)
- **우선순위**: **상** | **난이도**: **M** | **사용자 가치**: 상 | **대상 사용자**: 상시 최신 상태를 유지하고 싶은 일반·파워 사용자
- **문제**: 사용자가 앱을 직접 열어 F5를 누르기 전까지는 새 업데이트 유무를 알 수 없다. 단, `docs/usage.txt:100`은 "서비스·자동 실행 작업을 만들지 않는다"고 명시하고 있다.
- **제안**: **선택형(Opt-in)** 백그라운드 모드 도입.
  1. 설정에 `창을 닫아도 알림 영역에 유지` 및 `주기적 업데이트 확인(예: 12시간/24시간)` 토글 추가(기본값 `false` 유지).
  2. 트레이 상주 시 Slint 창은 `HideWindow`로 숨기되 메모리 점유를 최소화하고(현재 전용 메모리 ~8.2MB), 주기 스캔 결과 **이전에 알리지 않은 새 업데이트(보류/숨김/건너뛰기 제외)**가 있을 때만 Windows 알림 표시.
  3. 로그인 시 자동 시작은 사용자가 명시적으로 켠 경우에만 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`에 등록하고, 끄면 즉시 제거.
- **대안과 기각 이유**:
  - *Windows Service 상시 구동*: `LOCALAPPDATA` 사용자 컨텍스트 winget·MS Store 조회와 호환이 나쁘고(`msstore`/사용자별 설치 누락) 설치 시 관리자 권한을 요구해 기각.
  - *무조건 트레이 최소화*: X 버튼을 눌렀을 때 종료를 기대하는 사용자를 혼란스럽게 하므로 Opt-in으로 제한.
- **영향 범위**: `src/freshet-core/src/model.rs` (`Preferences`에 `tray_on_close`, `background_check_hours`, `auto_start`, `last_notified_updates` 추가), `src/freshet-app/src/app.rs` (`close_requested`, 타이머), `src/freshet-app/src/platform.rs` (트레이 메뉴·아이콘 클릭 복원·Toast/Notify), `src/freshet-app/ui/app.slint`, `docs/usage.txt`.
- **위험·호환성**:
  - `Preferences` 신규 필드는 `RawPreferences`의 `Option<serde_json::Value>` 관용 파서(`model.rs:346-364`)로 추가해 1.x 호환성 유지(1.x 저장 시 신규 필드 소실 경고는 기존과 동일).
  - Windows 알림 영역(WNDPROC) 이벤트 루프와 `custom_caption` 서브클래싱(`platform.rs:331`)이 충돌하지 않도록 메시지 ID를 분리해야 함.
- **의존 관계 및 크레이트**: 기존 `windows = "0.62.2"`의 `Win32_UI_Shell`(`Shell_NotifyIconW`) 확장으로 충분. WinUI Toast가 필요할 경우에도 `windows` 크레이트에 `UI_Notifications` 피처만 추가하면 되어 신규 크레이트 불필요.
- **다른 설계와의 연관**: **[제목]** `platform.rs`의 `caption_proc`에서 `WM_SYSCOMMAND`/`SC_CLOSE` 및 트레이 콜백 메시지 처리 연계 필요. **[UI]** 설정 페이지에 백그라운드 섹션 추가. **[권한]** 백그라운드 스캔은 비관리자 권한으로만 실행(UAC 팝업 금지).
- **확인 방법**: `preferences-2.0.json` 1.x 역호환 테스트(`scripts/compat-1x.ps1`), 트레이 닫기→복원 수동 검증, `freshet-core` 알림 중복 억제 단위 테스트.

---

### F2. 예약 / 자동 업데이트 (Scheduled / Unattended Update)
- **기존 구현 여부**: **없음** (현재는 `ReviewBox`에서 사용자가 매번 약관 동의 후 수동 시작 `src/freshet-app/ui/app.slint:931-936`, `src/freshet-app/src/app.rs:1052-1123`).
- **우선순위**: **중** | **난이도**: **L** | **사용자 가치**: 중~상 | **대상 사용자**: 다수 앱을 무인 관리하려는 파워 사용자·소규모 사무 PC
- **문제**: UniGetUI·Patch My PC의 핵심 인기 기능인 예약 업데이트가 없어 매번 수동 실행해야 한다. 반면 Freshet은 UAC·실행 중 앱 종료·사용 조건 동의를 안전장치로 두고 있어 무작정 무인 실행하면 데이터 손실·실패가 급증한다.
- **제안**: F1(백그라운드) 및 "관리자 권한 1회 승인" 이후 단계에서 **보수적 자동 업데이트 모드** 도입.
  1. 기본은 비활성화. 활성화 시 `사용 조건 사전 일괄 동의` 확인을 받고, **무인 실행 가능 대상**을 `(실행 중 아님 && 설치 창=Silent && 관리자 권한 불필요 또는 1회 승인 범위 내 && 보류/숨김/건너뛰기 아님)`으로 제한.
  2. 실행 중이거나 UAC가 필요한 앱은 건너뛰고 알림으로 "수동 확인 필요 N개"만 보고.
  3. 대안: Windows 작업 스케줄러 등록 대신 앱 자체 백그라운드/지정 시각 트리거 또는 `--scheduled` CLI 모드(작업 스케줄러 연동용) 제공.
- **대안과 기각 이유**:
  - *모든 앱 무조건 자동 업데이트*: 실행 중인 브라우저/메신저/에디터 강제 종료로 작업 손실, UAC 창 방치로 60분 타임아웃(`engine.rs:131`) 유발.
- **영향 범위**: `src/freshet-core/src/model.rs`, `src/freshet-core/src/list.rs` (자동 실행 필터링), `src/freshet-app/src/app.rs`, `src/freshet-app/src/main.rs`, `src/freshet-app/ui/app.slint`.
- **위험·호환성**: 무인 실패 시 반복 재시도로 네트워크/로그를 소모하지 않도록 동일 버전 실패 시 자동 재시도 상한(예: 1회) 필수.
- **의존 관계 및 크레이트**: F1(트레이/백그라운드), F6(실행 중 앱 판정 정확도), **[권한] 관리자 권한 1회 승인** 설계에 강하게 의존. 추가 크레이트 불필요(`chrono` 이미 존재).
- **다른 설계와의 연관**: **[권한]** UAC 없는 무인 업데이트는 비관리자 앱만 가능하거나, 1회 승인된 상승 도우미/예약 작업(`Run with highest privileges`) 설계가 선행되어야 함.
- **확인 방법**: `--preview` 및 단위 테스트에서 실행 중 앱·admin 앱 제외 필터 검증.

---

### F3. 버전 고정(`winget pin`) 및 범위·영구 건너뛰기
- **기존 구현 여부**: **부분** (`Preferences.excluded_ids` 보류 및 `SkippedVersion` 단일 버전 건너뛰기가 Freshet 내부에만 저장됨 `src/freshet-core/src/model.rs:266-289`, `src/freshet-core/src/list.rs:195-223`. `explain.rs:68`에는 `0x8A150068` "버전 고정됨" 오류 해석만 존재하며 `winget pin` 명령 연동은 없음.)
- **우선순위**: **상** | **난이도**: **M** | **사용자 가치**: 상 | **대상 사용자**: 특정 메이저 버전(예: `1.*`)만 유지하거나 CLI `winget upgrade --all`과 상태를 공유하려는 개발자·파워 사용자
- **문제**: 현재 Freshet의 `보류`·`건너뛰기`는 `preferences.json`에만 적용되어(`docs/usage.txt:65`), 터미널에서 `winget upgrade --all`이나 타 도구를 실행하면 그대로 덮어씌워진다. 또한 "현재 메이저 버전(`2.*`) 내에서만 업데이트" 같은 범위 고정이 불가능하다.
- **제안**:
  1. `winget pin list`를 조회해 외부에서 이미 핀된 패키지 상태를 UI 배지("winget 고정됨" / 범위 핀 vs `--blocking`)로 표시.
  2. 행 메뉴에 `winget에 버전 고정(현재 버전 / 메이저 범위 2.*)` 및 `고정 해제` 추가(`winget pin add --installed --exact --id ...` / `winget pin remove`).
  3. 기존 Freshet 내부 `보류`/`이 버전 건너뛰기`는 1.x 호환과 빠른 로컬 토글을 위해 그대로 유지하고, "CLI와 공유"가 필요할 때 `winget pin`을 선택적으로 사용.
- **대안과 기각 이유**:
  - *로컬 보류/건너뛰기를 `winget pin`으로 완전 대체*: 1.x와의 `ExcludedIds` 설정 호환(`scripts/compat-1x.ps1`)이 깨지고, 매 토글마다 느린 `winget.exe` 서브프로세스를 기다려야 함.
- **영향 범위**: `src/freshet-core/src/winget.rs` (`pin list/add/remove` 인자·파싱), `src/freshet-core/src/process.rs`, `src/freshet-core/src/list.rs`, `src/freshet-app/src/app.rs`, `src/freshet-app/ui/app.slint`.
- **위험·호환성**:
  - `winget pin add --blocking`은 CLI에서 `--include-pinned`로도 우회되지 않으므로, 사용자가 해제할 수 있는 명확한 UI 경로 제공 필요.
  - 로컬 `winget v1.30.320`에서 `winget pin add/remove/list` 지원 확인됨.
- **의존 관계 및 크레이트**: `freshet-core::table` 표 파서 재사용 가능(또는 F16 COM API 전환 시 구조화 핀 조회로 대체 가능). 신규 크레이트 불필요.
- **다른 설계와의 연관**: **[UI]** 행 상태 알약(`StatusPill`) 및 행 메뉴 정리 필요.
- **확인 방법**: `winget pin list` 출력 픽스처 파싱 테스트, `winget.rs` 인자 생성 단위 테스트.

---

### F4. 업데이트 전 Windows 시스템 복원 지점 생성
- **기존 구현 여부**: **없음**
- **우선순위**: **중** | **난이도**: **M** | **사용자 가치**: 중~상 | **대상 사용자**: 드라이버/런타임/대규모 앱 업데이트 전 안전망을 원하는 일반 사용자
- **문제**: Patch My PC Home Updater처럼 업데이트 실패·호환성 파손 시 OS 전체 상태를 직전으로 되돌릴 수 있는 안전망이 없다.
- **제안**:
  1. `ReviewBox` 또는 설정에 **"업데이트 시작 전 시스템 복원 지점 만들기"** 옵션(기본 OFF 또는 대량/관리자 업데이트 시 선택 체크) 제공.
  2. Win32 `SRSetRestorePointW` (`BEGIN_SYSTEM_CHANGE` + `APPLICATION_INSTALL` → 큐 완료 후 `END_SYSTEM_CHANGE`) 호출.
- **대안과 기각 이유**:
  - *매 업데이트마다 무조건 생성*: Windows는 기본 24시간 생성 빈도 제한(`SystemRestorePointCreationFrequency`)이 있고, 매번 **관리자 권한(UAC)**을 요구하며 SSD 공간과 수~수십 초의 대기 시간을 유발하므로 선택형으로 두어야 함.
- **영향 범위**: `src/freshet-core/Cargo.toml` (`windows` 피처에 `Win32_System_Restore` 검토), `src/freshet-core/src/process.rs` (또는 전용 상승 헬퍼 모드), `src/freshet-app/src/app.rs`, `src/freshet-app/ui/app.slint`.
- **위험·호환성**:
  - **권한**: `SRSetRestorePointW`는 관리자 권한 필수. 현재 비관리자 프로세스 구조에서는 UAC 프롬프트 1회 추가 발생.
  - Windows에서 시스템 보호(System Restore)가 꺼져 있는 PC가 많아 실패/미지원 시 업데이트 자체를 막지 말고 경고만 남기고 진행(또는 사용자 확인)해야 함.
- **의존 관계 및 크레이트**: `windows = "0.62.2"` 기존 의존성에 `Win32_System_Restore` 피처만 추가(새 크레이트 불필요). **[권한] 관리자 권한 1회 승인**과 결합하면 UAC 1번으로 복원 지점 생성 + 관리자 설치를 묶을 수 있어 시너지가 매우 큼.
- **다른 설계와의 연관**: **[권한]** 1회 승인 상승 헬퍼에 복원 지점 생성 단계를 편입하면 UAC 중복을 없앨 수 있음. **[UI]** `ReviewBox`에 체크박스/진행 상태 표시.
- **확인 방법**: 비관리자/시스템 보호 꺼짐 오류 처리 단위 테스트, 일회용 VM에서 `vssadmin`/복원 지점 목록 확인(로컬 실행 금지 규칙 준수).

---

### F5. 실패 자동 재시도 및 롤백 가이드
- **기존 구현 여부**: **부분** (수동 `실패한 앱 다시 선택` `src/freshet-core/src/list.rs:238-244`, 이력 상세의 `관리자 권한으로 다시 시도` 및 `HistoryEntry.retry_of` 기록 `src/freshet-app/src/app.rs:1440-1472`, `src/freshet-core/src/model.rs:118-119`. 자동 재시도·백오프 및 이전 버전 롤백 없음.)
- **우선순위**: **중** | **난이도**: **M** | **사용자 가치**: 중 | **대상 사용자**: 일시적 네트워크 오류나 파일 잠금으로 실패를 자주 겪는 사용자
- **문제**: 일시적 다운로드 실패(`0x8A150008`), 다른 설치 진행 중(`0x8A150102`, `1618`)으로 실패해도 큐가 끝나고 사용자가 수동으로 다시 선택해 돌려야 한다. 또한 `winget` 자체는 범용 이전 버전 자동 롤백을 보장하지 않는다(설치 파일이 사라졌거나 이전 버전 매니페스트가 없을 수 있음).
- **제안**:
  1. **제한적 자동 재시도**: `explain.rs`에서 일시적 오류로 분류 가능한 코드(`0x8A150008` 내려받기 실패, `0x8A150102`/`1618` 다른 설치 진행 중, `0x8A15006D` 서비스 사용 중)에 한해 큐 말미에 **최대 1회(짧은 대기 후) 자동 재시도** 옵션 제공.
  2. **이전 버전 다운그레이드 안내(수동 롤백 보조)**: 업데이트 후 `failed`/`unverified`이고 `before` 버전이 확인된 경우, 이력 상세에서 `winget install --id <id> --version <before>`가 가능한지(`winget show --version <before>`) 사전 조회 후 사용자 승인 기반으로 복구 실행 안내.
- **대안과 기각 이유**:
  - *모든 실패 자동 재시도*: `1603`/`0x8A150101`(앱 실행 중)/해시 불일치(`0x8A150011`)는 재시도해도 동일 실패하거나 시간만 낭비.
  - *완전 자동 다운그레이드 롤백*: 일부 MSI/EXE는 구버전 덮어쓰기를 거부하거나 제거 시 사용자 설정을 삭제해 데이터 손실 위험이 큼(반드시 사용자 확인 필요).
- **영향 범위**: `src/freshet-core/src/explain.rs` (`is_transient` 분류), `src/freshet-core/src/list.rs` (`run_queue` 재시도 패스), `src/freshet-core/src/winget.rs`, `src/freshet-app/src/app.rs`.
- **위험·호환성**: `retry_of`가 이미 `HistoryEntry`에 존재하므로(`model.rs:118-119`) 이력 스키마 변경 없이 호환 가능.
- **의존 관계 및 크레이트**: 신규 크레이트 없음.
- **다른 설계와의 연관**: **[UI]** 큐 배너에 "재시도 중" 상태 표시, 이력 상세에 "이전 버전 설치 가능 여부 확인" 버튼 추가.
- **확인 방법**: 모의 `Commands`로 일시적 오류 코드 1회 재시도 후 성공/실패 기록 및 `retry_of` 연결 검증.

---

### F6. 실행 중 앱 처리 고도화 (정상 종료 요청·재실행)
- **기존 구현 여부**: **부분** (`src/freshet-core/src/running.rs:33-64`와 `src/freshet-app/src/running.rs:8-95`에서 설치 폴더 기반 실행 중 프로세스 탐지 및 `ReviewBox` 경고 `app.slint:921`, `app.rs:1086-1116`. 프로세스 종료 요청·대기·업데이트 후 재실행은 없음.)
- **우선순위**: **상** | **난이도**: **M** | **사용자 가치**: 상 | **대상 사용자**: Chrome, VS Code, 카카오톡 등 상시 실행 앱이 자주 실패하거나 `app-restart`로 남는 모든 사용자
- **문제**: 실행 중인 앱이 있으면 `ReviewBox`에서 경고만 할 뿐, 사용자가 일일이 창을 찾아 닫아야 하며 백그라운드 트레이 상주 앱(예: 메신저, 클라우드 드라이브)은 닫기 버튼을 눌러도 살아 있어 업데이트가 실패(`0x8A150101`)하거나 `앱 재시작 필요`로 남는다.
- **제안**:
  1. `ReviewBox`의 실행 중 앱 행 옆에 **"정상 종료 요청(WM_CLOSE)"** 또는 **"창 닫고 계속하기"** 보조 동작 제공(업데이트 시작 전 프로세스 종료 대기, 최대 5~10초 후에도 살아있으면 사용자에게 수동 종료 안내 — **강제 `TerminateProcess`는 기본 미사용**).
  2. 현재 `running.rs`는 `InstallLocation`/`DisplayIcon` 폴더 매칭만 사용(`running.rs:33-54`)해 UWP/MSIX(`WindowsApps`)나 런처 경로가 다른 앱을 놓칠 수 있으므로 `AppUserModelId`/패키지 풀네임 매칭 보완.
  3. 선택 옵션: Freshet이 정상 종료한 앱 목록을 기억해 업데이트 성공 후 재실행 여부 묻기(비상승 권한으로만 실행).
- **대안과 기각 이유**:
  - *Patch My PC / UniGetUI식 기본 강제 프로세스 킬*: 문서 편집기·브라우저·메신저의 미저장 데이터 손실 위험이 크고, 시스템/보호 프로세스 종료 시도 시 권한 오류 유발.
- **영향 범위**: `src/freshet-app/src/running.rs` (프로세스 PID·메인 윈도우 `WM_CLOSE` 전송, MSIX 패키지 매칭), `src/freshet-core/src/running.rs`, `src/freshet-app/src/app.rs`, `src/freshet-app/ui/app.slint`.
- **위험·호환성**:
  - 잘못된 프로세스에 `WM_CLOSE`를 보내지 않도록 `running.rs:9`의 공유 폴더 제외 규칙(`SHARED`)을 엄격히 유지.
  - 관리자 권한으로 실행 중인 대상 앱에는 비관리자 Freshet의 `WM_CLOSE`가 UIPI(User Interface Privilege Isolation)로 차단될 수 있으므로 실패 시 사용자 수동 종료 안내로 폴백.
- **의존 관계 및 크레이트**: 기존 `windows = "0.62.2"`의 `Win32_UI_WindowsAndMessaging`(`EnumWindows`, `GetWindowThreadProcessId`, `PostMessageW`) 활용. 신규 크레이트 불필요.
- **다른 설계와의 연관**: **[UI]** `ReviewBox` 항목별 "실행 중 · 종료 요청" 인라인 액션 추가.
- **확인 방법**: `freshet-core::running` 폴더 매칭 테스트 확장, `--preview`에서 `ReviewBox` 종료 요청 상태 흐름 확인.

---

### F7. 변경 사항(릴리스 노트) 미리보기 개선
- **기존 구현 여부**: **부분** (행 메뉴 `변경 내역 보기` 클릭 시 `winget show`를 실행해 `Release Notes`와 `Release Notes Url`을 최대 6,000자로 잘라 `DialogBox`에 평문 표시 `src/freshet-core/src/notes.rs:9-71`, `src/freshet-app/src/app.rs:966-1011`.)
- **우선순위**: **중** | **난이도**: **S~M** | **사용자 가치**: 중 | **대상 사용자**: 업데이트 전 보안 패치·주요 변경(Breaking change)을 확인하고 싶은 사용자
- **문제**: 현재는 1) 매번 행 메뉴를 열어 2단계 클릭 후 로딩을 기다려야 하고, 2) `DialogBox`가 단일 모달이라 여러 앱을 비교할 수 없으며, 3) `winget show` 메타데이터 조회(`metadata.rs:203`) 시 이미 받아온 출력에서 릴리스 노트와 홈페이지 URL을 버리고 용량 URL만 파싱한다(`metadata.rs:211`).
- **제안**:
  1. `DownloadMetadata::estimate`가 이미 실행하는 `winget show` 응답에서 `notes::parse` 결과(릴리스 노트 요약·URL·게시자/홈페이지 URL)를 **함께 추출해 메모리/단기 캐시**에 보관 → `변경 내역 보기` 즉시 표시.
  2. 목록 행 또는 선택 요약(또는 우측/하단 상세 패널)에 1줄 요약/웹 링크 바로 열기 제공.
- **대안과 기각 이유**:
  - *GitHub Releases/외부 웹 크롤링*: 비공개 도메인·리다이렉트·HTML 파싱으로 네트워크 부하와 보안 표면(`net.rs` 정책)이 급증하므로 `winget show` 매니페스트 범위 내로 제한.
- **영향 범위**: `src/freshet-core/src/metadata.rs`, `src/freshet-core/src/notes.rs`, `src/freshet-app/src/app.rs`, `src/freshet-app/ui/app.slint`.
- **위험·호환성**: URL 열기는 `notes.rs:26`의 `http`/`https` 스킴 검증을 반드시 유지해 임의 스킴 실행 방지.
- **의존 관계 및 크레이트**: F16(COM API 전환) 시 `winget show` 프로세스 호출 자체가 구조화 객체 조회로 대체되어 속도가 더 빨라짐. 신규 크레이트 불필요.
- **다른 설계와의 연관**: **[UI]** UI 재설계에서 마스터-디테일(행 선택 시 우측/하단 정보 패널)을 채택할 경우 가장 자연스럽게 녹아드는 기능.
- **확인 방법**: `notes::parse` 및 `metadata.rs` 통합 파싱 단위 테스트.

---

### F8. 업데이트 후 확인(검증) 강화
- **기존 구현 여부**: **부분** (`src/freshet-core/src/engine.rs:143-170`에서 종료 코드 0/3010/1641 이후 `winget list --id --exact` 3회 재확인, `version::target_reached` 비교, `installed_program`으로 `.exe` 소멸 여부 확인.)
- **우선순위**: **상** | **난이도**: **S~M** | **사용자 가치**: 상 | **대상 사용자**: 전체 사용자(특히 `적용 확인 안 됨`을 자주 겪는 앱 사용자)
- **문제**:
  1. `version::target_reached`(`src/freshet-core/src/version.rs:24-40`)가 프리릴리스/벤더 접미사(`1.2.3-beta`, `2.0.1+build`)나 버전 포맷 불일치(`winget`이 `25.01`을 주는데 레지스트리가 `25.01.0.0`인 경우 등)를 보수적으로 `false` 처리해 실제 성공인데 `적용 확인 안 됨(unverified)`으로 분류하는 경우가 있다.
  2. `installed_program`은 `DisplayIcon`이 `.exe`일 때만 동작해(`src/freshet-core/src/icons.rs:123-127`) `.ico`를 쓰거나 MSIX인 앱의 사일런트 파손은 감지하지 못한다.
  3. `msstore` 소스는 `--version` 고정이 불가능해(`winget.rs:56`) Store가 반환한 최신 버전이 목록 스캔 시점보다 더 올라갔을 때 확인 오차가 생길 수 있다.
- **제안**:
  1. `winget list` 외에 레지스트리 `Uninstall\DisplayVersion` 보조 비교 및 `1.2.3` vs `1.2.3.0` 같은 후행 `.0` 정규화 / `target_reached` 로깅 세분화(단, 프리릴리스·문자열 추측은 금지 유지).
  2. 업데이트 전·후 `InstallLocation` 내 파일 존재 확인(디렉터리 비어있음 방지)을 `installed_program` 보조 지표로 추가.
  3. 완료 후 `msstore`나 재시작 대기 앱이 있는 경우, "앱 종료 감지 시 자동 재검증" 트리거 연계.
- **대안과 기각 이유**:
  - *종료 코드 0이면 무조건 성공 처리*: Freshet의 핵심 차별 가치(거짓 성공 방지, `engine.rs:124-126`)를 훼손하므로 불가.
- **영향 범위**: `src/freshet-core/src/version.rs`, `src/freshet-core/src/engine.rs`, `src/freshet-core/src/icons.rs`, `src/freshet-app/src/icons.rs`.
- **위험·호환성**: 과도한 버전 느슨화는 "구버전인데 성공으로 오판" 위험을 만들므로, 보수적 정규화(명확한 trailing `.0` 등) 외에는 기존 엄격성 유지.
- **의존 관계 및 크레이트**: F16(COM API) 도입 시 `winget list` 텍스트 파싱 한계(`winget.rs:163-173`)가 해소됨. 신규 크레이트 불필요.
- **다른 설계와의 연관**: 없음(코어 신뢰성 개선).
- **확인 방법**: `freshet-core`의 `version.rs`·`engine.rs` 픽스처 단위 테스트.

---

### F9. 목록·설정 내보내기 / 가져오기
- **기존 구현 여부**: **부분** (업데이트 이력 CSV 내보내기만 존재 `src/freshet-core/src/storage.rs:184-196`, `src/freshet-app/src/app.rs:1474-1483`. 설정·보류·숨김·설치 패키지 목록의 내보내기/가져오기 없음.)
- **우선순위**: **상** | **난이도**: **S~M** | **사용자 가치**: 상 | **대상 사용자**: 설정 백업이 필요하거나 설치된 앱 목록을 보관·공유하려는 사용자
- **문제**: 현재 백업은 "설정 → 데이터 폴더 열기 후 폴더 복사"(`docs/usage.txt:87`)라는 수동 안내뿐이며, 설치된 전체 앱 목록(`winget export` 포맷)과 Freshet 규칙(보류·숨김·건너뛰기·앱별 설치 창·관리자 지정)을 한 번에 내보내고 복원할 수 없다.
- **제안**:
  1. **Freshet 프로필 백업/복원**: `preferences.json`의 검증된 설정/보류/숨김/설치방식/관리자 목록을 JSON으로 내보내고, 가져올 때는 `Preferences::parse` + 원자적 백업(`.bak`) 후 병합 또는 덮어쓰기 선택 제공.
  2. **설치된 앱 목록 내보내기/가져오기**: `winget export -o <file> --include-versions` 래핑으로 표준 winget JSON 내보내기, 가져오기 시에는 `ReviewBox`와 유사한 확인 창을 띄워 이미 설치된 앱 제외(`--no-upgrade` / 비교 필터) 후 미설치 앱만 순차 설치(또는 설치 안내).
- **대안과 기각 이유**:
  - *`winget import` 무조건 바로 실행*: 사용자 확인 없이 다수의 앱이 일괄 설치되고 UAC가 연쇄 발생하므로 사전 검토 목록(F9 + Review UI)을 반드시 거쳐야 함.
- **영향 범위**: `src/freshet-core/src/winget.rs`, `src/freshet-core/src/storage.rs`, `src/freshet-core/src/model.rs`, `src/freshet-app/src/app.rs`, `src/freshet-app/src/platform.rs` (`save_file_dialog` / `open_file_dialog`), `src/freshet-app/ui/app.slint`.
- **위험·호환성**:
  - 외부에서 가져온 `preferences` JSON의 악성/손상 필드 방어는 `Preferences::parse` 및 `table::is_identifier`(`table.rs:191-198`)로 검증.
  - 1.x `preferences.json` 스키마 자체는 건드리지 않으므로 1.x 호환 영향 없음.
- **의존 관계 및 크레이트**: 기존 `serde_json`, `Win32_UI_Controls_Dialogs`(`GetOpenFileNameW`)만 추가 활용. 신규 크레이트 불필요.
- **다른 설계와의 연관**: **[UI]** 설정 페이지 `이력과 로그` 카드(`app.slint:830-837`) 또는 새 `백업 및 이전` 영역 배치.
- **확인 방법**: 손상된/악성 ID 포함 JSON 가져오기 거부 단위 테스트, CSV 내보내기 파일 대화상자 패턴 검증.

---

### F10. 다른 PC 이전 (번들 마이그레이션·다중 PC 이력 구분)
- **기존 구현 여부**: **부분** (`HistoryEntry.computer` 필드가 있어 PC 이름을 기록하고 이력 표에 표시함 `src/freshet-core/src/model.rs:91-92`, `src/freshet-app/ui/app.slint:514, 542`. PC 간 이전 기능은 없음 `docs/usage.txt:88`.)
- **우선순위**: **중** | **난이도**: **M** | **사용자 가치**: 중 | **대상 사용자**: 새 PC 세팅·윈도우 재설치 사용자, 여러 PC를 관리하는 사용자
- **문제**: 새 PC로 옮길 때 기존 PC의 앱 목록 + Freshet 보류/숨김/관리자 설정 + 이력을 한 파일로 옮기기 어렵다. 또한 이력 폴더(`history/`)를 복사하면 다른 PC의 기록이 섞여 PC별 필터링이 안 된다.
- **제안**:
  1. F9를 확장한 **단일 이전 번들(`*.freshet-bundle.json`)**: `winget export` 결과 + Freshet `Preferences`(단, PC 종속적인 `LastScan` 제외, `AdminPackages`/`InstallModes`/`ExcludedIds`/`HiddenPackages`/`SkippedVersions` 포함) + 버전 메타데이터를 한 번들로 내보내기/가져오기.
  2. 이력 페이지(`HistoryPage`) 검색에 `computer` 필드 포함(현재 `app.rs:603`에서 `computer`는 검색 대상에서 빠져 있음!) 및 PC별 필터 칩 제공.
- **대안과 기각 이유**:
  - *클라우드 계정 동기화(OneDrive/자체 서버)*: 로그인·서버 인프라·개인정보/보안 부담이 발생해 로컬 단일 앱 철학(`docs/usage.txt:87-88`)에 어긋남.
- **영향 범위**: `src/freshet-core/src/storage.rs`, `src/freshet-app/src/app.rs` (`render_history` 검색 조건 등), `src/freshet-app/ui/app.slint`.
- **위험·호환성**: 새 PC에서는 일부 앱이 이미 기본 설치되어 있거나 `msstore` ID가 환경에 맞지 않을 수 있어 가져오기 시 누락/미지원 항목을 안전하게 건너뛰고 결과 요약 필요.
- **의존 관계**: F9에 직접 의존.
- **다른 설계와의 연관**: **[UI]** 가져오기 전용 Review 시트 재활용.
- **확인 방법**: 번들 직렬화/역직렬화 및 `History` 검색에 `computer` 포함 테스트.

---

### F11. 프록시 및 계량(종량제) 네트워크 제한 지원
- **기존 구현 여부**: **없음** (`src/freshet-core/src/net.rs:39`에서 `ureq::Agent`가 `.proxy(None)`으로 프록시를 명시적 차단함. `winget.rs`도 `--proxy`/`--no-proxy`를 전달하지 않으며, Windows 계량 연결(Metered connection) 상태 확인 없음.)
- **우선순위**: **중** | **난이도**: **S~M** | **사용자 가치**: 중(기업망·모바일 핫스팟 사용자에게는 상) | **대상 사용자**: 사내 프록시 환경 직장인, 테더링/모바일 데이터 사용자
- **문제**:
  1. 사내 프록시 환경에서 `winget` 자체는 `--proxy`가 필요하거나 시스템 프록시를 쓰는데, Freshet의 용량 조회(`HttpHead`)와 자체 업데이트(`selfupdate.rs`)가 프록시를 우회/실패한다.
  2. 노트북을 휴대폰 테더링(계량 연결)에 연결했을 때 대용량 업데이트나 자동 메타데이터 조회(최대 3스레드 `HEAD`)가 데이터 요금을 소모할 수 있다.
- **제안**:
  1. **프록시 설정**: `기본(시스템 프록시 따름)` / `직접 지정(http://host:port)` / `프록시 사용 안 함` 선택지 제공.
     - `winget` 실행 시 설정에 따라 `--proxy <url>` 또는 `--no-proxy` 전달(`winget v1.30.320` 지원 확인).
     - `net.rs`의 `HttpHead`는 사용자 지정/시스템 프록시를 허용하되, **프록시 미사용 모드 또는 프록시 호스트 자체에도 `is_public_address`/URL 스킴 검증** 적용(사내 프록시가 사설 IP인 경우가 많으므로 "사용자 명시 프록시"에 한해 프록시 서버 IP 예외 허용 필요).
  2. **계량 연결 감지**: Windows `NetworkInformation::GetInternetConnectionProfile` 등으로 계량 연결 여부 확인 후, 계량 연결 시 Review 창/상단 배너에 경고 표시 및 (F1 백그라운드 도입 시) 백그라운드 스캔·용량 조회 자동 일시 중지.
- **대안과 기각 이유**:
  - *프록시 비밀번호 평문 저장*: 자격 증명 유출 위험이 크므로 초기 버전은 무인증/시스템 인증(WinINet/NTLM) 또는 URL 지정만 지원.
- **영향 범위**: `src/freshet-core/src/model.rs`, `src/freshet-core/src/net.rs`, `src/freshet-core/src/winget.rs`, `src/freshet-core/src/process.rs`, `src/freshet-app/src/selfupdate.rs`, `src/freshet-app/src/platform.rs`, `src/freshet-app/ui/app.slint`.
- **위험·호환성**: `net.rs`의 SSRF 방어(`PublicOnly` 리졸버 `net.rs:18-29`)를 완화할 때, 프록시 없는 직접 연결에는 반드시 `PublicOnly`를 유지해야 함. `winget --proxy` URL 인자 검증(`http`/`https`만 허용, 공백/개행/스위치 주입 차단) 필수.
- **의존 관계 및 크레이트**: `ureq 3.5.2`는 기본 프록시(`ureq::Proxy`)를 지원하고, 계량 연결은 `windows 0.62.2`의 `Networking_Connectivity` 피처로 조회 가능해 신규 크레이트 불필요.
- **다른 설계와의 연관**: **[UI]** 설정에 `네트워크` 섹션 추가.
- **확인 방법**: 프록시 URL 유효성·CLI 인자 생성 단위 테스트, 모의 `Head` 경계 테스트.

---

### F12. 대역폭 제한 및 다운로드 전송 관리
- **기존 구현 여부**: **없음** (용량 조회 시 3워커 병렬 `HEAD`만 제어 `src/freshet-app/src/app.rs:798`, 실제 설치 파일 다운로드는 `winget.exe`가 직접 수행.)
- **우선순위**: **하** | **난이도**: **L** | **사용자 가치**: 하~중 | **대상 사용자**: 저속 회선·공유 네트워크 환경 사용자
- **문제**: 대용량 앱(IDE, 게임 런처 등)을 업데이트할 때 `winget`이 네트워크 대역폭을 점유해 화상 회의나 다른 작업이 느려질 수 있다.
- **제안**:
  1. `winget` 자체 CLI 플래그에는 `--rate-limit`이 없으며, Windows Delivery Optimization(`do`) 또는 `wininet` 설정(`winget settings`의 `network.downloader`)에 의존한다.
  2. 따라서 Freshet이 직접 대역폭을 스로틀링하려면 **다운로드 대행(`winget download` 또는 URL 직접 다운로드 후 로컬 설치)**으로 아키텍처를 크게 바꿔야 한다.
  3. **현실적 경량 대안**: 직접 스로틀러를 만들기보다, `Windows 배달 최적화(Delivery Optimization) 설정 열기`(`ms-settings:delivery-optimization`) 링크와 `winget` 다운로더 상태 안내, 그리고 **선별적 대용량 경고**(예: 500MB 이상 앱 별도 표시) 정도만 제공.
- **대안과 기각 이유**:
  - *Freshet 내부 HTTP 다운로더로 전체 패키지 다운로드 대행*: `msstore` 패키지·다중 파일·해시 검증·서명·인스톨러 아키텍처 매칭(`winget` 핵심 책임)을 재구현해야 해 복잡도와 보안 위험이 급증.
- **영향 범위**: 경량 안내만 적용 시 `src/freshet-app/ui/app.slint`, `src/freshet-app/src/platform.rs`.
- **위험·호환성**: 자체 다운로더 구현 시 해시/인증서 검증 누락 시 공급망 위험.
- **의존 관계 및 크레이트**: 없음(경량 대안 기준).
- **다른 설계와의 연관**: **[UI]** 설정의 네트워크/업데이트 안내 문구.
- **확인 방법**: `ms-settings:delivery-optimization` 실행 확인.

---

### F13. 접근성(키보드 탐색·포커스·라이브 안내) 보완
- **기존 구현 여부**: **부분** (`src/freshet-app/ui/widgets.slint`의 `Button`·`Check`·`Toggle`·`Segmented`·`NavItem`·`SearchBox`는 `accessible-role`/`FocusScope`를 충실히 구현했고, `theme.slint`는 고대비/움직임 줄이기를 지원하며 `scripts/uia-dump.ps1`로 UIA 트리를 점검함. 그러나 코드 확인 결과 다음 빈틈이 있음.)
  - `PackageRow`의 `⋯` 관리 버튼(`src/freshet-app/ui/app.slint:210-217`)과 `RunBanner` 닫기 버튼(`app.slint:337-343`), `HiddenPage`의 숨긴 이유 아이콘(`app.slint:618-629`)에 `FocusScope`·`forward-focus`·포커스 링이 없어 **키보드 Tab으로 진입할 수 없음**.
  - `DialogBox`/`ReviewBox`/`PopupWindow`가 열릴 때 `Esc` 닫기 단축키가 없고(`app.slint:1021`에서 모달 시 키 입력을 모두 `reject`), `Scrim`의 빈 `FocusScope {}`(`app.slint:872`)가 포커스 트랩/초기 포커스 이동을 수행하지 않아 모달 뒤 컨트롤로 Tab이 빠져나갈 수 있음.
  - 목록 조회 완료·업데이트 단계 전환 시 스크린 리더용 라이브 알림이 부족함.
- **우선순위**: **상** | **난이도**: **S** | **사용자 가치**: 상(키보드·스크린 리더 사용자 필수) | **대상 사용자**: 스크린 리더(내레이터/NVDA)·키보드 중심 사용자
- **문제**: 마우스 없이 `⋯` 메뉴(보류·건너뛰기·변경 내역)를 열거나, 모달을 `Esc`로 닫거나, 리스트 행 간 키보드 탐색을 완주하기 어렵다.
- **제안**:
  1. `⋯` 버튼, `RunBanner` 닫기 버튼, `HiddenPage` 이유 버튼에 `FocusScope` + `forward-focus` + `Theme.focus-ring` 적용, `accessible-enabled` 추가.
  2. `DialogBox`·`ReviewBox`·`PopupWindow` 열림 시 첫 유효 버튼/체크박스로 포커스 이동, 모달 범위 내 Tab 순환(또는 배후 `FocusScope` 비활성화), `Esc`로 취소/닫기.
  3. `PackageRow`에서 `Enter`/`Space`로 체크 토글, `Shift+F10` 또는 `Menu` 키로 컨텍스트 메뉴(`menu.show()`) 열기.
- **대안과 기각 이유**:
  - *현 상태 유지*: `uia-dump.ps1` 트리에는 버튼이 보이나 실제 `Tab` 키보드 네비게이션 시 도달 불가능해 접근성 기준 미달.
- **영향 범위**: `src/freshet-app/ui/app.slint`, `src/freshet-app/ui/widgets.slint`, `src/freshet-app/ui/caption.slint` (캡션 버튼도 키보드 접근 가능 여부 확인).
- **위험·호환성**: `FocusScope` 중첩 시 첫 클릭 씹힘 문제(`widgets.slint:3-5` 주석)를 피하기 위해 기존 패턴(`focus-on-click: false`) 엄수 필요.
- **의존 관계 및 크레이트**: Slint 1.19.1 내장 기능만 사용(새 크레이트 없음).
- **다른 설계와의 연관**: **[UI]** UI 재설계 시 컴포넌트 단위 포커스 규칙 표준화, **[제목]** `CaptionButtons`(`caption.slint:22-53`)와 포커스 동작 일관성 유지.
- **확인 방법**: `scripts/uia-dump.ps1`로 `focusable` 플래그 확인 + `--preview`에서 마우스 없이 `Tab`/`Shift+Tab`/`Space`/`Enter`/`Esc`/`Shift+F10` 완주 테스트.

---

### F14. 영어 UI 및 다국어(i18n) 지원
- **기존 구현 여부**: **없음** (`docs/roadmap.md:8` 검토 항목. 현재 `src/freshet-app/ui/app.slint`, `src/freshet-core/src/*.rs`, `src/freshet-app/src/*.rs` 전반에 한국어 문구가 하드코딩되어 있으며, `Preferences.last_scan` 기본값도 한국어 문자열 `"아직 조회하지 않았습니다"`임 `src/freshet-core/src/model.rs:313`.)
- **우선순위**: **상** | **난이도**: **M~L** | **사용자 가치**: 상(해외 winget 사용자층 확대) | **대상 사용자**: 영문 Windows 사용자 및 글로벌 사용자
- **문제**: 한국어 전용 UI 때문에 GitHub 공개 배포에도 불구하고 비한국어 사용자가 사용하기 어렵다. 또한 `freshet-core`의 오류/상태 문구(`explain.rs`, `model.rs`, `progress.rs`, `sizes.rs`)가 UI 표시 문자열을 직접 반환하는 구조여서 UI 레이어만 번역해서는 불완전하다.
- **제안**:
  1. **UI 레이어**: Slint 내장 `@tr(...)` 매크로 + `slint-build`의 `.with_bundled_translations("lang")`(`po` 파일 컴파일 타임 번들링) 사용하여 외부 `.mo` 파일 누락 위험 제거.
  2. **코어 레이어 (`freshet-core`)**: `HistoryEntry.outcome_text()`, `explain::Reason`, `sizes::summary()`, `progress::UpdateProgress` 등이 한국어 고정 문자열 대신 **구조화된 코드/키(enum) 또는 메시지 카탈로그**를 반환하도록 분리하고, `freshet-app`이 현재 언어(`시스템 따름 / 한국어 / English`)에 맞게 렌더링.
  3. **호환성 처리**: `preferences.json`의 `LastScan`은 1.x 호환 필드이므로, 미조회 상태는 빈 문자열 또는 기존 문구를 감지해 표시 시 번역하고, `HistoryEntry` JSON의 `OutcomeText`/`Detail`은 이미 기록 시점 언어가 저장되므로 `outcome` 코드 기반으로 현재 언어 재표시.
- **대안과 기각 이유**:
  - *런타임 외부 `.mo` 파일 로드*: 배포 패키징 복잡도 증가 및 파일 손상/누락 가능성.
  - *`freshet-core`에 번역 테이블 두기*: 도메인 로직과 로캘 문자열이 계속 결합됨.
- **영향 범위**: `src/freshet-app/build.rs`, `src/freshet-app/ui/*.slint`, `src/freshet-app/src/app.rs`, `src/freshet-core/src/{model,explain,list,progress,sizes,metadata,engine}.rs`, 신규 `lang/en.po`(또는 키-값 번들).
- **위험·호환성**:
  - **UI 레이아웃 깨짐**: 한국어보다 영어 문장이 20~40% 길어지므로 `Cols` 고정폭(`app.slint:124-131` 특히 `status: 168px`, `Button` 폭, 사이드바 `220px`)에서 텍스트 잘림/줄바꿈 검증 필요.
  - `Preferences.theme`처럼 `language: "system" | "ko" | "en"`을 추가할 때 `RawPreferences` 관용 파서로 1.x 호환 유지.
- **의존 관계 및 크레이트**: Slint 1.19.1 내장 `@tr` + `slint-build` 번들 번역 기능 활용(추가 런타임 크레이트 없음; 빌드 시에만 `.po` 파싱). 영어 UI 도입 시 **UI 재설계**와 함께 폭·줄바꿈·버튼 배치를 점검해야 함.
- **다른 설계와의 연관**: **[UI]** 다국어 텍스트 길이 대응 레이아웃 조정 필수. **[제목]** 최소화/최대화/닫기 접근성 라벨(`caption.slint:59-61`)도 `@tr` 대상.
- **확인 방법**: `--lang en` / `--preview` 스크린샷(`--snapshot`) 비교 검증으로 텍스트 잘림/오버플로 확인, `freshet-core` 상태 코드 단위 테스트.

---

### F15. 설치 파일·실행 파일 코드 서명
- **기존 구현 여부**: **없음** (`docs/roadmap.md:7` 검토 항목. `README.md:13`, `docs/usage.txt:110`에 미서명으로 인한 SmartScreen 경고 명시. 자체 업데이트 피드만 Ed25519 서명 적용 `src/freshet-core/src/feed.rs:42-46`.)
- **우선순위**: **상** | **난이도**: **S~M** (기술보다 인증서 조달/정책 이슈) | **사용자 가치**: 상 | **대상 사용자**: 모든 신규 설치자 및 보안 소프트웨어/기업 환경 사용자
- **문제**: `BeepLabX.Freshet-win-Setup.exe`와 `Freshet.exe`에 Authenticode 서명이 없어 Windows SmartScreen 경고, 백신 오탐, UAC 프롬프트("알 수 없는 게시자" 노란색 경고창)가 발생한다. 특히 `--elevated-upgrade` UAC 승격 시 서명 여부가 신뢰도에 직결된다.
- **제안**:
  1. GitHub Actions `release` 워크플로에서 `Freshet.exe`, Velopack `Setup.exe`, `Update.exe` 등에 Authenticode 서명(`signtool.exe`) 적용.
  2. 비용/운영 방식에 따라 **Azure Trusted Signing**(구 Azure Code Signing, 상대적으로 저렴한 월 구독·클라우드 HSM·즉시 평판 누적 유리) 또는 **SignPath Foundation**(단, 오픈소스 라이선스 요건 확인 필요 — Freshet은 현재 비오픈소스 독점 라이선스 `README.md:109`이므로 SignPath 무료 오픈소스 플랜 대상 외일 가능성 높음 → 유료 EV/OV 또는 Trusted Signing이 현실적).
- **대안과 기각 이유**:
  - *자가 서명(Self-signed) 인증서*: 사용자 PC 루트 인증서 수동 신뢰 없이는 SmartScreen/UAC 경고가 오히려 악화됨.
- **영향 범위**: `.github/workflows/release.yml`, `scripts/package.ps1` (소스 코드 변경 최소/없음, `docs/usage.txt`·`README.md` 안내 갱신).
- **위험·호환성**:
  - `selfupdate.rs`의 Velopack 업데이터가 서명된 바이너리를 생성/검증할 때 타임스탬프 서버 포함 필요.
  - 개인 키/자격 증명은 `AGENTS.md` 비밀값 원칙에 따라 GitHub Secrets에만 보관.
- **의존 관계 및 크레이트**: Rust 크레이트 추가 없음(CI의 Windows SDK `signtool` 또는 Trusted Signing CLI 액션).
- **다른 설계와의 연관**: **[권한]** "관리자 권한 1회 승인" 도입 시 UAC 창에 "확인된 게시자"가 표시되므로 체감 신뢰도가 극대화됨.
- **확인 방법**: CI 릴리스 시험 실행 후 `Get-AuthenticodeSignature` 검증 및 `scripts/selfupdate-e2e.ps1` 종단 간 검증.

---

### F16. WinGet 구조화 API(COM) 전환
- **기존 구현 여부**: **없음** (`docs/roadmap.md:9` 검토 항목. 현재는 `winget.exe` CLI를 `run_program`으로 실행하고 `table.rs`에서 터미널 셀 폭 계산으로 고정폭 표를 파싱함 `src/freshet-core/src/table.rs:18-188`.)
- **우선순위**: **중** | **난이도**: **L** | **사용자 가치**: 중~상(안정성·속도·정확도) | **대상 사용자**: 긴 이름/버전 잘림(`…`) 문제를 겪는 사용자 및 전체 사용자
- **문제**:
  1. `winget upgrade` CLI 표 출력은 이름이 길거나 버전 문자열이 길면 `…`로 말줄임되어 `table.rs:178-180`에서 안전을 위해 건너뛰는(`scan.skipped`) 항목이 생긴다.
  2. 조회 시 `winget upgrade` + `winget list --scope machine` + 항목마다 `winget show`(메타데이터 20~30회)를 매번 새 프로세스로 띄워 느리다.
  3. winget 로캘 문구 변경 시 정규식(`winget.rs:113-129, 175-177`, `notes.rs:9-11`)이 깨질 위험이 상존한다.
- **제안**:
  1. `Microsoft.Management.Deployment` COM API(`WindowsPackageManagerStandardFactory` → `PackageManager`, `CLSCTX_LOCAL_SERVER` 아웃오브프로세스 활성화)용 백엔드 어댑터 설계.
  2. **점진적 전환 전략**: 먼저 읽기 전용 조회(`GetUpgradePackages`, 카탈로그 버전/릴리스 노트/설치 파일 URL/`PackageScope` 조회)만 COM API로 전환하고, 실제 설치/업그레이드 실행 및 UAC 승격은 안정성·로그 보존이 검증된 CLI 경로(또는 COM `UpgradePackageAsync` 병행 검증)로 단계 이행.
- **대안과 기각 이유**:
  - *즉시 전면 COM 교체*: 비패키지드(unpackaged) 앱에서 RegFree-WinRT/COM 활성화 실패 환경(구형 App Installer, VC++ 런타임 누락, 일부 기업 정책)에서 앱이 아예 동작 불능이 될 수 있음. 따라서 **CLI 폴백 유지**가 필수.
  - *`winget export` 우회 파싱*: `winget export`는 업그레이드 가능 버전·원본별 세부 상태를 제공하지 못함.
- **영향 범위**: `src/freshet-core` (`Winget` 외 `ComWinget` 구현 또는 `Backend` 구현체), `src/freshet-app/src/backend.rs`, `src/freshet-app/Cargo.toml` (COM 인터페이스 정의 또는 바인딩).
- **위험·호환성**:
  - 비패키지드 앱의 COM out-of-proc 활성화는 App Installer 버전 편차에 민감하며, 상승된 프로세스(`ElevatedFactory`)와 비관리자 프로세스(`StandardFactory`) 분리 규칙을 어기면 크래시할 수 있음.
  - `PackageInstaller`의 상세 STDOUT 로그가 COM `InstallProgress`에는 없어서(`BytesDownloaded`/`InstallationProgress`만 제공) 기존 "원본 로그 열기" 기능(`app.rs:1436-1438`)과 충돌할 수 있음 → 설치 실행은 CLI 유지 또는 WinGet 로그 파일 경로 연결 필요.
- **의존 관계 및 크레이트**: `windows = "0.62.2"`의 `Win32_System_Com`·`windows-core`(이미 포함) 위에 `Microsoft.Management.Deployment` IDL 기반 Rust COM vtable/WinRT 바인딩 작성 필요(별도 비공식 제3자 크레이트 의존성 최소화 권장; 유지보수 위험 방지).
- **다른 설계와의 연관**: **[권한]** COM `ElevatedFactory` vs 현재 `--elevated-upgrade` 1회 승인 모델과 직접 맞물림. F7(릴리스 노트), F8(버전 검증), F3(pin)의 근본 품질을 끌어올리는 기반 기술.
- **확인 방법**: `Backend` / `Commands` 트레이트 경계에서 COM 결과와 CLI 결과 교차 검증 테스트, 미지원 환경 CLI 자동 폴백 테스트.

---

## 4. 우선순위 요약 및 "하지 말아야 할 것" 목록

### 4.1 후보 기능 우선순위 매트릭스

| ID | 기능명 | 현재 상태 | 사용자 가치 | 난이도 | 우선순위 | 핵심 연관 설계 |
| --- | --- | --- | --- | --- | --- | --- |
| **F13** | 접근성(키보드·모달 포커스) 보완 | 부분 | 상 | S | **상** | UI, 제목표시줄 |
| **F15** | 설치·실행 파일 코드 서명 | 없음 | 상 | S~M | **상** | 권한 1회 승인 |
| **F14** | 영어 UI 및 다국어(i18n) | 없음 | 상 | M~L | **상** | UI, 제목표시줄 |
| **F8** | 업데이트 후 검증 강화 | 부분 | 상 | S~M | **상** | COM API |
| **F6** | 실행 중 앱 처리(정상 종료 요청) | 부분 | 상 | M | **상** | UI |
| **F9** | 목록·설정 내보내기/가져오기 | 부분 | 상 | S~M | **상** | UI |
| **F3** | `winget pin` 연동 및 범위 고정 | 부분 | 상 | M | **상** | UI, COM API |
| **F1** | 창 닫은 뒤 백그라운드 알림 | 부분 | 상 | M | **상** | 제목표시줄, UI |
| **F7** | 릴리스 노트 미리보기 개선 | 부분 | 중 | S~M | **중** | UI, COM API |
| **F11** | 프록시 및 계량 네트워크 제한 | 없음 | 중 | S~M | **중** | UI |
| **F4** | 업데이트 전 시스템 복원 지점 | 없음 | 중~상 | M | **중** | 권한 1회 승인 |
| **F5** | 실패 자동 재시도 및 롤백 가이드 | 부분 | 중 | M | **중** | UI |
| **F10** | 다른 PC 이전 번들·PC 필터 | 부분 | 중 | M | **중** | UI (F9 후속) |
| **F16** | WinGet 구조화 API(COM) 전환 | 없음 | 중~상 | L | **중** | 권한 1회 승인 |
| **F2** | 예약 / 자동 업데이트 | 없음 | 중~상 | L | **중** | 권한 1회 승인, F1, F6 |
| **F12** | 대역폭 제한·다운로드 관리 | 없음 | 하~중 | L | **하** | UI(설정 안내만 권장) |

### 4.2 "하지 말아야 할 것" (범위 과다·원칙 위배 목록)

1. **다중 패키지 매니저 통합 (Scoop, Chocolatey, Pip, Npm 등)**:
   - UniGetUI의 영역을 복제하면 파서·권한·캐시·오류 풀이 복잡도가 기하급수적으로 늘어나 Freshet의 경량성(`20MB` 바이너리, `8.2MB` 메모리)과 "winget 업데이트의 확실한 검증"이라는 핵심 정체성을 잃는다.
2. **실행 중 앱의 무조건 강제 종료 (`taskkill /F` / `TerminateProcess`)**:
   - 사용자의 저장하지 않은 문서·작업 손실을 직접 유발하므로 기본값은 물론 원클릭 강제 종료도 제공하지 않는다.
3. **자체 상시 관리자 서비스(Windows Service / SYSTEM 데몬) 설치**:
   - `msstore` 및 사용자별(`HKCU`) 앱 조회·업데이트와 충돌하고, 설치 시 관리자 권한 불필요라는 원칙(`README.md:11`) 및 무서비스 정책(`docs/usage.txt:100`)을 깬다.
4. **클라우드 계정·원격 동기화 서버 운영**:
   - 계정 인증·서버 유지·프라이버시 책임을 수반한다. PC 이전은 파일 기반 내보내기/가져오기(F9·F10)로 충분하다.
5. **신규 앱 검색/설치 스토어화(일명 "미니 스토어")**:
   - Freshet은 "이미 설치된 앱을 안전하게 업데이트"하는 도구다. 신규 패키지 탐색·설치 UI를 들이면 사이드바·카탈로그 캐시·카테고리 관리 등 제품 범위가 과도하게 팽창한다.
6. **공급망 무결성을 우회하는 자체 다운로더·사설 미러·해시 무시(`--force` 기본화)**:
   - 설치 파일 검증은 `winget` 매니페스트 해시 검증에 위임하고, 자체 업데이트는 Ed25519 + SHA-256을 유지한다.
7. **대용량 런타임·웹뷰 기반 UI 전환 또는 무거운 의존성 추가**:
   - `AGENTS.md`의 "의존성은 꼭 필요한 것만 추가하고 버전을 고정" 원칙에 따라 `windows`, `slint`, `ureq`, `serde` 등 기존 스택으로 해결한다.

---

## 5. 향후 2~3개 릴리스 제안 로드맵

> 선행 유지보수: 2.0 정식 안정화 이후 `docs/roadmap.md:5`의 1.x 소스(`src/Freshet`) 정리와 병행 또는 직후 진행.

### 1단계: `v2.3.x` — 신뢰성·글로벌 기반·접근성 마감 (단기)
- **목표**: 외부 배포 신뢰도 확보와 기존 기능의 완성도 빈틈 해소.
- **포함 후보**:
  - **F15** 설치 파일·실행 파일 코드 서명 (SmartScreen/UAC 경고 해소)
  - **F13** 접근성(키보드 Tab·`Esc`·포커스 트랩) 보완
  - **F14** 영어 UI 및 다국어(i18n) 인프라 구축 (코어 메시지 키 분리 + Slint `@tr` 번들)
  - **F8** 업데이트 후 검증 강화(보수적 버전 정규화·설치 폴더 확인)
  - **F7** 릴리스 노트 미리보기 개선(`winget show` 결과 재사용)
- **연관 설계 합류**: **[UI 재설계]** 영어 문구 길이 대응과 키보드 포커스 규격이 UI 재설계 기준선과 맞물린다. **[제목표시줄]** `caption.slint` 접근성·다국어 라벨 적용.

### 2단계: `v2.4.x` — 사용자 제어권·안전망·백그라운드 알림 (중기)
- **목표**: 사용자가 업데이트 시점과 대상을 세밀히 통제하고, 앱을 닫아 두어도 필요한 순간에 알림을 받도록 확장.
- **포함 후보**:
  - **F1** 창 닫은 뒤 백그라운드 트레이 상주 및 새 업데이트 알림 (Opt-in)
  - **F6** 실행 중 앱 정상 종료(`WM_CLOSE`) 요청 및 대기 흐름
  - **F3** `winget pin` 조회·설정 연동(CLI와 상태 공유)
  - **F9** 목록(`winget export/import`)·Freshet 프로필 내보내기/가져오기 + **F10** PC 이전 번들·이력 PC 검색
  - **F11** 프록시 설정 및 계량 연결 감지
- **연관 설계 합류**: **[관리자 권한 1회 승인]** 대기열 시작 시 1회 승격 구조가 도입되면 **F4(시스템 복원 지점)**도 별도 UAC 없이 결합 가능(여유 시 v2.4.x 또는 v2.5.x 배치).

### 3단계: `v2.5.x` (또는 `v3.0`) — 구조화 API 전환 및 조건부 무인화 (중장기)
- **목표**: CLI 고정폭 표 파싱의 근본 한계를 제거하고, 안전 조건을 만족하는 범위의 자동화 제공.
- **포함 후보**:
  - **F16** WinGet 구조화 API(COM) 읽기 조회 전환 (CLI 폴백 유지, 말줄임 `…` 제거 및 속도 대폭 개선)
  - **F4** 업데이트 전 시스템 복원 지점 생성 (1회 승인 연계)
  - **F5** 일시적 오류 제한적 자동 재시도 및 이전 버전 복구 가이드
  - **F2** 조건부 예약/자동 업데이트 (F1·F6·권한 1회 승인이 모두 검증된 뒤 최종 도입)
  - **F12**는 자체 스로틀러 대신 Windows 배달 최적화 설정 안내(경량) 수준으로만 반영.
