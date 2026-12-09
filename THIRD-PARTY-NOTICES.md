# 외부 구성 요소

배포물에는 `THIRD-PARTY-NOTICES.txt`가 함께 들어갑니다. 이 파일은 릴리스 빌드 때 `scripts/rust-notices.py`가 실행 파일에 실제로 포함되는 Rust 크레이트(빌드 도구·테스트 제외)마다 사용권과 크레이트가 함께 배포하는 사용권·고지 원문을 모아 만듭니다. 아래는 그중 사용 조건이 있는 주요 구성 요소입니다.

## Slint

- 출처: https://slint.dev
- 사용권: Slint Royalty-free Desktop, Mobile, and Web Applications License 2.0 ([원문](https://github.com/slint-ui/slint/blob/master/LICENSES/LicenseRef-Slint-Royalty-free-2.0.md))
- 표시: 설정 화면의 앱 정보에 Slint의 `AboutSlint`(‘Made with Slint’)를 표시합니다.

Slint는 GPL-3.0, 로열티 프리, 상용 사용권 중 하나로 쓸 수 있습니다. Freshet은 로열티 프리 사용권을 따르며, 이 사용권은 데스크톱 앱 배포를 허용하는 대신 Slint 사용 표시를 요구합니다. Freshet 소스 코드를 GPL로 공개할 의무는 생기지 않습니다.

## WiX Toolset (설치 프로그램 빌드)

- 출처: https://wixtoolset.org (CLI와 `WixToolset.UI.wixext` 5.0.2)
- 사용권: Microsoft Reciprocal License(MS-RL)
- 사용 범위: MSI를 만드는 빌드 도구입니다. 설치 마법사 화면 정의(WixUI_Minimal, 한국어 문구)와 사용권 화면의 인쇄 기능이 MSI 안에 들어가며, 설치된 Freshet 폴더에는 복사되지 않습니다. 마법사 그림은 `scripts/make-installer-art.ps1`이 Freshet 브랜드 마크로 만듭니다.

## Velopack

- 출처: https://github.com/velopack/velopack
- 사용권: MIT
- 사용 범위: 2.0~2.2.2 사용자별 설치판의 설치·자체 업데이트(`velopack` 크레이트, `vpk`로 만든 실행 파일). 2.3부터의 MSI에는 들어 있지 않습니다. 릴리스에 함께 올리는 2.2.2 패키지는 그 안의 고지 파일을 따릅니다.

## Pretendard

- 출처: https://github.com/orioncactus/pretendard
- 사용 파일: `Pretendard-Regular.otf`, `Pretendard-SemiBold.otf`, `Pretendard-Bold.otf`
- 사용권: SIL Open Font License 1.1
- 저작권 및 사용권 전체: [OFL.txt](src/Freshet/Assets/Fonts/OFL.txt)

OFL 1.1은 무료·유료 소프트웨어에 글꼴을 포함해 배포하는 것을 허용합니다. 글꼴 자체만 판매할 수 없으며 각 배포본에 저작권과 사용권을 포함해야 합니다. 글꼴 수정본에는 예약된 글꼴 이름 제한이 적용됩니다. Freshet은 글꼴을 실행 파일에 포함하며 글꼴 소프트웨어를 수정하지 않습니다.

‘Pretendard 글꼴 사용권’이라는 버튼 이름 자체가 의무인 것은 아닙니다. 사용자가 고지를 쉽게 확인할 수 있도록 설정 화면의 원문 보기와 배포물의 `Pretendard-OFL.txt`를 유지합니다. 글꼴 사용권 때문에 Freshet 소스 코드까지 OFL로 공개할 의무는 없습니다.

검토 기준: [Pretendard LICENSE](https://github.com/orioncactus/pretendard/blob/main/LICENSE), [SIL OFL FAQ](https://openfontlicense.org/ofl-faq/). 확인일: 2026-11-10.

## 그 밖의 Rust 크레이트

대부분 MIT 또는 Apache-2.0이며, 각 크레이트의 사용권 표기와 원문은 `THIRD-PARTY-NOTICES.txt`에 있습니다. 사용권 파일을 함께 배포하지 않는 크레이트는 사용권 표기에 해당하는 표준 원문을 붙입니다.

## .NET 런타임 (1.x만 해당)

1.x는 .NET 및 Windows Desktop 런타임을 포함한 단일 EXE로 배포되었고, 런타임 패키지의 MIT 사용권과 제3자 고지를 배포 ZIP의 `licenses/`에 포함했습니다. 2.0은 .NET을 사용하지 않습니다.

## 아이콘

앱 아이콘과 UI 벡터 아이콘은 프로젝트에서 직접 그린 원본입니다. 앱 아이콘은 `scripts/make-icon.ps1`이 생성합니다. 업데이트 대상 앱의 아이콘은 사용자 PC의 설치 정보에서 실행 시 읽으며 배포물에 복사하지 않습니다.
