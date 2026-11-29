# Freshet 작업 지침

- 2.0 소스는 Rust 워크스페이스입니다. 순수 로직은 `src/freshet-core`, Slint 화면과 Windows 연동은 `src/freshet-app`, 업데이트 목록 서명 도구는 `tools/feed-sign`에 둡니다. 개발 스크립트는 `scripts`, 문서는 `docs`, 배포 공개 키는 `release`에 둡니다.
- `src/Freshet`은 1.x C#·WPF 소스입니다. 2.0 정식 릴리스 전까지 비교 측정과 호환 확인용으로만 유지하며 기능을 추가하지 않습니다. `src/Freshet/Assets`의 글꼴과 아이콘은 2.0도 사용하므로 1.x 소스를 지울 때 먼저 옮깁니다.
- 동작을 바꾸면 `cargo test -p freshet-core --features net`을 실행하고, 화면은 `cargo run -p freshet -- --preview`로 확인합니다. `--preview`는 임시 폴더와 가짜 winget을 씁니다.
- 실제 패키지 업그레이드는 앱의 명시적 사용자 실행 또는 별도 사용자 요청이 있을 때만 수행합니다. 테스트는 모의 설치와 읽기 전용 winget 조회만 사용합니다.
- Freshet 자체를 설치·업데이트하는 확인(`scripts/selfupdate-e2e.ps1`)은 CI의 일회용 VM에서만 실행합니다.
- 배포 개인 키(`FRESHET_FEED_KEY`)는 저장소 비밀값으로만 두고 커밋·로그·문서에 남기지 않습니다. 정식 릴리스는 사전 릴리스 확인 뒤에만 게시합니다.
- 기존 업데이트 이력·사용자 설정을 변경하는 마이그레이션은 원본을 보존하고 실패 복구를 고려합니다. 설정 파일 형식을 바꾸면 1.x가 그 파일을 열 수 있는지(`scripts/compat-1x.ps1`) 확인합니다.
- 다운로드 용량 미확인 값을 0으로 취급하지 않습니다. 설치 파일 크기와 실제 총 다운로드량을 구분합니다.
- 의존성은 꼭 필요한 것만 추가하고 버전을 고정합니다. 배포물에 들어가는 구성 요소의 고지는 `scripts/rust-notices.py`가 생성합니다.
- 제3자 앱의 바이너리·추출 에셋·분석 자료를 커밋하지 않습니다. 아이콘은 `scripts/make-icon.ps1`로 생성합니다.
