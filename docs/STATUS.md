# 기술 현황 (STATUS)

> 기준일: 2026-10-03 · 통합 개발·오너 확인 브랜치: `dev` (DB v12 · 편집 PED14)
> 상위: [project.md](product/project.md) · 남은 계획: [roadmap_134](roadmaps/roadmap_134.md)(디자인 시스템) · [roadmap_132](roadmaps/roadmap_132.md)(Lightroom 후속·Windows 판정 반영) · 완료: [roadmap_131](roadmaps/roadmap_131.md)(A~F) · [roadmap_121](roadmaps/roadmap_121.md)(출시 판정·자료 대기) ·
> 결정: [ADR 색인](adr/README.md) · 오너 조치: [OWNER-ACTIONS.md](OWNER-ACTIONS.md)

이 문서는 **지금의 사실**이다. 사실이 바뀌면 그 자리에서 고친다. 시점 기록은 `docs/state/`에 남긴다.

**현재 방향(2026-09-27 오너 결정):** v1 기준을 "Lightroom Classic 기본 작업(A 골격·B 기본 보정·C 선별·D 반복/비교)과 같은 조작"으로 재정의했다.
Lightroom 화면 문법·단축키를 기본값으로 쓰고, PED·DB 이행을 허용하며, XMP에 `crs:` 호환 값을 함께 쓴다.
출시 판정 도구와 저장 계약은 유지한다([ADR-0136](adr/ADR-0136-Lightroom-Classic-기본-작업을-v1-기준으로-재정의.md), [roadmap_131](roadmaps/roadmap_131.md)).
근거 보고서: [Lightroom 격차 진단](research/lightroom-gap-review.html)(96개 항목: 있음 9·부분 49·없음 38).

**A 골격 완료(2026-09-27, Linux 검증·Windows 미확인):** G/E/D/R/\\·Tab·Shift+Tab·F6~F8 키, 모든 보기의 P/X/U/0~5(Shift는 다음 사진으로),
히스토그램 상시·탭 없는 Lightroom 순서 오른쪽 패널·한 줄 슬라이더(이름 더블클릭 초기화, −100~+100 표시),
0.8초 자동 저장, 라이브러리 한 장 보기(E), 한 줄 도구 막대와 `카탈로그` 메뉴. 저장 형식은 그대로다(DB v9·PED9·작업 공간 v11).
워크스페이스 기본 961·LibRaw/Vulkan 1,034개, 두 구성 clippy·fmt·wasm 통과. [기록](state/20260927_232500.md), [Windows 4.11](guides/followup-owner-validation.md#411-lightroom-골격-a-단축키패널자동-저장한-장-보기-roadmap_131-a1a5).
영역 순환 키는 F6 → Ctrl+F6, 버튼 이동은 Ctrl+Tab으로 바뀌었다.

**B 기본 보정 완료(2026-09-28, Linux 검증·Windows 미확인):** Basic 패널은 처리(컬러/흑백 V)·프로필·WB(켈빈/색조, 사전 설정, 스포이트 W, 자동 WB)·노출~검정 계열·외관(텍스처·부분 대비·안개 제거·생동감·채도)으로 구성된다.
그 밖에 자동 톤(Ctrl+U), 히스토그램 5구간 드래그, 클리핑 삼각형·J(화면 전용)를 제공한다. XMP에는 Lightroom `crs:` 사본을 함께 쓰고 Lightroom 사이드카도 가져온다.
**편집 형식 PED10**(`PEDA`, 새 조절을 쓴 사진만)이 생겼고 DB는 v9 그대로다. 이전 빌드는 PED10 사진을 거부한다([ADR-0137](adr/ADR-0137-PED10-Basic-확장-값의-바깥층-저장.md)).
국소 조절은 사진당 한 번 만드는 저해상도 안내 영상을 쓴다([ADR-0138](adr/ADR-0138-국소-대비와-안개-제거의-저해상도-안내-영상.md)).
**색상 믹서 밴드 정렬 결함**("빨강"이 파랑을 움직임)을 고쳤다. 기존 HSL 편집은 모습이 바뀐다.
워크스페이스 기본 989·LibRaw/Vulkan 1,062개, 두 구성 clippy·fmt·wasm 통과. [기록](state/20260928_003000.md), [Windows 4.12](guides/followup-owner-validation.md#412-lightroom-기본-보정-b-basic-패널-전체자동wb흑백xmp-roadmap_131-b1b7).

**C 선별·라이브러리 완료(2026-09-28, Linux 검증·Windows 미확인):** 체크를 Lightroom 선택으로 통합했다(클릭/Ctrl/Shift, 화살표 한 장).
값이 있을 때만 보이는 배지, 거부 흐림, 색 라벨(6~9, `xmp:Label`), 즉시 필터 바(`\`), 1,000장 목록 창과 가상화 필름스트립을 제공한다.
비교(C)·선택 보기(N) 보기 모드, 가져오기 창(추가/복사/이동·촬영일 폴더·템플릿·중복 건너뛰기), F2 이름 바꾸기, Delete도 있다.
JPEG/TIFF 등록(C7a)과 IPTC(C8)는 미뤘다. 워크스페이스 기본 1,004·LibRaw/Vulkan 1,077개 통과. [기록](state/20260928_043000.md), [Windows 4.13](guides/followup-owner-validation.md#413-lightroom-선별-c-선택비교선택-보기가져오기-roadmap_131-c1c7).

**D 반복·비교 완료(2026-09-28, Linux 검증·Windows 미확인):** `\`는 스냅샷이 없으면 가져온 상태와 비교한다. 현상 왼쪽 패널(F7)에 사전 설정(호버 미리 보기·양 %)·스냅샷(영구 저장)·이력(호버 미리 보기·클릭 이동)이 있다.
이전(Ctrl+Alt+V)·동기화(Ctrl+Shift+S, 바뀐 그룹만 골라 일괄 검토), 가상 사본(Ctrl+', XMP 안 씀), 참조 보기(Shift+R)도 제공한다.
**DB v11**(v10 스냅샷 표·v11 가상 사본 열)로 이행하며 이행 전 백업을 자동으로 만든다([ADR-0139](adr/ADR-0139-스냅샷-영구-저장과-DB-v10.md), [ADR-0140](adr/ADR-0140-가상-사본과-DB-v11.md)). Y 좌우 보기(D1b)·Auto Sync(D5b)는 미뤘다.
워크스페이스 기본 1,025·LibRaw/Vulkan 1,098개, 두 구성 clippy·fmt·wasm 통과. [기록](state/20260928_052000.md), [Windows 4.14](guides/followup-owner-validation.md#414-lightroom-반복비교-d-이력스냅샷가상-사본동기화사전-설정참조-roadmap_131-d1d7).

**미룬 B·C 항목 완료(2026-09-28, Linux 검증·Windows 미확인):** 메타데이터 패널(한 장 보기 E: 제목·설명·저작권·키워드, XMP `dc:`, 검색 포함, **DB v12**, [ADR-0141](adr/ADR-0141-사진-정보와-XMP-dc-소유-DB-v12.md)),
JPEG·TIFF 가져오기와 현상(16비트 선형 sRGB, RAW+JPEG 쌍은 RAW만), 90° 회전·뒤집기(Ctrl+[ / Ctrl+], [ADR-0142](adr/ADR-0142-사용자-방향을-Basic-예약-슬롯에-저장.md)).
HEIC·휴지통 삭제(C7b)와 JPEG 촬영 정보는 roadmap_132(G7·G4)에서 더했다. 워크스페이스 기본 1,041·LibRaw/Vulkan 1,116개, 두 구성 clippy·fmt·wasm 통과. [기록](state/20260928_060000.md), [Windows 4.15](guides/followup-owner-validation.md#415-미룬-bc-항목-메타데이터jpegtiff90-회전-roadmap_131-c8c7ab8).

**E1~E4 도구 확장 진행(2026-09-28, Linux 검증·Windows 미확인):** 효과 패널(자르기 후 비네팅·그레인, [ADR-0143](adr/ADR-0143-자르기-후-효과의-저장과-좌표.md)),
**편집 형식 PED11**(`PEDB` 확장 층, [ADR-0144](adr/ADR-0144-PED11-편집-확장-층.md))에 담은 8밴드 색상 믹서(주황·보라)와 파라메트릭 톤 곡선, 사진 위를 끄는 대상 조정 도구(◎)를 제공한다.
새 조절을 쓴 사진만 PED10·PED11로 저장된다. 워크스페이스 기본 1,053·LibRaw/Vulkan 1,128개 통과. [기록](state/20260928_063000.md), [Windows 4.16](guides/followup-owner-validation.md#416-lightroom-도구-확장-e1e4-효과8밴드파라메트릭-곡선대상-조정-roadmap_131-e1e4).

**E5~E8 도구 확장 완료(2026-09-28, Linux 검증·Windows 미확인):** 마스크별 로컬 Basic 세트와 휘도·색 범위 마스크(**PED12**, [ADR-0145](adr/ADR-0145-PED12-마스크-로컬-Basic.md)),
센서 원본 값에서 하는 점 제거 Q(힐링·복제, **PED13**, [ADR-0146](adr/ADR-0146-점-제거는-센서-원본-값에서.md)), 수동 Upright 변형(원근 호모그래피, 원근 보정 표시)을 제공한다.
**F 내보내기(2026-09-28, Linux 검증·Windows 미확인):** 파일 이름 템플릿(`{name}`·`{seq}`·`{date}`·`{copy}`), 사용자 출력 프리셋(작업 공간 저장), 이전 설정으로 내보내기(Ctrl+Alt+Shift+E, 충돌 없으면 대화상자 없이), 화면·무광·유광 출력 선명화, 메타데이터 범위(없음·저작권만·전체, JPEG APP1/PNG iTXt XMP). 출력 색공간은 G3에서 넓혔다(아래). [Windows 4.18](guides/followup-owner-validation.md#418-lightroom-내보내기-f1f4-이름-템플릿프리셋이전-설정선명화메타데이터-roadmap_131-f1f4).
**roadmap_132 진행(2026-09-28, Linux 검증·Windows 미확인):** G1 보정 전 좌우(Y)·분할(Shift+Y) 보기, G2 마스크 8개(두 번째 묶음 **PED14**, 격자 제외, [ADR-0147](adr/ADR-0147-마스크-두-번째-묶음과-스택-크기.md)).
편집 명세가 약 6.4KiB가 되어 스택을 16MiB로 올렸다: `.cargo/config.toml`의 `RUST_MIN_STACK`(테스트·실행), Windows studio 주 스레드 링크 `/STACK:16777216`, 작업 스레드 `crate::spawn`. [Windows 4.19](guides/followup-owner-validation.md#419-roadmap_132-g1g2-보정-전-좌우분할마스크-8개).
G4a JPEG·TIFF EXIF 촬영 정보(제조사·모델·ISO·셔터·조리개·초점거리·렌즈·촬영 시각, 날짜 폴더), G4b 내장 ICC(행렬·TRC) 존중(LUT·CMYK는 sRGB 가정),
G3 출력 색공간 sRGB·Display P3·Adobe RGB(1998) — 셰이더가 색역 맞춤 앞에서 목표 원색으로 옮기고 파일에 생성한 ICC v2를 넣는다. 화면은 항상 sRGB([ADR-0148](adr/ADR-0148-출력-색공간과-ICC-생성.md)).
G3 뒤 워크스페이스 기본 1,086·LibRaw/Vulkan 1,164개 통과. [Windows 4.20](guides/followup-owner-validation.md#420-roadmap_132-g3g4-출력-색공간-jpegtiff-exif내장-icc).
G6(2026-10-02) 변형 패널 Upright 자동·수평·수직·전체·끄기(직선 검출 + 실제 구도 변환 평가, 자르기 유지)와 점 제거 도구의 먼지 찾기(A, 화면 전용, [ADR-0149](adr/ADR-0149-자동-Upright는-실제-구도-변환을-평가해-탐색.md)). 편집 형식 변경 없음. 워크스페이스 기본 1,090개 통과. [Windows 4.21](guides/followup-owner-validation.md#421-roadmap_132-g6-자동-upright-먼지-찾기).
G9(2026-10-02) 사이드카 Lightroom 사본에 원근·점 제거(`RetouchInfo`)·선형/방사 마스크(레거시 형식)를 쓰고, `pdev:`가 없는 Lightroom 사이드카에서 읽는다. 병합기는 이 구조형 태그를 구조째 소유한다([ADR-0150](adr/ADR-0150-Lightroom-구조형-XMP-사본.md)). `tiff:Orientation`·브러시·Lightroom 최신 마스크 형식은 미룸. 워크스페이스 기본 1,093개 통과. [Lightroom 확인 4.22](guides/followup-owner-validation.md#422-roadmap_132-g9-lightroom-호환-xmp점-제거마스크변형).
G5·G7·G8(2026-10-02, 오너 요청): Auto Sync(패널 `자동`, 바뀐 값만 저장, 일괄 되돌리기 한 번, [ADR-0151](adr/ADR-0151-Auto-Sync는-바뀐-값만-저장하고-한-번에-되돌린다.md)), 디스크에서 삭제(OS 휴지통)·HEIC 가져오기(Windows WIC·그 밖 시스템 libheif, 코덱 배포 없음, [ADR-0152](adr/ADR-0152-HEIC는-OS-해독기로-열고-삭제는-휴지통으로.md)), 렌즈 `프로필 보정`(DNG OpcodeList3·사용자 lensfun 폴더 → 수동 렌즈 값, 자료 번들 없음, [ADR-0153](adr/ADR-0153-렌즈-프로필은-DNG-내장-보정과-사용자-lensfun-자료로.md)). roadmap_132 전 항목 Linux 완료. 편집 형식 변경 없음. 워크스페이스 기본 1,103개 통과, libraw 구성 검사 통과, WIC는 Windows 대상 타입 검사만. [Windows 4.23](guides/followup-owner-validation.md#423-roadmap_132-g5g7g8-auto-syncheic휴지통렌즈-프로필).
렌즈 프로필(E9)은 G8에서 번들 없이 구현했다(자료 기본 포함만 [OWNER-ACTIONS J](OWNER-ACTIONS.md#j-렌즈-프로필-데이터-라이선스-결정-roadmap_131-e9) 대기). 작업 스레드 스택은 16MiB다. 워크스페이스 기본 1,066·LibRaw/Vulkan 1,144개 통과. [기록](state/20260928_100000.md), [Windows 4.17](guides/followup-owner-validation.md#417-lightroom-도구-확장-e5e8-마스크-로컬범위점-제거upright-roadmap_131-e5e8).

**UI 정리(2026-10-03, roadmap_133, Linux 검증·Windows 미확인):** 상시 `일괄 도구` 줄과 보정 전후 막대 숨김(카탈로그 메뉴·도구 막대 `보정 전후`로 열기), `더보기`→`도움말`, 현상 도구 막대 선별 막대, 필름스트립·라이브러리 카드 확대, 라이브러리 버튼 한 줄. [Windows 4.24](guides/followup-owner-validation.md#424-roadmap_133-ui-정리).

**디자인 시스템 1차(2026-10-03, roadmap_134 D0~D7 일부, Linux 검증·Windows 미확인):** `apps/studio/src/theme/`이 토큰(`tokens.rs`)·기본 컴포넌트(`widgets.rs`)·패턴(`patterns.rs`) 세 층이고 화면은 이 부품으로 짠다([ADR-0154](adr/ADR-0154-디자인-시스템은-토큰-컴포넌트-패턴-화면-순으로.md), 원칙·부품 [studio-workspace §디자인 시스템](design/studio-workspace.md#디자인-시스템-roadmap_134)).
컨트롤 28px·줄 24px·4px 격자·글자 5단계, 패널 묶음 머리 띠·이름-값 줄 세로선 통일, 입력 칸 27곳 높이 통일, 창 폭 4단계, 내보내기 창 작업 영역 가운데·실행 줄 고정, 위험 단추. 현상 오른쪽·왼쪽 모든 묶음, 사전 설정·한 장 보기 패널, 라이브러리 왼쪽, 모든 창(24개, 폭 4단계), 내보내기·가져오기·제거·휴지통·이름 바꾸기 바닥 줄까지 옮겼다.
기준 화면 행렬 캡처(`PHOTO_UI_CAPTURE_SIZES=ref`)·컴포넌트 견본(`capture_ui_kit`)·계약 테스트(`theme::design_tests`, 화면 코드 원시 값 기준선 색 14·글자 크기 8·간격 0). 저장 형식 변경 없음. studio 기본 612·LibRaw 641개, 두 구성 clippy 통과. [Windows 4.25](guides/followup-owner-validation.md#425-roadmap_134-디자인-시스템-1차).

2026-09-24 문서 정리 이전의 날짜별 요약·로드맵·검증 문서는 `git show dd864b4:docs/<경로>`로 본다.

오너 사용 카메라는 **Sony α7 IV(ILCE-7M4)**다(2026-09-12 오너 확인).

---

## 0. 요약

**출시 판정 기준** — 기존 v1 기능 상한 고정(ADR-0095)은 ADR-0136으로 대체했다. 판정 도구와 기존 29개 ID는 그대로 쓴다.
개발 측 보존 검증·Windows 측정 준비·고정 DXC 동봉·판정 도구까지 끝났고 [최종 대조](validation/v1-release-review.md)는
**No-Go / 외부 근거 대기**다. 기존 29개 판정은 통과0·부분4·대기20·차단5이며 Windows W1~W6,
E2c, 배포 고지/소스·법률, 지원/제품 정책이 남았다. Windows 시작 장애(첫 프레임 교착)는 수정 `733f2bc` 뒤
오너가 "잘된다"고 보고해 해소 확인했다(백엔드별 상세는 미기록).

**통합 `dev`** — 로드맵107~122의 개발된 기능을 포함해 기존 후속 브랜치 3개의 이력을 모두 병합했다.
앞으로 모든 개발된 기능은 검증 후 `dev`에 병합·푸시하고 오너에게 안내한다([ADR-0128](adr/ADR-0128-개발-기능의-dev-통합.md)).
병합 전 v1 기준선은 `7d404e8`이며, 통합은 기존 출시 근거를 새 실행본의 Windows 통과로 승격하지 않는다.

| 영역 | 구현된 것 | 주요 결정 |
|---|---|---|
| 라이브러리 소스 | 라이트룸식 왼쪽 패널: 모든 사진·현재/최근 가져오기·빠른 컬렉션(B)·가져오기 기록·폴더 트리(하위 포함 토글)·컬렉션·스마트 컬렉션(저장한 검색), 카탈로그에서 제거(원본·XMP 유지). DB v9 가져오기 단위·폴더 생성 열·컬렉션, 작업 공간 v11이 범위/보기 선호 저장 | ADR-0125, 0126 |
| 이력 | DB7 영속 편집 저널·임의 복원·사진 간 저장 작업 되돌리기 | ADR-0101 |
| 색 편집 | 최대 8점 자유 곡선·영역별 선형 RGB 그레이딩(PED7). 새 작업 색공간은 미채택 | ADR-0102 |
| 마스크 | 4슬롯×16선분 원본 좌표 마스크(PED8), 명시 복사·사전 설정 v3, 래스터 격자 마스크(PED9·DB v8 내용 주소 저장소·GPU R8 표본화·칠하기 UI·미사용 격자 정리). 격자 이력 차분 저장 코덱은 시제품(DB 미적용) | ADR-0103, 0106, 0113, 0114, 0118, 0121 |
| 자원 | 공유 임시 작업 예산, 센서/프리뷰/반환 출력 수명 예약, 종류별 상주 원장·RSS 관측 | ADR-0100, 0105, 0112 |
| GPU 안정성 | 컨텍스트 생성/해제 직렬화, 프로세스 공용 wgpu 인스턴스(NVIDIA 교착 제거), 자원 소유자의 해제 순서 명시(`release_with`) | ADR-0110, 0116, 0122 |
| NR 성능 | 대기 묶음, 축소 미리보기 희소 배치(렌즈 켬 포함), CFA 색별 블랙 접기, 선형 작업면 WB 분리·작업면 재사용 — 모두 결과 바이트 동일 | ADR-0111, 0115, 0117, 0119, 0123 |
| RAW | sudo 없는 vendor libjpeg로 손실 DNG 해독 — autotools·소스 컴파일 두 경로(Windows 실행 미확인, v1 패키지 끔) | ADR-0109, 0120 |
| 배포 도구 | 개발 채널 서명 검증·격리 staging(DB v7 manifest만 허용, 현재 v12 미지원), 독립 설치 EXE 빌더(fixture 검증), 사용자 설치/업그레이드/제거 EXE(`--channel user`, `package-studio.ps1 -Installer`, Linux 컴파일 검증·Windows 실행 미확인) | ADR-0104, 0107, 0124 |
| 평가 도구 | 로컬 AI 마스크 평가기(모델·추론 미구현), 밝기 구간 진단 | — |

**호환 주의:** 현재 `dev`는 DB v12이며 병합 전 `dev`(v6)·이전 후속 빌드(v7~v11)로 열리지 않는다(이행 전 백업 자동 생성). v8 이하 사진은 "이전 버전에서 가져온 사진" 한 묶음이 된다.
래스터 격자가 있는 편집(PED9)은 이전 후속 빌드에서 거부된다.

**최근 Linux 검증(roadmap_122 L1~L5, 2026-09-25):** 워크스페이스 기본 910·LibRaw(+`develop/libraw`) 988 통과, 두 구성 clippy/fmt 통과. 라이브러리 화면은 Vulkan 오프스크린 캡처로 1440×900·800×600(100~200%) 확인.
소스 컴파일 경로(libjpeg 켬/끔)의 photo-raw 54개·studio 코퍼스 검사도 통과.
**병합 전 v1 `dev`의 Linux 검증(2026-09-27):** studio 기본 451·LibRaw/실제 RAW/Vulkan 473개와 두 구성 clippy 통과.
이후 하단 프리뷰 관련 UI 18개와 상단 줄의 관련 검사·Vulkan 첫 화면을 확인했다. 근거는
[dev 반영 기록](state/20260927_001056.md), [하단 프리뷰](state/20260927_002144.md), [상단 줄](state/20260927_004701.md)이다.

**통합 `dev` Linux 검증(2026-09-27):** 워크스페이스 기본 919개·LibRaw/실제 RAW/Vulkan 997개 통과,
두 구성 clippy·fmt·core wasm32 빌드 통과. Python 도구는 37개 통과·2개 건너뜀.
출시 기록 형식 검사는 통과했지만 `ready=false`다([통합 기록](state/20260927_093059.md)).

통합된 추가 기능의 Windows 판정은 아직 없다([후속 Windows 안내](guides/followup-owner-validation.md)).

**저장 안내 문구(2026-09-27):** 라이브러리와 현상 상태의 `XMP 확인 필요`를
`앱에 저장됨 · 보정 파일 저장 실패` / `앱에 저장됨 · 보정 파일 검토 필요`로 구분했다.
라이브러리 도움말은 XMP의 뜻·저장된 편집·검토 방법·실제 오류를 설명한다.
Linux 관련 테스트 3개와 fmt 통과, Windows 표시 확인 대기([기록](state/20260927_101436.md)).

**UI 이력(2026-09-27, Linux 검증·Windows 미확인):** 반응형 라이브러리 카드와 직접 자르기(ADR-0129), 작업 흐름 UI 재정비(ADR-0130/0131, 작업 공간 v11),
두 사진 비교(ADR-0132), 구도 결과·자동 수평·히스토그램 톤 조절·명시적 전후 비교(ADR-0133),
보고서 P0 보정 우선 배치(ADR-0134), 단일 클릭 탐색·더블클릭 현상(ADR-0135)을 구현했다.
세부 근거는 `docs/state/20260927_*.md`에 있다. 이 화면들은 roadmap_131 A 골격에서 Lightroom 문법으로 다시 구성한다.

---

## 1. 지금 되는 것 / 안 되는 것

아래는 **통합 `dev`** 기준이다. 기존 [v1 범위](product/v1-scope.md)를 넘는 기능도 포함한다.
DB v12를 사용하는 현재 `dev`에서 기존 후속 DB를 열 수 있다. v6~v11 DB는 백업 후 자동 이행한다.
앱 아이콘·썸네일 중앙 배치·사진 목록 휠 이동·통합 상단 줄도 유지한다.

### 된다

| 기능 | 어디서 | 비고 |
|---|---|---|
| RAW 열기 (11개 브랜드) | `crates/raw` | LibRaw 0.22.2를 소스에서 컴파일해 정적 링크 |
| 임베디드 프리뷰 추출 | `photo-raw::preview` | JPEG. 열기 체감을 좌우한다 |
| 베이어 방향성 / X-Trans 전용 데모자이킹 | `develop.wgsl` | 경계 폭 0.78px / 1.35px(E3 육안 통과) |
| 비CFA 입력 (linear DNG, Foveon) | `develop.wgsl` | 데모자이킹을 건너뛰는 별도 경로 |
| 기본 보정 | `photo-core::edit`, `basic`, `white_balance`, `auto_tone` | 노출·대비·밝은/어두운 영역·흰색/검정 계열·외관 5종·흑백·레벨·HSL 6밴드·하이라이트 여유, 켈빈 WB·자동 톤. 모두 중립값에서 항등 |
| 상대 WB·히스토그램·자르기/수평·방향 | `photo-core`, `studio` | 보기와 편집 분리, 8방향 공통 구도 |
| 선택적 카메라 색감 맞추기 | `photo-core::camera_look` | JPEG 참조 장면별 곡선. 밝은 사진 과다는 미해결(SONY-BRIGHT) |
| 수동 렌즈 보정·노이즈 감소·선명화 | `photo-core`, GPU | PED4/5/6·XMP·정밀 재현·명시 복사, 디테일 단계 분리 캐시 |
| JPEG/PNG/16-bit TIFF 일괄 출력 | `studio` | 저장 스냅숏·직렬 큐·타일·형식별 예산 초과 거부 |
| 카탈로그 | `photo-catalog`, `studio` | SQLite WAL 정본, 5만 장 제한 chunk 가져오기·재개, 촬영정보/선별 검색·정렬, 가져오기·폴더·컬렉션 범위, 스냅샷·가상 사본·사진 정보(DB v12) |
| XMP | `photo-core::xmp`, `studio` | 원문 보존 동기화, 충돌 선택, 일괄 검토·정합·재구축(비모달, 사진별 적용) |
| 카탈로그 운영 | `studio` | 무결성 점검·보고서, 원본 루트 재연결(SHA-256), 작업 묶음 `.pewb`, 복원 |
| 사전 설정·재현 | `studio` | 기본/사용자 사전 설정·이동/백업·일괄 검토, 카메라 곡선 정밀 제어, 원본 확인 재현 JSON |
| 비교·이력 | `studio` | 세션 기준 A/B·그룹 선택 복원·후보 비교, 세션 보정 이력 탐색(영속 이력 포함) |
| 작업 공간 | `studio` | Lightroom 골격(roadmap_131 A): G/E/D 보기, 패널 키, 자동 저장, 한 장 보기. 라이브러리 소스 패널, 작업 공간 v11 재개(범위·밀도·정보/Solo 포함), 키보드 작업, 비동기 미리보기. 창 제목과 작업 도구 줄 통합은 Linux Vulkan 첫 화면·UI 테스트 통과, Windows 창 조작 확인 대기. 라이브러리 카드·현상 하단 프리뷰 중앙 배치와 목록의 휠 가로 이동은 Linux UI 테스트 통과, Windows 표시 확인 대기 |
| 앱 아이콘 | `studio` | `assets/icon/icon.png` 원본에서 창용 PNG와 Windows EXE용 ICO 생성·내장. Linux 아이콘 해독 검사 통과, Windows 표시 확인 대기 |
| 진단 | `studio` | 버전·환경·GPU·경로, 최근 200건 기록 저장 |
| 합성 프레임 성능 측정 | `develop --synthetic` | RAW 파일 없이 잰다 |

### 안 된다 (알고 있는 것)

| 못 하는 것 | 원인 | 다룬 곳 |
|---|---|---|
| Sony α7 IV 밝은 사진의 카메라 색감 | 촬영 원본부터 밝은 사진이 과도하게 밝아짐. 실패 표본 미확보 | [연구](research/research-agenda.md#sony-bright), [검증](validation/sony-ycc-color.md) |
| Nikon Z8/Z9 High Efficiency 센서 현상 | 메타·JPEG 프리뷰만 가능 | [camera-matrix §3.1](validation/camera-matrix.md), 오너 #7 |
| Canon R5 Mark II 임베디드 프리뷰 | HEVC 프리뷰 디코딩 미구현(위치·분류는 확인) | [roadmap_121 C](roadmaps/roadmap_121.md) |
| Windows 빌드의 손실 압축 DNG | 개발 빌드는 `scripts\build-libjpeg.ps1` 설치본으로 켜지게 구현(Linux에서 같은 소스 경로 검증), Windows 실행 미확인. v1 패키지는 명시적으로 끔 | [ADR-0120](adr/ADR-0120-소스-컴파일-경로의-vendor-libjpeg-연결.md), 오너 G |
| 유채색 정확도 판정 (E2c) | 차트 기준값이 없다 | 오너 #9 |
| 대량 라이브러리 Windows 전체 성능 | 실제 5만 RAW·NTFS/D3D12·30분 RAM/VRAM 실측 없음 | [OWNER-ACTIONS](OWNER-ACTIONS.md) |
| 자동/모델 기반 마스크 | 수동 선분·래스터 칠하기까지만. 모델·추론 미구현 | roadmap_121 C |
| 새 영역의 NR 16ms | NR 켬 상태의 WB·노이즈 조작은 4ms 안팎으로 해결. 사진 열기·배율 변경·렌즈 켬/끔·확대 이동처럼 선형부터 계산하면 20MP 1/4 약 40ms(데모자이킹 약 22ms + 작업면 할당·해제 약 20ms) — 측정 후 보류 | [연구 §3.5](research/research-agenda.md) |

---

## 2. 구조 지도

### 2.1 크레이트와 앱

```
crates/catalog photo-catalog SQLite 정본·식별·저장·백업 (studio 연결)
crates/core   photo-core   중립 데이터 모델, 편집 명세, 색 계산, XMP. GPU를 모른다
crates/raw    photo-raw    LibRaw 심(C ABI) + RawDecoder 트레이트. 추출만 한다
crates/gpu    photo-gpu    wgpu 컨텍스트, WGSL 셰이더, 타일링, 서피스

apps/studio          페이지 라이브러리·비동기 작업·DB/XMP·현상/출력·비교/이력 (egui)
apps/develop         CLI 현상 + 성능 측정 (--bench, --synthetic)
apps/preview         프리뷰 경로 실험
apps/colorcheck      색 정확도 측정 (E2a/E2b/E2c)
apps/qualitycheck    데모자이킹 화질 측정 (합성 참값 대조)
apps/highlightcheck  하이라이트 계조 측정 (Spearman 순위상관)
apps/raw_dump        RAW 메타데이터 진단
```

### 2.2 데이터 흐름

```
RAW 파일
  └ LibRaw (추출기 역할만 — dcraw_process는 심 헤더에 없다)
      └ RawFrame  ← 중립 데이터 모델. 여기부터 LibRaw를 모른다
          └ wgpu 업로드 (타일 단위)
              └ develop.wgsl
                  └ RGBA8 / 선형 float 출력 → 화면 블릿 또는 PNG/JPEG/TIFF
```

타일링은 **개별 자원의 크기를 제한**한다. 전체 업로드·상주량까지 센서 크기와 무관한 것은 아니다.
현상 시간은 출력 픽셀 수 외에도 CFA·축소 배율·보정 내용에 의존한다.

### 2.3 현상 파이프라인 단계 순서

```
블랙 레벨 → 화이트밸런스 → 데모자이킹 → 카메라→sRGB 행렬 → 선택적 카메라 색감 곡선
  → 노출 → 레벨 → 톤 곡선 → HSL → 하이라이트 여유 → 색역 맞춤 → 감마
```

사용자 보정은 **중립값에서 항등**이다(기본 현상까지 항등이라는 뜻은 아니다). 값을 건드리지 않았는데 출력
바이트가 바뀌면 그 단계가 틀린 것이다. 이것이 회귀를 잡는 가장 강한 성질이다.

---

## 3. 실측으로 확정된 사실

### 3.1 성능 — Linux (GTX 1070 / Vulkan / Linux Mint 22.3)

근거: [phase0-benchmark.md](validation/phase0-benchmark.md)

| 지표 | 목표 | 기록 | 판정 |
|---|---|---|---|
| Phase 0 GPU 현상 p95 (UI 지연 제외) | < 16ms | **2.50ms** | ✅ |
| GPU 전체 보정 경로, 4K (E5) | < 16ms | **14.34ms** (코퍼스 12/12) | ✅ |
| 50~51MP RAW CLI 열기 | 60MP < 1.5s | **약 0.87~0.97s** | 코퍼스 통과, Windows 화면 표시 별도 |
| GPU 메모리 피크 | < 2GB | **0.35GB** | ✅ |

Windows/D3D12는 통과 보고를 받았으나 **수치가 문서에 없다**(오너 W5).

비직관적 사실: **홀수 축소 배율은 베이어에서 3배 느리다**(CFA 패리티 분기 발산, [§5.1](validation/phase0-benchmark.md)).
**위치별 블랙 패턴 조회는 비싸다** — 균일 패턴은 스칼라로, CFA 색으로 결정되는 패턴은 채널별 보정으로 접는다
([§5.4](validation/phase0-benchmark.md), [ADR-0119](adr/ADR-0119-CFA-색별-블랙-패턴-접기.md)).

### 3.2 NR 미리보기 기준선 (후속 개발선, 2026-09-24)

실제 GPU 완료까지 p50, 20MP·1/4 배율(맞춤 보기 수준). 모두 변경 전 결과와 바이트 동일.

| 조작 (NR 켬) | 합성 20MP | 실제 DJI 20MP | 실제 Sony |
|---|---:|---:|---:|
| WB 변경 | 3.9ms | 3.8ms | 2.9ms |
| 노이즈 값 변경 | 3.9ms | — | — |
| 노출 등 톤 변경 | 1.4ms | — | — |
| 새 영역·렌즈 변경(선형부터) | 39.5ms | 40.3ms | 12.3ms |
| NR 끔 | 1.4ms | 1.4ms | 0.5ms |

1/5 배율은 WB·노이즈 2.5ms, 새 영역 26ms. 근거: [ADR-0123](adr/ADR-0123-디테일-선형-작업면의-WB-분리와-작업면-재사용.md), ADR-0119.

### 3.3 색 — E2a·E2b 통과, E2c 대기

근거: [color-accuracy.md](validation/color-accuracy.md)

| 기준 | 목표 | 실측 | 판정 |
|---|---|---|---|
| E2a 중성 축 최대 C\*ab | < 2.0 | **1.73** (평균 0.72) | ✅ |
| E2b 그레이 램프 단조성 | 단조 감소 | 유지 | ✅ |
| E2c 유채색 평균 ΔE\*ab | < 3 | — | ⏸ 기준값 없음 |

E2c는 **기준값을 추측해 넣지 않는다.** 색차는 검증 가능한 CIE76 ΔE\*ab를 쓴다.

### 3.4 화질 — 데모자이킹

근거: [demosaic-quality.md](validation/demosaic-quality.md), [e3-visual-review.md](validation/e3-visual-review.md).
베이어 0.78px(정답과 일치), X-Trans 1.35px(개선 전 3.36px). X-Trans는 수치상 무르지만 **육안 판정(E3)을 통과**했다.

### 3.5 카메라 호환성

근거: [camera-matrix.md](validation/camera-matrix.md). 초기 코퍼스 13개 파일에서 메타데이터 13/13, 센서 현상 12/13,
프리뷰 13/13(임베디드 11/센서 폴백 2). 2026-09-23 Adobe 손실/무손실 DNG 2개를 더해 공개 코퍼스는 15개이며
Linux libjpeg 빌드의 studio 가져오기에서 15/15 등록된다. 코퍼스가 없으면 해당 테스트는 건너뛴다.

### 3.6 프리뷰 준비 비용 (2026-09-05, `develop --preview --max-width 1600`)

임베디드 JPEG 6~106ms(기종별 수십 배 차이), 센서 경로 CR3 548ms·3FR 889ms(RAW 디코딩이 지배).
1만 장 직렬 합산은 임베디드 약 1~18분, 센서 약 1.5~2.5시간으로 **추정**이다.

---

## 4. 열려 있는 것

- **남은 개발·판정 순서:** [roadmap_131](roadmaps/roadmap_131.md) — Lightroom 기본 작업 A~F. [roadmap_121](roadmaps/roadmap_121.md) — A(v1 판정), C(자료 대기). 라이브러리 소스는 개발 완료, [후속 Windows 확인 4.10](guides/followup-owner-validation.md#410-라이브러리-소스-가져오기폴더컬렉션-roadmap_122-l1) 대기.
- **오너 조치:** [OWNER-ACTIONS.md](OWNER-ACTIONS.md) — Windows W1~W6·후속 Windows 확인, E2c 기준값, LibRaw 소스 호스팅,
  변호사 검토, Nikon HE 방침, 출시 정책.
- **제품 미결정:** 제품명·브랜딩이 미정이며 **XMP 네임스페이스 URI가 여기에 묶여 있다.** 배포 후에는 이행 없이 바꿀 수
  없으므로 출시 전 확정이 필요하다([xmp-compatibility.md §3.1](design/xmp-compatibility.md)).
- **외부 코퍼스:** 2026-09-05 `raw.pixls.us` 타임아웃 관측이 있었으나 2026-09-23에는 정상 수신했다.
  `--synthetic`과 `docs/images/e3/`로 일부 검증은 외부 다운로드 없이 가능하다.

---

## 5. 재현 방법 (Linux 개발 검증)

아래 명령은 통합 `dev`의 Linux 검증 예시다. vendor libjpeg 개발 도구도 포함한다.
Windows 실행 절차는 [run-studio](guides/run-studio.md)를 따른다.

```bash
# 빌드 전제 — LibRaw(와 선택적으로 libjpeg)를 vendor/ 아래에 빌드한다
./scripts/build-libjpeg.sh   # 손실 DNG가 필요할 때 (Windows: scripts\build-libjpeg.ps1)
./scripts/build-libraw.sh

# 실제 GPU와 studio 내부의 LibRaw 경로까지 검증
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace --features studio/libraw,photo-raw/libraw

# 기본 피처 경로
cargo test --workspace

# 정적 검사
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy --workspace --all-targets --features studio/libraw,photo-raw/libraw -- -D warnings

# 성능 측정 (RAW 파일 불필요)
cargo run --release -p develop --features libraw -- --synthetic 8660x5784 --max-width 1600 --bench 50

# 출시 판정 데이터 검사
python3 scripts/release-readiness.py
```

**피처 두 갈래를 모두 확인한다.** `--features libraw` 없이도 워크스페이스가 빌드되어야 한다.
Windows에서 백엔드를 고르려면 `$env:WGPU_BACKEND = "dx12"`.

---

## 6. 함정 모음 — 다시 밟지 않기 위해

오류 없이 잘못된 결과가 나오는 **조용한 실패**들이다.

| 함정 | 증상 | 원인과 교훈 |
|---|---|---|
| `WGPU_BACKEND`이 무시된다 | 백엔드를 바꿔도 같은 것이 잡힌다 | wgpu를 `default-features = false`로 쓰면 `std`가 꺼져 환경 변수 조회가 no-op. **경고 없음** |
| LibRaw가 매번 재컴파일 | 빌드마다 42초 | `cargo:rerun-if-changed`를 **없는 경로**에 걸면 "항상 다시". 존재하는 가장 가까운 조상으로 건다 |
| 파일이 없는데 "읽을 수 없습니다" | 디코더 결함으로 오해 | 부재와 읽기 실패는 다른 행동. `DecodeError::NotFound`로 분리 |
| 중립 레벨이 출력을 바꾼다 | 코퍼스 12장 바이트가 달라짐 | 색역 밖 색 휘도가 0 이하라 잘림. 중립일 때 **정확히 조기 반환** |
| HSL이 아무 일도 안 한다 | 슬라이더 무반응 | 파라미터에 `spec.hsl()` 대신 상수가 하드코딩 |
| 셰이더 파라미터가 어긋난다 | 값이 엉뚱한 필드로 | `#[repr(C)]`와 WGSL 유니폼 16바이트 배열 정렬 차이. 배열은 끝으로, 패딩 명시 |
| PowerShell이 한글에서 구문 오류 | `.ps1` 파싱 실패 | PowerShell 5.1은 BOM 없는 `.ps1`을 ANSI로 읽는다. **UTF-8 BOM 필수** |
| 병렬 GPU 검사 SIGSEGV·교착 | 간헐 크래시·멈춤 | 동시 Vulkan 인스턴스 생성/해제 경합과 NVIDIA 드라이버 교착. 수명 직렬화·공용 인스턴스(ADR-0110/0116). GPU 자원을 가진 구조체는 필드·튜플 순서에 기대지 말고 `GpuContext::release_with`로 자원을 먼저 놓는다(ADR-0122) |
| GPU 검사가 CPU 100%로 멈춤 | `concurrent_context` 10분+ | 이전 세션의 `surface` 검사 프로세스가 남아 GPU 경합. 검사 전 잔여 프로세스 확인 |
| `git checkout <경로>`로 작업 손실 | 미커밋 변경 사라짐 | 두 번 발생. 실험 전에 커밋한다 |
| `pkill -f "..."`가 자기 셸을 죽인다 | 종료 코드 144 | 패턴이 자기 명령줄과 맞는다. `pkill -x <이름>` |
| 새 셰이더 단계가 디테일 경로에서 빠지거나 컴파일 오류 | 검증 오류 `binding is missing` 또는 NR/선명화 켠 사진만 다름 | 디테일 단계가 `develop.wgsl`의 main을 `// 선택한 외관 곡선은` 표식에서 자른다. 톤 단계에 필요한 코드는 표식 **뒤**에 둔다 |
| egui 슬라이더가 조작 없이 값을 바꾼다 | 저장 값 1.0 → 1.0000001 | `step_by`는 매 프레임 범위 시작 기준 반올림을 한다. 척도 변환 슬라이더에 쓰지 않는다 |

합성 데이터로 성능을 재려면 **분기 발산까지 닮아야 한다**(규칙적 무늬는 실제보다 17% 빨랐다,
[phase0-benchmark §10](validation/phase0-benchmark.md)).

---

## 7. 일하는 방식

- 작업 시간·검증 범위는 [development-timing](guides/development-timing.md)을 따른다. 문서·주석만 바꾸면 코드 테스트를 생략한다.
- CI는 중단했다. 필요한 검사는 현재 Linux 시스템에서 범위별로 수행하고 Windows는 오너 PC에서 검증한다
  ([ADR-0025](adr/ADR-0025-CI-중단과-로컬-Linux-검증.md)).
- **먼저 재고, 측정이 계획과 어긋나면 계획을 고친다.**
- **부정적 결과를 보존한다** → [research-agenda](research/research-agenda.md).
- **기준값을 추측하지 않는다.** 검증할 수 없는 숫자로 재면 하네스가 무의미해진다.
- **위험한 것을 먼저 한다.** 배선보다 셰이더 수학을 먼저 맞춘다.
- **코퍼스 바이트 비교가 최종 회귀 방어선이다.**
