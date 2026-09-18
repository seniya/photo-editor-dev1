# 사진 중심 UI 정리 — 로드맵75 Linux 검증

2026-09-18 · [75](../roadmaps/roadmap_75.md) · [ADR0084](../adr/ADR-0084-사진-중심-공통-시각-체계.md)

## 변경과 수용 근거

기준선 `2fff3be`, 제품 코드 체크포인트 `f5c70c4`·`6968504`, 후속 중립 창 제목 바 보정 포함. 새 프레임워크·폰트·이미지 자산을
도입하지 않았다. 사진 현상 산술·DB/XMP 형식·작업자 수명/큐·저장 계약은 변경하지 않았다.

| 단계 | 이번 구현/정리 | 검증 근거 |
|---|---|---|
| A | 기존 화면·명령 조사: 평평한 표면 구분, 가로로 이어진 필름스트립, 값/슬라이더 폭 분할 | 변경 전 커밋의 별도 실행 파일로 같은 DJI/중립 명세/12장 fixture 전후 비교 |
| B | 캔버스18/패널27/카드34/창32 중립 명도, 파란 강조·공통 반경/경계/입력 상태·비활성 주 행동 | 공통 테마·비활성 클릭 거절/Tab 포커스 신규 테스트 |
| C | 어두운 상단 명령, 저장/보기/사전 설정 도구 그룹 구분 | 기존 명령·잠금/키보드·최소 창 회귀, 실제 화면 |
| D | 고정112px 세로 필름스트립: 체크·별점/플래그·사진·긴 이름, 공통 카드 경계 | 세 배율의 긴 한글/포인터/준비→실패 배치, 체크 선택 전후 카드 위치 동일 |
| E | 맞춤/100% 묶음과 사진/목록 토글 유지, 원본 준비/실패 안내에 공통 스타일 | 캔버스/패널 toggle·원본 탐색·실패/재시도 기존 회귀 |
| F | 이름 행의 숫자/초기화 정렬, 전폭 슬라이더, 히스토그램 상세 표본 수 툴팁 | 초기화 포인터·숫자/Enter·값 변경 위치 고정·히스토그램 갱신/오류 높이 회귀 |
| G | 사전 설정의 기존 적용 위계 유지, 일괄 변경 출처 제목·명시 적용 강조 | 사전 설정/복사/그룹 보존·후속 편집 충돌·undo/취소 기존 회귀 |
| H | 출력·두 XMP 제목/적용 버튼·검색 힌트, 지원 실행 환경 접기/기록 저장 강조 | 출력 footer·XMP 부분 결과/범위 선택·최소 창 적용/취소·상세 접근 회귀 |
| I | 빈 화면 제목/안내, 텍스트 포함 상태 배지·긴 오류 상세 유지 | 첫 가져오기·원본 실패 캡처, DB 저장/XMP 대기 구분 기존 회귀 |
| J | 기존 위젯 ID와 workspace 복원 유지, 비활성/포커스 상태 통일 | 최소800×600, 배율1/1.5/2 포인터·키보드·패널 폭/목록/분류 재개 회귀 |
| K | 아래 두 구성 통합 검사·최종 화면·사진 픽셀 비교 | 실패 수정 후 영향 구간만 재검증 |
| L | ADR/STATUS/state/오너 안내/76·체크포인트 push | Windows 실기 판정은 대기 |

화면의 기존 기능을 모두 새로 개발했다고 세지 않는다. 표의 ‘유지’ 항목은 이번 시각 체계에서
같은 동작을 확인한 것이다. 실제 Windows의 외관 만족도·입력 지연은 오너 판정 영역이다.

## 실행 결과

Linux/NVIDIA GTX1070/Vulkan Hardware. GPU 검사는 `PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan`.
CI·다른 runner·Windows 자동 실행 없음. 로그: `target/task-timing/roadmap75/`.

| 범위 | 결과 | 빌드 포함 경과 |
|---|---|---|
| 전체 workspace 기본 | 727 통과 /17 ignored | 25.88초 |
| 전체 workspace LibRaw | 802 통과 /46 ignored | 69.73초 |
| 히스토그램/필름스트립 높이 최종 수정 후 Studio 기본 | 373 통과 /14 ignored | 11.17초 |
| 선택 경계 폭 수정 후 grid | 15 통과 | 5.11초 |
| Studio LibRaw | 395 통과 /43 ignored | 43.54초 (하네스38.48초) |
| 마지막 XMP 본문 높이 수정 후 기본/LibRaw 관련 검사 | 78 /82 통과 | 1.51 /6.79초 |
| 두 workspace clippy `--all-targets -- -D warnings` | 통과 | 3.34 /5.05초 |
| 후속 Studio 두 구성 clippy | 통과 | 색상 수정 후2.41 /1.98초, 마지막 XMP 수정 후에도 두 구성 통과 |
| fmt /photo-core wasm32 빌드 | 통과 | wasm0.12초 |

전체 검사의 저장/복구·선별·undo·RAW 출력/재개와 기존 GPU 회귀를 유지했다.
이후 코드 수정은 UI 배치에 국한되어 Studio/관련 grid만 다시 확인했다. 최종3개 신규 테스트는
비활성 주 행동/Tab, 보정값 변경 위치, 긴 이름·준비/실패 필름스트립이다. 후속 창 제목 바는 중립 표면으로 정리했고 theme6개를 다시 확인했다. 기존 카드 테스트도
선택 전후 위치 비교로 강화했다. 일부 명령과 캡처가 겹쳤으며 경과를 성능 비교로 쓰지 않는다.

## 전후 화면

실제 DJI_FC6310.DNG, 중립 명세, 동일12장 목록 fixture. 일반1440×900 100%, 최소800×600
100/150/200%는 **논리 창 크기**이며 고배율 PNG는 더 큰 물리 해상도다. 오프스크린 egui/WGPU
화면으로 Windows 창 관리자·실제 DPI 전환이나 전체 앱 present 지연까지 검사한 것은 아니다.

| 장면 | 변경 전 | 최종 |
|---|---|---|
| 현상 일반 | [전](../images/photo-workspace-polish/before/develop-1440x900-1.png) | [후](../images/photo-workspace-polish/after/develop-1440x900-1.png) |
| 현상 최소 | [전](../images/photo-workspace-polish/before/develop-800x600-1.png) | [후](../images/photo-workspace-polish/after/develop-800x600-1.png) |
| 라이브러리 최소 | [전](../images/photo-workspace-polish/before/library-800x600-1.png) | [후](../images/photo-workspace-polish/after/library-800x600-1.png) |
| 빈 화면 | [전](../images/photo-workspace-polish/before/library-empty-800x600-1.png) | [후](../images/photo-workspace-polish/after/library-empty-800x600-1.png) |
| 출력 | [전](../images/photo-workspace-polish/before/export-800x600-1.png) | [후](../images/photo-workspace-polish/after/export-800x600-1.png) |
| XMP 정합 | [전](../images/photo-workspace-polish/before/xmp-review-800x600-1.png) | [후](../images/photo-workspace-polish/after/xmp-review-800x600-1.png) |
| XMP 재구축 | [전](../images/photo-workspace-polish/before/xmp-rebuild-review-800x600-1.png) | [후](../images/photo-workspace-polish/after/xmp-rebuild-review-800x600-1.png) |
| 원본 실패 | [전](../images/photo-workspace-polish/before/source-failure-800x600-1.png) | [후](../images/photo-workspace-polish/after/source-failure-800x600-1.png) |

일반 현상의 사진 영역 (102,116)~(1018,728), 916×612 픽셀을 전후 RGB 대조하여
모든 채널 차이0을 확인했다. 전체 UI나 모든 RAW/명세의 픽셀 동일 주장으로 확대하지 않는다.
최종 필름스트립은 첫 화면에서 더 많은 사진을 보여 주며, 최소 창에서 파일명까지 표시된다.
[최소 창200%](../images/photo-workspace-polish/after/develop-800x600-2.png)와
[부분 XMP 결과200%](../images/photo-workspace-polish/after/xmp-reconcile-result-800x600-2.png)도 보관한다.
나머지 배율/사전 설정·일괄 검토/부분 XMP 결과 캡처는 위 로컬 로그 폴더의 `reviewed/`의 XMP 제외28장·`final-xmp/`의 검토8장/진행·부분 결과12장에 보관한다.

## 실패·재검증과 한계

- 최초 `Label::small` 사용은 이 저장소 egui API에 없어 컴파일 실패. 기존 Label API로 수정했다.
- 긴 이름 테스트에서 서로 다른 길이 텍스트의 중심 x를 비교해 실패했다. 카드 이동 여부는
  다음 타일 위치로 검사하고 포인터 좌표는 각 글자의 실제 중심을 사용하도록 수정했다.
- 첫 시각 검사에서 파일명 하단이 잘려 타일 내부 높이를 줄이고 clip 경계 검사를 추가했다.
- 선택 시 Frame 테두리 두께가 폭을 바꿀 수 있어 동일 두께/색상 강조로 유지하고 위치를 검사했다.
- 개발과 초기 캡처가 겹친 `before-mixed/`는 기준선에서 제외했다. 변경 전 커밋으로 따로
  빌드한 실행 파일의 `before/`와 최종 수정 후 `reviewed/`의 XMP 제외 화면·`final-xmp/`만 문서 비교에 사용한다.

독립 XMP 캡처의 공통 테마 초기화 누락도 수정해 해당12장을 다시 생성했다.
앱은 이미 `ui()`에서 테마를 설치한다. 올바른 테마로 다시 캡처한 뒤 묶음 정보가 있는
창의 고정300px 본문이 하단 행동을 밀어내는 별도 제품 배치 문제를 발견했다. 머리글 실제
높이를 제외하고 제목/여백·최대 세 줄 행동에200px을 남기도록 두 창을 수정했다.
두 기존 범위 확인 테스트에 한글 폰트·공통 테마·세 배율 footer 위치 검사를 추가했고
선택/커서 보존과 함께 통과했다. 이후 XMP 관련 두 구성과 캡처20장만 다시 확인했다.

렌더 알고리즘/작업자/자원 정책 변경이 없어 60MP·5만 행·장시간 RSS 측정과 release 성능
빌드는 반복하지 않았다. 성능 개선·메모리 상한·Windows Dx12 해결을 새로 주장하지 않는다.
기존 가시 행/텍스처 캐시 상한 검사는 통과했다. 기본 폰트/아이콘 체계를 유지하며 별도
접근성 도구(스크린리더) 인증은 하지 않았다. [Windows 안내](../guides/photo-workspace-polish.md).

## 캡처 재현 (Linux 개발 전용)

중립 명세 화면은 쉼표 목록으로 묶어 같은 GPU/RAW 준비를 재사용할 수 있다. 렌즈·노이즈·
선명화 전용 명세는 기존처럼 화면 하나씩 지정한다. 출력 폴더는 아직 없는 절대 경로를 쓴다.

```sh
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan \
PHOTO_UI_CAPTURE_DIR=/tmp/roadmap75-review \
PHOTO_UI_CAPTURE_WORKSPACE=develop,library,library-empty,export,xmp-review,xmp-rebuild-review,source-failure,presets,batch-copy-review \
cargo test -p studio --features libraw capture_workspaces -- --ignored --nocapture
```

Windows 오너는 이 개발 하네스 대신 [PowerShell 안내](../guides/photo-workspace-polish.md)의
실제 앱을 사용한다. PNG는 기존 출력 경로의 덮어쓰기 거절 정책을 따른다.
