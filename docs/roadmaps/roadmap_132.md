# 로드맵132 — Lightroom 후속: 미룬 항목과 Windows 판정 반영

2026-09-28. [roadmap_131](roadmap_131.md)(A~F)을 Linux에서 마친 뒤 미룬 항목과 Windows 판정 결과를 이어받는다.
오너 결정([ADR-0136](../adr/ADR-0136-Lightroom-Classic-기본-작업을-v1-기준으로-재정의.md))과 진행 규칙은 roadmap_131과 같다.

## 0. Windows 판정 반영 (최우선)

[OWNER-ACTIONS I](../OWNER-ACTIONS.md#i-lightroom-격차-보고서-기반-방향-결정--결정-완료2026-09-27)의 A~F 확인 결과가 오면 결함을 먼저 고친다. 결과가 오기 전에는 아래 항목을 차례로 한다.

## 항목

| ID | 내용 | 근거·조건 |
|---|---|---|
| G1 | Y 좌우·Shift+Y 분할 전후 보기(확대 동기화) | roadmap_131 D1b. 화면 합성기가 두 GPU 결과를 그려야 한다 |
| G2 | 마스크 개수 늘리기(8)·이름·복제 | roadmap_131 E5b. 마스크 payload·래스터 바인딩·XMP `MasksV2` 새 버전 |
| G3 | 출력 색공간(Display P3·Adobe RGB, ICC 포함) | roadmap_131 F5. GPU 색역 맞춤 목표를 출력 색공간으로 바꾸는 경로와 ICC 생성 |
| G4 | JPEG·TIFF 촬영 정보(EXIF ISO·셔터·렌즈·촬영일)와 내장 ICC | C7a 후속. 필터·날짜 폴더·색 정확도 |
| G5 | Auto Sync(켜짐 표시·일괄 되돌리기) | roadmap_131 D5b. 오너 요청 시 |
| G6 | 자동 Upright(직선 검출) · 먼지 찾기(Visualize Spots) | E7·E8 후속 |
| G7 | HEIC 가져오기 · 휴지통 삭제 | C7b. libheif 라이선스·OS API |
| G8 | 렌즈 프로필 자동 보정 | E9. [OWNER-ACTIONS J](../OWNER-ACTIONS.md#j-렌즈-프로필-데이터-라이선스-결정-roadmap_131-e9) 결정 뒤 |
| G9 | Lightroom 호환 XMP 확장(마스크·점 제거 `crs:`, `tiff:Orientation`) | 외부 호환. 렌더가 같다고 약속하지 않는다(ADR-0136) |

순서: G1 → G2 → G3 → G4 → G6 → G9 → (요청·결정 대기) G5·G7·G8.

## 진행 기록

| 항목 | 커밋 | 결과 |
|---|---|---|
| G1 | `5eee2eb`·`672cebe` | Y 좌우·Shift+Y 분할 보정 전 보기. 보정 전 = 스냅샷 기준(없으면 중립) + 지금 구도. 중립도 센서에서 현상(카메라 미리 보기 캐시 우회). 분할은 화면 맞춤에서 정확하다 |
| G2 | `8af46a0` | 마스크 8개(두 번째 묶음 PED14, 격자 제외), 스택 16MiB. 이름·복제는 남김 |
| G4a | `b91b753` | JPEG·TIFF EXIF: 제조사·모델·ISO·셔터·조리개·초점거리·렌즈·촬영 시각. 가져오기 날짜 폴더도 EXIF 촬영일을 쓴다. 내장 ICC는 G4b |
| G4b | `0d94dc3` | 내장 ICC(행렬·TRC: curv·para) 해석. 화소는 선형 프로파일 RGB, 색 행렬이 sRGB(D65, Bradford)로 옮긴다. LUT·CMYK 프로파일은 sRGB로 가정 |
| G3 | `433720e` | 출력 색공간 sRGB·Display P3·Adobe RGB(1998). 셰이더가 색역 맞춤 앞에서 목표 원색으로 옮기고 목표 전달 함수로 부호화한다. JPEG·PNG·TIFF에 그 공간의 ICC v2(생성)를 넣고, sRGB가 아니면 EXIF ColorSpace=Uncalibrated·PNG sRGB 청크 없음 ([ADR-0148](../adr/ADR-0148-출력-색공간과-ICC-생성.md)) |
| G6 | `63791f7` | 변형 패널 Upright 자동·수평·수직·전체·끄기: 안내 영상 직선(선 지지 영역)을 실제 구도 변환으로 평가해 각도·원근을 찾는다. 자르기는 그대로. 점 제거 도구의 먼지 찾기(A, 감도)는 화면 블릿 전용 고주파 표시 ([ADR-0149](../adr/ADR-0149-자동-Upright는-실제-구도-변환을-평가해-탐색.md)) |
| G9 | `acbee1f` | 사이드카 Lightroom 사본에 원근(`Perspective*`), 점 제거(`RetouchInfo`), 선형·방사 마스크(레거시 `Gradient`·`CircularGradientBasedCorrections`, 노출·로컬 Basic)를 쓰고 `pdev:`가 없으면 읽는다. 병합기는 구조형 태그를 구조째 소유한다. `tiff:Orientation`·브러시·최신 형식은 미룸 ([ADR-0150](../adr/ADR-0150-Lightroom-구조형-XMP-사본.md)) |
| G5 | `e781d8a` | Auto Sync: 패널 `자동` 단추(켜지면 노란 `자동 켜짐`). 조작이 멈추면 바뀐 값만 선택한 다른 사진에 저장, 켠 뒤 바뀐 사진은 일괄 되돌리기 한 번으로 복원 ([ADR-0151](../adr/ADR-0151-Auto-Sync는-바뀐-값만-저장하고-한-번에-되돌린다.md)) |
| G7 | `a7458f1`·`cbc9bc2` | 디스크에서 삭제(휴지통, 사이드카·가상 사본 처리), HEIC·HEIF 가져오기(컨테이너 직접 해석, Windows WIC·그 밖 시스템 libheif, 앱은 코덱을 배포하지 않음) ([ADR-0152](../adr/ADR-0152-HEIC는-OS-해독기로-열고-삭제는-휴지통으로.md)) |
| G8 | `5f4bfec` | 렌즈 패널 `프로필 보정`: DNG 내장 보정(OpcodeList3) 또는 사용자가 지정한 lensfun 폴더로 왜곡·비네팅을 수동 렌즈 값에 맞춘다. 자료 번들은 J 결정 대기 ([ADR-0153](../adr/ADR-0153-렌즈-프로필은-DNG-내장-보정과-사용자-lensfun-자료로.md)) |
