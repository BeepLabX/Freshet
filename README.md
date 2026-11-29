# Freshet

<img src="src/Freshet/Assets/Freshet.ico" width="64" align="right" alt="">

winget으로 Windows 앱을 골라서 업데이트하고, 실제로 적용됐는지 확인해 이력으로 남기는 Windows x64 앱입니다.

2.0부터 Rust와 [Slint](https://slint.dev)로 새로 만든 설치형 앱이며, Freshet 자체도 앱 안에서 업데이트됩니다. 1.x(C#·WPF 포터블 ZIP)의 기능과 설정·이력은 그대로 이어집니다.

## 설치

Windows 10/11 x64와 [winget](https://learn.microsoft.com/windows/package-manager/winget/)이 필요합니다. [Releases](../../releases)에서 `BeepLabX.Freshet-win-Setup.exe`를 받아 실행합니다. 관리자 권한 없이 현재 사용자 계정에 설치되며(`%LOCALAPPDATA%\BeepLabX.Freshet`), 시작 메뉴와 바탕 화면에 바로 가기가 생깁니다.

설치 파일에는 코드 서명이 없어 처음 실행할 때 SmartScreen 경고가 나타날 수 있습니다. 배포 페이지의 `SHA256SUMS.txt`로 파일을 확인하세요. 관리자 권한이 필요한 앱 설치 프로그램은 패키지마다 사용자 계정 컨트롤(UAC) 확인 창을 표시할 수 있습니다.

1.x를 쓰던 경우 2.0을 설치한 뒤 기존 ZIP 폴더를 지우면 됩니다. 설정·보류·숨김·이력은 같은 데이터 폴더를 쓰므로 그대로 이어집니다.

## Freshet 자체 업데이트

앱을 열 때와 열려 있는 동안 6시간마다 새 버전을 확인합니다. 새 버전이 있으면 사이드바에 표시되고, ‘업데이트 후 다시 시작’을 누르면 내려받아 교체한 뒤 다시 실행합니다. 다른 앱을 업데이트하는 중에는 시작하지 않습니다.

- 업데이트 목록은 Freshet 배포 키(ed25519)로 서명되어 있으며, 서명이 없거나 맞지 않는 목록은 쓰지 않습니다.
- 내려받은 패키지는 목록에 적힌 SHA-256과 대조하며, 맞지 않으면 설치하지 않습니다.
- 새 버전이 모두 준비된 뒤에 앱 폴더를 교체합니다. 실패하면 기존 버전이 그대로 남습니다.
- 설정과 이력은 앱 폴더 밖에 있어 업데이트가 건드리지 않습니다.
- 사전 릴리스(pre-release)는 앱 업데이트로 안내되지 않습니다.

## 기능

- 업데이트 목록 조회, 이름·패키지 ID 검색, 선택한 앱 순차 업데이트
- 설치 후 버전을 다시 조회해 완료·앱 재시작 필요·적용 확인 안 됨·실패를 구분
- 행의 ‘관리 ▾’ 메뉴
  - 보류(목록에 남기고 선택 제외)와 숨김(재조회 후에도 제외), 숨김 목록에서 해제
  - 이 버전 건너뛰기: 그 버전만 선택에서 빼고, 더 새 버전이 나오면 다시 표시
  - 변경 내역 보기: winget 패키지 정보의 릴리스 노트와 웹 페이지 링크
  - 설치 창: 설정 따름, 또는 이 앱만 숨김·표시로 기억
- 업데이트 전 확인 창에서 실행 중인 앱 경고와 앱별 설치 창 설정 표시
- 실패한 앱 다시 선택, 업데이트 이력 검색(프로그램·패키지 ID·결과)
- 설치 파일 예상 용량, 선택 합계, 로컬 앱 아이콘
- 현재 앱 완료 후 중지, 실행 로그, 업데이트 이력과 CSV 내보내기
- Windows 앱 테마(라이트·다크)와 고대비 모드 따라가기

용량은 설치 파일의 예상 크기이며 추가 다운로드·의존 패키지·설치 후 점유 공간과 다릅니다. 크기를 알 수 없는 앱은 0으로 합산하지 않습니다. 단위는 1 KB = 1,000바이트입니다.

## 데이터와 삭제

설정·보류·숨김·건너뛴 버전·앱별 설치 창·이력·로그·용량 캐시는 `%LOCALAPPDATA%\Freshet`에 저장됩니다. 조회 로그는 최근 30개만 보관합니다.

삭제는 Windows 설정의 설치된 앱 목록에서 Freshet을 제거합니다. 데이터 폴더는 남으므로 완전히 지우려면 `%LOCALAPPDATA%\Freshet`도 삭제하세요. Freshet을 삭제해도 Freshet으로 업데이트한 다른 앱은 그대로 남습니다. Freshet은 서비스나 자동 실행 작업을 만들지 않습니다. 자세한 내용은 [사용 안내](docs/usage.txt)를 참고하세요.

1.x로 되돌아가도 보류와 숨김은 유지됩니다. 다만 1.x가 설정을 저장하면 건너뛴 버전과 앱별 설치 창 설정은 지워집니다.

## 1.x와 비교

Windows Server 2025 GitHub Actions 러너에서 같은 조건으로 잰 값입니다(1.0.1 대 2.0.0-alpha.1, 재실행·메모리는 6회 중앙값).

| 항목 | 1.x (C#·WPF) | 2.0 (Rust·Slint) |
| --- | --- | --- |
| 실행 파일 | 145.1 MB | 20.0 MB |
| 배포 파일 | ZIP 64.4 MB | Setup 21.4 MB |
| 새 위치에서 첫 창 표시(5회 중앙값) | 1,066 ms | 107 ms |
| 다시 실행할 때 첫 창 표시 | 563 ms | 33 ms |
| 작업 집합 메모리 | 110.6 MB | 31.4 MB |
| 전용 메모리 | 41.7 MB | 8.2 MB |

## 빌드와 검증

Windows x64와 Rust stable이 필요합니다.

```powershell
cargo test -p freshet-core --features net     # 순수 로직 테스트, winget을 실행하지 않음
cargo run -p freshet -- --preview             # 임시 폴더의 견본 데이터, 가짜 winget
cargo build --release -p freshet              # target/release/Freshet.exe
```

`--preview`는 설정과 이력을 임시 폴더에 두고 아무것도 설치하지 않는 가짜 winget을 써서 업데이트 대기열까지 안전하게 확인합니다. 인자 없이 실행하면 이 PC의 실제 winget을 사용합니다. 로컬 빌드에는 배포 공개 키가 없어 자체 업데이트를 받지 않습니다.

GitHub Actions 워크플로는 모두 일회용 Windows VM에서 실행됩니다.

| 워크플로 | 내용 |
| --- | --- |
| `measure` | 1.x와 2.0의 용량·시작 시간·메모리 측정, 화면 스냅샷과 접근성 트리, 1.x가 2.0 설정 파일을 읽는지 확인 |
| `selfupdate` | 시험 키로 설치·자체 업데이트 종단 간 확인: 서명 없음·변조·다른 키·손상 패키지 거부, 정상 업데이트, 데이터 보존 |
| `release` | 테스트, 빌드, Velopack 설치 파일, 업데이트 목록 서명, GitHub 릴리스 게시(수동 실행, 기본은 사전 릴리스) |

배포 절차는 [release/README.md](release/README.md)를 참고하세요.

| 경로 | 내용 |
| --- | --- |
| `src/freshet-core/` | winget 조회·업데이트·이력·설정 등 순수 로직(Rust) |
| `src/freshet-app/` | Slint 화면과 Windows 연동, 자체 업데이트 |
| `tools/feed-sign/` | 업데이트 목록 서명 도구 |
| `release/` | 업데이트 공개 키와 배포 안내 |
| `scripts/` | 측정·종단 간 확인·고지 생성, 1.x 빌드·검증·아이콘 생성 |
| `src/Freshet/` | 1.x C#·WPF 소스(아래 참고). `Assets/`의 글꼴과 아이콘은 2.0도 사용 |
| `docs/` | 사용자 문서 |

### 1.x 소스

1.x 소스는 2.0 정식 릴리스가 나올 때까지 비교 측정과 호환 확인을 위해 `src/Freshet/`에 남겨 둡니다. 정식 릴리스 뒤에는 공용 글꼴·아이콘을 옮기고 1.x 소스와 1.x 전용 스크립트(`build.ps1`, `verify.ps1`, `package.ps1`, `uia-dump.ps1`)를 저장소에서 지웁니다. 그 뒤에도 Git 기록과 `v1.0.1` 태그에서 볼 수 있습니다. 1.x에는 더 이상 기능을 추가하지 않습니다.

## 사용권

소스 코드는 공개되어 있지만 오픈소스 라이선스는 아닙니다. 수정·재배포·상업적 이용에 대한 별도 허락을 부여하지 않습니다. 자세한 내용은 [LICENSE](LICENSE)를 확인하세요. 풀 리퀘스트는 받지 않으며 버그 제보와 제안은 Issues로 받습니다.

Slint(로열티 프리 라이선스), Pretendard 글꼴(SIL Open Font License 1.1), Velopack과 Rust 구성 요소의 고지는 [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)에 있습니다.

Freshet은 Microsoft 공식 제품이 아니며 Microsoft와 관련이 없습니다. Windows와 winget은 Microsoft의 상표입니다.
