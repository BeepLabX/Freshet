# 제목표시줄 개선 설계

## 결론과 현재 상태

**B를 권고한다.** 현재 구현 자체가 이미 B의 출발점이므로 기존 네이티브 프레임을 유지하면서 캡션의 시각적 완성도와 입력·접근성·복구를 보강한다. Claude 앱의 외형을 복제하거나 본문을 재설계하는 제안은 아니다. 아래의 외형은 목표이며 현재 화면에서 원인이 재현되었다는 뜻이 아니다.

확인한 사실:

- `AppWindow`는 제목과 창 크기를 지정하고 `no-frame`을 지정하지 않는다 (`src/freshet-app/ui/app.slint:988`). 제목 영역의 별도 제목·아이콘은 없고 세 버튼만 오른쪽에 겹쳐 그린다 (`src/freshet-app/ui/app.slint:1111`, `src/freshet-app/ui/caption.slint:55`).
- Windows에서는 창 표시 후 HWND를 얻어 DWM 다크·캡션·텍스트 색을 설정하고, WndProc를 교체하여 `WM_NCCALCSIZE`와 `WM_NCHITTEST`를 처리한다 (`src/freshet-app/src/main.rs:112`, `src/freshet-app/src/platform.rs:276`, `src/freshet-app/src/platform.rs:322`, `src/freshet-app/src/platform.rs:455`). Win32 핸들을 못 얻거나 서브클래싱이 실패하면 시스템 캡션으로 돌아간다. API 결과와 실패 원인은 현재 기록하지 않는다 (`src/freshet-app/src/platform.rs:289`, `src/freshet-app/src/platform.rs:325`).
- 버튼은 40×46 논리 px, Windows 아이콘 글꼴과 직접 구현한 상태색이며 활성화·최대화 상태와 내레이터 기본 동작을 연결한다 (`src/freshet-app/ui/caption.slint:15`, `src/freshet-app/ui/caption.slint:30`, `src/freshet-app/ui/caption.slint:44`). 나머지 상단 40px 전체가 드래그 영역으로 판정되므로 이 영역에 검색·탭을 넣으면 현재 입력을 가로챈다 (`src/freshet-app/src/platform.rs:415`). 최대화 버튼은 `HTMAXBUTTON`, 위쪽 가장자리는 크기 조절로 판정하고 최대화 시 상단 프레임 두께를 보정한다 (`src/freshet-app/src/platform.rs:429`, `src/freshet-app/src/platform.rs:458`). 스냅 동작은 코드의 의도이며 실제 환경에서 검증해야 한다.
- Slint는 정확히 1.19.1, winit 백엔드와 기본 software 렌더러다. femtovg/skia는 명시적 활성화가 없으며 lockfile에 이름이 있는 것만으로 실제 사용을 뜻하지 않는다 (`src/freshet-app/Cargo.toml:12`, `src/freshet-app/Cargo.toml:22`). 렌더러가 Windows 비클라이언트 테마를 결정하지는 않는다. 시스템 색은 시작 시 읽고, 앱 테마 변경 시 DWM 색을 갱신한다 (`src/freshet-app/src/main.rs:29`, `src/freshet-app/src/app.rs:489`); Windows 설정 변경의 실행 중 반영은 별도 확인이 필요하다.
- `build.rs`는 아이콘·버전 리소스를 넣지만 명시적 매니페스트를 지정하지 않는다 (`src/freshet-app/build.rs:1`). 앱 폴더에서 별도 `.manifest`/`.rc`는 발견하지 못했다. 링크 결과의 실제 매니페스트는 검사하지 않았으므로 공용 컨트롤 v6의 부재나 DPI 선언 부재를 확정할 수 없다. 공용 컨트롤 매니페스트의 부재가 이 창 캡션의 원인이라는 증거도 없다.

**확인 결과:** 설치된 2.2.1을 `--preview --theme dark`로 실행하고 비최대화 HWND를 DPI 인식 상태에서 조회했다. DPI 120에서 창 사각형은 (256, 256)–(1874, 1353), 클라이언트 크기는 1600×1050 물리 px이고 화면상 클라이언트 원점은 (265, 294)여서 위쪽 비클라이언트 높이가 38px, 왼쪽 테두리가 9px이다. 창 스타일은 `0x16CF0000`이다. 상단이 클라이언트에 확장된 상태라면 일반 창의 상단 인셋이 0에 가까워야 하는 현재 소스의 `WM_NCCALCSIZE` 처리(`src/freshet-app/src/platform.rs:458`)와 달리, 이 수치는 시스템 캡션이 남아 있음을 강하게 시사한다. 따라서 **이 설치본은 커스텀 캡션보다 시스템 캡션 폴백일 가능성이 높다**. 다만 설치 성공 반환값과 DWM HRESULT는 소스 수정 없이 직접 확인하지 못했으며 폴백의 원인까지는 확정할 수 없다. 실제 화면 캡처는 다른 전체 화면/잠금 화면이 창을 가려 얻지 못했다. 해당 미리보기 프로세스는 종료했다.

## 대안 비교

| 항목 | A: 시스템 캡션 + DWM | B: 네이티브 프레임 + 클라이언트 확장 | C: Slint `no-frame` |
| --- | --- | --- | --- |
| 문제와 제안 | 외형 조정 범위가 제한됨. 기존 B를 해제하고 시스템 버튼에 DWM 색·다크 속성, 지원 시 배경 소재 적용 | 기존 B를 정리하고 제목과 버튼을 통합. 입력 영역과 드래그 영역을 명시적으로 분리 | 기존 프레임을 제거해 완전 자유 배치. 전체 창 동작을 다시 구현 |
| Windows 10/11 | 색 속성은 Windows 11 22000부터, 시스템 배경은 22621부터. 미지원 시 시스템 기본값 | 양쪽 모두 불투명 배경 기본; 11은 둥근 모서리·스냅 레이아웃 검증, 10은 해당 메뉴 없이 기본 스냅 | 둘 다 직접 구현 부담. 11의 모서리·스냅·그림자 자동 제공을 가정할 수 없음 |
| DPI·다중 모니터 | Windows가 비클라이언트 크기와 위치를 관리 | `GetDpiForWindow`와 Slint 좌표의 일치, 음수 화면 좌표, 모니터 이동 시 재계산 검증 | 전체 테두리·버튼·최대화 영역을 DPI별로 구현하고 검증 |
| 테마·고대비 | 시스템 기본값으로 복원 가능. 밝기 변경 시 재적용 | `Theme`와 DWM을 함께 갱신, 고대비는 시스템 색과 명확한 경계 사용 | 색·상태 전부 직접 관리 |
| 접근성 | Windows 기본 캡션과 시스템 메뉴 | 기존 Slint 접근성 역할·이름·기본 동작 확인; 키보드와 UIA 실제 검증 필요 | 캡션 UIA 및 키보드·시스템 메뉴 등 직접 책임 |
| 최대화·스냅·그림자 | 운영체제 기본 | 기존 프레임·최대화 보정과 `HTMAXBUTTON` 유지, 작업 표시줄 자동 숨김과 그림자 실측 | 작업 영역·리사이즈·시스템 메뉴·스냅·그림자를 별도로 복구해야 함 |
| 영향 범위·난이도 | `main.rs`, `platform.rs`, `app.slint`, `caption.slint`; S | `platform.rs`, `main.rs`, `app.rs`, `caption.slint`, `app.slint`, 필요 시 `theme.slint`; L | B의 파일과 창 생성·플랫폼 연동 전반; L |
| 대안과 판단 | B의 대체 및 실패 시 안전 경로. 제목/검색 통합 불가로 주안에서 제외 | A보다 통합 표현 가능, C보다 기존 OS 동작 보존 가능. **선택** | B로 목표 달성 가능해 넓은 회귀 위험에 비해 이점 부족. 기각 |
| 확인 | OS별 DWM 반환값·색·시스템 버튼·테마 전환 | 아래 검증 목록 전체와 설치 실패 시 A 전환 | B의 검증 전체 및 프레임·그림자·작업 영역 재구현 검증 |

세 안 모두 설정·이력 형식을 변경하지 않으므로 1.x 호환을 유지한다. 실제 구현 중 저장 형식을 건드리게 되면 원본 보존과 복구를 설계하고 `scripts/compat-1x.ps1`을 추가로 실행한다. A의 Mica는 `DWMSBT_MAINWINDOW`로 요청할 수 있으나 불투명 Slint 표면이나 캡션 색이 덮으면 효과가 보이지 않을 수 있다. 따라서 작동·외형을 실측하고 미지원 또는 고대비에서는 단색으로 돌아간다. 색 및 소재 지원 범위는 [Microsoft DWM 속성](https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/ne-dwmapi-dwmwindowattribute), [시스템 배경 종류](https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/ne-dwmapi-dwm_systembackdrop_type)를 따른다.

## B 시각 및 동작 사양

- 96 DPI 기준 상단 높이 40 논리 px, 버튼 각각 46×40. 왼쪽 여백 16px에 16×16 아이콘, 8px 간격으로 `Freshet` 13px 중간 굵기, 세로 중앙 정렬. 좁을 때 제목은 생략 부호 처리하고 버튼 138px과 드래그 빈 공간을 확보한다. 아이콘을 시스템 메뉴에 연결할지는 실제 메뉴·접근성 검증 후 결정한다.
- 배경은 `Theme.bg`, 제목과 아이콘은 `Theme.text`; 비활성 제목과 버튼은 `Theme.subtle`. 일반 호버는 밝은 테마 검정 7%, 어두운 테마 흰색 8%, 누름은 각각 4%/4%; 닫기 호버 `#C42B1C`, 누름은 동일 색 90%, 글자는 `Theme.on-accent`. 현재 버튼 색과의 접점은 `src/freshet-app/ui/caption.slint:36`, 토큰은 `src/freshet-app/ui/theme.slint:17`. 고대비에서는 OS 색과 테두리로 상태를 구분한다.
- 버튼 외 빈 영역만 드래그와 더블클릭 최대화, 우클릭 시스템 메뉴를 제공한다. 탭·검색을 나중에 넣으면 그 실제 사각형을 `HTCLIENT`로 제외하고 포커스·마우스 입력을 보장한다. 버튼 상단의 리사이즈 영역 우선순위도 시각적 영역과 함께 검증한다.
- 최소화·최대화/복원·닫기에는 한국어 이름과 UIA 기본 동작을 제공한다. 키보드 포커스 표시 및 Alt+Space, Alt+F4, 시스템 메뉴와 내레이터를 실제 확인한다. 현재 접근성 속성의 존재만으로 동작이 보장되지는 않는다.

## 구현 순서와 검증

1. 실제 `--preview`에서 OS 빌드, 확대율, 테마, 캡션 설치 성공과 DWM HRESULT를 확인해 원인을 분리한다. `build.rs`와 최종 실행 파일의 매니페스트를 리소스 도구로 검사한다. 사용자 데이터나 설치 상태는 바꾸지 않는다.
2. 현재 `WinitWindowAccessor::with_winit_window` → `HasWindowHandle` → `RawWindowHandle::Win32` 경로를 사용한다 (`src/freshet-app/src/platform.rs:194`). 이미 `SetWindowLongPtrW`로 서브클래싱하므로 가능성은 확인되었다. 다만 현재 전역 단일 `PREV_PROC`와 sink는 창 수명·재생성에 취약할 수 있다: HWND별 상태, UI 스레드, 재진입, `WM_NCDESTROY` 정리와 이전 프로시저 체인, 설치 실패 시 원래 프레임 복귀를 구현 시 점검한다. 첫 표시 후 전환으로 깜빡이는지도 측정한다.
3. 크기와 히트 영역을 하나의 명세에서 일치시키고 제목·아이콘과 입력 제외 영역을 추가한다. 실제 버튼 클릭 시 캡처·드래그 취소·창 비활성화·마우스 이탈을 확인한다. `HTMAXBUTTON`은 Windows 11 스냅 레이아웃의 필요 조건이지만 성공을 보장하지 않으므로 실기에서 확인한다 ([Microsoft 설명](https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/apply-snap-layout-menu)). 시스템 버튼을 유지하는 변형을 택할 때는 [DwmDefWindowProc 지침](https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/nf-dwmapi-dwmdefwindowproc)의 비클라이언트 메시지 처리를 따른다.
4. 앱 설정 및 Windows 테마·고대비 변경 시 캡션과 DWM 속성을 갱신하고, 미지원 HRESULT는 기본 외형으로 처리한다. 시스템 배경은 이번 권고의 필수 요소가 아니다.
5. Windows 10과 11에서 100/125/150/200% 배율, 서로 다른 배율과 음수 좌표 모니터 이동, 화면 네 가장자리 크기 조절, 최대화·복원·작업 표시줄 자동 숨김, 드래그·더블클릭·스냅·Win+방향키·11의 최대화 호버 메뉴, 그림자·모서리·비활성 상태를 확인한다. 라이트/다크·고대비 전환, 내레이터/UIA 이름·실행·키보드, 대화상자 표시 중 버튼, 실패 경로를 확인한다. `cargo run -p freshet -- --preview`로 확인하고 동작 변경 시 `cargo test -p freshet-core --features net`을 실행한다. 실제 패키지 설치와 자체 업데이트는 실행하지 않는다.

기존 `windows` 0.62.2에 `Win32_Foundation`, `Win32_Graphics_Dwm`, `Win32_Graphics_Gdi`, `Win32_UI_HiDpi`, `Win32_UI_Input_KeyboardAndMouse`, `Win32_UI_WindowsAndMessaging`, `Win32_UI_Accessibility`가 이미 선언되어 있다 (`src/freshet-app/Cargo.toml:31`). 위 설계에 새 크레이트는 필요 없다. 대안으로 `SetWindowSubclass`를 채택하면 `Win32_UI_Controls` 기능을 추가해야 하며, 기존 의존성을 재사용하고 새 의존성을 도입하지 않는다. 기존 버전 표기는 Cargo의 범위 지정이므로 의존성을 수정하는 구현에서는 지침에 맞게 `windows = "=0.62.2"`로 고정을 검토한다.


## v2.3 구현 결과

Windows 11, DPI 120(125%)의 소스 preview에서 초기 0ms 타이머의 HWND는 0이었다. Slint 1.19.1은 시작 시 `new_events`에서 타이머를 처리한 뒤 `resumed`에서 winit 창을 생성하므로, 기존 코드는 HWND를 얻기 전에 DWM 설정과 캡션 설치를 시도하고 소유 HWND에도 0을 저장했다. 수정 전 상단 비클라이언트 높이는 약 38 물리 px(비 DPI 인식 측정 31 가상 px), 수정 후에는 0 물리 px였다.

창 생성 완료 future를 기다린 뒤 세 작업을 수행한다. 계측에서 수정 후 HWND는 0이 아니었고 `SetWindowLongPtrW`는 이전 프로시저를 반환했으며 `SetWindowPos`와 DWM의 다크·캡션·텍스트 속성 설정은 성공했다. 125%에서 최대화 버튼의 `HTMAXBUTTON`, 빈 영역의 `HTCAPTION`, 위쪽 `HTTOP`과 시스템 명령을 통한 최대화·복원을 확인했다. 실제 스냅 메뉴와 마우스 리사이즈, 다른 배율 및 접근성은 확인하지 못했다.

변경 전 캡처는 화면에서 직접 획득했으나 일부가 화면 밖이었다. 변경 후 창은 다른 전체 화면 창에 가려 직접 화면 캡처에 실패해 `PrintWindow` 이미지로 대체했으며, 실제 화면 증거는 위 창·클라이언트 좌표에 한정된다.
